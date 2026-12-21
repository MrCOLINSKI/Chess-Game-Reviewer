//! Rough timings of the core's heavy paths (not part of the site):
//! `cargo run -p review-core --release --example bench_core`
use review_core::book::{lines, name_keys, search_key, Book};
use review_core::pgn::parse;
use review_core::review::{review, PosEval};
use review_core::score::Score;
use std::time::Instant;

fn main() {
    let t = Instant::now();
    let n = lines().len();
    println!("lines(): {n} in {:?}", t.elapsed());
    let t = Instant::now();
    let b = Book::get();
    println!("Book::get(): {:?}", t.elapsed());
    let _ = b;

    // Search: filter + sort like the openings page does.
    let t = Instant::now();
    let keys = name_keys();
    println!("name_keys(): {:?}", t.elapsed());
    for q in ["g", "e", "gambit", "sicilian"] {
        let qk = search_key(q);
        let t = Instant::now();
        let mut hits: Vec<usize> = (0..n).filter(|&i| keys[i].matches(&qk)).collect();
        hits.sort_by_key(|&i| (keys[i].rank(&qk), lines()[i].moves.len()));
        println!("search {q:?}: {} hits, {:?}", hits.len(), t.elapsed());
    }

    // review() on a long game with every position evaluated.
    // A long legal game: a deterministic walk through the legal moves.
    let mut pos = shakmaty::Chess::default();
    let mut sans = Vec::new();
    for i in 0..160usize {
        use shakmaty::Position;
        let ms = pos.legal_moves();
        if ms.is_empty() {
            break;
        }
        let m = ms[(i * 7 + 3) % ms.len()];
        sans.push(shakmaty::san::San::from_move(&pos, m).to_string());
        pos = pos.play(m).unwrap();
    }
    let pgn = sans.join(" ");
    let g = parse(&pgn).unwrap();
    let evals: Vec<Option<PosEval>> = (0..g.positions.len())
        .map(|i| {
            Some(PosEval {
                score: Score::Cp(((i as i32 * 37) % 300) - 150),
                best: Some(g.moves.get(i).map(|m| m.uci.clone()).unwrap_or_default()),
                second: Some(Score::Cp(-200)),
            })
        })
        .collect();
    let t = Instant::now();
    let reps = 200;
    for _ in 0..reps {
        std::hint::black_box(review(&g, &evals));
    }
    println!(
        "review() {} plies: {:?} each",
        g.moves.len(),
        t.elapsed() / reps
    );
    puzzles();
}

fn puzzles() {
    // The puzzle set ships as numbered chunks: read them all, in order.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/assets/puzzles");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    files.sort();
    let mut text = String::new();
    for f in &files {
        text.push_str(&std::fs::read_to_string(f).unwrap());
        if !text.ends_with('\n') {
            text.push('\n');
        }
    }
    let t = Instant::now();
    let all = review_core::puzzle::parse_all(&text);
    println!("puzzles: {} parsed in {:?}", all.len(), t.elapsed());
}
