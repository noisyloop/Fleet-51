//! fleet51 daemon: one per user, generation-numbered. It owns every bot, the model engine and
//! model downloads. Starting a newer build hands over from the old daemon (its bots suspend and
//! resume here), so an update never leaves an old version running.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, Notify};

use crate::events::{Ev, Live};
use crate::home::{kill_pid, now_ms, pid_alive, pid_belongs_to_session, short_id, Home};
use crate::models::Pull;
use crate::runtime::Runtime;
use crate::session::{self, Cmd, Session};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DaemonInfo {
    pub pid: u32,
    pub generation: u64,
    pub url: String,
    pub started: u64,
}

pub fn read_info(home: &Home) -> Option<DaemonInfo> {
    std::fs::read_to_string(home.daemon_file())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
}

/// The build this process started as (`build_id` reads the file on disk, which an update can
/// replace while the service keeps running).
pub fn running_build() -> String {
    static STARTED: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    STARTED.get_or_init(build_id).clone()
}

/// Identifies this exact binary, so `fleet51 up` can tell an older daemon is still running.
pub fn build_id() -> String {
    let stamp = std::env::current_exe()
        .and_then(std::fs::metadata)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{}-{stamp}", env!("CARGO_PKG_VERSION"))
}

pub const BOT_SHAPES: &[&str] = &[
    "circle", "cloud", "squircle", "sparkle", "flower", "clover", "pebble", "star", "drop", "gem",
    "blossom", "burst", "pillow",
];
pub const BOT_COLORS: &[&str] = &[
    "white", "brown", "red", "orange", "amber", "green", "teal", "blue", "purple", "pink", "gray",
];

