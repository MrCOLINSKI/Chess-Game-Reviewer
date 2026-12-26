//! The Openings page: search, featured lines and the family list, or one family's page.
use super::book::{
    families, home, learned, numbered, numbered_starts_with, unique, Family, GAMBITS,
};
use super::rows::{family_groups, featured, line_row, thumb_named};
use crate::app::{go, Route};
use crate::ui::icons::Ico;
use leptos::prelude::*;
use review_core::book::{lines, name_keys};
use std::time::Duration;

/// Rows rendered at a time in a flat list.
const PAGE: usize = 60;

/// Families listed before "Show all".
const FAMS_SHOWN: usize = 24;

/// What the page lists while nothing is searched for.
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Courses,
    All,
    Gambits,
}

fn plural(done: usize) -> String {
    match done {
        0 => String::new(),
        1 => "1 opening practised".into(),
        n => format!("{n} openings practised"),
    }
}

/// A family's page starts with its main line: the position, its moves and a lesson on it.
fn family_head(f: &'static Family) -> impl IntoView {
    let i = f.main();
    view! {
        <button class="btn ghost back" on:click=move |_| crate::app::back_to(Route::Openings)><Ico name="back"/>"Openings"</button>
        <div class="op-fam-head">
            <div class="op-thumb" inner_html=thumb_named(&lines()[i])></div>
            <div class="op-fam-text">
                <h1>{f.name}</h1>
                <p class="op-moves">{numbered(&lines()[i].moves)}</p>
                <button class="btn primary" on:click=move |_| go(Route::Opening(i, false))><Ico name="book"/>"Open the main line"</button>
            </div>
        </div>
    }
}

