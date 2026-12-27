//! Building blocks of the lists: line rows, board thumbnails, featured cards and a
//! family's variation groups.
use super::book::{family, find, games, learned, numbered, unique, Family};
use crate::app::{go, Route};
use crate::ui::board::{board_svg, BoardState};
use crate::ui::icons::Ico;
use leptos::prelude::*;
use review_core::book::{lines, Line};
use review_core::family::{group, group_name, place};
use review_core::pgn::move_squares;
use shakmaty::{Chess, Color, Move};

/// Small static board showing where a line ends.
fn thumb(l: &Line) -> String {
    let (ps, ms) = l.play();
    picture(l, &ps, &ms)
}

/// The position right after the opening's own moves, without the line played on from there.
pub(super) fn thumb_named(l: &Line) -> String {
    let (ps, ms) = l.play();
    let n = l.moves.len().min(ms.len());
    picture(l, &ps[..=n], &ms[..n])
}

fn picture(l: &Line, ps: &[Chess], ms: &[Move]) -> String {
    board_svg(&BoardState {
        pos: ps.last().unwrap_or(&ps[0]),
        flipped: l.side() == Color::Black,
        last: ms.last().map(move_squares),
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

pub(super) fn line_row(i: usize, done: bool) -> impl IntoView {
    let l = &lines()[i];
    view! {
        <button class="op-row" on:click=move |_| go(Route::Opening(i, false))>
            <span class="op-name">
                {done.then(|| view! { <span class="op-check" title="Learned"><Ico name="check"/></span> })}
                <b>{l.family().to_string()}</b>
                {l.variation().map(|v| format!(": {v}"))}
            </span>
            <span class="op-moves">{numbered(&l.moves)}</span>
            <span class="op-eco">{l.eco}</span>
        </button>
    }
}

/// A variation of a family with everything under it.
struct Group {
    name: String,
    /// Its openings and what each is called in the group, the one played most first.
    lines: Vec<(usize, String)>,
    /// Counted games that were one of them.
    games: u64,
}

/// A family's variations, the one played most first, and the opening it is named for.
fn groups(fam: &Family) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for &i in &fam.lines {
        let sub = place(lines()[i].name).1.unwrap_or(fam.name.into());
        let (own, rest) = group(&sub);
        let name = group_name(fam.name, own);
        let slot = out.iter().position(|g| g.name == name).unwrap_or_else(|| {
            out.push(Group {
                name: name.to_string(),
                lines: Vec::new(),
                games: 0,
            });
            out.len() - 1
        });
        // The variation itself goes by its name.
        let label = rest.map_or_else(|| own.to_string(), |r| r.into_owned());
        out[slot].lines.push((i, label));
        out[slot].games += games(i);
    }
    for g in &mut out {
        // The line the variation is named for, then those played most.
        g.lines.sort_by_key(|(i, label)| {
            let l = &lines()[*i];
            let named = *label != g.name;
            (named, std::cmp::Reverse(l.reached), l.moves.len(), *i)
        });
    }
    // The variations come from the family's own opening, so that one leads.
    let own = (place(lines()[fam.main()].name).1.is_none()).then_some(fam.name);
    out.sort_by(|a, b| {
        let key = |g: &Group| (own != Some(g.name.as_str()), std::cmp::Reverse(g.games));
        key(a).cmp(&key(b)).then_with(|| a.name.cmp(&b.name))
    });
    out
}

/// One family's openings by variation, each a collapsible group with its sub-lines.
pub(super) fn family_groups(
    fam: &'static Family,
    done: &std::collections::HashSet<usize>,
) -> impl IntoView {
    let total = fam.lines.len();
    let groups = groups(fam);
    // All open; those closed stay closed, so Back from a line finds the family as it was.
    let closed = crate::util::session_get("op_shut").unwrap_or_default();
    let rows = groups
        .into_iter()
        .map(|g| {
            let n = g.lines.len();
            // A group of one line is that line: name it fully ("Najdorf Variation, English
            // Attack"), not just the group it would have opened.
            if let [(i, _)] = g.lines[..] {
                let title = place(lines()[i].name)
                    .1
                    .map_or_else(|| fam.name.to_string(), |s| s.into_owned());
                let mark = done.contains(&i);
                return view! {
                    <button class="op-group op-group-one" on:click=move |_| go(Route::Opening(i, false))>
                        <span class="op-group-ico">{mark.then(|| view! { <span class="op-check" title="Learned"><Ico name="check"/></span> })}</span>
                        <span class="op-group-name">{title}</span>
                        <span class="op-moves">{numbered(&lines()[i].moves)}</span>
                        <span class="op-eco">{lines()[i].eco}</span>
                    </button>
                }
                .into_any();
            }
            let got = g.lines.iter().filter(|(i, _)| done.contains(i)).count();
            let items = g
                .lines
                .into_iter()
                .map(|(i, label)| sub_row(i, label, done.contains(&i)))
                .collect_view();
            let key = format!("{}/{}", fam.name, g.name);
            let open = !closed.lines().any(|l| l == key);
            view! {
                <details class="op-group" open=open on:toggle=move |ev| {
                    let now = event_target::<web_sys::Element>(&ev).has_attribute("open");
                    let all = crate::util::session_get("op_shut").unwrap_or_default();
                    let mut keep: Vec<&str> = all.lines().filter(|l| *l != key).collect();
                    if !now {
                        keep.push(&key);
                    }
                    crate::util::session_set("op_shut", &keep.join("\n"));
                }>
                    <summary>
                        <span class="op-group-name">{g.name}</span>
                        <span class="muted small op-group-n">{if got > 0 { format!("{got}/{n} learned") } else { format!("{n} lines") }}</span>
                    </summary>
                    <div class="list op-group-list">{items}</div>
                </details>
            }
            .into_any()
        })
        .collect_view();
    view! {
        <div class="muted small count">{format!("{total} opening{} in {}", if total == 1 { "" } else { "s" }, fam.name)}</div>
        <div class="op-groups">{rows}</div>
    }
}

fn sub_row(i: usize, label: String, done: bool) -> impl IntoView {
    let l = &lines()[i];
    view! {
        <button class="op-row" on:click=move |_| go(Route::Opening(i, false))>
            <span class="op-name">
                {done.then(|| view! { <span class="op-check" title="Learned"><Ico name="check"/></span> })}
                <b>{label}</b>
            </span>
            <span class="op-moves">{numbered(&l.moves)}</span>
            <span class="op-eco">{l.eco}</span>
        </button>
    }
}

pub(super) fn featured(
    list: &'static [(&'static str, &'static str)],
    done: &std::collections::HashSet<usize>,
) -> impl IntoView {
    list.iter()
        .filter_map(|(name, text)| {
            let i = find(name)?;
            let l = &lines()[i];
            let is_done = done.contains(&i);
            Some(view! {
                <button class="op-feat" on:click=move |_| go(Route::Opening(i, false))>
                    <div class="op-thumb" inner_html=thumb(l)></div>
                    <div class="op-feat-text">
                        <span class="op-card-name">{is_done.then(|| view! { <span class="op-check"><Ico name="check"/></span> })}{l.variation().unwrap_or(l.family()).to_string()}</span>
                        <span class="op-moves">{numbered(&l.moves)}</span>
                        <span class="op-blurb">{*text}</span>
                    </div>
                </button>
            })
        })
        .collect_view()
}

/// The other lines with this line's name, shortest first.
pub(super) fn same_name(index: usize) -> Option<impl IntoView> {
    unique().others.get(&index).map(|v| {
        let mut v = v.clone();
        v.sort_by_key(|&i| lines()[i].moves.len());
        let n = v.len();
        view! {
            <div class="op-related">
                <div class="muted small">{format!("{n} more line{} called {}", if n == 1 { "" } else { "s" }, lines()[index].name)}</div>
                <div class="list">{v.into_iter().map(|i| {
                    let l = &lines()[i];
                    let moves = numbered(&l.moves);
                    view! {
                        <button class="op-row op-order" on:click=move |_| go(Route::Opening(i, false))>
                            <span class="op-moves">{moves}</span>
                            <span class="op-eco">{l.eco}</span>
                        </button>
                    }
                }).collect_view()}</div>
            </div>
        }
    })
}

/// Every line of the opening a course teaches, under its lessons. Nothing for a course that
/// is no opening (the traps).
#[component]
pub fn CourseLines(name: String) -> impl IntoView {
    let fam = family(&name).filter(|f| f.name == name)?;
    Some(view! {
        <h2 class="op-section">{format!("Every {name} line")}</h2>
        {family_groups(fam, &learned())}
    })
}
