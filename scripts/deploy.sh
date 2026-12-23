#!/usr/bin/env bash
set -euo pipefail

# Example cross-compilation & deploy script for lilas-deck
# Configure targets via environment variables:
#   CLIENT_HOST=cyberdeck-client DAEMON_HOST=cyberdeck-node ./scripts/deploy.sh

CLIENT_HOST="${CLIENT_HOST:-}"
DAEMON_HOST="${DAEMON_HOST:-}"

cargo test --workspace
cargo build --release --target armv7-unknown-linux-musleabihf -p lilas-tui
cargo build --release --target aarch64-unknown-linux-musl -p lilas-daemon -p lilas-tui

if [[ -n "$CLIENT_HOST" ]]; then
    scp target/armv7-unknown-linux-musleabihf/release/lilas-tui "${CLIENT_HOST}:~/.local/bin/lilas-tui"
fi

if [[ -n "$DAEMON_HOST" ]]; then
    scp target/aarch64-unknown-linux-musl/release/lilas-daemon "${DAEMON_HOST}:~/.local/bin/lilas-daemon"
    scp target/aarch64-unknown-linux-musl/release/lilas-tui "${DAEMON_HOST}:~/.local/bin/lilas-tui"
fi
