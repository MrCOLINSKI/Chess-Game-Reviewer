//! Openings trainer: browse every named line of the book (Lichess `chess-openings`, CC0),
//! step through it, or practise it against the board.
use crate::app::{go, Route};
use crate::pages::review::{ICON_FIRST, ICON_FLIP, ICON_LAST, ICON_NEXT, ICON_PREV};
use crate::ui::board::{board_svg, piece_id_at, targets, BoardState, PlayBoard};
use crate::ui::icons::Ico;
use crate::ui::sound;
use leptos::prelude::*;
use review_core::book::{lines, name_keys, Line};
use review_core::pgn::{move_number as move_no, move_squares, turn_at};
use review_core::puzzle::move_between;
use shakmaty::{Chess, Color, Move, Position};
use std::time::Duration;
use wasm_bindgen::JsCast;

/// Rows rendered at a time in a flat list.
const PAGE: usize = 60;
/// Pause before the trainer plays the other side's move.
const REPLY_MS: u64 = 450;
/// Pause between moves when the line plays itself.
const AUTOPLAY_MS: u64 = 900;

/// Hand-picked starting points: book name and what the line is about.
const CLASSICS: [(&str, &str); 12] = [
    (
        "Italian Game",
        "Develop fast and aim the bishop at f7. The classic first opening.",
    ),
    (
        "Ruy Lopez",
        "Pressure the knight that guards e5. Centuries of top-level theory.",
    ),
    (
        "Sicilian Defense",
        "Black\u{2019}s sharpest answer to 1. e4: unbalanced, and played to win.",
    ),
    (
        "French Defense",
        "A solid pawn chain; Black hits back at White\u{2019}s centre with ...c5.",
    ),
    (
        "Caro-Kann Defense",
        "Like the French, but the light-squared bishop gets out. Rock solid.",
    ),
    (
        "Queen's Gambit",
        "Offer the c-pawn to win the centre. Black can\u{2019}t really keep it.",
    ),
    (
        "Queen's Pawn Game: London System",
        "The same setup almost every game: d4, Bf4, e3, c3. Easy to learn.",
    ),
    (
        "King's Indian Defense",
        "Let White build a big centre, then strike back on the kingside.",
    ),
    (
        "Scandinavian Defense",
        "Challenge e4 at once; Black\u{2019}s queen comes out early.",
    ),
    (
        "English Opening",
        "Start with the c-pawn and fight for d5 from the side.",
    ),
    (
        "Slav Defense",
        "Black props up d5 with ...c6 and keeps the light-squared bishop free.",
    ),
    (
        "Scotch Game",
        "Open the centre at once with 3. d4: clear, active piece play.",
    ),
];
const GAMBITS: [(&str, &str); 12] = [
    (
        "King's Gambit",
        "Give a pawn on move two to tear open the f-file. Romantic chess.",
    ),
    (
        "Italian Game: Evans Gambit",
        "A pawn for time and a big centre. Kasparov used it to beat Anand in 1995.",
    ),
    (
        "Italian Game: Two Knights Defense, Fried Liver Attack",
        "Sacrifice the knight on f7 and drag Black\u{2019}s king into the open.",
    ),
    (
        "Italian Game: Two Knights Defense, Traxler Counterattack",
        "Black ignores the threat to f7 and goes straight for f2.",
    ),
    (
        "Sicilian Defense: Smith-Morra Gambit",
        "A pawn against the Sicilian for fast development and open lines.",
    ),
    (
        "Danish Gambit",
        "Up to two pawns for two bishops raking the board.",
    ),
    (
        "Blackmar-Diemer Gambit",
        "White gives the e-pawn against 1...d5 for an attack.",
    ),
    (
        "Benko Gambit",
        "Black gives a queenside pawn for lasting pressure on the a- and b-files.",
    ),
    (
        "Queen's Gambit Declined: Albin Countergambit",
        "Black answers the Queen\u{2019}s Gambit with ...e5 and a pawn wedge on d4.",
    ),
    (
        "Englund Gambit",
        "A cheeky reply to 1. d4 with traps for the unwary.",
    ),
    (
        "Latvian Gambit",
        "Black\u{2019}s wildest answer to 2. Nf3: risky and full of traps.",
    ),
    (
        "Elephant Gambit",
        "Black hits back in the centre with ...d5 on move two.",
    ),
];

fn find(name: &str) -> Option<usize> {
    lines().iter().position(|l| l.name == name)
}

/// Short description for a featured line.
fn blurb(name: &str) -> Option<&'static str> {
    CLASSICS
        .iter()
        .chain(GAMBITS.iter())
        .find(|(n, _)| *n == name)
        .map(|(_, b)| *b)
}

/// Lines practised start to finish without a mistake (indices into `lines()`).
/// Lines practised cleanly; a line counts for every move order of the same opening.
fn learned() -> std::collections::HashSet<usize> {
    let mut set: std::collections::HashSet<usize> = crate::util::store_get("op_learned")
        .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
        .unwrap_or_default();
    if !lines().is_empty() {
        let extra: Vec<usize> = set
            .iter()
            .filter_map(|i| unique().others.get(i))
            .flatten()
            .copied()
            .collect();
        set.extend(extra);
    }
    set
}

