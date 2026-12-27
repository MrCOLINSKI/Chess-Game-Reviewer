# Development

## Build

```bash
rustup target add wasm32-unknown-unknown
cargo install trunk --locked   # Rust itself: the version in rust-toolchain.toml
cd web && trunk build --release      # output: web/dist
```

Dev server: `cd web && trunk serve`, or `cargo run -p tools --release --bin serve` to serve a
release build on port 8080.

The profile API (`server/`) is built separately with `worker-build` and copied into
`web/dist/_worker.js` (see the end of `build.sh`).

## Checks

CI (`.github/workflows/ci.yml`) runs these on every push and pull request:

```bash
cargo fmt --check
cargo clippy --workspace --release -- -D warnings
cargo clippy -p web --target wasm32-unknown-unknown --release -- -D warnings
cargo test --workspace --release
```

## Browser tests

Rust tests that drive Chromium over the DevTools protocol, with fake chess.com/Lichess APIs:

```bash
cd web && trunk build --release && cd ..
cargo run -p tools --release --bin serve &                    # http://127.0.0.1:8080
cargo run -p e2e --bin smoke -- http://127.0.0.1:8080/        # search to finished review
cargo run -p e2e --bin data  -- http://127.0.0.1:8080/        # data files, failures and Retry (SLOW=1: timeouts)
cargo run -p e2e --bin flows -- http://127.0.0.1:8080/        # promotion, play to mate, drills, hints, history, theme

# Profiles need the API too: build the worker (end of build.sh), then serve with local KV
npx wrangler pages dev web/dist --kv PROFILES --d1 PROGRESS_DB --port 8790 &
cargo run -p e2e --bin profile -- http://localhost:8790/
```

The same commands work against the live site (`https://hindsight-chess.pages.dev/`).
`E2E_CPU_SLOWDOWN=4` slows the page's CPU (like CI's machine) and `E2E_PROFILE_DIR=/some/dir`
gives a run its own Chrome profile, so two runs can share a machine.

## Data tools

| Command | What it does |
|---|---|
| `cargo run -p tools --release --bin pick_puzzles -- lichess_db_puzzle.csv.zst` | Picks the puzzle set from the Lichess puzzle dump into `web/assets/puzzles/` |
| `cargo run -p tools --release --bin deepen_openings -- BOOK.bin [BOOK.bin…]` | Extends every opening line with master-book moves (Polyglot books, first that knows the position wins), then Stockfish (`stockfish` on PATH or `STOCKFISH=`) |
| `cargo run -p tools --release --bin line_counts -- count\|apply …` | Counts how often each opening is played in a Lichess rated-games dump, for the order of the lists on the Openings page |
| `cargo run -p tools --bin piece_sprites -- <dir> <out.svg> "<credit>"` | Builds a piece-set sprite for `web/src/ui/board/pieces/` |
| `cargo run -p tools --release --bin calibrate` | Calibrates accuracy and move classes against reference reviews |
| `MASTER_BIN=8 RARE_BELOW=5 cargo run -p tools --release --bin book_stats -- core/data/master_book.bin 2000 40 lichess_db_broadcast_*.pgn.zst` | Rebuilds the master-games book positions from Lichess broadcast dumps |
| `cargo run -p tools --release --bin brilliant_bench -- analyze\|deep\|score\|features\|classes\|book\|convert …` | Measures Brilliant detection against chess.com labels (CSV `game_id,ply,uci,chesscom_class`); `classes` writes every move with both labels and the grading inputs; `features` the model inputs for refitting `core/src/brilliant.rs`. Set `RATINGS=`, and `SWAP_MISS_BLUNDER=1` for the strong-player set (see the top of the file) |

## Deploy

Live at https://hindsight-chess.pages.dev (Cloudflare Pages).

Every push to `main` runs `.github/workflows/deploy.yml`: `build.sh` installs Rust and Trunk,
builds into `web/dist`, and `wrangler pages deploy` uploads it to the `hindsight-chess` Pages
project.
It deploys only after the checks in `ci.yml` (fmt, clippy, unit tests) and the `smoke`, `data`
and `flows` browser tests against the fresh `web/dist` pass. After uploading, it checks that the live site's
`/version.txt` (the commit, written by `build.sh`) matches.
It needs the repo secret `CLOUDFLARE_API_TOKEN` (a token with *Account → Cloudflare Pages → Edit*).

Progress is stored in a D1 database bound as `PROGRESS_DB` (same place, D1 database); the worker
makes its table and moves each profile over from KV at its next save. Without that binding
progress stays in KV, which takes 1,000 writes a day on the free plan.

Profiles need a KV namespace bound to the Pages project as `PROFILES` (dashboard: Workers & Pages →
hindsight-chess → Settings → Bindings → Add → KV namespace). Without it the API answers 503 and the
profile page says profiles aren't switched on.

`web/_headers` (copied into `dist`) sets long cache lifetimes for the engine and assets, and
security headers (no framing, no plugins).

`web/_routes.json` sends `/api/*` and the large build files (app and engine WebAssembly, styles,
opening book, puzzles) to the worker. The end of `build.sh` runs `precompress/`, which writes a
strongest-level brotli copy (`.br`) of each; the worker sends that copy as it is to browsers that
accept brotli. The CDN only compresses on the fly at a fast level, so this is 10-20% less to
download (the app's WebAssembly: 634 KB -> 504 KB).

`web/assets/sw.js` is the service worker that makes the site work offline: the page is fetched
network-first (cached copy offline), content-hashed files, the engine and the versioned data
files cache-first. Files of older builds are dropped when a newer page arrives. e2e tabs bypass
it (faked downloads have to reach the page), and the Rust driver can't run it reliably, so check
offline use by hand after changing it: open the site, visit Puzzles, Openings and Play, then turn
the network off (DevTools, Network, Offline) and reload; each page should still work.
