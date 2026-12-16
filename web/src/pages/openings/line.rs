//! One opening line: watch it, practise it move by move, or play on against Stockfish.
use super::book::{blurb, learned, numbered, unique};
use super::rows::{line_row, other_orders};
use super::trainer::{depth_label, reply, tick, Mode};
use crate::app::{go, Route};
use crate::pages::review::{ICON_FIRST, ICON_FLIP, ICON_LAST, ICON_NEXT, ICON_PREV};
use crate::services::engine::{level_label, DEFAULT_LEVEL, LEVELS as ELOS};
use crate::ui::board::{board_svg, piece_id_at, targets, BoardState, PlayBoard};
use crate::ui::icons::Ico;
use crate::ui::sound;
use leptos::prelude::*;
use review_core::book::lines;
use review_core::pgn::{move_number as move_no, move_squares, turn_at};
use review_core::puzzle::move_between;
use shakmaty::{Chess, Color, Move, Position};
use std::time::Duration;
use wasm_bindgen::JsCast;

#[component]
pub fn Opening(index: usize, practice: bool) -> impl IntoView {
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
    let full = line.full_moves();
    let sans = RwSignal::new(full.iter().map(|m| m.to_string()).collect::<Vec<String>>());
    // Practice and watching cover the named moves plus the main-line continuation.
    let n = full.len();
    let named = line.moves.len();
    let from_engine = named + line.book().len();
    let line_gambit = line.is_gambit();
    let len = move || moves.with(Vec::len);
    // Arriving from "Other moves here" starts at the move that was picked.
    let start_ply = crate::util::session_get("op_ply")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&p| p <= n);
    crate::util::session_set("op_ply", "");
    let ply = RwSignal::new(start_ply.unwrap_or(n));
    let mode = RwSignal::new(Mode::Watch);
    // "Next line" keeps the colour being practised; otherwise the line's own side.
    let carried = practice
        .then(|| crate::util::session_get("op_side"))
        .flatten()
        .filter(|c| !c.is_empty())
        .map(|c| if c == "b" { Color::Black } else { Color::White });
    let start_side = carried.unwrap_or(line.side());
    let side = RwSignal::new(start_side);
    let flipped = RwSignal::new(start_side == Color::Black);
    let selected = RwSignal::new(None::<u8>);
    let lifted = RwSignal::new(None::<u8>);
    // Last ply drawn: a piece slides only on the first draw after a one-move step.
    let drawn = StoredValue::new(usize::MAX);
    let note = RwSignal::new(None::<String>);
    let elo = RwSignal::new(
        crate::util::store_get("bot_elo")
            .and_then(|v| v.parse().ok())
            .filter(|e| ELOS.contains(e))
            .unwrap_or(DEFAULT_LEVEL),
    );
    let token = RwSignal::new(0u32);
    let mistakes = RwSignal::new(0u32);
    // A hint counts like a mistake (once per move), as it does in lessons: a line done with
    // hints isn't known yet.
    let hinted = StoredValue::new(None::<usize>);
    // Where the current practice run started; only a run from move 1 marks the line learned.
    let from = RwSignal::new(0usize);
    let is_learned = RwSignal::new(learned().contains(&index));
    let autoplay = RwSignal::new(false);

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
        autoplay.set(false);
    };

    // Practice: play the other side's moves until it's the player's turn.
    let auto = move || {
        reply(ply, side, token, note, n, mistakes, is_learned, index, from);
    };

    let practice_from = move |p0: usize| {
        reset_line();
        mistakes.set(0);
        hinted.set_value(None);
        from.set(p0);
        mode.set(Mode::Practice);
        flipped.set(side.get_untracked() == Color::Black);
        ply.set(p0);
        auto();
    };
    let start_practice = move || practice_from(0);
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
            let res = crate::services::engine::play(&fen, strength).await;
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
                    ply.set(p + 1);
                    auto();
                } else {
                    mistakes.update(|m| *m += 1);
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
            if hinted.get_value() != Some(p) {
                hinted.set_value(Some(p));
                mistakes.update(|m| *m += 1);
            }
            selected.set(Some(move_squares(&moves.with_untracked(|ms| ms[p])).0));
        }
    };

    let board_html = move || {
        let p = ply.get();
        let slide = drawn.get_value().wrapping_add(1) == p;
        drawn.set_value(p);
        positions.with(|ps| {
            let pos: &Chess = &ps[p];
            let sel = selected.get();
            let tg = sel.map(|f| targets(pos, f)).unwrap_or_default();
            board_svg(&BoardState {
                pos,
                flipped: flipped.get(),
                last: (p > 0).then(|| moves.with(|ms| move_squares(&ms[p - 1]))),
                badge: None,
                // Watching: show where the next book move goes.
                arrow: (mode.get() == Mode::Watch && p < len())
                    .then(|| moves.with(|ms| move_squares(&ms[p]))),
                slide,
                selected: sel,
                targets: &tg,
                verdict: None,
                lifted: lifted.get(),
                hint: None,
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
                                <button class="mv" class:current=move || ply.get() == i + 1 class:offbook={i >= n} class:cont={i >= named && i < from_engine} class:enginemv={i >= from_engine && i < n}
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
    let mut next_lines: Vec<usize> = lines()
        .iter()
        .enumerate()
        .filter(|(_, l)| l.moves.len() > named && l.moves.starts_with(&line.moves))
        .map(|(i, _)| i)
        .collect();
    // Direct continuations first.
    next_lines.sort_by_key(|&i| lines()[i].moves.len());
    next_lines.truncate(12);
    let next_practice = next_lines.first().copied();

    // Watch mode: play the line by itself, one move at a time.
    let play_through = move || {
        if autoplay.get_untracked() {
            autoplay.set(false);
            return;
        }
        if ply.get_untracked() >= len() {
            goto(0);
        }
        autoplay.set(true);
        tick(autoplay, ply, len());
    };
    if practice {
        start_practice();
    }
    // The line this one grows out of.
    let parent = lines()
        .iter()
        .enumerate()
        .filter(|(_, l)| l.moves.len() < named && line.moves.starts_with(&l.moves))
        .max_by_key(|(_, l)| l.moves.len())
        .map(|(i, _)| i);

    // Note on the move just played, while watching the book line.
    let watch_note = move || {
        let p = ply.get();
        if p == 0 || p > n {
            return None;
        }
        let (before, mv) = positions.with(|ps| moves.with(|ms| (ps[p - 1].clone(), ms[p - 1])));
        // The book's reply: the line's next move, or the main continuation past its end.
        let next = moves.with(|ms| ms.get(p).copied()).or_else(|| {
            let here: Vec<String> = sans.with(|s| s[..p].to_vec());
            let (san, _, _) = review_core::teach::alternatives(&here).into_iter().next()?;
            let after = positions.with(|ps| ps[p].clone());
            shakmaty::san::San::from_ascii(san.as_bytes())
                .ok()?
                .to_move(&after)
                .ok()
        });
        let note = review_core::teach::move_note(&before, &mv, next.as_ref(), line_gambit);
        let san = sans.with(|s| s[p - 1].clone());
        let num = move_no(p - 1);
        Some(format!("{num} {san}: {note}"))
    };
    let so_far = move || {
        let p = ply.get().min(n);
        if p == 0 {
            return None;
        }
        let here: Vec<String> = sans.with(|s| s[..p].to_vec());
        review_core::teach::named_so_far(&here).map(|l| l.name)
    };

    let side_label = move || {
        if side.get() == Color::White {
            "White"
        } else {
            "Black"
        }
    };
    // The opening's main move order goes by its plain name; other move orders keep their moves.
    let title = if unique().keep.binary_search(&index).is_ok() {
        line.name.to_string()
    } else {
        line.title()
    };
    let (eco, name) = (line.eco, line.name);
    let desc = blurb(name);
    let elo_picker = move || {
        view! {
            <select class="select" aria-label="Stockfish strength" on:change=move |ev| {
                if let Ok(e) = event_target_value(&ev).parse() { elo.set(e) }
            }>
                {ELOS.iter().map(|&e| view! { <option value=e.to_string() selected=move || elo.get() == e>{level_label(e)}</option> }).collect_view()}
            </select>
        }
    };

    view! {
        <section class="opening-page">
            <div class="review-head">
                <button class="btn ghost" on:click=move |_| go(Route::Openings)><Ico name="back"/>"Openings"</button>
                <div class="review-title">
                    <h2>{move || is_learned.get().then(|| view! { <span class="op-check" title="Learned"><Ico name="check"/></span> })}{title}</h2>
                    <div class="muted small">{format!("{eco} · {} · {}", numbered(&line.moves), depth_label(named, n - named))}</div>
                    {desc.map(|b| view! { <p class="op-desc">{b}</p> })}
                </div>
            </div>
            <div class="pz-layout">
                <div class="board-col">
                    <PlayBoard html=Signal::derive(board_html) flipped=flipped selected=selected lifted=lifted piece_at=move |sq: u8| positions.with_untracked(|ps| piece_id_at(&ps[ply.get_untracked()], sq)) on_square=on_square side=side/>
                    <div class="controls op-controls">
                        <button class="btn icon" aria-label="Start" disabled=locked on:click=move |_| goto(0) inner_html=ICON_FIRST></button>
                        <button class="btn icon" aria-label="Previous move" disabled=locked on:click=move |_| step(-1) inner_html=ICON_PREV></button>
                        <button class="btn icon" aria-label="Next move" disabled=locked on:click=move |_| step(1) inner_html=ICON_NEXT></button>
                        <button class="btn icon" aria-label="Latest move" disabled=locked on:click=move |_| goto(len()) inner_html=ICON_LAST></button>
                        <button class="btn icon" aria-label="Flip board" on:click=move |_| flipped.update(|f| *f = !*f) inner_html=ICON_FLIP></button>
                    </div>
                </div>
                <div class="panel pz-panel">
                    {move || (mode.get() != Mode::Play).then(|| so_far().map(|n| view! { <div class="op-now"><span class="muted">"You’re in "</span><b>{n}</b></div> })).flatten()}
                    <div class="comment pz-msg"
                        class:wrong=move || note.with(|m| m.as_deref().is_some_and(|m| m.starts_with("Not") || m.contains("Stockfish wins")))
                        class:ok=move || note.with(|m| m.as_deref().is_some_and(|m| m.starts_with("You know") || m.ends_with("win!")))>
                        <span class="c-text">{move || match (mode.get(), note.get()) {
                            (_, Some(m)) => m,
                            (Mode::Watch, None) => watch_note().unwrap_or_else(|| "Starting position. Press Play through, or step through the moves.".to_string()),
                            (Mode::Practice, None) => {
                                let p = ply.get();
                                let mine = (p..n).filter(|&i| turn_at(i) == side.get()).count();
                                let total = (from.get()..n).filter(|&i| turn_at(i) == side.get()).count();
                                if turn_at(p) == side.get() {
                                    format!("Move {} of {total}: play the book move as {}.", total - mine + 1, side_label())
                                } else { "…".to_string() }
                            }
                            (Mode::Play, None) => {
                                if ply.get() != len() { "Viewing an earlier move. Go to the latest move to play.".to_string() }
                                else if turn_at(len()) == side.get() { format!("Your move as {}. Out of book: play your own moves.", side_label()) }
                                else { "Stockfish is thinking…".to_string() }
                            }
                        }}</span>
                    </div>
                    {move || (mode.get() == Mode::Practice).then(watch_note).flatten().map(|t| view! { <div class="op-note">{t}</div> })}
                    <div class="row pz-actions">
                        {move || match mode.get() {
                            Mode::Watch => view! {
                                <button class="btn" on:click=move |_| play_through()>{move || if autoplay.get() { view! { <Ico name="pause"/>"Pause" }.into_any() } else { view! { <Ico name="play"/>"Play through" }.into_any() }}</button>
                                <button class="btn primary" on:click=move |_| go(Route::BookLesson(index, false))><Ico name="book"/>"Guided lesson"</button>
                                <button class="btn" on:click=move |_| start_practice()>{move || format!("Quick practice as {}", side_label())}</button>
                                <button class="btn" on:click=move |_| side.update(|s| *s = !*s)>"Switch side"</button>
                                {move || { let p = ply.get(); (p > 0 && p < n).then(|| view! {
                                    <button class="btn" on:click=move |_| practice_from(p)>{format!("Practise from move {}", p / 2 + 1)}</button>
                                }) }}
                            }.into_any(),
                            Mode::Practice if ply.get() >= n => view! {
                                <button class="btn" on:click=move |_| practice_from(from.get_untracked())>"Again"</button>
                                {match next_practice {
                                    Some(j) => view! { <button class="btn primary" on:click=move |_| {
                                        crate::util::session_set("op_side", if side.get_untracked() == Color::Black { "b" } else { "w" });
                                        go(Route::Opening(j, true))
                                    }>"Next line"<Ico name="next"/></button> }.into_any(),
                                    None => view! { <button class="btn" on:click=move |_| watch()>"Done"</button> }.into_any(),
                                }}
                            }.into_any(),
                            Mode::Practice => view! {
                                <button class="btn" on:click=move |_| hint()>"Hint"</button>
                                <button class="btn" on:click=move |_| practice_from(from.get_untracked())>"Restart"</button>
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
                    {(n > named).then(|| view! {
                        <div class="op-legend muted small">
                            <span><i class="lg named"></i>"Named line"</span>
                            {(from_engine > named).then(|| view! { <span><i class="lg cont"></i>"Main line from master games"</span> })}
                            {(n > from_engine).then(|| view! { <span><i class="lg enginemv"></i>"Stockfish"</span> })}
                        </div>
                    })}
                    {move || (mode.get() == Mode::Watch).then(|| {
                        let p = ply.get();
                        let here: Vec<String> = sans.with(|s| s[..p.min(s.len())].to_vec());
                        let alts = review_core::teach::alternatives(&here);
                        let this_next = sans.with(|s| s.get(p).cloned());
                        (!alts.is_empty()).then(|| view! {
                            <div class="op-related">
                                <div class="muted small">{if p == 0 { "First moves".to_string() } else { format!("Other moves here ({} in the book)", alts.len()) }}</div>
                                <div class="op-alts">
                                    {alts.into_iter().take(10).map(|(san, idx, count)| {
                                        let mine = this_next.as_deref() == Some(san);
                                        let l = &lines()[idx];
                                        let label = format!("{}{}", l.variation().unwrap_or(l.family()), l.detail.as_ref().map(|d| format!(" ({d})")).unwrap_or_default());
                                        let num = move_no(p);
                                        view! {
                                            <button class="op-alt" class:mine=mine title=l.title() on:click=move |_| {
                                                if mine { step(1); } else {
                                                    crate::util::session_set("op_ply", &(p + 1).to_string());
                                                    go(Route::Opening(idx, false));
                                                }
                                            }>
                                                <span class="op-alt-move">{num}" "{san}</span>
                                                <span class="op-alt-name">{label}</span>
                                                <span class="op-alt-n">{if mine { "this line".to_string() } else { format!("{count}") }}</span>
                                            </button>
                                        }
                                    }).collect_view()}
                                </div>
                            </div>
                        })
                    }).flatten()}
                    {other_orders(index)}
                    {parent.map(|i| view! {
                        <div class="op-related"><div class="muted small">"Grows out of"</div><div class="list">{line_row(i, learned().contains(&i))}</div></div>
                    })}
                </div>
            </div>
        </section>
    }
    .into_any()
}
