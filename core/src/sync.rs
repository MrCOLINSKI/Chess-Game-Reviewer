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

const DAY_MS: f64 = 86_400_000.0;

/// Progress as key -> stored text, only `KEYS`.
pub type Progress = BTreeMap<String, String>;

fn get<'a>(p: &'a Progress, k: &str) -> &'a str {
    p.get(k).map(String::as_str).unwrap_or("")
}

/// `local` and `remote` combined:
/// - course lines: the state from the most recent drill of each line (then the higher level);
/// - day streak: the one from the later day, joined with the other when no day between them
///   was missed;
/// - learned openings: every line learned on either side;
/// - puzzle rating, count and streak: from the side that has played more puzzles (then the
///   higher rating);
/// - last lesson opened: local's, else remote's (see [`worth_saving`]);
/// - reviewed games: every game from either side (newest `played::KEEP`);
/// - linked chess.com / Lichess accounts: per site, the later link or unlink;
/// - saved mistakes: every card from either side, each with its latest try;
/// - daily puzzle: the later day's result (that day solved first try, if either says so).
///
/// Apart from the last lesson, the result is the same whichever side is local, so devices that
/// sync with each other settle instead of taking turns to overwrite.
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
        let key = |m: Memory| (m.drilled_on(), m.level, m.due);
        let newer = |a: Memory, b: Memory| key(a) >= key(b);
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

    let best = match (
        parse_streak(get(local, "crs_streak")),
        parse_streak(get(remote, "crs_streak")),
    ) {
        (Some(a), Some(b)) => Some(join_streaks(a, b)),
        (a, b) => a.or(b),
    };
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

    put(
        "puz_daily",
        parse_daily(get(local, "puz_daily"))
            .max(parse_daily(get(remote, "puz_daily")))
            .map(|(d, w)| format!("{d}:{w}"))
            .unwrap_or_default(),
    );

    let num = |p: &Progress, k: &str| get(p, k).parse::<u32>().unwrap_or(0);
    let rank = |p: &Progress| {
        (
            num(p, "puz_played"),
            num(p, "puz_rating"),
            num(p, "puz_streak"),
        )
    };
    let puzzles = if rank(remote) > rank(local) {
        remote
    } else {
        local
    };
    for k in ["puz_rating", "puz_played", "puz_streak"] {
        put(k, get(puzzles, k).to_string());
    }
    out
}

/// Puzzles solved on two devices since they last synced count together: `local` with its
/// own new ones put on top of `remote`'s. `base` is the (played, rating) both had after the
/// last sync; without it the device with more puzzles simply wins (see [`merge`]).
pub fn add_puzzles(local: &mut Progress, remote: &Progress, base: Option<(u32, i32)>) {
    let num = |p: &Progress, k: &str| get(p, k).parse::<i64>().ok();
    let (Some((played0, rating0)), Some(lp), Some(lr), Some(rp), Some(rr)) = (
        base,
        num(local, "puz_played"),
        num(local, "puz_rating"),
        num(remote, "puz_played"),
        num(remote, "puz_rating"),
    ) else {
        return;
    };
    let new = lp - i64::from(played0);
    if new <= 0 || rp <= i64::from(played0) {
        return;
    }
    local.insert("puz_played".into(), (rp + new).to_string());
    let rating = (rr + lr - i64::from(rating0)).max(100);
    local.insert("puz_rating".into(), rating.to_string());
}

/// Whether `merged` has anything the server's copy lacks. The last lesson opened differs from
/// device to device; on its own it isn't worth a save, or two devices would take turns
/// overwriting it for as long as both are open.
pub fn worth_saving(merged: &Progress, remote: &Progress) -> bool {
    KEYS.iter().any(|&k| {
        get(merged, k) != get(remote, k) && (k != "crs_last" || get(remote, k).is_empty())
    })
}

/// "last day:days in a row".
fn parse_streak(s: &str) -> Option<(u32, u32)> {
    let (d, n) = s.split_once(':')?;
    Some((d.parse().ok()?, n.parse().ok()?))
}

/// "day:won" (won 1 = solved first try).
fn parse_daily(s: &str) -> Option<(u32, u8)> {
    let (d, w) = s.split_once(':')?;
    Some((d.parse().ok()?, w.parse().ok()?))
}

/// Two streaks (last day, days in a row) as one: a day practised on either device counts, so
/// they join when they overlap or follow on; otherwise the later one stands.
fn join_streaks(a: (u32, u32), b: (u32, u32)) -> (u32, u32) {
    let (late, early) = if a >= b { (a, b) } else { (b, a) };
    // The day after a streak's last, and its first.
    let end = |(d, _): (u32, u32)| d.saturating_add(1);
    let start = |s: (u32, u32)| end(s).saturating_sub(s.1);
    if early.1 > 0 && end(early) >= start(late) {
        (late.0, end(late) - start(late).min(start(early)))
    } else {
        late
    }
}

