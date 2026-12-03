//! Point Nano.AI at any local LLM (e.g. one written in Rust) via a command.
//!
//! The command is split on whitespace/quotes (no shell). The conversation is
//! written to its stdin and the reply is read from stdout.
//! - text mode (default): a plain transcript ending with `Assistant:`
//! - json mode: `{"system": ..., "messages": [{"role","content"}, ...]}`

use super::Provider;
use crate::message::{Message, Role};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::json;
use std::io::Write;
use std::process::{Command as Proc, Stdio};

pub struct Command {
    run: String,
    json: bool,
}

impl Command {
    pub fn new(run: String, json: bool) -> Self {
        Self { run, json }
    }

    pub fn render_input(&self, system: Option<&str>, messages: &[Message]) -> String {
        if self.json {
            return json!({"system": system, "messages": messages}).to_string();
        }
        let mut out = String::new();
        if let Some(s) = system {
            out.push_str(s);
            out.push_str("\n\n");
        }
        for m in messages {
            let who = match m.role {
                Role::User => "User",
                Role::Assistant => "Assistant",
            };
            out.push_str(&format!("{who}: {}\n", m.content));
        }
        out.push_str("Assistant:");
        out
    }
}

/// Minimal argv splitter: whitespace separated, with '...' and "..." quoting.
pub fn split_args(s: &str) -> Result<Vec<String>> {
    let (mut args, mut cur, mut quote, mut has) = (Vec::new(), String::new(), None, false);
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                has = true;
            }
            (None, c) if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if quote.is_some() {
        bail!("unterminated quote in command: {s}");
    }
    if has || !cur.is_empty() {
        args.push(cur);
    }
    Ok(args)
}

impl Provider for Command {
    fn chat(&self, system: Option<&str>, messages: &[Message]) -> Result<String> {
        let argv = split_args(&self.run)?;
        let (prog, args) = argv.split_first().ok_or_else(|| anyhow!("empty command"))?;
        let mut child = Proc::new(prog)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("failed to start `{prog}`"))?;
        let input = self.render_input(system, messages);
        // Write on a thread so a command that replies before reading can't deadlock.
        let mut stdin = child.stdin.take().expect("piped stdin");
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
        let out = child.wait_with_output()?;
        let _ = writer.join();
        if !out.status.success() {
            bail!(
                "`{prog}` exited with {}: {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }
    fn name(&self) -> String {
        format!("command ({})", self.run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_args() {
        assert_eq!(split_args("a  b").unwrap(), ["a", "b"]);
        assert_eq!(
            split_args("sh -c 'echo hi there'").unwrap(),
            ["sh", "-c", "echo hi there"]
        );
        assert_eq!(split_args("x \"\"").unwrap(), ["x", ""]);
        assert!(split_args("a 'b").is_err());
    }

    #[test]
    fn text_input_ends_with_assistant_prompt() {
        let c = Command::new("x".into(), false);
        let s = c.render_input(Some("be nice"), &[Message::user("hi")]);
        assert_eq!(s, "be nice\n\nUser: hi\nAssistant:");
    }

    #[test]
    fn json_input() {
        let c = Command::new("x".into(), true);
        let v: serde_json::Value =
            serde_json::from_str(&c.render_input(None, &[Message::user("hi")])).unwrap();
        assert_eq!(v["messages"][0]["role"], "user");
        assert!(v["system"].is_null());
    }

    #[test]
    fn runs_command_and_reads_stdout() {
        let c = Command::new("sh -c 'cat >/dev/null; echo pong'".into(), false);
        assert_eq!(c.chat(None, &[Message::user("ping")]).unwrap(), "pong");
    }

    #[test]
    fn command_sees_stdin() {
        let c = Command::new("cat".into(), true);
        let out = c.chat(Some("s"), &[Message::user("ping")]).unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["messages"][0]["content"], "ping");
    }

    #[test]
    fn failing_command_errors() {
        let c = Command::new("sh -c 'echo oops >&2; exit 3'".into(), false);
        let e = c.chat(None, &[Message::user("x")]).unwrap_err().to_string();
        assert!(e.contains("oops"), "{e}");
        assert!(Command::new("definitely-not-a-real-binary".into(), false)
            .chat(None, &[Message::user("x")])
            .is_err());
    }
}