/// The Openings page, or one family's page (its own URL, so Back from a line returns to it).
/// The search, the Gambits filter and how far the list was shown are kept for the session,
/// so Back from a line finds them as they were.
#[component]
pub fn Openings(#[prop(optional)] family: Option<String>) -> impl IntoView {
    let fams = families();
    let family = family.as_deref().and_then(super::book::family);
    // Not playing the due lines any more: a lesson opened from here is just a lesson.
    crate::util::session_set("crs_review", "");
    // Each page keeps its own: a search on one never empties another.
    let key = move |k: &str| family.map_or(k.to_string(), |f| format!("{k}/{}", f.name));
    let query = RwSignal::new(crate::util::session_get(&key("op_q")).unwrap_or_default());
    // A family's page has no courses: it starts on all of its lines.
    let tab = RwSignal::new(match crate::util::session_get(&key("op_g")).as_deref() {
        Some("1") => Tab::Gambits,
        Some("a") => Tab::All,
        _ => Tab::Courses,
    });
    let gambits = Memo::new(move |_| tab.get() == Tab::Gambits);
    let visible = RwSignal::new(
        crate::util::session_get(&key("op_vis"))
            .and_then(|v| v.parse().ok())
            .unwrap_or(PAGE),
    );
    // Name search needs every name folded; do it while the page sits idle, not on the
    // first key typed.
    set_timeout(
        || {
            name_keys();
        },
        Duration::from_millis(300),
    );
    let total = unique().keep.len();
    let done = learned();
    let done_count = super::practised_count().unwrap_or(0);
    let done = StoredValue::new(done);
    let all_fams = RwSignal::new(crate::util::session_get("op_fams").is_some());
    Effect::new(move |prev: Option<()>| {
        query.with(|q| crate::util::session_set(&key("op_q"), q));
        crate::util::session_set(
            &key("op_g"),
            match tab.get() {
                Tab::Gambits => "1",
                Tab::All => "a",
                Tab::Courses => "",
            },
        );
        // Kept as it was when coming back to the page; a new search starts from the top.
        if prev.is_some() {
            // Setting it notifies even when equal, which would draw the list twice.
            if visible.get_untracked() != PAGE {
                visible.set(PAGE);
            }
            // A filter changed far down the page: bring the explorer's top back into view.
            if let Some(el) = crate::util::window()
                .document()
                .and_then(|d| d.query_selector(".op-explorer-head").ok().flatten())
            {
                if el.get_bounding_client_rect().top() < 0.0 {
                    el.scroll_into_view();
                }
            }
        }
    });
    Effect::new(move |_| crate::util::session_set(&key("op_vis"), &visible.get().to_string()));

    // Practise a random line: from the open family, the gambits, or everything.
    let drill = move || {
        let fam = family;
        let g = gambits.get_untracked();
        let pool: Vec<usize> = unique()
            .keep
            .iter()
            .map(|&i| (i, &lines()[i]))
            .filter(|(i, l)| fam.is_none_or(|f| home(*i) == f.name) && (!g || l.is_gambit()))
            .filter(|(_, l)| l.moves.len() >= 4)
            .map(|(i, _)| i)
            .collect();
        if !pool.is_empty() {
            let i = pool[(js_sys::Math::random() * pool.len() as f64) as usize % pool.len()];
            crate::util::session_set("op_side", "");
            go(Route::Opening(i, true));
        }
    };

    // Searching: results go straight under the search bar, courses step aside.
    let browsing = Memo::new(move |_| {
        query.with(|q| q.trim().is_empty()) && tab.get() == Tab::Courses && family.is_none()
    });

    let body = move || {
        let q = query.get().trim().to_lowercase();
        let qk = review_core::book::search_query(&q);
        let g = gambits.get();
        if browsing.get() {
            return crate::pages::learn::courses_section().into_any();
        }
        if q.is_empty() && !g && family.is_none() {
            return done.with_value(|d| view! {
                <p class="muted small count">{format!("{total} openings in {} families", fams.len())}</p>
                <div class="op-grid">
                    {fams.iter().take(if all_fams.get() { usize::MAX } else { FAMS_SHOWN }).map(|f| {
                        let main = &lines()[f.main()];
                        let n = f.lines.len();
                        let got = f.lines.iter().filter(|i| d.contains(i)).count();
                        view! {
                            <button class="op-card" on:click=move |_| go(Route::OpeningFamily(f.name.to_string()))>
                                <span class="op-card-name">{f.name}</span>
                                <span class="op-moves">{numbered(&main.moves[..main.moves.len().min(6)])}</span>
                                <span class="muted small">{if got > 0 { format!("{got} of {n} learned") } else { format!("{n} line{}", if n == 1 { "" } else { "s" }) }}</span>
                                {(got > 0).then(|| view! { <span class="op-bar"><span style=format!("width:{}%", got * 100 / n.max(1))></span></span> })}
                            </button>
                        }
                    }).collect_view()}
                </div>
                {(!all_fams.get() && fams.len() > FAMS_SHOWN).then(|| view! {
                    <button class="btn more" on:click=move |_| {
                        crate::util::session_set("op_fams", "1");
                        all_fams.set(true);
                    }>{format!("Show all {} families", fams.len())}</button>
                })}
            }
            .into_any());
        }
        let fam = family;
        if let (Some(f), true, false) = (fam, q.is_empty(), g) {
            return done.with_value(|d| family_groups(f, d).into_any());
        }
        let keys = name_keys();
        let played = review_core::book::searched_moves(&q);
        let by_moves = played.is_some() || q.starts_with(|c: char| c.is_ascii_digit());
        // By moves or ECO code every line counts; by name each opening shows once.
        let by_eco = lines().iter().any(|l| l.eco.eq_ignore_ascii_case(&q));
        let pool: Vec<usize> = if by_moves || by_eco {
            (0..lines().len()).collect()
        } else {
            unique().keep.clone()
        };
        let mut hits: Vec<usize> = pool
            .into_iter()
            .map(|i| (i, &lines()[i]))
            .filter(|(i, _)| fam.is_none_or(|f| home(*i) == f.name))
            .filter(|(_, l)| !g || l.is_gambit())
            .filter(|(i, l)| {
                q.is_empty()
                    || keys[*i].matches(&qk)
                    || l.eco.eq_ignore_ascii_case(&q)
                    || (by_moves && numbered_starts_with(&l.moves, &q))
                    || played.as_ref().is_some_and(|p| {
                        p.len() <= l.moves.len()
                            && p.iter()
                                .zip(&l.moves)
                                .all(|(a, b)| b.eq_ignore_ascii_case(a))
                    })
            })
            .map(|(i, _)| i)
            .collect();
        if q.is_empty() {
            hits.sort_by_key(|&i| {
                (
                    std::cmp::Reverse(lines()[i].reached),
                    lines()[i].moves.len(),
                )
            });
        } else {
            // The opening named first, then main lines before deep sidelines.
            hits.sort_by_key(|&i| {
                let r = if qk.is_empty() { 0 } else { keys[i].rank(&qk) };
                (r, lines()[i].moves.len())
            });
        }
        let limit = visible.get();
        let more = hits.len().saturating_sub(limit);
        view! {
            {(q.is_empty() && family.is_none()).then(|| done.with_value(|d| view! {
                <h2 class="op-section">"Famous ones"</h2>
                <div class="op-feats">{featured(&GAMBITS, d)}</div>
                <h2 class="op-section">"Every gambit"</h2>
            }))}
            <div class="muted small count">{format!("{} line{}", hits.len(), if hits.len() == 1 { "" } else { "s" })}</div>
            {if hits.is_empty() {
                view! { <div class="empty"><p>"No openings match. Try another name, an ECO code like B90, or moves like “1. e4 c5”."</p></div> }.into_any()
            } else {
                done.with_value(|d| view! { <div class="list">{hits.iter().take(limit).map(|&i| line_row(i, d.contains(&i))).collect_view()}</div> }.into_any())
            }}
            {(more > 0).then(|| view! {
                <button class="btn more" on:click=move |_| visible.update(|v| *v += PAGE)>{format!("Show {} more", more.min(PAGE))}</button>
            })}
        }
        .into_any()
    };

    let placeholder = match family {
        Some(f) => format!("Search the {}", f.name),
        None => "Search: Sicilian, King's Gambit, B90, 1. e4 e5 2. f4\u{2026}".to_string(),
    };

    view! {
        <section class="openings">
            {match family {
                None => view! {
                    <div class="pz-head op-explorer-head">
                        <h1>"Openings"</h1>
                        <div class="muted small">{plural(done_count)}</div>
                    </div>
                }.into_any(),
                Some(f) => family_head(f).into_any(),
            }}
            <div class="search op-search">
                <span class="search-icon" aria-hidden="true"><Ico name="search"/></span>
                <input type="search" placeholder=placeholder aria-label="Search openings"
                    prop:value=move || query.get() on:input=move |ev| query.set(event_target_value(&ev))/>
            </div>
            <div class="toolbar">
                <div class="chips">
                    {[(Tab::Courses, "Courses"), (Tab::All, if family.is_some() { "All lines" } else { "All openings" }), (Tab::Gambits, "Gambits")].into_iter()
                        .filter(|(t, _)| family.is_none() || *t != Tab::Courses)
                        .map(|(t, label)| {
                            let on = move || tab.get() == t || (family.is_some() && t == Tab::All && tab.get() == Tab::Courses);
                            view! { <button class="chip" class:active=on aria-pressed=move || on().to_string() on:click=move |_| tab.set(t)>{label}</button> }
                        }).collect_view()}
                </div>
                <div class="row op-family-actions">
                    <button class="btn" on:click=move |_| drill()>"Practise a random line"</button>
                </div>
            </div>
            {body}
        </section>
    }
}
