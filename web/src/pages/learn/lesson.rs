//! The lesson view: step through a line with arrows, then play it from memory.
use super::courses::{plural, side_name};
use super::drill::{confetti, reply, stage_rank, turn_of, Ctx, Phase, Src};
use super::{chapter_key, due_picked, today};
use crate::app::{go, Route};
use crate::services::engine::{level_label, DEFAULT_LEVEL, LEVELS as ELOS};
use crate::ui::board::{board_svg, piece_id_at, targets, BoardState, PlayBoard};
use crate::ui::icons::Ico;
use crate::ui::sound;
use leptos::prelude::*;
use review_core::course::{courses, Chapter, Memory, MAX_LEVEL};
use review_core::pgn::{move_number as move_label, move_squares};
use review_core::puzzle::move_between;
use shakmaty::fen::Fen;
use shakmaty::{Chess, Color, EnPassantMode, Move, Position};
use std::time::Duration;

#[component]
pub fn Lesson(course: usize, chapter: usize, drill: bool) -> impl IntoView {
    let Some(c) = courses().get(course) else {
        return view! { <div class="empty"><p>"That course doesn\u{2019}t exist."</p></div> }
            .into_any();
    };
    let Some(ch) = c.chapters.get(chapter) else {
        return view! { <div class="empty"><p>"That line doesn\u{2019}t exist."</p></div> }
            .into_any();
    };
    crate::util::store_set("crs_last", &chapter_key(c, chapter));
    lesson(Src::Course(course, chapter), ch, drill)
}

/// A guided lesson for any opening of the book.
#[component]
pub fn BookLesson(index: usize, drill: bool) -> impl IntoView {
    match review_core::course::book_chapter(index) {
        Some(ch) => lesson(Src::Book(index), ch, drill),
        None => view! {
            <div class="empty"><p>"That opening doesn\u{2019}t exist."</p>
            <button class="btn primary" on:click=move |_| go(Route::Openings)>"All openings"</button></div>
        }
        .into_any(),
    }
}

