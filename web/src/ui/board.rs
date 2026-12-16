//! SVG rendering for the board, eval bar and eval graph (built as strings in Rust).
use crate::ui::icons::{class_color, class_icon_inner};
use leptos::prelude::*;
use review_core::review::Class;
use shakmaty::{Chess, Color, Position, Role};
use std::fmt::Write;

/// Piece sets: (stored key, label, sprite). Each sprite defines "wk" … "bp" in a 40-unit square.
pub const PIECE_SETS: [(&str, &str, &str); 4] = [
    ("merida", "Merida", include_str!("pieces/merida.svg")),
    ("celtic", "Celtic", include_str!("pieces/celtic.svg")),
    ("kosal", "Kosal", include_str!("pieces/kosal.svg")),
    ("classic", "Classic", include_str!("pieces/classic.svg")),
];

/// The piece set picked on this device (Merida unless another was chosen).
pub fn piece_set() -> &'static str {
    let saved = crate::util::store_get("pieces").unwrap_or_default();
    PIECE_SETS
        .iter()
        .find(|(k, _, _)| *k == saved)
        .map_or(PIECE_SETS[0].0, |(k, _, _)| k)
}

pub fn sprite(set: &str) -> &'static str {
    PIECE_SETS
        .iter()
        .find(|(k, _, _)| *k == set)
        .map_or(PIECE_SETS[0].2, |(_, _, s)| s)
}

