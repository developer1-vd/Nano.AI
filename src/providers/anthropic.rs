use super::{check, http, Provider};
use crate::message::{Message, Role};
use anyhow::{anyhow, Result};
use serde_json::{json, Value};

pub const DEFAULT_MODEL: &str = "claude-sonnet-5-5";
pub const DEFAULT_URL: &str = "https://api.anthropic.com";

pub struct Anthropic {
    key: String,
    model: String,
    base_url: String,
}

impl Anthropic {
    pub fn new(key: String, model: String, base_url: String) -> Self {
        Self {
            key,
            model,
            base_url,
        }
    }

    pub fn request_body(&self, system: Option<&str>, messages: &[Message]) -> Value {
        let msgs: Vec<Value> = messages
            .iter()
            .map(|m| json!({"role": role(m.role), "content": m.content}))
            .collect();
        let mut body = json!({"model": self.model, "max_tokens": 4096, "messages": msgs});
        if let Some(s) = system {
            body["system"] = json!(s);
        }
        body
    }

    pub fn parse_response(v: &Value) -> Result<String> {
        let text: String = v["content"]
            .as_array()
            .ok_or_else(|| anyhow!("unexpected Claude response: {v}"))?
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect();
        Ok(text)
    }
}

fn role(r: Role) -> &'static str {
    match r {
        Role::User => "user",
        Role::Assistant => "assistant",
    }
}

impl Provider for Anthropic {
    fn chat(&self, system: Option<&str>, messages: &[Message]) -> Result<String> {
        let resp = http()?
            .post(format!(
                "{}/v1/messages",
                self.base_url.trim_end_matches('/')
            ))
            .header("x-api-key", &self.key)
            .header("anthropic-version", "2023-06-01")
            .json(&self.request_body(system, messages))
            .send()?;
        Self::parse_response(&check(resp)?)
    }
    fn name(&self) -> String {
        format!("claude ({})", self.model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_request() {
        let p = Anthropic::new("k".into(), "m".into(), DEFAULT_URL.into());
        let b = p.request_body(Some("sys"), &[Message::user("hi")]);
        assert_eq!(b["system"], "sys");
        assert_eq!(b["model"], "m");
        assert_eq!(b["messages"][0], json!({"role": "user", "content": "hi"}));
    }

    #[test]
    fn parses_response() {
        let v = json!({"content": [{"type": "text", "text": "Hello"}, {"type": "text", "text": " there"}]});
        assert_eq!(Anthropic::parse_response(&v).unwrap(), "Hello there");
        assert!(Anthropic::parse_response(&json!({"error": "x"})).is_err());
    }
}
