//! The board you play on: tap, drag or use the keyboard, with touch handling that still
//! lets the page scroll, and the piece picker for a promotion.
use leptos::prelude::*;
use shakmaty::{Chess, Color, Move, Position, Role};
use std::cell::RefCell;

/// The board's place on screen, taken when a press starts: (left, top, size).
type Rect = (f64, f64, f64);

fn rect_of(el: &web_sys::Element) -> Rect {
    let r = el.get_bounding_client_rect();
    (r.left(), r.top(), r.width())
}

/// The dragged piece's style: centred on the pointer.
fn ghost_style((left, top, size): Rect, x: f64, y: f64) -> String {
    let s = size / 8.0;
    // Kept inside the window: past its edge the page would grow and get scrollbars.
    let (x, y) = match crate::util::window()
        .document()
        .and_then(|d| d.document_element())
    {
        Some(page) => {
            let edge = s * 0.56;
            let within = |v: f64, end: i32| v.min(f64::from(end) - edge).max(edge);
            (
                within(x, page.client_width()),
                within(y, page.client_height()),
            )
        }
        None => (x, y),
    };
    format!(
        "width:{s}px;height:{s}px;transform:translate3d({}px,{}px,0) scale(1.12)",
        x - left - s / 2.0,
        y - top - s / 2.0
    )
}

/// The square under a point, or None off the board.
fn square_from((left, top, size): Rect, x: f64, y: f64, flipped: bool) -> Option<u8> {
    if size <= 0.0 {
        return None;
    }
    let cell = |v: f64, start: f64| {
        let i = (((v - start) / size) * 8.0).floor();
        (0.0..8.0).contains(&i).then_some(i as u8)
    };
    let (fx, fy) = (cell(x, left)?, cell(y, top)?);
    let (file, rank) = if flipped { (7 - fx, fy) } else { (fx, 7 - fy) };
    Some(rank * 8 + file)
}

/// Where a square is drawn: (column, row) from the top left.
fn screen_cell(sq: u8, flipped: bool) -> (u8, u8) {
    let (file, rank) = (sq % 8, sq / 8);
    if flipped {
        (7 - file, rank)
    } else {
        (file, 7 - rank)
    }
}

/// A promotion waiting for its piece: the square and the side promoting.
type Ask = Option<(u8, Color)>;
/// What to do with the piece picked.
type Done = Option<Box<dyn FnOnce(Role)>>;

thread_local! {
    static PROMO: ArcRwSignal<Ask> = ArcRwSignal::new(None);
    static PROMO_DONE: RefCell<Done> = const { RefCell::new(None) };
}

/// Closes the picker, playing the promotion if a piece was picked.
pub fn close_promotion(pick: Option<Role>) {
    PROMO.with(|s| s.set(None));
    let done = PROMO_DONE.with(|d| d.borrow_mut().take());
    if let (Some(done), Some(role)) = (done, pick) {
        done(role);
    }
}

/// Plays the move from `from` to `to` with `play`. A promotion with a choice of piece
/// first shows the picker on the board, and plays once a piece is picked (or nothing,
/// if it's cancelled). False when there's no such legal move.
pub fn choose_move(pos: &Chess, from: u8, to: u8, play: impl FnOnce(Move) + 'static) -> bool {
    let cands: Vec<Move> = pos
        .legal_moves()
        .into_iter()
        .filter(|m| review_core::pgn::move_squares(m) == (from, to))
        .collect();
    match cands.as_slice() {
        [] => false,
        [m] => {
            play(*m);
            true
        }
        _ if cands.iter().any(|m| m.promotion().is_none()) => {
            play(cands[0]);
            true
        }
        _ => {
            PROMO_DONE.with(|d| {
                *d.borrow_mut() = Some(Box::new(move |role| {
                    if let Some(m) = cands.into_iter().find(|m| m.promotion() == Some(role)) {
                        play(m);
                    }
                }))
            });
            PROMO.with(|s| s.set(Some((to, pos.turn()))));
            true
        }
    }
}

