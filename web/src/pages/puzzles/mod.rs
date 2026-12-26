//! Tactics trainer over the bundled Lichess puzzles (CC0): tap a piece, tap where it goes.
mod data;
pub mod mine;
mod run;
use crate::ui::board::{
    board_svg, choose_move, double_tap_guard, piece_id_at, targets, BoardState, PlayBoard,
};
use crate::ui::icons::Ico;
use crate::ui::sound;
use crate::util;
use data::*;
use leptos::prelude::*;
use leptos::task::spawn_local;
use review_core::pgn::move_squares;
use review_core::puzzle::{accepts, coach, rating_change, Puzzle};
use run::*;
use shakmaty::{Color, Position};
use std::time::Duration;

/// Pause before the opponent's reply, so the solver sees their own move land.
const REPLY_MS: u64 = 450;

/// Starting puzzle rating for a new player.
const START_RATING: i32 = 800;

/// Themes offered in the picker: (tag, label). Tags are Lichess's.
const THEMES: &[(&str, &str)] = &[
    ("", "All themes"),
    ("mate", "Checkmate"),
    ("mateIn1", "Mate in 1"),
    ("mateIn2", "Mate in 2"),
    ("fork", "Fork"),
    ("pin", "Pin"),
    ("skewer", "Skewer"),
    ("discoveredAttack", "Discovered attack"),
    ("hangingPiece", "Hanging piece"),
    ("sacrifice", "Sacrifice"),
    ("backRankMate", "Back-rank mate"),
    ("defensiveMove", "Defence"),
    ("promotion", "Promotion"),
    ("endgame", "Endgame"),
];

/// Rating the daily puzzle's band is picked around: the same puzzle for everyone each day.
const DAILY_RATING: i32 = 1500;

/// The daily puzzle's band.
fn daily_band() -> usize {
    nearest_band(DAILY_RATING)
}

/// Today's puzzle for `day` (a [`local_day`](crate::pages::learn::local_day)): a fixed
/// band (only that band, so other bands arriving later can't change it), sorted by id, then
/// an index from the day. Everyone gets the same puzzle on the same date, and it changes at
/// their own midnight.
fn daily_pick(loaded: &Pool, day: u32) -> Option<Puzzle<'static>> {
    let mut pool: Vec<&Puzzle<'static>> = loaded.band(daily_band())?.iter().collect();
    pool.sort_by_key(|p| p.id);
    pool.dedup_by_key(|p| p.id);
    // Neighbouring days land far apart, and every puzzle has its day before one comes back
    // (163 is prime and doesn't divide the band's size).
    let i = (day as usize * 163) % pool.len().max(1);
    pool.get(i).map(|p| (*p).clone())
}

/// Whether today's puzzle is done: `Some(true)` solved first try, `Some(false)` with help.
pub fn daily_done() -> Option<bool> {
    let v = util::store_get("puz_daily")?;
    let (day, ok) = v.split_once(':')?;
    (day.parse::<u32>().ok()? == crate::pages::learn::local_day()).then_some(ok == "1")
}

