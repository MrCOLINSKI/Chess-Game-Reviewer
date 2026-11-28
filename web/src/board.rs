//! SVG rendering for the board, eval bar and eval graph (built as strings in Rust).
use review_core::review::Class;
use shakmaty::{Chess, Color, Position, Role};
use std::fmt::Write;

pub const SPRITE: &str = include_str!("pieces.svg");
const SQ: f64 = 40.0;

pub struct BoardState<'a> {
    pub pos: &'a Chess,
    pub flipped: bool,
    pub last: Option<(u8, u8)>,
    pub badge: Option<(u8, Class)>,
    pub arrow: Option<(u8, u8)>,
    pub check: bool,
}

fn xy(sq: u8, flipped: bool) -> (f64, f64) {
    let file = (sq % 8) as f64;
    let rank = (sq / 8) as f64;
    if flipped {
        ((7.0 - file) * SQ, rank * SQ)
    } else {
        (file * SQ, (7.0 - rank) * SQ)
    }
}

fn piece_id(color: Color, role: Role) -> String {
    format!("{}{}", if color == Color::White { 'w' } else { 'b' }, role.char())
}

pub fn class_color(c: Class) -> &'static str {
    match c {
        Class::Brilliant => "#26c2b0",
        Class::Great => "#5b8fd6",
        Class::Best => "#7fbf4d",
        Class::Excellent => "#8fc057",
        Class::Good => "#9bb38a",
        Class::Book => "#b08a63",
        Class::Forced => "#97a3ad",
        Class::Inaccuracy => "#f2c14e",
        Class::Mistake => "#f08c2e",
        Class::Miss => "#ee6b55",
        Class::Blunder => "#e0413a",
    }
}

pub fn board_svg(s: &BoardState) -> String {
    let mut o = String::with_capacity(8000);
    o.push_str(r#"<svg viewBox="0 0 320 320" xmlns="http://www.w3.org/2000/svg" class="board-svg" role="img" aria-label="Chess board">"#);
    o.push_str(r##"<defs><marker id="ah" viewBox="0 0 10 10" refX="5" refY="5" markerWidth="3.2" markerHeight="3.2" orient="auto-start-reverse"><path d="M0,0 L10,5 L0,10 z" fill="#58b36b"/></marker></defs>"##);
    for sq in 0u8..64 {
        let (x, y) = xy(sq, s.flipped);
        let light = (sq % 8 + sq / 8) % 2 == 1;
        let cls = if light { "sq-l" } else { "sq-d" };
        let _ = write!(o, r#"<rect x="{x}" y="{y}" width="40" height="40" class="{cls}"/>"#);
    }
    if let Some((f, t)) = s.last {
        for sq in [f, t] {
            let (x, y) = xy(sq, s.flipped);
            let _ = write!(o, r#"<rect x="{x}" y="{y}" width="40" height="40" class="sq-last"/>"#);
        }
    }
    if let Some((sq, c)) = s.badge {
        let (x, y) = xy(sq, s.flipped);
        let _ = write!(o, r#"<rect x="{x}" y="{y}" width="40" height="40" fill="{}" opacity="0.38"/>"#, class_color(c));
    }
    if s.check {
        let turn = s.pos.turn();
        if let Some(k) = s.pos.board().king_of(turn) {
            let (x, y) = xy(k as u8, s.flipped);
            let _ = write!(o, r#"<circle cx="{}" cy="{}" r="19" class="sq-check"/>"#, x + 20.0, y + 20.0);
        }
    }
    // coordinates
    for i in 0..8u8 {
        let file_ch = if s.flipped { (b'h' - i) as char } else { (b'a' + i) as char };
        let rank_ch = if s.flipped { (b'1' + i) as char } else { (b'8' - i) as char };
        let fx = i as f64 * SQ + 36.5;
        let light_bottom = i % 2 == 1;
        let _ = write!(o, r#"<text x="{fx}" y="317.5" class="coord {}" text-anchor="end">{file_ch}</text>"#, if light_bottom { "c-d" } else { "c-l" });
        let _ = write!(o, r#"<text x="2" y="{}" class="coord {}">{rank_ch}</text>"#, i as f64 * SQ + 9.5, if i % 2 == 0 { "c-d" } else { "c-l" });
    }
    for (sq, piece) in s.pos.board().iter() {
        let (x, y) = xy(sq as u8, s.flipped);
        let _ = write!(o, r##"<use href="#{}" transform="translate({x},{y})"/>"##, piece_id(piece.color, piece.role));
    }
    if let Some((f, t)) = s.arrow {
        let (x1, y1) = xy(f, s.flipped);
        let (x2, y2) = xy(t, s.flipped);
        let (x1, y1, x2, y2) = (x1 + 20.0, y1 + 20.0, x2 + 20.0, y2 + 20.0);
        let len = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt().max(1.0);
        let shrink = 10.0;
        let (ex, ey) = (x2 - (x2 - x1) / len * shrink, y2 - (y2 - y1) / len * shrink);
        let _ = write!(o, r#"<line x1="{x1}" y1="{y1}" x2="{ex}" y2="{ey}" class="arrow" marker-end="url(#ah)"/>"#);
    }
    if let Some((sq, c)) = s.badge {
        let (x, y) = xy(sq, s.flipped);
        let (cx, cy) = ((x + 35.0).min(312.0), (y + 5.0).max(8.0));
        let _ = write!(
            o,
            r##"<g class="badge"><circle cx="{cx}" cy="{cy}" r="8" fill="{}" stroke="#fff" stroke-width="1.2"/><text x="{cx}" y="{}" text-anchor="middle" class="badge-t">{}</text></g>"##,
            class_color(c),
            cy + 3.2,
            c.glyph()
        );
    }
    o.push_str("</svg>");
    o
}

/// White win% per ply (None = not analysed) -> area chart.
pub fn graph_svg(points: &[Option<f64>], marks: &[(usize, Class)], current: usize) -> String {
    let w = 600.0;
    let h = 110.0;
    let n = points.len().saturating_sub(1).max(1) as f64;
    let mut o = String::with_capacity(4000);
    let _ = write!(o, r#"<svg viewBox="0 0 {w} {h}" preserveAspectRatio="none" class="graph-svg">"#);
    let _ = write!(o, r#"<rect x="0" y="0" width="{w}" height="{h}" class="g-bg"/>"#);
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
    let _ = write!(o, r#"<line x1="0" y1="{}" x2="{w}" y2="{}" class="g-mid"/>"#, h / 2.0, h / 2.0);
    let cx = current as f64 / n * w;
    let _ = write!(o, r#"<line x1="{cx}" y1="0" x2="{cx}" y2="{h}" class="g-cur"/>"#);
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
