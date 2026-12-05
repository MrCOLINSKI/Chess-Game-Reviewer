//! Regenerates `web/assets/puzzles/` (rating bands) from the Lichess puzzle database
//! (https://database.lichess.org/lichess_db_puzzle.csv.zst, CC0).
//!
//! `cargo run -p tools --release --bin pick_puzzles -- lichess_db_puzzle.csv.zst`
//! from the repo root. Keeps well-tested, popular puzzles and samples up to
//! `PER_BUCKET` of them per 100-point rating bucket from 500 to 2799 (~10k in all).
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Write};

const PER_BUCKET: usize = 460;

/// Small deterministic generator, so a rerun on the same file picks the same puzzles.
struct Lcg(u64);
impl Lcg {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

struct Puzzle {
    id: String,
    fen: String,
    moves: String,
    rating: u32,
    themes: String,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "puz.csv.zst".into());
    let reader = zstd::Decoder::new(File::open(&path)?)?;
    let mut csv = csv::Reader::from_reader(reader);
    let head = csv.headers()?.clone();
    let col = |name: &str| {
        head.iter()
            .position(|h| h == name)
            .ok_or(format!("no {name} column"))
    };
    let (c_id, c_fen, c_moves, c_rating, c_rd, c_pop, c_plays, c_themes) = (
        col("PuzzleId")?,
        col("FEN")?,
        col("Moves")?,
        col("Rating")?,
        col("RatingDeviation")?,
        col("Popularity")?,
        col("NbPlays")?,
        col("Themes")?,
    );
    let mut rng = Lcg(7);
    // bucket -> (sample, puzzles seen)
    let mut buckets: BTreeMap<u32, (Vec<Puzzle>, u64)> = BTreeMap::new();
    for row in csv.records() {
        let row = row?;
        let num = |i: usize| row.get(i).and_then(|v| v.parse::<i64>().ok()).unwrap_or(-1);
        let rating = num(c_rating);
        if num(c_pop) < 90
            || num(c_plays) < 2000
            || num(c_rd) > 80
            || !(500..2800).contains(&rating)
        {
            continue;
        }
        let p = Puzzle {
            id: row[c_id].to_string(),
            fen: row[c_fen].to_string(),
            moves: row[c_moves].to_string(),
            rating: rating as u32,
            themes: row[c_themes].to_string(),
        };
        // Reservoir sampling per bucket.
        let (sample, seen) = buckets.entry(p.rating / 100).or_default();
        *seen += 1;
        if sample.len() < PER_BUCKET {
            sample.push(p);
        } else {
            let j = rng.below(*seen) as usize;
            if j < PER_BUCKET {
                sample[j] = p;
            }
        }
    }
    let mut all: Vec<Puzzle> = buckets
        .values_mut()
        .flat_map(|(s, _)| s.drain(..))
        .collect();
    all.sort_by_key(|p| p.rating);
    // Rating bands the app fetches one at a time (web/build.rs indexes them).
    const BANDS: usize = 20;
    let dir = std::path::Path::new("web/assets/puzzles");
    std::fs::create_dir_all(dir)?;
    for old in std::fs::read_dir(dir)? {
        std::fs::remove_file(old?.path())?;
    }
    for (i, band) in all.chunks(all.len().div_ceil(BANDS).max(1)).enumerate() {
        let mut out = BufWriter::new(File::create(dir.join(format!("{i:02}.txt")))?);
        for p in band {
            writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}",
                p.id, p.fen, p.moves, p.rating, p.themes
            )?;
        }
    }
    println!("{} puzzles in {} rating buckets", all.len(), buckets.len());
    Ok(())
}
