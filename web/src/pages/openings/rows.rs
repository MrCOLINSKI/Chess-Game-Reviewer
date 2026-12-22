//! Building blocks of the lists: line rows, board thumbnails, featured cards and a
//! family's variation groups.
use super::book::{families, find, numbered, unique};
use crate::app::{go, Route};
use crate::ui::board::{board_svg, BoardState};
use crate::ui::icons::Ico;
use leptos::prelude::*;
use review_core::book::{lines, Line};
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
    let preview =
        numbered(&l.moves[..l.moves.len().min(10)]) + if l.moves.len() > 10 { " …" } else { "" };
    view! {
        <button class="op-row" on:click=move |_| go(Route::Opening(i, false))>
            <span class="op-name">
                {done.then(|| view! { <span class="op-check" title="Learned"><Ico name="check"/></span> })}
                <b>{l.family().to_string()}</b>
                {l.variation().map(|v| format!(": {v}"))}
            </span>
            <span class="op-moves">{preview}</span>
            <span class="op-eco">{l.eco}</span>
        </button>
    }
}

/// The variation a line belongs to within its family: "Najdorf Variation" for
/// "Sicilian Defense: Najdorf Variation, English Attack"; `None` for the family's main line.
fn group_of(l: &Line) -> Option<&'static str> {
    l.variation()
        .map(|v| v.split(',').next().unwrap_or(v).trim())
}

/// A variation group of a family: its name (`None` for the family's own lines), the moves
/// of its shortest line, and the lines listed under it.
type Group = (Option<&'static str>, String, Vec<usize>);

/// Every family's groups as the family page lists them, worked out once.
pub(super) fn grouped() -> &'static std::collections::HashMap<&'static str, Vec<Group>> {
    static G: std::sync::OnceLock<std::collections::HashMap<&'static str, Vec<Group>>> =
        std::sync::OnceLock::new();
    G.get_or_init(|| {
        families()
            .iter()
            .map(|(f, idx)| (*f, groups_of(idx)))
            .collect()
    })
}

/// The lines a family page lists: what its card counts.
pub(super) fn shown(fam: &str) -> impl Iterator<Item = usize> + '_ {
    grouped()
        .get(fam)
        .into_iter()
        .flatten()
        .flat_map(|(_, _, v)| v.iter().copied())
}

fn groups_of(idx: &[usize]) -> Vec<Group> {
    let mut groups: Vec<(Option<&'static str>, Vec<usize>)> = Vec::new();
    for &i in idx {
        let g = group_of(&lines()[i]);
        match groups.iter_mut().find(|(k, _)| *k == g) {
            Some((_, v)) => v.push(i),
            None => groups.push((g, vec![i])),
        }
    }
    for (_, v) in groups.iter_mut() {
        v.sort_by_key(|&i| (lines()[i].moves.len(), i));
    }
    // Only named lines: the family's bare "main line" goes when it has variations, and so
    // does each variation's own entry when it has named sub-lines.
    if groups.len() > 1 {
        groups.retain(|(g, _)| g.is_some());
    }
    let mut groups: Vec<(Option<&'static str>, String, Vec<usize>)> = groups
        .into_iter()
        .map(|(g, mut v)| {
            let head = &lines()[v[0]];
            let preview = numbered(&head.moves[..head.moves.len().min(8)]);
            if g.is_some() && v.len() > 1 {
                v.retain(|&i| lines()[i].variation().is_some_and(|x| x.contains(',')));
            }
            (g, preview, v)
        })
        .collect();
    groups.sort_by_key(|(g, _, v)| (std::cmp::Reverse(v.len()), *g));
    groups
}

/// One family's openings, each variation a collapsible group with its sub-lines.
pub(super) fn family_groups(
    fam: &'static str,
    done: &std::collections::HashSet<usize>,
) -> impl IntoView {
    let groups: &'static [Group] = grouped().get(fam).map(Vec::as_slice).unwrap_or_default();
    let total: usize = groups.iter().map(|(_, _, v)| v.len()).sum();
    let single = groups.len() == 1;
    // Groups left open, so Back from a line finds the family as it was.
    let opened = crate::util::session_get("op_open").unwrap_or_default();
    let rows = groups
        .iter()
        .map(|(g, preview, v)| {
            let (g, preview) = (*g, preview.clone());
            let n = v.len();
            let got = v.iter().filter(|i| done.contains(i)).count();
            // A group down to one line is that line: name it fully ("Najdorf Variation,
            // English Attack"), not just the group it would have opened.
            let title = if n == 1 && !single {
                lines()[v[0]].variation().or(g).unwrap_or(fam).to_string()
            } else {
                g.unwrap_or(fam).to_string()
            };
            let items = v
                .iter()
                .map(|&i| {
                    let l = &lines()[i];
                    let label = match l.variation().and_then(|x| x.split_once(',')) {
                        Some((_, sub)) => sub.trim().to_string(),
                        None if g.is_some() => g.unwrap_or(fam).to_string(),
                        None => fam.to_string(),
                    };
                    sub_row(i, label, done.contains(&i))
                })
                .collect_view();
            if n == 1 && !single {
                let i = v[0];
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
            let key = format!("{fam}/{title}");
            let open = single || opened.lines().any(|l| l == key);
            view! {
                <details class="op-group" open=open on:toggle=move |ev| {
                    let now = event_target::<web_sys::Element>(&ev).has_attribute("open");
                    let all = crate::util::session_get("op_open").unwrap_or_default();
                    let mut keep: Vec<&str> = all.lines().filter(|l| *l != key).collect();
                    if now {
                        keep.push(&key);
                    }
                    crate::util::session_set("op_open", &keep.join("\n"));
                }>
                    <summary>
                        <span class="op-group-name">{title}</span>
                        <span class="op-moves">{preview}</span>
                        <span class="muted small op-group-n">{if got > 0 { format!("{got}/{n} learned") } else { format!("{n} line{}", if n == 1 { "" } else { "s" }) }}</span>
                    </summary>
                    <div class="list op-group-list">{items}</div>
                </details>
            }
            .into_any()
        })
        .collect_view();
    view! {
        <div class="muted small count">{format!("{total} opening{} in {fam}", if total == 1 { "" } else { "s" })}</div>
        <div class="op-groups">{rows}</div>
    }
}

fn sub_row(i: usize, label: String, done: bool) -> impl IntoView {
    let l = &lines()[i];
    let preview =
        numbered(&l.moves[..l.moves.len().min(12)]) + if l.moves.len() > 12 { " …" } else { "" };
    view! {
        <button class="op-row" on:click=move |_| go(Route::Opening(i, false))>
            <span class="op-name">
                {done.then(|| view! { <span class="op-check" title="Learned"><Ico name="check"/></span> })}
                <b>{label}</b>
            </span>
            <span class="op-moves">{preview}</span>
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
