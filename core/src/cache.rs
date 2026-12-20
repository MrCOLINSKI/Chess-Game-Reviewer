//! Compact text encoding of a finished review's engine evaluations, so the
//! browser can store it and reopen the game without running Stockfish again.
//!
//! One position per line: `<score>|<best uci>|<second score>`, with scores
//! written as `c<cp>` or `m<+/-><moves>` (e.g. `c-34|e7e5|c-50`, `m+3|h5f7|`).
//! An empty line is a position without an evaluation.
use crate::pgn::Game;
use crate::review::PosEval;
use crate::score::Score;

/// Bump when the format or grading inputs change, so stale entries are ignored.
pub const VERSION: u32 = 1;

pub fn enc_score(s: Score) -> String {
    match s {
        Score::Cp(cp) => format!("c{cp}"),
        Score::Mate { white_wins, moves } => {
            format!("m{}{moves}", if white_wins { '+' } else { '-' })
        }
    }
}

pub fn dec_score(s: &str) -> Option<Score> {
    if let Some(cp) = s.strip_prefix('c') {
        return cp.parse().ok().map(Score::Cp);
    }
    let m = s.strip_prefix('m')?;
    let (sign, n) = m.split_at_checked(1)?;
    let white_wins = match sign {
        "+" => true,
        "-" => false,
        _ => return None,
    };
    Some(Score::Mate {
        white_wins,
        moves: n.parse().ok()?,
    })
}

pub fn encode(evals: &[Option<PosEval>]) -> String {
    evals
        .iter()
        .map(|e| match e {
            None => String::new(),
            Some(e) => format!(
                "{}|{}|{}",
                enc_score(e.score),
                e.best.as_deref().unwrap_or(""),
                e.second.map(enc_score).unwrap_or_default()
            ),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Decode `expected` positions; None if the data is malformed or the wrong length.
pub fn decode(text: &str, expected: usize) -> Option<Vec<Option<PosEval>>> {
    let out: Option<Vec<Option<PosEval>>> = text
        .split('\n')
        .map(|line| {
            if line.is_empty() {
                return Some(None);
            }
            let mut parts = line.split('|');
            let score = dec_score(parts.next()?)?;
            let best = parts.next().filter(|b| !b.is_empty()).map(str::to_owned);
            let second = match parts.next() {
                Some("") | None => None,
                Some(s) => Some(dec_score(s)?),
            };
            Some(Some(PosEval {
                score,
                best,
                second,
            }))
        })
        .collect();
    out.filter(|v| v.len() == expected)
}

/// Stable identity of a game: its start position and moves (FNV-1a, hex).
pub fn game_key(game: &Game) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |s: &str| {
        for b in s.bytes().chain(std::iter::once(b' ')) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    feed(&game.fen_at(0));
    for m in &game.moves {
        feed(&m.uci);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pgn::parse;

    #[test]
    fn round_trip() {
        let evals = vec![
            Some(PosEval {
                score: Score::Cp(-34),
                best: Some("e7e5".into()),
                second: Some(Score::Cp(-50)),
            }),
            None,
            Some(PosEval {
                score: Score::Mate {
                    white_wins: true,
                    moves: 3,
                },
                best: Some("h5f7".into()),
                second: None,
            }),
            Some(PosEval {
                score: Score::Mate {
                    white_wins: false,
                    moves: 0,
                },
                best: None,
                second: None,
            }),
        ];
        let text = encode(&evals);
        assert_eq!(decode(&text, 4), Some(evals));
        assert_eq!(decode(&text, 5), None);
        assert_eq!(decode("garbage|x", 1), None);
    }

    #[test]
    fn key_depends_on_moves() {
        let a = parse("1. e4 e5").unwrap();
        let b = parse("1. e4 c5").unwrap();
        assert_eq!(
            game_key(&a),
            game_key(&parse("[White \"x\"]\n1. e4 e5 *").unwrap())
        );
        assert_ne!(game_key(&a), game_key(&b));
    }
}
