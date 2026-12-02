//! Versions the data files the app fetches (`openings.txt`, `puzzles.txt`): a hash of each
//! file goes into its URL, so the files can be cached for good and still update on a deploy.
use std::path::Path;

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    for (var, file) in [
        ("OPENINGS_VERSION", "../core/data/openings.txt"),
        ("PUZZLES_VERSION", "assets/puzzles.txt"),
    ] {
        let path = Path::new(&dir).join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        // FNV-1a: plenty to tell two versions of a file apart.
        let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        println!("cargo:rustc-env={var}={hash:016x}");
    }
}
