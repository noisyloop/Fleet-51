//! `fleet51 agent`: the bot behind each chat. It talks to a local Ollama model and speaks a small
//! JSON-lines protocol on stdio (Claude Code's stream-json shape), so the daemon gets explicit
//! prompt acknowledgements, resumable sessions, reasoning, tool events and token usage.
//!
//! A bot can only touch files inside its own folder: every path is resolved (following symlinks)
//! and checked against the folder before use, and code runs only inside the sandbox (see
//! sandbox.rs; on Windows, which has none yet, the user switches it on knowing that). Before a bot's first change in a reply its folder is copied aside for Undo.
//!
//! Replies are streamed from Ollama, so a slow model shows what it is doing (loading, reading,
//! thinking, writing) instead of looking stuck, and only a long silence counts as a failure.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};

const MAX_TOOL_OUTPUT: usize = 8000;

/// How long a model may take before its first word (loading it and reading the conversation can
/// take many minutes for a big model on a processor), and how long it may then go quiet.
const STREAM_TIMEOUTS: crate::ollama_http::Timeouts = crate::ollama_http::Timeouts {
    first: Duration::from_secs(20 * 60),
    idle: Duration::from_secs(5 * 60),
};

pub struct Opts {
    pub model: Option<String>,
    pub resume: Option<String>,
    pub state_dir: Option<PathBuf>,
    pub max_steps: usize,
    /// Let reasoning models think before answering; the reasoning is shown in the chat. Each
    /// message from the daemon says whether to think, so this is only the starting value.
    pub think: bool,
    /// Offer run_command (in a sandbox; on Windows, which has none yet, unprotected).
    pub run_code: bool,
    /// native | text | auto (native, falling back to text for models without tool calling)
    pub tool_mode: String,
}

fn out(v: Value) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{v}");
    let _ = o.flush();
}

/// The Ollama the daemon settled on, else Ollama's own OLLAMA_HOST convention.
pub fn ollama_root() -> String {
    if let Some(root) = crate::runtime::root() {
        return root;
    }
    let host = std::env::var("OLLAMA_HOST").unwrap_or_else(|_| "127.0.0.1:11434".into());
    let host = if host.starts_with("http") {
        host
    } else {
        format!("http://{host}")
    };
    host.trim_end_matches('/').to_string()
}

pub fn ollama_models() -> Result<Vec<String>> {
    let mut resp = ureq::get(&format!("{}/api/tags", ollama_root()))
        .call()
        .context("the model engine is not running yet")?;
    let v: Value = resp.body_mut().read_json()?;
    Ok(v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["name"].as_str().map(str::to_string))
        .collect())
}

fn tools(run: Option<crate::sandbox::Kind>) -> Value {
    let f = |name: &str, desc: &str, props: Value, req: &[&str]| {
        json!({"type": "function", "function": {"name": name, "description": desc,
            "parameters": {"type": "object", "properties": props, "required": req}}})
    };
    let mut t = json!([
        f(
            "list_files",
            "List files in your folder (or a subfolder).",
            json!({"path": {"type": "string"}}),
            &[]
        ),
        f(
            "read_file",
            "Read a text file from your folder.",
            json!({"path": {"type": "string"}}),
            &["path"]
        ),
        f(
            "search",
            "Search the files in your folder for a regular expression.",
            json!({"pattern": {"type": "string"}}),
            &["pattern"]
        ),
        f(
            "write_file",
            "Create or overwrite a file in your folder with the complete content.",
            json!({"path": {"type": "string"}, "content": {"type": "string"}}),
            &["path", "content"]
        ),
        f(
            "edit_file",
            "Replace one exact occurrence of old_text with new_text in a file.",
            json!({"path": {"type": "string"}, "old_text": {"type": "string"}, "new_text": {"type": "string"}}),
            &["path", "old_text", "new_text"]
        ),
    ]);
    if let Some(kind) = run {
        let about = if kind == crate::sandbox::Kind::Unprotected {
            "Run a Windows command (cmd) in your folder, for example to test code you wrote \
             (python app.py). It stops after 60 seconds. It is not sandboxed: only work with files \
             in your folder."
        } else {
            "Run a shell command (sh) in your folder, for example to test code you wrote \
             (python3 app.py). No internet, no typed input, stops after 60 seconds; only your \
             folder can be changed."
        };
        t.as_array_mut().expect("array").push(f(
            "run_command",
            about,
            json!({"command": {"type": "string"}}),
            &["command"],
        ));
    }
    t
}

const SYSTEM_PROMPT: &str =
    "You are a helpful assistant running privately on the user's own computer. \
You have a folder of your own and tools to list, read, search, create and edit files in it; you \
cannot touch anything outside it. Paths are relative to your folder (notes.md, src/app.py). Use \
the tools only when a request needs them; for ordinary questions and conversation, just answer. \
When you write code or a document for the user, save it in a file with write_file (the whole \
file, not a fragment) and say the file name, instead of only showing it in the chat. Be clear \
and concise.";

const RUN_PROMPT: &str = " You can also run commands in your folder with run_command (sh). \
When you write code, run it to check it works and fix any errors before saying it is done. \
There is no internet, so nothing can be installed: use the standard library. Nobody can type \
input: give programs their input with a pipe or arguments (printf '3\\n4\\n' | python3 calc.py). \
Each command stops after 60 seconds, so never just start a server: test it in one command that \
starts it in the background, requests it and stops it, like \
python3 app.py & sleep 2; curl -s http://127.0.0.1:8000/; kill $! \
The user can't open a server you start, so tell them the command to run it themselves.";
/// Windows, where commands aren't sandboxed yet.
const RUN_PROMPT_UNPROTECTED: &str =
    " You can also run Windows commands in your folder with run_command (60-second limit). They \
are not sandboxed, so only read and change files in your folder and never delete anything outside \
it. When you write code, run it to check it works before saying it is done.";

const DROPPED_NOTE: &str = "\n\n(Earlier parts of this conversation were left out to make room. \
Your files are unchanged: read them again when you need their exact contents.)";

/// Tools that change the folder; the first one in a reply takes an undo checkpoint.
const CHANGES_FILES: &[&str] = &["write_file", "edit_file", "run_command"];

/// Names models use for the tools they have, from habit or other apps.
fn tool_alias(name: &str) -> &str {
    match name {
        "create_file" | "save_file" | "write" | "new_file" | "file_write" => "write_file",
        "read" | "open_file" | "cat" | "view_file" | "file_read" => "read_file",
        "ls" | "list_dir" | "list_directory" | "list" | "dir" => "list_files",
        "replace" | "modify_file" | "update_file" | "str_replace" => "edit_file",
        "grep" | "find" | "search_files" => "search",
        "bash" | "shell" | "sh" | "execute" | "exec" | "run" | "run_shell" | "terminal"
        | "execute_command" | "run_code" | "python" => "run_command",
        other => other,
    }
}

/// The system message: the instructions, what running code means here, and (for models without
/// native tool calling) how to call tools in text.
fn system_prompt(sandbox: Option<crate::sandbox::Kind>, text_mode: bool, tools: &Value) -> String {
    let mut s = SYSTEM_PROMPT.to_string();
    match sandbox {
        Some(crate::sandbox::Kind::Unprotected) => s.push_str(RUN_PROMPT_UNPROTECTED),
        Some(_) => s.push_str(RUN_PROMPT),
        None => {}
    }
    if text_mode {
        s.push_str(&text_tools_prompt(tools));
    }
    s
}

