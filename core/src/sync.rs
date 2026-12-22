//! Progress kept in sync across devices: which stored values count, and how two devices'
//! copies combine. A merge keeps whatever each side learned, so syncing never loses
//! progress made on either device.
use crate::course::{format_memory, parse_memory, Memory};
use std::collections::{BTreeMap, BTreeSet};

/// The stored values (localStorage keys) that make up a player's progress.
pub const KEYS: [&str; 11] = [
    "crs_mem",
    "crs_streak",
    "crs_last",
    "op_learned",
    "puz_rating",
    "puz_played",
    "puz_streak",
    "games_log",
    "linked",
    "mis_deck",
    "puz_daily",
];

/// Progress as key -> stored text, only `KEYS`.
pub type Progress = BTreeMap<String, String>;

fn get<'a>(p: &'a Progress, k: &str) -> &'a str {
    p.get(k).map(String::as_str).unwrap_or("")
}

/// `local` and `remote` combined:
/// - course lines: the state from the most recent drill of each line (then the higher level);
/// - day streak: the one from the later day (then the longer);
/// - learned openings: every line learned on either side;
/// - puzzle rating, count and streak: from the side that has played more puzzles;
/// - last lesson opened: local's, else remote's;
/// - reviewed games: every game from either side (newest `played::KEEP`);
/// - linked chess.com / Lichess accounts: per site, the later link or unlink;
/// - saved mistakes: every card from either side, each with its latest try;
/// - daily puzzle: the later day's result (that day solved first try, if either says so).
pub fn merge(local: &Progress, remote: &Progress) -> Progress {
    let mut out = Progress::new();
    let mut put = |k: &str, v: String| {
        if !v.is_empty() {
            out.insert(k.to_string(), v);
        }
    };

    let mut lines: BTreeMap<String, Memory> = BTreeMap::new();
    for (k, m) in parse_memory(get(remote, "crs_mem"))
        .into_iter()
        .chain(parse_memory(get(local, "crs_mem")))
    {
        let newer = |a: Memory, b: Memory| (a.drilled_on(), a.level) >= (b.drilled_on(), b.level);
        match lines.get(&k) {
            Some(&old) if newer(old, m) => {}
            _ => {
                lines.insert(k, m);
            }
        }
    }
    put(
        "crs_mem",
        format_memory(&lines.into_iter().collect::<Vec<_>>()),
    );

    let streak = |s: &str| -> Option<(u32, u32)> {
        let (d, n) = s.split_once(':')?;
        Some((d.parse().ok()?, n.parse().ok()?))
    };
    let best = streak(get(local, "crs_streak")).max(streak(get(remote, "crs_streak")));
    put(
        "crs_streak",
        best.map(|(d, n)| format!("{d}:{n}")).unwrap_or_default(),
    );

    let last = Some(get(local, "crs_last")).filter(|s| !s.is_empty());
    put(
        "crs_last",
        last.unwrap_or(get(remote, "crs_last")).to_string(),
    );

    let learned: BTreeSet<usize> = [get(local, "op_learned"), get(remote, "op_learned")]
        .iter()
        .flat_map(|s| s.split(','))
        .filter_map(|x| x.trim().parse().ok())
        .collect();
    put(
        "op_learned",
        learned
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(","),
    );

    put(
        "games_log",
        crate::played::format(&crate::played::merge(
            &crate::played::parse(get(remote, "games_log")),
            &crate::played::parse(get(local, "games_log")),
        )),
    );

    use crate::linked::Linked;
    put(
        "linked",
        Linked::merge(
            &Linked::parse(get(local, "linked")),
            &Linked::parse(get(remote, "linked")),
        )
        .format(),
    );

    put(
        "mis_deck",
        crate::mistakes::format(&crate::mistakes::merge(
            &crate::mistakes::parse(get(local, "mis_deck")),
            &crate::mistakes::parse(get(remote, "mis_deck")),
        )),
    );

    // "day:won" (won 1 = solved first try).
    let daily = |s: &str| -> Option<(u32, u8)> {
        let (d, w) = s.split_once(':')?;
        Some((d.parse().ok()?, w.parse().ok()?))
    };
    put(
        "puz_daily",
        daily(get(local, "puz_daily"))
            .max(daily(get(remote, "puz_daily")))
            .map(|(d, w)| format!("{d}:{w}"))
            .unwrap_or_default(),
    );

    let played = |p: &Progress| get(p, "puz_played").parse::<u32>().unwrap_or(0);
    let puzzles = if played(remote) > played(local) {
        remote
    } else {
        local
    };
    for k in ["puz_rating", "puz_played", "puz_streak"] {
        put(k, get(puzzles, k).to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn daily_puzzle_later_day_wins() {
        let m = merge(
            &p(&[("puz_daily", "20440:0")]),
            &p(&[("puz_daily", "20441:0")]),
        );
        assert_eq!(m["puz_daily"], "20441:0");
        let m = merge(
            &p(&[("puz_daily", "20441:1")]),
            &p(&[("puz_daily", "20441:0")]),
        );
        assert_eq!(m["puz_daily"], "20441:1");
        let m = merge(&p(&[("puz_daily", "junk")]), &p(&[]));
        assert!(!m.contains_key("puz_daily"));
    }

    use super::*;

    fn p(pairs: &[(&str, &str)]) -> Progress {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn merge_keeps_progress_from_both_devices() {
        // Phone drilled italian/0 cleanly on day 100 (level 2, due 103); the laptop failed
        // it later, on day 102 (level 1, due 103): the later drill wins. Each knows a line
        // the other doesn't.
        let phone = p(&[
            ("crs_mem", "italian/0:2:103;traps/0:1:51"),
            ("crs_streak", "100:4"),
            ("op_learned", "5,9"),
            ("puz_rating", "950"),
            ("puz_played", "40"),
            ("puz_streak", "2"),
            ("crs_last", "italian/0"),
        ]);
        let laptop = p(&[
            ("crs_mem", "italian/0:1:103;ruy/1:3:120"),
            ("crs_streak", "102:1"),
            ("op_learned", "9,12"),
            ("puz_rating", "900"),
            ("puz_played", "12"),
        ]);
        let m = merge(&phone, &laptop);
        let mem = parse_memory(&m["crs_mem"]);
        assert_eq!(mem.len(), 3);
        assert!(mem.contains(&("italian/0".into(), Memory { level: 1, due: 103 })));
        assert_eq!(m["crs_streak"], "102:1");
        assert_eq!(m["op_learned"], "5,9,12");
        assert_eq!(
            (m["puz_rating"].as_str(), m["puz_played"].as_str()),
            ("950", "40")
        );
        assert_eq!(m["crs_last"], "italian/0");
        // Same result whichever side is local, apart from the last lesson.
        let mut back = merge(&laptop, &phone);
        back.insert("crs_last".into(), "italian/0".into());
        assert_eq!(back, m);
        // Nothing on one side: the other comes through unchanged.
        assert_eq!(
            merge(&phone, &Progress::new()),
            merge(&Progress::new(), &phone)
        );
        assert_eq!(merge(&Progress::new(), &Progress::new()), Progress::new());
    }

    #[test]
    fn puzzles_follow_the_side_with_more_games() {
        let a = p(&[
            ("puz_rating", "1200"),
            ("puz_played", "30"),
            ("puz_streak", "5"),
        ]);
        let b = p(&[("puz_rating", "1500"), ("puz_played", "31")]);
        let m = merge(&a, &b);
        assert_eq!(m["puz_rating"], "1500");
        assert_eq!(m["puz_played"], "31");
        // The winning side had no streak: it isn't borrowed from the other.
        assert!(!m.contains_key("puz_streak"));
        // A tie keeps the local side.
        let c = p(&[("puz_rating", "800"), ("puz_played", "30")]);
        assert_eq!(merge(&a, &c)["puz_rating"], "1200");
        assert_eq!(merge(&c, &a)["puz_rating"], "800");
        // Unreadable counts count as none.
        let junk = p(&[("puz_rating", "2000"), ("puz_played", "lots")]);
        assert_eq!(merge(&junk, &a)["puz_rating"], "1200");
    }

    #[test]
    fn lines_and_openings_union() {
        let a = p(&[("crs_mem", "a/0:1:10;b/0:3:50"), ("op_learned", "3, 1,x,")]);
        let b = p(&[("crs_mem", "b/0:2:40;c/1:1:7"), ("op_learned", "2,3")]);
        let m = merge(&a, &b);
        let mem = parse_memory(&m["crs_mem"]);
        let keys: Vec<&str> = mem.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["a/0", "b/0", "c/1"]);
        // b/0: drilled on day 43 (50 - 7) beats day 37 (40 - 3).
        assert_eq!(mem[1].1, Memory { level: 3, due: 50 });
        assert_eq!(m["op_learned"], "1,2,3");
    }

    #[test]
    fn games_log_dedupes_and_prefs_stay_local() {
        let entry = |id: &str, day: u32, acc: &str| format!("{id}|w|1|{acc}|{day}|Italian Game");
        let a = p(&[
            (
                "games_log",
                &format!("{};{}", entry("g1", 10, ""), entry("g2", 11, "80")),
            ),
            ("theme", "dark"),
        ]);
        let b = p(&[
            (
                "games_log",
                &format!("{};{}", entry("g1", 12, "90"), entry("g3", 9, "")),
            ),
            ("board_colour", "green"),
        ]);
        let m = merge(&a, &b);
        let log = crate::played::parse(&m["games_log"]);
        let ids: Vec<&str> = log.iter().map(|g| g.id.as_str()).collect();
        // One entry per game, oldest first; g1 keeps its later record.
        assert_eq!(ids, ["g3", "g2", "g1"]);
        assert_eq!(log[2].accuracy, Some(90));
        // Settings aren't progress: neither device's are synced.
        assert!(m.keys().all(|k| KEYS.contains(&k.as_str())));
    }

    #[test]
    fn drill_day_from_due() {
        assert_eq!(Memory { level: 0, due: 0 }.drilled_on(), 0);
        assert_eq!(Memory::default().after_drill(0, 100).drilled_on(), 100);
        let m = Memory::default().after_drill(0, 100).after_drill(0, 101);
        assert_eq!(m.drilled_on(), 101);
        assert_eq!(m.after_drill(2, 110).drilled_on(), 110);
    }
}
