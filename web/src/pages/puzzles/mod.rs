//! Tactics trainer over the bundled Lichess puzzles (CC0): tap a piece, tap where it goes.
mod data;
mod run;
use crate::ui::board::{board_svg, piece_id_at, targets, BoardState, PlayBoard};
use crate::ui::icons::Ico;
use crate::ui::sound;
use crate::util;
use data::*;
use leptos::prelude::*;
use leptos::task::spawn_local;
use review_core::pgn::move_squares;
use review_core::puzzle::{accepts, coach, move_between, rating_change, Puzzle};
use run::*;
use shakmaty::{Color, Position};
use std::sync::Arc;
use std::time::Duration;

/// Pause before the opponent's reply, so the solver sees their own move land.
const REPLY_MS: u64 = 450;

/// Starting puzzle rating for a new player.
const START_RATING: i32 = 800;

#[component]
pub fn Puzzles() -> impl IntoView {
    let all = RwSignal::new(None::<Result<Arc<Vec<Puzzle<'static>>>, String>>);
    let run = RwSignal::new(None::<Run>);
    let status = RwSignal::new(Status::Waiting);
    let selected = RwSignal::new(None::<u8>);
    let lifted = RwSignal::new(None::<u8>);
    // Tick (true) or cross (false) on a square after the solver's move.
    let verdict = RwSignal::new(None::<(u8, bool)>);
    // Hint stage: 0 none, 1 piece shown, 2 move shown.
    let hint = RwSignal::new(0u8);
    // Still counts for rating: no mistake, hint or solution yet.
    let rated = RwSignal::new(true);
    let rating = RwSignal::new(stored("puz_rating", START_RATING));
    let played = RwSignal::new(stored("puz_played", 0u32));
    let streak = RwSignal::new(stored("puz_streak", 0u32));
    let delta = RwSignal::new(None::<i32>);
    // The rating change made by this attempt (cleared on Retry and Again).
    let fresh = RwSignal::new(None::<i32>);
    let started = RwSignal::new(js_sys::Date::now());
    let now = RwSignal::new(js_sys::Date::now());
    // Last (puzzle, moves on board) drawn: a piece slides only on the first draw after a move.
    let drawn = StoredValue::new(("", usize::MAX));
    // Timers from an earlier puzzle or attempt must not touch the current one.
    let token = RwSignal::new(0u32);

    let clock = set_interval_with_handle(
        move || {
            if matches!(
                status.get_untracked(),
                Status::YourMove | Status::Waiting | Status::Wrong
            ) {
                now.set(js_sys::Date::now());
            }
        },
        Duration::from_millis(500),
    );
    on_cleanup(move || {
        if let Ok(h) = clock {
            h.clear();
        }
    });

    // Just the one band nearest the rating to start (one small file, so a weak connection
    // shows a puzzle soonest); the rest of the window follows with the first puzzle.
    let reload = move || {
        // Back on the page with puzzles already loaded: straight on, no spinner.
        let have = LOADED.with(|l| Some(l.borrow().all.clone()).filter(|a| !a.is_empty()));
        if let Some(have) = have {
            all.set(Some(Ok(have)));
            return;
        }
        all.set(None);
        spawn_local(async move {
            let r = load_bands(vec![nearest_band(rating.get_untracked())]).await;
            let _ = all.try_set(Some(r));
        });
    };
    reload();

    let after = move |ms: u64, f: Box<dyn FnOnce()>| {
        let t = token.get_untracked();
        set_timeout(
            move || {
                if token.try_get_untracked() == Some(t) {
                    f();
                }
            },
            Duration::from_millis(ms),
        );
    };

    let advance = move || {
        run.update(|r| {
            if let Some(r) = r {
                r.step_forward();
            }
        });
    };

    // Rated result: once per puzzle, on the first solve or the first mistake/hint/solution.
    let settle = move |won: bool| {
        if !rated.get_untracked() {
            return;
        }
        rated.set(false);
        let Some(pr) = run.with_untracked(|r| r.as_ref().map(|r| r.puzzle.rating as i32)) else {
            return;
        };
        let d = rating_change(rating.get_untracked(), pr, won, played.get_untracked());
        rating.update(|r| *r = (*r + d).max(100));
        played.update(|p| *p += 1);
        delta.set(Some(d));
        fresh.set(Some(d));
        streak.update(|s| *s = if won { *s + 1 } else { 0 });
        util::store_set("puz_rating", &rating.get_untracked().to_string());
        util::store_set("puz_played", &played.get_untracked().to_string());
        util::store_set("puz_streak", &streak.get_untracked().to_string());
    };

    // Set up the current puzzle from its start (also used by Retry).
    let begin = move || {
        token.update(|t| *t += 1);
        run.update(|r| {
            if let Some(r) = r {
                r.step = 0;
                r.extra = None;
            }
        });
        status.set(Status::Waiting);
        selected.set(None);
        verdict.set(None);
        hint.set(0);
        fresh.set(None);
        started.set(js_sys::Date::now());
        now.set(js_sys::Date::now());
        // Show the position, then the opponent's move that sets up the puzzle.
        after(
            500,
            Box::new(move || {
                advance();
                status.set(Status::YourMove);
            }),
        );
    };

    // A puzzle near the player's rating, not one seen recently.
    let next = move || {
        let Some(Ok(list)) = all.get_untracked() else {
            return;
        };
        if list.is_empty() {
            return;
        }
        let r = rating.get_untracked();
        let seen = RECENT.with(|v| v.borrow().clone());
        let pick = [75, 150, 300, 600, 5000].iter().find_map(|&w| {
            let pool: Vec<&Puzzle<'static>> = list
                .iter()
                .filter(|p| (p.rating as i32 - r).abs() <= w && !seen.contains(&p.id))
                .collect();
            (!pool.is_empty())
                .then(|| pool[(js_sys::Math::random() * pool.len() as f64) as usize % pool.len()])
        });
        let Some(pick) = pick else { return };
        RECENT.with(|v| {
            let mut v = v.borrow_mut();
            v.push(pick.id);
            if v.len() > 50 {
                v.remove(0);
            }
        });
        run.set(Run::new(pick));
        rated.set(true);
        delta.set(None);
        begin();
        // The rating has moved towards puzzles not loaded yet: fetch them for next time.
        if missing(r) {
            spawn_local(async move {
                if let Ok(more) = load(r).await {
                    let _ = all.try_set(Some(Ok(more)));
                }
            });
        }
    };

    // The first puzzle, once some are loaded (more arriving later doesn't skip it).
    let first_shown = StoredValue::new(false);
    Effect::new(move |_| {
        if matches!(all.get(), Some(Ok(_))) && !first_shown.get_value() {
            first_shown.set_value(true);
            next();
            fill_in_background(rating.get_untracked(), all);
        }
    });

    let try_move = move |from: u8, to: u8| {
        let Some(r) = run.get_untracked() else { return };
        let (pos, _) = r.current();
        let Some(m) = move_between(pos, from, to, r.line.get(r.step).map(|x| &x.1)) else {
            return;
        };
        selected.set(None);
        let to_sq = move_squares(&m).1;
        if !accepts(&r.puzzle, r.step, pos, &m) {
            // Leave the mistake on the board, like a real game.
            sound::play_move(pos, &m);
            let after_pos = pos.clone().play(m).ok();
            run.update(|r| {
                if let (Some(r), Some(p)) = (r, after_pos) {
                    r.extra = Some((p, m));
                }
            });
            verdict.set(Some((to_sq, false)));
            status.set(Status::Wrong);
            set_timeout(|| sound::play("wrong"), Duration::from_millis(120));
            settle(false);
            return;
        }
        verdict.set(Some((to_sq, true)));
        hint.set(0);
        if r.line[r.step].1 != m {
            // A different mate: accepted, and it ends the puzzle.
            sound::play_move(pos, &m);
            let after_pos = pos.clone().play(m).ok();
            run.update(|r| {
                if let (Some(r), Some(p)) = (r, after_pos) {
                    r.extra = Some((p, m));
                }
            });
        } else {
            advance();
        }
        if run.with_untracked(|r| r.as_ref().is_some_and(|r| r.extra.is_some() || r.at_end())) {
            status.set(Status::Solved);
            settle(true);
            set_timeout(|| sound::play("solved"), Duration::from_millis(180));
            return;
        }
        status.set(Status::Waiting);
        after(
            REPLY_MS,
            Box::new(move || {
                verdict.set(None);
                advance();
                status.set(Status::YourMove);
            }),
        );
    };

    let on_square = move |sq: u8| {
        if status.get_untracked() != Status::YourMove {
            return;
        }
        let Some(r) = run.get_untracked() else { return };
        let (pos, _) = r.current();
        let own = |s: u8| {
            pos.board()
                .piece_at(shakmaty::Square::new(s as u32))
                .is_some_and(|p| p.color == r.solver)
        };
        match selected.get_untracked() {
            Some(from) if from == sq => selected.set(None),
            Some(_) if own(sq) => selected.set(Some(sq)),
            Some(from) => try_move(from, sq),
            None if own(sq) => selected.set(Some(sq)),
            None => {}
        }
    };

    // First press shows the piece to move, the second shows the move itself.
    let use_hint = move || {
        let Some(r) = run.get_untracked() else { return };
        if status.get_untracked() != Status::YourMove || r.at_end() {
            return;
        }
        settle(false);
        hint.update(|h| *h = (*h + 1).min(2));
    };

    let reveal = move || {
        if run.with_untracked(|r| r.as_ref().is_none_or(|r| r.at_end() && r.extra.is_none())) {
            return;
        }
        settle(false);
        begin_reveal(run, status, verdict, selected, hint, token);
    };

    let board = move || {
        run.with(|r| {
            let Some(r) = r else { return String::new() };
            let (pos, last) = r.current();
            // Moves on the board, counting a move off the line as one more.
            let key = (r.puzzle.id, r.step + usize::from(r.extra.is_some()));
            let slide = drawn.with_value(|(id, n)| *id == key.0 && n.wrapping_add(1) == key.1);
            drawn.set_value(key);
            let sel = selected.get();
            let tg = sel.map(|f| targets(pos, f)).unwrap_or_default();
            // First hint: ring the piece that moves (the second adds the arrow).
            let hint_sq =
                (hint.get() > 0 && !r.at_end()).then(|| move_squares(&r.line[r.step].1).0);
            let arrow = (hint.get() == 2 && !r.at_end()).then(|| move_squares(&r.line[r.step].1));
            board_svg(&BoardState {
                pos,
                flipped: r.solver == Color::Black,
                last: last.map(move_squares),
                badge: None,
                arrow,
                slide,
                selected: sel,
                targets: &tg,
                verdict: verdict.get(),
                lifted: lifted.get(),
                hint: hint_sq,
            })
        })
    };

    let tap = on_square;
    let black =
        Signal::derive(move || run.with(|r| r.as_ref().is_some_and(|r| r.solver == Color::Black)));
    let piece_at = move |sq: u8| {
        run.with_untracked(|r| r.as_ref().and_then(|r| piece_id_at(r.current().0, sq)))
    };

    let side = move || run.with(|r| r.as_ref().map(|r| r.solver).unwrap_or(Color::White));
    let coach_text = move || run.with(|r| r.as_ref().map(|r| coach(&r.puzzle.themes)));
    let done = move || matches!(status.get(), Status::Solved | Status::Revealed);
    let timer = move || {
        let s = ((now.get() - started.get()) / 1000.0).max(0.0) as u64;
        format!("{}:{:02}", s / 60, s % 60)
    };

    let bubble = move || {
        let correct =
            run.with(|r| r.as_ref().is_some_and(|r| r.step > 1)) && verdict.get().is_none();
        let (title, text, cls) = message(
            status.get(),
            fresh.get(),
            delta.get(),
            hint.get(),
            side(),
            correct,
            coach_text(),
        );
        let swatch = if side() == Color::White {
            "white"
        } else {
            "black"
        };
        view! {
            <div class=format!("pz-bubble {cls}")>
                <div class="pz-bubble-title">
                    {match cls {
                        "bad" => view! { <span class="pz-ico bad" inner_html=crate::ui::icons::ui("cross")></span> }.into_any(),
                        "good" => view! { <span class="pz-ico good" inner_html=crate::ui::icons::ui("check")></span> }.into_any(),
                        "hint" => view! { <span class="pz-ico hint" inner_html=crate::ui::icons::ui("bulb")></span> }.into_any(),
                        _ => view! { <span class="pz-side" inner_html=crate::ui::icons::piece(if swatch == "white" { "wk" } else { "bk" })></span> }.into_any(),
                    }}
                    {title}
                </div>
                <div class="pz-bubble-text">{text}</div>
            </div>
        }
    };

    let info = move || {
        run.with(|r| {
            r.as_ref().filter(|_| done() || status.get() == Status::Wrong).map(|r| {
                let p = &r.puzzle;
                view! {
                    <div class="pz-meta">
                        <span>"Puzzle rated "<b>{p.rating}</b></span>
                        <a href=format!("https://lichess.org/training/{}", p.id) target="_blank" rel="noopener">"Lichess #"{p.id}</a>
                    </div>
                    {done().then(|| view! { <div class="muted small">{p.themes.iter().map(|t| theme_label(t)).collect::<Vec<_>>().join(" · ")}</div> })}
                }
            })
        })
    };

    let toolbar = move || {
        match status.get() {
        Status::Wrong => view! {
            <button class="pz-tool" on:click=move |_| reveal()><span class="pz-tool-ico"><Ico name="eye"/></span>"Solution"</button>
            <button class="pz-tool" on:click=move |_| next()><span class="pz-tool-ico"><Ico name="next"/></span>"Next"</button>
            <button class="btn pz-retry" on:click=move |_| begin()><Ico name="restart"/>"Retry"</button>
        }
        .into_any(),
        Status::Solved | Status::Revealed => view! {
            <button class="pz-tool" on:click=move |_| begin()><span class="pz-tool-ico"><Ico name="restart"/></span>"Again"</button>
            <button class="btn primary pz-next" on:click=move |_| next()>"Next puzzle"</button>
        }
        .into_any(),
        _ => view! {
            <button class="pz-tool" disabled={move || status.get() != Status::YourMove || hint.get() >= 2} on:click=move |_| use_hint()>
                <span class="pz-tool-ico" inner_html=crate::ui::icons::ui("bulb")></span>
                {move || match hint.get() { 0 => "Hint", 1 => "Show move", _ => "Hint used" }}
            </button>
            <button class="pz-tool" on:click=move |_| reveal()><span class="pz-tool-ico"><Ico name="eye"/></span>"Solution"</button>
            <button class="pz-tool" on:click=move |_| next()><span class="pz-tool-ico"><Ico name="skip"/></span>"Skip"</button>
        }
        .into_any(),
    }
    };

    // Loading, failed (with why) or ready. The page follows this, not `all` itself, so more
    // puzzles arriving in the background don't redraw the board under the solver.
    let phase = Memo::new(move |_| {
        all.with(|a| match a {
            None => None,
            Some(Err(e)) => Some(Err(e.clone())),
            Some(Ok(_)) => Some(Ok(())),
        })
    });

    view! {
        <section class="puzzles">
            {move || match phase.get() {
                None => view! { <div class="loading-page"><div class="spinner"></div><p class="muted">"Loading puzzles…"</p></div> }.into_any(),
                Some(Err(e)) => view! {
                    <div class="empty"><p>{e}</p><button class="btn" on:click=move |_| reload()>"Retry"</button></div>
                }.into_any(),
                Some(Ok(_)) => view! {
                    <div class="pz-layout">
                        // data-step: line moves on the board (lets tests wait for a reply).
                        <div class="pz-main" data-step=move || run.with(|r| r.as_ref().map_or(0, |r| r.step))>
                            {bubble}
                            <PlayBoard html=Signal::derive(board) flipped=black selected=selected lifted=lifted piece_at=piece_at on_square=tap side=Signal::derive(side)/>
                        </div>
                        <div class="panel pz-panel">
                            <div class="pz-status">
                                <div class="pz-rating">
                                    <span><span class="pz-rating-num">{move || rating.get()}</span><span class="pz-rating-lbl">"Puzzle rating"</span></span>
                                    {move || delta.get().map(|d| view! {
                                        <span class="pz-delta" class:up={d > 0}>{if d > 0 { format!("+{d}") } else { format!("\u{2212}{}", -d) }}</span>
                                    })}
                                    {move || (streak.get() > 0).then(|| view! { <span class="pz-streak" title="Solved in a row"><Ico name="flame"/>{streak.get()}</span> })}
                                    <span class="pz-timer">{timer}</span>
                                </div>
                            </div>
                            <div class="pz-toolbar">{toolbar}</div>
                            {info}
                            <p class="muted small">"Puzzles are picked near your rating, which goes up when you solve one first time and down when you miss, use a hint or look at the solution. From the Lichess puzzle database (public domain)."</p>
                        </div>
                    </div>
                }.into_any(),
            }}
        </section>
    }
}