/// For buttons that take each other's place (Solution, then Next puzzle): the second tap of
/// a double tap that lands on the button that has just replaced the one tapped is dropped.
/// Goes on their container as `on:click:capture`. Buttons are told apart by their text (the
/// element itself is often reused), or by `data-tap` where the text changes on one button.
pub fn double_tap_guard() -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    use wasm_bindgen::JsCast;
    const WITHIN_MS: f64 = 400.0;
    const WITHIN_PX: f64 = 20.0;
    // The button last clicked, where and when.
    let last = StoredValue::new(None::<(String, f64, f64, f64)>);
    move |ev| {
        let Some(button) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|e| e.closest("button").ok().flatten())
        else {
            return;
        };
        let name = button
            .get_attribute("data-tap")
            .or_else(|| button.text_content())
            .unwrap_or_default();
        let (x, y, now) = (
            ev.client_x() as f64,
            ev.client_y() as f64,
            js_sys::Date::now(),
        );
        let replaced = last
            .try_with_value(|l| {
                l.as_ref().is_some_and(|(before, lx, ly, at)| {
                    *before != name && now - at < WITHIN_MS && (x - lx).hypot(y - ly) < WITHIN_PX
                })
            })
            .unwrap_or(false);
        if replaced {
            ev.stop_propagation();
            ev.prevent_default();
        } else {
            last.try_set_value(Some((name, x, y, now)));
        }
    }
}

/// Moves focus to the next (or previous) piece in the promotion picker, whose only
/// children are the pieces.
fn step_pick(ev: &leptos::ev::KeyboardEvent, forward: bool) {
    use wasm_bindgen::JsCast;
    let Some(dialog) = ev
        .current_target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
    else {
        return;
    };
    let active = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.active_element())
        .filter(|a| a.parent_element().is_some_and(|p| p == dialog));
    let next = match (active, forward) {
        (Some(a), true) => a
            .next_element_sibling()
            .or_else(|| dialog.first_element_child()),
        (Some(a), false) => a
            .previous_element_sibling()
            .or_else(|| dialog.last_element_child()),
        (None, _) => dialog.first_element_child(),
    };
    if let Some(b) = next.and_then(|p| p.dyn_into::<web_sys::HtmlElement>().ok()) {
        let _ = b.focus();
    }
}

/// "white knight" for a sprite id like "wn".
fn piece_name(id: &str) -> String {
    let mut c = id.chars();
    let colour = if c.next() == Some('w') {
        "white"
    } else {
        "black"
    };
    let role = match c.next().map(|r| r.to_ascii_lowercase()) {
        Some('k') => "king",
        Some('q') => "queen",
        Some('r') => "rook",
        Some('b') => "bishop",
        Some('n') => "knight",
        _ => "pawn",
    };
    format!("{colour} {role}")
}

fn square_name(sq: u8) -> String {
    format!("{}{}", (b'a' + sq % 8) as char, sq / 8 + 1)
}

