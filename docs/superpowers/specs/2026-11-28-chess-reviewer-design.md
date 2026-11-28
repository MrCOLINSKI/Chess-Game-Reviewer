# Chess Game Reviewer — Design

## Intent
chess.com-style game review for a user's past chess.com games. Fast, Rust-first, deployable to Netlify (static).

## Goals
- Enter chess.com username → browse past games by month → open one → full Stockfish 19 review.
- Review: board, eval bar, move list with classifications (Brilliant, Great, Best, Excellent, Good, Book, Inaccuracy, Mistake, Miss, Blunder), accuracy per player, eval graph, best-move arrow, keyboard nav.
- Clean, simple, not boring UI (dark, one accent, colored badges).

## Non-goals
- Live play, accounts, server backend, copying chess.com art/branding.

## Constraints
- Netlify static hosting → no server. Rust compiled to WASM, runs in browser.
- Stockfish is C++; use the Stockfish 19 WASM build (`stockfish` npm 19.0.1) in a Web Worker.

## Approaches
1. **Rust/WASM (Leptos) + Stockfish WASM worker** — chosen. Only fits static hosting; all logic in Rust.
2. Rust server + Stockfish native — needs a non-Netlify host. Rejected.
3. Desktop/terminal app — doesn't fit Netlify. Rejected.

## Decided
- Rust: UI (Leptos CSR), chess.com API fetch, PGN parse, legality (shakmaty), classification, accuracy.
- Minimal JS glue only for the Stockfish worker.
- Output: `dist/` folder for Netlify.
- QA by Haiku agents before delivery.

## Left to builder
- Classification thresholds, accuracy formula (chess.com-like win% based), styling details.
