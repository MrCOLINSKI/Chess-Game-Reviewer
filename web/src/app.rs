//! Top-level app: hash routing, shared state and the page shell.
use crate::services::assets::WithBook;
use crate::util;
use leptos::prelude::*;

/// The Hindsight mark: a Staunton knight facing left (looking back).
const BRAND_GLYPH: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-0.6 0.8 47.2 47.2" fill="currentColor"><path fill-rule="evenodd" d="M11.4 37.2 C10.4 31.6 13.2 28.2 19.6 25.6 C15.8 25.8 12.6 27.9 9.4 27.9 Q4.6 27.9 4.2 23.8 Q3.6 21.6 4.6 20.1 L15.4 4.4 Q16.2 1.6 18.8 1 L19.8 5.2 L21.4 3.8 Q22.4 2 24.6 1.6 Q25.6 3.8 25.1 6.6 C34 8.6 39.6 17.4 38.4 30 L37.8 37.2 Z M12.8 15.8 L18.2 12 L17.9 16.1 Z M26 9.4 C34.2 11.4 38 19.2 35 30.4 C34.6 20.4 31.8 13.6 26 9.4 Z M10 38.4 H39.2 L40 41.6 H9.2 Z M8.4 43 H40.8 Q42.4 43 42.4 44.6 V46 Q42.4 47.6 40.8 47.6 H8.4 Q6.8 47.6 6.8 46 V44.6 Q6.8 43 8.4 43 Z"/></svg>"#;

/// Where a player's games come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    ChessCom,
    Lichess,
}

impl Site {
    pub fn name(self) -> &'static str {
        match self {
            Site::ChessCom => "chess.com",
            Site::Lichess => "Lichess",
        }
    }
    /// The site picked last on the home page.
    pub fn remembered() -> Site {
        if util::store_get("site").as_deref() == Some("lichess") {
            Site::Lichess
        } else {
            Site::ChessCom
        }
    }
    pub fn remember(self) {
        util::store_set(
            "site",
            if self == Site::Lichess {
                "lichess"
            } else {
                "chesscom"
            },
        );
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    Home,
    /// A player's games; month (0, 0) is Lichess's "Latest games".
    Games {
        site: Site,
        user: String,
        month: Option<(u32, u32)>,
    },
    Review {
        site: Site,
        user: String,
        year: u32,
        month: u32,
        id: String,
    },
    Pgn,
    /// A game against Stockfish.
    Play,
    Puzzles,
    /// Today's puzzle, the same for everyone.
    DailyPuzzle,
    Openings,
    /// One opening family's lines, by variation.
    OpeningFamily(String),
    /// A book line; `true` starts practising it right away.
    Opening(usize, bool),
    /// A course's overview.
    Course(usize),
    /// A course chapter; `true` plays it from memory.
    Lesson(usize, usize, bool),
    /// Guided lesson for a book line: (line index, from memory).
    BookLesson(usize, bool),
    /// The next line due for review.
    ReviewDue,
    /// Plays the due lines one after another.
    ReviewNext,
    /// Sign in / profile.
    Account,
    /// What the site stores.
    Privacy,
    /// Positions from the player's own games where they went wrong.
    Mistakes,
}