pub fn mark_learned(i: usize) {
    let mut all: Vec<usize> = learned().into_iter().collect();
    if !all.contains(&i) {
        all.push(i);
        all.sort_unstable();
        crate::util::store_set(
            "op_learned",
            &all.iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(","),
        );
    }
}

/// "1. e4 c5 2. Nf3" from SAN moves.
fn numbered<S: AsRef<str>>(moves: &[S]) -> String {
    let mut out = String::new();
    for (i, m) in moves.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if i % 2 == 0 {
            out.push_str(&format!("{}. ", i / 2 + 1));
        }
        out.push_str(m.as_ref());
    }
    out
}

/// Whether `numbered(moves)`, lower-cased, starts with `q` (already lower case). Runs for
/// every line on each key typed, so it compares as it goes instead of building the text.
fn numbered_starts_with(moves: &[&str], q: &str) -> bool {
    /// Takes `s` off the front of `q`; true if it matched (or `q` ran out on the way).
    fn eat(q: &mut std::str::Bytes, s: &[u8]) -> bool {
        s.iter()
            .all(|&c| q.next().is_none_or(|x| x == c.to_ascii_lowercase()))
    }
    let mut q = q.bytes();
    let mut num = [0u8; 12];
    for (i, m) in moves.iter().enumerate() {
        if i > 0 && !eat(&mut q, b" ") {
            return false;
        }
        if i % 2 == 0 {
            // "12. " written backwards into the end of `num`.
            let mut k = num.len() - 2;
            num[k..].copy_from_slice(b". ");
            let mut n = i / 2 + 1;
            while n > 0 {
                k -= 1;
                num[k] = b'0' + (n % 10) as u8;
                n /= 10;
            }
            if !eat(&mut q, &num[k..]) {
                return false;
            }
        }
        if !eat(&mut q, m.as_bytes()) {
            return false;
        }
        if q.len() == 0 {
            return true;
        }
    }
    q.len() == 0
}

/// One line per opening name, and the other move orders of each name. The book often has
/// several lines with the same name (transpositions, e.g. 17 ways into the Giuoco
/// Pianissimo); the one kept is the shortest, so lists show each opening once.
struct Unique {
    keep: Vec<usize>,
    others: std::collections::HashMap<usize, Vec<usize>>,
}

fn unique() -> &'static Unique {
    static U: std::sync::OnceLock<Unique> = std::sync::OnceLock::new();
    U.get_or_init(|| {
        let mut by_name: std::collections::HashMap<&'static str, Vec<usize>> = Default::default();
        let mut order: Vec<&'static str> = Vec::new();
        for (i, l) in lines().iter().enumerate() {
            by_name
                .entry(l.name)
                .or_insert_with(|| {
                    order.push(l.name);
                    Vec::new()
                })
                .push(i);
        }
        let mut keep = Vec::with_capacity(order.len());
        let mut others = std::collections::HashMap::new();
        for name in order {
            let mut v = by_name.remove(name).unwrap_or_default();
            v.sort_by_key(|&i| (lines()[i].moves.len(), i));
            let main = v[0];
            keep.push(main);
            if v.len() > 1 {
                for &i in &v {
                    others.insert(i, v.iter().copied().filter(|&j| j != i).collect());
                }
            }
        }
        keep.sort_unstable();
        Unique { keep, others }
    })
}

/// Index of every opening (one per name), grouped by family, biggest families first.
fn families() -> &'static [(&'static str, Vec<usize>)] {
    static FAMILIES: std::sync::OnceLock<Vec<(&'static str, Vec<usize>)>> =
        std::sync::OnceLock::new();
    if lines().is_empty() {
        return &[];
    }
    FAMILIES.get_or_init(|| {
        let mut out: Vec<(&'static str, Vec<usize>)> = Vec::new();
        let mut index: std::collections::HashMap<&'static str, usize> = Default::default();
        for &i in &unique().keep {
            let l = &lines()[i];
            let slot = *index.entry(l.family()).or_insert_with(|| {
                out.push((l.family(), Vec::new()));
                out.len() - 1
            });
            out[slot].1.push(i);
        }
        out.sort_by_key(|(f, v)| (std::cmp::Reverse(v.len()), *f));
        out
    })
}

/// Small static board showing where a line ends.
fn thumb(l: &Line) -> String {
    let (ps, ms) = l.play();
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
    })
}

