//! "Retry your mistakes": positions where a player went wrong come back as puzzles, right
//! after a review or later from "Your mistakes". Any move the engine rates as good as a
//! "Good" move counts.
use super::{by_keyboard, focus_soon};
use crate::services::engine;
use crate::ui::board::{board_svg, choose_move, piece_id_at, targets, BoardState, PlayBoard};
use crate::ui::icons::Ico;
use crate::ui::sound;
use leptos::prelude::*;
use review_core::pgn::{move_squares, Game};
use review_core::retry::{good_enough, rating, worth_a_second_look};
use review_core::review::{uci_to_move, PosEval, Review};
use review_core::score::Score;
use shakmaty::{san::San, Chess, Color, Move, Position};
use std::sync::Arc;

/// Depth for judging a move tried again: quick, and deep enough to tell good from bad.
const CHECK_DEPTH: u32 = 14;
const CHECK_MS: u32 = 2500;

/// One position to try again.
#[derive(Clone)]
pub struct Spot {
    /// Before the mistake, the player to move.
    pub pos: Chess,
    /// The move that led here, for the highlight.
    pub last: Option<(u8, u8)>,
    /// The move played in the game.
    pub played: Move,
    pub played_san: String,
    /// The engine's best move and the position's evaluation, when known.
    pub best: Option<Move>,
    pub score: Option<Score>,
    /// The player's rating, when known: a try is judged as the review graded the game.
    pub rating: Option<u32>,
    /// "mistake", "blunder"...
    pub grade: String,
    /// "23." or "23...".
    pub move_no: String,
    /// "You", "White" or "Black".
    pub who: &'static str,
    /// Where it's from (shown above the board), e.g. "vs magnus, 12 Dec".
    pub from: Option<String>,
}

