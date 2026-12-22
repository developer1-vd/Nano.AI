#!/usr/bin/env bash
# Generate the winget manifest (version + installer + defaultLocale) for a Nano.AI release.
#
#   packaging/winget/make-manifest.sh 0.1.0 [OUT_DIR] [ZIP_FILE]
#
# The installer URL is the GitHub release asset built by .github/workflows/release.yml.
# The SHA-256 is computed from ZIP_FILE if given, otherwise from the downloaded release asset.
# OUT_DIR defaults to ./manifests/d/developer1-vd/NanoAI/<version> (the winget-pkgs layout).
set -euo pipefail

VERSION="${1:?usage: make-manifest.sh VERSION [OUT_DIR] [ZIP_FILE]}"
OUT="${2:-manifests/d/developer1-vd/NanoAI/$VERSION}"
ZIP="${3:-}"
ID="developer1-vd.NanoAI"
SCHEMA=1.28.0
REPO="https://github.com/developer1-vd/Nano.AI"
URL="$REPO/releases/download/v$VERSION/nano-ai-v$VERSION-windows-x64.zip"

if [[ ! "$VERSION" =~ ^[0-9]+(\.[0-9]+)*$ ]]; then
  echo "version must look like 1.2.3 (got '$VERSION')" >&2; exit 2
fi

cleanup=
if [[ -z "$ZIP" ]]; then
  ZIP="$(mktemp)"; cleanup="$ZIP"
  curl -fsSL "$URL" -o "$ZIP"
fi
trap '[[ -n "$cleanup" ]] && rm -f "$cleanup"' EXIT

if command -v sha256sum >/dev/null; then HASH="$(sha256sum "$ZIP" | cut -d' ' -f1)"
else HASH="$(shasum -a 256 "$ZIP" | cut -d' ' -f1)"; fi
HASH="$(echo "$HASH" | tr 'a-f' 'A-F')"
DATE="$(date -u +%F)"

mkdir -p "$OUT"

cat > "$OUT/$ID.yaml" <<YAML
# yaml-language-server: \$schema=https://aka.ms/winget-manifest.version.$SCHEMA.schema.json

PackageIdentifier: $ID
PackageVersion: $VERSION
DefaultLocale: en-US
ManifestType: version
ManifestVersion: $SCHEMA
YAML

cat > "$OUT/$ID.installer.yaml" <<YAML
# yaml-language-server: \$schema=https://aka.ms/winget-manifest.installer.$SCHEMA.schema.json

PackageIdentifier: $ID
PackageVersion: $VERSION
InstallerLocale: en-US
InstallerType: zip
Commands:
- nano-ai
ReleaseDate: $DATE
Installers:
- Architecture: x64
  NestedInstallerType: portable
  NestedInstallerFiles:
  - RelativeFilePath: nano-ai.exe
    PortableCommandAlias: nano-ai
  InstallerUrl: $URL
  InstallerSha256: $HASH
ManifestType: installer
ManifestVersion: $SCHEMA
YAML

cat > "$OUT/$ID.locale.en-US.yaml" <<YAML
# yaml-language-server: \$schema=https://aka.ms/winget-manifest.defaultLocale.$SCHEMA.schema.json

PackageIdentifier: $ID
PackageVersion: $VERSION
PackageLocale: en-US
Publisher: developer1-vd
PublisherUrl: https://github.com/developer1-vd
PackageName: Nano.AI
PackageUrl: $REPO
License: GPL-3.0
LicenseUrl: $REPO/blob/main/LICENSE
ShortDescription: A tiny Siri-style desktop AI assistant for Claude, OpenAI, Gemini or your own local LLM
Description: |-
  Nano.AI is a small desktop AI assistant. Connect a model provider (Claude, OpenAI or Gemini),
  sign in with a Google account, or point it at any local LLM through a command. Includes an
  optional voice mode and a plugin launcher for the Servo coding assistant.
Moniker: nano-ai
Tags:
- ai
- assistant
- chatbot
- claude
- gemini
- llm
- openai
- rust
ReleaseNotesUrl: $REPO/releases/tag/v$VERSION
ManifestType: defaultLocale
ManifestVersion: $SCHEMA
YAML

echo "Wrote winget manifest for $ID $VERSION to $OUT"
echo "Installer: $URL"
echo "SHA-256:   $HASH"
