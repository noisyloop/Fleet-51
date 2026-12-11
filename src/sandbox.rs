//! Running a bot's code safely. Commands run with the bot's folder as the only writable place, no
//! network, personal files hidden, a clean environment, a process/file-size cap and a time limit.
//! macOS uses its built-in sandbox (sandbox-exec); Linux uses bubblewrap (bwrap) when installed.
//! On Linux the whole disk is bound read-only so tools can run, but every place personal files
//! live (home folders, mounted and removable drives) is hidden behind tmpfs, and nested user
//! namespaces are disabled.
//! Windows has no sandbox here yet: there, Run code runs commands as a plain process in the bot's
//! folder (clean environment, time limit) and the user is told so before switching it on.
//! Anywhere else without a working sandbox, bots are not offered the tool at all.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

pub const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_OUTPUT: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    MacOs,
    Bwrap,
    /// Windows, not sandboxed: a plain process in the bot's folder, with the time limit.
    Unprotected,
}

/// How a bot's code would run if the user switches on Run code: in a sandbox, or on Windows
/// (which has none here yet) unprotected. `None`: bots can't run code on this computer.
pub fn for_code() -> Option<Kind> {
    available().or(if cfg!(windows) {
        Some(Kind::Unprotected)
    } else {
        None
    })
}

/// Which sandbox this computer has, checked once by actually running one.
pub fn available() -> Option<Kind> {
    static FOUND: std::sync::OnceLock<Option<Kind>> = std::sync::OnceLock::new();
    *FOUND.get_or_init(detect)
}

