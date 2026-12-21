//! The board and the evaluation graph drawn as SVG strings.
use super::{piece_id, square, xy, BoardState, SQ};
use crate::ui::icons::{class_color, class_icon_inner};
use review_core::review::Class;
use shakmaty::{Color, Position};
use std::fmt::Write;

pub fn board_svg(s: &BoardState) -> String {
    let mut o = String::with_capacity(8000);
    o.push_str(r#"<svg viewBox="0 0 320 320" xmlns="http://www.w3.org/2000/svg" class="board-svg" role="img" aria-label="Chess board">"#);
    if s.arrow.is_some() {
        o.push_str(r##"<defs><marker id="ah" viewBox="0 0 10 10" refX="5" refY="5" markerWidth="3.2" markerHeight="3.2" orient="auto-start-reverse"><path d="M0,0 L10,5 L0,10 z" fill="#4f9a45"/></marker></defs>"##);
    }
    // Two elements instead of 64: the light colour fills the board, one path draws every
    // dark square (the colouring is symmetric, so flipping doesn't change it).
    o.push_str(r#"<rect width="320" height="320" class="sq-l"/><path class="sq-d" d=""#);
    for sq in (0u8..64).filter(|sq| (sq % 8 + sq / 8) % 2 == 0) {
        let (x, y) = xy(sq, false);
        let _ = write!(o, "M{x} {y}h{SQ}v{SQ}h-{SQ}z");
    }
    o.push_str(r#""/>"#);
    if let Some((f, t)) = s.last {
        // A move marked wrong is tinted red instead of the usual highlight.
        let cls = if s.verdict.is_some_and(|(_, ok)| !ok) {
            r#"class="sq-wrong""#
        } else {
            r#"class="sq-last""#
        };
        for sq in [f, t] {
            let (x, y) = xy(sq, s.flipped);
            square(&mut o, x, y, cls);
        }
    }
    if let Some((f, t)) = s.premove {
        for sq in [f, t] {
            let (x, y) = xy(sq, s.flipped);
            square(&mut o, x, y, r#"class="sq-pre""#);
        }
    }
    if let Some((sq, c)) = s.badge {
        let (x, y) = xy(sq, s.flipped);
        square(
            &mut o,
            x,
            y,
            &format!(r#"fill="{}" opacity="0.38""#, class_color(c)),
        );
    }
    if let Some(sq) = s.selected {
        let (x, y) = xy(sq, s.flipped);
        square(&mut o, x, y, r#"class="sq-sel""#);
    }
    if let Some(sq) = s.hint {
        let (x, y) = xy(sq, s.flipped);
        let _ = write!(
            o,
            r#"<rect x="{}" y="{}" width="36" height="36" rx="4" class="sq-hint"/>"#,
            x + 2.0,
            y + 2.0
        );
    }
    if s.pos.is_check() {
        let turn = s.pos.turn();
        if let Some(k) = s.pos.board().king_of(turn) {
            let (x, y) = xy(k as u8, s.flipped);
            let _ = write!(
                o,
                r#"<circle cx="{}" cy="{}" r="19" class="sq-check"/>"#,
                x + 20.0,
                y + 20.0
            );
        }
    }
    for (sq, piece) in s.pos.board().iter() {
        let (x, y) = xy(sq as u8, s.flipped);
        let id = piece_id(piece.color, piece.role);
        // A piece the player just dropped there is already in place: no slide.
        match s
            .last
            .filter(|&(from, to)| s.slide && to == sq as u8 && s.lifted != Some(from))
        {
            Some((from, _)) => {
                let (fx, fy) = xy(from, s.flipped);
                let _ = write!(
                    o,
                    r##"<g class="slide" style="--dx:{}px;--dy:{}px"><use href="#{id}" transform="translate({x},{y})"/></g>"##,
                    fx - x,
                    fy - y
                );
            }
            None if s.lifted == Some(sq as u8) => {
                let _ = write!(
                    o,
                    r##"<use href="#{id}" transform="translate({x},{y})" opacity="0.3"/>"##
                );
            }
            None => {
                let _ = write!(o, r##"<use href="#{id}" transform="translate({x},{y})"/>"##);
            }
        }
    }
    // coordinates, drawn over the pieces so a piece never hides them
    for i in 0..8u8 {
        let file_ch = if s.flipped {
            (b'h' - i) as char
        } else {
            (b'a' + i) as char
        };
        let rank_ch = if s.flipped {
            (b'1' + i) as char
        } else {
            (b'8' - i) as char
        };
        let fx = i as f64 * SQ + 36.5;
        let light_bottom = i % 2 == 1;
        let _ = write!(
            o,
            r#"<text x="{fx}" y="317.5" class="coord {}" text-anchor="end">{file_ch}</text>"#,
            if light_bottom { "c-d" } else { "c-l" }
        );
        let _ = write!(
            o,
            r#"<text x="2" y="{}" class="coord {}">{rank_ch}</text>"#,
            i as f64 * SQ + 9.5,
            if i % 2 == 0 { "c-d" } else { "c-l" }
        );
    }
    for &sq in s.targets {
        let (x, y) = xy(sq, s.flipped);
        let (cx, cy) = (x + 20.0, y + 20.0);
        if s.pos
            .board()
            .piece_at(shakmaty::Square::new(sq as u32))
            .is_some()
        {
            let _ = write!(
                o,
                r#"<circle cx="{cx}" cy="{cy}" r="17" class="tgt-ring"/>"#
            );
        } else {
            let _ = write!(o, r#"<circle cx="{cx}" cy="{cy}" r="6" class="tgt-dot"/>"#);
        }
    }
    if let Some((f, t)) = s.arrow {
        let (x1, y1) = xy(f, s.flipped);
        let (x2, y2) = xy(t, s.flipped);
        let (x1, y1, x2, y2) = (x1 + 20.0, y1 + 20.0, x2 + 20.0, y2 + 20.0);
        let len = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt().max(1.0);
        let shrink = 10.0;
        let (ex, ey) = (x2 - (x2 - x1) / len * shrink, y2 - (y2 - y1) / len * shrink);
        let _ = write!(
            o,
            r#"<line x1="{x1}" y1="{y1}" x2="{ex}" y2="{ey}" class="arrow" marker-end="url(#ah)"/>"#
        );
    }
    if let Some((sq, c)) = s.badge {
        let (x, y) = xy(sq, s.flipped);
        let (bx, by) = ((x + 27.0).min(304.0), (y - 4.0).max(0.0));
        let _ = write!(
            o,
            r#"<g transform="translate({bx},{by}) scale(0.78)">{}</g>"#,
            class_icon_inner(c)
        );
    }
    if let Some((sq, ok)) = s.verdict {
        let (x, y) = xy(sq, s.flipped);
        let (cx, cy) = ((x + 33.0).min(311.0), (y + 7.0).max(9.0));
        let (fill, mark) = if ok {
            ("#4f9a45", "M-4.2,0.2 L-1.2,3.2 L4.4,-2.8")
        } else {
            ("#c9413b", "M-3.4,-3.4 L3.4,3.4 M3.4,-3.4 L-3.4,3.4")
        };
        let _ = write!(
            o,
            r##"<g transform="translate({cx},{cy})" class="verdict"><circle r="8.5" fill="{fill}" stroke="#fff" stroke-width="1.5"/><path d="{mark}" fill="none" stroke="#fff" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/></g>"##
        );
    }
    // Game over: a red "#" on the mated king, a grey "½" on both kings at stalemate.
    let end_badge = |o: &mut String, color: Color, fill: &str, text: &str, size: f64| {
        if let Some(k) = s.pos.board().king_of(color) {
            let (x, y) = xy(k as u8, s.flipped);
            let (cx, cy) = ((x + 33.0).min(311.0), (y + 7.0).max(9.0));
            let _ = write!(
                o,
                r##"<g transform="translate({cx},{cy})" class="end-badge"><circle r="9" fill="{fill}" stroke="#fff" stroke-width="1.5"/><text y="0.5" text-anchor="middle" dominant-baseline="central" font-size="{size}" font-weight="800" fill="#fff" font-family="system-ui, sans-serif">{text}</text></g>"##
            );
        }
    };
    if s.pos.is_checkmate() {
        end_badge(&mut o, s.pos.turn(), "#c9413b", "#", 11.5);
    } else if s.pos.is_stalemate() {
        for c in [Color::White, Color::Black] {
            end_badge(&mut o, c, "#7a7f7c", "½", 10.0);
        }
    }
    o.push_str("</svg>");
    o
}

/// White win% per ply (None = not analysed) -> area chart.
pub fn graph_svg(points: &[Option<f64>], marks: &[(usize, Class)]) -> String {
    let w = 600.0;
    let h = 110.0;
    let n = points.len().saturating_sub(1).max(1) as f64;
    let mut o = String::with_capacity(4000);
    let _ = write!(
        o,
        r#"<svg viewBox="0 0 {w} {h}" preserveAspectRatio="none" class="graph-svg">"#
    );
    let _ = write!(
        o,
        r#"<rect x="0" y="0" width="{w}" height="{h}" class="g-bg"/>"#
    );
    let known: Vec<(f64, f64)> = points
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.map(|v| (i as f64 / n * w, (100.0 - v) / 100.0 * h)))
        .collect();
    if let (Some(first), Some(last)) = (known.first(), known.last()) {
        let mut d = format!("M{:.1},{h} L{:.1},{:.1}", first.0, first.0, first.1);
        for (x, y) in &known[1..] {
            let _ = write!(d, " L{x:.1},{y:.1}");
        }
        let _ = write!(d, " L{:.1},{h} Z", last.0);
        let _ = write!(o, r#"<path d="{d}" class="g-white"/>"#);
    }
    let _ = write!(
        o,
        r#"<line x1="0" y1="{}" x2="{w}" y2="{}" class="g-mid"/>"#,
        h / 2.0,
        h / 2.0
    );
    o.push_str("</svg>");
    // Dots are drawn in a non-stretched overlay so they stay round.
    let mut dots = String::new();
    for (ply, c) in marks {
        if let Some(Some(v)) = points.get(*ply) {
            let _ = write!(
                dots,
                r#"<span class="g-dot" style="left:{:.3}%;top:{:.3}%;background:{}"></span>"#,
                *ply as f64 / n * 100.0,
                100.0 - v,
                class_color(*c)
            );
        }
    }
    format!("{o}{dots}")
}