impl Route {
    pub fn parse(hash: &str) -> Route {
        let h = hash.trim_start_matches('#').trim_start_matches('/');
        let parts: Vec<&str> = h.split('/').filter(|p| !p.is_empty()).collect();
        let dec = |s: &str| {
            js_sys::decode_uri_component(s)
                .ok()
                .and_then(|v| v.as_string())
                .unwrap_or_else(|| s.to_string())
        };
        let site = |p: &str| {
            if p.starts_with('l') {
                Site::Lichess
            } else {
                Site::ChessCom
            }
        };
        match parts.as_slice() {
            [s @ ("u" | "lu"), user] => Route::Games {
                site: site(s),
                user: dec(user),
                month: None,
            },
            [s @ ("u" | "lu"), user, y, m] => match (y.parse(), m.parse()) {
                (Ok(y), Ok(m)) => Route::Games {
                    site: site(s),
                    user: dec(user),
                    month: Some((y, m)),
                },
                _ => Route::Games {
                    site: site(s),
                    user: dec(user),
                    month: None,
                },
            },
            [s @ ("r" | "lr"), user, y, m, id] => match (y.parse(), m.parse()) {
                (Ok(year), Ok(month)) => Route::Review {
                    site: site(s),
                    // "~": a game opened from a link, with no player.
                    user: if *user == "~" {
                        String::new()
                    } else {
                        dec(user)
                    },
                    year,
                    month,
                    id: dec(id),
                },
                _ => Route::Home,
            },
            ["pgn"] => Route::Pgn,
            ["play"] => Route::Play,
            ["puzzles"] => Route::Puzzles,
            ["puzzles", "daily"] => Route::DailyPuzzle,
            ["puzzles", "mistakes"] => Route::Mistakes,
            ["openings"] => Route::Openings,
            ["openings", "family", f] => Route::OpeningFamily(dec(f)),
            ["openings", i] => i
                .parse()
                .map(|i| Route::Opening(i, false))
                .unwrap_or(Route::Openings),
            ["openings", i, "learn"] => i
                .parse()
                .map(|i| Route::BookLesson(i, false))
                .unwrap_or(Route::Openings),
            ["openings", i, "learn", "drill"] => i
                .parse()
                .map(|i| Route::BookLesson(i, true))
                .unwrap_or(Route::Openings),
            ["openings", i, "practice"] => i
                .parse()
                .map(|i| Route::Opening(i, true))
                .unwrap_or(Route::Openings),
            ["learn", "review"] => Route::ReviewDue,
            ["learn", "review", "next"] => Route::ReviewNext,
            ["account"] => Route::Account,
            ["privacy"] => Route::Privacy,
            ["learn", slug] => crate::pages::learn::course_index(slug)
                .map(Route::Course)
                .unwrap_or(Route::Openings),
            ["learn", slug, i, rest @ ..] => {
                match (crate::pages::learn::course_index(slug), i.parse()) {
                    (Some(c), Ok(i)) => Route::Lesson(c, i, rest == ["drill"]),
                    _ => Route::Openings,
                }
            }
            _ => Route::Home,
        }
    }

    pub fn to_hash(&self) -> String {
        let enc = |s: &str| String::from(js_sys::encode_uri_component(s));
        match self {
            Route::Home => "#/".into(),
            Route::Games {
                site,
                user,
                month: None,
            } => format!("#/{}/{}", prefix(*site, "u"), enc(user)),
            Route::Games {
                site,
                user,
                month: Some((y, m)),
            } => format!("#/{}/{}/{y}/{m:02}", prefix(*site, "u"), enc(user)),
            Route::Review {
                site,
                user,
                year,
                month,
                id,
            } => format!(
                "#/{}/{}/{year}/{month:02}/{}",
                prefix(*site, "r"),
                if user.is_empty() {
                    "~".into()
                } else {
                    enc(user)
                },
                enc(id)
            ),
            Route::Pgn => "#/pgn".into(),
            Route::Play => "#/play".into(),
            Route::Puzzles => "#/puzzles".into(),
            Route::DailyPuzzle => "#/puzzles/daily".into(),
            Route::Mistakes => "#/puzzles/mistakes".into(),
            Route::Openings => "#/openings".into(),
            Route::OpeningFamily(f) => format!("#/openings/family/{}", enc(f)),
            Route::Opening(i, false) => format!("#/openings/{i}"),
            Route::Opening(i, true) => format!("#/openings/{i}/practice"),
            Route::Course(c) => format!("#/learn/{}", slug(*c)),
            Route::Lesson(c, i, drill) => {
                format!(
                    "#/learn/{}/{i}{}",
                    slug(*c),
                    if *drill { "/drill" } else { "" }
                )
            }
            Route::ReviewDue => "#/learn/review".into(),
            Route::ReviewNext => "#/learn/review/next".into(),
            Route::Account => "#/account".into(),
            Route::Privacy => "#/privacy".into(),
            Route::BookLesson(i, d) => {
                format!("#/openings/{i}/learn{}", if *d { "/drill" } else { "" })
            }
        }
    }
}

