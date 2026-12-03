//! Model backends. Every backend implements [`Provider`].

pub mod anthropic;
pub mod command;
pub mod gemini;
pub mod openai;

use crate::config::Config;
use crate::message::Message;
use anyhow::{anyhow, bail, Result};

pub trait Provider {
    /// Send the conversation (system prompt separate) and return the reply text.
    fn chat(&self, system: Option<&str>, messages: &[Message]) -> Result<String>;
    fn name(&self) -> String;
}

/// Build the provider selected by `config.provider`.
pub fn build(config: &Config) -> Result<Box<dyn Provider>> {
    let key = |env: &str, cfg: &Option<String>| -> Result<String> {
        cfg.clone()
            .filter(|k| !k.is_empty())
            .or_else(|| std::env::var(env).ok().filter(|k| !k.is_empty()))
            .ok_or_else(|| anyhow!("no API key: set {env} or `api_key` in the config"))
    };
    match config.provider.as_str() {
        "claude" | "anthropic" => {
            let c = &config.claude;
            Ok(Box::new(anthropic::Anthropic::new(
                key("ANTHROPIC_API_KEY", &c.api_key)?,
                c.model
                    .clone()
                    .unwrap_or_else(|| anthropic::DEFAULT_MODEL.into()),
                c.base_url
                    .clone()
                    .unwrap_or_else(|| anthropic::DEFAULT_URL.into()),
            )))
        }
        "openai" => {
            let c = &config.openai;
            Ok(Box::new(openai::OpenAi::new(
                key("OPENAI_API_KEY", &c.api_key)?,
                c.model
                    .clone()
                    .unwrap_or_else(|| openai::DEFAULT_MODEL.into()),
                c.base_url
                    .clone()
                    .unwrap_or_else(|| openai::DEFAULT_URL.into()),
            )))
        }
        "gemini" | "google" => {
            let c = &config.gemini;
            Ok(Box::new(gemini::Gemini::new(
                key("GEMINI_API_KEY", &c.api_key)?,
                c.model
                    .clone()
                    .unwrap_or_else(|| gemini::DEFAULT_MODEL.into()),
                c.base_url
                    .clone()
                    .unwrap_or_else(|| gemini::DEFAULT_URL.into()),
            )))
        }
        "command" => {
            let c = &config.command;
            if c.run.trim().is_empty() {
                bail!("provider \"command\" needs a command: set [command] run = \"...\" or pass --command");
            }
            Ok(Box::new(command::Command::new(c.run.clone(), c.json)))
        }
        other => bail!("unknown provider \"{other}\" (use claude, openai, gemini or command)"),
    }
}

pub(crate) fn http() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()?)
}

/// Turn a non-2xx response into a readable error.
pub(crate) fn check(resp: reqwest::blocking::Response) -> Result<serde_json::Value> {
    let status = resp.status();
    let body = resp.text()?;
    if !status.is_success() {
        bail!("API error {status}: {body}");
    }
    Ok(serde_json::from_str(&body)?)
}
