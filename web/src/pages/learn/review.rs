//! The review pages: jump to the next due line, or pick from every started line.
use super::courses::{side_name, thumb};
use super::drill::Src;
use super::{due_picked, today, tracked};
use crate::app::{go, Route};
use crate::ui::icons::Ico;
use leptos::prelude::*;
use review_core::course::{courses, Memory, MAX_LEVEL};

/// Lines in one review session; the rest wait for the next one.
const SESSION: usize = 5;

/// Sends the player to the next chapter due for review, or back to the list once the
/// session's lines are done.
#[component]
pub fn Review() -> impl IntoView {
    use crate::util::{session_get, session_set};
    // Lines left in this session; none set means every due line.
    let left = session_get("crs_left").and_then(|v| v.parse::<usize>().ok());
    match due_picked().first() {
        Some(&src) if left != Some(0) => {
            if let Some(l) = left {
                session_set("crs_left", &(l - 1).to_string());
            }
            session_set("crs_review", "1");
            crate::util::replace_hash(&src.route(true).to_hash());
        }
        _ => {
            if left.is_some() {
                session_set("crs_finished", "1");
            }
            session_set("crs_left", "");
            session_set("crs_review", "");
            crate::util::replace_hash(&Route::ReviewDue.to_hash());
        }
    }
    view! { <div class="loading-page"><div class="spinner"></div></div> }
}

/// Starts a review session of `n` lines (all due lines when `n` is None).
fn start_session(n: Option<usize>) {
    crate::util::session_set("crs_left", &n.map(|n| n.to_string()).unwrap_or_default());
    crate::util::session_set("crs_review", "1");
    go(Route::ReviewNext);
}

fn in_days(n: u32) -> String {
    match n {
        0 => "today".into(),
        1 => "tomorrow".into(),
        n => format!("in {n} days"),
    }
}

/// Short day name for a day number (days since 1970-01-01, a Thursday).
fn weekday(day: u32) -> &'static str {
    ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][(day % 7) as usize]
}

/// One line: whole row plays it (a review when due), with a small button to learn it again.
fn line_row(src: Src, m: Memory, t: u32) -> impl IntoView {
    // Rows are only built for lines that exist (see `ReviewList`).
    let ch = src.chapter().expect("line exists");
    let (when, cls) = if m.level == 0 {
        ("Play it from memory once".to_string(), "seen")
    } else if m.is_due(t) {
        let late = t - m.due;
        let when = match late {
            0 => "Due today".to_string(),
            1 => "Due since yesterday".to_string(),
            2..=30 => format!("Due {late} days ago"),
            _ => "Overdue".to_string(),
        };
        (when, "due")
    } else if m.level >= MAX_LEVEL {
        (
            format!("Mastered \u{b7} back {}", in_days(m.due - t)),
            "done",
        )
    } else {
        (format!("Back {}", in_days(m.due - t)), "done")
    };
    let level = (1..=MAX_LEVEL)
        .map(|l| view! { <span class="rv-dot" class:on={l <= m.level}></span> })
        .collect_view();
    let play = move |_| {
        crate::util::session_set("crs_review", "pick");
        go(src.route(true));
    };
    view! {
        <div class=format!("rv-line {cls}")>
            <button class="rv-play" on:click=play title="Play from memory">
                <span class="rv-state" aria-hidden="true"></span>
                <span class="rv-line-text">
                    <b>{ch.name.clone()}</b>
                    <span class="muted">{when}</span>
                </span>
                <span class="rv-level" title=format!("Level {} of {MAX_LEVEL}", m.level)
                    aria-label=format!("Level {} of {MAX_LEVEL}", m.level)>{level}</span>
            </button>
            <button class="rv-learn" title="Learn it again, step by step" aria-label=format!("Learn {} again", ch.name)
                on:click=move |_| go(src.route(false)) inner_html=crate::ui::icons::ui("book")></button>
        </div>
    }
}

