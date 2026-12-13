//! Optional voice: record a question, transcribe it, and read replies aloud.
//!
//! Nothing here is linked against audio libraries. Recording and speech use
//! whatever tools the machine has (arecord/sox/ffmpeg, espeak-ng/say/PowerShell),
//! or commands you configure, so the rest of Nano.AI stays dependency-free.

use crate::config::{Config, VoiceCfg};
use crate::providers::command::split_args;
use anyhow::{anyhow, bail, Context, Result};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn expand(template: &str, vars: &[(&str, &str)]) -> Result<Vec<String>> {
    let argv = split_args(template)?;
    if argv.is_empty() {
        bail!("empty voice command");
    }
    Ok(argv
        .into_iter()
        .map(|a| {
            vars.iter()
                .fold(a, |a, (k, v)| a.replace(&format!("{{{k}}}"), v))
        })
        .collect())
}

/// Recorder command: the configured one, else the first tool found.
pub fn record_template(cfg: &VoiceCfg, has: &dyn Fn(&str) -> bool) -> Result<String> {
    if let Some(r) = cfg.record.as_deref().filter(|r| !r.trim().is_empty()) {
        return Ok(r.to_string());
    }
    let t = if has("arecord") {
        "arecord -q -f S16_LE -r 16000 -c 1 -d {secs} {file}"
    } else if has("rec") {
        "rec -q -r 16000 -c 1 {file} trim 0 {secs}"
    } else if has("ffmpeg") {
        if cfg!(target_os = "macos") {
            "ffmpeg -loglevel error -y -f avfoundation -i :0 -t {secs} {file}"
        } else if cfg!(target_os = "windows") {
            "ffmpeg -loglevel error -y -f dshow -i audio=default -t {secs} {file}"
        } else {
            "ffmpeg -loglevel error -y -f pulse -i default -t {secs} {file}"
        }
    } else {
        bail!("no recorder found: install alsa-utils (arecord), sox or ffmpeg, or set [voice] record = \"...\"");
    };
    Ok(t.to_string())
}

/// Text-to-speech command (text goes to stdin).
pub fn tts_template(cfg: &VoiceCfg, has: &dyn Fn(&str) -> bool) -> Result<String> {
    if let Some(t) = cfg.tts.as_deref().filter(|t| !t.trim().is_empty()) {
        return Ok(t.to_string());
    }
    if cfg!(target_os = "macos") {
        return Ok("say".into());
    }
    if cfg!(target_os = "windows") {
        return Ok("powershell -NoProfile -Command \"Add-Type -AssemblyName System.Speech; (New-Object System.Speech.Synthesis.SpeechSynthesizer).Speak([Console]::In.ReadToEnd())\"".into());
    }
    for (bin, t) in [
        ("espeak-ng", "espeak-ng"),
        ("espeak", "espeak"),
        ("spd-say", "spd-say -e -w"),
    ] {
        if has(bin) {
            return Ok(t.into());
        }
    }
    bail!("no speech tool found: install espeak-ng, or set [voice] tts = \"...\" (text is sent on stdin)")
}

fn run_checked(argv: &[String], what: &str) -> Result<std::process::Output> {
    let out = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("could not run {what} `{}`", argv[0]))?;
    if !out.status.success() {
        bail!(
            "{what} `{}` failed: {}",
            argv[0],
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out)
}

pub fn parse_transcript(v: &serde_json::Value) -> Result<String> {
    v["text"]
        .as_str()
        .map(|s| s.trim().to_string())
        .ok_or_else(|| anyhow!("unexpected transcription response: {v}"))
}

fn transcribe_openai(cfg: &Config, file: &Path) -> Result<String> {
    let key = cfg
        .openai
        .api_key
        .clone()
        .filter(|k| !k.is_empty())
        .or_else(|| {
            std::env::var("OPENAI_API_KEY")
                .ok()
                .filter(|k| !k.is_empty())
        })
        .ok_or_else(|| {
            anyhow!("speech-to-text needs OPENAI_API_KEY (or set [voice] stt to a local command)")
        })?;
    let base = cfg
        .openai
        .base_url
        .clone()
        .unwrap_or_else(|| crate::providers::openai::DEFAULT_URL.into());
    let form = reqwest::blocking::multipart::Form::new()
        .text("model", cfg.voice.stt_model.clone())
        .file("file", file)?;
    let resp = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()?
        .post(format!(
            "{}/audio/transcriptions",
            base.trim_end_matches('/')
        ))
        .bearer_auth(key)
        .multipart(form)
        .send()?;
    parse_transcript(&crate::providers::check(resp)?)
}

pub fn transcribe(cfg: &Config, file: &Path) -> Result<String> {
    let text = if cfg.voice.stt.trim() == "openai" {
        transcribe_openai(cfg, file)?
    } else {
        let argv = expand(&cfg.voice.stt, &[("file", &file.to_string_lossy())])?;
        String::from_utf8_lossy(&run_checked(&argv, "speech-to-text")?.stdout)
            .trim()
            .to_string()
    };
    if text.is_empty() {
        bail!("didn't catch anything — try again");
    }
    Ok(text)
}

fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p)
                .any(|d| d.join(bin).is_file() || d.join(format!("{bin}.exe")).is_file())
        })
        .unwrap_or(false)
}

