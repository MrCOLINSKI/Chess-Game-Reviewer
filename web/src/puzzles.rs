//! Tactics trainer over the bundled Lichess puzzles (CC0): tap a piece, tap where it goes.
use crate::board::{board_svg, BoardState};
use crate::util;
use leptos::prelude::*;
use leptos::task::spawn_local;
use review_core::pgn::move_squares;
use review_core::puzzle::{accepts, move_between, parse_all, Puzzle};
use shakmaty::{Chess, Color, Move, Position};
use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;
use wasm_bindgen::JsCast;

/// Rating bands: label, lowest rating, first rating of the next band.
const LEVELS: [(&str, u16, u16); 4] = [
    ("Easy", 0, 1200),
    ("Medium", 1200, 1700),
    ("Hard", 1700, 2200),
    ("Expert", 2200, u16::MAX),
];
/// Theme filter: label and Lichess theme tag ("" = any).
const THEMES: [(&str, &str); 8] = [
    ("Any theme", ""),
    ("Checkmate", "mate"),
    ("Fork", "fork"),
    ("Pin", "pin"),
    ("Sacrifice", "sacrifice"),
    ("Discovered attack", "discoveredAttack"),
    ("Endgame", "endgame"),
    ("Opening", "opening"),
];
/// Pause before the opponent's reply, so the solver sees their own move land.
const REPLY_MS: u64 = 450;

thread_local! {
    static ALL: RefCell<Option<Arc<Vec<Puzzle>>>> = const { RefCell::new(None) };
}

async fn load() -> Result<Arc<Vec<Puzzle>>, String> {
    if let Some(all) = ALL.with(|a| a.borrow().clone()) {
        return Ok(all);
    }
    let fail =
        |_| "Couldn\u{2019}t load the puzzles. Check your connection and try again.".to_string();
    let text = gloo_net::http::Request::get("puzzles.tsv")
        .send()
        .await
        .map_err(fail)?
        .text()
        .await
        .map_err(fail)?;
    let all = Arc::new(parse_all(&text));
    ALL.with(|a| *a.borrow_mut() = Some(all.clone()));
    Ok(all)
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    YourMove,
    Wrong,
    Replying,
    Solved,
    Revealed,
}

/// One puzzle being played: its full line and how far into it the board is.
#[derive(Clone)]
struct Run {
    puzzle: Arc<Puzzle>,
    start: Chess,
    line: Arc<Vec<(Chess, Move)>>,
    solver: Color,
    /// Moves of `line` on the board.
    step: usize,
    /// A different mating move the solver found (ends the puzzle).
    alt: Option<(Chess, Move)>,
}

impl Run {
    fn new(p: &Puzzle) -> Option<Run> {
        Some(Run {
            start: p.initial()?,
            line: Arc::new(p.line()?),
            solver: p.solver()?,
            puzzle: Arc::new(p.clone()),
            step: 0,
            alt: None,
        })
    }
    fn current(&self) -> (&Chess, Option<&Move>) {
        match (&self.alt, self.step) {
            (Some((pos, m)), _) => (pos, Some(m)),
            (None, 0) => (&self.start, None),
            (None, s) => (&self.line[s - 1].0, Some(&self.line[s - 1].1)),
        }
    }
    fn done(&self) -> bool {
        self.alt.is_some() || self.step == self.line.len()
    }
}

