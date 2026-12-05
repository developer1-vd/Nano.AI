//! Plugins are separate programs Nano launches (e.g. Servo, the coding assistant).

use crate::config::Config;
use anyhow::{bail, Context, Result};
use std::process::Command;

/// Command line for plugin `name`: `[plugins] name = "..."` or the bare name from PATH.
pub fn argv(cfg: &Config, name: &str, extra: &[String]) -> Result<Vec<String>> {
    let base = cfg.plugins.get(name).map(String::as_str).unwrap_or(name);
    let mut v = crate::providers::command::split_args(base)?;
    if v.is_empty() {
        bail!("empty command for plugin \"{name}\"");
    }
    v.extend(extra.iter().cloned());
    Ok(v)
}

/// Start the plugin and leave it running on its own (does not wait).
pub fn launch(cfg: &Config, name: &str, extra: &[String]) -> Result<()> {
    let v = argv(cfg, name, extra)?;
    Command::new(&v[0]).args(&v[1..]).spawn().with_context(|| {
        format!(
            "could not start plugin `{}` — is it installed and on PATH?",
            v[0]
        )
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_plugin_command() {
        let mut cfg = Config::default();
        assert_eq!(
            argv(&cfg, "servo", &["/p".into()]).unwrap(),
            ["servo", "/p"]
        );
        cfg.plugins.insert(
            "servo".into(),
            "cargo run --release --manifest-path /x/Cargo.toml --".into(),
        );
        let v = argv(&cfg, "servo", &["/p".into()]).unwrap();
        assert_eq!(v[0], "cargo");
        assert_eq!(v.last().unwrap(), "/p");
    }

    #[test]
    fn launch_reports_missing_binary() {
        let e = launch(&Config::default(), "definitely-not-a-plugin", &[])
            .unwrap_err()
            .to_string();
        assert!(e.contains("not-a-plugin"), "{e}");
        assert!(launch(&Config::default(), "true", &[]).is_ok());
    }
}
