# Hindsight — chess.com game review with Stockfish 19

Enter a chess.com username, pick a game, get a full engine review:
move labels (Brilliant, Great, Best, Excellent, Good, Book, Forced, Inaccuracy, Mistake, Miss, Blunder),
accuracy per player, eval bar + graph, best-move arrows, opening name. Paste-a-PGN works too.

A quick depth-8 pass makes the review usable within seconds, then a second pass refines it at the
chosen depth. Finished reviews are saved in the browser (localStorage, last 200), so reopening a game is instant.

Everything runs in the browser — no server:

- **Rust → WebAssembly** (Leptos) for the whole app: chess.com API client, PGN parsing,
  move legality (`shakmaty`), opening book, UCI parsing, classification and accuracy.
- **Stockfish 19** (WASM build from `stockfish.js` 19.0.1, "lite" NNUE) in a Web Worker.
  Multi-threaded when the page is cross-origin isolated (the `_headers` file does this on Netlify),
  single-threaded fallback otherwise. `web/engine.js` is ~70 lines of glue that only passes UCI strings.

## Layout

| Path | What |
|---|---|
| `core/` | Pure Rust logic, unit-tested natively (`cargo test -p review-core`) |
| `web/` | Leptos UI, Stockfish assets, `_headers`, `index.html` |
| `e2e/` | Local server with Netlify-like headers + Playwright smoke test (mocked chess.com) |

## Build

```bash
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
cd web && trunk build          # output: web/dist
```

Dev server: `cd web && trunk serve` (single-threaded engine, since it lacks the COOP/COEP headers),
or `python3 e2e/serve.py 8080` after building to test with headers.

## Deploy to Netlify

**From GitHub (recommended):** Netlify → *Add new site* → *Import an existing project* → GitHub →
pick this repo and branch → *Deploy*. Build settings come from `netlify.toml` (installs Rust,
downloads Trunk, runs `trunk build`); the first build takes a few minutes.

**Manual:** build locally, then drag `web/dist` onto Netlify's deploy page
(or `netlify deploy --prod --dir web/dist`).

`web/_headers` (copied into `dist`) sets `Cross-Origin-Opener-Policy`/`Cross-Origin-Embedder-Policy`
so Stockfish can use multiple threads.

## Tests

```bash
cargo test -p review-core
cd web && trunk build && cd .. && python3 e2e/serve.py 8080 &
node e2e/smoke.js http://127.0.0.1:8080/
```

## Credits / licences

- Stockfish 19 — GPLv3 (`web/assets/stockfish/COPYING.txt`), WASM port by Nathan Rugg.
- Pieces — Cburnett (CC BY-SA 3.0), via cm-chessboard.
- Opening names — lichess-org/chess-openings (CC0).
- Move-classification and time-control icons (`web/assets/icons`) are from chess.com's public brand resources (chess.com/article/view/chess-com-brand-resources).
- Not affiliated with chess.com; uses its public API.