/// The bot's folder as a confined handle: every file operation through it is resolved by the
/// operating system inside the folder, so a link swapped in at the last moment (for example by
/// code the bot left running) can't redirect a read or write outside it.
fn folder(root: &Path) -> Result<cap_std::fs::Dir> {
    Ok(cap_std::fs::Dir::open_ambient_dir(
        root,
        cap_std::ambient_authority(),
    )?)
}

/// `p` (already checked by safe_path) relative to the folder.
fn inside<'a>(root: &Path, p: &'a Path) -> Result<&'a Path> {
    p.strip_prefix(root)
        .map_err(|_| anyhow!("{} is outside your folder", p.display()))
}

/// Resolve a model-supplied path inside `root`, following symlinks, and refuse anything outside.
fn safe_path(root: &Path, p: &str) -> Result<PathBuf> {
    let outside = || {
        anyhow!("{p} is outside your folder; use a path inside it, relative to it, like notes.md")
    };
    let p = p.trim();
    let rel = Path::new(p).strip_prefix(root).unwrap_or(Path::new(p));
    if rel.is_absolute() {
        return Err(outside());
    }
    let joined = root.join(rel);
    // The deepest part of the path that exists decides where it really points.
    let mut existing = joined.as_path();
    let mut rest = Vec::new();
    while !existing.exists() {
        rest.push(existing.file_name().ok_or_else(outside)?.to_owned());
        existing = existing.parent().ok_or_else(|| anyhow!("bad path {p}"))?;
    }
    let mut real = existing.canonicalize()?;
    for part in rest.iter().rev() {
        real.push(part);
    }
    if !real.starts_with(root) {
        return Err(outside());
    }
    Ok(real)
}

fn clip(s: String) -> String {
    if s.len() <= MAX_TOOL_OUTPUT {
        return s;
    }
    let mut cut = MAX_TOOL_OUTPUT;
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}\n… [truncated {} bytes]", &s[..cut], s.len() - cut)
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if out.len() >= 400 {
            return;
        }
        let path = e.path();
        // Never follow links out of the folder while listing; skip hidden files.
        if path.is_symlink() || e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let shown = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        if path.is_dir() {
            out.push(format!("{shown}/"));
            walk(root, &path, out);
        } else {
            out.push(shown);
        }
    }
}

/// An argument as text, under its own name or one models often use instead. A JSON value where
/// text was expected (a model writing a .json file as an object) becomes its JSON text.
fn arg(a: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| match &a[*k] {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        v @ (Value::Object(_) | Value::Array(_)) => serde_json::to_string_pretty(v).ok(),
        v => Some(v.to_string()),
    })
}

const PATH: &[&str] = &["path", "file_path", "filepath", "filename", "file", "name"];

fn run_tool(
    root: &Path,
    sandbox: Option<crate::sandbox::Kind>,
    name: &str,
    a: &Value,
) -> Result<String> {
    let need = |keys: &[&str]| arg(a, keys).ok_or_else(|| anyhow!("missing argument {}", keys[0]));
    match name {
        "list_files" => {
            let p = safe_path(root, &arg(a, PATH).unwrap_or_default())?;
            if !p.is_dir() {
                bail!(
                    "{} is not a folder; list_files with no path lists your whole folder",
                    p.strip_prefix(root).unwrap_or(&p).display()
                );
            }
            let mut v = vec![];
            walk(root, &p, &mut v);
            Ok(if v.is_empty() {
                "(empty)".into()
            } else {
                v.join("\n")
            })
        }
        "read_file" => {
            let p = safe_path(root, &need(PATH)?)?;
            if p.is_dir() {
                bail!("that is a folder; use list_files to see what is in it");
            }
            if !p.exists() {
                bail!(
                    "{} does not exist; use list_files to see your files",
                    p.strip_prefix(root).unwrap_or(&p).display()
                );
            }
            Ok(clip(folder(root)?.read_to_string(inside(root, &p)?)?))
        }
        "search" => {
            let re = regex::Regex::new(&need(&["pattern", "query", "regex", "text"])?)?;
            let mut files = vec![];
            walk(root, root, &mut files);
            let dir = folder(root)?;
            let mut hits = vec![];
            for f in files.iter().filter(|f| !f.ends_with('/')) {
                let Ok(text) = dir.read_to_string(f) else {
                    continue;
                };
                for (i, l) in text.lines().enumerate() {
                    if re.is_match(l) {
                        hits.push(format!("{f}:{}: {}", i + 1, l.trim()));
                    }
                }
            }
            Ok(if hits.is_empty() {
                "no matches".into()
            } else {
                clip(hits.join("\n"))
            })
        }
        "write_file" => {
            let p = safe_path(root, &need(PATH)?)?;
            if p.is_dir() {
                bail!("that is a folder; give a file name inside it");
            }
            let rel = inside(root, &p)?;
            let dir = folder(root)?;
            if let Some(parent) = rel.parent().filter(|p| !p.as_os_str().is_empty()) {
                dir.create_dir_all(parent)?;
            }
            let content = need(&["content", "text", "contents", "data", "code", "body"])?;
            dir.write(rel, &content)?;
            mark_made_by_bot(&p);
            Ok(format!(
                "wrote {} ({} lines, {} bytes)",
                p.strip_prefix(root).unwrap_or(&p).display(),
                content.lines().count(),
                content.len()
            ))
        }
        "edit_file" => {
            let p = safe_path(root, &need(PATH)?)?;
            let rel = inside(root, &p)?;
            let dir = folder(root)?;
            let text = dir.read_to_string(rel)?;
            let old = need(&["old_text", "old", "old_string", "search", "find"])?;
            let new = arg(
                a,
                &["new_text", "new", "new_string", "replace", "replacement"],
            )
            .unwrap_or_default();
            match text.matches(&old).count() {
                0 => bail!("old_text not found; read the file again and copy the text exactly"),
                1 => {
                    dir.write(rel, text.replacen(&old, &new, 1))?;
                    mark_made_by_bot(&p);
                    Ok("edited".into())
                }
                n => bail!("old_text occurs {n} times; include more context"),
            }
        }
        "run_command" => {
            let kind = sandbox.ok_or_else(|| {
                anyhow!("running programs is switched off for you; the user can turn it on")
            })?;
            let (code, output) =
                crate::sandbox::run(kind, root, &need(&["command", "cmd", "code", "script"])?)?;
            let output = if output.trim().is_empty() {
                "(no output)".to_string()
            } else {
                output
            };
            Ok(clip(match code {
                Some(0) => output,
                Some(c) => format!("exit code {c}\n{output}"),
                None => format!("stopped by a signal\n{output}"),
            }))
        }
        other => {
            let mut have = vec![
                "list_files",
                "read_file",
                "search",
                "write_file",
                "edit_file",
            ];
            if sandbox.is_some() {
                have.push("run_command");
            }
            bail!(
                "there is no tool called {other}; the tools are {}",
                have.join(", ")
            )
        }
    }
}

