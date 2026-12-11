//! A small HTTP/1.1 client for streaming replies from Ollama line by line.
//!
//! Why not ureq: it has no "nothing arrived for N minutes" timeout, only a total one. A big model
//! on a CPU can take many minutes to load and read a long conversation before its first word,
//! and then write for a long time; a total limit either cuts off good replies or waits forever
//! on a stuck engine. Here the first reply may take `first`, after that every line must follow
//! within `idle`, and dropping the connection (an error, or the bot being stopped) tells Ollama
//! to stop generating.
//!
//! Only plain `http://` is spoken (Ollama on this computer or the local network); callers fall
//! back to a non-streaming request for anything else.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    /// Until the reply starts (loading the model and reading the conversation).
    pub first: Duration,
    /// Between lines once it has started.
    pub idle: Duration,
}

/// `http://host:port/path` as ("host:port", "/path"). `None` for anything else (https).
fn split_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("http://")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if host.is_empty() {
        return None;
    }
    let host = if host.contains(':') && !host.ends_with(']') {
        host.to_string()
    } else {
        format!("{host}:80")
    };
    Some((host, path.to_string()))
}

/// Whether `url` can be streamed by this client.
pub fn supported(url: &str) -> bool {
    split_url(url).is_some()
}

/// The message in an Ollama error body: `{"error": "..."}` or `{"error": {"message": "..."}}`.
pub fn error_text(v: &Value) -> Option<String> {
    v["error"]["message"]
        .as_str()
        .or(v["error"].as_str())
        .map(str::to_string)
}

fn timed_out(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

fn minutes(d: Duration) -> String {
    let m = d.as_secs() / 60;
    if m >= 1 {
        format!("{m} minute{}", if m == 1 { "" } else { "s" })
    } else {
        format!("{} seconds", d.as_secs())
    }
}

/// POST `body` as JSON and call `on_line` with each non-empty line of the reply. A reply that
/// isn't a success becomes an error carrying Ollama's own message.
pub fn post_lines(
    url: &str,
    body: &Value,
    t: Timeouts,
    mut on_line: impl FnMut(&str) -> Result<()>,
) -> Result<()> {
    let (host, path) = split_url(url).ok_or_else(|| anyhow!("not an http:// address: {url}"))?;
    let addr = host
        .to_socket_addrs()
        .with_context(|| format!("finding {host}"))?
        .next()
        .ok_or_else(|| anyhow!("no address for {host}"))?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(10))
        .map_err(|e| anyhow!("lost contact with the model engine ({e}); it may still be starting, or the model crashed it"))?;
    stream.set_read_timeout(Some(t.first))?;
    stream.set_write_timeout(Some(Duration::from_secs(60)))?;
    let payload = serde_json::to_vec(body)?;
    let mut w = stream.try_clone()?;
    write!(
        w,
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nAccept: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    )?;
    w.write_all(&payload)?;
    w.flush()?;

    let mut r = BufReader::new(stream.try_clone()?);
    let waited = |e: std::io::Error, d: Duration| -> anyhow::Error {
        if timed_out(&e) {
            anyhow!(
                "the model engine sent nothing for {}; the model may be too big for this computer, or the engine is stuck",
                minutes(d)
            )
        } else {
            anyhow!("lost contact with the model engine ({e}); the model may have crashed it")
        }
    };
    let mut status_line = String::new();
    r.read_line(&mut status_line)
        .map_err(|e| waited(e, t.first))?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow!("the model engine gave an unreadable answer"))?;
    let (mut chunked, mut length) = (false, None::<u64>);
    loop {
        let mut h = String::new();
        r.read_line(&mut h).map_err(|e| waited(e, t.first))?;
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            if k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            } else if k == "content-length" {
                length = v.parse().ok();
            }
        }
    }
    // The reply has started: from now on only a long silence counts as stuck.
    stream.set_read_timeout(Some(t.idle))?;
    let body_reader: Box<dyn Read> = if chunked {
        Box::new(Chunked {
            inner: r,
            left: 0,
            done: false,
        })
    } else if let Some(n) = length {
        Box::new(r.take(n))
    } else {
        Box::new(r)
    };
    let mut lines = BufReader::new(body_reader);
    if !(200..300).contains(&status) {
        let mut text = String::new();
        let _ = lines.take(64 * 1024).read_to_string(&mut text);
        let msg = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| error_text(&v))
            .unwrap_or_else(|| {
                let t = text.trim();
                if t.is_empty() {
                    format!("the model engine answered {status}")
                } else {
                    t.chars().take(300).collect()
                }
            });
        bail!("{msg}");
    }
    let mut line = String::new();
    loop {
        line.clear();
        match lines.read_line(&mut line) {
            Ok(0) => return Ok(()),
            Ok(_) => {
                let l = line.trim();
                if !l.is_empty() {
                    on_line(l)?;
                }
            }
            Err(e) => return Err(waited(e, t.idle)),
        }
    }
}

