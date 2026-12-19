//! "Retry your mistakes": after a review, the positions where a player went wrong come back
//! as puzzles. Any move the engine rates as good as a "Good" move counts.
use crate::services::engine;
use crate::ui::board::{board_svg, piece_id_at, targets, BoardState, PlayBoard};
use crate::ui::icons::Ico;
use crate::ui::sound;
use leptos::prelude::*;
use review_core::pgn::{move_squares, Game};
use review_core::puzzle::move_between;
use review_core::retry::good_enough;
use review_core::review::{uci_to_move, PosEval, Review};
use shakmaty::{san::San, Chess, Color, Move, Position};
use std::sync::Arc;

/// Depth for judging a move tried again: quick, and deep enough to tell good from bad.
const CHECK_DEPTH: u32 = 14;
const CHECK_MS: u32 = 2500;

#[derive(Clone, Copy, PartialEq)]
enum St {
    YourMove,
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

#[component]
pub(super) fn RetryMistakes(
    game: Arc<Game>,
    evals: Vec<Option<PosEval>>,
    review: Review,
    /// Plies of the moves to retry (see `review_core::retry::mistakes`).
    plies: Vec<usize>,
    /// The player's own game ("You played"); otherwise the side is named.
    own: bool,
    #[prop(into)] on_close: Callback<()>,
) -> impl IntoView {
    let total = plies.len();
    let plies = Arc::new(plies);
    let evals = Arc::new(evals);
    let review = Arc::new(review);
    let idx = RwSignal::new(0usize);
    let st = RwSignal::new(St::YourMove);
    // The move tried on the board, and the position after it.
    let tried = RwSignal::new(None::<(Chess, Move)>);
    let selected = RwSignal::new(None::<u8>);
    let lifted = RwSignal::new(None::<u8>);
    // First try at each position: found (true) or not.
    let found = RwSignal::new(vec![None::<bool>; total]);
    let token = StoredValue::new(0u32);

    let ply = {
        let plies = plies.clone();
        move || plies.get(idx.get()).copied().unwrap_or(1)
    };
    let start_pos = {
        let game = game.clone();
        let ply = ply.clone();
        move || game.positions[ply() - 1].clone()
    };
    let best = {
        let (evals, ply, start_pos) = (evals.clone(), ply.clone(), start_pos.clone());
        move || -> Option<(Move, shakmaty::san::San, review_core::score::Score)> {
            let e = evals.get(ply() - 1)?.as_ref()?;
            let pos = start_pos();
            let m = uci_to_move(&pos, e.best.as_deref()?)?;
            Some((m, San::from_move(&pos, m), e.score))
        }
    };
    let record = move |ok: bool| {
        found.update(|f| {
            if let Some(slot) = f.get_mut(idx.get_untracked()) {
                slot.get_or_insert(ok);
            }
        });
    };

    let try_move = {
        let (game, start_pos, best, ply, evals) = (
            game.clone(),
            start_pos.clone(),
            best.clone(),
            ply.clone(),
            evals.clone(),
        );
        move |from: u8, to: u8| {
            let pos = start_pos();
            let Some(m) = move_between(&pos, from, to, None) else {
                return;
            };
            selected.set(None);
            sound::play_move(&pos, &m);
            let after = pos.clone().play(m).expect("legal move");
            tried.set(Some((after.clone(), m)));
            // The position's evaluation (its best move may be missing: then every move is
            // checked with the engine).
            let Some(best_score) = evals
                .get(ply() - 1)
                .and_then(|e| e.as_ref())
                .map(|e| e.score)
            else {
                tried.set(None);
                return;
            };
            if best().is_some_and(|(b, _, _)| b == m) {
                st.set(St::Right(true));
                record(true);
                sound::play("solved");
                return;
            }
            if m == game.moves[ply() - 1].mv {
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
                let r = engine::analyze_position(&after, CHECK_DEPTH, CHECK_MS).await;
                if token.try_get_value() != Some(t) {
                    return;
                }
                match r {
                    Ok(e) if good_enough(best_score, e.score, mover) => {
                        st.set(St::Right(false));
                        record(true);
                        sound::play("solved");
                    }
                    Ok(e) => {
                        let loss = review_core::retry::loss(best_score, e.score, mover);
                        st.set(St::Wrong(loss));
                        record(false);
                        sound::play("wrong");
                    }
                    // The engine failed: let them try again rather than call it wrong.
                    Err(_) => {
                        tried.set(None);
                        st.set(St::YourMove);
                    }
                }
            });
        }
    };

