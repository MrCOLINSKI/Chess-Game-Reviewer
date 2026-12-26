//! A log of the player's own reviewed games (opening, side, result, accuracy), for the
//! profile's favourite-opening stats. Stored as text and synced across devices.
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

/// Most games kept (newest win).
pub const KEEP: usize = 300;

#[derive(Debug, Clone, PartialEq)]
pub struct Played {
    /// The game's identity (`cache::game_key`).
    pub id: String,
    /// Full book name, e.g. "Italian Game: Two Knights Defense".
    pub opening: String,
    pub white: bool,
    /// 1.0 win, 0.5 draw, 0.0 loss; `None` if unfinished or unknown.
    pub score: Option<f32>,
    pub accuracy: Option<u8>,
    /// Day reviewed (days since 1970).
    pub day: u32,
}

/// The score for the side that played `white`, from a PGN result.
pub fn score(result: &str, white: bool) -> Option<f32> {
    let s = match result {
        "1-0" => 1.0,
        "0-1" => 0.0,
        "1/2-1/2" => 0.5,
        _ => return None,
    };
    Some(if white { s } else { 1.0 - s })
}

/// For a short while accuracies were on another scale (matched to chess.com's, about 13
/// points lower) and written with this mark. Those are turned back into today's as they're
/// read, by the inverse of the curve fitted between the two on 1,108 players' games.
const OTHER_SCALE: char = '~';

fn read_accuracy(s: &str) -> Option<u8> {
    let Some(a) = s.strip_prefix(OTHER_SCALE) else {
        return s.parse().ok();
    };
    let a = a.parse::<u8>().ok()?.min(100);
    if a == 100 {
        return Some(100);
    }
    // a = 105.14 + 2.6617 d + 0.01817 d^2, d = today's accuracy - 100
    let d = (-2.6617
        + (2.6617f64.powi(2) - 4.0 * 0.01817 * (105.14 - a as f64))
            .max(0.0)
            .sqrt())
        / (2.0 * 0.01817);
    Some((100.0 + d).round().clamp(0.0, 100.0) as u8)
}

fn clean(s: &str) -> String {
    s.replace([';', '|'], " ")
}