/// The body of a `Transfer-Encoding: chunked` reply.
struct Chunked<R: BufRead> {
    inner: R,
    left: usize,
    done: bool,
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.left == 0 {
            let mut size = String::new();
            if self.inner.read_line(&mut size)? == 0 {
                self.done = true;
                return Ok(0);
            }
            let hex = size.trim().split(';').next().unwrap_or("").trim();
            if hex.is_empty() {
                // The line break after the previous chunk; the size is on the next line.
                return self.read(buf);
            }
            self.left = usize::from_str_radix(hex, 16).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "bad chunk size")
            })?;
            if self.left == 0 {
                self.done = true;
                return Ok(0);
            }
        }
        let n = self.left.min(buf.len());
        let got = self.inner.read(&mut buf[..n])?;
        if got == 0 {
            self.done = true;
            return Ok(0);
        }
        self.left -= got;
        if self.left == 0 {
            let mut crlf = String::new();
            self.inner.read_line(&mut crlf)?;
        }
        Ok(got)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn serve(reply: &'static str) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            s.write_all(reply.as_bytes()).unwrap();
        });
        format!("http://{addr}/api/chat")
    }

    #[test]
    fn chunked_lines_arrive_one_by_one() {
        let url = serve(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n6\r\n{\"a\":1\r\n3\r\n}\n{\r\n7\r\n\"a\":2}\n\r\n0\r\n\r\n",
        );
        let mut got = vec![];
        post_lines(
            &url,
            &serde_json::json!({}),
            Timeouts {
                first: Duration::from_secs(5),
                idle: Duration::from_secs(5),
            },
            |l| {
                got.push(l.to_string());
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(got, ["{\"a\":1}", "{\"a\":2}"]);
    }

    #[test]
    fn an_error_reply_says_what_ollama_said() {
        let url = serve(
            "HTTP/1.1 400 Bad Request\r\nContent-Length: 40\r\n\r\n{\"error\":\"model does not support tools\"}",
        );
        let err = post_lines(
            &url,
            &serde_json::json!({}),
            Timeouts {
                first: Duration::from_secs(5),
                idle: Duration::from_secs(5),
            },
            |_| Ok(()),
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "model does not support tools");
    }

    #[test]
    fn silence_is_reported_not_waited_out() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            std::thread::sleep(Duration::from_secs(3));
            drop(s);
        });
        let err = post_lines(
            &format!("http://{addr}/api/chat"),
            &serde_json::json!({}),
            Timeouts {
                first: Duration::from_millis(300),
                idle: Duration::from_millis(300),
            },
            |_| Ok(()),
        )
        .unwrap_err();
        assert!(err.to_string().contains("sent nothing"), "{err}");
        assert!(!supported("https://example.com"));
        assert_eq!(
            split_url("http://127.0.0.1:11434/api/chat"),
            Some(("127.0.0.1:11434".into(), "/api/chat".into()))
        );
        assert_eq!(
            split_url("http://localhost/api"),
            Some(("localhost:80".into(), "/api".into()))
        );
    }
}