/// Split a reply into (reasoning, answer). Some models put reasoning in <think> tags; some
/// templates open the tag themselves, so only the closing tag appears; a reply cut off while
/// thinking has only the opening one.
fn split_think(s: &str) -> (String, String) {
    let mut answer = s.to_string();
    let mut reasoning = Vec::new();
    while let (Some(a), Some(b)) = (answer.find("<think>"), answer.find("</think>")) {
        if b < a {
            break;
        }
        reasoning.push(answer[a + "<think>".len()..b].trim().to_string());
        answer.replace_range(a..b + "</think>".len(), "");
    }
    // "reasoning…</think> answer" (the opening tag was in the prompt).
    if let Some(b) = answer.find("</think>") {
        if !answer[..b].contains("<think>") {
            reasoning.push(answer[..b].trim().to_string());
            answer.replace_range(..b + "</think>".len(), "");
        }
    }
    // "<think> reasoning…" that never finished.
    if let Some(a) = answer.find("<think>") {
        if !answer[a..].contains("</think>") {
            reasoning.push(answer[a + "<think>".len()..].trim().to_string());
            answer.truncate(a);
        }
    }
    reasoning.retain(|r| !r.is_empty());
    (reasoning.join("\n\n"), answer.trim().to_string())
}

/// For models without native tool calling: describe the tools and ask for a JSON object.
fn text_tools_prompt(tools: &Value) -> String {
    let mut s = String::from(
        "\n\nTo use a tool, reply with ONLY one JSON object and nothing else, for example:\n\
         {\"tool\": \"read_file\", \"args\": {\"path\": \"notes.md\"}}\n\
         Write line breaks inside strings as \\n. You will get the result in the next message. \
         Use one tool per reply. When you are done, reply in plain text with no JSON.\nTools:",
    );
    for t in tools.as_array().into_iter().flatten() {
        let f = &t["function"];
        let params: Vec<String> = f["parameters"]["properties"]
            .as_object()
            .map(|p| p.keys().cloned().collect())
            .unwrap_or_default();
        s.push_str(&format!(
            "\n- {}({}): {}",
            f["name"].as_str().unwrap_or(""),
            params.join(", "),
            f["description"].as_str().unwrap_or("")
        ));
    }
    s
}

/// JSON as small models write it: raw line breaks and tabs inside strings (common when they
/// write code) are escaped so it parses. Text outside strings is left alone.
fn repair_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let (mut in_str, mut escaped) = (false, false);
    for c in s.chars() {
        if in_str {
            if escaped {
                escaped = false;
                out.push(c);
                continue;
            }
            match c {
                '\\' => {
                    escaped = true;
                    out.push(c);
                }
                '"' => {
                    in_str = false;
                    out.push(c);
                }
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        } else {
            if c == '"' {
                in_str = true;
            }
            out.push(c);
        }
    }
    out
}

/// A tool call's arguments: an object, or JSON text of one (repaired if need be). An error says
/// what was wrong, so the model can send the call again instead of silently losing its content.
fn parse_args(v: &Value) -> std::result::Result<Value, String> {
    match v {
        Value::Object(_) => Ok(v.clone()),
        Value::Null => Ok(json!({})),
        Value::String(s) if s.trim().is_empty() => Ok(json!({})),
        Value::String(s) => serde_json::from_str::<Value>(s)
            .or_else(|_| serde_json::from_str::<Value>(&repair_json(s)))
            .map_err(|e| e.to_string())
            .and_then(|v| {
                if v.is_object() {
                    Ok(v)
                } else {
                    Err("expected an object with named arguments".into())
                }
            }),
        _ => Err("expected an object with named arguments".into()),
    }
}

/// Find the first JSON object with a "tool" field anywhere in a reply (fenced or not).
fn parse_text_call(content: &str) -> Option<(String, Value)> {
    for (i, _) in content.match_indices('{') {
        for text in [content[i..].to_string(), repair_json(&content[i..])] {
            let mut it = serde_json::Deserializer::from_str(&text).into_iter::<Value>();
            if let Some(Ok(v)) = it.next() {
                if let Some(name) = v["tool"].as_str().or(v["name"].as_str()) {
                    let args = v
                        .get("args")
                        .or(v.get("arguments"))
                        .or(v.get("parameters"))
                        .cloned()
                        .unwrap_or(json!({}));
                    return Some((name.to_string(), args));
                }
            }
        }
    }
    None
}

/// What one request to the model asks for.
struct Ask<'a> {
    model: &'a str,
    /// The user wants reasoning.
    think: bool,
    /// Whether the model has a thinking mode (Ollama's "thinking" capability); `None` when an
    /// older Ollama doesn't say.
    thinks: Option<bool>,
    num_ctx: Option<u64>,
    tools: Option<&'a Value>,
}

/// Models that think unless told not to in the message itself (Qwen3's soft switch), for when
/// Ollama doesn't know the model can think (often a GGUF from Hugging Face).
fn soft_no_think(model: &str) -> bool {
    let m = model.to_ascii_lowercase();
    m.contains("qwen3") && !m.contains("qwen3-coder") && !m.contains("instruct-2507")
}

fn request_body(a: &Ask, messages: &[Value], stream: bool, send_think: bool) -> Value {
    let mut native: Vec<Value> = messages.iter().map(to_native).collect();
    let think = match a.thinks {
        // Ask for exactly what the user chose.
        Some(true) => Some(a.think),
        // A model without a thinking mode refuses `think: true`; say nothing, and switch off
        // models that think anyway the way they understand.
        Some(false) => {
            if !a.think && soft_no_think(a.model) {
                if let Some(last) = native.iter_mut().rev().find(|m| m["role"] == "user") {
                    let text = last["content"].as_str().unwrap_or_default().to_string();
                    last["content"] = json!(format!("{text}\n/no_think"));
                }
            }
            None
        }
        // An older Ollama: thinking is on by default for models that have it.
        None => (!a.think).then_some(false),
    };
    let mut body = json!({"model": a.model, "messages": native, "stream": stream,
        // A team's bots take turns, often on different models: keep each loaded between turns.
        "keep_alive": "30m"});
    if let Some(t) = a.tools {
        body["tools"] = t.clone();
    }
    if let (Some(t), true) = (think, send_think) {
        body["think"] = json!(t);
    }
    if let Some(n) = a.num_ctx {
        body["options"] = json!({"num_ctx": n});
    }
    body
}

/// Send the conversation to Ollama's native chat API, streamed, calling `progress` with what the
/// model is doing ("reading", "thinking", "writing", "tool") and the text so far. Unlike the
/// OpenAI-compatible endpoint it takes a context size: without one Ollama uses 4K tokens on most
/// computers, which the instructions, tools, history and reasoning fill quickly, and replies stop
/// part way through. Messages are kept (and saved) in the OpenAI shape; the reply is turned back
/// into it too.
fn chat(a: &Ask, messages: &[Value], progress: &mut dyn FnMut(&str, &str)) -> Result<Value> {
    let r = chat_once(a, messages, true, progress);
    match r {
        // A model whose thinking mode Ollama got wrong: ask again without choosing.
        Err(e) if e.to_string().contains("does not support thinking") => {
            chat_once(a, messages, false, progress)
        }
        r => r,
    }
}

