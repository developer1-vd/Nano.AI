use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct ProviderCfg {
    pub api_key: Option<String>,
    pub model: Option<String>,
    pub base_url: Option<String>,
}

/// Your own Google Cloud OAuth "Desktop app" client, for Google account sign-in.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct GoogleCfg {
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub scopes: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct CommandCfg {
    /// Command line to run, e.g. `./my-rust-llm --model tiny.gguf`.
    pub run: String,
    /// Send the conversation as JSON on stdin instead of a text transcript.
    pub json: bool,
}

impl Default for CommandCfg {
    fn default() -> Self {
        Self {
            run: String::new(),
            json: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    /// claude | openai | gemini | command | claude-account | chatgpt-account | google-account
    pub provider: String,
    pub system: Option<String>,
    pub claude: ProviderCfg,
    pub openai: ProviderCfg,
    pub gemini: ProviderCfg,
    pub google: GoogleCfg,
    pub command: CommandCfg,
    /// Plugin name -> command to launch it (default: the name itself, from PATH).
    pub plugins: std::collections::HashMap<String, String>,
    pub voice: VoiceCfg,
}

/// Optional voice: speak to Nano and/or have replies read aloud. Off by default.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct VoiceCfg {
    /// Show the mic button / allow `nano-ai listen`.
    pub enabled: bool,
    /// Read replies aloud.
    pub speak: bool,
    /// Seconds to record per question.
    pub seconds: u32,
    /// Recorder command template using `{file}` and `{secs}` (default: arecord/sox/ffmpeg if found).
    pub record: Option<String>,
    /// "openai" (Whisper API) or a command template using `{file}` that prints the transcript.
    pub stt: String,
    pub stt_model: String,
    /// Text-to-speech command; the reply is written to its stdin (default: espeak-ng/spd-say/say/PowerShell).
    pub tts: Option<String>,
}

impl Default for VoiceCfg {
    fn default() -> Self {
        Self {
            enabled: false,
            speak: false,
            seconds: 6,
            record: None,
            stt: "openai".into(),
            stt_model: "whisper-1".into(),
            tts: None,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            provider: "claude".into(),
            system: Some("You are Nano, a concise, friendly desktop assistant.".into()),
            claude: Default::default(),
            openai: Default::default(),
            gemini: Default::default(),
            google: Default::default(),
            command: Default::default(),
            plugins: Default::default(),
            voice: Default::default(),
        }
    }
}

pub fn default_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("nano-ai").join("config.toml"))
}

impl Config {
    pub fn parse(s: &str) -> Result<Self> {
        Ok(toml::from_str(s)?)
    }

    /// Load from `path`, or the default location; a missing default file yields defaults.
    pub fn load(path: Option<&Path>) -> Result<Self> {
        let (p, explicit) = match path {
            Some(p) => (Some(p.to_path_buf()), true),
            None => (default_path(), false),
        };
        match p {
            Some(p) if p.exists() || explicit => {
                let text = std::fs::read_to_string(&p)
                    .with_context(|| format!("reading config {}", p.display()))?;
                Self::parse(&text).with_context(|| format!("parsing config {}", p.display()))
            }
            _ => Ok(Self::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let c = Config::parse("").unwrap();
        assert_eq!(c.provider, "claude");
        assert!(c.command.run.is_empty());
    }

    #[test]
    fn parses_sections() {
        let c = Config::parse(
            r#"
provider = "command"
[openai]
model = "gpt-x"
[command]
run = "my-llm --fast"
json = true
"#,
        )
        .unwrap();
        assert_eq!(c.provider, "command");
        assert_eq!(c.openai.model.as_deref(), Some("gpt-x"));
        assert!(c.command.json);
        let g = Config::parse("[google]\nclient_id = \"abc\"").unwrap();
        assert_eq!(g.google.client_id.as_deref(), Some("abc"));
    }

    #[test]
    fn missing_explicit_file_errors() {
        assert!(Config::load(Some(Path::new("/nonexistent/nano.toml"))).is_err());
    }
}
