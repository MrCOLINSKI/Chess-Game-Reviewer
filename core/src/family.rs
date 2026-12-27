//! The family an opening is listed under in the trainer. The book's names mostly say it
//! ("Sicilian Defense: Najdorf Variation"), but they also split one opening over several
//! ("King's Gambit Accepted", "London System, with Be2", "Queen's Pawn Game: London System").
use std::borrow::Cow;

/// Names (the part before the colon) listed under another opening.
const ALIASES: [(&str, &str); 14] = [
    ("Vienna Gambit, with Max Lange Defense", "Vienna Game"),
    ("King's Pawn Opening", "King's Pawn Game"),
    ("King's Knight Opening", "King's Pawn Game"),
    ("Queen's Pawn, Mengarini Attack", "Queen's Pawn Game"),
    ("Robatsch Defense", "Modern Defense"),
    ("English Orangutan", "English Opening"),
    ("East Indian Defense", "Indian Defense"),
    ("Slav Indian", "Indian Defense"),
    ("Queen's Indian Accelerated", "Queen's Indian Defense"),
    ("Pseudo Queen's Indian Defense", "Queen's Indian Defense"),
    ("Marienbad System", "Queen's Indian Defense"),
    ("Rubinstein Opening", "Colle System"),
    ("Yusupov-Rubinstein System", "Colle System"),
    ("Formation", "Anderssen's Opening"),
];

/// Variations that are an opening of their own: name, how the variation starts, the opening.
const MOVED: [(&str, &str, &str); 8] = [
    ("Queen's Pawn Game", "London System", "London System"),
    (
        "Queen's Pawn Game",
        "Accelerated London System",
        "London System",
    ),
    ("Indian Defense", "London System", "London System"),
    (
        "Indian Defense",
        "Accelerated London System",
        "London System",
    ),
    ("Queen's Pawn Game", "Torre Attack", "Torre Attack"),
    ("Queen's Pawn Game", "Colle System", "Colle System"),
    ("Indian Defense", "Colle System", "Colle System"),
    (
        "Queen's Gambit Declined",
        "Tarrasch Defense",
        "Tarrasch Defense",
    ),
];

/// An opening's family, and what to call it within that family (`None`: the family itself).
/// A name from another family's keeps its full name there.
pub fn place(name: &str) -> (&str, Option<Cow<'_, str>>) {
    let (head, var) = match name.split_once(':') {
        Some((h, v)) => (h.trim(), Some(v.trim())),
        None => (name.trim(), None),
    };
    if let Some((_, to)) = ALIASES.iter().find(|(from, _)| *from == head) {
        return (to, Some(name.into()));
    }
    if let Some((_, _, to)) = MOVED
        .iter()
        .find(|(h, v, _)| *h == head && var.is_some_and(|x| x.starts_with(v)))
    {
        return (to, Some(name.into()));
    }
    let within = |what: &str| -> Option<Cow<'_, str>> {
        Some(match var {
            Some(v) => format!("{what}: {v}").into(),
            None => what.to_string().into(),
        })
    };
    if let Some((base, with)) = head.split_once(", with ") {
        return (base, within(&format!("With {with}")));
    }
    for (end, what) in [(" Accepted", "Accepted"), (" Declined", "Declined")] {
        if let Some(base) = head.strip_suffix(end) {
            return (base, within(what));
        }
    }
    (head, var.map(Cow::from))
}

/// Variations the book writes in two ways: family, the other way, the name used.
const SAME: [(&str, &str, &str); 25] = [
    ("Benko Gambit", "Zaitsev Variation", "Zaitsev System"),
    ("Caro-Kann Defense", "Advance", "Advance Variation"),
    ("Catalan Opening", "Closed", "Closed Variation"),
    ("Dutch Defense", "Leningrad", "Leningrad Variation"),
    (
        "English Opening",
        "Anglo-Dutch Variation",
        "Anglo-Dutch Defense",
    ),
    (
        "English Opening",
        "King's English",
        "King's English Variation",
    ),
    (
        "English Opening",
        "Mikenas-Carls",
        "Mikenas-Carls Variation",
    ),
    ("English Opening", "Symmetrical", "Symmetrical Variation"),
    ("French Defense", "Classical", "Classical Variation"),
    ("Grob Opening", "Spike", "Spike Attack"),
    (
        "King's Gambit",
        "Accepted: Allgaier",
        "Accepted: Allgaier Gambit",
    ),
    (
        "King's Gambit",
        "Accepted: Kieseritzky",
        "Accepted: Kieseritzky Gambit",
    ),
    (
        "King's Gambit",
        "Declined: Classical",
        "Declined: Classical Variation",
    ),
    ("Modern Defense", "Averbakh Variation", "Averbakh System"),
    ("Philidor Defense", "Hanham", "Hanham Variation"),
    ("Philidor Defense", "Nimzowitsch", "Nimzowitsch Variation"),
    (
        "Queen's Gambit",
        "Accepted: Classical",
        "Accepted: Classical Defense",
    ),
    (
        "Queen's Gambit",
        "Declined: Austrian Attack",
        "Declined: Austrian Defense",
    ),
    (
        "Queen's Gambit",
        "Declined: Three Knights",
        "Declined: Three Knights Variation",
    ),
    ("Queen's Pawn Game", "Veresov", "Veresov Attack"),
    ("Ruy Lopez", "Classical Defense", "Classical Variation"),
    ("Ruy Lopez", "Exchange", "Exchange Variation"),
    ("Scotch Game", "Paulsen", "Paulsen Attack"),
    ("Scotch Game", "Paulsen Variation", "Paulsen Attack"),
    ("Vienna Game", "Hamppe-Muzio", "Hamppe-Muzio Gambit"),
];

