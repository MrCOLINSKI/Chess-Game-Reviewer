//! One opening line: watch it, practise it move by move, or play on against Stockfish.
use super::also_book;
use super::book::{blurb, home, learned_lines, numbered, unique};
use super::game::{elo_picker, next_lines, parent, Game};
use super::rows::{line_row, same_name};
use super::trainer::{depth_label, reply, tick, Mode};
use crate::app::{go, Route};
use crate::pages::review::{ICON_FIRST, ICON_FLIP, ICON_LAST, ICON_NEXT, ICON_PREV};
use crate::services::engine::{DEFAULT_LEVEL, LEVELS as ELOS};
use crate::ui::board::{board_svg, choose_move, piece_id_at, targets, BoardState, PlayBoard};
use crate::ui::icons::Ico;
use crate::ui::sound;
use leptos::prelude::*;
use review_core::book::lines;
use review_core::pgn::{move_number as move_no, move_squares, turn_at};
use review_core::puzzle::move_between;
use shakmaty::{Chess, Color, Move, Position};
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
    // Arriving from "Other moves here" starts at the move that was picked.
    let start_ply = crate::util::session_get("op_ply")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&p| p <= n);
    crate::util::session_set("op_ply", "");
    // Otherwise open on the first move, so the line reads from the start.
    let ply = RwSignal::new(start_ply.unwrap_or(n.min(1)));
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
    // A hint counts like a mistake, as it does in lessons: a line done with hints isn't known
    // yet. Each move counts once, however many tries it took.
    let slipped = StoredValue::new(None::<usize>);
    let slip = move |p: usize| {
        if slipped.get_value() != Some(p) {
            slipped.set_value(Some(p));
            mistakes.update(|m| *m += 1);
        }
    };
    // Where the current practice run started; only a run from move 1 marks the line learned.
    let from = RwSignal::new(0usize);
    let is_learned = RwSignal::new(learned_lines().contains(&index));
    let autoplay = RwSignal::new(false);
    let auto_run = RwSignal::new(0u32);
    let g = Game {
        positions,
        moves,
        sans,
        ply,
        side,
        token,
        note,
        elo,
    };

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

    let len = move || g.len();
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
        slipped.set_value(None);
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

    let push = move |m: Move| g.push(m);
    let check_over = move || g.check_over();
    let engine_turn = move || g.engine_turn();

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
            Some(from) if playing => {
                // Out of book against Stockfish: a promotion asks which piece.
                let played = choose_move(&pos, from, sq, move |mv| {
                    let still = mode.try_get_untracked() == Some(Mode::Play)
                        && moves.try_with_untracked(Vec::len) == Some(p)
                        && ply.try_get_untracked() == Some(p);
                    if still {
                        push(mv);
                        if !check_over() {
                            engine_turn();
                        }
                    }
                });
                if played {
                    selected.set(None);
                }
            }
            Some(from) => {
                // Practice: a promotion is the book's piece.
                let expected = moves.with_untracked(|ms| ms[p]);
                let Some(mv) = move_between(&pos, from, sq, Some(&expected)) else {
                    return;
                };
                selected.set(None);
                if mv == expected {
                    note.set(None);
                    ply.set(p + 1);
                    auto();
                } else if let Some(name) = review_core::teach::other_book_move(&pos, mv) {
                    // Right in another line: say so, and it isn't a mistake.
                    note.set(Some(also_book(name)));
                } else {
                    slip(p);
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
            slip(p);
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
                premove: None,
            })
        })
    };

    let locked = move || mode.get() == Mode::Practice;
    let kb = window_event_listener(leptos::ev::keydown, move |ev| {
        let typing = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|t| matches!(t.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"));
        // The board handles its own keys while it has focus.
        if typing
            || ev.default_prevented()
            || ev.ctrl_key()
            || ev.meta_key()
            || ev.alt_key()
            || mode.try_get_untracked().is_none_or(|m| m == Mode::Practice)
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
                            // Colour alone marks where a move comes from: say it too.
                            let aria = if i >= named && i < from_engine {
                                Some(format!("{s}, master games"))
                            } else if i >= from_engine && i < n {
                                Some(format!("{s}, Stockfish"))
                            } else {
                                None
                            };
                            view! {
                                <button class="mv" class:current=move || ply.get() == i + 1 class:offbook={i >= n} class:cont={i >= named && i < from_engine} class:enginemv={i >= from_engine && i < n}
                                    aria-current=move || (ply.get() == i + 1).then_some("step")
                                    aria-label=aria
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

    // Keep the current move visible inside the list (never scroll the page).
    let list_ref = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        ply.track();
        sans.track();
        request_animation_frame(move || {
            let Some(list) = list_ref.try_get_untracked().flatten() else {
                return;
            };
            let Some(cur) = list
                .query_selector(".mv.current")
                .ok()
                .flatten()
                .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
            else {
                list.set_scroll_top(0);
                return;
            };
            let (top, h) = (cur.offset_top(), cur.offset_height());
            let (view_top, view_h) = (list.scroll_top(), list.client_height());
            if top < view_top + 4 {
                list.set_scroll_top((top - 40).max(0));
            } else if top + h > view_top + view_h - 4 {
                list.set_scroll_top(top + h - view_h + 40);
            }
        });
    });

    let next_lines = next_lines(line);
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
        auto_run.update(|r| *r += 1);
        tick(autoplay, auto_run, ply, len());
    };
    if practice {
        start_practice();
    }
    let parent = parent(line);
    let watch_note = move || g.watch_note(n, named, line_gambit);
    let so_far = move || g.so_far(n);

    let side_label = move || {
        if side.get() == Color::White {
            "White"
        } else {
            "Black"
        }
    };
    // The shortest line with a name goes by just the name; the others keep their moves.
    let title = if unique().keep.binary_search(&index).is_ok() {
        line.name.to_string()
    } else {
        line.title()
    };
    let (eco, name) = (line.eco, line.name);
    let desc = blurb(name);
    let elo_picker = move || elo_picker(elo);
    // Back to the search results or the course the line was opened from, otherwise to the
    // line's family.
    let (back, back_label) = match crate::app::came_from() {
        Some(Route::Openings) => (Route::Openings, "Openings"),
        Some(Route::Course(c)) => (
            Route::Course(c),
            review_core::course::courses()
                .get(c)
                .map_or("Openings", |c| c.name.as_str()),
        ),
        _ => (Route::OpeningFamily(home(index).to_string()), home(index)),
    };

    view! {
        <section class="opening-page">
            <div class="review-head">
                <button class="btn ghost" on:click=move |_| crate::app::back_to(back.clone())><Ico name="back"/>{back_label}</button>
                <div class="review-title">
                    <h1>{move || is_learned.get().then(|| view! { <span class="op-check" title="Learned"><Ico name="check"/><span class="visually-hidden">"Learned: "</span></span> })}{title}</h1>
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
                    <div class="comment pz-msg" aria-live="polite"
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
                    {g.retry_button()}
                    {move || (mode.get() == Mode::Practice).then(watch_note).flatten().map(|t| view! { <div class="op-note">{t}</div> })}
                    <div class="row pz-actions">
                        {move || match mode.get() {
                            Mode::Watch => view! {
                                <button class="btn primary op-learn" on:click=move |_| go(Route::BookLesson(index, false))><Ico name="book"/>"Learn it step by step"</button>
                                <button class="btn" on:click=move |_| play_through()>{move || if autoplay.get() { view! { <Ico name="pause"/>"Pause" }.into_any() } else { view! { <Ico name="play"/>"Play through" }.into_any() }}</button>
                                <button class="btn" on:click=move |_| { let p = ply.get_untracked(); if p > 1 && p < n { practice_from(p) } else { start_practice() } }>{move || { let p = ply.get(); if p > 1 && p < n { format!("Practise from move {}", p / 2 + 1) } else { "Practise from memory".to_string() } }}</button>
                                <div class="op-side"><span class="muted small">"Your side"</span>
                                    <span class="site-pick" role="group" aria-label="Your side">
                                        {[(Color::White, "White"), (Color::Black, "Black")].into_iter().map(|(c, l)| view! {
                                            <button type="button" class="site-opt" class:active=move || side.get() == c aria-pressed=move || (side.get() == c).to_string() on:click=move |_| side.set(c)>{l}</button>
                                        }).collect_view()}
                                    </span>
                                </div>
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
                                {move || (len() > n).then(|| view! {
                                    <button class="btn primary op-review" on:click=move |_| g.review(name)>"Review this game"</button>
                                })}
                            }.into_any(),
                        }}
                    </div>
                    <div class="row pz-actions op-play">
                        {elo_picker}
                        <button class="btn" class:primary=move || { mode.get() == Mode::Practice && ply.get() >= n }
                            on:click=move |_| start_play()>{move || if mode.get() == Mode::Play { "New game".to_string() } else { format!("Play it out as {}", side_label()) }}</button>
                    </div>
                    <div class="card movelist" node_ref=list_ref>{move_list}</div>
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
                    {same_name(index)}
                    {parent.map(|i| view! {
                        <div class="op-related"><div class="muted small">"Grows out of"</div><div class="list">{line_row(i, learned_lines().contains(&i))}</div></div>
                    })}
                </div>
            </div>
        </section>
    }
    .into_any()
}
