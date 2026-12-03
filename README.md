# Nano.AI
lil desktop ai assistant like siri but you can connect to a model provider or point to a LLM written in Rust (RS)

Voice is **not** included yet — it will be added once it works with passing tests.

## Backends
| Provider | Flag | API key env var | Default model |
|----------|------|-----------------|---------------|
| Claude   | `-p claude`  | `ANTHROPIC_API_KEY` | `claude-sonnet-5-5` |
| OpenAI   | `-p openai`  | `OPENAI_API_KEY`    | `gpt-4o` |
| Gemini   | `-p gemini`  | `GEMINI_API_KEY`    | `gemini-2.0-flash` |
| Any local LLM via a command | `-c "<cmd>"` | – | – |

## Usage
```bash
cargo run --release -- ask "what's a good name for a cat?"   # one-shot
cargo run --release -- -p gemini chat                         # interactive (default)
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

## Development
```bash
cargo test
```
