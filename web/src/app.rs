//! Top-level app: hash routing, shared state and the page shell.
use crate::board::SPRITE;
use crate::util;
use leptos::prelude::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    Home,
    Games { user: String, month: Option<(u32, u32)> },
    Review { user: String, year: u32, month: u32, id: String },
    Pgn,
}

impl Route {
    pub fn parse(hash: &str) -> Route {
        let h = hash.trim_start_matches('#').trim_start_matches('/');
        let parts: Vec<&str> = h.split('/').filter(|p| !p.is_empty()).collect();
        let dec = |s: &str| js_sys::decode_uri_component(s).ok().and_then(|v| v.as_string()).unwrap_or_else(|| s.to_string());
        match parts.as_slice() {
            ["u", user] => Route::Games { user: dec(user), month: None },
            ["u", user, y, m] => match (y.parse(), m.parse()) {
                (Ok(y), Ok(m)) => Route::Games { user: dec(user), month: Some((y, m)) },
                _ => Route::Games { user: dec(user), month: None },
            },
            ["r", user, y, m, id] => match (y.parse(), m.parse()) {
                (Ok(year), Ok(month)) => Route::Review { user: dec(user), year, month, id: dec(id) },
                _ => Route::Home,
            },
            ["pgn"] => Route::Pgn,
            _ => Route::Home,
        }
    }

    pub fn to_hash(&self) -> String {
        let enc = |s: &str| String::from(js_sys::encode_uri_component(s));
        match self {
            Route::Home => "#/".into(),
            Route::Games { user, month: None } => format!("#/u/{}", enc(user)),
            Route::Games { user, month: Some((y, m)) } => format!("#/u/{}/{y}/{m:02}", enc(user)),
            Route::Review { user, year, month, id } => format!("#/r/{}/{year}/{month:02}/{}", enc(user), enc(id)),
            Route::Pgn => "#/pgn".into(),
        }
    }
}

pub fn go(r: Route) {
    util::set_hash(&r.to_hash());
}

#[derive(Clone, Copy)]
pub struct Ctx {
    pub pasted_pgn: RwSignal<Option<String>>,
    pub depth: RwSignal<u32>,
}

pub fn ctx() -> Ctx {
    expect_context::<Ctx>()
}

#[component]
pub fn App() -> impl IntoView {
    let route = RwSignal::new(Route::parse(&util::current_hash()));
    let depth = util::store_get("depth").and_then(|d| d.parse().ok()).filter(|d| [10u32, 14, 18, 22].contains(d)).unwrap_or(14);
    provide_context(Ctx { pasted_pgn: RwSignal::new(None), depth: RwSignal::new(depth) });

    let handle = window_event_listener(leptos::ev::hashchange, move |_| {
        let r = Route::parse(&util::current_hash());
        if route.get_untracked() != r {
            route.set(r);
            util::window().scroll_to_with_x_and_y(0.0, 0.0);
        }
    });
    on_cleanup(move || handle.remove());

    let page = move || match route.get() {
        Route::Home => view! { <crate::home::Home/> }.into_any(),
        Route::Games { user, month } => view! { <crate::games::Games user=user month=month/> }.into_any(),
        Route::Review { user, year, month, id } => {
            view! { <crate::review_view::ChessComReview user=user year=year month=month id=id/> }.into_any()
        }
        Route::Pgn => view! { <crate::review_view::PgnReview/> }.into_any(),
    };

    // Theme: saved choice, else the OS preference. Applied as data-theme on <html>.
    let prefers_dark = util::window().match_media("(prefers-color-scheme: dark)").ok().flatten().map(|m| m.matches()).unwrap_or(false);
    let dark = RwSignal::new(match util::store_get("theme").as_deref() {
        Some("dark") => true,
        Some("light") => false,
        _ => prefers_dark,
    });
    Effect::new(move |_| {
        let t = if dark.get() { "dark" } else { "light" };
        if let Some(el) = util::window().document().and_then(|d| d.document_element()) {
            let _ = el.set_attribute("data-theme", t);
        }
    });
    let toggle_theme = move |_| {
        dark.update(|d| *d = !*d);
        util::store_set("theme", if dark.get_untracked() { "dark" } else { "light" });
    };

    view! {
        <div inner_html=SPRITE style="position:absolute;width:0;height:0;overflow:hidden"></div>
        <header class="topbar">
            <a class="brand" href="#/">
                <span class="brand-mark" aria-hidden="true">"♞"</span>
                <span class="brand-name">"Hindsight"</span>
            </a>
            <div class="topbar-right">
                <span class="topbar-tag">"Stockfish 19"</span>
                <button class="theme-btn" on:click=toggle_theme
                    aria-label=move || if dark.get() { "Switch to light theme" } else { "Switch to dark theme" }
                    title=move || if dark.get() { "Light theme" } else { "Dark theme" }>
                    {move || if dark.get() {
                        view! { <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><circle cx="12" cy="12" r="4.5" fill="none" stroke="currentColor" stroke-width="1.8"/><g stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4"/></g></svg> }.into_any()
                    } else {
                        view! { <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/></svg> }.into_any()
                    }}
                </button>
            </div>
        </header>
        <main class="page">{page}</main>
        <footer class="footer">
            "Engine: "<a href="https://stockfishchess.org" target="_blank" rel="noopener">"Stockfish 19"</a>" (GPLv3), run locally. Games from the "<a class="cc-word" href="https://www.chess.com" target="_blank" rel="noopener" aria-label="chess.com"><img class="wm light" src="brand/chesscom-wordmark-negative.svg" alt="chess.com" height="14"/><img class="wm dark" src="brand/chesscom-wordmark.svg" alt="chess.com" height="14"/></a>" public API. Pieces by Cburnett (CC BY-SA 3.0). Not affiliated with chess.com."
        </footer>
    }
}
