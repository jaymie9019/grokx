#!/usr/bin/env bash
# Bootstrap installer for the `grokx` CLI.
# Downloads the latest prebuilt binary from GitHub Releases for the current
# platform and installs it to ~/.local/bin/grokx. Idempotent and no-sudo.
set -euo pipefail

REPO="jaymie9019/grokx"
INSTALL_DIR="${GROKX_INSTALL_DIR:-$HOME/.local/bin}"
BIN="$INSTALL_DIR/grokx"

# If grokx is already available, do nothing (unless GROKX_FORCE=1).
if [ "${GROKX_FORCE:-0}" != "1" ] && command -v grokx >/dev/null 2>&1; then
  echo "grokx already installed: $(command -v grokx)"
  grokx --version 2>/dev/null || true
  exit 0
fi

os="$(uname -s)"
arch="$(uname -m)"
target=""
case "$os" in
  Darwin)
    case "$arch" in
      arm64|aarch64) target="aarch64-apple-darwin" ;;
      x86_64)        target="x86_64-apple-darwin" ;;
    esac ;;
  Linux)
    case "$arch" in
      x86_64) target="x86_64-unknown-linux-gnu" ;;
    esac ;;
esac

if [ -z "$target" ]; then
  echo "Unsupported platform: $os/$arch." >&2
  echo "Build from source instead: cargo install --git https://github.com/$REPO" >&2
  exit 1
fi

url="https://github.com/$REPO/releases/latest/download/grokx-${target}.tar.gz"
echo "Downloading grokx ($target) from $url"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

if ! curl -fsSL "$url" -o "$tmp/grokx.tar.gz"; then
  echo "Download failed. No release asset for $target yet?" >&2
  echo "Fallback: cargo install --git https://github.com/$REPO" >&2
  exit 1
fi

tar -xzf "$tmp/grokx.tar.gz" -C "$tmp"
mkdir -p "$INSTALL_DIR"
mv "$tmp/grokx" "$BIN"
chmod +x "$BIN"
# Clear macOS quarantine if present (curl downloads usually aren't quarantined,
# but be defensive so Gatekeeper doesn't block the binary).
if [ "$os" = "Darwin" ]; then
  xattr -d com.apple.quarantine "$BIN" 2>/dev/null || true
fi

echo "Installed: $BIN"
"$BIN" --version || true

# PATH hint: the skill can always call the binary by full path, but the user
# will want it on PATH for manual commands like `grokx login`.
case ":$PATH:" in
  *":$INSTALL_DIR:"*) : ;;
  *)
    echo ""
    echo "NOTE: $INSTALL_DIR is not on your PATH."
    echo "Add it (e.g. to ~/.zshrc or ~/.bashrc):"
    echo "    export PATH=\"$INSTALL_DIR:\$PATH\""
    echo "Until then, invoke grokx by full path: $BIN"
    ;;
esac
