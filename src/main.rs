mod auth;
mod config;
#[cfg(feature = "gui")]
mod gui;
mod message;
#[cfg(feature = "gui")]
mod pet;
mod plugins;
mod providers;
mod voice;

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
    /// Provider: claude, openai, gemini, command, claude-account, chatgpt-account, google-account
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
    /// Sign in to an account: google | claude | chatgpt
    Login { service: String },
    /// Sign out of an account: google | claude | chatgpt
    Logout { service: String },
    /// Launch a plugin, e.g. `nano-ai plugin servo /path/to/project`
    Plugin { name: String, args: Vec<String> },
    /// Record from the microphone and print what you said (needs [voice] enabled)
    Listen,
    /// Show which accounts are available
    Accounts,
    /// Interactive chat in the terminal
    Chat,
    /// Graphical desktop window (default)
    #[cfg(feature = "gui")]
    Gui,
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

fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false)
}

fn account_action(action: &Action, cfg: &Config) -> Result<()> {
    let run = |bin: &str, args: &[&str]| -> Result<()> {
        anyhow::ensure!(on_path(bin), "`{bin}` is not installed or not on PATH");
        let st = std::process::Command::new(bin).args(args).status()?;
        anyhow::ensure!(st.success(), "`{bin}` exited with {st}");
        Ok(())
    };
    match action {
        Action::Login { service } => match service.as_str() {
            "google" => {
                auth::login(&cfg.google)?;
                println!("Signed in to Google. Use it with: nano-ai -p google-account");
                Ok(())
            }
            "claude" => {
                anyhow::ensure!(on_path("claude"), "install Claude Code (`claude`) first");
                println!("Run `claude` and use /login to sign in with your Claude account, then: nano-ai -p claude-account");
                Ok(())
            }
            "chatgpt" => {
                run("codex", &["login"])?;
                println!("Use it with: nano-ai -p chatgpt-account");
                Ok(())
            }
            s => anyhow::bail!("unknown service \"{s}\" (google, claude, chatgpt)"),
        },
        Action::Logout { service } => match service.as_str() {
            "google" => auth::logout(),
            "chatgpt" => run("codex", &["logout"]),
            "claude" => {
                println!("Run `claude` and use /logout.");
                Ok(())
            }
            s => anyhow::bail!("unknown service \"{s}\" (google, claude, chatgpt)"),
        },
        Action::Accounts => {
            let yn = |b: bool| if b { "yes" } else { "no" };
            println!("google   signed in: {}", yn(auth::signed_in()));
            println!("claude   `claude` CLI found: {}", yn(on_path("claude")));
            println!("chatgpt  `codex` CLI found: {}", yn(on_path("codex")));
            Ok(())
        }
        _ => unreachable!(),
    }
}

fn say(cfg: &Config, text: &str) {
    if cfg.voice.enabled && cfg.voice.speak {
        if let Err(e) = voice::speak(cfg, text) {
            eprintln!("voice: {e:#}");
        }
    }
}

fn repl(p: &dyn Provider, cfg: &Config) -> Result<()> {
    let system = cfg.system.as_deref();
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
                say(cfg, &reply);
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
    #[cfg(feature = "gui")]
    let default_action = Action::Gui;
    #[cfg(not(feature = "gui"))]
    let default_action = Action::Chat;
    let action = cli.action.unwrap_or(default_action);
    if matches!(
        action,
        Action::Login { .. } | Action::Logout { .. } | Action::Accounts
    ) {
        return account_action(&action, &cfg);
    }
    if matches!(action, Action::Listen) {
        println!("{}", voice::listen(&cfg)?);
        return Ok(());
    }
    if let Action::Plugin { name, args } = &action {
        return plugins::launch(&cfg, name, args);
    }
    // The window can start without a working provider so it can be picked there.
    #[cfg(feature = "gui")]
    if matches!(action, Action::Gui) {
        return gui::run(cfg);
    }
    let provider = providers::build(&cfg)?;
    match action {
        Action::Ask { prompt } => {
            let q = prompt.join(" ");
            let reply = provider.chat(cfg.system.as_deref(), &[Message::user(q)])?;
            println!("{reply}");
            say(&cfg, &reply);
            Ok(())
        }
        Action::Login { .. }
        | Action::Logout { .. }
        | Action::Accounts
        | Action::Plugin { .. }
        | Action::Listen => {
            unreachable!()
        }
        Action::Chat => repl(provider.as_ref(), &cfg),
        #[cfg(feature = "gui")]
        Action::Gui => unreachable!(),
    }
}