/// The piece set shown everywhere; changing it redraws every board.
#[derive(Clone, Copy)]
pub struct Pieces(pub RwSignal<&'static str>);
const SQ: f64 = 40.0;

pub struct BoardState<'a> {
    pub pos: &'a Chess,
    pub flipped: bool,
    pub last: Option<(u8, u8)>,
    pub badge: Option<(u8, Class)>,
    pub arrow: Option<(u8, u8)>,
    /// Animate the last move's piece sliding in from its origin square.
    pub slide: bool,
    /// Picked-up piece and where it can go (puzzles).
    pub selected: Option<u8>,
    pub targets: &'a [u8],
    /// Puzzle feedback: a tick (true) or cross (false) badge on a square.
    pub verdict: Option<(u8, bool)>,
    /// Piece being dragged: drawn faded on its square.
    pub lifted: Option<u8>,
    /// Puzzle hint: a bold ring on the piece that moves.
    pub hint: Option<u8>,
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

fn square(o: &mut String, x: f64, y: f64, attrs: &str) {
    let _ = write!(
        o,
        r#"<rect x="{x}" y="{y}" width="{SQ}" height="{SQ}" {attrs}/>"#
    );
}

fn piece_id(color: Color, role: Role) -> String {
    format!(
        "{}{}",
        if color == Color::White { 'w' } else { 'b' },
        role.char()
    )
}

/// Squares the piece on `from` can move to.
pub fn targets(pos: &Chess, from: u8) -> Vec<u8> {
    pos.legal_moves()
        .iter()
        .map(review_core::pgn::move_squares)
        .filter(|&(f, _)| f == from)
        .map(|(_, t)| t)
        .collect()
}

/// The square under a point on a board element.
fn square_from(el: &web_sys::Element, x: f64, y: f64, flipped: bool) -> Option<u8> {
    let rect = el.get_bounding_client_rect();
    if rect.width() <= 0.0 {
        return None;
    }
    let cell = |v: f64, start: f64, size: f64| {
        ((((v - start) / size) * 8.0).floor() as i32).clamp(0, 7) as u8
    };
    let (fx, fy) = (
        cell(x, rect.left(), rect.width()),
        cell(y, rect.top(), rect.height()),
    );
    let (file, rank) = if flipped { (7 - fx, fy) } else { (fx, 7 - fy) };
    Some(rank * 8 + file)
}

/// Sprite id of the piece on `sq` ("wN"), if any.
pub fn piece_id_at(pos: &Chess, sq: u8) -> Option<String> {
    pos.board()
        .piece_at(shakmaty::Square::new(sq as u32))
        .map(|p| piece_id(p.color, p.role))
}

/// A board you can play on by tapping (piece, then square) or dragging.
/// `on_square` gets tap semantics: it selects, deselects or moves using `selected`.
/// A touch that starts on one of `side`'s pieces grabs it; any other touch can
/// scroll the page, and only counts as a tap if it ends without scrolling.
#[component]
pub fn PlayBoard(
    #[prop(into)] html: Signal<String>,
    #[prop(into)] flipped: Signal<bool>,
    selected: RwSignal<Option<u8>>,
    /// The square whose piece is being dragged (drawn faded in place).
    lifted: RwSignal<Option<u8>>,
    #[prop(into)] piece_at: Callback<u8, Option<String>>,
    #[prop(into)] on_square: Callback<u8>,
    /// The player's colour: only their pieces can be picked up.
    #[prop(into)]
    side: Signal<Color>,
) -> impl IntoView {
    use leptos::ev::PointerEvent;
    use wasm_bindgen::JsCast;
    // (square picked up, start x, start y, deselect on release if not dragged)
    let press = StoredValue::new(None::<(u8, f64, f64, bool)>);
    // A touch on a square without a grabbable piece: (square, start x, start y).
    let tap = StoredValue::new(None::<(u8, f64, f64)>);
    // The current touch grabbed a piece, so it must not scroll the page.
    let grabbing = StoredValue::new(false);
    let ghost = RwSignal::new(None::<(String, f64, f64, f64)>);
    let board_el = |ev: &PointerEvent| {
        ev.current_target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
    };
    let grabbable = move |sq: u8| {
        let c = if side.get_untracked() == Color::White {
            'w'
        } else {
            'b'
        };
        piece_at.run(sq).is_some_and(|id| id.starts_with(c))
    };

    let down = move |ev: PointerEvent| {
        if !ev.is_primary() || ev.button() > 0 {
            return;
        }
        let Some(el) = board_el(&ev) else { return };
        let (x, y) = (ev.client_x() as f64, ev.client_y() as f64);
        let Some(sq) = square_from(&el, x, y, flipped.get_untracked()) else {
            return;
        };
        tap.set_value(None);
        press.set_value(None);
        if !grabbable(sq) {
            // Decide on release, so a swipe that starts here can scroll instead.
            grabbing.set_value(false);
            tap.set_value(Some((sq, x, y)));
            return;
        }
        grabbing.set_value(true);
        ev.prevent_default();
        let _ = el.set_pointer_capture(ev.pointer_id());
        let was_selected = selected.get_untracked() == Some(sq);
        if !was_selected {
            on_square.run(sq);
        }
        press.set_value((selected.get_untracked() == Some(sq)).then_some((sq, x, y, was_selected)));
    };
    let moved = move |ev: PointerEvent| {
        let Some((from, sx, sy, _)) = press.get_value() else {
            return;
        };
        let (x, y) = (ev.client_x() as f64, ev.client_y() as f64);
        if lifted.get_untracked().is_none() && (x - sx).hypot(y - sy) < 6.0 {
            return;
        }
        let Some(el) = board_el(&ev) else { return };
        let rect = el.get_bounding_client_rect();
        let size = rect.width() / 8.0;
        if lifted.get_untracked().is_none() {
            lifted.set(Some(from));
        }
        if let Some(id) = piece_at.run(from) {
            ghost.set(Some((
                id,
                x - rect.left() - size / 2.0,
                y - rect.top() - size / 2.0,
                size,
            )));
        }
    };
    let up = move |ev: PointerEvent| {
        grabbing.set_value(false);
        if let Some((sq, sx, sy)) = tap.get_value() {
            tap.set_value(None);
            let (x, y) = (ev.client_x() as f64, ev.client_y() as f64);
            if (x - sx).hypot(y - sy) < 12.0 {
                on_square.run(sq);
            }
            return;
        }
        let Some((from, _, _, deselect)) = press.get_value() else {
            return;
        };
        press.set_value(None);
        let dragged = lifted.get_untracked().is_some();
        lifted.set(None);
        ghost.set(None);
        let to = board_el(&ev).and_then(|el| {
            square_from(
                &el,
                ev.client_x() as f64,
                ev.client_y() as f64,
                flipped.get_untracked(),
            )
        });
        match to {
            Some(to) if dragged && to != from => on_square.run(to),
            _ if !dragged && deselect => on_square.run(from),
            _ => {}
        }
    };
    let cancel = move |_: PointerEvent| {
        grabbing.set_value(false);
        tap.set_value(None);
        press.set_value(None);
        lifted.set(None);
        ghost.set(None);
    };

    // Touch events follow the pointer events: cancelling the touch that grabbed a
    // piece stops the page from scrolling under the drag. Needs a non-passive listener,
    // removed again (and its closure freed) when the board goes away.
    let node = NodeRef::<leptos::html::Div>::new();
    let listener = StoredValue::new_local(None::<TouchGuard>);
    Effect::new(move |_| {
        let Some(el) = node.get() else { return };
        let f = wasm_bindgen::closure::Closure::<dyn Fn(web_sys::TouchEvent)>::new(
            move |ev: web_sys::TouchEvent| {
                if grabbing.try_get_value().unwrap_or(false) && ev.cancelable() {
                    ev.prevent_default();
                }
            },
        );
        let opts = web_sys::AddEventListenerOptions::new();
        opts.set_passive(false);
        for name in TouchGuard::EVENTS {
            let _ = el.add_event_listener_with_callback_and_add_event_listener_options(
                name,
                f.as_ref().unchecked_ref(),
                &opts,
            );
        }
        listener.set_value(Some(TouchGuard {
            target: el.unchecked_into(),
            f,
        }));
    });

    view! {
        <div class="play-board">
            // Input goes to a layer that is never redrawn: a touch whose target is replaced
            // mid-gesture loses its later touch events, so it could not stop the scroll.
            <div class="board pz-board">
                <div class="board-face" inner_html=move || html.get()></div>
                <div class="board-hit" node_ref=node
                    on:pointerdown=down on:pointermove=moved on:pointerup=up on:pointercancel=cancel></div>
            </div>
            {move || ghost.get().map(|(id, x, y, size)| view! {
                <svg class="drag-ghost" viewBox="0 0 40 40" style=format!("left:{x}px;top:{y}px;width:{size}px;height:{size}px")
                    inner_html=format!(r##"<use href="#{id}"/>"##)></svg>
            })}
        </div>
    }
}

/// The board's touch listener: removed from its element when dropped.
struct TouchGuard {
    target: web_sys::EventTarget,
    f: wasm_bindgen::closure::Closure<dyn Fn(web_sys::TouchEvent)>,
}

impl TouchGuard {
    const EVENTS: [&'static str; 2] = ["touchstart", "touchmove"];
}

impl Drop for TouchGuard {
    fn drop(&mut self) {
        use wasm_bindgen::JsCast;
        for name in Self::EVENTS {
            let _ = self
                .target
                .remove_event_listener_with_callback(name, self.f.as_ref().unchecked_ref());
        }
    }
}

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
    // coordinates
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
    for (sq, piece) in s.pos.board().iter() {
        let (x, y) = xy(sq as u8, s.flipped);
        let id = piece_id(piece.color, piece.role);
        match s.last.filter(|&(_, to)| s.slide && to == sq as u8) {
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
