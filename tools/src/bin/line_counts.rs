//! Counts how often ordinary games play each named line (not part of the site).
//!
//! `count` reads a Lichess rated-games dump (`lichess_db_standard_rated_*.pgn.zst`, CC0) from
//! stdin, or just the start of one: the stream may end anywhere. Bullet games are left out. It
//! writes two counts per line of `openings.txt`: the games that got to a position with the
//! line's name (so also those that went on into a sub-line), and those where this line's was
//! the last named position. `apply` adds such files up into the last column of `openings.txt`.
//!
//! `curl -s URL | head -c 250M | cargo run -p tools --release --bin line_counts -- count a.txt`
//! `cargo run -p tools --release --bin line_counts -- apply a.txt b.txt…`
use review_core::book::lines;
use review_core::pgn::san_tokens;
use shakmaty::{san::San, zobrist::Zobrist64, Chess, EnPassantMode, Position};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};

fn key(pos: &Chess) -> u64 {
    pos.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0
}

const DATA: &str = "core/data/openings.txt";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("count") => count(
            &args[1],
            args.get(2).map_or(3, |t| t.parse().expect("threads")),
        ),
        Some("apply") => apply(&args[1..]),
        _ => eprintln!("count out.txt [threads] | apply counts.txt…"),
    }
}

fn apply(files: &[String]) {
    let text = std::fs::read_to_string(DATA).expect(DATA);
    let mut sums = vec![[0u32; 2]; text.lines().count()];
    for f in files {
        let counts = std::fs::read_to_string(f).expect(f);
        assert_eq!(counts.lines().count(), sums.len(), "{f}");
        for (sum, l) in sums.iter_mut().zip(counts.lines()) {
            for (s, n) in sum.iter_mut().zip(l.split(' ')) {
                *s += n.parse::<u32>().expect(f);
            }
        }
    }
    let out: String = text
        .lines()
        .zip(&sums)
        .map(|(l, [reached, last])| {
            let mut cols: Vec<&str> = l.split('\t').take(5).collect();
            cols.resize(5, "");
            format!("{}\t{reached} {last}\n", cols.join("\t"))
        })
        .collect();
    std::fs::write(DATA, out).expect(DATA);
    println!("{} games", sums.iter().map(|s| s[1] as u64).sum::<u64>());
}

fn count(out: &str, threads: usize) {
    // Position after each line's own moves -> line; and an id per name.
    let mut at: HashMap<u64, usize> = HashMap::new();
    let mut names: HashMap<&str, usize> = HashMap::new();
    let mut name_of = Vec::new();
    for (i, l) in lines().iter().enumerate() {
        let (positions, _) = l.play();
        at.entry(key(&positions[l.moves.len()])).or_insert(i);
        let n = names.len();
        name_of.push(*names.entry(l.name).or_insert(n));
    }
    let plies = lines().iter().map(|l| l.moves.len()).max().unwrap_or(0);
    let (at, name_of) = (Arc::new(at), Arc::new(name_of));

    let (tx, rx) = sync_channel::<Vec<String>>(16);
    let rx = Arc::new(Mutex::new(rx));
    let workers: Vec<_> = (0..threads)
        .map(|_| {
            let (rx, at, name_of) = (rx.clone(), at.clone(), name_of.clone());
            std::thread::spawn(move || {
                let mut reached = vec![0u32; name_of.len()];
                let mut last = vec![0u32; name_of.len()];
                loop {
                    let batch = rx.lock().unwrap().recv();
                    let Ok(batch) = batch else {
                        return (reached, last);
                    };
                    for text in batch {
                        let mut pos = Chess::default();
                        let mut seen: Vec<usize> = Vec::new();
                        let mut end = None;
                        for tok in san_tokens(&text).iter().take(plies) {
                            let Some(m) = San::from_ascii(tok.as_bytes())
                                .ok()
                                .and_then(|s| s.to_move(&pos).ok())
                            else {
                                break;
                            };
                            pos.play_unchecked(m);
                            if let Some(&i) = at.get(&key(&pos)) {
                                end = Some(i);
                                if !seen.contains(&name_of[i]) {
                                    seen.push(name_of[i]);
                                }
                            }
                        }
                        for n in seen {
                            reached[n] += 1;
                        }
                        if let Some(i) = end {
                            last[i] += 1;
                        }
                    }
                }
            })
        })
        .collect();

    let stdin = BufReader::with_capacity(1 << 20, std::io::stdin());
    let dec = zstd::Decoder::with_buffer(stdin).expect("zstd");
    let (mut skip, mut used) = (false, 0usize);
    let mut batch = Vec::new();
    // Ends quietly at a cut-off stream.
    for line in BufReader::with_capacity(1 << 20, dec)
        .lines()
        .map_while(Result::ok)
    {
        if line.starts_with("[Event ") {
            skip = line.contains("Bullet") || line.contains("UltraBullet");
        } else if !skip && line.starts_with("1.") {
            // The opening only: evals and clocks make the rest long.
            let end = line.floor_char_boundary(plies * 45);
            batch.push(line[..end].to_string());
            used += 1;
            if batch.len() == 2000 {
                tx.send(std::mem::take(&mut batch)).unwrap();
            }
        }
    }
    tx.send(batch).unwrap();
    drop(tx);
    let mut reached = vec![0u32; name_of.len()];
    let mut last = vec![0u32; name_of.len()];
    for w in workers {
        let (r, l) = w.join().unwrap();
        reached.iter_mut().zip(r).for_each(|(a, b)| *a += b);
        last.iter_mut().zip(l).for_each(|(a, b)| *a += b);
    }
    let text: String = (0..name_of.len())
        .map(|i| format!("{} {}\n", reached[name_of[i]], last[i]))
        .collect();
    std::fs::write(out, text).expect("write");
    eprintln!("{used} games");
}
