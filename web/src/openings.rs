//! Openings trainer: browse every named line of the book (Lichess `chess-openings`, CC0),
//! step through it, or practise it against the board.
use crate::app::{go, Route};
use crate::board::{board_svg, square_at, targets, BoardState};
use crate::review_view::{ICON_FIRST, ICON_FLIP, ICON_LAST, ICON_NEXT, ICON_PREV};
use crate::sound;
use leptos::prelude::*;
use review_core::book::{lines, Line};
use review_core::pgn::move_squares;
use review_core::puzzle::move_between;
use shakmaty::{Chess, Color, Move, Position};
use std::time::Duration;
use wasm_bindgen::JsCast;

/// Rows rendered at a time in a flat list.
const PAGE: usize = 60;
/// Pause before the trainer plays the other side's move.
const REPLY_MS: u64 = 450;

/// "1. e4 c5 2. Nf3" from SAN moves.
fn numbered(moves: &[String]) -> String {
    moves
        .iter()
        .enumerate()
        .map(|(i, m)| {
            if i % 2 == 0 {
                format!("{}. {m}", i / 2 + 1)
            } else {
                m.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Index of every line, grouped by family in book order.
fn families() -> Vec<(&'static str, Vec<usize>)> {
    let mut out: Vec<(&'static str, Vec<usize>)> = Vec::new();
    for (i, l) in lines().iter().enumerate() {
        match out.iter_mut().find(|(f, _)| *f == l.family()) {
            Some((_, v)) => v.push(i),
            None => out.push((l.family(), vec![i])),
        }
    }
    out.sort_by_key(|(f, v)| (std::cmp::Reverse(v.len()), *f));
    out
}

fn line_row(i: usize) -> impl IntoView {
    let l = &lines()[i];
    let preview =
        numbered(&l.moves[..l.moves.len().min(10)]) + if l.moves.len() > 10 { " …" } else { "" };
    view! {
        <button class="op-row" on:click=move |_| go(Route::Opening(i))>
            <span class="op-name">
                <b>{l.family().to_string()}</b>
                {l.variation().map(|v| format!(": {v}"))}
            </span>
            <span class="op-moves">{preview}</span>
            <span class="op-eco">{l.eco.clone()}</span>
        </button>
    }
}

#[component]
pub fn Openings() -> impl IntoView {
    let query = RwSignal::new(String::new());
    let gambits = RwSignal::new(false);
    let family = RwSignal::new(None::<&'static str>);
    let visible = RwSignal::new(PAGE);
    let fams = families();
    let total = lines().len();
    let gambit_count = lines().iter().filter(|l| l.is_gambit()).count();
    Effect::new(move |_| {
        query.track();
        gambits.track();
        family.track();
        visible.set(PAGE);
    });

    let body = move || {
        let q = query.get().trim().to_lowercase();
        let g = gambits.get();
        if q.is_empty() && !g && family.get().is_none() {
            // Family cards.
            return view! {
                <div class="op-grid">
                    {fams.iter().map(|(f, idx)| {
                        let f = *f;
                        // The family's main line: its shortest.
                        let main = idx.iter().map(|&i| &lines()[i]).min_by_key(|l| l.moves.len()).unwrap();
                        let n = idx.len();
                        view! {
                            <button class="op-card" on:click=move |_| family.set(Some(f))>
                                <span class="op-card-name">{f}</span>
                                <span class="op-moves">{numbered(&main.moves[..main.moves.len().min(6)])}</span>
                                <span class="muted small">{format!("{n} line{}", if n == 1 { "" } else { "s" })}</span>
                            </button>
                        }
                    }).collect_view()}
                </div>
            }
            .into_any();
        }
        let fam = family.get();
        let mut hits: Vec<usize> = lines()
            .iter()
            .enumerate()
            .filter(|(_, l)| fam.is_none_or(|f| l.family() == f))
            .filter(|(_, l)| !g || l.is_gambit())
            .filter(|(_, l)| {
                q.is_empty()
                    || l.name.to_lowercase().contains(&q)
                    || l.eco.to_lowercase() == q
                    || numbered(&l.moves).to_lowercase().starts_with(&q)
            })
            .map(|(i, _)| i)
            .collect();
        // Main lines before deep sidelines.
        hits.sort_by_key(|&i| lines()[i].moves.len());
        let limit = visible.get();
        let more = hits.len().saturating_sub(limit);
        view! {
            <div class="muted small count">{format!("{} line{}", hits.len(), if hits.len() == 1 { "" } else { "s" })}</div>
            {if hits.is_empty() {
                view! { <div class="empty"><p>"No openings match. Try another name, an ECO code like B90, or moves like “1. e4 c5”."</p></div> }.into_any()
            } else {
                view! { <div class="list">{hits.iter().take(limit).map(|&i| line_row(i)).collect_view()}</div> }.into_any()
            }}
            {(more > 0).then(|| view! {
                <button class="btn more" on:click=move |_| visible.update(|v| *v += PAGE)>{format!("Show {} more", more.min(PAGE))}</button>
            })}
        }
        .into_any()
    };

    view! {
        <section class="openings">
            <div class="pz-head">
                <h1>"Openings"</h1>
                <div class="muted small">{format!("{total} lines · {gambit_count} gambits")}</div>
            </div>
            <div class="search">
                <span class="search-icon" aria-hidden="true">"⌕"</span>
                <input type="search" placeholder="Search: Sicilian, King's Gambit, B90, 1. e4 e5 2. f4…" aria-label="Search openings"
                    prop:value=move || query.get() on:input=move |ev| query.set(event_target_value(&ev))/>
            </div>
            <div class="toolbar">
                <div class="chips">
                    <button class="chip" class:active=move || !gambits.get() on:click=move |_| gambits.set(false)>"All openings"</button>
                    <button class="chip" class:active=move || gambits.get() on:click=move |_| gambits.set(true)>"Gambits"</button>
                </div>
                {move || family.get().map(|f| view! {
                    <button class="btn ghost" on:click=move |_| family.set(None)>{format!("← All families · {f}")}</button>
                })}
            </div>
            {body}
        </section>
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Watch,
    Practice,
    /// Playing on from the end of the line against Stockfish.
    Play,
}

/// Stockfish strengths offered (UCI_Elo; 1320 is its floor).
const ELOS: [u32; 5] = [1350, 1600, 1900, 2200, 2500];

fn turn_at(ply: usize) -> Color {
    if ply.is_multiple_of(2) {
        Color::White
    } else {
        Color::Black
    }
}

#[component]
pub fn Opening(index: usize) -> impl IntoView {
    let Some(line) = lines().get(index) else {
        return view! {
            <div class="empty"><p>"That opening doesn\u{2019}t exist."</p>
            <button class="btn primary" on:click=move |_| go(Route::Openings)>"All openings"</button></div>
        }
        .into_any();
    };
    // The book line, extended by any moves played against Stockfish.
    let (ps, ms) = line.play();
    let positions = RwSignal::new(ps);
    let moves: RwSignal<Vec<Move>> = RwSignal::new(ms);
    let sans = RwSignal::new(line.moves.clone());
    let n = line.moves.len();
    let len = move || moves.with(Vec::len);
    let ply = RwSignal::new(n);
    let mode = RwSignal::new(Mode::Watch);
    let side = RwSignal::new(line.side());
    let flipped = RwSignal::new(line.side() == Color::Black);
    let selected = RwSignal::new(None::<u8>);
    let fresh = RwSignal::new(false);
    let note = RwSignal::new(None::<String>);
    let elo = RwSignal::new(
        crate::util::store_get("bot_elo")
            .and_then(|v| v.parse().ok())
            .filter(|e| ELOS.contains(e))
            .unwrap_or(1600u32),
    );
    let token = RwSignal::new(0u32);

    // Sound for the move that just landed when stepping forward or back.
    Effect::new(move |prev: Option<usize>| {
        let p = ply.get();
        if prev.is_some_and(|q| q != p) && p > 0 {
            positions.with_untracked(|ps| {
                moves.with_untracked(|ms| sound::play_move(&ps[p - 1], &ms[p - 1]))
            });
        }
        p
    });

    let goto = move |p: usize| {
        let p = p.min(len());
        fresh.set(p == ply.get_untracked() + 1);
        ply.set(p);
    };
    let step = move |d: isize| goto(ply.get_untracked().saturating_add_signed(d));

    // Back to just the book line.
    let reset_line = move || {
        token.update(|t| *t += 1);
        positions.update(|v| v.truncate(n + 1));
        moves.update(|v| v.truncate(n));
        sans.update(|v| v.truncate(n));
        selected.set(None);
        note.set(None);
        fresh.set(false);
    };

    // Practice: play the other side's moves until it's the player's turn.
    let auto = move || {
        fn reply(
            ply: RwSignal<usize>,
            fresh: RwSignal<bool>,
            side: RwSignal<Color>,
            token: RwSignal<u32>,
            note: RwSignal<Option<String>>,
            n: usize,
        ) {
            let t = token.get_untracked();
            let p = ply.get_untracked();
            if p >= n {
                note.set(Some("You know this line!".into()));
                set_timeout(|| sound::play("solved"), Duration::from_millis(180));
                return;
            }
            if turn_at(p) == side.get_untracked() {
                return;
            }
            set_timeout(
                move || {
                    if token.try_get_untracked() == Some(t) {
                        fresh.set(true);
                        ply.set(p + 1);
                        reply(ply, fresh, side, token, note, n);
                    }
                },
                Duration::from_millis(REPLY_MS),
            );
        }
        reply(ply, fresh, side, token, note, n);
    };

    let start_practice = move || {
        reset_line();
        mode.set(Mode::Practice);
        flipped.set(side.get_untracked() == Color::Black);
        ply.set(0);
        auto();
    };
    let watch = move || {
        reset_line();
        mode.set(Mode::Watch);
        ply.set(n);
    };

    // Add a move to the end of the game shown.
    let push = move |m: Move| {
        let Some(pos) = positions.with_untracked(|ps| ps.last().cloned()) else {
            return;
        };
        let san = shakmaty::san::San::from_move(&pos, m).to_string();
        let Ok(next) = pos.play(m) else { return };
        positions.update(|v| v.push(next));
        moves.update(|v| v.push(m));
        sans.update(|v| v.push(san));
        fresh.set(true);
        ply.set(len());
    };

    // Ends the game if it's over; true when it is.
    let check_over = move || -> bool {
        let Some(pos) = positions.with_untracked(|ps| ps.last().cloned()) else {
            return true;
        };
        let msg = if pos.is_checkmate() {
            if pos.turn() == side.get_untracked() {
                "Checkmate. Stockfish wins."
            } else {
                "Checkmate. You win!"
            }
        } else if pos.is_stalemate() {
            "Stalemate. It\u{2019}s a draw."
        } else if pos.is_insufficient_material() {
            "Draw: not enough material to mate."
        } else {
            return false;
        };
        note.set(Some(msg.into()));
        if msg.ends_with("win!") {
            set_timeout(|| sound::play("solved"), Duration::from_millis(180));
        }
        true
    };

    let engine_turn = move || {
        let t = token.get_untracked();
        let Some(pos) = positions.with_untracked(|ps| ps.last().cloned()) else {
            return;
        };
        let fen =
            shakmaty::fen::Fen::from_position(&pos, shakmaty::EnPassantMode::Legal).to_string();
        let strength = elo.get_untracked();
        note.set(None);
        leptos::task::spawn_local(async move {
            let res = crate::engine::play(&fen, strength).await;
            if token.try_get_untracked() != Some(t) {
                return;
            }
            match res
                .ok()
                .and_then(|u| review_core::review::uci_to_move(&pos, &u))
            {
                Some(m) => {
                    push(m);
                    check_over();
                }
                None => note.set(Some("Stockfish couldn\u{2019}t move. Try again.".into())),
            }
        });
    };

    let start_play = move || {
        reset_line();
        crate::util::store_set("bot_elo", &elo.get_untracked().to_string());
        mode.set(Mode::Play);
        flipped.set(side.get_untracked() == Color::Black);
        ply.set(n);
        if turn_at(n) != side.get_untracked() {
            engine_turn();
        }
    };

    let on_square = move |sq: u8| {
        let m = mode.get_untracked();
        if m == Mode::Watch {
            return;
        }
        let p = ply.get_untracked();
        let turn = turn_at(p);
        let playing = m == Mode::Play;
        // Only on the latest position, on the player's turn, while the game is on.
        if turn != side.get_untracked()
            || (m == Mode::Practice && p >= n)
            || (playing && (p != len() || note.get_untracked().is_some()))
        {
            return;
        }
        let pos = positions.with_untracked(|ps| ps[p].clone());
        let own = pos
            .board()
            .piece_at(shakmaty::Square::new(sq as u32))
            .is_some_and(|pc| pc.color == turn);
        match selected.get_untracked() {
            Some(f) if f == sq => selected.set(None),
            Some(_) if own => selected.set(Some(sq)),
            Some(from) => {
                let expected = (!playing).then(|| moves.with_untracked(|ms| ms[p]));
                let Some(mv) = move_between(&pos, from, sq, expected.as_ref()) else {
                    return;
                };
                selected.set(None);
                if playing {
                    push(mv);
                    if !check_over() {
                        engine_turn();
                    }
                } else if Some(mv) == expected {
                    note.set(None);
                    fresh.set(true);
                    ply.set(p + 1);
                    auto();
                } else {
                    note.set(Some("Not the book move. Try again.".into()));
                    sound::play("wrong");
                }
            }
            None if own => selected.set(Some(sq)),
            None => {}
        }
    };

    let hint = move || {
        let p = ply.get_untracked();
        if mode.get_untracked() == Mode::Practice && p < n {
            selected.set(Some(move_squares(&moves.with_untracked(|ms| ms[p])).0));
        }
    };

    let board_html = move || {
        let p = ply.get();
        positions.with(|ps| {
            let pos: &Chess = &ps[p];
            let sel = selected.get();
            let tg = sel.map(|f| targets(pos, f)).unwrap_or_default();
            board_svg(&BoardState {
                pos,
                flipped: flipped.get(),
                last: (p > 0).then(|| moves.with(|ms| move_squares(&ms[p - 1]))),
                badge: None,
                arrow: None,
                slide: fresh.get(),
                selected: sel,
                targets: &tg,
            })
        })
    };

    let locked = move || mode.get() == Mode::Practice;
    let kb = window_event_listener(leptos::ev::keydown, move |ev| {
        let typing = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|t| matches!(t.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"));
        if typing
            || ev.ctrl_key()
            || ev.meta_key()
            || ev.alt_key()
            || mode.get_untracked() == Mode::Practice
        {
            return;
        }
        match ev.key().as_str() {
            "ArrowLeft" => step(-1),
            "ArrowRight" => step(1),
            "ArrowUp" | "Home" => goto(0),
            "ArrowDown" | "End" => goto(len()),
            "f" | "F" => flipped.update(|f| *f = !*f),
            _ => return,
        }
        ev.prevent_default();
    });
    on_cleanup(move || kb.remove());

    let move_list = move || {
        sans.with(|sans| {
            (0..sans.len().div_ceil(2))
                .map(|r| {
                    let cell = |i: usize| {
                        sans.get(i).cloned().map(|s| {
                            view! {
                                <button class="mv" class:current=move || ply.get() == i + 1 class:offbook={i >= n}
                                    disabled=locked
                                    on:click=move |_| goto(i + 1)><span class="san">{s}</span></button>
                            }
                        })
                    };
                    view! { <div class="mrow"><span class="mno">{format!("{}.", r + 1)}</span>{cell(2 * r)}{cell(2 * r + 1)}</div> }
                })
                .collect_view()
        })
    };

    // Longer lines that continue this one (next steps in the tree).
    let next_lines: Vec<usize> = lines()
        .iter()
        .enumerate()
        .filter(|(_, l)| l.moves.len() > n && l.moves.starts_with(&line.moves))
        .map(|(i, _)| i)
        .take(12)
        .collect();
    // The line this one grows out of.
    let parent = lines()
        .iter()
        .enumerate()
        .filter(|(_, l)| l.moves.len() < n && line.moves.starts_with(&l.moves))
        .max_by_key(|(_, l)| l.moves.len())
        .map(|(i, _)| i);

    let side_label = move || {
        if side.get() == Color::White {
            "White"
        } else {
            "Black"
        }
    };
    let Line { eco, name, .. } = line.clone();
    let elo_picker = move || {
        view! {
            <select class="select" aria-label="Stockfish strength" on:change=move |ev| {
                if let Ok(e) = event_target_value(&ev).parse() { elo.set(e) }
            }>
                {ELOS.iter().map(|&e| view! { <option value=e.to_string() selected=move || elo.get() == e>{format!("~{e} Elo")}</option> }).collect_view()}
            </select>
        }
    };

    view! {
        <section class="opening-page">
            <div class="review-head">
                <button class="btn ghost" on:click=move |_| go(Route::Openings)>"← Openings"</button>
                <div class="review-title">
                    <h2>{name}</h2>
                    <div class="muted small">{format!("{eco} · {n} moves · {}", numbered(&line.moves))}</div>
                </div>
            </div>
            <div class="pz-layout">
                <div class="board-col">
                    <div class="board pz-board" inner_html=board_html on:click=move |ev| {
                        if let Some(sq) = square_at(&ev, flipped.get_untracked()) { on_square(sq) }
                    }></div>
                    <div class="controls op-controls">
                        <button class="btn icon" aria-label="Start" disabled=locked on:click=move |_| goto(0) inner_html=ICON_FIRST></button>
                        <button class="btn icon" aria-label="Previous move" disabled=locked on:click=move |_| step(-1) inner_html=ICON_PREV></button>
                        <button class="btn icon" aria-label="Next move" disabled=locked on:click=move |_| step(1) inner_html=ICON_NEXT></button>
                        <button class="btn icon" aria-label="Latest move" disabled=locked on:click=move |_| goto(len()) inner_html=ICON_LAST></button>
                        <button class="btn icon" aria-label="Flip board" on:click=move |_| flipped.update(|f| *f = !*f) inner_html=ICON_FLIP></button>
                    </div>
                </div>
                <div class="panel pz-panel">
                    <div class="comment pz-msg"
                        class:wrong=move || note.with(|m| m.as_deref().is_some_and(|m| m.starts_with("Not") || m.contains("Stockfish wins")))
                        class:ok=move || note.with(|m| m.as_deref().is_some_and(|m| m.starts_with("You know") || m.ends_with("win!")))>
                        <span class="c-text">{move || match (mode.get(), note.get()) {
                            (_, Some(m)) => m,
                            (Mode::Watch, None) => "Step through the moves, practise the line, or play on from it against Stockfish.".to_string(),
                            (Mode::Practice, None) => {
                                if turn_at(ply.get()) == side.get() { format!("Your move as {}. Play the book move.", side_label()) } else { "…".to_string() }
                            }
                            (Mode::Play, None) => {
                                if ply.get() != len() { "Viewing an earlier move. Go to the latest move to play.".to_string() }
                                else if turn_at(len()) == side.get() { format!("Your move as {}. Out of book: play your own moves.", side_label()) }
                                else { "Stockfish is thinking…".to_string() }
                            }
                        }}</span>
                    </div>
                    <div class="row pz-actions">
                        {move || match mode.get() {
                            Mode::Watch => view! {
                                <button class="btn primary" on:click=move |_| start_practice()>{move || format!("Practise as {}", side_label())}</button>
                                <button class="btn" on:click=move |_| side.update(|s| *s = !*s)>"Switch side"</button>
                            }.into_any(),
                            Mode::Practice => view! {
                                <button class="btn" on:click=move |_| hint()>"Hint"</button>
                                <button class="btn" on:click=move |_| start_practice()>"Restart"</button>
                                <button class="btn" on:click=move |_| watch()>"Done"</button>
                            }.into_any(),
                            Mode::Play => view! {
                                <button class="btn" on:click=move |_| watch()>"Back to the line"</button>
                            }.into_any(),
                        }}
                    </div>
                    <div class="row pz-actions op-play">
                        {elo_picker}
                        <button class="btn" class:primary=move || { mode.get() == Mode::Practice && ply.get() >= n }
                            on:click=move |_| start_play()>{move || if mode.get() == Mode::Play { "New game".to_string() } else { format!("Play on vs Stockfish as {}", side_label()) }}</button>
                    </div>
                    <div class="card movelist">{move_list}</div>
                    {parent.map(|i| view! {
                        <div class="op-related"><div class="muted small">"Grows out of"</div><div class="list">{line_row(i)}</div></div>
                    })}
                    {(!next_lines.is_empty()).then(|| view! {
                        <div class="op-related"><div class="muted small">"Continues into"</div><div class="list">{next_lines.iter().map(|&i| line_row(i)).collect_view()}</div></div>
                    })}
                </div>
            </div>
        </section>
    }
    .into_any()
}