/// The day streak (last day, days in a row) after practising on `today`. A last day of
/// tomorrow is a player who flew west since: the streak stands.
pub fn streak_after((day, n): (u32, u32), today: u32) -> (u32, u32) {
    if day == today || day.checked_sub(1) == Some(today) {
        (day, n.max(1))
    } else if today.checked_sub(1) == Some(day) {
        (today, n + 1)
    } else {
        (today, 1)
    }
}

/// Dates later than any time zone's today, given the server's `day`, were written while a
/// device's clock ran ahead. Left alone they would beat everything done since (and lines
/// wouldn't come back for years), so they count as today (a daily puzzle as yesterday's:
/// today's is still to do).
pub fn fix_future(p: &mut Progress, day: u32) {
    let last = day.saturating_add(1);
    let fix_mem = |m: &mut Memory| {
        let on = m.drilled_on();
        if on > last {
            m.due = day + (m.due - on);
        } else if m.level == 0 && m.due > last {
            m.due = day;
        }
    };

    let mut lines = parse_memory(get(p, "crs_mem"));
    lines.iter_mut().for_each(|(_, m)| fix_mem(m));
    let mut cards = crate::mistakes::parse(get(p, "mis_deck"));
    for c in &mut cards {
        fix_mem(&mut c.mem);
        if c.day > last {
            c.day = day;
        }
    }
    let mut games = crate::played::parse(get(p, "games_log"));
    for g in games.iter_mut().filter(|g| g.day > last) {
        g.day = day;
    }
    let mut linked = crate::linked::Linked::parse(get(p, "linked"));
    for l in [&mut linked.chesscom, &mut linked.lichess] {
        // Up to the end of tomorrow; else the start of today.
        if l.at >= (f64::from(last) + 1.0) * DAY_MS {
            l.at = f64::from(day) * DAY_MS;
        }
    }
    let mut fixed = vec![
        ("crs_mem", format_memory(&lines)),
        ("mis_deck", crate::mistakes::format(&cards)),
        ("games_log", crate::played::format(&games)),
        ("linked", linked.format()),
    ];
    if let Some((_, n)) = parse_streak(get(p, "crs_streak")).filter(|s| s.0 > last) {
        fixed.push(("crs_streak", format!("{day}:{n}")));
    }
    if let Some((_, won)) = parse_daily(get(p, "puz_daily")).filter(|d| d.0 > last) {
        fixed.push(("puz_daily", format!("{}:{won}", day.saturating_sub(1))));
    }
    for (k, v) in fixed {
        if v.is_empty() {
            p.remove(k);
        } else {
            p.insert(k.to_string(), v);
        }
    }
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
        // A tie goes to the higher rating, whichever side is local.
        let c = p(&[("puz_rating", "800"), ("puz_played", "30")]);
        assert_eq!(merge(&a, &c)["puz_rating"], "1200");
        assert_eq!(merge(&c, &a)["puz_rating"], "1200");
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
    fn streaks_join_across_devices() {
        let m = |a: &str, b: &str| {
            let (a, b) = (p(&[("crs_streak", a)]), p(&[("crs_streak", b)]));
            let m = merge(&a, &b);
            assert_eq!(m, merge(&b, &a));
            m["crs_streak"].clone()
        };
        // Five days on the phone, the sixth on a laptop that hadn't synced.
        assert_eq!(m("101:5", "102:1"), "102:6");
        // Overlapping, contained and equal streaks.
        assert_eq!(m("101:5", "103:4"), "103:7");
        assert_eq!(m("103:9", "102:2"), "103:9");
        assert_eq!(m("103:3", "103:4"), "103:4");
        // A day missed on both.
        assert_eq!(m("100:4", "102:1"), "102:1");
        assert_eq!(m("junk", "102:1"), "102:1");
        // Corrupt numbers don't overflow.
        assert_eq!(m("4294967295:4294967295", "0:0"), "4294967295:4294967295");
    }

    #[test]
    fn streak_counts_days() {
        assert_eq!(streak_after((0, 0), 100), (100, 1));
        assert_eq!(streak_after((100, 3), 100), (100, 3));
        assert_eq!(streak_after((100, 3), 101), (101, 4));
        assert_eq!(streak_after((100, 3), 102), (102, 1));
        // Flew west: it's yesterday again.
        assert_eq!(streak_after((101, 4), 100), (101, 4));
        assert_eq!(streak_after((4_000, 9), 100), (100, 1));
    }

    #[test]
    fn two_devices_settle() {
        let card = "g:1|8/8/8/8/8/8/8/K1k5 w - - 0 1||a1a2|a1b1|c0|6|opp|";
        let a = p(&[
            ("crs_mem", "a/0:1:101;b/0:0:90"),
            ("crs_last", "a/0"),
            ("crs_streak", "100:2"),
            ("puz_rating", "900"),
            ("puz_played", "5"),
            ("games_log", "g|w|1|80|100|Italian Game"),
            ("mis_deck", &format!("{card}100|0|100")),
        ]);
        let b = p(&[
            ("crs_mem", "a/0:2:103;b/0:0:95"),
            ("crs_last", "b/0"),
            ("crs_streak", "100:5"),
            ("puz_rating", "950"),
            ("puz_played", "5"),
            ("games_log", "g|w|1|84|100|Italian Game"),
            ("mis_deck", &format!("{card}102|0|102")),
        ]);
        // A saves, B merges that and saves, A merges again: nothing more to send.
        let server = merge(&a, &Progress::new());
        let on_b = merge(&b, &server);
        assert!(worth_saving(&on_b, &server));
        let on_a = merge(&server, &on_b);
        assert!(!worth_saving(&on_a, &on_b));
        assert!(!worth_saving(&merge(&on_b, &on_b), &on_b));
        // Each keeps its own last lesson; a profile without one gets it.
        assert_eq!((&*on_a["crs_last"], &*on_b["crs_last"]), ("a/0", "b/0"));
        assert!(worth_saving(&p(&[("crs_last", "a/0")]), &Progress::new()));
    }

    #[test]
    fn a_clock_that_ran_ahead_is_put_right() {
        let card = "g:1|8/8/8/8/8/8/8/K1k5 w - - 0 1||a1a2|a1b1|c0|6|opp|";
        let mut x = p(&[
            ("crs_mem", "a/0:2:20003;b/0:3:107"),
            ("crs_streak", "20000:6"),
            ("puz_daily", "20000:1"),
            ("games_log", "g|w|1|80|20000|Italian Game"),
            ("mis_deck", &format!("{card}20000|0|20000")),
            ("linked", "chesscom=Ann@1728000000000"),
            ("puz_played", "5"),
        ]);
        fix_future(&mut x, 100);
        assert_eq!(x["crs_mem"], "a/0:2:103;b/0:3:107");
        assert_eq!(x["crs_streak"], "100:6");
        assert_eq!(x["puz_daily"], "99:1");
        assert_eq!(x["games_log"], "g|w|1|80|100|Italian Game");
        assert!(x["mis_deck"].ends_with("|100|0|100"));
        assert_eq!(x["linked"], "chesscom=Ann@8640000000");
        assert_eq!(x["puz_played"], "5");
        // Today and tomorrow (ahead of the server's time zone) are left as they are.
        let fine = p(&[
            ("crs_mem", "a/0:1:102"),
            ("crs_streak", "101:6"),
            ("puz_daily", "101:1"),
            ("linked", "lichess=Bo@8800000000"),
        ]);
        let mut y = fine.clone();
        fix_future(&mut y, 100);
        assert_eq!(y, fine);
        let mut none = Progress::new();
        fix_future(&mut none, 100);
        assert!(none.is_empty());
    }

    #[test]
    fn drill_day_from_due() {
        assert_eq!(Memory { level: 0, due: 0 }.drilled_on(), 0);
        assert_eq!(Memory::default().after_drill(0, 100).drilled_on(), 100);
        let m = Memory::default().after_drill(0, 100).after_drill(0, 101);
        assert_eq!(m.drilled_on(), 101);
        assert_eq!(m.after_drill(2, 110).drilled_on(), 110);
    }

    #[test]
    fn puzzles_from_two_devices_add_up() {
        let p = |played: &str, rating: &str| -> Progress {
            [("puz_played", played), ("puz_rating", rating)]
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .into()
        };
        let combine = |mut mine: Progress, theirs: &Progress, base| {
            add_puzzles(&mut mine, theirs, base);
            let m = merge(&mine, theirs);
            (m["puz_played"].clone(), m["puz_rating"].clone())
        };
        let is = |a: &str, b: &str| (a.to_string(), b.to_string());
        // Both had 3; four more here, three more there.
        let base = Some((3, 800));
        assert_eq!(
            combine(p("7", "840"), &p("6", "780"), base),
            is("10", "820")
        );
        // Only one of them moved on.
        assert_eq!(combine(p("7", "840"), &p("3", "800"), base), is("7", "840"));
        assert_eq!(combine(p("3", "800"), &p("6", "780"), base), is("6", "780"));
        // Never synced before.
        assert_eq!(combine(p("7", "840"), &p("6", "780"), None), is("7", "840"));
    }
}
