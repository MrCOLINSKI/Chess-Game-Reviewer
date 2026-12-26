//! The courses block on the Openings page and one course's chapter list.
use super::{
    all_memory, chapter_key, course_index, due_count, lines_learned, memory, streak, today,
};
use crate::app::{go, Route};
use crate::services::assets::WithLines;
use crate::ui::board::{board_svg, BoardState};
use crate::ui::icons::Ico;
use leptos::prelude::*;
use review_core::course::{courses, Chapter, Memory, MAX_LEVEL};
use review_core::pgn::move_squares;
use shakmaty::Color;

pub(super) fn side_name(c: Color) -> &'static str {
    if c == Color::White {
        "White"
    } else {
        "Black"
    }
}

/// Where the chapter ends, as a small board.
pub(super) fn thumb(ch: &Chapter) -> String {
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
        premove: None,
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
    let n_due = due_count();
    let last = crate::util::store_get("crs_last").and_then(|k| {
        let (slug, i) = k.split_once('/')?;
        let ci = course_index(slug)?;
        let i: usize = i.parse().ok()?;
        courses()[ci].chapters.get(i).map(|_| (ci, i))
    });
    // The opening played most first; the traps, which are no opening, last.
    let mut order: Vec<_> = courses().iter().enumerate().collect();
    order.sort_by_key(|(_, c)| crate::pages::openings::popularity(&c.name));
    let cards = order
        .into_iter()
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
    // Lines played cleanly from memory at least once, from courses and the explorer.
    let mastered = lines_learned();
    view! {
        <div class="crs-top">
            {(st > 0 || mastered > 0).then(|| view! {
                <div class="crs-stats">
                    <span class="crs-stat" class:off={st == 0}><span class="crs-flame ico" inner_html=crate::ui::icons::ui("flame")></span><b>{st}</b>" day streak"</span>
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
                view! { <p class="muted small crs-how">"Pick a course: play a line step by step with arrows and the reason for each move, then play it from memory. Lines you know come back here for review after 1, 3, 7, 16 and 35 days."</p> }.into_any()
            }}
        </div>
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
                            <button class="btn" on:click=move |_| go(Route::Lesson(index, i, false))>"Learn"</button>
                            <button class="btn" on:click=move |_| go(Route::Lesson(index, i, true))>"Play from memory"</button>
                        </span>
                    </div>
                </div>
            }
        })
        .collect_view();
    // What to do next here: a line that's due, else the first new one.
    let mem: Vec<Option<Memory>> = (0..c.chapters.len())
        .map(|i| memory(&chapter_key(c, i)))
        .collect();
    let total = mem.len();
    let learned = mem.iter().flatten().filter(|m| m.level > 0).count();
    let due = mem.iter().position(|m| m.is_some_and(|m| m.is_due(t)));
    let unlearned = mem.iter().position(|m| m.is_none_or(|m| m.level == 0));
    let next = match (due, unlearned) {
        (Some(i), _) => Some((i, true, "Review")),
        (None, Some(i)) if learned == 0 && mem[i].is_none() => Some((i, false, "Start with")),
        // Seen but never played from memory: that comes next.
        (None, Some(i)) => Some((i, mem[i].is_some(), "Continue with")),
        (None, None) => None,
    };
    let next = next.map(|(i, drill, verb)| {
        view! {
            <button class="btn primary crs-go" on:click=move |_| go(Route::Lesson(index, i, drill))>
                <Ico name="book"/><span>{format!("{verb} {}", c.chapters[i].name)}</span>
            </button>
        }
    });
    view! {
        <section class="openings course-page">
            <button class="btn ghost back" on:click=move |_| crate::app::back_to(Route::Openings)><Ico name="back"/>"Openings"</button>
            <div class="crs-head">
                <h1>{c.name.clone()}</h1>
                <p class="op-desc">{c.blurb.clone()}</p>
                <div class="crs-progress crs-head-bar">
                    <span class="op-bar"><span style=format!("width:{}%", learned * 100 / total.max(1))></span></span>
                    <span class="muted small">{format!("{learned} of {total} lines learned")}</span>
                </div>
                {next}
                <p class="muted small">"Learn a line with the explanations, then play it from memory. Lines you play cleanly come back for review after 1, 3, 7, 16 and 35 days."</p>
            </div>
            <div class="crs-chs">{rows}</div>
            <WithLines><crate::pages::openings::CourseLines name=c.name.clone()/></WithLines>
        </section>
    }
    .into_any()
}

pub(super) fn plural(n: usize, w: &str) -> String {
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
