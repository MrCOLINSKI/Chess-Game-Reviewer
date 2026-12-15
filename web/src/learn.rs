//! Opening courses: learn a hand-written line move by move, then play it from memory.
//! Lines played cleanly come back for review after longer and longer gaps.
use crate::app::{go, Route};
use crate::board::{board_svg, piece_id_at, targets, BoardState, PlayBoard};
use crate::icons::Ico;
use crate::sound;
use leptos::prelude::*;
use review_core::course::{
    courses, format_memory, parse_memory, Chapter, Course, Memory, MAX_LEVEL,
};
use review_core::pgn::{move_number as move_label, move_squares};
use review_core::puzzle::move_between;
use shakmaty::fen::Fen;
use shakmaty::{Chess, Color, EnPassantMode, Move, Position};
use std::time::Duration;

const KEY: &str = "crs_mem";

pub fn today() -> u32 {
    (js_sys::Date::now() / 86_400_000.0).floor() as u32
}

pub fn chapter_key(c: &Course, i: usize) -> String {
    format!("{}/{i}", c.slug)
}

pub fn all_memory() -> Vec<(String, Memory)> {
    crate::util::store_get(KEY)
        .map(|s| parse_memory(&s))
        .unwrap_or_default()
}

/// The chapter's review state; `None` if it was never opened.
pub fn memory(key: &str) -> Option<Memory> {
    all_memory()
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, m)| m)
}

fn save(key: &str, m: Memory) {
    let mut all = all_memory();
    match all.iter_mut().find(|(k, _)| k == key) {
        Some((_, old)) => *old = m,
        None => all.push((key.to_string(), m)),
    }
    crate::util::store_set(KEY, &format_memory(&all));
}

/// The chapters due today in the course picked on the review page (all if none).
fn due_picked() -> Vec<(usize, usize)> {
    let pick = crate::util::session_get("crs_filter").and_then(|s| course_index(&s));
    due()
        .into_iter()
        .filter(|(ci, _)| pick.is_none_or(|p| p == *ci))
        .collect()
}

/// Every chapter due for review today: (course, chapter).
pub fn due() -> Vec<(usize, usize)> {
    let mem = all_memory();
    let t = today();
    courses()
        .iter()
        .enumerate()
        .flat_map(|(ci, c)| (0..c.chapters.len()).map(move |i| (ci, i, chapter_key(c, i))))
        .filter(|(_, _, k)| mem.iter().any(|(mk, m)| mk == k && m.is_due(t)))
        .map(|(ci, i, _)| (ci, i))
        .collect()
}

/// Days in a row with at least one line played from memory: (last day, count).
fn streak_raw() -> (u32, u32) {
    crate::util::store_get("crs_streak")
        .and_then(|s| {
            let (d, n) = s.split_once(':')?;
            Some((d.parse().ok()?, n.parse().ok()?))
        })
        .unwrap_or((0, 0))
}

/// The current streak; 0 once a day has been missed.
pub fn streak() -> u32 {
    let (d, n) = streak_raw();
    if d + 1 >= today() {
        n
    } else {
        0
    }
}

fn bump_streak() -> u32 {
    let t = today();
    let (d, n) = streak_raw();
    let n = if d == t {
        n
    } else if d + 1 == t {
        n + 1
    } else {
        1
    };
    crate::util::store_set("crs_streak", &format!("{t}:{n}"));
    n
}

pub fn course_index(slug: &str) -> Option<usize> {
    courses().iter().position(|c| c.slug == slug)
}

fn side_name(c: Color) -> &'static str {
    if c == Color::White {
        "White"
    } else {
        "Black"
    }
}

/// Where the chapter ends, as a small board.
fn thumb(ch: &Chapter) -> String {
    let last = ch.steps.last().map(|s| move_squares(&s.mv));
    board_svg(&BoardState {
        pos: ch.positions.last().unwrap_or(&ch.positions[0]),
        flipped: ch.side == Color::Black,
        last,
        badge: None,
        arrow: None,
        slide: false,
        selected: None,
        targets: &[],
        verdict: None,
        lifted: None,
        hint: None,
    })
}

