//! Progress on this device: the stat tiles and favourite openings, plus small text helpers.
use super::sync::ctx;
use crate::util;
use leptos::prelude::*;
use wasm_bindgen::JsValue;

pub(super) fn ago(ms: f64) -> String {
    let s = ((js_sys::Date::now() - ms) / 1000.0).max(0.0) as u64;
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        _ => format!("{} h ago", s / 3600),
    }
}

pub(super) fn month_year(ms: f64) -> String {
    let d = js_sys::Date::new(&JsValue::from_f64(ms));
    const M: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    format!("{} {}", M[d.get_month() as usize % 12], d.get_full_year())
}

/// Progress on this device, for the stat tiles.
pub(super) struct Stats {
    rating: Option<i32>,
    played: u32,
    streak: u32,
    lines: usize,
    /// None until the opening book has loaded (`tiles` fetches it).
    openings: Option<usize>,
    due: usize,
}

impl Stats {
    /// Whether there's anything to show yet.
    pub(super) fn any(&self) -> bool {
        self.played > 0
            || self.streak > 0
            || self.lines > 0
            || util::store_get("op_learned").is_some_and(|s| !s.is_empty())
    }
}

pub(super) fn stats() -> Stats {
    let played = util::store_get("puz_played")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    Stats {
        rating: util::store_get("puz_rating")
            .and_then(|v| v.parse().ok())
            .filter(|_| played > 0),
        played,
        streak: crate::pages::learn::streak(),
        lines: crate::pages::learn::lines_learned(),
        openings: crate::pages::openings::practised_count(),
        due: crate::pages::learn::due_count(),
    }
}

pub(super) fn tiles(st: &Stats) -> impl IntoView {
    let tile = |n: String, label: &'static str, href: &'static str, icon: Option<&'static str>| {
        view! {
            <a class="acct-tile" href=href>
                <span class="acct-tile-n">
                    {icon.map(|i| view! { <span class="acct-tile-ico" inner_html=crate::ui::icons::ui(i)></span> })}
                    {n}
                </span>
                <span class="acct-tile-l">{label}</span>
            </a>
        }
    };
    // Counting openings once per name needs the opening book; fetch it if needed.
    let openings = RwSignal::new(st.openings);
    if st.openings.is_none() {
        leptos::task::spawn_local(async move {
            if crate::services::assets::opening_book().await.is_ok() {
                let _ = openings.try_set(crate::pages::openings::practised_count());
            }
        });
    }
    let tile_live = |n: RwSignal<Option<usize>>, label: &'static str| {
        view! {
            <a class="acct-tile" href="#/openings">
                <span class="acct-tile-n">{move || n.get().map_or("\u{2013}".to_string(), |n| n.to_string())}</span>
                <span class="acct-tile-l">{label}</span>
            </a>
        }
    };
    view! {
        <div class="acct-tiles">
            {tile(st.rating.map(|r| r.to_string()).unwrap_or("\u{2013}".into()), "Puzzle rating", "#/puzzles", None)}
            {tile(st.played.to_string(), "Puzzles played", "#/puzzles", None)}
            {tile(st.streak.to_string(), "Day streak", "#/openings", (st.streak > 0).then_some("flame"))}
            {tile(st.lines.to_string(), "Lines learned", "#/openings", None)}
            {tile_live(openings, "Openings practised")}
            {tile(st.due.to_string(), "Lines to review today", "#/learn/review", None)}
        </div>
    }
}

pub(super) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The openings page for a family name.
fn family_hash(name: &str) -> String {
    crate::app::Route::OpeningFamily(name.to_string()).to_hash()
}

/// The opening played most with one colour, its record, and the next few.
fn side_card(log: &[review_core::played::Played], white: bool) -> impl IntoView {
    let mine: Vec<_> = log.iter().filter(|p| p.white == white).cloned().collect();
    let fams = review_core::played::families(&mine);
    let side = if white { "White" } else { "Black" };
    let head = view! {
        <p class="acct-side-head">
            <span class=format!("side-dot {}", side.to_lowercase())></span>
            {format!("As {side}")}
            <span class="muted small">{plural(mine.len(), "game", "games")}</span>
        </p>
    };
    let Some(top) = fams.first().cloned() else {
        return view! {
            <div class="acct-side">
                {head}
                <p class="muted small">{format!("No games as {side} yet.")}</p>
            </div>
        }
        .into_any();
    };
    let variation = top
        .top_line
        .0
        .split_once(':')
        .map(|(_, v)| v.trim().to_string())
        .filter(|_| top.top_line.1 > 1 || top.games == 1);
    let pct = |n: usize| n as f64 * 100.0 / top.games.max(1) as f64;
    let share = top.games * 100 / mine.len().max(1);
    let max = top.games.max(1);
    let others = fams
        .iter()
        .skip(1)
        .take(4)
        .map(|f| {
            view! {
                <li>
                    <a class="acct-fav-name" href=family_hash(&f.name)>{f.name.clone()}</a>
                    <span class="acct-fav-bar"><span style=format!("width:{}%", f.games * 100 / max)></span></span>
                    <span class="muted small">{f.games}</span>
                </li>
            }
        })
        .collect_view();
    let has_others = fams.len() > 1;
    view! {
        <div class="acct-side">
            {head}
            <p class="acct-fav-top"><a href=family_hash(&top.name)>{top.name.clone()}</a></p>
            {variation.map(|v| view! { <p class="muted acct-fav-var">{v}</p> })}
            <p class="acct-fav-meta">
                {format!("{} \u{b7} {share}% of your {side} games", plural(top.games, "game", "games"))}
                {top.accuracy.map(|a| format!(" \u{b7} {a:.0}% accuracy"))}
            </p>
            <div class="acct-wdl" title="Wins, draws and losses">
                <span class="w" style=format!("width:{}%", pct(top.wins))></span>
                <span class="d" style=format!("width:{}%", pct(top.draws))></span>
                <span class="l" style=format!("width:{}%", pct(top.losses))></span>
            </div>
            <p class="muted small">{format!("{} won \u{b7} {} drawn \u{b7} {} lost", top.wins, top.draws, top.losses)}</p>
            <a class="acct-study" href=family_hash(&top.name)>"Study its lines"</a>
            {has_others.then(|| view! {
                <p class="acct-fav-label acct-also">"Also played"</p>
                <ul class="acct-fav-list">{others}</ul>
            })}
        </div>
    }
    .into_any()
}

/// Favourite openings as White and as Black, from scanned and reviewed games.
pub(super) fn favourites() -> impl IntoView {
    let sc = crate::services::scan::ctx();
    let s = ctx();
    move || {
        sc.found.track();
        s.pulled.track();
        let log = crate::services::scan::all_games();
        if log.is_empty() {
            let linked = !sc.linked.get().accounts().is_empty();
            return view! {
                <div class="acct-fav empty-fav">
                    <p class="acct-fav-label">"Favourite openings"</p>
                    <p class="muted">{if linked {
                        "Your games show up here as soon as the scan of your linked account finds them."
                    } else {
                        "Link your chess.com or Lichess account below and every game you\u{2019}ve played is scanned for the openings you play most. Games you review count too."
                    }}</p>
                </div>
            }
            .into_any();
        }
        view! {
            <div class="acct-fav">
                {side_card(&log, true)}
                {side_card(&log, false)}
            </div>
        }
        .into_any()
    }
}