/// The spots for the given plies of a reviewed game.
pub fn game_spots(
    game: &Game,
    evals: &[Option<PosEval>],
    review: &Review,
    plies: &[usize],
    own: bool,
) -> Vec<Spot> {
    plies
        .iter()
        .map(|&p| {
            let pos = game.positions[p - 1].clone();
            let e = evals.get(p - 1).and_then(|e| e.as_ref());
            let best = e
                .and_then(|e| e.best.as_deref())
                .and_then(|u| uci_to_move(&pos, u));
            Spot {
                last: (p >= 2).then(|| move_squares(&game.moves[p - 2].mv)),
                played: game.moves[p - 1].mv,
                played_san: game.moves[p - 1].san.clone(),
                best,
                score: e.map(|e| e.score),
                rating: rating(game, pos.turn()),
                grade: review
                    .moves
                    .get(p - 1)
                    .and_then(|m| m.as_ref())
                    .map(|m| m.class.name().to_lowercase())
                    .unwrap_or_default(),
                move_no: format!(
                    "{}{}",
                    pos.fullmoves(),
                    if pos.turn() == Color::White {
                        "."
                    } else {
                        "..."
                    }
                ),
                who: match (own, pos.turn() == Color::White) {
                    (true, _) => "You",
                    (false, true) => "White",
                    (false, false) => "Black",
                },
                from: None,
                pos,
            }
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum St {
    YourMove,
    /// The engine didn't answer: the same position, still waiting for a move.
    Failed,
    Checking,
    /// Found it: the engine's own move (true) or another good one.
    Right(bool),
    /// Still loses this much winning chance (percentage points).
    Wrong(f64),
    /// The same move as in the game.
    Same,
    Shown,
    /// Every position done.
    Finished,
}

impl St {
    /// Waiting for a move on the board.
    fn waiting(self) -> bool {
        matches!(self, St::YourMove | St::Failed)
    }
}

#[component]
pub fn RetryMistakes(
    spots: Vec<Spot>,
    #[prop(into)] title: String,
    /// Label of the button that closes it.
    back: &'static str,
    /// The line under the toolbar.
    note: &'static str,
    /// Each position's first try: (index, found).
    #[prop(optional, into)]
    on_result: Option<Callback<(usize, bool)>>,
    /// Offer to go through them all again at the end.
    #[prop(default = true)]
    again_at_end: bool,
    #[prop(into)] on_close: Callback<()>,
) -> impl IntoView {
    let total = spots.len();
    let spots = Arc::new(spots);
    let idx = RwSignal::new(0usize);
    let st = RwSignal::new(St::YourMove);
    // The move tried on the board, and the position after it.
    let tried = RwSignal::new(None::<(Chess, Move)>);
    let selected = RwSignal::new(None::<u8>);
    let lifted = RwSignal::new(None::<u8>);
    // First try at each position: found (true) or not.
    let found = RwSignal::new(vec![None::<bool>; total]);
    // Keyboard and screen readers start at the heading; Escape closes (unless it is
    // putting down a picked-up piece first).
    let heading = NodeRef::<leptos::html::H1>::new();
    Effect::new(move |_| {
        if let Some(h) = heading.get() {
            let _ = h.focus();
        }
    });
    let esc = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" && !ev.default_prevented() && selected.get_untracked().is_none() {
            ev.prevent_default();
            on_close.run(());
        }
    });
    on_cleanup(move || esc.remove());
    let token = StoredValue::new(0u32);

    let spot = {
        let spots = spots.clone();
        move || spots[idx.get().min(total.saturating_sub(1))].clone()
    };
    let spot_now = {
        let spots = spots.clone();
        move || spots[idx.get_untracked().min(total.saturating_sub(1))].clone()
    };
    let record = move |ok: bool| {
        let i = idx.get_untracked();
        let mut first = false;
        found.update(|f| {
            if let Some(slot) = f.get_mut(i) {
                first = slot.is_none();
                slot.get_or_insert(ok);
            }
        });
        if first {
            if let Some(cb) = on_result {
                cb.run((i, ok));
            }
        }
    };

    // Judges a move tried at the position on screen.
    let play_tried = {
        let spot_now = spot_now.clone();
        move |m: Move| {
            let sp = spot_now();
            let pos = sp.pos.clone();
            sound::play_move(&pos, &m);
            let after = pos.clone().play(m).expect("legal move");
            tried.set(Some((after.clone(), m)));
            // Without an evaluation there is nothing to judge against.
            let Some(best_score) = sp.score else {
                tried.set(None);
                return;
            };
            if sp.best == Some(m) {
                st.set(St::Right(true));
                record(true);
                sound::play("solved");
                return;
            }
            if m == sp.played {
                st.set(St::Same);
                record(false);
                sound::play("wrong");
                return;
            }
            st.set(St::Checking);
            token.update_value(|t| *t += 1);
            let t = token.get_value();
            let mover = pos.turn();
            leptos::task::spawn_local(async move {
                let check = |p: Chess| async move {
                    engine::analyze_position(&p, CHECK_DEPTH, CHECK_MS)
                        .await
                        .map(|e| e.score)
                };
                let mut best_score = best_score;
                let mut r = check(after).await;
                // Not good enough against the review's (often deeper) evaluation: compare it
                // with the engine's own move searched just as deep, before calling it wrong.
                if let (Ok(s), Some(best)) = (&r, sp.best) {
                    if token.try_get_value() == Some(t)
                        && !good_enough(best_score, *s, mover, sp.rating)
                        && worth_a_second_look(best_score, *s, mover, sp.rating)
                    {
                        let mut p = pos.clone();
                        p.play_unchecked(best);
                        match check(p).await {
                            Ok(b) if good_enough(b, *s, mover, sp.rating) => best_score = b,
                            Ok(_) => {}
                            Err(e) => r = Err(e),
                        }
                    }
                }
                if token.try_get_value() != Some(t) {
                    return;
                }
                match r {
                    Ok(s) if good_enough(best_score, s, mover, sp.rating) => {
                        st.set(St::Right(false));
                        record(true);
                        sound::play("solved");
                    }
                    Ok(s) => {
                        let loss = review_core::retry::loss(best_score, s, mover);
                        st.set(St::Wrong(loss));
                        record(false);
                        sound::play("wrong");
                    }
                    // The engine failed: let them try again rather than call it wrong.
                    Err(_) => {
                        tried.set(None);
                        st.set(St::Failed);
                    }
                }
            });
        }
    };
    // A promotion asks which piece first (the pick comes later: only played if the
    // same position is still waiting for a move).
    let try_move = {
        let spot_now = spot_now.clone();
        move |from: u8, to: u8| {
            let pos = spot_now().pos;
            let i = idx.get_untracked();
            let play_tried = play_tried.clone();
            let played = choose_move(&pos, from, to, move |m| {
                if idx.try_get_untracked() == Some(i)
                    && st.try_get_untracked().is_some_and(St::waiting)
                {
                    let _ = selected.try_set(None);
                    play_tried(m);
                }
            });
            if played {
                selected.set(None);
            }
        }
    };

    let on_square = {
        let spot_now = spot_now.clone();
        move |sq: u8| {
            if !st.get_untracked().waiting() {
                return;
            }
            let pos = spot_now().pos;
            let own = |s: u8| {
                pos.board()
                    .piece_at(shakmaty::Square::new(s as u32))
                    .is_some_and(|p| p.color == pos.turn())
            };
            match selected.get_untracked() {
                Some(from) if from == sq => selected.set(None),
                Some(_) if own(sq) => selected.set(Some(sq)),
                Some(from) => try_move(from, sq),
                None if own(sq) => selected.set(Some(sq)),
                None => {}
            }
        }
    };

    let again = move || {
        token.update_value(|t| *t += 1);
        tried.set(None);
        selected.set(None);
        st.set(St::YourMove);
    };
    let show = move || {
        token.update_value(|t| *t += 1);
        record(false);
        tried.set(None);
        st.set(St::Shown);
    };
    let next = move || {
        token.update_value(|t| *t += 1);
        tried.set(None);
        selected.set(None);
        if idx.get_untracked() + 1 >= total {
            st.set(St::Finished);
        } else {
            idx.update(|i| *i += 1);
            st.set(St::YourMove);
        }
    };
    let restart = move || {
        found.set(vec![None; total]);
        idx.set(0);
        again();
    };

    // Each button gives way to what comes next: from the keyboard, focus goes on to it (the
    // board when there's a move to find).
    let refocus = move |ev: &leptos::ev::MouseEvent| {
        if by_keyboard(ev) {
            focus_soon(match st.get_untracked() {
                St::Finished => ".retry-done",
                St::Shown => ".retry .pz-next",
                _ => ".retry .board-hit",
            });
        }
    };

    let board = {
        let spot = spot.clone();
        move || {
            let sp = spot();
            let (pos, last) = match tried.get() {
                Some((after, m)) => (after, Some(move_squares(&m))),
                None => (sp.pos.clone(), sp.last),
            };
            let s = st.get();
            let verdict = match (
                s,
                tried.with(|t| t.as_ref().map(|(_, m)| move_squares(m).1)),
            ) {
                (St::Right(_), Some(to)) => Some((to, true)),
                (St::Wrong(_) | St::Same, Some(to)) => Some((to, false)),
                _ => None,
            };
            let arrow = (s == St::Shown)
                .then(|| sp.best.map(|m| move_squares(&m)))
                .flatten();
            let sel = selected.get();
            let tg = sel.map(|f| targets(&pos, f)).unwrap_or_default();
            board_svg(&BoardState {
                pos: &pos,
                flipped: sp.pos.turn() == Color::Black,
                last,
                badge: None,
                arrow,
                slide: false,
                selected: sel,
                targets: &tg,
                verdict,
                lifted: lifted.get(),
                hint: None,
                premove: None,
            })
        }
    };
    let piece_at = {
        let spot_now = spot_now.clone();
        move |sq: u8| piece_id_at(&spot_now().pos, sq)
    };
    let side = {
        let spot = spot.clone();
        move || spot().pos.turn()
    };
    let flipped = {
        let side = side.clone();
        Signal::derive(move || side() == Color::Black)
    };

    let bubble = {
        let spot = spot.clone();
        move || {
            let sp = spot();
            let best_san = sp
                .best
                .map(|m| San::from_move(&sp.pos, m).to_string())
                .unwrap_or_default();
            let move_no = sp.move_no.clone();
            let (title, text, cls) = match st.get() {
                St::YourMove => (
                    "Find a better move".to_string(),
                    format!(
                        "{} played {move_no} {}, a {}.",
                        sp.who, sp.played_san, sp.grade
                    ),
                    "",
                ),
                St::Failed => (
                    "The engine didn\u{2019}t answer".into(),
                    "Your move wasn\u{2019}t checked. Try it again.".into(),
                    "",
                ),
                St::Checking => ("Checking your move\u{2026}".into(), String::new(), ""),
                St::Right(true) => (
                    "Best move".into(),
                    format!("{best_san} is the engine\u{2019}s top choice."),
                    "good",
                ),
                St::Right(false) if best_san.is_empty() => {
                    ("Good move".into(), "It keeps the position.".into(), "good")
                }
                St::Right(false) => (
                    "Good move".into(),
                    format!(
                        "It keeps the position. The engine\u{2019}s top choice was {best_san}."
                    ),
                    "good",
                ),
                St::Wrong(loss) => (
                    "Not quite".into(),
                    format!("That still lowers your winning chances by about {loss:.0}%."),
                    "bad",
                ),
                St::Same => (
                    "That\u{2019}s the game move".into(),
                    "Look for something else.".into(),
                    "bad",
                ),
                St::Shown => ("Best move".into(), format!("{move_no} {best_san}"), "hint"),
                St::Finished => (String::new(), String::new(), ""),
            };
            let ico = match cls {
                "good" => view! { <span class="pz-ico good" inner_html=crate::ui::icons::ui("check")></span> }.into_any(),
                "bad" => view! { <span class="pz-ico bad" inner_html=crate::ui::icons::ui("cross")></span> }.into_any(),
                "hint" => view! { <span class="pz-ico hint" inner_html=crate::ui::icons::ui("bulb")></span> }.into_any(),
                _ => {
                    let k = if sp.pos.turn() == Color::White { "wk" } else { "bk" };
                    view! { <span class="pz-side" inner_html=crate::ui::icons::piece(k)></span> }.into_any()
                }
            };
            view! {
                <div class=format!("pz-bubble {cls}")>
                    {sp.from.clone().map(|f| view! { <div class="pz-from">{f}</div> })}
                    <div class="pz-bubble-title">{ico}{title}</div>
                    {(!text.is_empty()).then(|| view! { <div class="pz-bubble-text">{text}</div> })}
                </div>
            }
        }
    };

    let toolbar = move || {
        let last = idx.get() + 1 >= total;
        match st.get() {
            St::YourMove | St::Failed => view! {
                <button class="pz-tool" on:click=move |ev| { show(); refocus(&ev) }><span class="pz-tool-ico"><Ico name="eye"/></span>"Show best move"</button>
                <button class="pz-tool" on:click=move |ev| { record(false); next(); refocus(&ev) }><span class="pz-tool-ico"><Ico name="skip"/></span>"Skip"</button>
            }.into_any(),
            St::Checking => view! { <div class="spinner"></div> }.into_any(),
            St::Wrong(_) | St::Same => view! {
                <button class="pz-tool" on:click=move |ev| { show(); refocus(&ev) }><span class="pz-tool-ico"><Ico name="eye"/></span>"Show best move"</button>
                <button class="btn pz-retry" on:click=move |ev| { again(); refocus(&ev) }><Ico name="restart"/>"Try again"</button>
            }.into_any(),
            _ => view! {
                <button class="btn primary pz-next" on:click=move |ev| { next(); refocus(&ev) }>{if last { "See results" } else { "Next mistake" }}</button>
            }.into_any(),
        }
    };

    let progress = move || format!("{} of {total}", (idx.get() + 1).min(total));

    view! {
        <section class="retry">
            <div class="retry-head">
                <button class="btn ghost" on:click=move |_| on_close.run(())><Ico name="back"/>{back}</button>
                <h1 node_ref=heading tabindex="-1">{title}</h1>
                <span class="muted small" data-retry-step=move || idx.get()>{progress}</span>
            </div>
            {move || if st.get() == St::Finished {
                let f = found.get();
                let n = f.iter().filter(|x| **x == Some(true)).count();
                view! {
                    <div class="retry-done card" tabindex="-1">
                        <p class="retry-score">{format!("{n} of {total}")}</p>
                        <p class="muted">{if n == total {
                            "Found a better move every time, first try."
                        } else if total == 1 {
                            "found on the first try. It\u{2019}s worth another look."
                        } else if n == 0 {
                            "found on the first try. They\u{2019}re worth another look."
                        } else if n + 1 == total {
                            "found on the first try. The other is worth another look."
                        } else {
                            "found on the first try. The others are worth another look."
                        }}</p>
                        <div class="row">
                            {again_at_end.then(|| view! { <button class="btn" on:click=move |ev| { restart(); refocus(&ev) }><Ico name="restart"/>"Again"</button> })}
                            <button class="btn primary" on:click=move |_| on_close.run(())>{back}</button>
                        </div>
                    </div>
                }.into_any()
            } else {
                let (board, bubble, piece_at, on_square, side) =
                    (board.clone(), bubble.clone(), piece_at.clone(), on_square.clone(), side.clone());
                view! {
                    <div class="pz-layout">
                        <div class="pz-main">
                            <div class="pz-live" aria-live="polite" aria-atomic="true">{bubble}</div>
                            <PlayBoard html=Signal::derive(board) flipped=flipped selected=selected lifted=lifted piece_at=piece_at on_square=on_square side=Signal::derive(side)/>
                        </div>
                        <div class="panel pz-panel">
                            <div class="pz-toolbar">{toolbar}</div>
                            <p class="muted small">{note}</p>
                        </div>
                    </div>
                }.into_any()
            }}
        </section>
    }
}