/// One short status for a chapter: (label, css class).
fn status(m: Option<Memory>, t: u32) -> (String, &'static str) {
    match m {
        None => ("New".into(), "new"),
        Some(m) if m.level == 0 => ("Seen · drill it".into(), "seen"),
        Some(m) if m.is_due(t) => ("Review now".into(), "due"),
        Some(m) if m.level >= MAX_LEVEL => ("Mastered".into(), "done"),
        Some(m) => {
            let d = m.due.saturating_sub(t);
            (
                format!("Review in {d} day{}", if d == 1 { "" } else { "s" }),
                "done",
            )
        }
    }
}

/// Courses block for the top of the Openings page.
pub fn courses_section() -> impl IntoView {
    let mem = all_memory();
    let t = today();
    let n_due = due().len();
    let last = crate::util::store_get("crs_last").and_then(|k| {
        let (slug, i) = k.split_once('/')?;
        let ci = course_index(slug)?;
        let i: usize = i.parse().ok()?;
        courses()[ci].chapters.get(i).map(|_| (ci, i))
    });
    let cards = courses()
        .iter()
        .enumerate()
        .map(|(ci, c)| {
            let total = c.chapters.len();
            let keys: Vec<String> = (0..total).map(|i| chapter_key(c, i)).collect();
            let got = |pred: &dyn Fn(&Memory) -> bool| {
                keys.iter()
                    .filter(|k| mem.iter().any(|(mk, m)| mk == *k && pred(m)))
                    .count()
            };
            let drilled = got(&|m| m.level > 0);
            let due_here = got(&|m| m.is_due(t));
            let side = match c.side() {
                Some(s) => side_name(s),
                None => "Both sides",
            };
            view! {
                <button class="crs-card" on:click=move |_| go(Route::Course(ci))>
                    <div class="op-thumb" inner_html=thumb(&c.chapters[0])></div>
                    <div class="crs-card-text">
                        <span class="crs-card-top">
                            <span class="crs-side" class:black={side == "Black"} class:both={side == "Both sides"}>{side}</span>
                            {(due_here > 0).then(|| view! { <span class="crs-pill due">{format!("{due_here} to review")}</span> })}
                        </span>
                        <span class="op-card-name">{c.name.clone()}</span>
                        <span class="op-blurb">{c.blurb.clone()}</span>
                        <span class="crs-progress">
                            <span class="op-bar"><span style=format!("width:{}%", drilled * 100 / total.max(1))></span></span>
                            <span class="muted small">{format!("{drilled}/{total} lines")}</span>
                        </span>
                    </div>
                </button>
            }
        })
        .collect_view();
    let st = streak();
    // Lines played cleanly from memory at least once.
    let mastered = all_memory().iter().filter(|(_, m)| m.level >= 1).count();
    view! {
        <div class="crs-top">
            {(st > 0 || mastered > 0).then(|| view! {
                <div class="crs-stats">
                    <span class="crs-stat" class:off={st == 0}><span class="crs-flame ico" inner_html=crate::icons::ui("flame")></span><b>{st}</b>" day streak"</span>
                    <span class="crs-stat"><b>{mastered}</b>{if mastered == 1 { " line learned" } else { " lines learned" }}</span>
                </div>
            })}
            {last.map(|(ci, i)| {
                let c = &courses()[ci];
                let ch = &c.chapters[i];
                view! {
                    <button class="crs-continue" on:click=move |_| go(Route::Lesson(ci, i, false))>
                        <span class="muted small">"Continue"</span>
                        <b>{c.name.clone()}</b>
                        <span class="small">{ch.name.clone()}</span>
                    </button>
                }
            })}
            {if n_due > 0 {
                view! {
                    <button class="crs-review has" on:click=move |_| go(Route::ReviewDue)>
                        <span class="crs-review-n">{n_due}</span>
                        <span>{format!("line{} to review today", if n_due == 1 { "" } else { "s" })}</span>
                    </button>
                }.into_any()
            } else if !mem.is_empty() {
                view! {
                    <button class="crs-review open" on:click=move |_| go(Route::ReviewDue)>
                        <span class="crs-review-n">"0"</span>
                        <span>"due today \u{b7} see all your lines"</span>
                    </button>
                }.into_any()
            } else {
                view! { <p class="muted small crs-how">"Pick a course: watch a line move by move, play it with arrows to guide you, then play it from memory. Lines you know come back here for review after 1, 3, 7, 16 and 35 days."</p> }.into_any()
            }}
        </div>
        <h3 class="op-section">"Courses"</h3>
        <div class="crs-grid">{cards}</div>
    }
}