fn chat_once(
    a: &Ask,
    messages: &[Value],
    send_think: bool,
    progress: &mut dyn FnMut(&str, &str),
) -> Result<Value> {
    let url = format!("{}/api/chat", ollama_root());
    if !crate::ollama_http::supported(&url) {
        return chat_blocking(&url, &request_body(a, messages, false, send_think));
    }
    let body = request_body(a, messages, true, send_think);
    let (mut content, mut thinking, mut calls, mut end) = (
        String::new(),
        String::new(),
        Vec::<Value>::new(),
        Value::Null,
    );
    progress("reading", "");
    crate::ollama_http::post_lines(&url, &body, STREAM_TIMEOUTS, |line| {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return Ok(());
        };
        if let Some(e) = crate::ollama_http::error_text(&v) {
            bail!("{e}");
        }
        let m = &v["message"];
        if let Some(t) = m["thinking"].as_str() {
            thinking.push_str(t);
        }
        if let Some(t) = m["content"].as_str() {
            content.push_str(t);
        }
        if let Some(c) = m["tool_calls"].as_array() {
            calls.extend(c.iter().cloned());
        }
        if v["done"] == true {
            end = v;
        }
        // What to show while it works: an unfinished <think> block in the text is reasoning.
        let open_think = content.contains("<think>") && !content.contains("</think>");
        let answer = content.rsplit("</think>").next().unwrap_or(&content);
        if !calls.is_empty() {
            progress("tool", "");
        } else if !open_think && !answer.trim().is_empty() {
            progress("writing", answer);
        } else if open_think {
            progress("thinking", content.rsplit("<think>").next().unwrap_or(""));
        } else if !thinking.is_empty() {
            progress("thinking", &thinking);
        }
        Ok(())
    })?;
    if end.is_null() {
        bail!("the model engine stopped part way through the reply; the model may have crashed it");
    }
    let mut message = json!({"content": content});
    if !thinking.is_empty() {
        message["thinking"] = json!(thinking);
    }
    if !calls.is_empty() {
        message["tool_calls"] = json!(calls);
    }
    Ok(from_native(&json!({
        "message": message,
        "done_reason": end["done_reason"],
        "prompt_eval_count": end["prompt_eval_count"],
        "eval_count": end["eval_count"],
    })))
}

/// For an Ollama this can't stream from (https): one request, the whole reply at once.
fn chat_blocking(url: &str, body: &Value) -> Result<Value> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30 * 60)))
        .build()
        .into();
    let mut resp = agent.post(url).send_json(body).map_err(|e| {
        // Not only "not started": a model that crashes the engine drops the connection too.
        anyhow!("lost contact with the model engine ({e}); it may still be starting, or the model crashed it")
    })?;
    let status = resp.status();
    let body: Value = resp.body_mut().read_json().unwrap_or(Value::Null);
    if !status.is_success() {
        bail!(
            "{}",
            crate::ollama_http::error_text(&body).unwrap_or_else(|| "request failed".into())
        );
    }
    Ok(from_native(&body))
}

