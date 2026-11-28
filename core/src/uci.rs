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
    pub bestmove: Option<String>,
}

/// Collapse all output lines of one `go` into the deepest info per multipv.
pub fn collect(output: &[String]) -> EngineResult {
    let mut res = EngineResult::default();
    let mut slots: Vec<Option<InfoLine>> = Vec::new();
    for l in output {
        if let Some(info) = parse_info(l) {
            let idx = info.multipv.saturating_sub(1) as usize;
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
    res.lines = slots
        .into_iter()
        .map_while(|s| s)
        .take_while(|l| Some(l.depth) == top)
        .collect();
    res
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
        assert_eq!(r.bestmove.as_deref(), Some("g1f3"));

        let mut full = out.clone();
        full.insert(3, "info depth 2 multipv 2 score cp 15 pv d2d4".into());
        let r = collect(&full);
        assert_eq!(r.lines.len(), 2);
        assert_eq!(r.lines[1].pv[0], "d2d4");
    }
}
