#!/usr/bin/env bash
# CI build (GitHub Actions -> Cloudflare Pages): install Rust + Trunk, build into web/dist.
set -euo pipefail
curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable --target wasm32-unknown-unknown
. "$HOME/.cargo/env"
curl -sSL https://github.com/trunk-rs/trunk/releases/download/v0.22.2/trunk-x86_64-unknown-linux-gnu.tar.gz | tar -xz -C "$HOME/.cargo/bin"
cd web && trunk build --release
