//! The book behind the page: featured lines, learned lines, and the openings
//! deduplicated by name and grouped by family.
use review_core::book::lines;
use review_core::family::place;

/// Hand-picked starting points: book name and what the line is about.
const CLASSICS: [(&str, &str); 12] = [
    (
        "Italian Game",
        "Develop fast and aim the bishop at f7. Usually the first opening people learn.",
    ),
    (
        "Ruy Lopez",
        "Pressure the knight that guards e5. Played at the top level since the 1500s.",
    ),
    (
        "Sicilian Defense",
        "Black\u{2019}s most popular answer to 1. e4. The position goes unbalanced early.",
    ),
    (
        "French Defense",
        "A solid pawn chain; Black hits back at White\u{2019}s centre with ...c5.",
    ),
    (
        "Caro-Kann Defense",
        "Like the French, but the light-squared bishop gets out before ...e6.",
    ),
    (
        "Queen's Gambit",
        "Offer the c-pawn to win the centre. Black can\u{2019}t really keep it.",
    ),
    (
        "Queen's Pawn Game: London System",
        "The same setup almost every game: d4, Bf4, e3, c3. Little theory to learn.",
    ),
    (
        "King's Indian Defense",
        "Let White build a big centre, then strike back on the kingside.",
    ),
    (
        "Scandinavian Defense",
        "Challenge e4 at once; Black\u{2019}s queen comes out early.",
    ),
    (
        "English Opening",
        "Start with the c-pawn and fight for d5 from the side.",
    ),
    (
        "Slav Defense",
        "Black props up d5 with ...c6 and keeps the light-squared bishop free.",
    ),
    (
        "Scotch Game",
        "Open the centre at once with 3. d4: clear, active piece play.",
    ),
];
pub(super) const GAMBITS: [(&str, &str); 12] = [
    (
        "King's Gambit",
        "Give a pawn on move two to open the f-file. A favourite of the 1800s.",
    ),
    (
        "Italian Game: Evans Gambit",
        "A pawn for time and a big centre. Kasparov used it to beat Anand in 1995.",
    ),
    (
        "Italian Game: Two Knights Defense, Fried Liver Attack",
        "Sacrifice the knight on f7 and drag Black\u{2019}s king into the open.",
    ),
    (
        "Italian Game: Two Knights Defense, Traxler Counterattack",
        "Black ignores the threat to f7 and goes straight for f2.",
    ),
    (
        "Sicilian Defense: Smith-Morra Gambit",
        "A pawn against the Sicilian for fast development and open lines.",
    ),
    (
        "Danish Gambit",
        "Up to two pawns for two bishops raking the board.",
    ),
    (
        "Blackmar-Diemer Gambit",
        "White gives the e-pawn against 1...d5 for an attack.",
    ),
    (
        "Benko Gambit",
        "Black gives a queenside pawn for lasting pressure on the a- and b-files.",
    ),
    (
        "Queen's Gambit Declined: Albin Countergambit",
        "Black answers the Queen\u{2019}s Gambit with ...e5 and a pawn wedge on d4.",
    ),
    (
        "Englund Gambit",
        "Black answers 1. d4 with 1...e5. Dubious, but it has quick traps.",
    ),
    (
        "Latvian Gambit",
        "Black\u{2019}s wildest answer to 2. Nf3: risky and full of traps.",
    ),
    (
        "Elephant Gambit",
        "Black hits back in the centre with ...d5 on move two.",
    ),
];

pub(super) fn find(name: &str) -> Option<usize> {
    lines().iter().position(|l| l.name == name)
}

/// Short description for a featured line.
pub(super) fn blurb(name: &str) -> Option<&'static str> {
    CLASSICS
        .iter()
        .chain(GAMBITS.iter())
        .find(|(n, _)| *n == name)
        .map(|(_, b)| *b)
}

/// Lines practised start to finish without a mistake (indices into `lines()`).
pub(super) fn learned_lines() -> std::collections::HashSet<usize> {
    crate::util::store_get("op_learned")
        .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
        .unwrap_or_default()
}

/// The same for the lists, which show each name once: practising any line counts for all
/// those with its name.
pub(super) fn learned() -> std::collections::HashSet<usize> {
    let mut set = learned_lines();
    if !lines().is_empty() {
        let extra: Vec<usize> = set
            .iter()
            .filter_map(|i| unique().others.get(i))
            .flatten()
            .copied()
            .collect();
        set.extend(extra);
    }
    set
}

/// Openings practised cleanly, each name counted once (as the Openings
/// page counts them). Needs the opening book: None until it has loaded.
pub fn practised_count() -> Option<usize> {
    if lines().is_empty() {
        return None;
    }
    let done = learned();
    Some(unique().keep.iter().filter(|i| done.contains(i)).count())
}

pub fn mark_learned(i: usize) {
    // The stored set only: lines with the same name count through `learned()`, not by being saved.
    let mut all: Vec<usize> = crate::util::store_get("op_learned")
        .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
        .unwrap_or_default();
    if !all.contains(&i) {
        all.push(i);
        all.sort_unstable();
        crate::util::store_set(
            "op_learned",
            &all.iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(","),
        );
    }
}

/// "1. e4 c5 2. Nf3" from SAN moves.
pub(super) fn numbered<S: AsRef<str>>(moves: &[S]) -> String {
    let mut out = String::new();
    for (i, m) in moves.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if i % 2 == 0 {
            out.push_str(&format!("{}. ", i / 2 + 1));
        }
        out.push_str(m.as_ref());
    }
    out
}

