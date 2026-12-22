//! Parsing of Stockfish UCI output.
use crate::score::RawScore;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoLine {
    pub depth: u32,
    pub multipv: u32,
    pub score: RawScore,
    pub pv: Vec<String>,
}

/// Parse an `info ... score ... pv ...` line. Returns None for lines without a
/// usable exact score (e.g. `currmove`, `string`, bound scores).
pub fn parse_info(line: &str) -> Option<InfoLine> {
    let mut it = line.split_whitespace();
    if it.next()? != "info" {
        return None;
    }
    let mut depth = None;
    let mut multipv = 1;
    let mut score = None;
    let mut pv = Vec::new();
    while let Some(tok) = it.next() {
        match tok {
            "depth" => depth = it.next()?.parse().ok(),
            "multipv" => multipv = it.next()?.parse().ok()?,
            "score" => {
                let kind = it.next()?;
                let v: i32 = it.next()?.parse().ok()?;
                score = Some(match kind {
                    "cp" => RawScore::Cp(v),
                    "mate" => RawScore::Mate(v),
                    _ => return None,
                });
            }
            "lowerbound" | "upperbound" => return None,
            "pv" => {
                pv = it.by_ref().map(str::to_owned).collect();
            }
            "string" => return None,
            _ => {}
        }
    }
    Some(InfoLine {
        depth: depth?,
        multipv,
        score: score?,
        pv,
    })
}

/// Parse `bestmove e2e4 [ponder ...]`. `(none)` yields Some(None).
pub fn parse_bestmove(line: &str) -> Option<Option<String>> {
    let mut it = line.split_whitespace();
    if it.next()? != "bestmove" {
        return None;
    }
    let m = it.next()?;
    Some(if m == "(none)" {
        None
    } else {
        Some(m.to_owned())
    })
}

/// Result of analysing one position: best line per multipv slot (1-based index 0 = best).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EngineResult {
    pub lines: Vec<InfoLine>,
    /// Score of the second-best line, also when a cut-off search left it one depth from the
    /// best line (`lines` drops it then). None means there was no second line, not that it
    /// is unknown: a review would take that for an only move.
    pub second: Option<RawScore>,
    pub bestmove: Option<String>,
}

/// Collapse all output lines of one `go` into the deepest info per multipv.
pub fn collect(output: &[String]) -> EngineResult {
    let mut res = EngineResult::default();
    let mut slots: Vec<Option<InfoLine>> = Vec::new();
    for l in output {
        if let Some(info) = parse_info(l) {
            let idx = info.multipv.saturating_sub(1) as usize;
            // Stockfish allows at most 256 lines; anything past that is garbage.
            if idx >= 256 {
                continue;
            }
            if slots.len() <= idx {
                slots.resize(idx + 1, None);
            }
            if slots[idx]
                .as_ref()
                .is_none_or(|old| info.depth >= old.depth)
            {
                slots[idx] = Some(info);
            }
        } else if let Some(bm) = parse_bestmove(l) {
            res.bestmove = bm;
        }
    }
    // Keep a contiguous prefix: line 2 is meaningless without line 1, and a
    // line left shallower by a cut-off search isn't comparable to line 1.
    let top = slots.first().cloned().flatten().map(|l| l.depth);
    res.second = top.and_then(|t| {
        let l = slots.get(1)?.as_ref()?;
        (l.depth.abs_diff(t) <= 1).then_some(l.score)
    });
    res.lines = slots
        .into_iter()
        .map_while(|s| s)
        .take_while(|l| Some(l.depth) == top)
        .collect();
    res
}

/// A bot strength below Stockfish's own `UCI_Elo` floor (1320): a shallow multi-line
/// search, then a weighted random pick that favours good moves less the weaker it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeakLevel {
    pub elo: u32,
    pub depth: u32,
    pub multipv: u32,
    /// Softmax temperature in centipawns: a move `temp` worse than the best is e times less likely.
    pub temp: f64,
}

pub const WEAK_LEVELS: [WeakLevel; 5] = [
    WeakLevel {
        elo: 400,
        depth: 1,
        multipv: 24,
        temp: 500.0,
    },
    WeakLevel {
        elo: 600,
        depth: 1,
        multipv: 14,
        temp: 260.0,
    },
    WeakLevel {
        elo: 800,
        depth: 2,
        multipv: 10,
        temp: 150.0,
    },
    WeakLevel {
        elo: 1000,
        depth: 3,
        multipv: 8,
        temp: 85.0,
    },
    WeakLevel {
        elo: 1200,
        depth: 5,
        multipv: 6,
        temp: 45.0,
    },
];