/// The name a family's group goes by, so a variation written two ways is one group.
pub fn group_name<'a>(family: &str, name: &'a str) -> &'a str {
    SAME.iter()
        .find(|(f, from, _)| *f == family && *from == name)
        .map_or(name, |(_, _, to)| to)
}

/// The group within the family that a name from [`place`] belongs to, and the rest of it:
/// ("Najdorf Variation", "English Attack"). A gambit accepted or declined goes with the gambit.
pub fn group(sub: &str) -> (&str, Option<Cow<'_, str>>) {
    let cut = if sub.starts_with("With ") {
        sub.find([':', ','])
    } else {
        sub.find(',')
    };
    let (name, rest) = match cut {
        Some(i) => (sub[..i].trim(), Some(sub[i + 1..].trim())),
        None => (sub, None),
    };
    for (end, what) in [(" Accepted", "Accepted"), (" Declined", "Declined")] {
        if let Some(base) = name.strip_suffix(end) {
            return (
                base,
                Some(match rest {
                    Some(r) => format!("{what}, {r}").into(),
                    None => what.into(),
                }),
            );
        }
    }
    (name, rest.map(Cow::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_openings_share_a_family() {
        for (name, family, sub) in [
            ("Sicilian Defense", "Sicilian Defense", None),
            (
                "Sicilian Defense: Najdorf Variation, English Attack",
                "Sicilian Defense",
                Some("Najdorf Variation, English Attack"),
            ),
            ("King's Gambit Accepted", "King's Gambit", Some("Accepted")),
            (
                "Queen's Gambit Declined: Exchange Variation",
                "Queen's Gambit",
                Some("Declined: Exchange Variation"),
            ),
            (
                "Queen's Gambit Declined: Tarrasch Defense",
                "Tarrasch Defense",
                Some("Queen's Gambit Declined: Tarrasch Defense"),
            ),
            ("London System, with Be2", "London System", Some("With Be2")),
            (
                "Queen's Pawn Game: London System",
                "London System",
                Some("Queen's Pawn Game: London System"),
            ),
            (
                "King's Knight Opening",
                "King's Pawn Game",
                Some("King's Knight Opening"),
            ),
        ] {
            assert_eq!(place(name), (family, sub.map(Cow::from)), "{name}");
        }
        assert_eq!(
            group("Najdorf Variation, English Attack"),
            ("Najdorf Variation", Some("English Attack".into()))
        );
        assert_eq!(
            group("Smith-Morra Gambit Accepted, Paulsen Formation"),
            (
                "Smith-Morra Gambit",
                Some("Accepted, Paulsen Formation".into())
            )
        );
        assert_eq!(group("Accepted"), ("Accepted", None));
        assert_eq!(
            group("With e3: Line, a"),
            ("With e3", Some("Line, a".into()))
        );
    }

    /// Every entry of `SAME` joins two groups the book really has.
    #[test]
    fn joined_groups_exist() {
        let mut groups = std::collections::HashSet::new();
        for l in crate::book::lines() {
            if let (family, Some(sub)) = place(l.name) {
                groups.insert((family.to_string(), group(&sub).0.to_string()));
            }
        }
        for (family, from, to) in SAME {
            for name in [from, to] {
                assert!(
                    groups.contains(&(family.into(), name.into())),
                    "{family}: {name}"
                );
            }
            assert_eq!(group_name(family, from), to);
        }
    }

    /// Within a family no two openings go by the same name, and only one is the family's own.
    #[test]
    fn names_in_a_family_are_unique() {
        let mut seen = std::collections::HashMap::new();
        for l in crate::book::lines() {
            let other = seen.insert(place(l.name), l.name);
            assert!(other.is_none_or(|o| o == l.name), "{} / {other:?}", l.name);
        }
    }

    #[test]
    fn popularity_ranks_known_openings() {
        let lines = crate::book::lines();
        let reached = |name: &str| lines.iter().find(|l| l.name == name).unwrap().reached;
        assert!(reached("Sicilian Defense") > reached("Caro-Kann Defense: Panov Attack"));
        assert!(
            reached("Sicilian Defense: Najdorf Variation")
                > reached("Sicilian Defense: Najdorf Variation, English Attack")
        );
        // Every game counted for a line passed its position.
        assert!(lines.iter().all(|l| l.last <= l.reached));
    }
}