/// Whether `numbered(moves)`, lower-cased, starts with `q` (already lower case). Runs for
/// every line on each key typed, so it compares as it goes instead of building the text.
pub(super) fn numbered_starts_with(moves: &[&str], q: &str) -> bool {
    /// Takes `s` off the front of `q`; true if it matched (or `q` ran out on the way).
    fn eat(q: &mut std::str::Bytes, s: &[u8]) -> bool {
        s.iter()
            .all(|&c| q.next().is_none_or(|x| x == c.to_ascii_lowercase()))
    }
    let mut q = q.bytes();
    let mut num = [0u8; 12];
    for (i, m) in moves.iter().enumerate() {
        if i > 0 && !eat(&mut q, b" ") {
            return false;
        }
        if i % 2 == 0 {
            // "12. " written backwards into the end of `num`.
            let mut k = num.len() - 2;
            num[k..].copy_from_slice(b". ");
            let mut n = i / 2 + 1;
            while n > 0 {
                k -= 1;
                num[k] = b'0' + (n % 10) as u8;
                n /= 10;
            }
            if !eat(&mut q, &num[k..]) {
                return false;
            }
        }
        if !eat(&mut q, m.as_bytes()) {
            return false;
        }
        if q.len() == 0 {
            return true;
        }
    }
    q.len() == 0
}

/// One line per opening name, and the other lines with each name. The book often gives a
/// name to several positions (the Caro-Kann Defense is seven); the one kept is the
/// shortest, so lists show each opening once.
pub(super) struct Unique {
    pub(super) keep: Vec<usize>,
    pub(super) others: std::collections::HashMap<usize, Vec<usize>>,
}

pub(super) fn unique() -> &'static Unique {
    static U: std::sync::OnceLock<Unique> = std::sync::OnceLock::new();
    U.get_or_init(|| {
        let mut by_name: std::collections::HashMap<&'static str, Vec<usize>> = Default::default();
        let mut order: Vec<&'static str> = Vec::new();
        for (i, l) in lines().iter().enumerate() {
            by_name
                .entry(l.name)
                .or_insert_with(|| {
                    order.push(l.name);
                    Vec::new()
                })
                .push(i);
        }
        let mut keep = Vec::with_capacity(order.len());
        let mut others = std::collections::HashMap::new();
        for name in order {
            let mut v = by_name.remove(name).unwrap_or_default();
            v.sort_by_key(|&i| (lines()[i].moves.len(), i));
            let main = v[0];
            keep.push(main);
            if v.len() > 1 {
                for &i in &v {
                    others.insert(i, v.iter().copied().filter(|&j| j != i).collect());
                }
            }
        }
        keep.sort_unstable();
        Unique { keep, others }
    })
}

/// The family a line is listed under.
pub(super) fn home(i: usize) -> &'static str {
    place(lines()[i].name).0
}

/// Counted games whose opening was this one (its last named position), whichever of the
/// lines with its name they played.
pub(super) fn games(i: usize) -> u64 {
    let others = unique().others.get(&i).into_iter().flatten();
    std::iter::once(&i)
        .chain(others)
        .map(|&j| lines()[j].last as u64)
        .sum()
}

/// A share of games: "14%", "3.2%", "<0.1%".
pub(super) fn percent(part: u64, whole: u64) -> String {
    let p = part as f64 * 100.0 / whole.max(1) as f64;
    match p {
        _ if p >= 9.95 => format!("{p:.0}%"),
        _ if p >= 0.05 => format!("{p:.1}%"),
        _ => "<0.1%".into(),
    }
}

/// A family of openings.
pub(super) struct Family {
    pub(super) name: &'static str,
    /// Its openings, one per name.
    pub(super) lines: Vec<usize>,
    /// Counted games that were one of them.
    pub(super) games: u64,
}

impl Family {
    /// The opening played most: nearly always the one the family is named for, since its
    /// variations come from it.
    pub(super) fn main(&self) -> usize {
        let key = |&i: &usize| {
            (
                lines()[i].reached,
                std::cmp::Reverse(lines()[i].moves.len()),
            )
        };
        self.lines.iter().copied().max_by_key(key).unwrap_or(0)
    }
}

/// Every opening (one per name) by family, the family played most first.
pub(super) fn families() -> &'static [Family] {
    static FAMILIES: std::sync::OnceLock<Vec<Family>> = std::sync::OnceLock::new();
    if lines().is_empty() {
        return &[];
    }
    FAMILIES.get_or_init(|| {
        let mut out: Vec<Family> = Vec::new();
        let mut index: std::collections::HashMap<&'static str, usize> = Default::default();
        for &i in &unique().keep {
            let name = home(i);
            let slot = *index.entry(name).or_insert_with(|| {
                out.push(Family {
                    name,
                    lines: Vec::new(),
                    games: 0,
                });
                out.len() - 1
            });
            out[slot].lines.push(i);
            out[slot].games += games(i);
        }
        out.sort_by_key(|f| {
            (
                std::cmp::Reverse(f.games),
                std::cmp::Reverse(f.lines.len()),
                f.name,
            )
        });
        out
    })
}

/// The family with this name, or the one an opening with this name is listed under.
pub(super) fn family(name: &str) -> Option<&'static Family> {
    let find = |n: &str| families().iter().find(|f| f.name == n);
    find(name).or_else(|| find(place(name).0))
}

/// Where a family stands by how much it is played (0 is first); last when unknown.
pub fn popularity(name: &str) -> usize {
    families()
        .iter()
        .position(|f| f.name == name)
        .unwrap_or(usize::MAX)
}