pub fn format(all: &[Played]) -> String {
    all.iter()
        .map(|p| {
            format!(
                "{}|{}|{}|{}|{}|{}",
                clean(&p.id),
                if p.white { 'w' } else { 'b' },
                match p.score {
                    Some(s) if s >= 1.0 => "1",
                    Some(s) if s > 0.0 => "h",
                    Some(_) => "0",
                    None => "-",
                },
                p.accuracy.map(|a| a.to_string()).unwrap_or_default(),
                p.day,
                clean(&p.opening)
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

pub fn parse(s: &str) -> Vec<Played> {
    s.split(';')
        .filter_map(|e| {
            let mut f = e.splitn(6, '|');
            let id = f.next()?.to_string();
            let white = f.next()? == "w";
            let score = match f.next()? {
                "1" => Some(1.0),
                "h" => Some(0.5),
                "0" => Some(0.0),
                _ => None,
            };
            let accuracy = read_accuracy(f.next()?);
            let day = f.next()?.parse().ok()?;
            let opening = f.next()?.to_string();
            (!id.is_empty() && !opening.is_empty()).then_some(Played {
                id,
                opening,
                white,
                score,
                accuracy,
                day,
            })
        })
        .collect()
}

/// Both logs together: one entry per game (the later record), newest `KEEP`, oldest first.
/// Ties are settled by what the records say, never by whose they are: two synced devices must
/// agree, or each would keep undoing the other.
pub fn merge(a: &[Played], b: &[Played]) -> Vec<Played> {
    // The later record; of two from the same day, the one with (the higher) accuracy.
    let newer = |x: &Played, y: &Played| {
        (x.day, x.accuracy, &x.opening)
            .cmp(&(y.day, y.accuracy, &y.opening))
            .then(x.white.cmp(&y.white))
            .then(x.score.partial_cmp(&y.score).unwrap_or(Ordering::Equal))
            .is_ge()
    };
    let mut by_id: BTreeMap<&str, &Played> = BTreeMap::new();
    for p in a.iter().chain(b) {
        match by_id.get(p.id.as_str()) {
            Some(old) if newer(old, p) => {}
            _ => {
                by_id.insert(&p.id, p);
            }
        }
    }
    let mut all: Vec<Played> = by_id.into_values().cloned().collect();
    // The oldest go when there are too many (by id within a day).
    all.sort_by(|x, y| (x.day, &x.id).cmp(&(y.day, &y.id)));
    all.drain(..all.len().saturating_sub(KEEP));
    // Stable: same-day games keep the order they were first listed in.
    let mut first: HashMap<&str, usize> = HashMap::new();
    for (i, p) in a.iter().chain(b).enumerate() {
        first.entry(p.id.as_str()).or_insert(i);
    }
    let pos = |id: &str| first.get(id).copied().unwrap_or(0);
    all.sort_by_key(|p| (p.day, pos(&p.id)));
    all
}

/// Games found by scanning a linked account, plus the reviewed log: one entry per game,
/// the reviewed one when both have it (it carries accuracy). No size limit.
pub fn combine(scanned: &[Played], reviewed: &[Played]) -> Vec<Played> {
    let mut by_id: BTreeMap<&str, &Played> = BTreeMap::new();
    for p in scanned.iter().chain(reviewed) {
        by_id.insert(&p.id, p);
    }
    by_id.into_values().cloned().collect()
}

/// A game from a player's archive as a log entry: its deepest book opening (else the
/// site's own opening name), the player's side and result, and the day it ended.
/// `None` for games with no known opening (variants, very short games).
pub fn from_summary(g: &crate::chesscom::GameSummary) -> Option<Played> {
    use crate::chesscom::Outcome;
    if !g.reviewable {
        return None;
    }
    let game = crate::pgn::parse(&g.game.pgn).ok()?;
    let book = crate::book::Book::get()
        .openings_along(&game.positions)
        .into_iter()
        .rev()
        .find_map(|o| o.map(|o| o.name.to_string()));
    let opening = book.or_else(|| {
        game.header("ECOUrl")
            .and_then(crate::book::name_from_eco_url)
    })?;
    Some(Played {
        id: crate::cache::game_key(&game),
        opening,
        white: g.user_is_white,
        score: Some(match g.outcome {
            Outcome::Win => 1.0,
            Outcome::Draw => 0.5,
            Outcome::Loss => 0.0,
            Outcome::Aborted => return None,
        }),
        accuracy: None,
        day: (g.game.end_time.max(0) / 86_400) as u32,
    })
}

/// Adds or replaces one game.
pub fn record(log: &[Played], p: Played) -> Vec<Played> {
    let mut rest: Vec<Played> = log.iter().filter(|x| x.id != p.id).cloned().collect();
    rest.push(p);
    let extra = rest.len().saturating_sub(KEEP);
    rest.drain(..extra);
    rest
}

/// The opening family: the name before the first colon ("Sicilian Defense: Najdorf
/// Variation" -> "Sicilian Defense"), grouped as on the openings pages.
pub fn family(name: &str) -> &str {
    crate::family::place(name).0
}

#[derive(Debug, Clone, PartialEq)]
pub struct Family {
    pub name: String,
    pub games: usize,
    pub as_white: usize,
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
    pub accuracy: Option<f64>,
    /// The line played most within the family, and how often.
    pub top_line: (String, usize),
}

/// Openings by how often they were played (then by wins), most played first.
pub fn families(log: &[Played]) -> Vec<Family> {
    let mut groups: BTreeMap<&str, Vec<&Played>> = BTreeMap::new();
    for p in log {
        groups.entry(family(&p.opening)).or_default().push(p);
    }
    let mut out: Vec<Family> = groups
        .into_iter()
        .map(|(name, ps)| {
            let count =
                |f: &dyn Fn(f32) -> bool| ps.iter().filter(|p| p.score.is_some_and(f)).count();
            let accs: Vec<f64> = ps
                .iter()
                .filter_map(|p| p.accuracy)
                .map(f64::from)
                .collect();
            let mut lines: BTreeMap<&str, usize> = BTreeMap::new();
            for p in &ps {
                *lines.entry(p.opening.as_str()).or_default() += 1;
            }
            let top_line = lines
                .into_iter()
                .max_by_key(|(l, n)| (*n, std::cmp::Reverse(l.len())))
                .map(|(l, n)| (l.to_string(), n))
                .unwrap_or_default();
            Family {
                name: name.to_string(),
                games: ps.len(),
                as_white: ps.iter().filter(|p| p.white).count(),
                wins: count(&|s| s >= 1.0),
                draws: count(&|s| s > 0.0 && s < 1.0),
                losses: count(&|s| s <= 0.0),
                accuracy: (!accs.is_empty()).then(|| accs.iter().sum::<f64>() / accs.len() as f64),
                top_line,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.games
            .cmp(&a.games)
            .then(b.wins.cmp(&a.wins))
            .then(a.name.cmp(&b.name))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accuracies_from_the_other_scale_are_converted_once() {
        let read = |a: &str| {
            parse(&format!("g|w|1|{a}|10|Italian Game"))[0]
                .accuracy
                .unwrap()
        };
        assert_eq!((read("85"), read("100")), (85, 100));
        assert_eq!((read("~69"), read("~100")), (85, 100));
        assert!((0..100).all(|a| read(&format!("~{a}")) <= read(&format!("~{}", a + 1))));
        let log = parse("g|w|1|~69|10|Italian Game");
        assert_eq!(format(&log), "g|w|1|85|10|Italian Game");
        assert_eq!(parse(&format(&log)), log);
    }

    #[test]
    fn from_archive_game() {
        let pgn = "[Event \"Live\"]\n[Result \"0-1\"]\n\n1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6 6. Be2 e5 0-1";
        let api: crate::chesscom::ApiGame = serde_json::from_value(serde_json::json!({
            "url": "u", "pgn": pgn, "end_time": 86_400 * 20_000 + 5, "rules": "chess",
            "white": {"username": "a", "result": "resigned"},
            "black": {"username": "Me", "result": "win"}
        }))
        .unwrap();
        let g = &crate::chesscom::summarize(vec![api], "me")[0];
        let p = from_summary(g).unwrap();
        assert!(p.opening.starts_with("Sicilian Defense"), "{}", p.opening);
        assert!(!p.white);
        assert_eq!(p.score, Some(1.0));
        assert_eq!(p.day, 20_000);
        assert_eq!(p.accuracy, None);
        assert_eq!(p.id.len(), 16);
    }

    #[test]
    fn combine_prefers_reviewed() {
        let a = g("x", "Italian Game", true, Some(1.0), None, 5);
        let b = g("x", "Italian Game", true, Some(1.0), Some(90), 3);
        let c = g("y", "Sicilian Defense", false, None, None, 1);
        let all = combine(&[a, c.clone()], std::slice::from_ref(&b));
        assert_eq!(all, vec![b, c]);
    }

    fn g(
        id: &str,
        opening: &str,
        white: bool,
        score: Option<f32>,
        acc: Option<u8>,
        day: u32,
    ) -> Played {
        Played {
            id: id.into(),
            opening: opening.into(),
            white,
            score,
            accuracy: acc,
            day,
        }
    }

    #[test]
    fn round_trip_and_scores() {
        let log = vec![
            g(
                "a1",
                "Italian Game: Two Knights Defense",
                true,
                Some(1.0),
                Some(88),
                100,
            ),
            g(
                "b2",
                "Sicilian Defense; odd|name",
                false,
                Some(0.5),
                None,
                101,
            ),
            g("c3", "Caro-Kann Defense", false, None, Some(70), 102),
        ];
        let back = parse(&format(&log));
        assert_eq!(back.len(), 3);
        assert_eq!(back[0], log[0]);
        assert_eq!(back[1].opening, "Sicilian Defense  odd name");
        assert_eq!(back[2].score, None);
        assert_eq!(score("1-0", false), Some(0.0));
        assert_eq!(score("1/2-1/2", true), Some(0.5));
        assert_eq!(score("*", true), None);
        assert!(parse("").is_empty() && parse("garbage").is_empty());
    }

    #[test]
    fn favourite_family() {
        let log = vec![
            g(
                "1",
                "Italian Game: Two Knights Defense",
                true,
                Some(1.0),
                Some(80),
                1,
            ),
            g(
                "2",
                "Italian Game: Giuoco Piano",
                true,
                Some(0.0),
                Some(60),
                2,
            ),
            g(
                "3",
                "Italian Game: Two Knights Defense",
                true,
                Some(0.5),
                None,
                3,
            ),
            g(
                "4",
                "Sicilian Defense: Najdorf Variation",
                false,
                Some(1.0),
                Some(90),
                4,
            ),
        ];
        let f = families(&log);
        assert_eq!(f[0].name, "Italian Game");
        assert_eq!(
            (
                f[0].games,
                f[0].wins,
                f[0].draws,
                f[0].losses,
                f[0].as_white
            ),
            (3, 1, 1, 1, 3)
        );
        assert_eq!(f[0].accuracy, Some(70.0));
        assert_eq!(
            f[0].top_line,
            ("Italian Game: Two Knights Defense".into(), 2)
        );
        assert_eq!(f[1].name, "Sicilian Defense");
        assert!(families(&[]).is_empty());
    }

    #[test]
    fn merge_and_record() {
        let a = vec![
            g("1", "A", true, None, None, 1),
            g("2", "B", true, None, None, 3),
        ];
        let b = vec![
            g("2", "B2", true, Some(1.0), None, 4),
            g("3", "C", false, None, None, 2),
        ];
        let m = merge(&a, &b);
        let ids: Vec<&str> = m.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["1", "3", "2"]);
        assert_eq!(m[2].opening, "B2");
        // Reviewed on both devices the same day: they agree on one record.
        let (x, y) = (
            vec![g("1", "A", true, None, Some(80), 9)],
            vec![g("1", "A", true, None, Some(83), 9)],
        );
        assert_eq!(merge(&x, &y), y);
        assert_eq!(merge(&y, &x), y);
        // More games in one day than are kept, some on each device: they settle at once.
        let day = |r: std::ops::Range<usize>| -> Vec<Played> {
            r.map(|i| g(&format!("{i:03}"), "X", true, None, None, 9))
                .collect()
        };
        let (x, y) = (day(0..KEEP), day(50..KEEP + 50));
        let on_x = merge(&y, &x);
        assert_eq!(on_x.len(), KEEP);
        assert_eq!(merge(&on_x, &y), on_x);
        let r = record(&m, g("1", "A", true, Some(0.0), None, 5));
        assert_eq!(r.len(), 3);
        assert_eq!(r.last().unwrap().score, Some(0.0));
        let many: Vec<Played> = (0..KEEP as u32 + 5)
            .map(|i| g(&i.to_string(), "X", true, None, None, i))
            .collect();
        let m = merge(&many, &[]);
        assert_eq!(m.len(), KEEP);
        assert_eq!(m[0].id, "5");
    }
}