#[component]
pub fn Puzzles(#[prop(optional)] daily: bool) -> impl IntoView {
    // Theme filter ("" for all), kept between visits.
    let theme = RwSignal::new(util::store_get("puz_theme").unwrap_or_default());
    let done_today = RwSignal::new(daily_done());
    // The day of the daily puzzle on the board: solving it after midnight counts for its
    // own day, not the new one.
    let daily_day = RwSignal::new(crate::pages::learn::local_day());
    let all = RwSignal::new(None::<Result<Pool, String>>);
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
    let history = RwSignal::new(parse_ratings(
        &util::store_get("puz_line").unwrap_or_default(),
    ));
    // The daily puzzle opened again after it was done today: shown finished.
    let revisit = RwSignal::new(false);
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
                status.try_get_untracked(),
                Some(Status::YourMove | Status::Waiting | Status::Wrong)
            ) {
                now.try_set(js_sys::Date::now());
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
        // (The daily puzzle needs its own band.)
        let have = LOADED.with(|l| {
            let l = l.borrow();
            Some(l.pool.clone()).filter(|a| !a.is_empty() && (!daily || l.has(daily_band())))
        });
        if let Some(have) = have {
            all.set(Some(Ok(have)));
            return;
        }
        all.set(None);
        spawn_local(async move {
            let mut bands = vec![if daily {
                daily_band()
            } else {
                nearest_band(rating.get_untracked())
            }];
            // Back on a puzzle (a reload, or from Lichess): its band too, to show it again.
            if let Some(pr) = (!daily)
                .then(|| util::history_get("pz_r")?.parse::<i32>().ok())
                .flatten()
            {
                let bs = crate::services::assets::PUZZLE_BANDS;
                bands.extend((0..bs.len()).filter(|&i| gap(pr, &bs[i]) == 0));
                bands.sort_unstable();
                bands.dedup();
            }
            let r = load_bands(bands).await;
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
        // The daily puzzle is unrated: it only records how today's went.
        if daily {
            // Only the first try at a day's puzzle counts.
            let day = daily_day.get_untracked();
            let old =
                util::store_get("puz_daily").and_then(|v| v.split_once(':')?.0.parse::<u32>().ok());
            // Nor does yesterday's, left open past midnight, once today's is done.
            if old != Some(day) && old != Some(day + 1) {
                util::store_set("puz_daily", &format!("{day}:{}", u8::from(won)));
            }
            done_today.set(daily_done());
            return;
        }
        let Some((pr, id)) =
            run.with_untracked(|r| r.as_ref().map(|r| (r.puzzle.rating as i32, r.puzzle.id)))
        else {
            return;
        };
        // Back after the solution page on Lichess: this one is already settled.
        util::history_set("pz_done", id);
        // Another tab may have moved these since this page read them.
        rating.set(stored("puz_rating", START_RATING));
        played.set(stored("puz_played", 0u32));
        streak.set(stored("puz_streak", 0u32));
        let d = rating_change(rating.get_untracked(), pr, won, played.get_untracked());
        let before = rating.get_untracked();
        rating.update(|r| *r = (*r + d).max(100));
        history.update(|h| add_rating(h, before, rating.get_untracked()));
        util::store_set("puz_line", &format_ratings(&history.get_untracked()));
        played.update(|p| *p += 1);
        delta.set(Some(d));
        fresh.set(Some(d));
        streak.update(|s| *s = if won { *s + 1 } else { 0 });
        util::store_set("puz_rating", &rating.get_untracked().to_string());
        util::store_set("puz_played", &played.get_untracked().to_string());
        util::store_set("puz_streak", &streak.get_untracked().to_string());
    };

    // How the puzzle on the board finished ("s" solved, "r" solution shown), kept in this
    // history entry so a reload or coming Back shows it finished, not as new.
    let ended = move |how: &str| {
        if daily {
            return;
        }
        if let Some(id) = run.with_untracked(|r| r.as_ref().map(|r| r.puzzle.id)) {
            util::history_set("pz_end", &format!("{how}:{id}"));
        }
    };

    // Set up the current puzzle from its start (also used by Retry).
    let begin = move || {
        token.update(|t| *t += 1);
        revisit.set(false);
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

    // `next` itself, for trying again once more puzzles have loaded.
    let next_again = StoredValue::new_local(None::<std::rc::Rc<dyn Fn()>>);
    // The rest of the bands were asked for once, for a theme short of puzzles.
    let asked_all = StoredValue::new(false);
    // A puzzle near the player's rating with the chosen theme, not one seen recently.
    let next = move || {
        let Some(Ok(list)) = all.get_untracked() else {
            return;
        };
        if list.is_empty() {
            return;
        }
        if daily {
            let day = crate::pages::learn::local_day();
            daily_day.set(day);
            if let Some(p) = daily_pick(&list, day) {
                run.set(Run::new(&p));
                rated.set(true);
                delta.set(None);
                begin();
            }
            return;
        }
        let r = rating.get_untracked();
        let th = theme.get_untracked();
        let seen_order = seen();
        let seen: std::collections::HashSet<&str> = seen_order.iter().map(String::as_str).collect();
        let themed = |p: &&Puzzle<'static>| th.is_empty() || p.themes.contains(&th.as_str());
        // Never one far off the rating while a nearer one can come round again.
        const FAR: i32 = 600;
        let pick = [75, 150, 300, FAR].iter().find_map(|&w| {
            let pool: Vec<&Puzzle<'static>> = list
                .iter()
                .filter(|p| (p.rating as i32 - r).abs() <= w && !seen.contains(p.id))
                .filter(themed)
                .collect();
            (!pool.is_empty())
                .then(|| pool[(js_sys::Math::random() * pool.len() as f64) as usize % pool.len()])
        });
        let pick = match pick {
            Some(p) => Some(p),
            // None unseen with this theme among the puzzles loaded so far: fetch the rest
            // once, then try again.
            None if !th.is_empty()
                && !asked_all.get_value()
                && LOADED.with(|l| l.borrow().pool.0.iter().any(|b| b.is_none())) =>
            {
                asked_all.set_value(true);
                spawn_local(async move {
                    let every = (0..crate::services::assets::PUZZLE_BANDS.len()).collect();
                    if let Ok(more) = load_bands(every).await {
                        let _ = all.try_set(Some(Ok(more)));
                    }
                    // The page may have gone while the puzzles loaded.
                    if let Some(f) = next_again.try_get_value().flatten() {
                        f();
                    }
                });
                return;
            }
            // Every one with this theme near the rating seen lately (or offline with only
            // some bands): the one seen longest ago, near the rating; else the nearest.
            None => {
                let at: std::collections::HashMap<&str, usize> = seen_order
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (s.as_str(), i))
                    .collect();
                let age = |id: &str| at.get(id).copied().unwrap_or(0);
                list.iter().filter(themed).min_by_key(|p| {
                    let d = (p.rating as i32 - r).abs();
                    (d > FAR, age(p.id), d)
                })
            }
        };
        let Some(pick) = pick else {
            // No puzzle with this theme at all: back to every theme.
            if !th.is_empty() {
                theme.set(String::new());
                util::store_set("puz_theme", "");
                if let Some(f) = next_again.get_value() {
                    f();
                }
            }
            return;
        };
        mark_seen(pick.id);
        // Kept in this history entry, so coming Back (from Lichess, say) reopens it.
        util::history_set("pz", pick.id);
        util::history_set("pz_r", &pick.rating.to_string());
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

    next_again.set_value(Some(std::rc::Rc::new(next)));

    // Today's puzzle, already done: open it finished, solved or with the solution shown.
    let show_done = move || {
        let Some(won) = daily_done() else {
            return false;
        };
        let day = crate::pages::learn::local_day();
        daily_day.set(day);
        let Some(p) = all.with_untracked(|a| match a {
            Some(Ok(pool)) => daily_pick(pool, day),
            _ => None,
        }) else {
            return false;
        };
        let Some(mut r) = Run::new(&p) else {
            return false;
        };
        r.step = r.line.len();
        run.set(Some(r));
        rated.set(false);
        revisit.set(true);
        status.set(if won {
            Status::Solved
        } else {
            Status::Revealed
        });
        true
    };

    // Back on this history entry (from Lichess, say): the puzzle that was on the board.
    let restore = move || {
        let Some(id) = util::history_get("pz") else {
            return false;
        };
        let Some(p) = all.with_untracked(|a| match a {
            Some(Ok(pool)) => pool.iter().find(|p| p.id == id).cloned(),
            _ => None,
        }) else {
            return false;
        };
        delta.set(None);
        // Finished before leaving (solved, or the solution shown): shown finished again.
        let end = util::history_get("pz_end");
        let end = end.as_deref().and_then(|e| e.split_once(':'));
        if let (Some((how, _)), Some(mut r)) = (end.filter(|(_, e)| *e == p.id), Run::new(&p)) {
            token.update(|t| *t += 1);
            r.step = r.line.len();
            run.set(Some(r));
            rated.set(false);
            fresh.set(None);
            status.set(if how == "s" {
                Status::Solved
            } else {
                Status::Revealed
            });
            return true;
        }
        run.set(Run::new(&p));
        // Rated once only: a settled puzzle stays settled.
        rated.set(util::history_get("pz_done").as_deref() != Some(p.id));
        begin();
        true
    };

    // The first puzzle, once some are loaded (more arriving later doesn't skip it).
    let first_shown = StoredValue::new(false);
    Effect::new(move |_| {
        if matches!(all.get(), Some(Ok(_))) && !first_shown.get_value() {
            first_shown.set_value(true);
            if !(daily && show_done()) && !restore() {
                next();
            }
            fill_in_background(rating.get_untracked(), all);
        }
    });

    let play = move |m: shakmaty::Move| {
        let Some(r) = run.get_untracked() else { return };
        let (pos, _) = r.current();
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
            ended("s");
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

    // A promotion asks which piece (the puzzle may need a knight). The pick comes later:
    // by then the puzzle may have been skipped or shown solved, or the page left.
    let try_move = move |from: u8, to: u8| {
        let Some(r) = run.get_untracked() else { return };
        let t = token.get_untracked();
        choose_move(r.current().0, from, to, move |m| {
            if token.try_get_untracked() == Some(t)
                && status.try_get_untracked() == Some(Status::YourMove)
            {
                play(m);
            }
        });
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
        ended("r");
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
                premove: None,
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
        let (title, text, cls) = match status.get() {
            Status::Solved if daily && revisit.get() => (
                "Solved".to_string(),
                "Solved today. A new one comes tomorrow.".to_string(),
                "good",
            ),
            Status::Solved if daily => (
                "Solved!".to_string(),
                "That\u{2019}s today\u{2019}s puzzle done. A new one comes tomorrow.".to_string(),
                "good",
            ),
            Status::Revealed if daily => (
                "Solution".to_string(),
                "Here\u{2019}s how it goes. A new puzzle comes tomorrow.".to_string(),
                "",
            ),
            st => message(
                st,
                fresh.get(),
                delta.get(),
                hint.get(),
                side(),
                correct,
                coach_text(),
            ),
        };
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
                        <a href=format!("https://lichess.org/training/{}", p.id)>"Lichess #"{p.id}</a>
                    </div>
                    {done().then(|| view! { <div class="muted small">{p.themes.iter().map(|t| theme_label(t)).collect::<Vec<_>>().join(" · ")}</div> })}
                }
            })
        })
    };

    let more = move |_| crate::app::go(crate::app::Route::Puzzles);
    let one_tap = double_tap_guard();
    let toolbar = move || {
        match status.get() {
        Status::Wrong if daily => view! {
            <button class="pz-tool" on:click=move |_| reveal()><span class="pz-tool-ico"><Ico name="eye"/></span>"Solution"</button>
            <button class="btn pz-retry" on:click=move |_| begin()><Ico name="restart"/>"Retry"</button>
        }
        .into_any(),
        Status::Solved | Status::Revealed if daily => view! {
            <button class="pz-tool" on:click=move |_| begin()><span class="pz-tool-ico"><Ico name="restart"/></span>"Again"</button>
            <button class="btn primary pz-next" on:click=more>"More puzzles"</button>
        }
        .into_any(),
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
            <button class="pz-tool" data-tap="hint" disabled={move || status.get() != Status::YourMove || hint.get() >= 2} on:click=move |_| use_hint()>
                <span class="pz-tool-ico" inner_html=crate::ui::icons::ui("bulb")></span>
                {move || match hint.get() { 0 => "Hint", 1 => "Show move", _ => "Hint used" }}
            </button>
            <button class="pz-tool" on:click=move |_| reveal()><span class="pz-tool-ico"><Ico name="eye"/></span>"Solution"</button>
            {(!daily).then(|| view! { <button class="pz-tool" on:click=move |_| next()><span class="pz-tool-ico"><Ico name="skip"/></span>"Skip"</button> })}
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
            <h1 class="visually-hidden">{if daily { "Daily puzzle" } else { "Puzzles" }}</h1>
            {move || match phase.get() {
                None => view! { <div class="loading-page"><div class="spinner"></div><p class="muted">"Loading puzzles…"</p></div> }.into_any(),
                Some(Err(e)) => view! {
                    <div class="empty"><p>{e}</p><button class="btn" on:click=move |_| reload()>"Retry"</button></div>
                }.into_any(),
                Some(Ok(_)) => view! {
                    <div class="pz-layout">
                        // data-step: line moves on the board (lets tests wait for a reply).
                        <div class="pz-main" data-step=move || run.with(|r| r.as_ref().map_or(0, |r| r.step))>
                            <div class="pz-live" aria-live="polite" aria-atomic="true">{bubble}</div>
                            <PlayBoard html=Signal::derive(board) flipped=black selected=selected lifted=lifted piece_at=piece_at on_square=tap side=Signal::derive(side)/>
                        </div>
                        <div class="panel pz-panel">
                            {daily.then(|| view! {
                                <div class="pz-status pz-daily-head">
                                    <div class="pz-rating">
                                        <span><span class="pz-daily-title">"Daily puzzle"</span><span class="pz-rating-lbl">{move || daily_date(daily_day.get())}" \u{b7} the same for everyone, unrated"</span></span>
                                        {move || (!revisit.get()).then(|| view! { <span class="pz-timer">{timer}</span> })}
                                    </div>
                                </div>
                            })}
                            {(!daily).then(|| view! {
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
                            })}
                            <div class="pz-toolbar" on:click:capture=one_tap>{toolbar}</div>
                            {info}
                            {(!daily).then(|| view! {
                                <label class="pz-theme">
                                    <span>"Theme"</span>
                                    <select on:change=move |ev| {
                                        let v = event_target_value(&ev);
                                        util::store_set("puz_theme", &v);
                                        theme.set(v);
                                        next();
                                    } prop:value=move || theme.get()>
                                        {THEMES.iter().map(|&(tag, label)| view! {
                                            <option value=tag>{label}</option>
                                        }).collect_view()}
                                    </select>
                                </label>
                                {move || {
                                    let now = rating.get();
                                    history.with(|h| (h.len() >= CHART_FROM && h.last() == Some(&now)).then(|| rating_chart(h)))
                                }}
                                {mistakes_link()}
                                <a class="pz-daily-link" href="#/puzzles/daily">
                                    <span>"Daily puzzle"</span>
                                    <span class="muted">{move || match done_today.get() {
                                        Some(true) => "Solved today",
                                        Some(false) => "Done today",
                                        None => "Not solved yet",
                                    }}</span>
                                </a>
                            })}
                            {(!daily).then(|| view! { <p class="muted small">"Puzzles are picked near your rating, which goes up when you solve one first time and down when you miss, use a hint or look at the solution. From the Lichess puzzle database (public domain)."</p> })}
                        </div>
                    </div>
                }.into_any(),
            }}
        </section>
    }
}