#[component]
pub fn CoursePage(index: usize) -> impl IntoView {
    crate::util::session_set("crs_review", "");
    let Some(c) = courses().get(index) else {
        return view! { <div class="empty"><p>"That course doesn\u{2019}t exist."</p></div> }
            .into_any();
    };
    let t = today();
    let rows = c
        .chapters
        .iter()
        .enumerate()
        .map(|(i, ch)| {
            let m = memory(&chapter_key(c, i));
            let (label, cls) = status(m, t);
            let fresh = m.is_none();
            let moves = ch.my_moves();
            view! {
                <div class="crs-ch">
                    <div class="op-thumb" inner_html=thumb(ch)></div>
                    <div class="crs-ch-text">
                        <span class="crs-ch-top">
                            <span class="muted small">{format!("Line {} · {} as {}", i + 1, plural(moves, "move"), side_name(ch.side))}</span>
                            <span class=format!("crs-pill {cls}")>{label}</span>
                        </span>
                        <b class="crs-ch-name">{ch.name.clone()}</b>
                        <span class="op-blurb">{ch.intro.clone()}</span>
                        <span class="crs-ch-moves op-moves">{numbered(ch)}</span>
                        <span class="row crs-ch-btns">
                            <button class="btn" class:primary=fresh on:click=move |_| go(Route::Lesson(index, i, false))>"Learn"</button>
                            <button class="btn" class:primary=!fresh on:click=move |_| go(Route::Lesson(index, i, true))>"Play from memory"</button>
                        </span>
                    </div>
                </div>
            }
        })
        .collect_view();
    view! {
        <section class="openings course-page">
            <button class="btn ghost back" on:click=move |_| go(Route::Openings)><Ico name="back"/>"Openings"</button>
            <div class="crs-head">
                <h1>{c.name.clone()}</h1>
                <p class="op-desc">{c.blurb.clone()}</p>
                <p class="muted small">"Learn a line with the explanations, then play it from memory. Lines you play cleanly come back for review after 1, 3, 7, 16 and 35 days."</p>
            </div>
            <div class="crs-chs">{rows}</div>
        </section>
    }
    .into_any()
}

fn plural(n: usize, w: &str) -> String {
    format!("{n} {w}{}", if n == 1 { "" } else { "s" })
}