/// A board you can play on by tapping (piece, then square), dragging, or the keyboard
/// (arrow keys move a cursor, Enter or Space taps its square, Escape lets go).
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
    use leptos::ev::{KeyboardEvent, PointerEvent};
    use wasm_bindgen::JsCast;
    // (square picked up, start x, start y, deselect on release if not dragged)
    let press = StoredValue::new(None::<(u8, f64, f64, bool)>);
    // A touch on a square without a grabbable piece: (square, start x, start y).
    let tap = StoredValue::new(None::<(u8, f64, f64)>);
    // The current touch grabbed a piece, so it must not scroll the page.
    let grabbing = StoredValue::new(false);
    // The board's rectangle, measured once per press.
    let rect = StoredValue::new((0.0, 0.0, 0.0));
    // The dragged piece's sprite id and first position; then it's moved on the element directly.
    let ghost = RwSignal::new(None::<(String, String)>);
    let ghost_el = NodeRef::<leptos::html::Div>::new();
    // Where the pointer is now, and whether the next frame will put the piece there.
    let pointer = StoredValue::new((0.0, 0.0));
    let frame_due = StoredValue::new(false);
    let cursor = RwSignal::new(None::<u8>);
    // Space is down on the board: a button focused before it's let go would be clicked by
    // its release, so the promotion picker takes focus only then.
    let space_held = StoredValue::new(false);
    let first_pick = NodeRef::<leptos::html::Button>::new();
    let said = RwSignal::new(String::new());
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
    // Moved once per frame, not on every pointer event: a fast mouse sends a thousand a second.
    let place_ghost = move || {
        let (Some((x, y)), Some(rect)) = (pointer.try_get_value(), rect.try_get_value()) else {
            return;
        };
        frame_due.set_value(false);
        if let Some(el) = ghost_el.get_untracked() {
            let _ = el.set_attribute("style", &ghost_style(rect, x, y));
        }
    };

    let down = move |ev: PointerEvent| {
        if !ev.is_primary() || ev.button() > 0 {
            return;
        }
        let Some(el) = board_el(&ev) else { return };
        let (x, y) = (ev.client_x() as f64, ev.client_y() as f64);
        rect.set_value(rect_of(&el));
        let Some(sq) = square_from(rect.get_value(), x, y, flipped.get_untracked()) else {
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
        // As a press anywhere else would do; the browser doesn't once it's prevented.
        if let Some(s) = crate::util::window().get_selection().ok().flatten() {
            let _ = s.remove_all_ranges();
        }
        let _ = el.set_pointer_capture(ev.pointer_id());
        let was_selected = selected.get_untracked() == Some(sq);
        if !was_selected {
            on_square.run(sq);
        }
        press.set_value((selected.get_untracked() == Some(sq)).then_some((sq, x, y, was_selected)));
    };
    let moved = move |ev: PointerEvent| {
        // A second finger never takes over the first one's drag.
        if !ev.is_primary() {
            return;
        }
        let Some((from, sx, sy, _)) = press.get_value() else {
            return;
        };
        let (x, y) = (ev.client_x() as f64, ev.client_y() as f64);
        if lifted.get_untracked().is_none() {
            if (x - sx).hypot(y - sy) < 6.0 {
                return;
            }
            lifted.set(Some(from));
            // The page may have moved since the press (a message above the board).
            if let Some(el) = board_el(&ev) {
                rect.set_value(rect_of(&el));
            }
            if let Some(id) = piece_at.run(from) {
                ghost.set(Some((id, ghost_style(rect.get_value(), x, y))));
            }
            return;
        }
        pointer.set_value((x, y));
        if !frame_due.get_value() {
            frame_due.set_value(true);
            request_animation_frame(place_ghost);
        }
    };
    let up = move |ev: PointerEvent| {
        if !ev.is_primary() {
            return;
        }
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
        ghost.set(None);
        if let Some(el) = board_el(&ev) {
            rect.set_value(rect_of(&el));
        }
        let to = square_from(
            rect.get_value(),
            ev.client_x() as f64,
            ev.client_y() as f64,
            flipped.get_untracked(),
        );
        match to {
            Some(to) if dragged && to != from => on_square.run(to),
            // Dropped off the board: the piece goes back.
            None if dragged => selected.set(None),
            _ if !dragged && deselect => on_square.run(from),
            _ => {}
        }
        // Cleared after the board has redrawn, so `on_square` can tell a drag from a tap
        // and the dropped piece isn't slid in again from where it started.
        if dragged {
            request_animation_frame(move || {
                lifted.try_set(None);
            });
        }
    };
    let let_go = move || {
        grabbing.set_value(false);
        tap.set_value(None);
        press.set_value(None);
        lifted.set(None);
        ghost.set(None);
    };
    let cancel = move |ev: PointerEvent| {
        if ev.is_primary() {
            let_go();
        }
    };
    // Escape puts a dragged piece back. On the window: a press doesn't focus the board.
    let esc = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" && lifted.try_get_untracked().flatten().is_some() {
            ev.prevent_default();
            let_go();
            selected.set(None);
        }
    });
    on_cleanup(move || esc.remove());

    // Keyboard play: a cursor square, moved with the arrow keys.
    let describe = move |sq: u8| {
        let what = piece_at
            .run(sq)
            .map_or_else(|| "empty".to_string(), |id| piece_name(&id));
        let held = if selected.get_untracked() == Some(sq) {
            ", picked up"
        } else {
            ""
        };
        said.set(format!("{}, {what}{held}", square_name(sq)));
    };
    let start_square = move || {
        selected
            .get_untracked()
            .unwrap_or(if side.get_untracked() == Color::White {
                12
            } else {
                52
            })
    };
    let key = move |ev: KeyboardEvent| {
        if ev.alt_key() || ev.ctrl_key() || ev.meta_key() {
            return;
        }
        let sq = cursor.get_untracked().unwrap_or_else(start_square);
        let (file, rank) = ((sq % 8) as i8, (sq / 8) as i8);
        let flip = if flipped.get_untracked() { -1 } else { 1 };
        let step = |df: i8, dr: i8| {
            let (f, r) = (file + df * flip, rank + dr * flip);
            ((0..8).contains(&f) && (0..8).contains(&r)).then(|| (r * 8 + f) as u8)
        };
        let next = match ev.key().as_str() {
            "ArrowUp" => step(0, 1),
            "ArrowDown" => step(0, -1),
            "ArrowLeft" => step(-1, 0),
            "ArrowRight" => step(1, 0),
            "Enter" | " " => {
                ev.prevent_default();
                space_held.set_value(ev.key() == " ");
                cursor.set(Some(sq));
                on_square.run(sq);
                describe(sq);
                return;
            }
            "Escape" if selected.get_untracked().is_some() => {
                ev.prevent_default();
                selected.set(None);
                describe(sq);
                return;
            }
            _ => return,
        };
        ev.prevent_default();
        let sq = next.unwrap_or(sq);
        cursor.set(Some(sq));
        describe(sq);
    };
    let ask_key = PROMO.with(Clone::clone);
    let key_up = move |ev: KeyboardEvent| {
        if ev.key() == " " && space_held.get_value() {
            space_held.set_value(false);
            if ask_key.with_untracked(Option::is_some) {
                if let Some(b) = first_pick.get_untracked() {
                    let _ = b.focus();
                }
            }
        }
    };
    let focused = move |_| {
        if cursor.get_untracked().is_none() {
            cursor.set(Some(start_square()));
        }
    };
    let cursor_style = move || {
        cursor.get().map(|sq| {
            let (c, r) = screen_cell(sq, flipped.get());
            format!("left:{}%;top:{}%", f64::from(c) * 12.5, f64::from(r) * 12.5)
        })
    };

    // Promotion picker: a column of pieces from the promotion square toward the middle.
    let ask = PROMO.with(Clone::clone);
    let hit = NodeRef::<leptos::html::Div>::new();
    let ask_open = ask.clone();
    Effect::new(move |_| {
        if ask_open.get().is_some() && !space_held.get_value() {
            request_animation_frame(move || {
                if let Some(b) = first_pick.try_get_untracked().flatten() {
                    let _ = b.focus();
                }
            });
        }
    });
    let close = move |pick: Option<Role>| {
        let had_focus = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.active_element())
            .is_some_and(|a| a.closest(".promo").ok().flatten().is_some());
        selected.set(None);
        close_promotion(pick);
        if had_focus {
            if let Some(h) = hit.get_untracked() {
                let _ = h.focus();
            }
        }
    };
    on_cleanup(|| close_promotion(None));
    let picker = move || {
        ask.get().map(|(to, colour)| {
            let (c, r) = screen_cell(to, flipped.get_untracked());
            let down = r == 0;
            let w = if colour == Color::White { 'w' } else { 'b' };
            let roles = [
                (Role::Queen, 'q', "Queen"),
                (Role::Rook, 'r', "Rook"),
                (Role::Bishop, 'b', "Bishop"),
                (Role::Knight, 'n', "Knight"),
            ];
            view! {
                // Closes on the click, not the press: gone any sooner, the rest of the tap
                // would press whatever is under it (Skip, Resign).
                <div class="promo-veil" on:click=move |_| close(None)></div>
                <div class="promo" role="dialog" aria-label="Promote to"
                    on:keydown=move |ev: KeyboardEvent| match ev.key().as_str() {
                        "Escape" => { ev.prevent_default(); close(None) }
                        // Arrow keys step through the pieces, wrapping round.
                        k @ ("ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight") => {
                            ev.prevent_default();
                            let fwd = matches!(k, "ArrowDown" | "ArrowRight") == down;
                            step_pick(&ev, fwd);
                        }
                        _ => {}
                    }>
                    {roles.into_iter().enumerate().map(|(i, (role, ch, name))| {
                        let row = if down { r as usize + i } else { (r as usize).saturating_sub(i) };
                        let style = format!("left:{}%;top:{}%", f64::from(c) * 12.5, row as f64 * 12.5);
                        let node = if i == 0 { first_pick } else { NodeRef::new() };
                        view! {
                            <button type="button" class="promo-pick" style=style aria-label=name node_ref=node
                                on:click=move |_| close(Some(role))>
                                <svg viewBox="0 0 40 40" aria-hidden="true" inner_html=format!(r##"<use href="#{w}{ch}"/>"##)></svg>
                            </button>
                        }
                    }).collect_view()}
                </div>
            }
        })
    };

    // Touch events follow the pointer events: cancelling the touch that grabbed a
    // piece stops the page from scrolling under the drag, and cancelling its end stops the
    // browser's follow-up click. Needs a non-passive listener,
    // removed again (and its closure freed) when the board goes away.
    let listener = StoredValue::new_local(None::<TouchGuard>);
    Effect::new(move |_| {
        let Some(el) = hit.get() else { return };
        let f = wasm_bindgen::closure::Closure::<dyn Fn(web_sys::TouchEvent)>::new(
            move |ev: web_sys::TouchEvent| {
                // At the end of a touch, no mouse events or click follow: they would land on
                // whatever the tap just opened, like the promotion picker, and choose for you.
                let stop = ev.type_() == "touchend" || grabbing.try_get_value().unwrap_or(false);
                if stop && ev.cancelable() {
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

    let face = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        if let Some(f) = face.get() {
            html.with(|h| super::patch::redraw(&f, h));
        }
    });

    view! {
        <div class="play-board">
            // Input goes to a layer that is never redrawn: a touch whose target is replaced
            // mid-gesture loses its later touch events, so it could not stop the scroll.
            <div class="board pz-board">
                <div class="board-face" node_ref=face></div>
                <div class="board-hit" node_ref=hit tabindex="0" role="application"
                    aria-label="Board: arrow keys move, Enter picks up or drops a piece"
                    on:pointerdown=down on:pointermove=moved on:pointerup=up on:pointercancel=cancel
                    on:keydown=key on:keyup=key_up on:focus=focused
                    on:blur=move |_| space_held.set_value(false)></div>
                <div class="board-cursor" aria-hidden="true" style=cursor_style></div>
                {picker}
            </div>
            <span class="visually-hidden" aria-live="polite">{move || said.get()}</span>
            {move || ghost.get().map(|(id, style)| view! {
                <div class="drag-ghost" node_ref=ghost_el style=style>
                    <svg viewBox="0 0 40 40" inner_html=format!(r##"<use href="#{id}"/>"##)></svg>
                </div>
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
    const EVENTS: [&'static str; 3] = ["touchstart", "touchmove", "touchend"];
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