/// "u" / "r" for chess.com, "lu" / "lr" for Lichess.
fn prefix(site: Site, p: &str) -> String {
    match site {
        Site::ChessCom => p.to_string(),
        Site::Lichess => format!("l{p}"),
    }
}

fn slug(c: usize) -> &'static str {
    review_core::course::courses()
        .get(c)
        .map(|c| c.slug.as_str())
        .unwrap_or("")
}

pub fn go(r: Route) {
    util::set_hash(&r.to_hash());
}

/// The page the current history entry was opened from, if it was opened inside the app.
pub fn came_from() -> Option<Route> {
    util::history_get("from")
        .filter(|h| !h.is_empty())
        .map(|h| Route::parse(&h))
}

/// Whether two routes show the same page (a player's games in any month, a line watched
/// or practised).
fn same_page(a: &Route, b: &Route) -> bool {
    match (a, b) {
        (
            Route::Games {
                site: s1, user: u1, ..
            },
            Route::Games {
                site: s2, user: u2, ..
            },
        ) => s1 == s2 && u1.eq_ignore_ascii_case(u2),
        (Route::Opening(i, _), Route::Opening(j, _)) => i == j,
        _ => a == b,
    }
}

/// An in-app Back button: steps back through history when that is where the page was
/// opened from (so the list keeps its filters and scroll, and history doesn't grow),
/// otherwise opens `r`.
pub fn back_to(r: Route) {
    if came_from().is_some_and(|f| same_page(&f, &r)) {
        if let Ok(h) = util::window().history() {
            if h.back().is_ok() {
                return;
            }
        }
    }
    go(r);
}

/// The tab title for a page: what it is first, so tabs and the Back menu tell pages apart.
fn page_title(r: &Route) -> String {
    let course = |c: usize| {
        review_core::course::courses()
            .get(c)
            .map(|c| c.name.clone())
            .unwrap_or_default()
    };
    let what = match r {
        Route::Home => return "Hindsight \u{b7} Chess game review".into(),
        Route::Games { user, .. } => format!("{user}'s games"),
        Route::Review { .. } | Route::Pgn => "Game review".into(),
        Route::Play => "Play Stockfish".into(),
        Route::Puzzles => "Puzzles".into(),
        Route::DailyPuzzle => "Daily puzzle".into(),
        Route::Mistakes => "Your mistakes".into(),
        Route::OpeningFamily(f) => f.clone(),
        Route::Opening(i, _) | Route::BookLesson(i, _) => review_core::book::lines()
            .get(*i)
            .map(|l| l.name.to_string())
            .unwrap_or_else(|| "Openings".into()),
        Route::Openings => "Openings".into(),
        Route::Course(c) | Route::Lesson(c, ..) => course(*c),
        Route::ReviewDue | Route::ReviewNext => "Your lines".into(),
        Route::Account => "Profile".into(),
        Route::Privacy => "Privacy".into(),
    };
    format!("{what} \u{b7} Hindsight")
}

fn set_title(r: &Route) {
    if let Some(d) = util::window().document() {
        d.set_title(&page_title(r));
    }
}

/// A hash that fell back to Home or Openings (unknown page, bad course or index) is
/// replaced by that page's own address, so the URL matches what is shown.
fn fix_fallback_hash(r: &Route) {
    let hash = util::current_hash();
    let canon = r.to_hash();
    let fallback = matches!(r, Route::Home | Route::Openings);
    if fallback
        && !matches!(hash.as_str(), "" | "#")
        && hash.trim_end_matches('/') != canon.trim_end_matches('/')
    {
        util::replace_hash(&canon);
    }
}

const ICON_SOUND: &str = r#"<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5 6 9H3v6h3l5 4z" fill="currentColor"/><path d="M15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13"/></svg>"#;
const ICON_MUTED: &str = r#"<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5 6 9H3v6h3l5 4z" fill="currentColor"/><path d="m16 9 6 6M22 9l-6 6"/></svg>"#;

/// Engine depth choices shown in the review screen.
pub const DEPTHS: [(u32, &str); 4] = [
    (10, "Quick (10)"),
    (14, "Normal (14)"),
    (18, "Deep (18)"),
    (22, "Max (22)"),
];
const DEFAULT_DEPTH: u32 = 14;