pub(super) fn lesson(src: Src, ch: &'static Chapter, drill: bool) -> AnyView {
    let mode = crate::util::session_get("crs_review").unwrap_or_default();
    // Working through the due lines ("1"), or one line picked on the review page ("pick").
    let reviewing = matches!(src, Src::Course(..)) && mode == "1";
    let picked = matches!(src, Src::Course(..)) && mode == "pick";
    let n = ch.steps.len();
    let side = ch.side;
    let total_mine = ch.my_moves();

    let ply = RwSignal::new(0usize);
    let phase = RwSignal::new(if drill { Phase::Drill } else { Phase::Learn });
    let finished = RwSignal::new(Phase::Learn);
    let mistakes = RwSignal::new(0u32);
    let wrong_here = RwSignal::new(0u32);
    let combo = RwSignal::new(0u32);
    let hint = RwSignal::new(false);
    let verdict = RwSignal::new(None::<(u8, bool)>);
    let selected = RwSignal::new(None::<u8>);
    let lifted = RwSignal::new(None::<u8>);
    let token = RwSignal::new(0u32);
    let result = RwSignal::new(None::<Memory>);
    let streak_now = RwSignal::new(0u32);
    let flipped = RwSignal::new(side == Color::Black);
    let drawn = StoredValue::new(usize::MAX);
    // Playing on against Stockfish: positions from the end of the line, and the moves between.
    let game = RwSignal::new(Vec::<Chess>::new());
    let game_moves = RwSignal::new(Vec::<Move>::new());
    let thinking = RwSignal::new(false);
    let over = RwSignal::new(None::<(String, bool)>);
    let elo = RwSignal::new(
        crate::util::store_get("bot_elo")
            .and_then(|e| e.parse().ok())
            .filter(|e| ELOS.contains(e))
            .unwrap_or(DEFAULT_LEVEL),
    );
    let x = Ctx {
        ch,
        src,
        ply,
        phase,
        finished,
        token,
        mistakes,
        result,
        streak: streak_now,
    };

    let start = move |p: Phase| {
        token.update(|t| *t += 1);
        phase.set(p);
        mistakes.set(0);
        wrong_here.set(0);
        combo.set(0);
        hint.set(false);
        verdict.set(None);
        selected.set(None);
        result.set(None);
        drawn.set_value(usize::MAX);
        ply.set(0);
        reply(x);
    };
    start(phase.get_untracked());

    Effect::new(move |prev: Option<usize>| {
        let p = ply.get();
        if prev.is_some_and(|q| q + 1 == p) {
            sound::play_move(&ch.positions[p - 1], &ch.steps[p - 1].mv);
        }
        p
    });

    let my_turn = move || {
        let p = ply.get();
        matches!(phase.get(), Phase::Learn | Phase::Drill) && p < n && ch.turn(p) == side
    };

    // --- Playing on against Stockfish ---
    let game_pos = move || {
        game.with_untracked(|g| g.last().cloned())
            .unwrap_or_else(|| ch.positions[n].clone())
    };
    let check_over = move |pos: &Chess| -> bool {
        let msg = if pos.is_checkmate() {
            if pos.turn() == side {
                ("Checkmate. Stockfish wins.", false)
            } else {
                ("Checkmate. You win!", true)
            }
        } else if pos.is_stalemate() {
            ("Stalemate. It\u{2019}s a draw.", false)
        } else if pos.is_insufficient_material() {
            ("Draw: not enough material.", false)
        } else {
            return false;
        };
        over.set(Some((msg.0.to_string(), msg.1)));
        if msg.1 {
            set_timeout(|| sound::play("solved"), Duration::from_millis(180));
        }
        true
    };
    let push = move |mv: Move| {
        let pos = game_pos();
        let Ok(next) = pos.clone().play(mv) else {
            return;
        };
        sound::play_move(&pos, &mv);
        game.update(|g| g.push(next));
        game_moves.update(|m| m.push(mv));
    };
    let engine_turn = move || {
        let t = token.get_untracked();
        let pos = game_pos();
        let fen = Fen::from_position(&pos, EnPassantMode::Legal).to_string();
        let strength = elo.get_untracked();
        thinking.set(true);
        leptos::task::spawn_local(async move {
            let res = crate::services::engine::play(&fen, strength).await;
            if token.try_get_untracked() != Some(t) {
                return;
            }
            thinking.set(false);
            match res
                .ok()
                .and_then(|u| review_core::review::uci_to_move(&pos, &u))
            {
                Some(m) => {
                    push(m);
                    check_over(&game_pos());
                }
                None => over.set(Some((
                    "Stockfish couldn\u{2019}t move. Restart to try again.".into(),
                    false,
                ))),
            }
        });
    };
    let start_play = move || {
        token.update(|t| *t += 1);
        crate::util::store_set("bot_elo", &elo.get_untracked().to_string());
        ply.set(n);
        game.set(vec![ch.positions[n].clone()]);
        game_moves.set(Vec::new());
        selected.set(None);
        verdict.set(None);
        over.set(None);
        thinking.set(false);
        drawn.set_value(n);
        phase.set(Phase::Play);
        if !check_over(&ch.positions[n]) && turn_of(&ch.positions[n]) != side {
            engine_turn();
        }
    };
    let leave_play = move || {
        token.update(|t| *t += 1);
        thinking.set(false);
        selected.set(None);
        phase.set(Phase::Done);
    };

    let on_square = move |sq: u8| {
        let ph = phase.get_untracked();
        if ph == Phase::Play {
            let pos = game_pos();
            if thinking.get_untracked() || over.get_untracked().is_some() || turn_of(&pos) != side {
                return;
            }
            let own = shakmaty::Position::board(&pos)
                .piece_at(shakmaty::Square::new(sq as u32))
                .is_some_and(|pc| pc.color == side);
            match selected.get_untracked() {
                Some(f) if f == sq => selected.set(None),
                Some(_) if own => selected.set(Some(sq)),
                Some(from) => {
                    if let Some(mv) = move_between(&pos, from, sq, None) {
                        selected.set(None);
                        push(mv);
                        if !check_over(&game_pos()) {
                            engine_turn();
                        }
                    }
                }
                None if own => selected.set(Some(sq)),
                None => {}
            }
            return;
        }
        let p = ply.get_untracked();
        if ph == Phase::Done || p >= n || ch.turn(p) != side {
            return;
        }
        let mover = side;
        let pos = &ch.positions[p];
        let own = shakmaty::Position::board(pos)
            .piece_at(shakmaty::Square::new(sq as u32))
            .is_some_and(|pc| pc.color == mover);
        match selected.get_untracked() {
            Some(f) if f == sq => selected.set(None),
            Some(_) if own => selected.set(Some(sq)),
            Some(from) => {
                let expected = ch.steps[p].mv;
                let Some(mv) = move_between(pos, from, sq, Some(&expected)) else {
                    return;
                };
                selected.set(None);
                if mv == expected {
                    if ph == Phase::Drill
                        && wrong_here.get_untracked() == 0
                        && !hint.get_untracked()
                    {
                        combo.update(|c| *c += 1);
                    }
                    verdict.set(None);
                    hint.set(false);
                    wrong_here.set(0);
                    ply.set(p + 1);
                    reply(x);
                } else {
                    if ph == Phase::Drill
                        && wrong_here.get_untracked() == 0
                        && !hint.get_untracked()
                    {
                        mistakes.update(|m| *m += 1);
                    }
                    combo.set(0);
                    wrong_here.update(|w| *w += 1);
                    if wrong_here.get_untracked() >= 2 {
                        hint.set(true);
                    }
                    verdict.set(Some((sq, false)));
                    sound::play("wrong");
                }
            }
            None if own => selected.set(Some(sq)),
            None => {}
        }
    };

    let use_hint = move || {
        if my_turn() && !hint.get_untracked() {
            if phase.get_untracked() == Phase::Drill && wrong_here.get_untracked() == 0 {
                mistakes.update(|m| *m += 1);
            }
            combo.set(0);
            hint.set(true);
        }
    };

    let board = move || {
        let p = ply.get();
        let ph = phase.get();
        let sel = selected.get();
        let (pos, last, k) = if ph == Phase::Play {
            let pos = game
                .with(|g| g.last().cloned())
                .unwrap_or_else(|| ch.positions[n].clone());
            let ms = game_moves.get();
            let last = ms
                .last()
                .or(ch.steps.last().map(|s| &s.mv))
                .map(move_squares);
            (pos, last, n + ms.len())
        } else {
            // A wrong try isn't played, so the board would tint the previous move red: hide it then.
            (
                ch.positions[p].clone(),
                (p > 0 && verdict.get().is_none()).then(|| move_squares(&ch.steps[p - 1].mv)),
                p,
            )
        };
        let slide = drawn.get_value().wrapping_add(1) == k;
        drawn.set_value(k);
        let tg = sel.map(|f| targets(&pos, f)).unwrap_or_default();
        let show_arrow = (ph == Phase::Learn || (ph == Phase::Drill && hint.get()))
            && p < n
            && ch.turn(p) == side;
        board_svg(&BoardState {
            pos: &pos,
            flipped: flipped.get(),
            last,
            badge: None,
            arrow: show_arrow.then(|| move_squares(&ch.steps[p].mv)),
            slide,
            selected: sel,
            targets: &tg,
            verdict: verdict.get(),
            lifted: lifted.get(),
            hint: None,
        })
    };

    // The note for a move: the hand-written one, or a generated sentence.
    let note_for = move |i: usize| -> String {
        let s = &ch.steps[i];
        if !s.note.is_empty() {
            return s.note.clone();
        }
        let next = ch.steps.get(i + 1).map(|s| s.mv);
        review_core::teach::move_note(&ch.positions[i], &s.mv, next.as_ref(), false)
    };

    // (title, text, tone)
    let done_mine = move || {
        (0..ply.get().min(n))
            .filter(|&i| ch.turn(i) == side)
            .count()
    };

    let bubble = move || -> (String, String, &'static str) {
        let p = ply.get();
        let ph = phase.get();
        if ph == Phase::Play {
            if let Some((msg, won)) = over.get() {
                return (
                    msg,
                    "Restart to play the position again, or go back to the line.".into(),
                    if won { "good" } else { "bad" },
                );
            }
            if thinking.get() {
                return (
                    "Stockfish is thinking\u{2026}".into(),
                    format!("Level: {}.", level_label(elo.get())),
                    "",
                );
            }
            let k = game_moves.with(|m| m.len());
            let text = if k == 0 {
                format!("The book ends here. Play any move against Stockfish ({}) and see if you can use the position. Change the level below.", level_label(elo.get()))
            } else {
                format!(
                    "{} moves past the book. Level: {}.",
                    k,
                    level_label(elo.get())
                )
            };
            return ("Your move".into(), text, "learn");
        }
        if ph == Phase::Done {
            let st = streak_now.get();
            let streak_txt = if st > 1 {
                format!(" {st}-day streak.")
            } else {
                String::new()
            };
            return match (finished.get(), result.get()) {
                (Phase::Drill, Some(m)) if mistakes.get() == 0 => (
                    "Perfect, no mistakes!".into(),
                    if m.level >= MAX_LEVEL {
                        format!("Mastered. It\u{2019}ll come back for review in a few weeks.{streak_txt}")
                    } else {
                        let d = m.due.saturating_sub(today());
                        format!("Next review in {}.{streak_txt}", plural(d as usize, "day"))
                    },
                    "good",
                ),
                (Phase::Drill, _) => (
                    format!("Done, with {}", plural(mistakes.get() as usize, "mistake")),
                    format!("Play it again until it\u{2019}s clean. It\u{2019}ll also come back for review tomorrow.{streak_txt}"),
                    "bad",
                ),
                _ => (
                    "You played the whole line".into(),
                    format!("Now play it from memory as {}: no arrows this time.", side_name(side)),
                    "good",
                ),
            };
        }
        if p < n && ch.turn(p) == side {
            if verdict.get().is_some() {
                let t = if hint.get() {
                    "Not that one. Follow the arrow."
                } else {
                    "Not that one. Try again."
                };
                return (t.into(), String::new(), "bad");
            }
            if ph == Phase::Learn {
                return (
                    format!("Play {} {}", move_label(p), ch.steps[p].san),
                    note_for(p),
                    "learn",
                );
            }
            let last = (p > 0).then(|| {
                format!(
                    "{} {}: {}",
                    move_label(p - 1),
                    ch.steps[p - 1].san,
                    note_for(p - 1)
                )
            });
            let t = if hint.get() {
                "Follow the arrow"
            } else {
                "Your move"
            };
            return (
                t.into(),
                last.unwrap_or_else(|| "Play the first move of the line.".into()),
                "",
            );
        }
        let last = (p > 0).then(|| {
            format!(
                "{} {}: {}",
                move_label(p - 1),
                ch.steps[p - 1].san,
                note_for(p - 1)
            )
        });
        (
            format!("{} to move\u{2026}", side_name(!side)),
            last.unwrap_or_default(),
            "",
        )
    };

    let next_target = move || -> Option<Route> {
        if reviewing {
            return Some(Route::ReviewNext);
        }
        if picked {
            return Some(Route::ReviewDue);
        }
        match src {
            Src::Course(course, chapter) if chapter + 1 < courses()[course].chapters.len() => {
                Some(Route::Lesson(course, chapter + 1, false))
            }
            _ => None,
        }
    };

    let play_on = move || {
        view! {
            <button class="pz-tool" on:click=move |_| start_play()><span class="pz-tool-ico" inner_html=crate::ui::icons::piece("wn")></span>"Play on"</button>
        }
    };

    let toolbar = move || {
        match phase.get() {
        Phase::Learn => view! {
            <button class="pz-tool" on:click=move |_| start(Phase::Learn)><span class="pz-tool-ico"><Ico name="restart"/></span>"Restart"</button>
            <button class="pz-tool" on:click=move |_| start(Phase::Drill)><span class="pz-tool-ico"><Ico name="skip"/></span>"Skip to memory"</button>
        }.into_any(),
        Phase::Drill => view! {
            <button class="pz-tool" disabled=move || !my_turn() || hint.get() on:click=move |_| use_hint()><span class="pz-tool-ico"><Ico name="bulb"/></span>"Hint"</button>
            <button class="pz-tool" on:click=move |_| start(Phase::Drill)><span class="pz-tool-ico"><Ico name="restart"/></span>"Restart"</button>
            <button class="pz-tool" on:click=move |_| start(Phase::Learn)><span class="pz-tool-ico"><Ico name="book"/></span>"Show me"</button>
        }.into_any(),
        Phase::Play => view! {
            <label class="pz-tool crs-level">
                <span class="pz-tool-ico"><Ico name="gauge"/></span>
                <select aria-label="Stockfish strength" on:change=move |ev| {
                    if let Ok(e) = event_target_value(&ev).parse() {
                        elo.set(e);
                        crate::util::store_set("bot_elo", &e.to_string());
                    }
                }>
                    {ELOS.iter().map(|&e| view! { <option value=e.to_string() selected=move || elo.get() == e>{level_label(e)}</option> }).collect_view()}
                </select>
            </label>
            <button class="pz-tool" on:click=move |_| start_play()><span class="pz-tool-ico"><Ico name="restart"/></span>"Restart"</button>
            <button class="pz-tool" on:click=move |_| leave_play()><span class="pz-tool-ico"><Ico name="back"/></span>"Back to line"</button>
        }.into_any(),
        Phase::Done => {
            let after_learn = finished.get() == Phase::Learn;
            let clean = mistakes.get() == 0;
            let next = next_target();
            let next_label = if reviewing {
                let left = due_picked().len();
                if left == 0 { "All reviewed".to_string() } else { format!("Next review ({left})") }
            } else if picked {
                "Back to your lines".to_string()
            } else { "Next line".to_string() };
            if after_learn {
                view! {
                    <button class="pz-tool" on:click=move |_| start(Phase::Learn)><span class="pz-tool-ico"><Ico name="restart"/></span>"Again"</button>
                    <button class="pz-tool pz-next primary-tool" on:click=move |_| start(Phase::Drill)>"Play from memory"</button>
                }.into_any()
            } else if clean {
                view! {
                    <button class="pz-tool" on:click=move |_| start(Phase::Drill)><span class="pz-tool-ico"><Ico name="restart"/></span>"Again"</button>
                    {play_on()}
                    {match next {
                        Some(r) => view! { <button class="pz-tool pz-next primary-tool" on:click=move |_| go(r.clone())>{next_label.clone()}</button> }.into_any(),
                        None => view! { <button class="pz-tool pz-next primary-tool" on:click=move |_| go(src.back())>{if matches!(src, Src::Book(_)) { "Done" } else { "Course done" }}<Ico name="check"/></button> }.into_any(),
                    }}
                }.into_any()
            } else {
                // Working through the due lines: a slip shouldn't block the rest of the queue
                // (this line comes back tomorrow anyway).
                let onward = (reviewing || picked).then(|| next.clone()).flatten();
                view! {
                    <button class="pz-tool" on:click=move |_| start(Phase::Learn)><span class="pz-tool-ico"><Ico name="book"/></span>"Show me"</button>
                    {match onward {
                        Some(r) => {
                            // Short: it sits beside two other buttons on a phone.
                            let label = if picked { "Your lines".to_string() } else {
                                match due_picked().len() { 0 => "Finish".to_string(), left => format!("Next ({left})") }
                            };
                            view! { <button class="pz-tool" on:click=move |_| go(r.clone())><span class="pz-tool-ico"><Ico name="next"/></span>{label}</button> }.into_any()
                        }
                        None => play_on().into_any(),
                    }}
                    <button class="pz-tool pz-next primary-tool" on:click=move |_| start(Phase::Drill)>"Try again"</button>
                }.into_any()
            }
        }
    }
    };

    // Moves so far with their notes, newest first.
    let feed = move || {
        let p = ply.get();
        (0..p)
            .rev()
            .map(|i| {
                let s = &ch.steps[i];
                let mine = ch.turn(i) == side;
                view! {
                    <div class="crs-feed-row" class:mine=mine class:latest={i + 1 == p}>
                        <span class="crs-feed-mv">{move_label(i)}" "{s.san.clone()}</span>
                        <span class="crs-feed-note">{note_for(i)}</span>
                    </div>
                }
            })
            .collect_view()
    };

    let piece_at = move |sq: u8| {
        if phase.get_untracked() == Phase::Play {
            piece_id_at(&game_pos(), sq)
        } else {
            piece_id_at(&ch.positions[ply.get_untracked()], sq)
        }
    };
    let pct = move || done_mine() * 100 / total_mine.max(1);
    let perfect =
        move || phase.get() == Phase::Done && finished.get() == Phase::Drill && mistakes.get() == 0;

    view! {
        <section class="lesson">
            <div class="crs-lesson-head">
                <button class="crs-back" aria-label="Back" title=src.label() on:click=move |_| go(src.back())><Ico name="back"/></button>
                <div class="crs-lesson-title">
                    <h2>{ch.name.clone()}</h2>
                    <div class="muted small">{move || match phase.get() {
                        Phase::Learn => format!("{} · step by step · you play {}", src.label(), side_name(side)),
                        Phase::Drill => format!("{} · from memory · you play {}", src.label(), side_name(side)),
                        Phase::Play => format!("{} · vs Stockfish · you play {}", src.label(), side_name(side)),
                        Phase::Done => match src {
                            Src::Course(course, chapter) => format!("{} · line {} of {}", src.label(), chapter + 1, courses()[course].chapters.len()),
                            Src::Book(_) => format!("{} · you play {}", src.label(), side_name(side)),
                        },
                    }}</div>
                </div>
                <div class="crs-lesson-stats">
                    {move || (phase.get() == Phase::Drill && combo.get() >= 3).then(|| view! {
                        <span class="crs-combo"><Ico name="flame"/>{format!("×{}", combo.get())}</span>
                    })}
                    {move || (phase.get() == Phase::Drill || (phase.get() == Phase::Done && finished.get() == Phase::Drill)).then(|| {
                        let m = mistakes.get();
                        view! { <span class="crs-mistakes" class:none={m == 0}>{if m == 0 { "0 mistakes".to_string() } else { plural(m as usize, "mistake") }}</span> }
                    })}
                    <b class="crs-count">{move || format!("{}/{total_mine}", done_mine())}</b>
                </div>
            </div>
            <div class="crs-lesson-bar"><span style=move || format!("width:{}%", pct())></span></div>
            <ol class="crs-stages" aria-label="Lesson steps">
                {[(Phase::Learn, "Step by step"), (Phase::Drill, "From memory")].into_iter().enumerate().map(|(i, (st, label))| {
                    // Which stage the lesson is in (a finished stage counts as the one it finished).
                    let rank = Memo::new(move |_| match phase.get() {
                        Phase::Done => stage_rank(finished.get()),
                        p => stage_rank(p),
                    });
                    view! {
                        <li>
                            <button class="crs-stage" class:active=move || rank.get() == i class:past={move || rank.get() > i}
                                on:click=move |_| start(st)>
                                <span class="crs-stage-n">{move || if rank.get() > i { view! { <Ico name="check"/> }.into_any() } else { (i + 1).to_string().into_any() }}</span>
                                {label}
                            </button>
                        </li>
                    }
                }).collect_view()}
            </ol>
            <div class="pz-layout">
                <div class="pz-main">
                    {move || {
                        let (title, text, tone) = bubble();
                        view! {
                            <div class=format!("pz-bubble {tone}")>
                                <div class="pz-bubble-title">
                                    {match tone {
                                        "bad" => Some(view! { <span class="pz-ico bad" inner_html=crate::ui::icons::ui("cross")></span> }.into_any()),
                                        "good" => Some(view! { <span class="pz-ico good" inner_html=crate::ui::icons::ui("check")></span> }.into_any()),
                                        "learn" => Some(view! { <span class="pz-ico learn" inner_html=crate::ui::icons::ui("next")></span> }.into_any()),
                                        _ => None,
                                    }}
                                    <span>{title}</span>
                                </div>
                                {(!text.is_empty()).then(|| view! { <div class="pz-bubble-text">{text}</div> })}
                            </div>
                        }
                    }}
                    <div class="crs-board-wrap">
                        <PlayBoard html=Signal::derive(board) flipped=flipped selected=selected lifted=lifted piece_at=piece_at on_square=on_square side=side/>
                        {move || perfect().then(confetti)}
                    </div>
                    <div class="pz-toolbar crs-toolbar">{toolbar}</div>
                </div>
                <div class="panel pz-panel">
                    <p class="muted small crs-intro">{ch.intro.clone()}</p>
                    <div class="crs-feed-wrap"><div class="crs-feed">{feed}</div></div>
                </div>
            </div>
        </section>
    }
    .into_any()
}
