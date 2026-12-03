use super::{check, http, Provider};
use crate::message::{Message, Role};
use anyhow::{anyhow, Result};
use serde_json::{json, Value};

pub const DEFAULT_MODEL: &str = "gpt-4o";
pub const DEFAULT_URL: &str = "https://api.openai.com/v1";

pub struct OpenAi {
    key: String,
    model: String,
    base_url: String,
}

impl OpenAi {
    pub fn new(key: String, model: String, base_url: String) -> Self {
        Self {
            key,
            model,
            base_url,
        }
    }

    pub fn request_body(&self, system: Option<&str>, messages: &[Message]) -> Value {
        let mut msgs: Vec<Value> = Vec::new();
        if let Some(s) = system {
            msgs.push(json!({"role": "system", "content": s}));
        }
        for m in messages {
            let r = match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            msgs.push(json!({"role": r, "content": m.content}));
        }
        json!({"model": self.model, "messages": msgs})
    }

    pub fn parse_response(v: &Value) -> Result<String> {
        v["choices"][0]["message"]["content"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| anyhow!("unexpected OpenAI response: {v}"))
    }
}

impl Provider for OpenAi {
    fn chat(&self, system: Option<&str>, messages: &[Message]) -> Result<String> {
        let resp = http()?
            .post(format!(
                "{}/chat/completions",
                self.base_url.trim_end_matches('/')
            ))
            .bearer_auth(&self.key)
            .json(&self.request_body(system, messages))
            .send()?;
        Self::parse_response(&check(resp)?)
    }
    fn name(&self) -> String {
        format!("openai ({})", self.model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_request_with_system_first() {
        let p = OpenAi::new("k".into(), "m".into(), DEFAULT_URL.into());
        let b = p.request_body(
            Some("sys"),
            &[Message::user("hi"), Message::assistant("yo")],
        );
        assert_eq!(
            b["messages"][0],
            json!({"role": "system", "content": "sys"})
        );
        assert_eq!(b["messages"][2]["role"], "assistant");
    }

    #[test]
    fn parses_response() {
        let v = json!({"choices": [{"message": {"role": "assistant", "content": "Hi!"}}]});
        assert_eq!(OpenAi::parse_response(&v).unwrap(), "Hi!");
        assert!(OpenAi::parse_response(&json!({})).is_err());
    }
}
