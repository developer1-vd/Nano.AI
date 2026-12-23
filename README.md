# Nano.AI
lil desktop ai assistant like siri but you can connect to a model provider or point to a LLM written in Rust (RS)

Voice is **optional** and off by default (see [Voice](#voice)).

## Backends
| Provider | Flag | API key env var | Default model |
|----------|------|-----------------|---------------|
| Claude   | `-p claude`  | `ANTHROPIC_API_KEY` | `claude-sonnet-5-5` |
| OpenAI   | `-p openai`  | `OPENAI_API_KEY`    | `gpt-4o` |
| Gemini   | `-p gemini`  | `GEMINI_API_KEY`    | `gemini-2.0-flash` |
| Any local LLM via a command | `-c "<cmd>"` | – | – |

## Accounts
| Account | How it works | Setup |
|---------|--------------|-------|
| **Google** (`-p google-account`) | OAuth 2.0 + PKCE sign-in in your browser, used with the Gemini API | Create a Google Cloud OAuth client of type *Desktop app*, put it in `[google] client_id/client_secret` (or `GOOGLE_CLIENT_ID/SECRET`), then `nano-ai login google` (or the **Sign in with Google** button) |
| **Claude** (`-p claude-account`) | Runs the official `claude -p` CLI, which uses your signed-in Claude account | Install Claude Code, run `claude` and `/login` |
| **ChatGPT** (`-p chatgpt-account`) | Runs the official `codex exec -` CLI, which uses your signed-in ChatGPT account | Install Codex CLI, then `nano-ai login chatgpt` |

Anthropic and OpenAI don't offer third-party apps a sign-in for consumer accounts, so Claude/ChatGPT
accounts go through their own CLIs; Nano.AI never sees those credentials. Google tokens are stored in
`~/.config/nano-ai/google_tokens.json` (mode 600). `nano-ai accounts` shows what's available.

## Usage
Running `nano-ai` with no subcommand opens the desktop window (pick a provider at the top, type at the bottom).
On Linux it needs the usual X11/Wayland + OpenGL libraries (e.g. `libxkbcommon-x11-0`).
Build without the window with `cargo build --no-default-features`.
```bash
cargo run --release -- ask "what's a good name for a cat?"   # one-shot
cargo run --release -- -p gemini chat                         # interactive in the terminal
cargo run --release -- -c "./my-rust-llm --model tiny.gguf"   # point at your own LLM
```
In chat: `/clear` resets the conversation, `/exit` quits.

### Local LLM command
The command is run without a shell; the conversation goes to its **stdin** and the reply is read from **stdout**.
By default stdin is a text transcript ending in `Assistant:`. With `json = true` it is
`{"system": "...", "messages": [{"role": "user", "content": "..."}]}`.

## Config
Optional `~/.config/nano-ai/config.toml` (or `--config path`):
```toml
provider = "claude"            # claude | openai | gemini | command
system = "You are Nano, a concise, friendly desktop assistant."

[claude]
model = "claude-sonnet-5-5"    # api_key = "..." also works; env vars are preferred
[openai]
base_url = "https://api.openai.com/v1"   # any OpenAI-compatible server
[gemini]
model = "gemini-2.0-flash"
[command]
run = "./my-rust-llm --fast"
json = false
```

## Bolt
A little servo-bot lives at the top of the window and cheers you up: it reacts while Nano thinks, celebrates when the answer arrives,
comforts you if something fails, and dozes off when idle. **Click it** for a pat. (The same Bolt lives in Servo.)

## Voice
Off by default. Turn it on in the config:
```toml
[voice]
enabled = true     # shows a "Speak" button; `nano-ai listen` prints what you say
speak = true       # also read replies aloud
seconds = 6        # how long to record per question
stt = "openai"     # Whisper API (uses OPENAI_API_KEY) — or a local command, e.g. "whisper-cli -m model.bin -f {file} -nt"
# record = "arecord -q -f S16_LE -r 16000 -c 1 -d {secs} {file}"   # default: first of arecord / sox / ffmpeg found
# tts = "espeak-ng"                                                  # text arrives on stdin; default: espeak-ng / spd-say / say / PowerShell
```
No audio libraries are linked: Nano uses the recorder and speech tools already on your machine (or the commands you set), and with `stt`
set to a local command nothing leaves your computer. Click **Speak**, talk, and Nano sends what it heard.

## Plugins
Nano launches plugins as separate programs: `nano-ai plugin servo /path/to/project`, or **Open Servo** in the window's Settings menu.
[Servo](https://github.com/developer1-vd/Servo.AI) is the coding-assistant plugin. Point Nano at it with
`[plugins] servo = "/path/to/servo"` in the config (default: `servo` on your PATH).

## Install on Windows (winget)
Releases are built by `.github/workflows/release.yml` when a `v*` tag is pushed: it publishes `nano-ai-vX.Y.Z-windows-x64.zip` and
generates the winget manifest (`packaging/winget/make-manifest.sh`) for `developer1-vd.NanoAI`. Once that manifest is accepted into
[winget-pkgs](https://github.com/microsoft/winget-pkgs):
```powershell
winget install developer1-vd.NanoAI
```

## Install on Linux
- **AppImage** (attached to each release): `chmod +x Nano.AI-*.AppImage && ./Nano.AI-*.AppImage`. Build it yourself with `packaging/appimage/build.sh`.
- **Flatpak** (`io.github.developer1_vd.NanoAI`): see [packaging/flatpak](packaging/flatpak/README.md) to build and install locally.
  The Flatpak sandbox cannot run programs from your host, so for the local-LLM command, Claude/ChatGPT account and plugin features prefer the AppImage.

## Development
```bash
cargo test
```