fn stat(key: &str) -> u32 {
    util::store_get(key)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

#[component]
pub fn Puzzles() -> impl IntoView {
    let all = RwSignal::new(None::<Result<Arc<Vec<Puzzle>>, String>>);
    let level = RwSignal::new(stat("puz_level").min(LEVELS.len() as u32 - 1) as usize);
    let theme = RwSignal::new(0usize);
    let run = RwSignal::new(None::<Run>);
    let status = RwSignal::new(Status::YourMove);
    let selected = RwSignal::new(None::<u8>);
    // Slide only the render right after a move, not when a piece is picked up.
    let fresh = RwSignal::new(false);
    let failed = RwSignal::new(false);
    let solved = RwSignal::new(stat("puz_solved"));
    let streak = RwSignal::new(stat("puz_streak"));
    // Timers from an earlier puzzle must not touch the current one.
    let token = RwSignal::new(0u32);

    let reload = move || {
        all.set(None);
        spawn_local(async move {
            let r = load().await;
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
                r.step += 1;
            }
        });
        fresh.set(true);
    };

    let next = move || {
        let Some(Ok(list)) = all.get_untracked() else {
            return;
        };
        let (_, lo, hi) = LEVELS[level.get_untracked()];
        let tag = THEMES[theme.get_untracked()].1;
        let last = run.with_untracked(|r| r.as_ref().map(|r| r.puzzle.id.clone()));
        let pool: Vec<&Puzzle> = list
            .iter()
            .filter(|p| (lo..hi).contains(&p.rating) && (tag.is_empty() || p.has_theme(tag)))
            .filter(|p| Some(&p.id) != last.as_ref())
            .collect();
        if pool.is_empty() {
            return;
        }
        let pick = pool[(js_sys::Math::random() * pool.len() as f64) as usize % pool.len()];
        token.update(|t| *t += 1);
        run.set(Run::new(pick));
        status.set(Status::Replying);
        selected.set(None);
        failed.set(false);
        fresh.set(false);
        // Show the position, then the opponent's move that sets up the puzzle.
        after(
            600,
            Box::new(move || {
                advance();
                status.set(Status::YourMove);
            }),
        );
    };

    Effect::new(move |_| {
        if matches!(all.get(), Some(Ok(_))) {
            level.track();
            theme.track();
            next();
        }
    });

    let finish = move |ok: bool| {
        status.set(Status::Solved);
        if ok {
            solved.update(|s| *s += 1);
            streak.update(|s| *s += 1);
        } else {
            streak.set(0);
        }
        util::store_set("puz_solved", &solved.get_untracked().to_string());
        util::store_set("puz_streak", &streak.get_untracked().to_string());
    };

    let try_move = move |from: u8, to: u8| {
        let Some(r) = run.get_untracked() else { return };
        let (pos, _) = r.current();
        let Some(m) = move_between(&r.puzzle, r.step, pos, from, to) else {
            return;
        };
        selected.set(None);
        if !accepts(&r.puzzle, r.step, pos, &m) {
            if !failed.get_untracked() {
                failed.set(true);
                streak.set(0);
                util::store_set("puz_streak", "0");
            }
            status.set(Status::Wrong);
            return;
        }
        if r.line[r.step].1 != m {
            // A different mate: accepted, and it ends the puzzle.
            let after_pos = pos.clone().play(m).ok();
            run.update(|r| {
                if let (Some(r), Some(p)) = (r, after_pos) {
                    r.alt = Some((p, m));
                }
            });
            fresh.set(true);
            finish(!failed.get_untracked());
            return;
        }
        advance();
        if run.with_untracked(|r| r.as_ref().is_some_and(Run::done)) {
            finish(!failed.get_untracked());
            return;
        }
        status.set(Status::Replying);
        after(
            REPLY_MS,
            Box::new(move || {
                advance();
                status.set(Status::YourMove);
            }),
        );
    };

    let on_square = move |sq: u8| {
        if !matches!(status.get_untracked(), Status::YourMove | Status::Wrong) {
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
            None if own(sq) => {
                status.set(Status::YourMove);
                selected.set(Some(sq));
            }
            None => {}
        }
        fresh.set(false);
    };

    let hint = move || {
        let Some(r) = run.get_untracked() else { return };
        if r.done() || status.get_untracked() == Status::Replying {
            return;
        }
        failed.set(true);
        selected.set(Some(move_squares(&r.line[r.step].1).0));
        status.set(Status::YourMove);
        fresh.set(false);
    };

    let reveal = move || {
        let Some(r) = run.get_untracked() else { return };
        if r.done() {
            return;
        }
        token.update(|t| *t += 1);
        selected.set(None);
        failed.set(true);
        status.set(Status::Revealed);
        streak.set(0);
        util::store_set("puz_streak", "0");
        fn play_rest(run: RwSignal<Option<Run>>, fresh: RwSignal<bool>, token: RwSignal<u32>) {
            let t = token.get_untracked();
            set_timeout(
                move || {
                    if token.try_get_untracked() != Some(t) {
                        return;
                    }
                    let more = run
                        .try_update(|r| {
                            r.as_mut().map(|r| {
                                r.step += 1;
                                !r.done()
                            })
                        })
                        .flatten()
                        .unwrap_or(false);
                    fresh.set(true);
                    if more {
                        play_rest(run, fresh, token);
                    }
                },
                Duration::from_millis(550),
            );
        }
        play_rest(run, fresh, token);
    };

    let board = move || {
        run.with(|r| {
            let Some(r) = r else { return String::new() };
            let (pos, last) = r.current();
            let sel = selected.get();
            let targets: Vec<u8> = sel
                .map(|from| {
                    pos.legal_moves()
                        .iter()
                        .map(move_squares)
                        .filter(|&(f, _)| f == from)
                        .map(|(_, t)| t)
                        .collect()
                })
                .unwrap_or_default();
            board_svg(&BoardState {
                pos,
                flipped: r.solver == Color::Black,
                last: last.map(move_squares),
                badge: None,
                arrow: None,
                slide: fresh.get(),
                selected: sel,
                targets: &targets,
            })
        })
    };

    let on_board_click = move |ev: leptos::ev::MouseEvent| {
        let Some(el) = ev
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        let rect = el.get_bounding_client_rect();
        if rect.width() <= 0.0 {
            return;
        }
        let cell = |v: f64, start: f64, size: f64| {
            (((v - start) / size * 8.0).floor() as i32).clamp(0, 7) as u8
        };
        let (fx, fy) = (
            cell(ev.client_x() as f64, rect.left(), rect.width()),
            cell(ev.client_y() as f64, rect.top(), rect.height()),
        );
        let black = run.with_untracked(|r| r.as_ref().is_some_and(|r| r.solver == Color::Black));
        let (file, rank) = if black { (7 - fx, fy) } else { (fx, 7 - fy) };
        on_square(rank * 8 + file);
    };

    let message = move || {
        let side = run.with(|r| match r.as_ref().map(|r| r.solver) {
            Some(Color::White) => "White",
            _ => "Black",
        });
        match status.get() {
            Status::YourMove if failed.get() => format!("{side} to move. Find the best move."),
            Status::YourMove => {
                let first = run.with(|r| r.as_ref().is_some_and(|r| r.step <= 1));
                if first {
                    format!("{side} to move. Find the best move.")
                } else {
                    "Correct. Keep going.".to_string()
                }
            }
            Status::Wrong => "Not the move. Try again.".to_string(),
            Status::Replying => "…".to_string(),
            Status::Solved if failed.get() => "Solved, with help.".to_string(),
            Status::Solved => "Solved!".to_string(),
            Status::Revealed => "Here\u{2019}s the solution.".to_string(),
        }
    };

    let info = move || {
        run.with(|r| {
            r.as_ref().map(|r| {
                let done = r.done() || status.get() == Status::Revealed;
                let p = &r.puzzle;
                let themes = if done {
                    p.themes.iter().map(|t| theme_label(t)).collect::<Vec<_>>().join(" · ")
                } else {
                    "Themes shown after solving".to_string()
                };
                view! {
                    <div class="pz-meta">
                        <span>"Rating "<b>{p.rating}</b></span>
                        <a href=format!("https://lichess.org/training/{}", p.id) target="_blank" rel="noopener">"Lichess #"{p.id.clone()}</a>
                    </div>
                    <div class="muted small">{themes}</div>
                }
            })
        })
    };

    let done =
        move || run.with(|r| r.as_ref().is_some_and(Run::done)) || status.get() == Status::Revealed;

    view! {
        <section class="puzzles">
            <div class="pz-head">
                <h1>"Puzzles"</h1>
                <div class="muted small">{move || format!("Solved {} · Streak {}", solved.get(), streak.get())}</div>
            </div>
            <div class="toolbar">
                <div class="chips">
                    {LEVELS.iter().enumerate().map(|(i, (label, _, _))| view! {
                        <button class="chip" class:active=move || level.get() == i on:click=move |_| {
                            util::store_set("puz_level", &i.to_string());
                            level.set(i);
                        }>{*label}</button>
                    }).collect_view()}
                </div>
                <select class="select" aria-label="Theme" on:change=move |ev| {
                    theme.set(event_target_value(&ev).parse().unwrap_or(0));
                }>
                    {THEMES.iter().enumerate().map(|(i, (label, _))| view! { <option value=i.to_string()>{*label}</option> }).collect_view()}
                </select>
            </div>
            {move || match all.get() {
                None => view! { <div class="loading-page"><div class="spinner"></div><p class="muted">"Loading puzzles…"</p></div> }.into_any(),
                Some(Err(e)) => view! {
                    <div class="empty"><p>{e}</p><button class="btn" on:click=move |_| reload()>"Retry"</button></div>
                }.into_any(),
                Some(Ok(_)) => view! {
                    <div class="pz-layout">
                        <div class="board pz-board" inner_html=board on:click=on_board_click></div>
                        <div class="panel pz-panel">
                            <div class="comment pz-msg" class:wrong=move || status.get() == Status::Wrong class:ok=move || matches!(status.get(), Status::Solved) && !failed.get()>
                                <span class="c-text">{message}</span>
                            </div>
                            {info}
                            <div class="row pz-actions">
                                <button class="btn" disabled=done on:click=move |_| hint()>"Hint"</button>
                                <button class="btn" disabled=done on:click=move |_| reveal()>"Solution"</button>
                                <button class="btn" class:primary=done on:click=move |_| next()>{move || if done() { "Next puzzle" } else { "Skip" }}</button>
                            </div>
                            <p class="muted small">"Tap a piece, then tap where it goes. Puzzles from the Lichess puzzle database (public domain)."</p>
                        </div>
                    </div>
                }.into_any(),
            }}
        </section>
    }
}

/// "discoveredAttack" -> "Discovered attack".
fn theme_label(tag: &str) -> String {
    let mut out = String::new();
    for (i, ch) in tag.chars().enumerate() {
        if i == 0 {
            out.extend(ch.to_uppercase());
        } else if ch.is_ascii_uppercase() {
            out.push(' ');
            out.push(ch.to_ascii_lowercase());
        } else if ch.is_ascii_digit() && !out.ends_with(|c: char| c.is_ascii_digit()) {
            out.push(' ');
            out.push(ch);
        } else {
            out.push(ch);
        }
    }
    out
}