    let on_square = {
        let start_pos = start_pos.clone();
        move |sq: u8| {
            if st.get_untracked() != St::YourMove {
                return;
            }
            let pos = start_pos();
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

    let board = {
        let (game, start_pos, best, ply) =
            (game.clone(), start_pos.clone(), best.clone(), ply.clone());
        move || {
            let p = ply();
            let pos0 = start_pos();
            let (pos, last) = match tried.get() {
                Some((after, m)) => (after, Some(move_squares(&m))),
                None => (
                    pos0.clone(),
                    (p >= 2).then(|| move_squares(&game.moves[p - 2].mv)),
                ),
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
                .then(|| best().map(|(m, _, _)| move_squares(&m)))
                .flatten();
            let sel = selected.get();
            let tg = sel.map(|f| targets(&pos, f)).unwrap_or_default();
            board_svg(&BoardState {
                pos: &pos,
                flipped: pos0.turn() == Color::Black,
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
        let start_pos = start_pos.clone();
        move |sq: u8| piece_id_at(&start_pos(), sq)
    };
    let side = {
        let start_pos = start_pos.clone();
        move || start_pos().turn()
    };
    let flipped = {
        let side = side.clone();
        Signal::derive(move || side() == Color::Black)
    };

    let bubble = {
        let (game, review, best, ply) = (game.clone(), review.clone(), best.clone(), ply.clone());
        move || {
            let p = ply();
            let played = &game.moves[p - 1];
            let grade = review
                .moves
                .get(p - 1)
                .and_then(|m| m.as_ref())
                .map(|m| m.class.name().to_lowercase())
                .unwrap_or_default();
            let move_no = format!("{}{}", p.div_ceil(2), if p % 2 == 1 { "." } else { "..." });
            let best_san = best().map(|(_, s, _)| s.to_string()).unwrap_or_default();
            let (title, text, cls) = match st.get() {
                St::YourMove => (
                    "Find a better move".to_string(),
                    format!(
                        "{} played {move_no} {}, a {grade}.",
                        match (own, p % 2 == 1) {
                            (true, _) => "You",
                            (false, true) => "White",
                            (false, false) => "Black",
                        },
                        played.san
                    ),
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
                    format!("That still gives away about {loss:.0}% winning chances."),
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
                    let k = if p % 2 == 1 { "wk" } else { "bk" };
                    view! { <span class="pz-side" inner_html=crate::ui::icons::piece(k)></span> }.into_any()
                }
            };
            view! {
                <div class=format!("pz-bubble {cls}")>
                    <div class="pz-bubble-title">{ico}{title}</div>
                    {(!text.is_empty()).then(|| view! { <div class="pz-bubble-text">{text}</div> })}
                </div>
            }
        }
    };

    let toolbar = move || {
        let last = idx.get() + 1 >= total;
        match st.get() {
            St::YourMove => view! {
                <button class="pz-tool" on:click=move |_| show()><span class="pz-tool-ico"><Ico name="eye"/></span>"Show best move"</button>
                <button class="pz-tool" on:click=move |_| { record(false); next() }><span class="pz-tool-ico"><Ico name="skip"/></span>"Skip"</button>
            }.into_any(),
            St::Checking => view! { <div class="spinner"></div> }.into_any(),
            St::Wrong(_) | St::Same => view! {
                <button class="pz-tool" on:click=move |_| show()><span class="pz-tool-ico"><Ico name="eye"/></span>"Show best move"</button>
                <button class="btn pz-retry" on:click=move |_| again()><Ico name="restart"/>"Try again"</button>
            }.into_any(),
            _ => view! {
                <button class="btn primary pz-next" on:click=move |_| next()>{if last { "See results" } else { "Next mistake" }}</button>
            }.into_any(),
        }
    };

    let progress = move || format!("{} of {total}", (idx.get() + 1).min(total));

    view! {
        <section class="retry">
            <div class="retry-head">
                <button class="btn ghost" on:click=move |_| on_close.run(())><Ico name="back"/>"Back to review"</button>
                <h2>{if own { "Retry your mistakes" } else { "Retry the mistakes" }}</h2>
                <span class="muted small" data-retry-step=move || idx.get()>{progress}</span>
            </div>
            {move || if st.get() == St::Finished {
                let f = found.get();
                let n = f.iter().filter(|x| **x == Some(true)).count();
                view! {
                    <div class="retry-done card">
                        <p class="retry-score">{format!("{n} of {total}")}</p>
                        <p class="muted">{if n == total {
                            "Found a better move every time, first try."
                        } else {
                            "found on the first try. The others are worth another look."
                        }}</p>
                        <div class="row">
                            <button class="btn" on:click=move |_| restart()><Ico name="restart"/>"Again"</button>
                            <button class="btn primary" on:click=move |_| on_close.run(())>"Back to review"</button>
                        </div>
                    </div>
                }.into_any()
            } else {
                let (board, bubble, piece_at, on_square, side) =
                    (board.clone(), bubble.clone(), piece_at.clone(), on_square.clone(), side.clone());
                view! {
                    <div class="pz-layout">
                        <div class="pz-main">
                            {bubble}
                            <PlayBoard html=Signal::derive(board) flipped=flipped selected=selected lifted=lifted piece_at=piece_at on_square=on_square side=Signal::derive(side)/>
                        </div>
                        <div class="panel pz-panel">
                            <div class="pz-toolbar">{toolbar}</div>
                            <p class="muted small">"Positions from this game where a move lost a lot. Any move the engine rates as good counts, not only its first choice."</p>
                        </div>
                    </div>
                }.into_any()
            }}
        </section>
    }
}
