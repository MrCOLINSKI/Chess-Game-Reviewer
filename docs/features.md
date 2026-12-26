# Features in detail

## Game review

Enter a chess.com or Lichess username (or paste a Lichess game link), pick a game, get a full engine review:
move labels (Brilliant, Great, Best, Excellent, Good, Book, Forced, Inaccuracy, Mistake, Miss, Blunder),
accuracy per player (the average of its moves' accuracies, each from the win chance Stockfish says it lost, on the open lichess curve), eval bar + graph, best-move arrows, opening name. Paste-a-PGN works too.
Every grade but Brilliant comes from Stockfish's evaluation alone: the win chance a move gives up on that same curve, whoever plays it (the player's rating doesn't matter). Under 2 points is Excellent, 2 to 5 Good, and from there Lichess's open cut-offs: 5 Inaccuracy, 10 Mistake, 15 Blunder. Best is the engine's own move (or any checkmate). Book lasts as long as the game stays on a named opening line that masters play (5+ games) or in positions reached in 8+ master games (247k games between 2000+ players from Lichess's broadcast database, CC0; `core/data/master_book.bin`, built by `tools book_stats`): that matches 91% of chess.com's Book moves (up from 67%), and 91% of our Book calls are chess.com's too. Opening names still follow every named line. A Miss is letting go of a winning position (65%+) that the opponent's mistake or blunder handed you, without ending up losing (under 40%). Forced mates have their own rule (`review::mate_slip`, after Lichess's), because the win-chance curve is flat when a side is far ahead: walking into one is a Blunder, or a Mistake / Inaccuracy when already 7 / 10 pawns down; letting your own go is a Miss, an Inaccuracy when still 10 pawns up, or a Blunder when it leaves you losing. Great is the engine's move when its second choice would be a blunder, unless it only takes back or the position is losing anyway.
Brilliant (`core/src/brilliant.rs`): the move must leave a knight, bishop, rook or queen to be taken
for at least two pawns more than it took itself, measured with a real exchange evaluation (legal
moves only, so pins count), must not be played out of check or promote, must not lose more than
12 win-chance points, and the mover must not already be 6+ pawns of material ahead. A small logistic model then decides, from facts like whether the offered piece
is the one that moved, whether it was already hanging last move, the mover's counter-threats,
material lead, mate after acceptance, and how good the engine's second choice was. Fitted on
chess.com's own labels (77,696 moves from 1,005 strong-player games): on 338 held-out games it
finds 78% of chess.com's Brilliants (the old single rule found 39%), with 63 extra awards instead
of 120, most of them moves chess.com called Best or Great. On 292 games of a ~400-rated player
(chess.com's complete Brilliant list for the account) it finds 6 of 11 with 6 extra awards.
Lichess games come from its public export API (`core/src/lichess.rs` maps them onto the chess.com models):
"Latest games" (last 100), then any month back to the account's creation; routes `#/lu/<user>` and `#/lr/…`.

A quick depth-8 pass makes the review usable within seconds, then a second pass refines it at the
chosen depth. Finished reviews are saved in the browser (localStorage, last 200), so reopening a game is instant.

## Puzzles

Route `#/puzzles`. About 8,700 tactics from the [Lichess puzzle database](https://database.lichess.org/#puzzles)
(CC0). You get a puzzle rating (Elo against each puzzle's rating) and puzzles are picked near it. A
prompt and two-step hint come from the puzzle's themes; a wrong move stays on the board with a red
cross (Retry / Solution / Next), correct moves get a tick, with a timer and streak.
`cargo run -p tools --release --bin pick_puzzles -- lichess_db_puzzle.csv.zst` regenerates the set.

## Openings

Route `#/openings`. Nine courses (Italian, Ruy Lopez, London, Queen's Gambit, Sicilian, Caro-Kann,
King's Indian, King's Gambit, opening traps), 29 lines of 13–24 moves from `core/data/courses.txt`, each move
with a hand-written explanation (lines checked with Stockfish). Each line has two steps: play it step by step guided by arrows, with the reason for every move, then play it from memory (hints and mistakes count); clean runs come back for review after 1, 3, 7, 16 and 35 days; a course's page also lists every named line of its opening under the lessons
(`core/src/course.rs`, progress in localStorage). A combo counter and day streak track drills, a clean run gets confetti, and any line can be played on against Stockfish from where the book ends. The search bar sits at the top of the page; next to the courses, an explorer with famous gambits and all 3,177 named openings (3,865 move orders) of the Lichess `chess-openings` set (CC0), including
1,284 gambits, grouped into 112 families (`core/src/family.rs` puts openings the set splits up, like the King's Gambit Accepted or the London System lines, under one). Families, the variations in each and their lines are ranked by how often they are played on Lichess (blitz and slower games, counted by `tools line_counts` into the last column of `core/data/openings.txt`). Search by name, ECO code or moves; step through any line with a plain-English note on every move
(develops, pins, attacks, eyes f7, offers the gambit pawn, sacrifices…, from `core/src/teach.rs`), see
which named opening you're in at each move, and branch into the book's other moves from any position; every line and gambit has a guided lesson (step by step with a reason for each move, then from memory); quick practice as either side against the book (a clean run marks it learned; progress shows per
family), drill random lines, then play on from the
end of the line against Stockfish from ~400 Elo to full strength (below 1320 a shallow multi-line search with a weighted random pick, so weak levels blunder like beginners and fall for gambits; 1350–2500 via `UCI_LimitStrength`). Every line continues past its name with the main line from master-game opening books (gm2001/komodo polyglot books, each move checked with Stockfish), then Stockfish fills every line to at least twenty moves (`tools deepen_openings`); practise from any move to learn long lines in chunks; search ignores apostrophes, accents and spelling variants; the move list colours named, book and engine moves differently.

## Sound

move, capture, castle, check, promotion, wrong-move and solved sounds are synthesized with
Web Audio (`web/src/ui/sound.rs`, no audio files); the speaker button in the top bar mutes them.

## How it works

Everything runs in the browser; the only server part is the optional profile sync:

- **Rust → WebAssembly** (Leptos) for the whole app: chess.com API client, PGN parsing,
  move legality (`shakmaty`), opening book, UCI parsing, classification and accuracy.
- **Stockfish 19** (WASM build from `stockfish.js` 19.0.1, "lite" NNUE, single-threaded): one engine per spare core, each in its own Web Worker,
  splitting the game's positions between them (much faster than the multi-threaded WASM build).
  Browsers without WebAssembly SIMD (iOS/iPadOS before 16.4) get Stockfish's plain-JavaScript build instead, with one engine and a lighter default depth; iPhones, iPads and low-memory devices run at most two engines with a smaller hash.
  The worker pool and UCI protocol are Rust too (`web/src/services/engine.rs`); the only JavaScript is Stockfish's own build and the wasm-bindgen loader.
- **Data on demand:** the opening book (`core/data/openings.txt`, 3,865 lines) and the puzzle set
  aren't compiled into the app; it fetches them the first time a page needs them
  (`web/src/services/assets.rs`, retrying on a weak connection), with a hash of each file in the URL
  (`web/build.rs`) so browsers keep them until they change. The puzzles are split into 20 rating
  bands (`web/assets/puzzles/NN.txt`): the band nearest the player's rating comes first (~20 KB gzipped) so the
  first puzzle shows fast; the others follow in the background for offline use. Native builds and tests compile the book in.
- **Profiles:** sign in with a username and password (`#/account`) and course progress,
  learned openings and the puzzle rating sync across devices. The password never leaves the
  browser: it is stretched with PBKDF2 (600k rounds) and only the result is sent; the server
  stores a salted hash of that. Progress from two devices is merged, never overwritten
  (`core/src/sync.rs`). Server: `server/` (Rust, `worker` crate), run by Cloudflare Pages as the site's worker for `/api/*`, storing in KV.
- **Linked accounts:** link a chess.com and/or Lichess account on the profile page (synced).
  Every game in it is scanned for its opening with the opening book (`web/src/services/scan.rs`, no
  engine, so a month takes seconds) and the profile shows your favourite openings as White and
  as Black. Scans are kept per device; afterwards only the newest month is checked for new games: every
  minute with the profile open, and when you come back to the site (at most every 5 minutes).
