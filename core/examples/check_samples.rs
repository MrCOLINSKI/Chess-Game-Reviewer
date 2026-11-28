//! Verifies a file of move lists parses: cargo run -p review-core --example check_samples -- FILE
fn main() {
    let path = std::env::args().nth(1).expect("file");
    for (i, line) in std::fs::read_to_string(path).unwrap().lines().enumerate() {
        match review_core::pgn::parse(line) {
            Ok(g) => println!(
                "{i}: ok, {} plies, last {}",
                g.moves.len(),
                g.moves.last().unwrap().san
            ),
            Err(e) => println!("{i}: ERROR {e}"),
        }
    }
}