fn numbered(ch: &Chapter) -> String {
    ch.steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if i % 2 == 0 {
                format!("{}. {}", i / 2 + 1, s.san)
            } else {
                s.san.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Sends the player to the next chapter due for review, or back to Openings.
#[component]
pub fn Review() -> impl IntoView {
    match due_picked().first() {
        Some(&(ci, i)) => {
            crate::util::session_set("crs_review", "1");
            crate::util::replace_hash(&Route::Lesson(ci, i, true).to_hash());
            view! { <div class="loading-page"><div class="spinner"></div></div> }.into_any()
        }
        None => {
            crate::util::replace_hash(&Route::ReviewDue.to_hash());
            view! { <div class="loading-page"><div class="spinner"></div></div> }.into_any()
        }
    }
}

fn in_days(n: u32) -> String {
    match n {
        0 => "today".into(),
        1 => "tomorrow".into(),
        n => format!("in {n} days"),
    }
}

/// One line on the review page: where it's from, when it's due, its level, and buttons.
fn review_row(ci: usize, i: usize, m: Memory, t: u32) -> impl IntoView {
    let c = &courses()[ci];
    let ch = &c.chapters[i];
    let (when, cls, label) = if m.level == 0 {
        (
            "Not played from memory yet".to_string(),
            "seen",
            "Play from memory",
        )
    } else if m.is_due(t) {
        let late = t - m.due;
        let when = match late {
            0 => "Due today".to_string(),
            1 => "Due since yesterday".to_string(),
            2..=30 => format!("Due {late} days ago"),
            _ => "Overdue".to_string(),
        };
        (when, "due", "Review")
    } else {
        (
            format!("Next review {}", in_days(m.due - t)),
            "done",
            "Practise now",
        )
    };
    let level = (1..=MAX_LEVEL)
        .map(|l| view! { <span class="rv-dot" class:on={l <= m.level}></span> })
        .collect_view();
    let due = cls == "due";
    view! {
        <div class="rv-row" class:due=due>
            <div class="op-thumb" inner_html=thumb(ch)></div>
            <div class="rv-text">
                <span class="muted small">{format!("{} \u{b7} line {} \u{b7} as {}", c.name, i + 1, side_name(ch.side))}</span>
                <b class="rv-name">{ch.name.clone()}</b>
                <span class="rv-meta">
                    <span class=format!("crs-pill {cls}")>{when}</span>
                    <span class="rv-level" title=format!("Level {} of {MAX_LEVEL}", m.level)
                        aria-label=format!("Level {} of {MAX_LEVEL}", m.level)>{level}</span>
                </span>
            </div>
            <div class="rv-btns">
                <button class="btn sm" class:primary=due on:click=move |_| {
                    crate::util::session_set("crs_review", "pick");
                    go(Route::Lesson(ci, i, true));
                }>{label}</button>
                <button class="btn sm ghost" on:click=move |_| go(Route::Lesson(ci, i, false))>"Learn again"</button>
            </div>
        </div>
    }
}

/// Every line you've started, grouped by when it's due: pick one, or review all due.
#[component]
pub fn ReviewList() -> impl IntoView {
    crate::util::session_set("crs_review", "");
    let t = today();
    let mem = all_memory();
    // (course, chapter, memory) for every line opened at least once.
    let all: Vec<(usize, usize, Memory)> = courses()
        .iter()
        .enumerate()
        .flat_map(|(ci, c)| (0..c.chapters.len()).map(move |i| (ci, i, chapter_key(c, i))))
        .filter_map(|(ci, i, k)| {
            mem.iter()
                .find(|(mk, _)| *mk == k)
                .map(|(_, m)| (ci, i, *m))
        })
        .collect();
    let mut used: Vec<usize> = all.iter().map(|(ci, _, _)| *ci).collect();
    used.dedup();
    let pick = RwSignal::new(
        crate::util::session_get("crs_filter")
            .and_then(|s| course_index(&s))
            .filter(|c| used.contains(c)),
    );
    Effect::new(move |_| {
        let slug = pick
            .get()
            .map(|c| courses()[c].slug.clone())
            .unwrap_or_default();
        crate::util::session_set("crs_filter", &slug);
    });
    if all.is_empty() {
        return view! {
            <section class="openings review-list">
                <button class="btn ghost back" on:click=move |_| go(Route::Openings)><Ico name="back"/>"Openings"</button>
                <h1>"Your lines"</h1>
                <div class="empty">
                    <p>"No lines yet. Open a course, learn a line and play it from memory: it shows up here with its next review."</p>
                    <button class="btn primary" on:click=move |_| go(Route::Openings)>"Pick a course"</button>
                </div>
            </section>
        }
        .into_any();
    }

    let body = move || {
        let p = pick.get();
        let mine: Vec<(usize, usize, Memory)> = all
            .iter()
            .copied()
            .filter(|(ci, _, _)| p.is_none_or(|x| x == *ci))
            .collect();
        let mut due_now: Vec<_> = mine
            .iter()
            .copied()
            .filter(|(_, _, m)| m.is_due(t))
            .collect();
        due_now.sort_by_key(|(_, _, m)| m.due);
        let mut later: Vec<_> = mine
            .iter()
            .copied()
            .filter(|(_, _, m)| m.level > 0 && !m.is_due(t))
            .collect();
        later.sort_by_key(|(_, _, m)| m.due);
        let fresh: Vec<_> = mine
            .iter()
            .copied()
            .filter(|(_, _, m)| m.level == 0)
            .collect();
        let n = due_now.len();
        let section = move |title: String,
                            note: &'static str,
                            rows: Vec<(usize, usize, Memory)>| {
            (!rows.is_empty()).then(|| {
                view! {
                    <h3 class="op-section">{title}</h3>
                    {(!note.is_empty()).then(|| view! { <p class="muted small rv-note">{note}</p> })}
                    <div class="rv-list">{rows.into_iter().map(|(ci, i, m)| review_row(ci, i, m, t)).collect_view()}</div>
                }
            })
        };
        view! {
            {if n > 0 {
                view! {
                    <button class="crs-review has rv-all" on:click=move |_| {
                        crate::util::session_set("crs_review", "1");
                        go(Route::ReviewNext);
                    }>
                        <span class="crs-review-n">{n}</span>
                        <span>{if n == 1 { "line due \u{b7} review it now".to_string() } else { "lines due \u{b7} review them one after another".to_string() }}</span>
                    </button>
                }.into_any()
            } else {
                view! { <p class="rv-caught">"All caught up: nothing due today. You can still practise any line below."</p> }.into_any()
            }}
            {section(format!("Due today ({n})"), "", due_now)}
            {section(
                format!("Coming up ({})", later.len()),
                "Played cleanly from memory. They come back after 1, 3, 7, 16 and 35 days; practising early is fine.",
                later,
            )}
            {section(
                format!("Not played from memory yet ({})", fresh.len()),
                "Play one from memory once to start its reviews.",
                fresh,
            )}
        }
    };
    view! {
        <section class="openings review-list">
            <button class="btn ghost back" on:click=move |_| go(Route::Openings)><Ico name="back"/>"Openings"</button>
            <h1>"Your lines"</h1>
            {(used.len() > 1).then(|| view! {
                <div class="site-pick rv-filter" role="group" aria-label="Course">
                    <button type="button" class="site-opt" class:active=move || pick.get().is_none()
                        on:click=move |_| pick.set(None)>"All courses"</button>
                    {used.iter().map(|&ci| view! {
                        <button type="button" class="site-opt" class:active=move || pick.get() == Some(ci)
                            on:click=move |_| pick.set(Some(ci))>{courses()[ci].name.clone()}</button>
                    }).collect_view()}
                </div>
            })}
            {body}
        </section>
    }
    .into_any()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    /// Walkthrough: step through the line (Next/Back or auto), each move explained.
    Watch,
    /// Guided: arrows show each move, with the reason.
    Learn,
    /// From memory: no arrows; mistakes count.
    Drill,
    /// Finished; `Lesson::result` says how a drill went.
    Done,
    /// Playing on from the end of the line against Stockfish.
    Play,
}

use crate::engine::{level_label, DEFAULT_LEVEL, LEVELS as ELOS};

/// Everything the auto-reply loop needs (all Copy).
#[derive(Clone, Copy)]
struct Ctx {
    ch: &'static Chapter,
    src: Src,
    ply: RwSignal<usize>,
    phase: RwSignal<Phase>,
    /// Phase the lesson finished from.
    finished: RwSignal<Phase>,
    token: RwSignal<u32>,
    mistakes: RwSignal<u32>,
    result: RwSignal<Option<Memory>>,
    /// Day streak after this drill, when it moved.
    streak: RwSignal<u32>,
}

/// Plays the other side's moves until it's the learner's turn; finishes at the end.
fn reply(x: Ctx) {
    let p = x.ply.get_untracked();
    let n = x.ch.steps.len();
    if p >= n {
        finish(x);
        return;
    }
    if x.ch.turn(p) == x.ch.side {
        return;
    }
    let t = x.token.get_untracked();
    let ms = if x.phase.get_untracked() != Phase::Drill {
        900
    } else {
        500
    };
    set_timeout(
        move || {
            if x.token.try_get_untracked() == Some(t) {
                x.ply.set(p + 1);
                reply(x);
            }
        },
        Duration::from_millis(ms),
    );
}

fn finish(x: Ctx) {
    let key = x.src.key();
    let ph = x.phase.get_untracked();
    match ph {
        Phase::Learn => {
            if memory(&key).is_none() {
                save(&key, Memory::default());
            }
            x.result.set(None);
        }
        Phase::Drill => {
            let m = memory(&key)
                .unwrap_or_default()
                .after_drill(x.mistakes.get_untracked(), today());
            save(&key, m);
            if let Src::Book(i) = x.src {
                if x.mistakes.get_untracked() == 0 {
                    crate::openings::mark_learned(i);
                }
            }
            x.result.set(Some(m));
            x.streak.set(bump_streak());
        }
        Phase::Watch | Phase::Done | Phase::Play => return,
    }
    x.finished.set(ph);
    x.phase.set(Phase::Done);
    set_timeout(|| sound::play("solved"), Duration::from_millis(250));
}

/// Pause between moves when the walkthrough plays itself.
const WATCH_MS: u64 = 2000;

/// Walkthrough autoplay: both sides' moves, one every 2 s while
/// `auto` is on.
fn auto_step(x: Ctx, auto: RwSignal<bool>) {
    let t = x.token.get_untracked();
    set_timeout(
        move || {
            if x.token.try_get_untracked() != Some(t)
                || !auto.get_untracked()
                || x.phase.get_untracked() != Phase::Watch
            {
                return;
            }
            let p = x.ply.get_untracked();
            if p < x.ch.steps.len() {
                x.ply.set(p + 1);
            }
            if p + 1 >= x.ch.steps.len() {
                auto.set(false);
            } else {
                auto_step(x, auto);
            }
        },
        Duration::from_millis(WATCH_MS),
    );
}

/// Where a lesson's line comes from: a chapter of a hand-written course, or any book line.
#[derive(Clone, Copy, PartialEq)]
enum Src {
    Course(usize, usize),
    Book(usize),
}

impl Src {
    fn key(self) -> String {
        match self {
            Src::Course(c, i) => chapter_key(&courses()[c], i),
            Src::Book(i) => format!("book/{i}"),
        }
    }
    /// Title line above the lesson: the course, or the opening family.
    fn label(self) -> String {
        match self {
            Src::Course(c, _) => courses()[c].name.clone(),
            Src::Book(i) => review_core::book::lines()[i].family().to_string(),
        }
    }
    fn back(self) -> Route {
        match self {
            Src::Course(c, _) => Route::Course(c),
            Src::Book(i) => Route::Opening(i, false),
        }
    }
}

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

fn lesson(src: Src, ch: &'static Chapter, drill: bool) -> AnyView {
    let mode = crate::util::session_get("crs_review").unwrap_or_default();
    // Working through the due lines ("1"), or one line picked on the review page ("pick").
    let reviewing = matches!(src, Src::Course(..)) && mode == "1";
    let picked = matches!(src, Src::Course(..)) && mode == "pick";
    let n = ch.steps.len();
    let side = ch.side;
    let total_mine = ch.my_moves();

    let ply = RwSignal::new(0usize);
    let phase = RwSignal::new(if drill { Phase::Drill } else { Phase::Watch });
    let auto = RwSignal::new(false);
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
        auto.set(false);
        ply.set(0);
        if p == Phase::Watch {
            // The walkthrough plays itself; Pause, Back and Next take over at any time.
            auto.set(true);
            auto_step(x, auto);
        } else {
            reply(x);
        }
    };
    // Walkthrough stepping (buttons and arrow keys).
    let watch_step = move |d: i32| {
        if phase.get_untracked() != Phase::Watch {
            return;
        }
        // Steps over your own moves: the opponent's replies play themselves.
        let p = ply.get_untracked();
        let to = if d > 0 {
            (p < n).then_some(p + 1)
        } else {
            (0..p).rev().find(|&q| ch.turn(q) == side)
        };
        if let Some(q) = to {
            token.update(|t| *t += 1);
            verdict.set(None);
            selected.set(None);
            ply.set(q);
            if d > 0 {
                reply(x);
            }
        }
    };
    let toggle_auto = move || {
        if auto.get_untracked() {
            auto.set(false);
            return;
        }
        if ply.get_untracked() >= n {
            ply.set(0);
        }
        token.update(|t| *t += 1);
        auto.set(true);
        auto_step(x, auto);
    };
    let kb = window_event_listener(leptos::ev::keydown, move |ev| {
        if phase.get_untracked() != Phase::Watch {
            return;
        }
        match ev.key().as_str() {
            "ArrowRight" => {
                ev.prevent_default();
                auto.set(false);
                watch_step(1);
            }
            "ArrowLeft" => {
                ev.prevent_default();
                auto.set(false);
                watch_step(-1);
            }
            _ => {}
        }
    });
    on_cleanup(move || kb.remove());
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
            let res = crate::engine::play(&fen, strength).await;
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
        // In the walkthrough you can play your shown move yourself; the reply then plays itself.
        let watching = ph == Phase::Watch;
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
                if watching {
                    if mv == expected {
                        auto.set(false);
                        token.update(|t| *t += 1);
                        verdict.set(None);
                        ply.set(p + 1);
                        reply(x);
                    } else {
                        verdict.set(Some((sq, false)));
                        sound::play("wrong");
                    }
                    return;
                }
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
        let show_arrow = ((ph == Phase::Learn || (ph == Phase::Drill && hint.get()))
            && p < n
            && ch.turn(p) == side)
            || (ph == Phase::Watch && p < n);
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
        if ph == Phase::Watch {
            if p >= n {
                return (
                    "That\u{2019}s the whole line".into(),
                    format!(
                        "Now play it yourself as {}, one move at a time. Arrows show the way.",
                        side_name(side)
                    ),
                    "good",
                );
            }
            if verdict.get().is_some() {
                return ("Not that one. Follow the arrow.".into(), note_for(p), "bad");
            }
            let who = if ch.turn(p) == side {
                "You play"
            } else {
                "They play"
            };
            let mut text = note_for(p);
            // Paused: the learner can step on, or play their move themselves.
            if !auto.get() && ch.turn(p) == side && done_mine() == 0 {
                text.push_str(" Make the move on the board, or press Auto.");
            }
            return (
                format!("{who} {} {}", move_label(p), ch.steps[p].san),
                text,
                "learn",
            );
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
            <button class="pz-tool" on:click=move |_| start_play()><span class="pz-tool-ico" inner_html=crate::icons::piece("wn")></span>"Play on"</button>
        }
    };

    let toolbar = move || {
        match phase.get() {
        Phase::Watch if ply.get() >= n => view! {
            <button class="pz-tool" on:click=move |_| start(Phase::Watch)><span class="pz-tool-ico"><Ico name="restart"/></span>"Watch again"</button>
            <button class="pz-tool pz-next primary-tool" on:click=move |_| start(Phase::Learn)>"Play it step by step"<Ico name="next"/></button>
        }.into_any(),
        Phase::Watch => view! {
            <button class="pz-tool" title="Previous move (←)" disabled=move || { let p = ply.get(); !(0..p).any(|q| ch.turn(q) == side) } on:click=move |_| { auto.set(false); watch_step(-1) }><span class="pz-tool-ico"><Ico name="back"/></span>"Back"</button>
            <button class="pz-tool" title="Play the line by itself" aria-pressed=move || auto.get().to_string() on:click=move |_| toggle_auto()>
                {move || if auto.get() {
                    view! { <span class="pz-tool-ico"><Ico name="pause"/></span>"Pause" }.into_any()
                } else {
                    view! { <span class="pz-tool-ico"><Ico name="play"/></span>"Auto" }.into_any()
                }}
            </button>
            <button class="pz-tool" title="Skip the walkthrough" on:click=move |_| start(Phase::Learn)><span class="pz-tool-ico"><Ico name="skip"/></span>"Skip"</button>
        }.into_any(),
        Phase::Learn => view! {
            <button class="pz-tool" on:click=move |_| start(Phase::Watch)><span class="pz-tool-ico"><Ico name="book"/></span>"Watch"</button>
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
                    <button class="pz-tool" on:click=move |_| start(Phase::Watch)><span class="pz-tool-ico"><Ico name="book"/></span>"Watch again"</button>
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
                view! {
                    <button class="pz-tool" on:click=move |_| start(Phase::Learn)><span class="pz-tool-ico"><Ico name="book"/></span>"Show me"</button>
                    {play_on()}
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
                        Phase::Watch => format!("{} · walkthrough · you play {}", src.label(), side_name(side)),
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
                {[(Phase::Watch, "Watch"), (Phase::Learn, "Step by step"), (Phase::Drill, "From memory")].into_iter().enumerate().map(|(i, (st, label))| {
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
                                        "bad" => Some(view! { <span class="pz-ico bad" inner_html=crate::icons::ui("cross")></span> }.into_any()),
                                        "good" => Some(view! { <span class="pz-ico good" inner_html=crate::icons::ui("check")></span> }.into_any()),
                                        "learn" => Some(view! { <span class="pz-ico learn" inner_html=crate::icons::ui("next")></span> }.into_any()),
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

/// Position of a phase in the Watch → Step by step → From memory strip.
fn stage_rank(p: Phase) -> usize {
    match p {
        Phase::Watch => 0,
        Phase::Learn => 1,
        _ => 2,
    }
}

fn turn_of(pos: &Chess) -> Color {
    shakmaty::Position::turn(pos)
}

/// A one-off burst of paper over the board for a perfect run.
fn confetti() -> impl IntoView {
    const COLORS: [&str; 5] = ["#2f7d5b", "#d9a22a", "#e06c4f", "#4a7fc1", "#9b6bc9"];
    let bits = (0..36)
        .map(|i| {
            let r = js_sys::Math::random;
            let style = format!(
                "left:{:.0}%;background:{};animation-delay:{:.2}s;--dx:{:.0}px;--rot:{:.0}deg;width:{:.0}px",
                r() * 100.0,
                COLORS[i % COLORS.len()],
                r() * 0.35,
                (r() - 0.5) * 140.0,
                r() * 720.0 - 360.0,
                6.0 + r() * 5.0,
            );
            view! { <i style=style></i> }
        })
        .collect_view();
    view! { <div class="confetti" aria-hidden="true">{bits}</div> }
}
