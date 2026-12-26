#!/usr/bin/env bash
# CI build (GitHub Actions -> Cloudflare Pages): install Rust + Trunk, build into web/dist.
set -euo pipefail
if command -v rustup >/dev/null 2>&1; then
  rustup toolchain install # the version and target in rust-toolchain.toml
else
  curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
  . "$HOME/.cargo/env"
  rustup toolchain install
fi
# Trunk, checked against the SHA-256 published with the release (musl: runs on any Linux).
TRUNK_URL=https://github.com/trunk-rs/trunk/releases/download/v0.22.2/trunk-x86_64-unknown-linux-musl.tar.gz
TRUNK_SHA256=4a90216d93c553f3d8b7401fce0dee588e0fb1eb1c6a379ebac81fabe820f25b
TRUNK_TGZ="$(mktemp)"
curl -sSfL -o "$TRUNK_TGZ" "$TRUNK_URL"
echo "$TRUNK_SHA256  $TRUNK_TGZ" | sha256sum -c --quiet -
tar -xzf "$TRUNK_TGZ" -C "$HOME/.cargo/bin"
cd web && trunk build --release
# Which commit this build is, so the deploy can check the live site serves it.
if [ -n "${GITHUB_SHA:-}" ]; then echo "$GITHUB_SHA" > dist/version.txt; fi
# The profile API (server/, Rust) runs as the site's worker for /api/* (web/_routes.json).
cd ../server
# From its own download, checked: `cargo install` by name fails if a version is ever withdrawn.
WB_SHA256=bdcd75703783317d833b09c6724d5e4f642ad23804d8d14e3ac362e990c7cab7
WB_DIR="$(mktemp -d)"
curl -sSfL -o "$WB_DIR/wb.crate" https://static.crates.io/crates/worker-build/worker-build-0.9.0.crate
echo "$WB_SHA256  $WB_DIR/wb.crate" | sha256sum -c --quiet -
tar -xzf "$WB_DIR/wb.crate" -C "$WB_DIR"
cargo install --path "$WB_DIR/worker-build-0.9.0" --locked
worker-build --release
mkdir -p ../web/dist/_worker.js
cp build/index.js ../web/dist/_worker.js/server.js
cp build/index_bg.wasm ../web/dist/_worker.js/
# Pages wants a plain { fetch } export; worker-build exports a class. One-line adapter:
echo 'import S from "./server.js"; export default { fetch: (r, env, ctx) => new S(ctx, env).fetch(r) };' \
  > ../web/dist/_worker.js/index.js
# Strongest-level brotli copies of the biggest files, which the worker sends as they are.
cd ..
cargo run --release -p precompress -- web/dist
