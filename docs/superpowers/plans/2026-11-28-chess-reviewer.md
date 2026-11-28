# Chess Game Reviewer Implementation Plan

> Executed natively (user said "build it").

**Goal:** Browser chess.com game reviewer, Rust/WASM + Stockfish 19 WASM, static deploy to Netlify.
**Architecture:** Cargo workspace. `core` = pure Rust (PGN, UCI parsing, opening book, classification, accuracy, chess.com JSON) tested natively. `web` = Leptos CSR UI compiled with Trunk; tiny JS glue drives Stockfish worker.
**Tech:** Rust, Leptos 0.8 (csr), shakmaty, serde, gloo-net, Trunk, stockfish.js 19.0.1 (lite; multi-thread when cross-origin isolated, else single).
**Spec:** docs/superpowers/specs/2026-11-28-chess-reviewer-design.md

## Global Constraints
- Static output only (`web/dist`), Netlify `_headers` sets COOP/COEP.
- Assets: cburnett pieces (CC BY-SA 3.0, attributed), lichess chess-openings TSV (CC0).

## Review Focus
- Games from custom start positions / variants (chess960, odd FEN) → skip or handle, never crash.
- Username with no games / typo / 404 → clear message.
- Mate scores and terminal positions (checkmate, stalemate) → no NaN, sensible bar.
- Very short games (resign move 1) and very long games (150+ plies).
- Switching games mid-analysis → old analysis cancelled, no mixed results.

## Tasks
1. Workspace + `core::uci` (parse info/bestmove lines → Score{Cp|Mate}, best move, pv).
2. `core::pgn` (headers + SAN movetext → positions, UCI, SAN; strips comments/clocks/NAGs/variations).
3. `core::book` (opening TSV → book positions + names via zobrist).
4. `core::review` (win%, accuracy, classification incl. Brilliant/Great/Miss/Book).
5. `core::chesscom` (archives + games JSON → GameSummary).
6. `web`: engine glue, board SVG, eval bar, graph, move list, views (home/games/review), styles.
7. Build, Netlify config, README.
8. Haiku QA agents (usability + bugs) with mocked chess.com, fix findings.
