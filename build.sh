#!/usr/bin/env bash
# CI build (GitHub Actions -> Cloudflare Pages): install Rust + Trunk, build into web/dist.
set -euo pipefail
if command -v rustup >/dev/null 2>&1; then
  rustup target add wasm32-unknown-unknown
else
  curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable --target wasm32-unknown-unknown
  . "$HOME/.cargo/env"
fi
# Trunk, checked against the SHA-256 published with the release.
TRUNK_URL=https://github.com/trunk-rs/trunk/releases/download/v0.22.2/trunk-x86_64-unknown-linux-gnu.tar.gz
TRUNK_SHA256=26fca8a9952e46cd7d8b8b9a2e2c1786c090fc14b8e10b6678ab4d0f9f1a385f
TRUNK_TGZ="$(mktemp)"
curl -sSfL -o "$TRUNK_TGZ" "$TRUNK_URL"
echo "$TRUNK_SHA256  $TRUNK_TGZ" | sha256sum -c --quiet -
tar -xzf "$TRUNK_TGZ" -C "$HOME/.cargo/bin"
cd web && trunk build --release
# Which commit this build is, so the deploy can check the live site serves it.
if [ -n "${GITHUB_SHA:-}" ]; then echo "$GITHUB_SHA" > dist/version.txt; fi
# The profile API (server/, Rust) runs as the site's worker for /api/* (web/_routes.json).
cd ../server
cargo install worker-build --version 0.9.0 --locked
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
