mod config;
mod message;
mod providers;

use anyhow::Result;
use clap::{Parser, Subcommand};
use config::Config;
use message::Message;
use providers::Provider;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

/// Nano.AI: a tiny desktop AI assistant.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Config file (default: ~/.config/nano-ai/config.toml)
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Provider: claude, openai, gemini or command
    #[arg(short, long, global = true)]
    provider: Option<String>,
    /// Model name (for the chosen provider)
    #[arg(short, long, global = true)]
    model: Option<String>,
    /// Use a local LLM command (implies --provider command), e.g. "./my-rust-llm"
    #[arg(short, long, global = true)]
    command: Option<String>,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Ask a single question and print the answer
    Ask { prompt: Vec<String> },
    /// Interactive chat (default)
    Chat,
}

fn apply_overrides(cfg: &mut Config, cli: &Cli) {
    if let Some(c) = &cli.command {
        cfg.provider = "command".into();
        cfg.command.run = c.clone();
    }
    if let Some(p) = &cli.provider {
        cfg.provider = p.clone();
    }
    if let Some(m) = &cli.model {
        match cfg.provider.as_str() {
            "claude" | "anthropic" => cfg.claude.model = Some(m.clone()),
            "openai" => cfg.openai.model = Some(m.clone()),
            "gemini" | "google" => cfg.gemini.model = Some(m.clone()),
            _ => {}
        }
    }
}

fn repl(p: &dyn Provider, system: Option<&str>) -> Result<()> {
    println!(
        "Nano.AI using {} — type /exit to quit, /clear to reset.",
        p.name()
    );
    let mut history: Vec<Message> = Vec::new();
    let stdin = io::stdin();
    loop {
        print!("you> ");
        io::stdout().flush()?;
        let mut line = String::new();
        if stdin.lock().read_line(&mut line)? == 0 {
            break;
        }
        match line.trim() {
            "" => continue,
            "/exit" | "/quit" => break,
            "/clear" => {
                history.clear();
                println!("(cleared)");
                continue;
            }
            text => history.push(Message::user(text)),
        }
        match p.chat(system, &history) {
            Ok(reply) => {
                println!("nano> {reply}");
                history.push(Message::assistant(reply));
            }
            Err(e) => {
                eprintln!("error: {e:#}");
                history.pop(); // drop the unanswered turn so history stays alternating
            }
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let mut cfg = Config::load(cli.config.as_deref())?;
    apply_overrides(&mut cfg, &cli);
    let provider = providers::build(&cfg)?;
    match cli.action.unwrap_or(Action::Chat) {
        Action::Ask { prompt } => {
            let q = prompt.join(" ");
            println!(
                "{}",
                provider.chat(cfg.system.as_deref(), &[Message::user(q)])?
            );
            Ok(())
        }
        Action::Chat => repl(provider.as_ref(), cfg.system.as_deref()),
    }
}
