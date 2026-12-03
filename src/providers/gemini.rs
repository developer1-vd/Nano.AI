use super::{check, http, Provider};
use crate::message::{Message, Role};
use anyhow::{anyhow, Result};
use serde_json::{json, Value};

pub const DEFAULT_MODEL: &str = "gemini-2.0-flash";
pub const DEFAULT_URL: &str = "https://generativelanguage.googleapis.com/v1beta";

pub struct Gemini {
    key: String,
    model: String,
    base_url: String,
}

impl Gemini {
    pub fn new(key: String, model: String, base_url: String) -> Self {
        Self {
            key,
            model,
            base_url,
        }
    }

    pub fn request_body(&self, system: Option<&str>, messages: &[Message]) -> Value {
        let contents: Vec<Value> = messages
            .iter()
            .map(|m| {
                let r = match m.role {
                    Role::User => "user",
                    Role::Assistant => "model",
                };
                json!({"role": r, "parts": [{"text": m.content}]})
            })
            .collect();
        let mut body = json!({"contents": contents});
        if let Some(s) = system {
            body["systemInstruction"] = json!({"parts": [{"text": s}]});
        }
        body
    }

    pub fn parse_response(v: &Value) -> Result<String> {
        let parts = v["candidates"][0]["content"]["parts"]
            .as_array()
            .ok_or_else(|| anyhow!("unexpected Gemini response: {v}"))?;
        Ok(parts.iter().filter_map(|p| p["text"].as_str()).collect())
    }
}

impl Provider for Gemini {
    fn chat(&self, system: Option<&str>, messages: &[Message]) -> Result<String> {
        let url = format!(
            "{}/models/{}:generateContent",
            self.base_url.trim_end_matches('/'),
            self.model
        );
        let resp = http()?
            .post(url)
            .header("x-goog-api-key", &self.key)
            .json(&self.request_body(system, messages))
            .send()?;
        Self::parse_response(&check(resp)?)
    }
    fn name(&self) -> String {
        format!("gemini ({})", self.model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_roles_and_system() {
        let p = Gemini::new("k".into(), "m".into(), DEFAULT_URL.into());
        let b = p.request_body(
            Some("sys"),
            &[Message::user("hi"), Message::assistant("yo")],
        );
        assert_eq!(b["contents"][1]["role"], "model");
        assert_eq!(b["systemInstruction"]["parts"][0]["text"], "sys");
    }

    #[test]
    fn parses_response() {
        let v = json!({"candidates": [{"content": {"parts": [{"text": "a"}, {"text": "b"}]}}]});
        assert_eq!(Gemini::parse_response(&v).unwrap(), "ab");
        assert!(Gemini::parse_response(&json!({})).is_err());
    }
}