fn detect() -> Option<Kind> {
    if std::env::var_os("FLEET51_NO_SANDBOX").is_some() {
        return None;
    }
    let quiet = |mut c: Command| {
        c.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    if cfg!(target_os = "macos") {
        let mut c = Command::new("/usr/bin/sandbox-exec");
        c.args([
            "-p",
            "(version 1)(allow default)(deny network*)",
            "/usr/bin/true",
        ]);
        return quiet(c).then_some(Kind::MacOs);
    }
    // The probe uses the same security-critical flags the real sandbox does, so we never claim a
    // sandbox we can't actually build: --unshare-user plus --disable-userns (refuse the sandbox on
    // a kernel too old to turn off nested user namespaces).
    let mut c = Command::new("bwrap");
    c.args([
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--unshare-all",
        "--unshare-user",
        "--disable-userns",
        "--die-with-parent",
        "true",
    ]);
    quiet(c).then_some(Kind::Bwrap)
}

fn home() -> PathBuf {
    Some(crate::home::user_home())
        .and_then(|h| h.canonicalize().ok())
        .unwrap_or_else(|| PathBuf::from("/nonexistent"))
}

/// Quote a path for the macOS sandbox profile language.
fn sb_str(p: &Path) -> String {
    format!(
        "\"{}\"",
        p.display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    )
}

fn macos_profile(folder: &Path, extra_read: Option<&Path>) -> String {
    let (f, h) = (sb_str(folder), sb_str(&home()));
    let extra = extra_read
        .map(|p| format!("(allow file-read-data (literal {}))\n", sb_str(p)))
        .unwrap_or_default();
    // Later rules win: deny broadly, then allow the bot's folder back. Beyond files and network,
    // code must not reach other apps: no Apple Events (scripting Finder etc.), no LaunchServices
    // (`open` would start apps outside the sandbox), no clipboard, keychain or window server,
    // and no signals to processes outside the sandbox.
    format!(
        "(version 1)
(allow default)
(deny network*)
(deny file-write*)
(allow file-write* (subpath {f}) (literal \"/dev/null\") (literal \"/dev/zero\") (regex #\"^/dev/fd/\") (regex #\"^/dev/tty\"))
(deny file-read-data (subpath {h}))
(allow file-read-data (subpath {f}))
{extra}(deny appleevent-send)
(deny mach-lookup
  (global-name \"com.apple.coreservices.launchservicesd\")
  (global-name \"com.apple.lsd.mapdb\")
  (global-name \"com.apple.lsd.modifydb\")
  (global-name \"com.apple.pasteboard.1\")
  (global-name \"com.apple.SecurityServer\")
  (global-name \"com.apple.securityd.xpc\")
  (global-name \"com.apple.windowserver.active\")
  (global-name \"com.apple.coreservices.appleevents\"))
(deny process-exec (literal \"/usr/bin/open\") (literal \"/usr/bin/osascript\") (literal \"/usr/bin/pbcopy\") (literal \"/usr/bin/pbpaste\"))
(deny signal)
(allow signal (target same-sandbox))
(deny nvram*)
"
    )
}

/// Run `command` with `sh -c` inside the sandbox (on Windows, `cmd /c` unprotected), in `folder`.
/// Returns the exit code and output.
pub fn run(kind: Kind, folder: &Path, command: &str) -> Result<(Option<i32>, String)> {
    if kind == Kind::Unprotected {
        let cmd = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into());
        // /S: cmd takes everything between the outer quotes as the command line, as typed.
        let line = format!("\"{command}\"");
        return run_program(
            Some(kind),
            folder,
            Path::new(&cmd),
            &["/D", "/S", "/C", &line],
            None,
        );
    }
    // Cap how many processes and how large a single file the command can make, so a runaway (a
    // fork bomb, a disk-filling loop) can't take the whole computer down inside the time limit.
    // The limits are generous for ordinary scripts; `ulimit` failures are ignored so the command
    // still runs where a shell can't set them. The bot's folder size is bounded elsewhere (undo).
    let guarded = format!("ulimit -u 1024 2>/dev/null; ulimit -f 4194304 2>/dev/null; {command}");
    run_program(
        Some(kind),
        folder,
        Path::new("/bin/sh"),
        &["-c", &guarded],
        None,
    )
}

/// Run a program inside the sandbox (or, with no sandbox, as a plain child process with the same
/// clean environment and time limit). `extra_read` is one more file it may read, such as itself.
pub fn run_program(
    kind: Option<Kind>,
    folder: &Path,
    program: &Path,
    args: &[&str],
    extra_read: Option<&Path>,
) -> Result<(Option<i32>, String)> {
    let folder = folder.canonicalize()?;
    let tmp = folder.join(".tmp");
    std::fs::create_dir_all(&tmp)?;
    let mut cmd = match kind {
        None => {
            let mut c = Command::new(program);
            c.args(args);
            c
        }
        Some(Kind::Unprotected) => {
            let mut c = Command::new(program);
            // cmd.exe has its own quoting rules: pass its command line exactly as written.
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                for a in args {
                    c.raw_arg(a);
                }
            }
            #[cfg(not(windows))]
            c.args(args);
            c
        }
        Some(Kind::MacOs) => {
            let mut c = Command::new("/usr/bin/sandbox-exec");
            c.arg("-p").arg(macos_profile(&folder, extra_read));
            c.arg(program).args(args);
            c
        }
        Some(Kind::Bwrap) => {
            let mut c = Command::new("bwrap");
            c.args(["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"]);
            c.args(["--tmpfs", "/tmp"]);
            // /run holds the D-Bus session and display sockets: through them a program could ask
            // the desktop to start things outside the sandbox.
            c.args(["--tmpfs", "/run"]);
            // The whole disk is bound read-only so programs (python, compilers) can run, but that
            // also exposes every readable file on the computer. Hide the places personal files
            // live — other users' home folders, and mounted or removable drives — behind empty
            // tmpfs. System folders (/usr, /etc, …) stay readable because programs need them.
            // (/run/media, where removable drives often mount, is already hidden: /run is tmpfs.)
            for tree in ["/home", "/root", "/mnt", "/media", "/srv"] {
                let p = Path::new(tree);
                if p.exists() && !folder.starts_with(p) {
                    c.arg("--tmpfs").arg(tree);
                }
            }
            // Hide this user's home folder (and Fleet-51's own data), then put the bot's folder
            // back. Done after the trees above so the bot's folder is restored even when it lives
            // under one of them (for example ~/Fleet-51 under /home).
            let h = home();
            if h.is_dir() {
                c.arg("--tmpfs").arg(&h);
            }
            let data = crate::home::Home::resolve().root;
            if data.is_dir() && !folder.starts_with(&data) {
                c.arg("--tmpfs").arg(&data);
            }
            c.arg("--bind").arg(&folder).arg(&folder);
            if let Some(p) = extra_read {
                c.arg("--ro-bind").arg(p).arg(p);
            }
            // --disable-userns stops code inside the sandbox from creating its own (nested) user
            // namespaces, which would widen the kernel surface it can reach. It needs an explicit
            // --unshare-user (--unshare-all does not satisfy it).
            c.args([
                "--unshare-all",
                "--unshare-user",
                "--disable-userns",
                "--die-with-parent",
                "--new-session",
            ]);
            c.arg("--chdir").arg(&folder);
            c.arg(program).args(args);
            c
        }
    };
    // A clean environment. Windows programs also need a few system variables to start at all.
    let keep: Vec<(String, String)> = if cfg!(windows) {
        [
            "SystemRoot",
            "SystemDrive",
            "windir",
            "PATH",
            "PATHEXT",
            "COMSPEC",
        ]
        .iter()
        .filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v)))
        .collect()
    } else {
        vec![(
            "PATH".into(),
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin".into(),
        )]
    };
    crate::home::no_window(&mut cmd);
    cmd.current_dir(&folder)
        .env_clear()
        .envs(keep)
        .env("HOME", &folder)
        .env("TMPDIR", &tmp)
        .env("TEMP", &tmp)
        .env("TMP", &tmp)
        .env("LANG", "en_US.UTF-8")
        // Output arrives as it is printed, so a program stopped at the time limit still shows
        // what it did.
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().context("starting the sandbox")?;
    // Output is collected as it arrives, so a program left running in the background that keeps
    // the pipe open can't make Fleet-51 wait for it.
    let read = |r: Option<Box<dyn Read + Send>>| {
        let buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let b = buf.clone();
        std::thread::spawn(move || {
            if let Some(mut r) = r {
                let mut chunk = [0u8; 8192];
                while let Ok(n) = r.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    let mut b = b.lock().unwrap();
                    if b.len() < MAX_OUTPUT * 2 {
                        b.extend_from_slice(&chunk[..n]);
                    }
                }
            }
        });
        buf
    };
    let take = |b: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>| b.lock().unwrap().clone();
    let out = read(child.stdout.take().map(|r| Box::new(r) as _));
    let err = read(child.stderr.take().map(|r| Box::new(r) as _));
    let started = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        if started.elapsed() > TIMEOUT {
            // Windows: stop the whole tree, so programs it started don't keep running.
            #[cfg(windows)]
            {
                let mut k = Command::new("taskkill");
                k.args(["/T", "/F", "/PID", &child.id().to_string()])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                crate::home::no_window(&mut k);
                let _ = k.status();
            }
            #[cfg(unix)]
            {
                let _ = Command::new("kill")
                    .args(["-KILL", &format!("-{}", child.id())])
                    .status();
            }
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // Stop anything the command left running in the background, then give the readers a moment.
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", &format!("-{}", child.id())])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    std::thread::sleep(Duration::from_millis(100));
    let mut text = String::from_utf8_lossy(&take(&out)).to_string();
    let err = String::from_utf8_lossy(&take(&err)).to_string();
    if !err.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&err);
    }
    if text.len() > MAX_OUTPUT {
        let mut cut = MAX_OUTPUT;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n… [output truncated]");
    }
    match status {
        None => {
            bail!(
            "it was still running after {} seconds, so it was stopped. A server, an endless loop \
             or a program waiting for typed input does this. Test a server in one command that \
             starts it in the background, requests it and stops it (python3 app.py & sleep 2; \
             curl -s http://127.0.0.1:8000/; kill $!), and give input with a pipe \
             (printf 'yes\\n' | python3 app.py). Output so far:\n{}",
            TIMEOUT.as_secs(),
            if text.trim().is_empty() { "(none)" } else { &text }
        )
        }
        Some(s) => Ok((s.code(), text)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_can_write_only_inside_the_folder() {
        let Some(kind) = available() else {
            eprintln!("no sandbox on this computer; skipping");
            return;
        };
        let base = std::env::temp_dir().join(format!("fleet51-sbx-{}", std::process::id()));
        let folder = base.join("bot");
        std::fs::create_dir_all(&folder).unwrap();
        let (code, out) = run(kind, &folder, "echo hello > a.txt && cat a.txt").unwrap();
        assert_eq!(code, Some(0), "{out}");
        assert!(out.contains("hello"));
        // Refused (macOS) or written to a throwaway view of the disk (bubblewrap); never real.
        let _ = run(kind, &folder, "echo nope > ../outside.txt").unwrap();
        assert!(!base.join("outside.txt").exists());
        // A program left running in the background is stopped, and doesn't hold things up.
        let started = Instant::now();
        let (_, out) = run(
            kind,
            &folder,
            "(sleep 30; echo late > late.txt) & echo started",
        )
        .unwrap();
        assert!(out.contains("started"), "{out}");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "waited for the background program"
        );
        std::thread::sleep(Duration::from_secs(1));
        // Code can't reach other apps or the desktop session.
        if kind == Kind::MacOs {
            for cmd in [
                "osascript -e 'tell application \"Finder\" to get name'",
                "open -g -a TextEdit",
                "pbpaste",
            ] {
                let (code, out) = run(kind, &folder, cmd).unwrap();
                assert_ne!(code, Some(0), "{cmd} worked in the sandbox: {out}");
            }
        } else {
            let (_, out) = run(kind, &folder, "ls -A /run | wc -l").unwrap();
            assert_eq!(out.trim(), "0", "/run is visible in the sandbox");
            // Home folders are hidden behind tmpfs: no file anywhere under /home is readable
            // (the current user's own home remains only as an empty remount).
            if Path::new("/home").exists() {
                let (_, out) =
                    run(kind, &folder, "find /home -type f 2>/dev/null | wc -l").unwrap();
                assert_eq!(
                    out.trim(),
                    "0",
                    "files under /home are visible in the sandbox"
                );
            }
            // A bot can test a server it wrote: loopback works inside the sandbox (only the
            // outside world is cut off), started in the background and stopped in one command.
            if Command::new("python3").arg("--version").output().is_ok() {
                let (_, out) = run(
                    kind,
                    &folder,
                    "python3 -m http.server 8765 >/dev/null 2>&1 & sleep 1; python3 -c \"import urllib.request; print(urllib.request.urlopen('http://127.0.0.1:8765/').status)\"; kill $!",
                )
                .unwrap();
                assert!(out.contains("200"), "loopback server not reachable: {out}");
            }
            // A bot can test a server it wrote within one command: it listens and answers on
            // the sandbox's own loopback (nothing outside can reach it).
            if Path::new("/usr/bin/python3").exists() {
                let (_, out) = run(
                    kind,
                    &folder,
                    "python3 -m http.server 18451 --bind 127.0.0.1 >/dev/null 2>&1 & sleep 1; python3 -c \"import urllib.request; print(urllib.request.urlopen('http://127.0.0.1:18451/').status)\"; kill $!",
                )
                .unwrap();
                assert!(
                    out.contains("200"),
                    "a server could not be tested in the sandbox: {out}"
                );
            }
            // Code inside the sandbox can't create its own (nested) user namespace.
            let (code, _) = run(kind, &folder, "unshare -Ur true").unwrap();
            assert_ne!(code, Some(0), "nested user namespaces are allowed");
            // No internet, but a server can be started and requested on loopback in one
            // command, which is how bots are told to test one.
            if Command::new("python3").arg("-V").output().is_ok()
                && Command::new("curl").arg("-V").output().is_ok()
            {
                let (_, out) = run(
                    kind,
                    &folder,
                    "python3 -m http.server 8765 >/dev/null 2>&1 & sleep 1; \
                     curl -s -o /dev/null -w 'status %{http_code}' http://127.0.0.1:8765/; kill $!",
                )
                .unwrap();
                assert!(out.contains("status 200"), "server not reachable: {out}");
            }
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn windows_runs_code_unprotected_in_the_folder() {
        assert_eq!(for_code(), Some(Kind::Unprotected));
        let base = std::env::temp_dir().join(format!("fleet51-win-run-{}", std::process::id()));
        let folder = base.join("bot");
        std::fs::create_dir_all(&folder).unwrap();
        // Quotes reach cmd as typed; the command starts in the bot's folder.
        let (code, out) = run(
            Kind::Unprotected,
            &folder,
            r#"echo "hi there"> a.txt && type a.txt && cd"#,
        )
        .unwrap();
        assert_eq!(code, Some(0), "{out}");
        assert!(out.contains(r#""hi there""#), "{out}");
        assert!(folder.join("a.txt").is_file());
        let shown = out.lines().last().unwrap_or_default().to_lowercase();
        assert!(shown.ends_with("bot"), "{out}");
        let (code, _) = run(Kind::Unprotected, &folder, "exit 3").unwrap();
        assert_eq!(code, Some(3));
        let _ = std::fs::remove_dir_all(&base);
    }
}
