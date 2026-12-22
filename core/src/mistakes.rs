//! "Your mistakes": positions from the player's own reviewed games where they went wrong,
//! kept as puzzles that come back on the same widening schedule as opening lines.
//!
//! Stored as text, one card per line, fields split by `|`:
//! `id|fen|last|played|best|score|class|vs|day|level|due`.
use crate::cache::{dec_score, enc_score};
use crate::course::{Memory, MAX_LEVEL};
use crate::pgn::Game;
use crate::retry::mistakes;
use crate::review::{Class, PosEval, Review};
use crate::score::Score;
use shakmaty::{CastlingMode, Color};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

/// Most cards kept (about 20 KB, small enough to sync); the best-known go first when
/// there are more.
pub const KEEP: usize = 150;

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// The game's key and the ply, so a game reviewed twice adds nothing new.
    pub id: String,
    /// The position before the mistake (the player to move).
    pub fen: String,
    /// The opponent's move that led to it (UCI), if any.
    pub last: String,
    /// The move played in the game (UCI).
    pub played: String,
    /// The engine's best move (UCI), if known.
    pub best: String,
    /// The position's evaluation (White's point of view).
    pub score: Score,
    pub class: Class,
    /// The opponent's name.
    pub vs: String,
    /// The day it was added (days since the Unix epoch).
    pub day: u32,
    pub mem: Memory,
}

impl Card {
    /// Due today or earlier. A new card (level 0) is due on the day it was added.
    pub fn is_due(&self, today: u32) -> bool {
        self.mem.due <= today
    }
    /// After a try: first-time solves wait longer each time, misses come back tomorrow.
    /// A new card found at the first look is known already: it skips the next-day check
    /// (else a find and a miss would both bring it back tomorrow).
    pub fn after_try(&mut self, solved: bool, today: u32) {
        let from = if solved && self.mem.level == 0 {
            Memory {
                level: 1,
                due: today,
            }
        } else {
            self.mem
        };
        self.mem = from.after_drill(u32::from(!solved), today);
    }
    /// Move number as written before the move: "23." for White, "23..." for Black.
    pub fn move_no(&self) -> String {
        let mut f = self.fen.split(' ');
        let black = f.nth(1) == Some("b");
        let n = f.nth(3).and_then(|n| n.parse::<u32>().ok()).unwrap_or(1);
        format!("{n}{}", if black { "..." } else { "." })
    }
}