fn line_row(i: usize, done: bool) -> impl IntoView {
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
fn grouped() -> &'static std::collections::HashMap<&'static str, Vec<Group>> {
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
fn shown(fam: &str) -> impl Iterator<Item = usize> + '_ {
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
fn family_groups(fam: &'static str, done: &std::collections::HashSet<usize>) -> impl IntoView {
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

fn featured(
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

/// The Openings page, or one family's page (its own URL, so Back from a line returns to it).
/// The search, the Gambits filter and how far the list was shown are kept for the session,
/// so Back from a line finds them as they were.
#[component]
pub fn Openings(#[prop(optional)] family: Option<String>) -> impl IntoView {
    let fams = families();
    let family: Option<&'static str> = family
        .as_deref()
        .and_then(|f| fams.iter().find(|(n, _)| *n == f).map(|(n, _)| *n));
    // Not playing the due lines any more: a lesson opened from here is just a lesson.
    crate::util::session_set("crs_review", "");
    let query = RwSignal::new(crate::util::session_get("op_q").unwrap_or_default());
    let gambits = RwSignal::new(crate::util::session_get("op_g").as_deref() == Some("1"));
    let visible = RwSignal::new(
        crate::util::session_get("op_vis")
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
    let done_count = unique().keep.iter().filter(|i| done.contains(i)).count();
    let done = StoredValue::new(done);
    let all_fams = RwSignal::new(false);
    Effect::new(move |prev: Option<()>| {
        query.with(|q| crate::util::session_set("op_q", q));
        crate::util::session_set("op_g", if gambits.get() { "1" } else { "" });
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
    Effect::new(move |_| crate::util::session_set("op_vis", &visible.get().to_string()));

    // Practise a random line: from the open family, the gambits, or everything.
    let drill = move || {
        let fam = family;
        let g = gambits.get_untracked();
        let pool: Vec<usize> = unique()
            .keep
            .iter()
            .map(|&i| (i, &lines()[i]))
            .filter(|(_, l)| fam.is_none_or(|f| l.family() == f) && (!g || l.is_gambit()))
            .filter(|(_, l)| l.moves.len() >= 4)
            .map(|(i, _)| i)
            .collect();
        if !pool.is_empty() {
            let i = pool[(js_sys::Math::random() * pool.len() as f64) as usize % pool.len()];
            crate::util::session_set("op_side", "");
            go(Route::Opening(i, true));
        }
    };

    let body = move || {
        let q = query.get().trim().to_lowercase();
        let qk = review_core::book::search_key(&q);
        let g = gambits.get();
        if q.is_empty() && !g && family.is_none() {
            return done.with_value(|d| view! {
                <h3 class="op-section">"Famous gambits"</h3>
                <div class="op-feats">{featured(&GAMBITS, d)}</div>
                <h3 class="op-section">"Every family"</h3>
                <div class="op-grid">
                    {fams.iter().take(if all_fams.get() { usize::MAX } else { FAMS_SHOWN }).map(|(f, idx)| {
                        let f = *f;
                        // The family's main line: its shortest.
                        let main = idx.iter().map(|&i| &lines()[i]).min_by_key(|l| l.moves.len()).unwrap();
                        // Counted as the family's page lists them.
                        let (n, got) = shown(f).fold((0, 0), |(n, got), i| (n + 1, got + d.contains(&i) as usize));
                        view! {
                            <button class="op-card" on:click=move |_| go(Route::OpeningFamily(f.to_string()))>
                                <span class="op-card-name">{f}</span>
                                <span class="op-moves">{numbered(&main.moves[..main.moves.len().min(6)])}</span>
                                <span class="muted small">{if got > 0 { format!("{got} of {n} learned") } else { format!("{n} line{}", if n == 1 { "" } else { "s" }) }}</span>
                                <span class="op-bar"><span style=format!("width:{}%", got * 100 / n.max(1))></span></span>
                            </button>
                        }
                    }).collect_view()}
                </div>
                {(!all_fams.get() && fams.len() > FAMS_SHOWN).then(|| view! {
                    <button class="btn more" on:click=move |_| all_fams.set(true)>{format!("Show all {} families", fams.len())}</button>
                })}
            }
            .into_any());
        }
        let fam = family;
        if let (Some(f), true, false) = (fam, q.is_empty(), g) {
            return done.with_value(|d| family_groups(f, d).into_any());
        }
        let keys = name_keys();
        let by_moves = q.starts_with(|c: char| c.is_ascii_digit());
        let mut hits: Vec<usize> = unique()
            .keep
            .iter()
            .map(|&i| (i, &lines()[i]))
            .filter(|(_, l)| fam.is_none_or(|f| l.family() == f))
            .filter(|(_, l)| !g || l.is_gambit())
            .filter(|(i, l)| {
                q.is_empty()
                    || keys[*i].matches(&qk)
                    || l.eco.eq_ignore_ascii_case(&q)
                    || (by_moves && numbered_starts_with(&l.moves, &q))
            })
            .map(|(i, _)| i)
            .collect();
        // The opening named first, then main lines before deep sidelines.
        hits.sort_by_key(|&i| {
            let r = if qk.is_empty() { 0 } else { keys[i].rank(&qk) };
            (r, lines()[i].moves.len())
        });
        let limit = visible.get();
        let more = hits.len().saturating_sub(limit);
        view! {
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

    // Searching or filtering: results go straight under the search bar, courses step aside.
    let browsing = Memo::new(move |_| {
        query.with(|q| q.trim().is_empty()) && !gambits.get() && family.is_none()
    });

    view! {
        <section class="openings">
            <div class="pz-head op-explorer-head">
                <h1>"Openings"</h1>
                <div class="muted small">{format!("{total} openings · {done_count} practised")}</div>
            </div>
            <div class="search op-search">
                <span class="search-icon" aria-hidden="true"><Ico name="search"/></span>
                <input type="search" placeholder="Search: Sicilian, King's Gambit, B90, 1. e4 e5 2. f4…" aria-label="Search openings"
                    prop:value=move || query.get() on:input=move |ev| query.set(event_target_value(&ev))/>
            </div>
            <div class="toolbar">
                <div class="chips">
                    <button class="chip" class:active=move || !gambits.get() on:click=move |_| gambits.set(false)>"All openings"</button>
                    <button class="chip" class:active=move || gambits.get() on:click=move |_| gambits.set(true)>"Gambits"</button>
                </div>
                <div class="row">
                    {family.map(|f| view! {
                        <button class="btn ghost" on:click=move |_| go(Route::Openings)><Ico name="back"/>{f}</button>
                    })}
                    <button class="btn primary" on:click=move |_| drill()>"Practise a random line"</button>
                </div>
            </div>
            {move || browsing.get().then(crate::pages::learn::courses_section)}
            {body}
        </section>
    }
}

/// "then 12 more moves of main line" for the header.
fn depth_label(named: usize, extra: usize) -> String {
    let full = named + extra;
    if extra == 0 {
        format!("{} moves", full.div_ceil(2))
    } else {
        format!("{} moves with the main line", full.div_ceil(2))
    }
}

/// Families listed before "Show all".
const FAMS_SHOWN: usize = 24;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Watch,
    Practice,
    /// Playing on from the end of the line against Stockfish.
    Play,
}

use crate::services::engine::{level_label, DEFAULT_LEVEL, LEVELS as ELOS};

#[component]
pub fn Opening(index: usize, practice: bool) -> impl IntoView {
    let Some(line) = lines().get(index) else {
        return view! {
            <div class="empty"><p>"That opening doesn\u{2019}t exist."</p>
            <button class="btn primary" on:click=move |_| go(Route::Openings)>"All openings"</button></div>
        }
        .into_any();
    };
    // The book line, extended by any moves played against Stockfish.
    let (ps, ms) = line.play();
    let positions = RwSignal::new(ps);
    let moves: RwSignal<Vec<Move>> = RwSignal::new(ms);
    let full = line.full_moves();
    let sans = RwSignal::new(full.iter().map(|m| m.to_string()).collect::<Vec<String>>());
    // Practice and watching cover the named moves plus the main-line continuation.
    let n = full.len();
    let named = line.moves.len();
    let from_engine = named + line.book().len();
    let line_gambit = line.is_gambit();
    let len = move || moves.with(Vec::len);
    // Arriving from "Other moves here" starts at the move that was picked.
    let start_ply = crate::util::session_get("op_ply")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&p| p <= n);
    crate::util::session_set("op_ply", "");
    let ply = RwSignal::new(start_ply.unwrap_or(n));
    let mode = RwSignal::new(Mode::Watch);
    // "Next line" keeps the colour being practised; otherwise the line's own side.
    let carried = practice
        .then(|| crate::util::session_get("op_side"))
        .flatten()
        .filter(|c| !c.is_empty())
        .map(|c| if c == "b" { Color::Black } else { Color::White });
    let start_side = carried.unwrap_or(line.side());
    let side = RwSignal::new(start_side);
    let flipped = RwSignal::new(start_side == Color::Black);
    let selected = RwSignal::new(None::<u8>);
    let lifted = RwSignal::new(None::<u8>);
    // Last ply drawn: a piece slides only on the first draw after a one-move step.
    let drawn = StoredValue::new(usize::MAX);
    let note = RwSignal::new(None::<String>);
    let elo = RwSignal::new(
        crate::util::store_get("bot_elo")
            .and_then(|v| v.parse().ok())
            .filter(|e| ELOS.contains(e))
            .unwrap_or(DEFAULT_LEVEL),
    );
    let token = RwSignal::new(0u32);
    let mistakes = RwSignal::new(0u32);
    // A hint counts like a mistake (once per move), as it does in lessons: a line done with
    // hints isn't known yet.
    let hinted = StoredValue::new(None::<usize>);
    // Where the current practice run started; only a run from move 1 marks the line learned.
    let from = RwSignal::new(0usize);
    let is_learned = RwSignal::new(learned().contains(&index));
    let autoplay = RwSignal::new(false);

    // Sound for the move that just landed when stepping forward or back.
    Effect::new(move |prev: Option<usize>| {
        let p = ply.get();
        if prev.is_some_and(|q| q != p) && p > 0 {
            positions.with_untracked(|ps| {
                moves.with_untracked(|ms| sound::play_move(&ps[p - 1], &ms[p - 1]))
            });
        }
        p
    });

    let goto = move |p: usize| {
        let p = p.min(len());
        ply.set(p);
    };
    let step = move |d: isize| goto(ply.get_untracked().saturating_add_signed(d));

    // Back to just the book line.
    let reset_line = move || {
        token.update(|t| *t += 1);
        positions.update(|v| v.truncate(n + 1));
        moves.update(|v| v.truncate(n));
        sans.update(|v| v.truncate(n));
        selected.set(None);
        note.set(None);
        autoplay.set(false);
    };

    // Practice: play the other side's moves until it's the player's turn.
    let auto = move || {
        #[allow(clippy::too_many_arguments)]
        fn reply(
            ply: RwSignal<usize>,
            side: RwSignal<Color>,
            token: RwSignal<u32>,
            note: RwSignal<Option<String>>,
            n: usize,
            mistakes: RwSignal<u32>,
            is_learned: RwSignal<bool>,
            index: usize,
            from: RwSignal<usize>,
        ) {
            let t = token.get_untracked();
            let p = ply.get_untracked();
            if p >= n {
                let m = mistakes.get_untracked();
                if m == 0 && from.get_untracked() > 0 {
                    note.set(Some(format!(
                        "Clean from move {} to the end. Play it from move 1 without mistakes to mark it learned.",
                        from.get_untracked() / 2 + 1
                    )));
                } else if m == 0 {
                    mark_learned(index);
                    is_learned.set(true);
                    note.set(Some("You know this line! Marked as learned.".into()));
                } else {
                    note.set(Some(format!(
                        "Line done with {m} mistake{} or hint{0}. Do it once without help to mark it learned.",
                        if m == 1 { "" } else { "s" }
                    )));
                }
                set_timeout(|| sound::play("solved"), Duration::from_millis(180));
                return;
            }
            if turn_at(p) == side.get_untracked() {
                return;
            }
            set_timeout(
                move || {
                    if token.try_get_untracked() == Some(t) {
                        ply.set(p + 1);
                        reply(ply, side, token, note, n, mistakes, is_learned, index, from);
                    }
                },
                Duration::from_millis(REPLY_MS),
            );
        }
        reply(ply, side, token, note, n, mistakes, is_learned, index, from);
    };

    let practice_from = move |p0: usize| {
        reset_line();
        mistakes.set(0);
        hinted.set_value(None);
        from.set(p0);
        mode.set(Mode::Practice);
        flipped.set(side.get_untracked() == Color::Black);
        ply.set(p0);
        auto();
    };
    let start_practice = move || practice_from(0);
    let watch = move || {
        reset_line();
        mode.set(Mode::Watch);
        ply.set(n);
    };

    // Add a move to the end of the game shown.
    let push = move |m: Move| {
        let Some(pos) = positions.with_untracked(|ps| ps.last().cloned()) else {
            return;
        };
        let san = shakmaty::san::San::from_move(&pos, m).to_string();
        let Ok(next) = pos.play(m) else { return };
        positions.update(|v| v.push(next));
        moves.update(|v| v.push(m));
        sans.update(|v| v.push(san));
        ply.set(len());
    };

    // Ends the game if it's over; true when it is.
    let check_over = move || -> bool {
        let Some(pos) = positions.with_untracked(|ps| ps.last().cloned()) else {
            return true;
        };
        let msg = if pos.is_checkmate() {
            if pos.turn() == side.get_untracked() {
                "Checkmate. Stockfish wins."
            } else {
                "Checkmate. You win!"
            }
        } else if pos.is_stalemate() {
            "Stalemate. It\u{2019}s a draw."
        } else if pos.is_insufficient_material() {
            "Draw: not enough material to mate."
        } else {
            return false;
        };
        note.set(Some(msg.into()));
        if msg.ends_with("win!") {
            set_timeout(|| sound::play("solved"), Duration::from_millis(180));
        }
        true
    };

    let engine_turn = move || {
        let t = token.get_untracked();
        let Some(pos) = positions.with_untracked(|ps| ps.last().cloned()) else {
            return;
        };
        let fen =
            shakmaty::fen::Fen::from_position(&pos, shakmaty::EnPassantMode::Legal).to_string();
        let strength = elo.get_untracked();
        note.set(None);
        leptos::task::spawn_local(async move {
            let res = crate::services::engine::play(&fen, strength).await;
            if token.try_get_untracked() != Some(t) {
                return;
            }
            match res
                .ok()
                .and_then(|u| review_core::review::uci_to_move(&pos, &u))
            {
                Some(m) => {
                    push(m);
                    check_over();
                }
                None => note.set(Some("Stockfish couldn\u{2019}t move. Try again.".into())),
            }
        });
    };

    let start_play = move || {
        reset_line();
        crate::util::store_set("bot_elo", &elo.get_untracked().to_string());
        mode.set(Mode::Play);
        flipped.set(side.get_untracked() == Color::Black);
        ply.set(n);
        if turn_at(n) != side.get_untracked() {
            engine_turn();
        }
    };

    let on_square = move |sq: u8| {
        let m = mode.get_untracked();
        if m == Mode::Watch {
            return;
        }
        let p = ply.get_untracked();
        let turn = turn_at(p);
        let playing = m == Mode::Play;
        // Only on the latest position, on the player's turn, while the game is on.
        if turn != side.get_untracked()
            || (m == Mode::Practice && p >= n)
            || (playing && (p != len() || note.get_untracked().is_some()))
        {
            return;
        }
        let pos = positions.with_untracked(|ps| ps[p].clone());
        let own = pos
            .board()
            .piece_at(shakmaty::Square::new(sq as u32))
            .is_some_and(|pc| pc.color == turn);
        match selected.get_untracked() {
            Some(f) if f == sq => selected.set(None),
            Some(_) if own => selected.set(Some(sq)),
            Some(from) => {
                let expected = (!playing).then(|| moves.with_untracked(|ms| ms[p]));
                let Some(mv) = move_between(&pos, from, sq, expected.as_ref()) else {
                    return;
                };
                selected.set(None);
                if playing {
                    push(mv);
                    if !check_over() {
                        engine_turn();
                    }
                } else if Some(mv) == expected {
                    note.set(None);
                    ply.set(p + 1);
                    auto();
                } else {
                    mistakes.update(|m| *m += 1);
                    note.set(Some("Not the book move. Try again.".into()));
                    sound::play("wrong");
                }
            }
            None if own => selected.set(Some(sq)),
            None => {}
        }
    };

    let hint = move || {
        let p = ply.get_untracked();
        if mode.get_untracked() == Mode::Practice && p < n {
            if hinted.get_value() != Some(p) {
                hinted.set_value(Some(p));
                mistakes.update(|m| *m += 1);
            }
            selected.set(Some(move_squares(&moves.with_untracked(|ms| ms[p])).0));
        }
    };

    let board_html = move || {
        let p = ply.get();
        let slide = drawn.get_value().wrapping_add(1) == p;
        drawn.set_value(p);
        positions.with(|ps| {
            let pos: &Chess = &ps[p];
            let sel = selected.get();
            let tg = sel.map(|f| targets(pos, f)).unwrap_or_default();
            board_svg(&BoardState {
                pos,
                flipped: flipped.get(),
                last: (p > 0).then(|| moves.with(|ms| move_squares(&ms[p - 1]))),
                badge: None,
                // Watching: show where the next book move goes.
                arrow: (mode.get() == Mode::Watch && p < len())
                    .then(|| moves.with(|ms| move_squares(&ms[p]))),
                slide,
                selected: sel,
                targets: &tg,
                verdict: None,
                lifted: lifted.get(),
                hint: None,
            })
        })
    };

    let locked = move || mode.get() == Mode::Practice;
    let kb = window_event_listener(leptos::ev::keydown, move |ev| {
        let typing = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|t| matches!(t.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"));
        if typing
            || ev.ctrl_key()
            || ev.meta_key()
            || ev.alt_key()
            || mode.get_untracked() == Mode::Practice
        {
            return;
        }
        match ev.key().as_str() {
            "ArrowLeft" => step(-1),
            "ArrowRight" => step(1),
            "ArrowUp" | "Home" => goto(0),
            "ArrowDown" | "End" => goto(len()),
            "f" | "F" => flipped.update(|f| *f = !*f),
            _ => return,
        }
        ev.prevent_default();
    });
    on_cleanup(move || kb.remove());

    let move_list = move || {
        sans.with(|sans| {
            (0..sans.len().div_ceil(2))
                .map(|r| {
                    let cell = |i: usize| {
                        sans.get(i).cloned().map(|s| {
                            view! {
                                <button class="mv" class:current=move || ply.get() == i + 1 class:offbook={i >= n} class:cont={i >= named && i < from_engine} class:enginemv={i >= from_engine && i < n}
                                    disabled=locked
                                    on:click=move |_| goto(i + 1)><span class="san">{s}</span></button>
                            }
                        })
                    };
                    view! { <div class="mrow"><span class="mno">{format!("{}.", r + 1)}</span>{cell(2 * r)}{cell(2 * r + 1)}</div> }
                })
                .collect_view()
        })
    };

    // Longer lines that continue this one (next steps in the tree).
    let mut next_lines: Vec<usize> = lines()
        .iter()
        .enumerate()
        .filter(|(_, l)| l.moves.len() > named && l.moves.starts_with(&line.moves))
        .map(|(i, _)| i)
        .collect();
    // Direct continuations first.
    next_lines.sort_by_key(|&i| lines()[i].moves.len());
    next_lines.truncate(12);
    let next_practice = next_lines.first().copied();

    // Watch mode: play the line by itself, one move at a time.
    let play_through = move || {
        if autoplay.get_untracked() {
            autoplay.set(false);
            return;
        }
        if ply.get_untracked() >= len() {
            goto(0);
        }
        autoplay.set(true);
        fn tick(autoplay: RwSignal<bool>, ply: RwSignal<usize>, end: usize) {
            set_timeout(
                move || {
                    if autoplay.try_get_untracked() != Some(true) {
                        return;
                    }
                    let p = ply.get_untracked() + 1;
                    if p > end {
                        autoplay.set(false);
                        return;
                    }
                    ply.set(p);
                    if p == end {
                        autoplay.set(false);
                    } else {
                        tick(autoplay, ply, end);
                    }
                },
                Duration::from_millis(AUTOPLAY_MS),
            );
        }
        tick(autoplay, ply, len());
    };
    if practice {
        start_practice();
    }
    // The line this one grows out of.
    let parent = lines()
        .iter()
        .enumerate()
        .filter(|(_, l)| l.moves.len() < named && line.moves.starts_with(&l.moves))
        .max_by_key(|(_, l)| l.moves.len())
        .map(|(i, _)| i);

    // Note on the move just played, while watching the book line.
    let watch_note = move || {
        let p = ply.get();
        if p == 0 || p > n {
            return None;
        }
        let (before, mv) = positions.with(|ps| moves.with(|ms| (ps[p - 1].clone(), ms[p - 1])));
        // The book's reply: the line's next move, or the main continuation past its end.
        let next = moves.with(|ms| ms.get(p).copied()).or_else(|| {
            let here: Vec<String> = sans.with(|s| s[..p].to_vec());
            let (san, _, _) = review_core::teach::alternatives(&here).into_iter().next()?;
            let after = positions.with(|ps| ps[p].clone());
            shakmaty::san::San::from_ascii(san.as_bytes())
                .ok()?
                .to_move(&after)
                .ok()
        });
        let note = review_core::teach::move_note(&before, &mv, next.as_ref(), line_gambit);
        let san = sans.with(|s| s[p - 1].clone());
        let num = move_no(p - 1);
        Some(format!("{num} {san}: {note}"))
    };
    let so_far = move || {
        let p = ply.get().min(n);
        if p == 0 {
            return None;
        }
        let here: Vec<String> = sans.with(|s| s[..p].to_vec());
        review_core::teach::named_so_far(&here).map(|l| l.name)
    };

    let side_label = move || {
        if side.get() == Color::White {
            "White"
        } else {
            "Black"
        }
    };
    // The opening's main move order goes by its plain name; other move orders keep their moves.
    let title = if unique().keep.binary_search(&index).is_ok() {
        line.name.to_string()
    } else {
        line.title()
    };
    let (eco, name) = (line.eco, line.name);
    let desc = blurb(name);
    let elo_picker = move || {
        view! {
            <select class="select" aria-label="Stockfish strength" on:change=move |ev| {
                if let Ok(e) = event_target_value(&ev).parse() { elo.set(e) }
            }>
                {ELOS.iter().map(|&e| view! { <option value=e.to_string() selected=move || elo.get() == e>{level_label(e)}</option> }).collect_view()}
            </select>
        }
    };

    view! {
        <section class="opening-page">
            <div class="review-head">
                <button class="btn ghost" on:click=move |_| go(Route::Openings)><Ico name="back"/>"Openings"</button>
                <div class="review-title">
                    <h2>{move || is_learned.get().then(|| view! { <span class="op-check" title="Learned"><Ico name="check"/></span> })}{title}</h2>
                    <div class="muted small">{format!("{eco} · {} · {}", numbered(&line.moves), depth_label(named, n - named))}</div>
                    {desc.map(|b| view! { <p class="op-desc">{b}</p> })}
                </div>
            </div>
            <div class="pz-layout">
                <div class="board-col">
                    <PlayBoard html=Signal::derive(board_html) flipped=flipped selected=selected lifted=lifted piece_at=move |sq: u8| positions.with_untracked(|ps| piece_id_at(&ps[ply.get_untracked()], sq)) on_square=on_square side=side/>
                    <div class="controls op-controls">
                        <button class="btn icon" aria-label="Start" disabled=locked on:click=move |_| goto(0) inner_html=ICON_FIRST></button>
                        <button class="btn icon" aria-label="Previous move" disabled=locked on:click=move |_| step(-1) inner_html=ICON_PREV></button>
                        <button class="btn icon" aria-label="Next move" disabled=locked on:click=move |_| step(1) inner_html=ICON_NEXT></button>
                        <button class="btn icon" aria-label="Latest move" disabled=locked on:click=move |_| goto(len()) inner_html=ICON_LAST></button>
                        <button class="btn icon" aria-label="Flip board" on:click=move |_| flipped.update(|f| *f = !*f) inner_html=ICON_FLIP></button>
                    </div>
                </div>
                <div class="panel pz-panel">
                    {move || (mode.get() != Mode::Play).then(|| so_far().map(|n| view! { <div class="op-now"><span class="muted">"You’re in "</span><b>{n}</b></div> })).flatten()}
                    <div class="comment pz-msg"
                        class:wrong=move || note.with(|m| m.as_deref().is_some_and(|m| m.starts_with("Not") || m.contains("Stockfish wins")))
                        class:ok=move || note.with(|m| m.as_deref().is_some_and(|m| m.starts_with("You know") || m.ends_with("win!")))>
                        <span class="c-text">{move || match (mode.get(), note.get()) {
                            (_, Some(m)) => m,
                            (Mode::Watch, None) => watch_note().unwrap_or_else(|| "Starting position. Press Play through, or step through the moves.".to_string()),
                            (Mode::Practice, None) => {
                                let p = ply.get();
                                let mine = (p..n).filter(|&i| turn_at(i) == side.get()).count();
                                let total = (from.get()..n).filter(|&i| turn_at(i) == side.get()).count();
                                if turn_at(p) == side.get() {
                                    format!("Move {} of {total}: play the book move as {}.", total - mine + 1, side_label())
                                } else { "…".to_string() }
                            }
                            (Mode::Play, None) => {
                                if ply.get() != len() { "Viewing an earlier move. Go to the latest move to play.".to_string() }
                                else if turn_at(len()) == side.get() { format!("Your move as {}. Out of book: play your own moves.", side_label()) }
                                else { "Stockfish is thinking…".to_string() }
                            }
                        }}</span>
                    </div>
                    {move || (mode.get() == Mode::Practice).then(watch_note).flatten().map(|t| view! { <div class="op-note">{t}</div> })}
                    <div class="row pz-actions">
                        {move || match mode.get() {
                            Mode::Watch => view! {
                                <button class="btn" on:click=move |_| play_through()>{move || if autoplay.get() { view! { <Ico name="pause"/>"Pause" }.into_any() } else { view! { <Ico name="play"/>"Play through" }.into_any() }}</button>
                                <button class="btn primary" on:click=move |_| go(Route::BookLesson(index, false))><Ico name="book"/>"Guided lesson"</button>
                                <button class="btn" on:click=move |_| start_practice()>{move || format!("Quick practice as {}", side_label())}</button>
                                <button class="btn" on:click=move |_| side.update(|s| *s = !*s)>"Switch side"</button>
                                {move || { let p = ply.get(); (p > 0 && p < n).then(|| view! {
                                    <button class="btn" on:click=move |_| practice_from(p)>{format!("Practise from move {}", p / 2 + 1)}</button>
                                }) }}
                            }.into_any(),
                            Mode::Practice if ply.get() >= n => view! {
                                <button class="btn" on:click=move |_| practice_from(from.get_untracked())>"Again"</button>
                                {match next_practice {
                                    Some(j) => view! { <button class="btn primary" on:click=move |_| {
                                        crate::util::session_set("op_side", if side.get_untracked() == Color::Black { "b" } else { "w" });
                                        go(Route::Opening(j, true))
                                    }>"Next line"<Ico name="next"/></button> }.into_any(),
                                    None => view! { <button class="btn" on:click=move |_| watch()>"Done"</button> }.into_any(),
                                }}
                            }.into_any(),
                            Mode::Practice => view! {
                                <button class="btn" on:click=move |_| hint()>"Hint"</button>
                                <button class="btn" on:click=move |_| practice_from(from.get_untracked())>"Restart"</button>
                                <button class="btn" on:click=move |_| watch()>"Done"</button>
                            }.into_any(),
                            Mode::Play => view! {
                                <button class="btn" on:click=move |_| watch()>"Back to the line"</button>
                            }.into_any(),
                        }}
                    </div>
                    <div class="row pz-actions op-play">
                        {elo_picker}
                        <button class="btn" class:primary=move || { mode.get() == Mode::Practice && ply.get() >= n }
                            on:click=move |_| start_play()>{move || if mode.get() == Mode::Play { "New game".to_string() } else { format!("Play on vs Stockfish as {}", side_label()) }}</button>
                    </div>
                    <div class="card movelist">{move_list}</div>
                    {(n > named).then(|| view! {
                        <div class="op-legend muted small">
                            <span><i class="lg named"></i>"Named line"</span>
                            {(from_engine > named).then(|| view! { <span><i class="lg cont"></i>"Main line from master games"</span> })}
                            {(n > from_engine).then(|| view! { <span><i class="lg enginemv"></i>"Stockfish"</span> })}
                        </div>
                    })}
                    {move || (mode.get() == Mode::Watch).then(|| {
                        let p = ply.get();
                        let here: Vec<String> = sans.with(|s| s[..p.min(s.len())].to_vec());
                        let alts = review_core::teach::alternatives(&here);
                        let this_next = sans.with(|s| s.get(p).cloned());
                        (!alts.is_empty()).then(|| view! {
                            <div class="op-related">
                                <div class="muted small">{if p == 0 { "First moves".to_string() } else { format!("Other moves here ({} in the book)", alts.len()) }}</div>
                                <div class="op-alts">
                                    {alts.into_iter().take(10).map(|(san, idx, count)| {
                                        let mine = this_next.as_deref() == Some(san);
                                        let l = &lines()[idx];
                                        let label = format!("{}{}", l.variation().unwrap_or(l.family()), l.detail.as_ref().map(|d| format!(" ({d})")).unwrap_or_default());
                                        let num = move_no(p);
                                        view! {
                                            <button class="op-alt" class:mine=mine title=l.title() on:click=move |_| {
                                                if mine { step(1); } else {
                                                    crate::util::session_set("op_ply", &(p + 1).to_string());
                                                    go(Route::Opening(idx, false));
                                                }
                                            }>
                                                <span class="op-alt-move">{num}" "{san}</span>
                                                <span class="op-alt-name">{label}</span>
                                                <span class="op-alt-n">{if mine { "this line".to_string() } else { format!("{count}") }}</span>
                                            </button>
                                        }
                                    }).collect_view()}
                                </div>
                            </div>
                        })
                    }).flatten()}
                    {unique().others.get(&index).map(|v| {
                        let mut v = v.clone();
                        v.sort_by_key(|&i| lines()[i].moves.len());
                        let n = v.len();
                        view! {
                            <div class="op-related">
                                <div class="muted small">{format!("Same opening, {n} other move order{}", if n == 1 { "" } else { "s" })}</div>
                                <div class="list">{v.into_iter().take(6).map(|i| {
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
                    })}
                    {parent.map(|i| view! {
                        <div class="op-related"><div class="muted small">"Grows out of"</div><div class="list">{line_row(i, learned().contains(&i))}</div></div>
                    })}
                </div>
            </div>
        </section>
    }
    .into_any()
}