/// Say hello to a model once, the way a chat would (same context rules), to see whether it runs
/// here. Returns its short reply and how many seconds it took.
pub fn test_model(model: &str) -> Result<(String, f64)> {
    let info = show(model);
    let started = Instant::now();
    let messages = [json!({"role": "user", "content": "Say hello in one short sentence."})];
    let ask = Ask {
        model,
        think: false,
        thinks: thinks(&info),
        num_ctx: context_size(&info),
        tools: None,
    };
    let reply = chat(&ask, &messages, &mut |_, _| {})?;
    let (_, text) = split_think(
        reply["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default(),
    );
    Ok((text, started.elapsed().as_secs_f64()))
}

/// One message in Ollama's native shape: images as base64, tool call arguments as objects.
fn to_native(m: &Value) -> Value {
    let mut n = json!({"role": m["role"], "content": ""});
    match &m["content"] {
        Value::Array(parts) => {
            let text: Vec<&str> = parts.iter().filter_map(|p| p["text"].as_str()).collect();
            n["content"] = json!(text.join("\n"));
            let images: Vec<&str> = parts
                .iter()
                .filter_map(|p| p["image_url"]["url"].as_str())
                .filter_map(|u| u.split_once(";base64,").map(|(_, b64)| b64))
                .collect();
            if !images.is_empty() {
                n["images"] = json!(images);
            }
        }
        Value::String(s) => n["content"] = json!(s),
        _ => {}
    }
    if let Some(calls) = m["tool_calls"].as_array() {
        let calls: Vec<Value> = calls
            .iter()
            .map(|c| {
                let args = parse_args(&c["function"]["arguments"]).unwrap_or(json!({}));
                json!({"id": c["id"], "function": {"name": c["function"]["name"], "arguments": args}})
            })
            .collect();
        n["tool_calls"] = json!(calls);
    }
    if m["role"] == "tool" {
        n["tool_name"] = m["name"].clone();
        n["tool_call_id"] = m["tool_call_id"].clone();
    }
    n
}

/// A native reply in the OpenAI shape the rest of the agent reads.
fn from_native(r: &Value) -> Value {
    let m = &r["message"];
    let mut message =
        json!({"role": "assistant", "content": m["content"].as_str().unwrap_or_default()});
    if let Some(t) = m["thinking"].as_str().filter(|t| !t.is_empty()) {
        message["reasoning"] = json!(t);
    }
    if let Some(calls) = m["tool_calls"].as_array().filter(|c| !c.is_empty()) {
        message["tool_calls"] = json!(calls);
    }
    json!({
        "choices": [{"message": message, "finish_reason": r["done_reason"].as_str().unwrap_or("stop")}],
        "usage": {"prompt_tokens": r["prompt_eval_count"], "completion_tokens": r["eval_count"]},
    })
}

/// What Ollama reports about a model (capabilities, context length).
pub fn show(model: &str) -> Value {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    agent
        .post(&format!("{}/api/show", ollama_root()))
        .send_json(json!({"model": model}))
        .ok()
        .and_then(|mut r| r.body_mut().read_json::<Value>().ok())
        .unwrap_or(Value::Null)
}

/// Whether a model has a thinking mode, if Ollama says (older versions don't list capabilities).
pub fn thinks(info: &Value) -> Option<bool> {
    info["capabilities"]
        .as_array()
        .map(|c| c.iter().any(|x| x == "thinking"))
}

/// How many tokens of conversation to give a model: as much as this computer's memory
/// comfortably holds, never more than the model was made for. An OLLAMA_CONTEXT_LENGTH the user
/// set themselves wins.
pub fn context_size(info: &Value) -> Option<u64> {
    if std::env::var("OLLAMA_CONTEXT_LENGTH").is_ok_and(|v| !v.trim().is_empty()) {
        return None;
    }
    let wanted = match crate::runtime::memory_gb() {
        Some(gb) if gb >= 24 => 32768,
        Some(gb) if gb >= 12 => 16384,
        _ => 8192,
    };
    let trained = info["model_info"]
        .as_object()
        .and_then(|i| {
            i.iter()
                .find(|(k, _)| k.ends_with(".context_length"))
                .and_then(|(_, v)| v.as_u64())
        })
        .filter(|&n| n > 0);
    Some(trained.map_or(wanted, |t| t.min(wanted)))
}

// ---- Keeping the conversation within the model's context ---------------------------------------
// Ollama silently drops the start of a conversation that is too long for the context, and a long
// one is slow to read on every turn (a team's bots grow theirs quickly). So the bot sends what
// fits: old tool output and file contents are shortened first, then the oldest exchanges are
// left out. The full conversation is still saved.

/// Roughly how many tokens a message takes (about 3 characters each, on the safe side).
fn approx_tokens(m: &Value) -> usize {
    let mut n = match &m["content"] {
        Value::String(s) => s.len(),
        Value::Array(parts) => parts
            .iter()
            .map(|p| {
                p["text"].as_str().map_or(0, str::len)
                    + if p["image_url"].is_object() { 3000 } else { 0 }
            })
            .sum(),
        _ => 0,
    };
    if let Some(c) = m.get("tool_calls") {
        n += c.to_string().len();
    }
    n / 3 + 4
}

/// A message the user (or a team, or an automation) sent, which starts an exchange.
fn starts_exchange(m: &Value) -> bool {
    m["role"] == "user" && m["fleet51_tool"] != true
}

fn is_tool_result(m: &Value) -> bool {
    m["role"] == "tool" || m["fleet51_tool"] == true
}

fn shorten_text(s: &str, keep: usize, what: &str) -> Option<String> {
    if s.len() <= keep * 2 {
        return None;
    }
    let mut cut = keep;
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    Some(format!(
        "{}… [{} more characters of {what} left out to save room]",
        &s[..cut],
        s.len() - cut
    ))
}

/// Shorten a message from an earlier exchange: tool output, file contents in tool calls, very
/// long replies.
fn shorten_old(m: &mut Value) {
    if is_tool_result(m) {
        if let Some(s) = m["content"]
            .as_str()
            .and_then(|s| shorten_text(s, 300, "output"))
        {
            m["content"] = json!(s);
        }
        return;
    }
    if m["role"] != "assistant" {
        return;
    }
    if let Some(s) = m["content"]
        .as_str()
        .and_then(|s| shorten_text(s, 2000, "this reply"))
    {
        m["content"] = json!(s);
    }
    if let Some(calls) = m["tool_calls"].as_array_mut() {
        for c in calls {
            let Ok(mut args) = parse_args(&c["function"]["arguments"]) else {
                continue;
            };
            let mut changed = false;
            for k in ["content", "new_text", "old_text"] {
                if let Some(s) = args[k].as_str().filter(|s| s.len() > 600) {
                    args[k] = json!(format!("[{} characters, left out to save room]", s.len()));
                    changed = true;
                }
            }
            if changed {
                c["function"]["arguments"] = args;
            }
        }
    }
}

/// The messages to send: the system message, then as many of the latest exchanges as fit in
/// `budget` tokens. Returns them and how many exchanges were left out.
fn fit_history(messages: &[Value], budget: usize) -> (Vec<Value>, usize) {
    let (sys, rest) = match messages.first() {
        Some(m) if m["role"] == "system" => (Some(m), &messages[1..]),
        _ => (None, messages),
    };
    let mut starts: Vec<usize> = std::iter::once(0)
        .chain((0..rest.len()).filter(|&i| starts_exchange(&rest[i])))
        .collect();
    starts.dedup();
    let current = *starts.last().unwrap_or(&0);
    let mut kept: Vec<Value> = rest.to_vec();
    for m in kept.iter_mut().take(current) {
        shorten_old(m);
    }
    let sys_tokens =
        sys.map_or(0, approx_tokens) + approx_tokens(&json!({"content": DROPPED_NOTE}));
    let size = |v: &[Value]| sys_tokens + v.iter().map(approx_tokens).sum::<usize>();
    let mut from = 0;
    let mut dropped = 0;
    for &s in starts.iter().skip(1) {
        if size(&kept[from..]) <= budget {
            break;
        }
        from = s;
        dropped += 1;
    }
    let mut kept = kept.split_off(from);
    // Still too long (one exchange with a lot of tool output): shorten its earlier results.
    if size(&kept) > budget {
        let n = kept.len();
        for m in kept.iter_mut().take(n.saturating_sub(2)) {
            if is_tool_result(m) {
                if let Some(s) = m["content"]
                    .as_str()
                    .and_then(|s| shorten_text(s, 600, "output"))
                {
                    m["content"] = json!(s);
                }
            }
        }
    }
    let mut out = Vec::with_capacity(kept.len() + 1);
    if let Some(s) = sys {
        let mut s = s.clone();
        if dropped > 0 {
            let text = s["content"].as_str().unwrap_or_default().to_string();
            s["content"] = json!(text + DROPPED_NOTE);
        }
        out.push(s);
    }
    out.extend(kept);
    (out, dropped)
}

/// Tokens of conversation to send: the context, less room for the reply (more when thinking)
/// and for the tool descriptions.
fn history_budget(num_ctx: Option<u64>, tools: Option<&Value>, think: bool) -> usize {
    let ctx = num_ctx
        .or_else(|| {
            std::env::var("OLLAMA_CONTEXT_LENGTH")
                .ok()
                .and_then(|v| v.trim().parse().ok())
        })
        .unwrap_or(4096) as usize;
    let reserve = (ctx / if think { 3 } else { 4 }).max(1024);
    let tools = tools.map_or(0, |t| t.to_string().len() / 3);
    ctx.saturating_sub(reserve + tools).max(1024)
}

fn say(session: &str, block: Value) {
    out(
        json!({"type": "assistant", "session_id": session, "message": {"role": "assistant", "content": [block]}}),
    );
}

/// Tells the daemon what the bot is doing while a reply is on its way. Not saved: the app shows
/// it under the chat until the reply arrives.
struct Progress {
    session: String,
    phase: String,
    last: Instant,
}

impl Progress {
    fn report(&mut self, phase: &str, text: &str) {
        let same = phase == self.phase;
        if same && self.last.elapsed() < Duration::from_millis(400) {
            return;
        }
        self.phase = phase.to_string();
        self.last = Instant::now();
        let chars = text.chars().count();
        let preview: String = text.chars().skip(chars.saturating_sub(500)).collect();
        out(
            json!({"type": "system", "subtype": "progress", "session_id": self.session,
            "phase": phase, "chars": chars, "preview": preview}),
        );
    }
}

/// Whether Ollama has `model` loaded right now (if it can't say, assume so).
fn is_loaded(model: &str) -> bool {
    let loaded = crate::hardware::loaded_models();
    let with_tag = if model.contains(':') {
        model.to_string()
    } else {
        format!("{model}:latest")
    };
    loaded.is_empty() && !engine_answers()
        || loaded.iter().any(|(n, _, _)| *n == model || *n == with_tag)
}

fn engine_answers() -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(2)))
        .build()
        .into();
    agent
        .get(&format!("{}/api/ps", ollama_root()))
        .call()
        .is_ok()
}

/// A short description of a tool call while it runs.
fn doing(name: &str, args: &Value) -> String {
    let what = arg(args, &["command", "cmd"])
        .or_else(|| arg(args, PATH))
        .or_else(|| arg(args, &["pattern"]))
        .unwrap_or_default();
    let what: String = what.chars().take(160).collect();
    match name {
        "run_command" => format!("Running {what}"),
        "write_file" => format!("Writing {what}"),
        "edit_file" => format!("Editing {what}"),
        "read_file" => format!("Reading {what}"),
        "search" => format!("Searching for {what}"),
        _ => format!(
            "Looking at {}",
            if what.is_empty() { "the folder" } else { &what }
        ),
    }
}