/// Where bots keep their files: ~/Fleet-51/<bot name> (FLEET51_BOTS_DIR overrides).
fn bots_root() -> PathBuf {
    std::env::var_os("FLEET51_BOTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::home::user_home().join("Fleet-51"))
}

pub struct Daemon {
    pub home: Home,
    pub generation: u64,
    pub token: String,
    pub url: String,
    pub exe: PathBuf,
    pub sessions: RwLock<HashMap<String, Arc<Session>>>,
    pub global: broadcast::Sender<Live>,
    pub stop: Notify,
    /// Set when shutting down, so live streams to the app end and the shutdown isn't held up.
    pub closing: tokio::sync::watch::Sender<bool>,
    pub pulls: Mutex<HashMap<String, Pull>>,
    /// Downloads the user cancelled; each stops at its next progress report.
    pub cancelled: Mutex<std::collections::HashSet<String>>,
    pub runtime: Mutex<Runtime>,
    pub ollama: Mutex<Option<std::process::Child>>,
    pub automations: crate::automations::Automations,
    pub teams: crate::teams::Teams,
    /// Whether the internet is reachable. Bots work either way; only downloads need it.
    pub online: AtomicBool,
}

impl Daemon {
    /// Bots that have not been deleted, newest first.
    pub fn bots(&self) -> Vec<Arc<Session>> {
        let mut v: Vec<_> = self
            .sessions
            .read()
            .unwrap()
            .values()
            .filter(|s| {
                let st = s.state();
                st.profile.is_some() && !st.archived
            })
            .cloned()
            .collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.state().created));
        v
    }

    pub fn bot(&self, id: &str) -> Result<Arc<Session>> {
        self.bots()
            .into_iter()
            .find(|s| s.id == id)
            .with_context(|| format!("no bot {id}"))
    }

    /// The model new bots use: the default if installed (or nothing is), else the first installed.
    pub fn default_model(&self) -> String {
        let installed = crate::agent::ollama_models().unwrap_or_default();
        let d = crate::runtime::DEFAULT_MODEL;
        if installed.is_empty() || installed.iter().any(|m| m == d) {
            d.to_string()
        } else {
            installed[0].clone()
        }
    }

    pub fn create_bot(
        self: &Arc<Self>,
        name: &str,
        shape: &str,
        color: &str,
    ) -> Result<Arc<Session>> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 60 {
            bail!("give the bot a name (up to 60 characters)");
        }
        let shape = if BOT_SHAPES.contains(&shape) {
            shape
        } else {
            BOT_SHAPES[0]
        };
        let color = if BOT_COLORS.contains(&color) {
            color
        } else {
            "green"
        };
        let slug: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || " -_".contains(c) {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let slug = slug.trim().trim_matches('.').to_string();
        let slug = if slug.is_empty() {
            "bot".to_string()
        } else {
            slug
        };
        let base = bots_root();
        let mut folder = base.join(&slug);
        let mut n = 2;
        while folder.exists() {
            folder = base.join(format!("{slug} {n}"));
            n += 1;
        }
        std::fs::create_dir_all(&folder)?;
        // Only you (and the bot, inside it) can read a bot's files.
        crate::home::private_dir(&base);
        crate::home::private_dir(&folder);
        let id = short_id("s");
        let s = Session::open(self.home.sessions().join(&id), &id, self.global.clone())?;
        s.emit(Ev::Created {
            cwd: folder.display().to_string(),
            title: name.into(),
            model: Some(self.default_model()),
        });
        s.emit(Ev::Profile {
            name: name.into(),
            shape: shape.into(),
            color: color.into(),
        });
        self.sessions.write().unwrap().insert(id, s.clone());
        session::start(self.clone(), s.clone(), None);
        Ok(s)
    }

    /// Send a message; a bot that is not running is started again to answer it.
    pub fn prompt(
        self: &Arc<Self>,
        s: &Arc<Session>,
        text: &str,
        automation: Option<&str>,
        team: Option<&str>,
        attachments: &[String],
    ) -> String {
        let (id, live) = s.queue_prompt(text, automation, team, attachments);
        if !live && !s.is_running() {
            session::start(self.clone(), s.clone(), s.state().provider_session);
        }
        id
    }

    pub fn set_model(&self, s: &Arc<Session>, model: &str) -> Result<()> {
        if !crate::models::valid_name(model) {
            bail!("not a valid model name: {model}");
        }
        s.emit(Ev::ModelChanged {
            model: model.into(),
        });
        s.send(Cmd::Restart);
        Ok(())
    }

    pub fn set_run_code(&self, s: &Arc<Session>, run_code: bool) -> Result<()> {
        if run_code && crate::sandbox::for_code().is_none() {
            bail!("this computer has no sandbox for running code, so bots can't run code here");
        }
        s.emit(Ev::RunCodeChanged { run_code });
        s.send(Cmd::Restart);
        Ok(())
    }

    /// Think goes with each message, so this takes effect from the next one without
    /// interrupting a reply on its way.
    pub fn set_think(&self, s: &Arc<Session>, think: bool) {
        if s.state().think != think {
            s.emit(Ev::ThinkChanged { think });
        }
    }

    /// Put the bot's folder back as it was at a checkpoint (before one of its replies).
    pub fn undo(&self, s: &Arc<Session>, id: &str) -> Result<()> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
            bail!("not an undo point: {id}");
        }
        let st = s.state();
        if st.status == crate::events::Status::Working || !st.pending.is_empty() {
            bail!("wait for {} to finish replying, then undo", st.title);
        }
        let folder = PathBuf::from(&st.cwd).canonicalize()?;
        let root = bots_root().canonicalize()?;
        // Restoring empties the folder first, so be certain it is a bot's own folder.
        if !folder.starts_with(&root) || folder == root {
            bail!("{} is not a bot folder", folder.display());
        }
        crate::checkpoints::restore(&folder, &s.dir.join("agent").join("checkpoints").join(id))?;
        s.emit(Ev::Undone { id: id.into() });
        Ok(())
    }

    /// Start the conversation over; files stay as they are.
    pub fn clear_chat(&self, s: &Arc<Session>) {
        s.emit(Ev::Cleared);
        s.send(Cmd::Restart);
    }

    pub fn delete_bot(&self, s: &Arc<Session>) {
        crate::automations::delete_for_bot(self, &s.id);
        crate::teams::delete_for_bot(self, &s.id);
        s.emit(Ev::Archived);
        s.emit(Ev::StopRequested);
        s.send(Cmd::Stop);
    }

    /// Bots set to a model that isn't installed (such as the first bot, made before any model
    /// was chosen) switch to `name`, which just finished downloading.
    fn adopt_model(&self, name: &str) {
        let installed = crate::agent::ollama_models().unwrap_or_default();
        let have = |m: &str| {
            installed
                .iter()
                .any(|i| i == m || *i == format!("{m}:latest"))
        };
        if !have(name) {
            return;
        }
        for s in self.bots() {
            // No model of its own means the default, which follows what's installed.
            if s.state().model.is_some_and(|m| !have(&m)) {
                let _ = self.set_model(&s, name);
            }
        }
    }

    /// Stop a download in progress (Ollama keeps what it has, so starting it again resumes).
    pub fn cancel_pull(&self, name: &str) {
        if self
            .pulls
            .lock()
            .unwrap()
            .get(name)
            .is_some_and(|p| !p.done)
        {
            self.cancelled.lock().unwrap().insert(name.to_string());
        }
    }

    /// Start downloading a model in the background; progress goes out on the live stream. A
    /// dropped connection is tried again by itself (Ollama carries on where it stopped).
    pub fn pull_model(self: &Arc<Self>, name: &str) -> Result<()> {
        if !crate::models::valid_name(name) {
            bail!("not a valid model name: {name}");
        }
        {
            let mut pulls = self.pulls.lock().unwrap();
            if pulls.get(name).is_some_and(|p| !p.done) {
                return Ok(());
            }
            self.cancelled.lock().unwrap().remove(name);
            let p = Pull {
                name: name.into(),
                status: "starting".into(),
                ..Default::default()
            };
            let _ = self.global.send(Live::Pull(p.clone()));
            pulls.insert(name.into(), p);
        }
        let d = self.clone();
        let name = name.to_string();
        tokio::task::spawn_blocking(move || {
            let publish = |p: &Pull| {
                d.pulls.lock().unwrap().insert(p.name.clone(), p.clone());
                let _ = d.global.send(Live::Pull(p.clone()));
            };
            let cancelled = || d.cancelled.lock().unwrap().contains(&name);
            // Never fill the disk: check the size up front when the registry says it, else as
            // Ollama reports each part of the model.
            let free = crate::models::free_bytes();
            let size = crate::models::download_size(&name);
            let fits = match size {
                Some(n) => crate::models::check_space(&name, n),
                None => Ok(()),
            };
            // No Hugging Face login, ever: a gated model is refused before Ollama starts on it.
            let mut result = fits.and_then(|()| crate::models::hf_check_public(&name));
            let mut meter = crate::models::Meter::default();
            let mut attempt = 0;
            while result.is_ok() {
                attempt += 1;
                let (mut last_pct, mut last_status, mut last_sent) =
                    (u64::MAX, String::new(), std::time::Instant::now());
                let r = crate::models::pull(&name, |p| {
                    if cancelled() {
                        anyhow::bail!("cancelled");
                    }
                    let (completed, total, speed) = if p.status.starts_with("pulling ") {
                        meter.update(&p.status, p.completed, p.total)
                    } else {
                        meter.update("", 0, 0)
                    };
                    if size.is_none() && free.is_some_and(|f| total + crate::models::KEEP_FREE > f)
                    {
                        crate::models::check_space(&name, total)?;
                    }
                    let mut shown = p.clone();
                    if total > 0 {
                        shown.completed = completed;
                        shown.total = size.unwrap_or(total).max(total);
                    }
                    shown.speed = speed;
                    shown.eta = (speed > 0 && shown.total > shown.completed)
                        .then(|| (shown.total - shown.completed) / speed);
                    let pct = (shown.completed * 100)
                        .checked_div(shown.total)
                        .unwrap_or(0);
                    if pct != last_pct
                        || shown.status != last_status
                        || last_sent.elapsed() > std::time::Duration::from_secs(2)
                    {
                        last_pct = pct;
                        last_status = shown.status.clone();
                        last_sent = std::time::Instant::now();
                        publish(&shown);
                    }
                    Ok(())
                });
                match r {
                    Ok(()) => break,
                    Err(e) if attempt < 5 && crate::models::retryable(&e.to_string()) => {
                        let wait = 3u64 << attempt.min(4);
                        let mut p = d
                            .pulls
                            .lock()
                            .unwrap()
                            .get(&name)
                            .cloned()
                            .unwrap_or_default();
                        p.name = name.clone();
                        p.speed = 0;
                        p.eta = None;
                        p.status = format!("connection lost; trying again in {wait} s");
                        publish(&p);
                        for _ in 0..wait * 4 {
                            if cancelled() {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(250));
                        }
                        if cancelled() {
                            result = Err(anyhow::anyhow!("cancelled"));
                        }
                    }
                    Err(e) => result = Err(e),
                }
            }
            d.cancelled.lock().unwrap().remove(&name);
            if result.is_ok() {
                d.adopt_model(&name);
            }
            let mut pulls = d.pulls.lock().unwrap();
            let p = pulls.entry(name.clone()).or_insert_with(|| Pull {
                name: name.clone(),
                ..Default::default()
            });
            p.done = true;
            p.speed = 0;
            p.eta = None;
            match result {
                Ok(()) => {
                    p.status = "success".into();
                    p.completed = p.total;
                }
                Err(e) => {
                    p.status = "failed".into();
                    p.error = Some(e.to_string());
                }
            }
            let _ = d.global.send(Live::Pull(p.clone()));
        });
        Ok(())
    }

    /// Delete a model. Bots that used it move to another downloaded model (the default if it is
    /// there), so none is left on a model that is gone. Returns their names and the new model.
    pub fn delete_model(&self, name: &str) -> Result<(Vec<String>, Option<String>)> {
        if !crate::models::valid_name(name) {
            bail!("not a valid model name: {name}");
        }
        crate::models::delete(name)?;
        self.pulls.lock().unwrap().remove(name);
        let same =
            |m: &str| m == name || format!("{m}:latest") == name || m == format!("{name}:latest");
        let users: Vec<Arc<Session>> = self
            .bots()
            .into_iter()
            .filter(|s| s.state().model.is_some_and(|m| same(&m)))
            .collect();
        if users.is_empty() {
            return Ok((vec![], None));
        }
        let left = crate::models::installed().unwrap_or_default();
        let local: Vec<String> = left
            .iter()
            .filter(|m| m["cloud"] != true)
            .filter_map(|m| m["name"].as_str().map(str::to_string))
            .collect();
        let d = crate::runtime::DEFAULT_MODEL;
        let next = local
            .iter()
            .find(|m| *m == d)
            .or_else(|| local.first())
            .cloned();
        let mut names = vec![];
        for s in users {
            names.push(s.state().title);
            if let Some(n) = &next {
                let _ = self.set_model(&s, n);
            }
        }
        Ok((names, next))
    }

    /// Stop the reply a bot is working on, and what is waiting for it.
    pub fn stop_reply(&self, s: &Arc<Session>) {
        if s.is_running() && s.send(Cmd::Cancel) {
            return;
        }
        let st = s.state();
        if !st.pending.is_empty() || st.open_turn.is_some() {
            s.emit(Ev::Cancelled);
        }
    }

    /// Find or set up Ollama in the background, then make sure there is a model and a bot.
    pub fn start_runtime(self: Arc<Self>) {
        if std::env::var_os("FLEET51_NO_RUNTIME").is_some() {
            *self.runtime.lock().unwrap() = Runtime::Failed {
                message: "model engine disabled (FLEET51_NO_RUNTIME)".into(),
            };
            return;
        }
        tokio::task::spawn_blocking(move || {
            let d = self.clone();
            let report = move |r: Runtime| {
                *d.runtime.lock().unwrap() = r.clone();
                let _ = d.global.send(Live::Runtime(r));
            };
            match crate::runtime::ensure(&self.home, &report) {
                Ok(child) => {
                    *self.ollama.lock().unwrap() = child;
                    // No model is downloaded by itself: the app asks which one fits.
                    if self.bots().is_empty() {
                        if let Err(e) = self.create_bot("Fleet", "cloud", "green") {
                            eprintln!("fleet51: could not create the first bot: {e:#}");
                        }
                    }
                }
                Err(e) => report(Runtime::Failed {
                    message: format!("{e:#}"),
                }),
            }
        });
    }

    /// Stop serving: end the app's live streams, then let the server finish.
    pub fn shut_down(&self) {
        let _ = self.closing.send(true);
        self.stop.notify_one();
    }

    pub async fn suspend_all(&self) {
        let running: Vec<_> = self
            .sessions
            .read()
            .unwrap()
            .values()
            .filter(|s| s.is_running())
            .cloned()
            .collect();
        for s in &running {
            s.send(Cmd::Suspend);
        }
        for _ in 0..100 {
            if running.iter().all(|s| !s.is_running()) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

/// Check now and then whether the internet is reachable, for the app's Offline badge.
fn watch_network(d: Arc<Daemon>) {
    tokio::spawn(async move {
        loop {
            let online = tokio::task::spawn_blocking(internet_reachable)
                .await
                .unwrap_or(false);
            if d.online.swap(online, Ordering::SeqCst) != online {
                let _ = d.global.send(Live::Network { online });
            }
            tokio::time::sleep(Duration::from_secs(if online { 60 } else { 15 })).await;
        }
    });
}

fn internet_reachable() -> bool {
    if let Ok(v) = std::env::var("FLEET51_ONLINE") {
        return v != "0";
    }
    use std::net::{TcpStream, ToSocketAddrs};
    ["registry.ollama.ai:443", "github.com:443"]
        .iter()
        .any(|host| {
            host.to_socket_addrs()
                .ok()
                .and_then(|mut a| a.next())
                .is_some_and(|addr| {
                    TcpStream::connect_timeout(&addr, Duration::from_secs(4)).is_ok()
                })
        })
}

async fn hand_off(home: &Home, token: &str) -> u64 {
    let Some(prev) = read_info(home) else {
        return 1;
    };
    let next = prev.generation + 1;
    if prev.pid == std::process::id() || !pid_alive(prev.pid) {
        return next;
    }
    eprintln!(
        "fleet51: asking generation {} (pid {}) to hand off",
        prev.generation, prev.pid
    );
    let url = format!("{}/api/shutdown", prev.url);
    let auth = format!("Bearer {token}");
    let _ = tokio::task::spawn_blocking(move || {
        ureq::post(&url).header("Authorization", &auth).send_empty()
    })
    .await;
    for _ in 0..150 {
        if !pid_alive(prev.pid) {
            return next;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    eprintln!(
        "fleet51: generation {} did not exit; terminating it",
        prev.generation
    );
    kill_pid(prev.pid);
    next
}

pub async fn serve(home: Home, listen: &str) -> Result<()> {
    running_build();
    home.ensure()?;
    let token = home.token()?;
    let generation = hand_off(&home, &token).await;
    let listener = match tokio::net::TcpListener::bind(listen).await {
        Ok(l) => l,
        // Another program has the usual port. Fleet-51 finds itself through daemon.json (the
        // app, `fleet51 open`), so any free port works.
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            let host = listen.rsplit_once(':').map_or("127.0.0.1", |(h, _)| h);
            eprintln!("fleet51: {listen} is taken by another program; using a free port instead");
            tokio::net::TcpListener::bind(format!("{host}:0"))
                .await
                .with_context(|| format!("binding {host}:0"))?
        }
        Err(e) => return Err(e).with_context(|| format!("binding {listen}")),
    };
    let addr = listener.local_addr()?;
    let host = if addr.ip().is_unspecified() {
        "127.0.0.1".to_string()
    } else {
        addr.ip().to_string()
    };
    let url = format!("http://{host}:{}", addr.port());
    let info = DaemonInfo {
        pid: std::process::id(),
        generation,
        url: url.clone(),
        started: now_ms(),
    };
    std::fs::write(home.daemon_file(), serde_json::to_string_pretty(&info)?)?;

    let (global, _) = broadcast::channel(4096);
    let d = Arc::new(Daemon {
        home: home.clone(),
        generation,
        token: token.clone(),
        url: url.clone(),
        exe: std::env::current_exe()?,
        sessions: RwLock::new(HashMap::new()),
        global,
        stop: Notify::new(),
        closing: tokio::sync::watch::channel(false).0,
        pulls: Mutex::new(HashMap::new()),
        cancelled: Mutex::new(std::collections::HashSet::new()),
        runtime: Mutex::new(Runtime::Checking),
        ollama: Mutex::new(None),
        automations: crate::automations::Automations::load(&home),
        teams: crate::teams::Teams::load(&home),
        online: AtomicBool::new(true),
    });

    // Recover bots from their logs; anything that is not a bot (older developer sessions) is ignored.
    for entry in std::fs::read_dir(home.sessions())?.flatten() {
        let id = entry.file_name().to_string_lossy().to_string();
        let Ok(s) = Session::open(entry.path(), &id, d.global.clone()) else {
            continue;
        };
        let st = s.state();
        if st.profile.is_none() || st.archived {
            continue;
        }
        if st.status.is_live() {
            if let Some(pid) = st
                .pid
                .filter(|p| pid_alive(*p) && pid_belongs_to_session(*p, &id))
            {
                kill_pid(pid);
            }
            s.emit(Ev::Orphaned { generation });
        }
        let auto = s.state().should_auto_resume();
        d.sessions.write().unwrap().insert(id, s.clone());
        if auto {
            session::start(d.clone(), s.clone(), st.provider_session.clone());
        }
    }

    // Only one generation may run: exit if a newer one has taken over. And when an update has
    // replaced this program on disk (dragging a new Fleet-51.app over a running one), start the
    // new one, which takes over: an app left running in the background never has to restart.
    {
        let d = d.clone();
        let listen = listen.to_string();
        tokio::spawn(async move {
            let mut updating = false;
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if read_info(&d.home).is_some_and(|i| i.generation > d.generation) {
                    d.suspend_all().await;
                    d.shut_down();
                    return;
                }
                if !updating && d.exe.is_file() && build_id() != running_build() {
                    updating = true;
                    eprintln!("fleet51: a new version was installed; handing over to it");
                    let mut up = std::process::Command::new(&d.exe);
                    up.args(["up", "--listen", &listen])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null());
                    crate::home::no_window(&mut up);
                    let _ = up.spawn();
                }
            }
        });
    }

    println!("Fleet-51 daemon generation {generation} listening on {url}");
    println!("Open: {url}/?token={token}");
    d.clone().start_runtime();
    crate::automations::start(d.clone());
    crate::teams::start_watching(d.clone());
    watch_network(d.clone());
    let app = crate::server::router(d.clone());
    let d2 = d.clone();
    axum::serve(listener, app)
        .with_graceful_shutdown(async move { d2.stop.notified().await })
        .await?;
    if let Some(mut child) = d.ollama.lock().unwrap().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    if read_info(&home).is_some_and(|i| i.pid == std::process::id()) {
        let _ = std::fs::remove_file(home.daemon_file());
    }
    Ok(())
}