#[derive(Clone, Copy)]
pub struct Ctx {
    pub depth: RwSignal<u32>,
}

impl Ctx {
    /// Change the analysis depth and remember it for next time.
    pub fn set_depth(&self, d: u32) {
        util::store_set("depth", &d.to_string());
        if self.depth.get_untracked() != d {
            self.depth.set(d);
        }
    }
}

pub fn ctx() -> Ctx {
    expect_context::<Ctx>()
}

#[component]
pub fn App() -> impl IntoView {
    let route = RwSignal::new(Route::parse(&util::current_hash()));
    // Opened from outside the app (or reloaded, which keeps the entry's own "from").
    if util::history_get("from").is_none() {
        util::history_set("from", "");
    }
    fix_fallback_hash(&route.get_untracked());
    // The hash of the page shown, recorded as "from" on the next new history entry.
    let shown = StoredValue::new(util::current_hash());
    Effect::new(move |_| {
        let r = route.get();
        set_title(&r);
        // A line's page is named after the line once the opening book is in; an index
        // the book doesn't have goes to the Openings page.
        if let Route::Opening(i, _) | Route::BookLesson(i, _) = r {
            leptos::task::spawn_local(async move {
                if crate::services::assets::opening_book().await.is_ok()
                    && route.get_untracked() == r
                {
                    if i >= review_core::book::lines().len() {
                        util::replace_hash(&Route::Openings.to_hash());
                    } else {
                        set_title(&r);
                    }
                }
            });
        }
    });
    let depth = util::store_get("depth")
        .and_then(|d| d.parse().ok())
        .filter(|d| DEPTHS.iter().any(|(x, _)| x == d))
        // The JavaScript engine build is several times slower: start lighter.
        .unwrap_or(if crate::services::engine::compat_engine() {
            10
        } else {
            DEFAULT_DEPTH
        });
    provide_context(Ctx {
        depth: RwSignal::new(depth),
    });

    // Scroll position lives in each history entry: Back returns to where you were,
    // a new page starts at the top.
    if let Ok(h) = util::window().history() {
        let _ = h.set_scroll_restoration(web_sys::ScrollRestoration::Manual);
    }
    let save_timer = StoredValue::new(None::<leptos::leptos_dom::helpers::TimeoutHandle>);
    let scroll = window_event_listener(leptos::ev::scroll, move |_| {
        if let Some(t) = save_timer.get_value() {
            t.clear();
        }
        save_timer.set_value(
            set_timeout_with_handle(util::save_scroll, std::time::Duration::from_millis(150)).ok(),
        );
    });
    // A click may navigate: store the position first (the debounced save may not have run).
    // Capture phase, so it runs before the click's own handler changes the hash.
    let click = wasm_bindgen::closure::Closure::<dyn Fn()>::new(util::save_scroll);
    let _ = util::window().add_event_listener_with_callback_and_bool(
        "click",
        wasm_bindgen::JsCast::unchecked_ref(click.as_ref()),
        true,
    );
    click.forget();
    let handle = window_event_listener(leptos::ev::hashchange, move |_| {
        let hash = util::current_hash();
        // A new entry remembers the page it was opened from (a replaced one keeps the
        // replaced entry's); entries met again through Back or Forward already know.
        let carried = util::take_carried_from();
        if util::history_get("from").is_none() {
            let from = carried.unwrap_or_else(|| shown.get_value());
            util::history_set("from", &from);
        }
        shown.set_value(hash.clone());
        let r = Route::parse(&hash);
        fix_fallback_hash(&r);
        if route.get_untracked() != r {
            if let Some(t) = save_timer.get_value() {
                t.clear();
            }
            let y = util::saved_scroll();
            route.set(r);
            util::restore_scroll(y.unwrap_or(0.0));
            // The link or button that opened the page was replaced with it: keyboard and
            // screen reader users carry on from the new page rather than from nowhere.
            set_timeout(
                || {
                    let lost = util::window()
                        .document()
                        .and_then(|d| d.active_element())
                        .is_none_or(|e| e.tag_name() == "BODY");
                    if lost {
                        focus_main();
                    }
                },
                std::time::Duration::from_millis(0),
            );
        }
    });
    on_cleanup(move || {
        handle.remove();
        scroll.remove();
    });

    let muted = RwSignal::new(crate::ui::sound::muted());
    let toggle_sound = move |_| {
        let m = !muted.get_untracked();
        crate::ui::sound::set_muted(m);
        muted.set(m);
        if !m {
            crate::ui::sound::play("move");
        }
    };

    let pieces = crate::ui::board::Pieces(RwSignal::new(crate::ui::board::piece_set()));
    provide_context(pieces);
    crate::pages::profile::start();
    crate::services::scan::start();
    let pulled = crate::pages::profile::ctx().pulled;
    let page = move || {
        let r = route.get();
        // Progress from another device redraws overview pages, never a drill or puzzle
        // in progress.
        if matches!(
            r,
            Route::Home
                | Route::Openings
                | Route::OpeningFamily(_)
                | Route::Course(_)
                | Route::ReviewDue
                | Route::Mistakes
        ) {
            pulled.track();
        }
        match r {
        Route::Home => view! { <crate::pages::home::Home/> }.into_any(),
        Route::Games { site, user, month } => {
            view! { <crate::pages::games::Games site=site user=user month=month/> }.into_any()
        }
        Route::Review {
            site,
            user,
            year,
            month,
            id,
        } => view! { <crate::pages::review::SiteReview site=site user=user year=year month=month id=id/> }
            .into_any(),
        Route::Pgn => view! { <crate::pages::review::PgnReview/> }.into_any(),
        Route::Play => view! { <crate::pages::play::Play/> }.into_any(),
        Route::Puzzles => view! { <crate::pages::puzzles::Puzzles/> }.into_any(),
        Route::DailyPuzzle => view! { <crate::pages::puzzles::Puzzles daily=true/> }.into_any(),
        Route::Mistakes => view! { <crate::pages::puzzles::mine::MyMistakes/> }.into_any(),
        // The openings pages need the opening book, which is fetched on first use.
        Route::Openings => view! { <WithBook><crate::pages::openings::Openings/></WithBook> }.into_any(),
        Route::OpeningFamily(f) => view! { <WithBook><crate::pages::openings::Openings family=f.clone()/></WithBook> }.into_any(),
        Route::Opening(i, p) => view! { <WithBook><crate::pages::openings::Opening index=i practice=p/></WithBook> }.into_any(),
        Route::Course(c) => view! { <crate::pages::learn::CoursePage index=c/> }.into_any(),
        Route::Lesson(c, i, d) => {
            view! { <crate::pages::learn::Lesson course=c chapter=i drill=d/> }.into_any()
        }
        // Lines learned from the explorer come from the opening book too.
        Route::ReviewDue => view! { <WithBook><crate::pages::learn::ReviewList/></WithBook> }.into_any(),
        Route::ReviewNext => view! { <WithBook><crate::pages::learn::Review/></WithBook> }.into_any(),
        Route::BookLesson(i, d) => view! { <WithBook><crate::pages::learn::BookLesson index=i drill=d/></WithBook> }.into_any(),
        Route::Account => view! { <crate::pages::profile::Account/> }.into_any(),
        Route::Privacy => view! { <crate::pages::privacy::Privacy/> }.into_any(),
    }
    };

    let on_openings = move || {
        matches!(
            route.get(),
            Route::Openings
                | Route::OpeningFamily(_)
                | Route::Opening(..)
                | Route::Course(..)
                | Route::Lesson(..)
                | Route::BookLesson(..)
                | Route::ReviewDue
                | Route::ReviewNext
        )
    };
    let on_puzzles = move || {
        matches!(
            route.get(),
            Route::Puzzles | Route::DailyPuzzle | Route::Mistakes
        )
    };
    let on_review = move || {
        !on_openings()
            && !on_puzzles()
            && !matches!(route.get(), Route::Account | Route::Play | Route::Privacy)
    };

    view! {
        <div inner_html=move || crate::ui::board::sprite(pieces.0.get()) style="position:absolute;width:0;height:0;overflow:hidden"></div>
        // Keyboard users jump past the top bar; hidden until focused.
        <a class="skip-link" href="#main" on:click=move |e| {
            e.prevent_default();
            focus_main();
        }>"Skip to content"</a>
        <header class="topbar">
            <a class="brand" href="#/" aria-label="Hindsight home">
                <span class="brand-mark" aria-hidden="true" inner_html=BRAND_GLYPH></span>
                <span class="brand-name">"Hindsight"</span>
            </a>
            <nav class="topbar-nav">
                <a href="#/" class:active=on_review aria-current=move || on_review().then_some("page")>"Review"</a>
                <a href="#/puzzles" class:active=on_puzzles aria-current=move || on_puzzles().then_some("page")>"Puzzles"</a>
                <a href="#/openings" class:active=on_openings aria-current=move || on_openings().then_some("page")>"Openings"</a>
                <button class="sound-btn" on:click=toggle_sound
                    aria-label=move || if muted.get() { "Turn sound on" } else { "Turn sound off" }
                    title=move || if muted.get() { "Sound off" } else { "Sound on" }
                    inner_html=move || if muted.get() { ICON_MUTED } else { ICON_SOUND }></button>
                <crate::pages::profile::ProfileButton active=Signal::derive(move || route.get() == Route::Account)/>
            </nav>
        </header>
        {old_address().then(|| view! {
            <div class="moved" role="status">
                "Hindsight has moved to "<a href=move || { route.track(); format!("https://hindsight-chess.pages.dev/{}", util::current_hash()) }>"hindsight-chess.pages.dev"</a>". "
                "Progress saved here stays here: "<a href="#/account">"sign in"</a>" first to take it with you."
            </div>
        })}
        <main class="page" id="main" tabindex="-1">{page}</main>
        <footer class="footer">
            <span><span class="nowrap">"Stockfish 19 runs in your browser \u{b7}"</span>" "<span class="nowrap">"Not affiliated with chess.com or Lichess"</span></span>
            <a class="footer-link" href="#/privacy">"Privacy"</a>
            <details>
                <summary>"Credits"</summary>
                <p>"Engine: "<a href="https://stockfishchess.org">"Stockfish 19"</a>" (GPLv3), run locally. Games from the chess.com and Lichess public APIs. Puzzles and openings from Lichess open data (CC0). Pieces: Merida (Armando Hernandez Marroquin, GPLv2+), Celtic (Maurizio Monge, MIT), Kosal (Kosal Sen, CC BY 4.0), Classic (Cburnett, CC BY-SA 3.0)."</p>
            </details>
        </footer>
    }
}

