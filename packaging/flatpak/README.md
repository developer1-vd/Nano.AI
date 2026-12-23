# Flatpak

App id: `io.github.developer1_vd.NanoAI`

## Build and run locally
```bash
flatpak install --user flathub org.freedesktop.Platform//25.08 org.freedesktop.Sdk//25.08 org.freedesktop.Sdk.Extension.rust-stable//25.08
flatpak-builder --user --install --force-clean build-dir packaging/flatpak/io.github.developer1_vd.NanoAI.yml
flatpak run io.github.developer1_vd.NanoAI
```

## Regenerate `cargo-sources.json` (after any Cargo.lock change)
Flathub builds offline, so every crate is listed as a source:
```bash
python3 -m venv /tmp/fbt && /tmp/fbt/bin/pip install aiohttp toml tomlkit
curl -fsSLO https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/master/cargo/flatpak-cargo-generator.py
/tmp/fbt/bin/python flatpak-cargo-generator.py Cargo.lock -o packaging/flatpak/cargo-sources.json
```

## Sandbox notes
- Config lives in `~/.var/app/io.github.developer1_vd.NanoAI/config/nano-ai/`.
- The sandbox can't run programs installed on your host, so the "local LLM command" provider and the
  Claude/ChatGPT account (`claude`, `codex`) and plugin features only work with programs available *inside* the
  sandbox. Use the AppImage or a native install for those, or grant `--talk-name=org.freedesktop.Flatpak`
  and wrap your command with `flatpak-spawn --host`.
- Voice needs `arecord`/`sox`/`ffmpeg` and a TTS tool inside the sandbox, or a command you configure.

## Submitting to Flathub
Open a PR against the `new-pr` branch of `flathub/flathub` with the manifest (git-tag source form), `cargo-sources.json`
and nothing else; see https://docs.flathub.org/docs/for-app-authors/submission.