/// Every line you've started: a short review session on top, the week ahead, then the
/// lines by course (courses with nothing due stay folded).
#[component]
pub fn ReviewList() -> impl IntoView {
    use crate::util::{session_get, session_set};
    let finished = session_get("crs_finished").as_deref() == Some("1");
    session_set("crs_finished", "");
    session_set("crs_review", "");
    session_set("crs_left", "");
    session_set("crs_filter", "");
    let t = today();
    let mut all: Vec<(Src, Memory)> = tracked()
        .into_iter()
        .filter(|(s, _)| s.chapter().is_some())
        .collect();
    all.sort_by_key(|(s, _)| match *s {
        Src::Course(c, i) => (0, c, i),
        Src::Book(i) => (1, i, 0),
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

    let mut due: Vec<(Src, Memory)> = all.iter().copied().filter(|(_, m)| m.is_due(t)).collect();
    due.sort_by_key(|(_, m)| m.due);
    let n_due = due.len();
    let mastered = all.iter().filter(|(_, m)| m.level >= MAX_LEVEL).count();
    let learned = all.iter().filter(|(_, m)| m.level >= 1).count();

    // The session card: the next line's board, and one button.
    let top = match due.first() {
        Some(&(src, _)) => {
            let ch = src.chapter().expect("line exists");
            let size = n_due.min(SESSION);
            let mins = (size as u32 * 50).div_ceil(60).max(1);
            view! {
                <div class="rv-session">
                    <div class="op-thumb rv-next-board" inner_html=thumb(ch)></div>
                    <div class="rv-session-text">
                        {finished.then(|| view! { <span class="rv-done-note">"Session done. Nice work."</span> })}
                        <span class="muted small">{format!("{n_due} line{} due \u{b7} next up", if n_due == 1 { "" } else { "s" })}</span>
                        <b class="rv-next-name">{ch.name.clone()}</b>
                        <span class="muted">{format!("{} \u{b7} as {}", src.label(), side_name(ch.side))}</span>
                        <div class="rv-session-btns">
                            <button class="btn primary" on:click=move |_| start_session(Some(size))>
                                {format!("Review {size} line{} \u{b7} about {mins} min", if size == 1 { "" } else { "s" })}
                            </button>
                            {(n_due > SESSION).then(|| view! {
                                <button class="link-btn" on:click=move |_| start_session(None)>{format!("or all {n_due}")}</button>
                            })}
                        </div>
                    </div>
                </div>
            }
            .into_any()
        }
        None => {
            let next = all
                .iter()
                .filter(|(_, m)| m.level > 0)
                .map(|(_, m)| m.due)
                .min();
            let next_n = next.map_or(0, |d| {
                all.iter()
                    .filter(|(_, m)| m.level > 0 && m.due == d)
                    .count()
            });
            view! {
                <div class="rv-session caught">
                    <div class="rv-session-text">
                        <b class="rv-next-name">{if finished { "Session done. All caught up." } else { "All caught up" }}</b>
                        <span class="muted">{match next {
                            Some(d) => format!("Next: {next_n} line{} {}. Practising early is fine.", if next_n == 1 { "" } else { "s" }, in_days(d - t)),
                            None => "Play a line from memory to start its reviews.".to_string(),
                        }}</span>
                    </div>
                </div>
            }
            .into_any()
        }
    };

    // The week ahead: lines coming back each day (overdue ones count for today).
    let week: Vec<(String, usize)> = (0..7u32)
        .map(|d| {
            let n = all
                .iter()
                .filter(|(_, m)| m.level > 0 && if d == 0 { m.due <= t } else { m.due == t + d })
                .count();
            (
                if d == 0 {
                    "Today".to_string()
                } else {
                    weekday(t + d).to_string()
                },
                n,
            )
        })
        .collect();
    let peak = week.iter().map(|w| w.1).max().unwrap_or(0).max(1);
    let week_view = view! {
        <div class="rv-week" aria-label="Lines coming back this week">
            {week.into_iter().map(|(day, n)| {
                let h = if n == 0 { 3.0 } else { 8.0 + 40.0 * n as f64 / peak as f64 };
                let title = format!("{day}: {n}");
                view! {
                    <div class="rv-day" class:zero=n == 0 title=title>
                        <span class="rv-day-n">{if n == 0 { String::new() } else { n.to_string() }}</span>
                        <span class="rv-bar" style:height=format!("{h:.0}px")></span>
                        <span class="rv-day-name">{day}</span>
                    </div>
                }
            }).collect_view()}
        </div>
    };

    // Lines by course, then lines learned from the explorer.
    let mut groups: Vec<(String, Vec<(Src, Memory)>)> = Vec::new();
    for &(s, m) in &all {
        let name = match s {
            Src::Course(c, _) => courses()[c].name.clone(),
            Src::Book(_) => "From the opening explorer".to_string(),
        };
        match groups.last_mut() {
            Some((g, v)) if *g == name => v.push((s, m)),
            _ => groups.push((name, vec![(s, m)])),
        }
    }
    let groups_view = groups
        .into_iter()
        .map(|(name, lines)| {
            let total = match lines[0].0 {
                Src::Course(c, _) => courses()[c].chapters.len(),
                Src::Book(_) => lines.len(),
            };
            let side = lines[0].0.chapter().map(|c| side_name(c.side)).unwrap_or("");
            let g_due = lines.iter().filter(|(_, m)| m.is_due(t)).count();
            let g_learned = lines.iter().filter(|(_, m)| m.level >= 1).count();
            let g_level: u32 = lines.iter().map(|(_, m)| m.level as u32).sum();
            let pct = 100.0 * g_level as f64 / (total.max(1) as u32 * MAX_LEVEL as u32) as f64;
            view! {
                <details class="rv-group" open={g_due > 0}>
                    <summary>
                        <span class="rv-g-name"><b>{name}</b><span class="muted small">{format!("as {side} \u{b7} {g_learned}/{total} learned")}</span></span>
                        <span class="rv-g-bar" title=format!("Memory strength {pct:.0}%")><span style:width=format!("{pct:.0}%")></span></span>
                        {(g_due > 0).then(|| view! { <span class="crs-pill due">{format!("{g_due} due")}</span> })}
                        <span class="rv-g-chev" aria-hidden="true"></span>
                    </summary>
                    <div class="rv-lines">{lines.into_iter().map(|(s, m)| line_row(s, m, t)).collect_view()}</div>
                </details>
            }
        })
        .collect_view();

    view! {
        <section class="openings review-list">
            <button class="btn ghost back" on:click=move |_| go(Route::Openings)><Ico name="back"/>"Openings"</button>
            <div class="rv-head">
                <h1>"Your lines"</h1>
                <span class="muted small">{format!("{} lines \u{b7} {learned} learned \u{b7} {mastered} mastered", all.len())}</span>
            </div>
            <div class="rv-top">
                {top}
                {week_view}
            </div>
            <div class="rv-groups">{groups_view}</div>
        </section>
    }
    .into_any()
}
