//! Versions the data files the app fetches: a hash of each file goes into its URL, so the
//! files can be cached for good and still update on a deploy. Also indexes the puzzle set,
//! which is split into rating bands (`assets/puzzles/NN.txt`, sorted by rating) so the app
//! downloads only the band it needs.
use std::fmt::Write;
use std::path::Path;

/// FNV-1a: plenty to tell two versions of a file apart.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let dir = Path::new(&dir);

    let book = dir.join("../core/data/openings.txt");
    println!("cargo:rerun-if-changed={}", book.display());
    let bytes = std::fs::read(&book).unwrap_or_else(|e| panic!("{}: {e}", book.display()));
    println!("cargo:rustc-env=OPENINGS_VERSION={:016x}", hash(&bytes));
    let master = dir.join("../core/data/master_book.bin");
    println!("cargo:rerun-if-changed={}", master.display());
    let bytes = std::fs::read(&master).unwrap_or_else(|e| panic!("{}: {e}", master.display()));
    println!("cargo:rustc-env=MASTER_VERSION={:016x}", hash(&bytes));

    // (file, version, lowest rating, highest rating) per band, lowest band first.
    let bands_dir = dir.join("assets/puzzles");
    println!("cargo:rerun-if-changed={}", bands_dir.display());
    let mut files: Vec<_> = std::fs::read_dir(&bands_dir)
        .unwrap_or_else(|e| panic!("{}: {e}", bands_dir.display()))
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    files.sort();
    let mut out = String::from("&[\n");
    for path in &files {
        println!("cargo:rerun-if-changed={}", path.display());
        let text =
            std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let ratings: Vec<u32> = text
            .lines()
            .filter_map(|l| l.split('\t').nth(3)?.parse().ok())
            .collect();
        let (lo, hi) = (ratings.iter().min(), ratings.iter().max());
        let (Some(lo), Some(hi)) = (lo, hi) else {
            panic!("{}: no puzzles", path.display());
        };
        let name = path.file_name().unwrap().to_string_lossy();
        let _ = writeln!(
            out,
            "    (\"/puzzles/{name}\", \"{:016x}\", {lo}, {hi}),",
            hash(text.as_bytes())
        );
    }
    out.push(']');
    let target = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("puzzle_bands.rs");
    std::fs::write(target, out).expect("write puzzle_bands.rs");
}