/// Record for `[voice] seconds`, transcribe, and return the text.
pub fn listen(cfg: &Config) -> Result<String> {
    if !cfg.voice.enabled {
        bail!("voice is off: set [voice] enabled = true");
    }
    let tpl = record_template(&cfg.voice, &on_path)?;
    let file = std::env::temp_dir().join(format!(
        "nano-voice-{}-{}.wav",
        std::process::id(),
        crate::voice::nonce()
    ));
    let argv = expand(
        &tpl,
        &[
            ("file", &file.to_string_lossy()),
            ("secs", &cfg.voice.seconds.to_string()),
        ],
    )?;
    let result = run_checked(&argv, "recorder").and_then(|_| transcribe(cfg, &file));
    let _ = std::fs::remove_file(&file);
    result
}

fn nonce() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// Read `text` aloud; blocks until finished.
pub fn speak(cfg: &Config, text: &str) -> Result<()> {
    let argv = expand(&tts_template(&cfg.voice, &on_path)?, &[])?;
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("could not run speech tool `{}`", argv[0]))?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let owned = text.to_string();
    let w = std::thread::spawn(move || {
        let _ = stdin.write_all(owned.as_bytes());
    });
    let out = child.wait_with_output()?;
    let _ = w.join();
    if !out.status.success() {
        bail!(
            "speech tool failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg_with(voice: impl FnOnce(&mut VoiceCfg)) -> Config {
        let mut c = Config::default();
        c.voice.enabled = true;
        voice(&mut c.voice);
        c
    }

    #[test]
    fn expands_placeholders_without_a_shell() {
        let v = expand(
            "rec -d {secs} 'my {file}'",
            &[("secs", "5"), ("file", "/t/a b.wav")],
        )
        .unwrap();
        assert_eq!(v, ["rec", "-d", "5", "my /t/a b.wav"]);
        assert!(expand("  ", &[]).is_err());
    }

    #[test]
    fn recorder_selection() {
        let v = VoiceCfg::default();
        assert!(record_template(&v, &|b| b == "arecord")
            .unwrap()
            .starts_with("arecord"));
        assert!(record_template(&v, &|b| b == "rec")
            .unwrap()
            .starts_with("rec "));
        assert!(record_template(&v, &|b| b == "ffmpeg")
            .unwrap()
            .starts_with("ffmpeg"));
        assert!(record_template(&v, &|_| false).is_err());
        let custom = VoiceCfg {
            record: Some("mine {file}".into()),
            ..Default::default()
        };
        assert_eq!(record_template(&custom, &|_| false).unwrap(), "mine {file}");
    }

    #[test]
    fn tts_selection() {
        let v = VoiceCfg::default();
        if cfg!(target_os = "linux") {
            assert_eq!(
                tts_template(&v, &|b| b == "espeak-ng").unwrap(),
                "espeak-ng"
            );
            assert!(tts_template(&v, &|b| b == "spd-say")
                .unwrap()
                .starts_with("spd-say"));
            assert!(tts_template(&v, &|_| false).is_err());
        }
        let custom = VoiceCfg {
            tts: Some("piper".into()),
            ..Default::default()
        };
        assert_eq!(tts_template(&custom, &|_| false).unwrap(), "piper");
    }

    #[test]
    fn parses_whisper_response() {
        assert_eq!(
            parse_transcript(&serde_json::json!({"text": "  hello there \n"})).unwrap(),
            "hello there"
        );
        assert!(parse_transcript(&serde_json::json!({"error": "x"})).is_err());
    }

    #[test]
    fn listen_records_then_transcribes_end_to_end() {
        // fake recorder writes the requested duration into the file; fake STT echoes it back
        let c = cfg_with(|v| {
            v.seconds = 3;
            v.record = Some("sh -c 'echo \"$0 seconds\" > \"$1\"' {secs} {file}".into());
            v.stt = "sh -c 'echo heard: $(cat \"$0\")' {file}".into();
        });
        assert_eq!(listen(&c).unwrap(), "heard: 3 seconds");
    }

    #[test]
    fn listen_cleans_up_and_reports_failures() {
        let c = cfg_with(|v| v.record = Some("sh -c 'exit 2' {file}".into()));
        assert!(listen(&c).unwrap_err().to_string().contains("recorder"));
        // recorder notes its file path in a side file; STT returns nothing, so listen() fails
        let note = std::env::temp_dir().join(format!("nano-note-{}.txt", std::process::id()));
        let c = cfg_with(|v| {
            v.record = Some(format!(
                "sh -c 'echo x > \"$0\"; echo \"$0\" > {}' {{file}}",
                note.display()
            ));
            v.stt = "sh -c 'true' {file}".into();
        });
        assert!(listen(&c).unwrap_err().to_string().contains("catch"));
        let rec = std::fs::read_to_string(&note).unwrap();
        assert!(
            !Path::new(rec.trim()).exists(),
            "temp recording was not removed"
        );
        let _ = std::fs::remove_file(&note);
    }

    #[test]
    fn voice_is_off_by_default() {
        assert!(listen(&Config::default())
            .unwrap_err()
            .to_string()
            .contains("off"));
        assert!(!Config::default().voice.enabled);
    }

    #[test]
    fn speak_sends_text_on_stdin() {
        let out = std::env::temp_dir().join(format!("nano-tts-{}.txt", std::process::id()));
        let c = cfg_with(|v| v.tts = Some(format!("sh -c 'cat > {}'", out.display())));
        speak(&c, "hello world").unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "hello world");
        let _ = std::fs::remove_file(&out);
        let bad = cfg_with(|v| v.tts = Some("definitely-not-a-tts".into()));
        assert!(speak(&bad, "x").is_err());
    }
}