/// Rating changes kept for the chart, and how many it takes to draw one.
const HISTORY: usize = 60;
const CHART_FROM: usize = 5;

fn parse_ratings(s: &str) -> Vec<i32> {
    s.split(',').filter_map(|x| x.parse().ok()).collect()
}

fn format_ratings(h: &[i32]) -> String {
    h.iter().map(i32::to_string).collect::<Vec<_>>().join(",")
}

/// Adds the rating after a puzzle. It starts over when the rating moved some other way since
/// (another device's progress came in), so the line never joins two different runs.
fn add_rating(h: &mut Vec<i32>, before: i32, after: i32) {
    if h.last() != Some(&before) {
        *h = vec![before];
    }
    h.push(after);
    if h.len() > HISTORY {
        h.drain(..h.len() - HISTORY);
    }
}

/// The puzzle rating over the latest puzzles.
fn rating_chart(h: &[i32]) -> impl IntoView + use<> {
    let (lo, hi) = (*h.iter().min().unwrap_or(&0), *h.iter().max().unwrap_or(&0));
    // A few points up and down still looks like a few points.
    let span = (hi - lo).max(60) as f64;
    let mid = (hi + lo) as f64 / 2.0;
    let at = |i: usize, r: i32| {
        let x = i as f64 * 300.0 / (h.len() - 1).max(1) as f64;
        (x, 32.0 - (r as f64 - mid) / span * 52.0)
    };
    let line = h
        .iter()
        .enumerate()
        .map(|(i, &r)| {
            let (x, y) = at(i, r);
            format!("{}{x:.1} {y:.1}", if i == 0 { 'M' } else { 'L' })
        })
        .collect::<String>();
    let area = format!("{line}L300 64L0 64Z");
    let moved = h[h.len() - 1] - h[0];
    let change = match moved {
        0 => "level".to_string(),
        m if m > 0 => format!("up {m}"),
        m => format!("down {}", -m),
    };
    let n = h.len() - 1;
    view! {
        <figure class="pz-chart">
            <figcaption><b>{format!("Last {n} puzzles")}</b><span class="muted">{change}</span></figcaption>
            <svg viewBox="0 0 300 64" preserveAspectRatio="none" role="img" aria-label=format!("Rating between {lo} and {hi} over the last {n} puzzles")>
                <path class="pz-chart-area" d=area></path>
                <path class="pz-chart-line" d=line></path>
            </svg>
            <div class="pz-chart-ends muted small"><span>{format!("Low {lo}")}</span><span>{format!("High {hi}")}</span></div>
        </figure>
    }
}

