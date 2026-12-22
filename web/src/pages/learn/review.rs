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

/// The line's moves in book notation: "1.e4 e5 2.Nf3 Nc6".
fn moves_text(ch: &review_core::course::Chapter) -> String {
    use shakmaty::{Color, Position};
    let start = &ch.positions[0];
    let mut n = start.fullmoves().get();
    let mut white = start.turn() == Color::White;
    let mut out = String::new();
    for (i, st) in ch.steps.iter().enumerate() {
        if white {
            out.push_str(&format!("{}{n}.{}", if i > 0 { " " } else { "" }, st.san));
        } else if i == 0 {
            out.push_str(&format!("{n}...{}", st.san));
        } else {
            out.push_str(&format!(" {}", st.san));
        }
        if !white {
            n += 1;
        }
        white = !white;
    }
    out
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
            format!("Mastered \u{b7} back {}", in_days(m.due.saturating_sub(t))),
            "done",
        )
    } else {
        (format!("Back {}", in_days(m.due.saturating_sub(t))), "done")
    };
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
                    <span class="rv-moves">{moves_text(ch)}</span>
                </span>
                <span class="rv-when">{when}</span>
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
                <button class="btn ghost back" on:click=move |_| crate::app::back_to(Route::Openings)><Ico name="back"/>"Openings"</button>
                <h1>"Your lines"</h1>
                <div class="mis-empty">
                    <div class="mis-empty-text">
                        <b class="rv-next-name">"No lines yet"</b>
                        <p class="muted">"Open a course, learn a line and play it from memory. It then shows up here when it\u{2019}s time to go over it again."</p>
                        <div class="rv-session-btns">
                            <button class="btn primary" on:click=move |_| go(Route::Openings)>"Pick a course"</button>
                        </div>
                    </div>
                </div>
            </section>
        }
        .into_any();
    }

    let mut due: Vec<(Src, Memory)> = all.iter().copied().filter(|(_, m)| m.is_due(t)).collect();
    due.sort_by_key(|(_, m)| m.due);
    let n_due = due.len();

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
                        <span class="rv-moves rv-next-moves">{moves_text(ch)}</span>
                        <div class="rv-session-btns">
                            <button class="btn primary" on:click=move |_| start_session(Some(size))>
                                {format!("Review {size} line{}", if size == 1 { "" } else { "s" })}
                                <span class="rv-mins">{format!("\u{b7} about {mins} min")}</span>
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
                            Some(d) => format!("Next: {next_n} line{} {}. Practising early is fine.", if next_n == 1 { "" } else { "s" }, in_days(d.saturating_sub(t))),
                            None => "Play a line from memory to start its reviews.".to_string(),
                        }}</span>
                    </div>
                </div>
            }
            .into_any()
        }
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
            let side = lines[0].0.chapter().map(|c| side_name(c.side)).unwrap_or("");
            let g_due = lines.iter().filter(|(_, m)| m.is_due(t)).count();
            let board = lines[0].0.chapter().map(thumb).unwrap_or_default();
            view! {
                <details class="rv-group" open={g_due > 0}>
                    <summary>
                        <span class="op-thumb rv-g-board" inner_html=board></span>
                        <span class="rv-g-name"><b>{name}</b><span class="muted small">{format!("as {side} \u{b7} {} line{}", lines.len(), if lines.len() == 1 { "" } else { "s" })}</span></span>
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
            <button class="btn ghost back" on:click=move |_| crate::app::back_to(Route::Openings)><Ico name="back"/>"Openings"</button>
            <h1>"Your lines"</h1>
            {top}
            <div class="rv-groups">{groups_view}</div>
        </section>
    }
    .into_any()
}
