# Hindsight — chess.com and Lichess game review with Stockfish 19

Enter a chess.com or Lichess username (or paste a Lichess game link), pick a game, get a full engine review:
move labels (Brilliant, Great, Best, Excellent, Good, Book, Forced, Inaccuracy, Mistake, Miss, Blunder),
accuracy per player, eval bar + graph, best-move arrows, opening name. Paste-a-PGN works too.
Move classes use expected points scaled to each player's rating (the same eval swing costs a 2200 more than an 800); a Miss is letting go of a winning position the opponent's error handed you without falling into a losing one.
Lichess games come from its public export API (`core/src/lichess.rs` maps them onto the chess.com models):
"Latest games" (last 100), then any month back to the account's creation; routes `#/lu/<user>` and `#/lr/…`.

**Puzzles** (`#/puzzles`): ~8,700 tactics from the [Lichess puzzle database](https://database.lichess.org/#puzzles)
(CC0). You get a puzzle rating (Elo against each puzzle's rating) and puzzles are picked near it. A
prompt and two-step hint come from the puzzle's themes; a wrong move stays on the board with a red
cross (Retry / Solution / Next), correct moves get a tick, with a timer and streak.
`cargo run -p tools --release --bin pick_puzzles -- lichess_db_puzzle.csv.zst` regenerates the set.

**Openings** (`#/openings`): nine courses (Italian, Ruy Lopez, London, Queen's Gambit, Sicilian, Caro-Kann,
King's Indian, King's Gambit, opening traps), 29 lines of 13–24 moves from `core/data/courses.txt`, each move
with a hand-written explanation (lines checked with Stockfish). Each line has two steps: play it step by step guided by arrows, with the reason for every move, then play it from memory (hints and mistakes count); clean runs come back for review after 1, 3, 7, 16 and 35 days
(`core/src/course.rs`, progress in localStorage). A combo counter and day streak track drills, a clean run gets confetti, and any line can be played on against Stockfish from where the book ends. The search bar sits at the top of the page; next to the courses, an explorer with famous gambits and all 3,865 named lines of the Lichess `chess-openings` set (CC0), including
1,284 gambits, grouped into 149 families. Search by name, ECO code or moves; step through any line with a plain-English note on every move
(develops, pins, attacks, eyes f7, offers the gambit pawn, sacrifices…, from `core/src/teach.rs`), see
which named opening you're in at each move, and branch into the book's other moves from any position; every line and gambit has a guided lesson (step by step with a reason for each move, then from memory); quick practice as either side against the book (a clean run marks it learned; progress shows per
family), drill random lines, then play on from the
end of the line against Stockfish from ~400 Elo to full strength (below 1320 a shallow multi-line search with a weighted random pick, so weak levels blunder like beginners and fall for gambits; 1350–2500 via `UCI_LimitStrength`). Every line continues past its name with the main line from master-game opening books (gm2001/komodo polyglot books, each move checked with Stockfish), then Stockfish fills every line to at least twenty moves (`tools deepen_openings`); practise from any move to learn long lines in chunks; search ignores apostrophes, accents and spelling variants; the move list colours named, book and engine moves differently.

**Sound:** move, capture, castle, check, promotion, wrong-move and solved sounds are synthesized with
Web Audio (`web/src/sound.rs`, no audio files); the speaker button in the top bar mutes them.

A quick depth-8 pass makes the review usable within seconds, then a second pass refines it at the
chosen depth. Finished reviews are saved in the browser (localStorage, last 200), so reopening a game is instant.

Everything runs in the browser — no server:

- **Rust → WebAssembly** (Leptos) for the whole app: chess.com API client, PGN parsing,
  move legality (`shakmaty`), opening book, UCI parsing, classification and accuracy.
- **Stockfish 19** (WASM build from `stockfish.js` 19.0.1, "lite" NNUE, single-threaded): one engine per spare core, each in its own Web Worker,
  splitting the game's positions between them (much faster than the multi-threaded WASM build).
  Browsers without WebAssembly SIMD (iOS/iPadOS before 16.4) get Stockfish's plain-JavaScript build instead, with one engine and a lighter default depth; iPhones, iPads and low-memory devices run at most two engines with a smaller hash.
  The worker pool and UCI protocol are Rust too (`web/src/engine.rs`); the only JavaScript is Stockfish's own build and the wasm-bindgen loader.
- **Data on demand:** the opening book (`core/data/openings.txt`, 3,865 lines) and the puzzle set
  aren't compiled into the app; it fetches them the first time a page needs them
  (`web/src/assets.rs`, retrying on a weak connection), with a hash of each file in the URL
  (`web/build.rs`) so browsers keep them until they change. The puzzles are split into 20 rating
  bands (`web/assets/puzzles/NN.txt`): only the bands near the player's rating are downloaded
  (~85 KB instead of ~410 KB). Native builds and tests compile the book in.
- **Profiles:** sign in with a username and password (`#/account`) and course progress,
  learned openings and the puzzle rating sync across devices. The password never leaves the
  browser: it is stretched with PBKDF2 (600k rounds) and only the result is sent; the server
  stores a salted hash of that. Progress from two devices is merged, never overwritten
  (`core/src/sync.rs`). Server: `server/` (Rust, `worker` crate), run by Cloudflare Pages as the site's worker for `/api/*`, storing in KV.
- **Linked accounts:** link a chess.com and/or Lichess account on the profile page (synced).
  Every game in it is scanned for its opening with the opening book (`web/src/scan.rs`, no
  engine, so a month takes seconds) and the profile shows your favourite openings as White and
  as Black. Scans are kept per device and only fetch new months afterwards.

## Layout

| Path | What |
|---|---|
| `core/` | Pure Rust logic, unit-tested natively (`cargo test -p review-core`) |
| `web/` | Leptos UI, Stockfish assets, `_headers`, `index.html` |
| `server/` | Profile API in Rust (Cloudflare worker; `build.sh` builds it into `web/dist/_worker.js`) |
| `tools/` | Offline Rust tools: `pick_puzzles` (puzzle set from the Lichess dump), `deepen_openings` (main-line continuations from Polyglot books + Stockfish), `serve` (local static server) |
| `e2e/` | Browser tests in Rust (Chromium over the DevTools protocol, fake chess.com/Lichess APIs): `smoke` (search to finished review; fails on page errors), `data` (data files on demand, failures and recovery), `profile` (profiles, sync across two browsers, pictures) |

## Build

```bash
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
cd web && trunk build          # output: web/dist
```

Dev server: `cd web && trunk serve`, or `cargo run -p tools --release --bin serve` to serve a release build on port 8080.

## Deploy

Live at https://hindsight-5ru.pages.dev (Cloudflare Pages).

Every push to `main` runs `.github/workflows/deploy.yml`: `build.sh` installs Rust and Trunk,
builds into `web/dist`, and `wrangler pages deploy` uploads it to the `hindsight` Pages project.
It needs the repo secret `CLOUDFLARE_API_TOKEN` (a token with *Account → Cloudflare Pages → Edit*).

Profiles need a KV namespace bound to the Pages project as `PROFILES` (dashboard: Workers & Pages →
hindsight → Settings → Bindings → Add → KV namespace). Without it the API answers 503 and the
profile page says profiles aren't switched on.

`web/_headers` (copied into `dist`) sets long cache lifetimes for the engine and assets, and
security headers (no framing, no plugins); `web/_redirects` maps old file names.

## Tests

```bash
cargo test -p review-core -p server
cd web && trunk build && cd .. && cargo run -p tools --release --bin serve &
cargo run -p e2e --bin smoke -- http://127.0.0.1:8080/
cargo run -p e2e --bin data -- http://127.0.0.1:8080/   # data files, failures and Retry, request sharing (SLOW=1: timeouts)
# Profiles need the API too: build the worker (end of build.sh), serve with wrangler's local KV
npx wrangler pages dev web/dist --kv PROFILES --port 8790 &
cargo run -p e2e --bin profile -- http://localhost:8790/
```

## License

Hindsight's code is licensed under the [GNU GPL v3.0 or later](LICENSE). Bundled third-party assets keep their own licences, listed below.

## Credits / licences

- Stockfish 19 — GPLv3 (`web/assets/stockfish/COPYING.txt`), WASM port by Nathan Rugg.
- Pieces (picked on the profile page, Merida by default) — Merida by Armando Hernandez Marroquin (GPLv2+), Celtic by Maurizio Monge (MIT), Kosal by Kosal Sen (CC BY 4.0), all via Lichess; Classic by Cburnett (CC BY-SA 3.0), via cm-chessboard. Sprites built with `cargo run -p tools --bin piece_sprites`.
- Opening names — lichess-org/chess-openings (CC0).
- Move-classification and time-control icons (`web/assets/icons`) are from chess.com's public brand resources (chess.com/article/view/chess-com-brand-resources).
- Not affiliated with chess.com; uses its public API.
