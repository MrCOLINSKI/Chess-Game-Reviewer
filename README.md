# Hindsight

Free chess game review for chess.com and Lichess, with Stockfish 19 running in your browser.
Written in Rust and compiled to WebAssembly.

**Live:** https://hindsight-chess.pages.dev

## Features

- **Game review**: enter a chess.com or Lichess username, paste a Lichess link or a PGN.
  Every move gets a label (Brilliant, Great, Best, Excellent, Good, Book, Forced,
  Inaccuracy, Mistake, Miss, Blunder), plus accuracy, an eval bar and graph, best-move arrows
  and the opening name, plus where the game left the book. Reviews are saved in the browser.
  Afterwards, retry your mistakes as puzzles.
- **Puzzles**: about 8,700 Lichess puzzles picked near your puzzle rating, with hints, a timer,
  streaks and a theme filter. A daily puzzle, the same for everyone.
- **Play Stockfish**: a full game at a chosen strength, then review it in one click.
- **Openings**: nine hand-written courses and all 3,177 named Lichess openings (3,865 move orders), grouped by
  family and variation. Learn a line step by step, then from memory, with spaced repetition.
  Play on against Stockfish at any strength.
- **Profiles** (optional): sync progress across devices, link chess.com/Lichess accounts to see
  your favourite openings as White and as Black.
- Light and dark mode, four piece sets, works on phones and iPads. Installable, and works
  offline once visited (a small service worker, `web/assets/sw.js`).

More detail: [docs/features.md](docs/features.md).

## Project layout

| Path | What |
|---|---|
| `core/` | Chess logic: PGN, review and classification, opening book, courses, puzzles, sync. Unit-tested natively. |
| `web/` | The app (Leptos, compiled to WebAssembly). `src/pages/` one module per page, `src/ui/` board, icons and sounds, `src/services/` APIs, Stockfish pool, storage. Static files in `assets/`. |
| `server/` | Profile API, a Rust Cloudflare worker for `/api/*`; also sends the big build files precompressed. |
| `precompress/` | Build step: strongest-level brotli copies of the big build files. |
| `tools/` | Offline Rust tools that build the data files (puzzles, opening lines, piece sprites) and a local server. |
| `e2e/` | Browser tests in Rust (Chromium over the DevTools protocol, fake chess.com/Lichess APIs). |
| `docs/` | [Features in detail](docs/features.md), [development, testing and deploy](docs/development.md), [running the site without a developer](docs/running-the-site.md). |

## Quick start

```bash
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
cd web && trunk serve        # http://127.0.0.1:8080
```

Tests, data tools and deployment: [docs/development.md](docs/development.md).

## License

Hindsight's code is licensed under the [GNU GPL v3.0 or later](LICENSE). Bundled third-party assets keep their own licences, listed below.

## Credits / licences

- Stockfish 19 — GPLv3 (`web/assets/stockfish/COPYING.txt`), WASM port by Nathan Rugg.
- Pieces (picked on the profile page, Merida by default) — Merida by Armando Hernandez Marroquin (GPLv2+), Celtic by Maurizio Monge (MIT), Kosal by Kosal Sen (CC BY 4.0), all via Lichess; Classic by Cburnett (CC BY-SA 3.0), via cm-chessboard. Sprites built with `cargo run -p tools --bin piece_sprites`.
- Opening names — lichess-org/chess-openings (CC0).
- Move-classification and time-control icons (`web/assets/icons`) are from chess.com's public brand resources (chess.com/article/view/chess-com-brand-resources).
- Not affiliated with chess.com; uses its public API.
