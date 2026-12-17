//! The review pages: jump to the next due line, or pick from every started line.
use super::courses::{side_name, thumb};
use super::drill::Src;
use super::{course_index, due_picked, today, tracked};
use crate::app::{go, Route};
use crate::ui::icons::Ico;
use leptos::prelude::*;
use review_core::course::{courses, Memory, MAX_LEVEL};

/// Sends the player to the next chapter due for review, or back to Openings.
#[component]
pub fn Review() -> impl IntoView {
    match due_picked().first() {
        Some(&src) => {
            crate::util::session_set("crs_review", "1");
            crate::util::replace_hash(&src.route(true).to_hash());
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
fn review_row(src: Src, m: Memory, t: u32) -> impl IntoView {
    // Rows are only built for lines that exist (see `ReviewList`).
    let ch = src.chapter().expect("line exists");
    let from = match src {
        Src::Course(ci, i) => format!("{} \u{b7} line {}", courses()[ci].name, i + 1),
        Src::Book(_) => src.label(),
    };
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
                <span class="muted small">{format!("{from} \u{b7} as {}", side_name(ch.side))}</span>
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
                    go(src.route(true));
                }>{label}</button>
                <button class="btn sm ghost" on:click=move |_| go(src.route(false))>"Learn again"</button>
            </div>
        </div>
    }
}

/// Every line you've started, grouped by when it's due: pick one, or review all due.
#[component]
pub fn ReviewList() -> impl IntoView {
    crate::util::session_set("crs_review", "");
    let t = today();
    // Every line opened at least once: course chapters in course order, then opening lines
    // learned from the explorer.
    let mut all: Vec<(Src, Memory)> = tracked()
        .into_iter()
        .filter(|(s, _)| s.chapter().is_some())
        .collect();
    all.sort_by_key(|(s, _)| match *s {
        Src::Course(c, i) => (0, c, i),
        Src::Book(i) => (1, i, 0),
    });
    let mut used: Vec<usize> = all
        .iter()
        .filter_map(|(s, _)| match *s {
            Src::Course(c, _) => Some(c),
            Src::Book(_) => None,
        })
        .collect();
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
        let mine: Vec<(Src, Memory)> = all
            .iter()
            .copied()
            .filter(|(s, _)| match (p, s) {
                (None, _) => true,
                (Some(x), Src::Course(c, _)) => x == *c,
                (Some(_), Src::Book(_)) => false,
            })
            .collect();
        let mut due_now: Vec<_> = mine.iter().copied().filter(|(_, m)| m.is_due(t)).collect();
        due_now.sort_by_key(|(_, m)| m.due);
        let mut later: Vec<_> = mine
            .iter()
            .copied()
            .filter(|(_, m)| m.level > 0 && !m.is_due(t))
            .collect();
        later.sort_by_key(|(_, m)| m.due);
        let fresh: Vec<_> = mine.iter().copied().filter(|(_, m)| m.level == 0).collect();
        let n = due_now.len();
        let section = move |title: String, note: &'static str, rows: Vec<(Src, Memory)>| {
            (!rows.is_empty()).then(|| {
                view! {
                    <h3 class="op-section">{title}</h3>
                    {(!note.is_empty()).then(|| view! { <p class="muted small rv-note">{note}</p> })}
                    <div class="rv-list">{rows.into_iter().map(|(s, m)| review_row(s, m, t)).collect_view()}</div>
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