/// "Your mistakes", once there are any.
fn mistakes_link() -> Option<impl IntoView> {
    let all = mine::deck();
    if all.is_empty() {
        return None;
    }
    let due = review_core::mistakes::due(&all, crate::pages::learn::today()).len();
    Some(view! {
        <a class="pz-daily-link" href="#/puzzles/mistakes">
            <span>"Your mistakes"</span>
            <span class="muted">{if due > 0 { format!("{due} to practise") } else { "All caught up".to_string() }}</span>
        </a>
    })
}

/// The daily puzzle's date for its heading, e.g. "17 December" (the puzzle changes at the
/// player's own midnight, so this is their local date).
fn daily_date(day: u32) -> String {
    // Local day numbers count local midnights as if they were UTC ones, so the date is
    // read back in UTC.
    let d = js_sys::Date::new(&((day as f64 + 0.5) * 86_400_000.0).into());
    let opts = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&opts, &"day".into(), &"numeric".into());
    let _ = js_sys::Reflect::set(&opts, &"month".into(), &"long".into());
    let _ = js_sys::Reflect::set(&opts, &"timeZone".into(), &"UTC".into());
    d.to_locale_date_string("en-GB", &opts).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rating_history() {
        let mut h = Vec::new();
        add_rating(&mut h, 800, 830);
        add_rating(&mut h, 830, 815);
        assert_eq!(h, [800, 830, 815]);
        // The rating changed elsewhere: a new line.
        add_rating(&mut h, 1200, 1210);
        assert_eq!(h, [1200, 1210]);
        assert_eq!(parse_ratings(&format_ratings(&h)), h);
        assert_eq!(parse_ratings(""), Vec::<i32>::new());
        for i in 0..100 {
            add_rating(&mut h, 1210 + i, 1211 + i);
        }
        assert_eq!((h.len(), h[HISTORY - 1]), (HISTORY, 1310));
    }
}