/// Picks a move from multi-line output; `r` is uniform in [0, 1).
pub fn weighted_pick(lines: &[InfoLine], temp: f64, r: f64) -> Option<String> {
    let value = |l: &InfoLine| -> f64 {
        match l.score {
            RawScore::Cp(cp) => cp as f64,
            // Mates dominate: winning ones are near-certain picks, getting mated is avoided.
            RawScore::Mate(n) if n > 0 => 20_000.0 - n as f64,
            RawScore::Mate(n) => -20_000.0 - n as f64,
        }
    };
    let cands: Vec<(&str, f64)> = lines
        .iter()
        .filter_map(|l| Some((l.pv.first()?.as_str(), value(l))))
        .collect();
    let best = cands.iter().map(|c| c.1).fold(f64::MIN, f64::max);
    let weights: Vec<f64> = cands
        .iter()
        .map(|c| ((c.1 - best) / temp.max(1.0)).exp())
        .collect();
    let total: f64 = weights.iter().sum();
    let mut x = r * total;
    for (c, w) in cands.iter().zip(&weights) {
        if x < *w {
            return Some(c.0.to_string());
        }
        x -= w;
    }
    cands.last().map(|c| c.0.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cp() {
        let i = parse_info(
            "info depth 14 seldepth 20 multipv 2 score cp -34 nodes 1000 nps 5 pv e7e5 g1f3",
        )
        .unwrap();
        assert_eq!(i.depth, 14);
        assert_eq!(i.multipv, 2);
        assert_eq!(i.score, RawScore::Cp(-34));
        assert_eq!(i.pv, vec!["e7e5", "g1f3"]);
    }

    #[test]
    fn parses_mate_and_skips_bounds() {
        assert_eq!(
            parse_info("info depth 5 score mate -2 pv a1a2")
                .unwrap()
                .score,
            RawScore::Mate(-2)
        );
        assert!(parse_info("info depth 5 score cp 10 lowerbound pv a1a2").is_none());
        assert!(parse_info("info depth 5 currmove e2e4 currmovenumber 1").is_none());
        assert!(parse_info("info string NNUE loaded").is_none());
        assert!(parse_info("info depth 0 score mate 0").is_some());
    }

    #[test]
    fn bestmove() {
        assert_eq!(
            parse_bestmove("bestmove e2e4 ponder e7e5"),
            Some(Some("e2e4".into()))
        );
        assert_eq!(parse_bestmove("bestmove (none)"), Some(None));
        assert_eq!(parse_bestmove("info depth 1"), None);
    }

    #[test]
    fn collect_keeps_deepest() {
        let out: Vec<String> = [
            "info depth 1 multipv 1 score cp 10 pv e2e4",
            "info depth 1 multipv 2 score cp 5 pv d2d4",
            "info depth 2 multipv 1 score cp 20 pv g1f3",
            "bestmove g1f3",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let r = collect(&out);
        // Search cut off after line 1 reached depth 2: the depth-1 line 2 is dropped.
        assert_eq!(r.lines.len(), 1);
        assert_eq!(r.lines[0].pv[0], "g1f3");
        // Its score still says there was a second move.
        assert_eq!(r.second, Some(RawScore::Cp(5)));
        assert_eq!(r.bestmove.as_deref(), Some("g1f3"));

        let mut full = out.clone();
        full.insert(3, "info depth 2 multipv 2 score cp 15 pv d2d4".into());
        let r = collect(&full);
        assert_eq!(r.lines.len(), 2);
        assert_eq!(r.lines[1].pv[0], "d2d4");
        assert_eq!(r.second, Some(RawScore::Cp(15)));

        // A huge multipv index doesn't allocate or count.
        full.push("info depth 2 multipv 4000000000 score cp 1 pv a2a3".into());
        assert_eq!(collect(&full).lines.len(), 2);
    }

    #[test]
    fn weak_pick_prefers_good_moves() {
        let line = |mv: &str, cp: i32| InfoLine {
            depth: 1,
            multipv: 1,
            score: RawScore::Cp(cp),
            pv: vec![mv.into()],
        };
        let lines = vec![line("e2e4", 30), line("a2a3", -20), line("d1h5", -900)];
        let count = |temp: f64, mv: &str| {
            (0..1000)
                .filter(|i| weighted_pick(&lines, temp, *i as f64 / 1000.0).as_deref() == Some(mv))
                .count()
        };
        assert!(count(45.0, "e2e4") > 700);
        assert!(count(45.0, "d1h5") == 0);
        assert!(
            count(500.0, "d1h5") > 50,
            "the weakest level still hangs pieces sometimes"
        );
        let mate = vec![
            line("a2a3", 0),
            InfoLine {
                depth: 1,
                multipv: 2,
                score: RawScore::Mate(1),
                pv: vec!["d1h5".into()],
            },
        ];
        assert_eq!(weighted_pick(&mate, 500.0, 0.5).as_deref(), Some("d1h5"));
        assert_eq!(weighted_pick(&[], 100.0, 0.5), None);
    }
}
