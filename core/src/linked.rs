//! chess.com and Lichess accounts linked to a profile, synced across devices.
//! Stored as "chesscom=Name@ms;lichess=@ms": each site keeps the change made last
//! (an empty name is an unlink, so unlinking on one device carries over too).

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Link {
    pub name: String,
    /// When it was linked or unlinked (ms since 1970).
    pub at: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Linked {
    pub chesscom: Link,
    pub lichess: Link,
}

impl Link {
    /// This link changed to `name` (empty: unlinked) at `now`. Always later than the change it
    /// replaces, even if that one was made while a device's clock ran ahead.
    pub fn change(&self, name: &str, now: f64) -> Link {
        Link {
            name: name.trim().to_string(),
            at: now.max(self.at + 1.0),
        }
    }
}

impl Linked {
    pub fn parse(s: &str) -> Linked {
        let mut out = Linked::default();
        for part in s.split(';') {
            let Some((site, rest)) = part.split_once('=') else {
                continue;
            };
            let Some((name, at)) = rest.rsplit_once('@') else {
                continue;
            };
            let link = Link {
                name: name.trim().to_string(),
                at: at.parse().unwrap_or(0.0),
            };
            match site {
                "chesscom" => out.chesscom = link,
                "lichess" => out.lichess = link,
                _ => {}
            }
        }
        out
    }

    pub fn format(&self) -> String {
        let one = |site: &str, l: &Link| {
            (l.at > 0.0 || !l.name.is_empty()).then(|| format!("{site}={}@{}", l.name, l.at))
        };
        [
            one("chesscom", &self.chesscom),
            one("lichess", &self.lichess),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(";")
    }

    /// Per site, the later change wins (ties: `a`).
    pub fn merge(a: &Linked, b: &Linked) -> Linked {
        let pick = |x: &Link, y: &Link| if y.at > x.at { y.clone() } else { x.clone() };
        Linked {
            chesscom: pick(&a.chesscom, &b.chesscom),
            lichess: pick(&a.lichess, &b.lichess),
        }
    }

    /// The linked accounts as (is_lichess, name).
    pub fn accounts(&self) -> Vec<(bool, String)> {
        [(false, &self.chesscom), (true, &self.lichess)]
            .into_iter()
            .filter(|(_, l)| !l.name.is_empty())
            .map(|(lichess, l)| (lichess, l.name.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_merge() {
        let a = Linked::parse("chesscom=MrColinski@100;lichess=@50");
        assert_eq!(a.chesscom.name, "MrColinski");
        assert_eq!(
            a.lichess,
            Link {
                name: String::new(),
                at: 50.0
            }
        );
        assert_eq!(Linked::parse(&a.format()), a);
        assert_eq!(Linked::parse("").format(), "");
        // The other device linked Lichess later, and unlinked chess.com earlier.
        let b = Linked::parse("chesscom=@90;lichess=colin@60");
        let m = Linked::merge(&a, &b);
        assert_eq!(m.chesscom.name, "MrColinski");
        assert_eq!(m.lichess.name, "colin");
        assert_eq!(
            m.accounts(),
            vec![(false, "MrColinski".into()), (true, "colin".into())]
        );
        // Linked while the clock was ahead, unlinked once it was right: still unlinked.
        let gone = Linked {
            chesscom: a.chesscom.change("", 40.0),
            ..a.clone()
        };
        assert_eq!(Linked::merge(&a, &gone).chesscom.name, "");
        assert_eq!(a.chesscom.change(" New ", 500.0).at, 500.0);
        assert_eq!(a.chesscom.change(" New ", 500.0).name, "New");
        // An unlink made later wins.
        let c = Linked::parse("chesscom=@200");
        assert_eq!(Linked::merge(&a, &c).chesscom.name, "");
    }
}