/// Moves keyboard focus to the start of the page's content, without scrolling.
fn focus_main() {
    use wasm_bindgen::{JsCast, JsValue};
    let Some(m) = util::window()
        .document()
        .and_then(|d| d.get_element_by_id("main"))
    else {
        return;
    };
    // focus({ preventScroll: true })
    let opts = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&opts, &"preventScroll".into(), &JsValue::TRUE);
    if let Ok(f) = js_sys::Reflect::get(&m, &"focus".into()) {
        if let Ok(f) = f.dyn_into::<js_sys::Function>() {
            let _ = f.call1(&m, &opts);
        }
    }
}

/// The site's former address, kept running for a while after the move.
fn old_address() -> bool {
    web_sys::window()
        .and_then(|w| w.location().hostname().ok())
        .is_some_and(|h| h == "hindsight-5ru.pages.dev")
}

/// API error with a Retry button (when retrying can help) and an optional way out.
#[component]
pub fn ErrorBox(
    err: crate::services::api::ApiError,
    retry: RwSignal<u32>,
    #[prop(optional)] icon: Option<&'static str>,
    #[prop(optional)] back: Option<(&'static str, Route)>,
) -> impl IntoView {
    view! {
        <div class="empty">
            {icon.map(|i| view! { <div class="empty-ico" inner_html=crate::ui::icons::piece(i)></div> })}
            <p role="alert">{err.msg}</p>
            <div class="row center">
                {err.retry.then(|| view! { <button class="btn" on:click=move |_| retry.update(|r| *r += 1)>"Retry"</button> })}
                {back.map(|(label, r)| view! { <button class="btn primary" on:click=move |_| back_to(r.clone())>{label}</button> })}
            </div>
        </div>
    }
}
