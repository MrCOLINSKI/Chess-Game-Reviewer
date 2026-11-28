use std::time::Instant;
fn main() {
    let t = Instant::now();
    let b = review_core::book::Book::get();
    println!("book build: {:?}", t.elapsed());
    let g = review_core::pgn::parse("1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6").unwrap();
    let t = Instant::now();
    for _ in 0..1000 {
        std::hint::black_box(b.opening_of(&g.positions));
    }
    println!("1000 lookups: {:?}", t.elapsed());
}
