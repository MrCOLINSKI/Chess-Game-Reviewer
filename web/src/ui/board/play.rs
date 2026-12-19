//! The board you play on: tap or drag pieces, with touch handling that still lets the page scroll.
use leptos::prelude::*;
use shakmaty::Color;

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
        // Cleared after the drop, so `on_square` can tell a drag from a tap.
        lifted.set(None);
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