/// On macOS, tag a file a bot wrote the way downloads are tagged, so macOS asks before opening
/// it if it turns out to be a script or app.
fn mark_made_by_bot(path: &Path) {
    if cfg!(target_os = "macos") {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = std::process::Command::new("/usr/bin/xattr")
            .args([
                "-s",
                "-w",
                "com.apple.quarantine",
                &format!("0082;{secs:x};Fleet-51;"),
            ])
            .arg(path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

/// Whether a model accepts images (Ollama reports a "vision" capability).
fn can_see(info: &Value) -> bool {
    info["capabilities"]
        .as_array()
        .is_some_and(|c| c.iter().any(|x| x == "vision"))
}

/// The line added to a message that comes with files.
fn attachment_note(root: &Path, names: &[String], has_images: bool, sees: bool) -> String {
    let described: Vec<String> = names
        .iter()
        .map(|n| {
            let text = format!("{n}.txt");
            if root.join(&text).is_file() {
                format!("{n} (its text is in {text})")
            } else {
                n.clone()
            }
        })
        .collect();
    let mut note = format!(
        "[The user added these files to your folder: {}. Read them with your tools as needed.]",
        described.join(", ")
    );
    if has_images && !sees {
        note.push_str(
            " [This model can't see images. If the request needs the picture, say so and suggest \
             switching this bot to a model that can see, such as gemma4 or qwen2.5vl.]",
        );
    }
    note
}

/// How an automation's instructions reach the bot: framed as a task the user set up, to carry out
/// now without asking questions.
fn automation_prompt(name: &str, instructions: &str) -> String {
    format!(
        "[Automation \"{name}\": a task the user scheduled earlier, running now on its own. The user \
         is not here to answer questions, so do exactly what the instructions say and reply with \
         the result only.]\n\n{instructions}"
    )
}

/// Copy the folder aside before the bot changes it, and tell the daemon so the chat offers Undo.
fn checkpoint(root: &Path, state_dir: Option<&Path>, session: &str) {
    let Some(dir) = state_dir.map(|d| d.join("checkpoints")) else {
        return;
    };
    let id = format!("{}", crate::home::now_ms());
    match crate::checkpoints::snapshot(root, &dir.join(&id)) {
        Ok(()) => {
            crate::checkpoints::prune(&dir);
            out(
                json!({"type": "system", "subtype": "checkpoint", "session_id": session, "id": id}),
            );
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(dir.join(&id));
            out(
                json!({"type": "system", "subtype": "checkpoint_failed", "session_id": session, "message": format!("Undo is not available for this reply: {e}")}),
            );
        }
    }
}

pub fn run(o: Opts) -> Result<()> {
    let root = std::env::current_dir()?.canonicalize()?;
    let session = o
        .resume
        .clone()
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let state_file = o
        .state_dir
        .as_ref()
        .map(|d| d.join(format!("agent-{session}.json")));
    let mut messages: Vec<Value> = state_file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| vec![json!({"role": "system", "content": SYSTEM_PROMPT})]);
    let sandbox = if o.run_code {
        crate::sandbox::for_code()
    } else {
        None
    };
    let tools = tools(sandbox);
    let mut text_mode = o.tool_mode == "text";
    // The instructions are rebuilt every start, so Run code (and newer instructions after an
    // update) take effect in a conversation that is already going.
    let set_system = |messages: &mut Vec<Value>, text_mode: bool| {
        let sys = json!({"role": "system", "content": system_prompt(sandbox, text_mode, &tools)});
        match messages.first_mut() {
            Some(m) if m["role"] == "system" => *m = sys,
            _ => messages.insert(0, sys),
        }
    };
    set_system(&mut messages, text_mode);
    let mut started = false;
    let mut progress = Progress {
        session: session.clone(),
        phase: String::new(),
        last: Instant::now(),
    };

    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if msg["type"] != "user" {
            continue;
        }
        let text = match &msg["message"]["content"] {
            Value::String(s) => s.clone(),
            Value::Array(b) => b
                .iter()
                .filter_map(|x| x["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            _ => continue,
        };
        // The daemon says, with every message, whether to think: switching Think doesn't
        // interrupt a reply on its way.
        let think = msg["think"].as_bool().unwrap_or(o.think);
        out(
            json!({"type": "user", "message": msg["message"], "session_id": session, "isReplay": true}),
        );
        // Resolve the model per message: the engine may have come up after this process started.
        let model = match o.model.clone().filter(|m| !m.is_empty()) {
            Some(m) => Ok(m),
            None => ollama_models().and_then(|m| {
                m.into_iter()
                    .next()
                    .ok_or_else(|| anyhow!("no model is downloaded yet"))
            }),
        };
        let model = match model {
            Ok(m) => m,
            Err(e) => {
                out(
                    json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "session_id": session, "result": e.to_string()}),
                );
                continue;
            }
        };
        if !started {
            started = true;
            out(
                json!({"type": "system", "subtype": "init", "session_id": session, "model": model}),
            );
        }
        // An automation runs as a standalone task: just the instructions, not the whole chat, so
        // small models do what it says instead of carrying on the conversation.
        let automation = msg["automation"].as_str().map(str::to_string);
        let chat_history = automation.as_ref().map(|_| {
            let system = messages
                .first()
                .cloned()
                .unwrap_or(json!({"role": "system", "content": SYSTEM_PROMPT}));
            std::mem::replace(&mut messages, vec![system])
        });
        let text = match &automation {
            Some(name) => automation_prompt(name, &text),
            None => text,
        };
        // Files the user added with this message: say where they are, and show images to
        // models that can see.
        let attached: Vec<String> = msg["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(crate::files::clean_name))
            .filter(|n| root.join(n).is_file())
            .collect();
        let images = crate::files::image_urls(&root, &attached);
        let info = show(&model);
        let num_ctx = context_size(&info);
        let sees = !images.is_empty() && can_see(&info);
        let text = if attached.is_empty() {
            text
        } else {
            format!(
                "{text}\n\n{}",
                attachment_note(&root, &attached, !images.is_empty(), sees)
            )
        };
        if sees {
            let mut parts = vec![json!({"type": "text", "text": text})];
            parts.extend(
                images
                    .iter()
                    .map(|u| json!({"type": "image_url", "image_url": {"url": u}})),
            );
            messages.push(json!({"role": "user", "content": parts}));
        } else {
            messages.push(json!({"role": "user", "content": text}));
        }
        let user_at = messages.len() - 1;
        let (mut tin, mut tout) = (0u64, 0u64);
        let mut last = String::new();
        let mut error: Option<String> = None;
        let mut checkpointed = false;
        let mut dropped_said = false;
        // The same call made again and again: the model is going round in circles.
        let mut repeats: HashMap<String, u32> = HashMap::new();
        progress.phase.clear();
        for step in 0..o.max_steps {
            if !is_loaded(&model) {
                progress.report("loading", "");
            }
            let mut ask = Ask {
                model: &model,
                think,
                thinks: thinks(&info),
                num_ctx,
                tools: (!text_mode).then_some(&tools),
            };
            let (send, dropped) = fit_history(&messages, history_budget(num_ctx, ask.tools, think));
            if dropped > 0 && !dropped_said {
                dropped_said = true;
                out(
                    json!({"type": "system", "subtype": "notice", "level": "info", "session_id": session, "message": format!("This conversation is longer than {model} can hold, so the oldest {dropped} exchange{} were left out of this reply. Clear the chat for a fresh start.", if dropped == 1 { "" } else { "s" })}),
                );
            }
            let mut report = |phase: &str, t: &str| progress.report(phase, t);
            let mut reply = chat(&ask, &send, &mut report);
            if let Err(e) = &reply {
                if !text_mode
                    && o.tool_mode == "auto"
                    && e.to_string().contains("does not support tools")
                {
                    text_mode = true;
                    set_system(&mut messages, true);
                    ask.tools = None;
                    let (send, _) = fit_history(&messages, history_budget(num_ctx, None, think));
                    reply = chat(&ask, &send, &mut report);
                }
            }
            // Some models (often GGUFs from Hugging Face) fail to compute at a large context
            // size. Try once more with a small one before giving up.
            if let Err(e) = &reply {
                let s = e.to_string();
                if (s.contains("Compute error") || s.contains("llama-server"))
                    && num_ctx.is_none_or(|n| n > 4096)
                {
                    ask.num_ctx = Some(4096);
                    let (send, _) =
                        fit_history(&messages, history_budget(Some(4096), ask.tools, think));
                    reply = chat(&ask, &send, &mut report);
                }
            }
            let body = match reply {
                Ok(b) => b,
                Err(e) => {
                    error = Some(e.to_string());
                    break;
                }
            };
            tin += body["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
            tout += body["usage"]["completion_tokens"].as_u64().unwrap_or(0);
            let m = &body["choices"][0]["message"];
            let raw = m["content"].as_str().unwrap_or_default();
            let (inline_reasoning, answer) = split_think(raw);
            let reasoning = m["reasoning"]
                .as_str()
                .or(m["reasoning_content"].as_str())
                .filter(|r| !r.trim().is_empty())
                .unwrap_or(&inline_reasoning)
                .trim()
                .to_string();
            if !reasoning.is_empty() {
                say(&session, json!({"type": "thinking", "thinking": reasoning}));
            }
            let mut calls = m["tool_calls"].as_array().cloned().unwrap_or_default();
            let text_call = if text_mode {
                parse_text_call(&answer)
            } else {
                None
            };
            if let Some((name, args)) = &text_call {
                calls = vec![
                    json!({"id": format!("call_{step}"), "function": {"name": name, "arguments": args}}),
                ];
            }
            // A JSON tool call is not prose; do not show it as the bot's message.
            let content = if text_call.is_some() {
                String::new()
            } else {
                answer.clone()
            };
            if !content.is_empty() {
                last = content.clone();
                say(&session, json!({"type": "text", "text": content}));
            }
            if body["choices"][0]["finish_reason"] == "length" {
                out(
                    json!({"type": "system", "subtype": "notice", "session_id": session, "message": "This reply was cut off: the model ran out of room. Ask it to continue, or clear the chat to free up space."}),
                );
            }
            // Reasoning isn't kept: it would fill the context on every later turn.
            if text_mode {
                messages.push(json!({"role": "assistant", "content": answer}));
            } else {
                let mut assistant = json!({"role": "assistant", "content": content});
                if !calls.is_empty() {
                    assistant["tool_calls"] = json!(calls);
                }
                messages.push(assistant);
            }
            if calls.is_empty() {
                break;
            }
            for (i, c) in calls.iter().enumerate() {
                let id = c["id"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("call_{step}_{i}"));
                let called = c["function"]["name"].as_str().unwrap_or("unknown");
                let name = tool_alias(called);
                let args = parse_args(&c["function"]["arguments"]);
                say(
                    &session,
                    json!({"type": "tool_use", "id": id, "name": name, "input": args.clone().unwrap_or(json!({}))}),
                );
                let result = match &args {
                    Err(e) => format!(
                        "error: the arguments for {called} were not valid JSON ({e}). Send the \
                         call again with valid JSON; write line breaks inside strings as \\n."
                    ),
                    Ok(a) => {
                        let key = format!("{name} {a}");
                        let n = repeats.entry(key).or_insert(0);
                        *n += 1;
                        if *n > 2 {
                            "error: you already made this exact call twice in this reply and \
                             got the same result. Do something different, or give your answer."
                                .to_string()
                        } else {
                            if CHANGES_FILES.contains(&name) && !checkpointed {
                                checkpointed = true;
                                checkpoint(&root, o.state_dir.as_deref(), &session);
                            }
                            progress.report("tool", &doing(name, a));
                            run_tool(&root, sandbox, name, a)
                                .unwrap_or_else(|e| format!("error: {e}"))
                        }
                    }
                };
                if text_mode {
                    messages.push(
                        json!({"role": "user", "fleet51_tool": true, "content": format!("Result of {name}:\n{result}")}),
                    );
                } else {
                    messages.push(json!({"role": "tool", "tool_call_id": id, "name": called, "content": result}));
                }
            }
            if step + 1 == o.max_steps {
                last = format!(
                    "stopped after {} steps without finishing. Ask it to carry on, or break the \
                     task into smaller parts.",
                    o.max_steps
                );
                say(&session, json!({"type": "text", "text": last}));
            }
        }
        // Images are sent once; the saved conversation keeps just the text.
        if sees {
            if let Some(m) = messages.get_mut(user_at) {
                m["content"] = json!(text);
            }
        }
        // Keep the automation's instructions and final answer in the chat's memory, so you can
        // ask the bot about it afterwards.
        if let Some(mut history) = chat_history {
            history.push(json!({"role": "user", "content": text}));
            if !last.is_empty() {
                history.push(json!({"role": "assistant", "content": last}));
            }
            messages = history;
        }
        if let Some(f) = &state_file {
            let _ = std::fs::write(f, serde_json::to_string(&messages).unwrap_or_default());
        }
        let usage = json!({"input_tokens": tin, "output_tokens": tout});
        match error {
            Some(e) => out(
                json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "session_id": session, "result": e, "usage": usage}),
            ),
            None => out(
                json!({"type": "result", "subtype": "success", "is_error": false, "session_id": session, "result": last, "usage": usage}),
            ),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside_the_folder_even_through_symlinks() {
        let base = std::env::temp_dir().join(format!("fleet51-safe-{}", std::process::id()));
        let root = base.join("bot");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        assert!(safe_path(&root, "../etc/passwd").is_err());
        assert!(safe_path(&root, "/etc/passwd").is_err());
        assert!(safe_path(&root, "notes/new.md").unwrap().starts_with(&root));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", root.join("escape")).unwrap();
            assert!(safe_path(&root, "escape/passwd").is_err());
            assert!(safe_path(&root, "escape/new-file").is_err());
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn text_tool_calls_are_found_in_prose_and_fences() {
        let (n, a) = parse_text_call(
            "Sure.\n```json\n{\"tool\": \"read_file\", \"args\": {\"path\": \"a.md\"}}\n```",
        )
        .unwrap();
        assert_eq!(n, "read_file");
        assert_eq!(a["path"], "a.md");
        assert!(parse_text_call("All done.").is_none());
    }

    #[test]
    fn messages_convert_to_and_from_the_native_api() {
        let user = to_native(&json!({"role": "user", "content": [
            {"type": "text", "text": "look"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,iVBOR"}}]}));
        assert_eq!(
            user,
            json!({"role": "user", "content": "look", "images": ["iVBOR"]})
        );
        let call = to_native(&json!({"role": "assistant", "content": "", "tool_calls": [
            {"id": "c1", "function": {"name": "read_file", "arguments": "{\"path\":\"a.md\"}"}}]}));
        assert_eq!(
            call["tool_calls"][0]["function"]["arguments"]["path"],
            "a.md"
        );
        let result = to_native(
            &json!({"role": "tool", "tool_call_id": "c1", "name": "read_file", "content": "hi"}),
        );
        assert_eq!(result["tool_name"], "read_file");
        let reply = from_native(
            &json!({"message": {"role": "assistant", "content": "partial",
            "thinking": "hmm"}, "done_reason": "length", "prompt_eval_count": 7, "eval_count": 3}),
        );
        assert_eq!(reply["choices"][0]["message"]["reasoning"], "hmm");
        assert_eq!(reply["choices"][0]["finish_reason"], "length");
        assert_eq!(reply["usage"]["completion_tokens"], 3);
    }

    #[test]
    fn the_context_never_exceeds_what_the_model_was_made_for() {
        let small = json!({"model_info": {"llama.context_length": 2048}});
        assert_eq!(context_size(&small), Some(2048));
        assert!(context_size(&Value::Null).unwrap() >= 8192);
    }

    #[test]
    fn inline_reasoning_is_split_from_the_answer() {
        assert_eq!(
            split_think("<think>17*3 is 51</think>\n51."),
            ("17*3 is 51".to_string(), "51.".to_string())
        );
    }

    #[test]
    fn reasoning_is_split_off_however_the_model_marks_it() {
        // The template opened the tag, so only the closing one is in the reply.
        assert_eq!(
            split_think("Let me add them up.\n</think>\n\nIt is 51."),
            ("Let me add them up.".to_string(), "It is 51.".to_string())
        );
        // Cut off while still thinking: no half-thought in the answer.
        assert_eq!(
            split_think("<think>Hmm, maybe"),
            ("Hmm, maybe".to_string(), String::new())
        );
        // An empty block from a model with thinking switched off.
        assert_eq!(
            split_think("<think>\n\n</think>\nHi."),
            (String::new(), "Hi.".to_string())
        );
    }

    #[test]
    fn think_is_only_asked_of_models_that_can() {
        let msgs = [json!({"role": "user", "content": "hi"})];
        let ask = |model, think, thinks| Ask {
            model,
            think,
            thinks,
            num_ctx: None,
            tools: None,
        };
        let b = request_body(&ask("qwen3:4b", false, Some(true)), &msgs, true, true);
        assert_eq!(b["think"], false);
        let b = request_body(&ask("qwen3:4b", true, Some(true)), &msgs, true, true);
        assert_eq!(b["think"], true);
        // A model without a thinking mode refuses think: true, so nothing is sent.
        let b = request_body(&ask("llama3.2:3b", true, Some(false)), &msgs, true, true);
        assert!(b.get("think").is_none(), "{b}");
        // A Qwen3 GGUF Ollama doesn't know thinks: switched off in the message itself.
        let b = request_body(
            &ask("hf.co/x/Qwen3-8B-GGUF:Q4_K_M", false, Some(false)),
            &msgs,
            true,
            true,
        );
        assert!(b.get("think").is_none());
        assert!(b["messages"][0]["content"]
            .as_str()
            .unwrap()
            .ends_with("/no_think"));
        // Older Ollama without capabilities: as before.
        let b = request_body(&ask("m", false, None), &msgs, true, true);
        assert_eq!(b["think"], false);
        let b = request_body(&ask("m", false, Some(true)), &msgs, true, false);
        assert!(b.get("think").is_none(), "the retry without think");
    }

    #[test]
    fn broken_tool_arguments_are_repaired_or_explained() {
        // Code with raw line breaks inside the JSON string, as small models write it.
        let raw = json!("{\"path\": \"app.py\", \"content\": \"print('a')\nprint('b')\n\"}");
        let a = parse_args(&raw).unwrap();
        assert_eq!(a["content"], "print('a')\nprint('b')\n");
        assert!(parse_args(&json!("{\"path\": ")).is_err());
        assert_eq!(parse_args(&json!({"path": "x"})).unwrap()["path"], "x");
        let (n, a) = parse_text_call(
            "{\"tool\": \"write_file\", \"args\": {\"path\": \"a.py\", \"content\": \"x = 1\ny = 2\"}}",
        )
        .unwrap();
        assert_eq!(
            (n.as_str(), a["content"].as_str()),
            ("write_file", Some("x = 1\ny = 2"))
        );
        // Other names for the same things.
        assert_eq!(tool_alias("bash"), "run_command");
        assert_eq!(tool_alias("create_file"), "write_file");
        assert_eq!(
            arg(&json!({"file_path": "a.md"}), PATH).as_deref(),
            Some("a.md")
        );
        assert_eq!(
            arg(&json!({"content": {"a": 1}}), &["content"]).as_deref(),
            Some("{\n  \"a\": 1\n}")
        );
    }

    #[test]
    fn long_conversations_are_trimmed_to_fit_oldest_first() {
        let mut msgs = vec![json!({"role": "system", "content": "sys"})];
        for i in 0..20 {
            msgs.push(
                json!({"role": "user", "content": format!("question {i} {}", "x".repeat(600))}),
            );
            msgs.push(json!({"role": "assistant", "content": "", "tool_calls": [
                {"id": format!("c{i}"), "function": {"name": "write_file", "arguments": {"path": "a.py", "content": "y".repeat(5000)}}}]}));
            msgs.push(json!({"role": "tool", "tool_call_id": format!("c{i}"), "name": "write_file", "content": "z".repeat(3000)}));
            msgs.push(json!({"role": "assistant", "content": format!("answer {i}")}));
        }
        // Everything fits: nothing left out, but old file contents and output are shortened.
        let (all, dropped) = fit_history(&msgs, 1_000_000);
        assert_eq!((all.len(), dropped), (msgs.len(), 0));
        assert!(all[2]["tool_calls"][0]["function"]["arguments"]["content"]
            .as_str()
            .unwrap()
            .contains("left out"));
        assert!(all[3]["content"].as_str().unwrap().len() < 500);
        // The latest exchange stays whole.
        let n = all.len();
        assert_eq!(all[n - 2]["content"].as_str().unwrap().len(), 3000);
        // A small budget keeps the system message and the latest exchanges.
        let (few, dropped) = fit_history(&msgs, 2000);
        assert!(dropped > 10, "{dropped}");
        assert!(few[0]["content"].as_str().unwrap().starts_with("sys"));
        assert!(few[0]["content"].as_str().unwrap().contains("left out"));
        assert!(few[1]["content"].as_str().unwrap().starts_with("question"));
        assert_eq!(few.last().unwrap()["content"], "answer 19");
        // Text-mode tool results don't start an exchange.
        assert!(!starts_exchange(
            &json!({"role": "user", "fleet51_tool": true, "content": "Result of x"})
        ));
        assert!(history_budget(Some(8192), None, false) >= 6000);
    }
}