/// Names and the like can't break the format.
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| {
            if matches!(c, '|' | '\n' | '\r') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

pub fn format(cards: &[Card]) -> String {
    cards
        .iter()
        .map(|c| {
            let class = Class::ALL.iter().position(|&k| k == c.class).unwrap_or(0);
            format!(
                "{}|{}|{}|{}|{}|{}|{class}|{}|{}|{}|{}",
                clean(&c.id),
                c.fen,
                c.last,
                c.played,
                c.best,
                enc_score(c.score),
                clean(&c.vs),
                c.day,
                c.mem.level,
                c.mem.due
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Cards from stored text; broken lines are skipped.
pub fn parse(text: &str) -> Vec<Card> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split('|').collect();
            let [id, fen, last, played, best, score, class, vs, day, level, due] = f[..] else {
                return None;
            };
            Some(Card {
                id: id.into(),
                fen: fen.into(),
                last: last.into(),
                played: played.into(),
                best: best.into(),
                score: dec_score(score)?,
                class: *Class::ALL.get(class.parse::<usize>().ok()?)?,
                vs: vs.into(),
                day: day.parse().ok()?,
                mem: Memory {
                    level: level.parse::<u8>().ok()?.min(MAX_LEVEL),
                    due: due.parse().ok()?,
                },
            })
        })
        .collect()
}

/// The cards for `side`'s mistakes, misses and blunders in a reviewed game (none for a
/// Chess960 game, whose positions a plain FEN can't hold).
pub fn from_review(
    game: &Game,
    review: &Review,
    evals: &[Option<PosEval>],
    side: Color,
    vs: &str,
    today: u32,
) -> Vec<Card> {
    if game.mode == CastlingMode::Chess960 {
        return Vec::new();
    }
    let key = crate::cache::game_key(game);
    mistakes(review, Some(side))
        .into_iter()
        .filter_map(|ply| {
            let e = evals.get(ply - 1)?.as_ref()?;
            let class = review.moves.get(ply - 1)?.as_ref()?.class;
            Some(Card {
                id: format!("{key}:{ply}"),
                fen: game.fen_at(ply - 1),
                last: ply
                    .checked_sub(2)
                    .map(|p| game.moves[p].uci.clone())
                    .unwrap_or_default(),
                played: game.moves[ply - 1].uci.clone(),
                best: e.best.clone().unwrap_or_default(),
                score: e.score,
                class,
                vs: vs.to_string(),
                day: today,
                mem: Memory {
                    level: 0,
                    due: today,
                },
            })
        })
        .collect()
}

/// Adds `new` cards (skipping ones already there) and returns how many were added. Over
/// `KEEP`, the best-known cards go first (highest level), the oldest among them.
pub fn add(deck: &mut Vec<Card>, new: Vec<Card>) -> usize {
    let before = deck.len();
    let mut seen: HashSet<String> = deck.iter().map(|d| d.id.clone()).collect();
    for c in new {
        if seen.insert(c.id.clone()) {
            deck.push(c);
        }
    }
    let added = deck.len() - before;
    if deck.len() > KEEP {
        // Drop the best-known (highest level), the oldest among them. Then by id, never by
        // place in the list: two synced devices must drop the same card, or each would keep
        // handing back the one the other dropped.
        let mut order: Vec<usize> = (0..deck.len()).collect();
        order.sort_by(|&i, &j| {
            let key = |c: &Card| (Reverse(c.mem.level), c.day);
            (key(&deck[i]), &deck[i].id).cmp(&(key(&deck[j]), &deck[j].id))
        });
        let mut drop = vec![false; deck.len()];
        for &i in &order[..deck.len() - KEEP] {
            drop[i] = true;
        }
        let mut i = 0;
        deck.retain(|_| {
            i += 1;
            !drop[i - 1]
        });
    }
    added
}

/// Two devices' decks combined: every card from either, each with the state from its most
/// recent try (then the higher level, then the later due day).
pub fn merge(local: &[Card], remote: &[Card]) -> Vec<Card> {
    let mut out: Vec<Card> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for c in remote.iter().chain(local) {
        match at.get(c.id.as_str()) {
            Some(&i) => {
                let key = |m: Memory| (m.drilled_on(), m.level, m.due);
                if key(c.mem) > key(out[i].mem) {
                    out[i].mem = c.mem;
                }
            }
            None => {
                at.insert(&c.id, out.len());
                out.push(c.clone());
            }
        }
    }
    out.sort_by_key(|c| c.day);
    let mut deck = Vec::new();
    add(&mut deck, out);
    deck
}

/// Indexes of the cards due today, the longest-waiting first.
pub fn due(deck: &[Card], today: u32) -> Vec<usize> {
    let mut d: Vec<usize> = (0..deck.len()).filter(|&i| deck[i].is_due(today)).collect();
    d.sort_by_key(|&i| (deck[i].mem.due, deck[i].day));
    d
}

/// The first day a card comes due after today, if any.
pub fn next_due(deck: &[Card], today: u32) -> Option<u32> {
    deck.iter().map(|c| c.mem.due).filter(|&d| d > today).min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::review;

    fn card(id: &str, level: u8, due: u32, day: u32) -> Card {
        Card {
            id: id.into(),
            fen: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1".into(),
            last: "e2e4".into(),
            played: "f7f6".into(),
            best: "e7e5".into(),
            score: Score::Cp(30),
            class: Class::Mistake,
            vs: "some|one".into(),
            day,
            mem: Memory { level, due },
        }
    }

    #[test]
    fn round_trips_and_skips_broken_lines() {
        let deck = vec![card("a:2", 0, 100, 100), card("b:7", 3, 120, 90)];
        let text = format(&deck);
        let back = parse(&format!("{text}\nnot a card\n"));
        assert_eq!(back.len(), 2);
        assert_eq!(back[1].mem, Memory { level: 3, due: 120 });
        assert_eq!(back[0].vs, "some one");
        assert_eq!(back[0].class, Class::Mistake);
        assert_eq!(back[0].move_no(), "1...");
    }

    #[test]
    fn corrupt_levels_are_clamped() {
        let mut text = format(&[card("a:2", 3, 100, 100)]);
        text = text.replace("|3|100", "|250|100");
        let mut back = parse(&text);
        assert_eq!(back[0].mem.level, MAX_LEVEL);
        back[0].after_try(true, 100);
        assert_eq!(back[0].mem.level, MAX_LEVEL);
    }

    #[test]
    fn schedule_and_due_order() {
        let mut c = card("a:2", 0, 100, 100);
        assert!(c.is_due(100));
        c.after_try(true, 100);
        // Found first time: back in 3 days, not tomorrow like a miss.
        assert_eq!(c.mem, Memory { level: 2, due: 103 });
        // Practised early and found again: no change.
        c.after_try(true, 101);
        assert_eq!(c.mem, Memory { level: 2, due: 103 });
        c.after_try(true, 103);
        assert_eq!(c.mem, Memory { level: 3, due: 110 });
        c.after_try(false, 104);
        assert_eq!(c.mem, Memory { level: 1, due: 105 });
        // A new card missed comes back tomorrow; found the next day, it waits 3 days.
        let mut m = card("b:2", 0, 100, 100);
        m.after_try(false, 100);
        assert_eq!(m.mem, Memory { level: 1, due: 101 });
        m.after_try(true, 101);
        assert_eq!(m.mem, Memory { level: 2, due: 104 });
        // Merging picks up the day of the last try for a card skipped ahead.
        let mut n = card("c:2", 0, 100, 100);
        n.after_try(true, 100);
        assert_eq!(n.mem.drilled_on(), 100);
        let deck = vec![
            card("x", 1, 99, 90),
            card("y", 0, 100, 100),
            card("z", 2, 103, 80),
        ];
        assert_eq!(due(&deck, 100), vec![0, 1]);
        assert_eq!(next_due(&deck, 100), Some(103));
    }

    #[test]
    fn add_skips_repeats_and_drops_the_best_known() {
        let mut deck: Vec<Card> = (0..KEEP)
            .map(|i| card(&format!("g:{i}"), 1, 100, 100))
            .collect();
        deck[5].mem.level = 5;
        assert_eq!(add(&mut deck, vec![card("g:1", 0, 100, 100)]), 0);
        assert_eq!(add(&mut deck, vec![card("new", 0, 100, 100)]), 1);
        assert_eq!(deck.len(), KEEP);
        assert!(!deck.iter().any(|c| c.id == "g:5"));
        assert!(deck.iter().any(|c| c.id == "new"));
    }

    #[test]
    fn merge_keeps_both_and_the_later_try() {
        let a = vec![card("x", 1, 101, 90), card("y", 0, 100, 100)];
        let b = vec![card("x", 2, 105, 90), card("z", 0, 98, 98)];
        let m = merge(&a, &b);
        assert_eq!(m.len(), 3);
        assert_eq!(m.iter().find(|c| c.id == "x").unwrap().mem.level, 2);
    }

    #[test]
    fn full_decks_settle_on_the_same_cards() {
        // More cards than are kept, all from one day, half of them on each device.
        let of = |r: std::ops::Range<usize>| -> Vec<Card> {
            r.map(|i| card(&format!("g{i:03}"), 0, 100, 100)).collect()
        };
        let (a, b) = (of(0..KEEP), of(40..KEEP + 40));
        let on_a = merge(&a, &b);
        let on_b = merge(&b, &on_a);
        assert_eq!(on_a.len(), KEEP);
        // Neither device has anything left to send.
        assert_eq!(on_b, on_a);
        assert_eq!(merge(&on_a, &on_b), on_b);
        // The same new card saved on two different days: one of them wins on both.
        let (x, y) = (vec![card("x", 0, 100, 100)], vec![card("x", 0, 103, 103)]);
        assert_eq!(merge(&x, &y)[0].mem, merge(&y, &x)[0].mem);
    }

    #[test]
    fn cards_from_a_reviewed_game() {
        // 2.g4?? lets Black mate at once.
        let game = crate::pgn::parse("1. f3 e5 2. g4 Qh4# 0-1").unwrap();
        let mut evals = vec![None; game.positions.len()];
        evals[0] = Some(PosEval {
            score: Score::Cp(20),
            best: Some("e2e4".into()),
            second: None,
        });
        evals[1] = Some(PosEval {
            score: Score::Cp(-60),
            best: Some("e7e5".into()),
            second: None,
        });
        evals[2] = Some(PosEval {
            score: Score::Cp(-70),
            best: Some("e2e4".into()),
            second: None,
        });
        evals[3] = Some(PosEval {
            score: Score::Mate {
                white_wins: false,
                moves: 1,
            },
            best: Some("d8h4".into()),
            second: None,
        });
        evals[4] = Some(PosEval {
            score: Score::Mate {
                white_wins: false,
                moves: 0,
            },
            best: None,
            second: None,
        });
        let r = review(&game, &evals);
        let cards = from_review(&game, &r, &evals, Color::White, "opp", 50);
        let g4 = cards
            .iter()
            .find(|c| c.played == "g2g4")
            .expect("g4 is a card");
        assert_eq!(g4.best, "e2e4");
        assert_eq!(g4.last, "e7e5");
        assert_eq!(g4.move_no(), "2.");
        assert!(g4.is_due(50));
        assert!(from_review(&game, &r, &evals, Color::Black, "opp", 50).is_empty());
    }
}
