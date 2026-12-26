mod analysis;
mod cells;
mod line;
mod load;
pub(crate) mod retry;
mod screen;
use crate::app::{ctx, go, ErrorBox, Route, Site, DEPTHS};
use crate::services::api;
use crate::services::engine;
use crate::services::saved;
use crate::ui::board::{board_svg, graph_svg, BoardState};
use crate::ui::icons::class_color;
use crate::ui::icons::class_icon;
use crate::ui::icons::Ico;
use crate::util::{self, format_date, game_id};
use analysis::{has_quick_pass, start_analysis, Progress};
use cells::{bar_label, grade_words, move_cell};
use leptos::prelude::*;
use leptos::task::spawn_local;
use load::load_game;
pub use load::{Player, ReviewData};
use retry::{game_spots, RetryMistakes};
use review_core::book::Book;
use review_core::chesscom::{clean_username, month_url, Month};
use review_core::pgn::{self, Game};
use review_core::review::{review, Class, PosEval, Review};
use review_core::score::Score;
use screen::ReviewScreen;
use shakmaty::{Color, Position};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use wasm_bindgen::JsCast;

/// Bumped whenever a new analysis starts or the screen closes; older runs see
/// the mismatch and stop.
static GENERATION: AtomicU32 = AtomicU32::new(0);

// Drawn icons for the board controls (Unicode media symbols turn into emoji on iOS).
pub(crate) const ICON_FIRST: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 5v14M19 5l-9 7 9 7z" fill="currentColor" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round" stroke-linecap="round"/></svg>"#;
pub(crate) const ICON_PREV: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M16 5l-9 7 9 7z" fill="currentColor" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round"/></svg>"#;
pub(crate) const ICON_NEXT: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M8 5l9 7-9 7z" fill="currentColor" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round"/></svg>"#;
pub(crate) const ICON_LAST: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M18 5v14M5 5l9 7-9 7z" fill="currentColor" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round" stroke-linecap="round"/></svg>"#;
pub(crate) const ICON_FLIP: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M8 20V5M4 9l4-4 4 4M16 4v15M12 15l4 4 4-4" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;

/// Whether a click came from the keyboard (Enter or Space on a button).
fn by_keyboard(ev: &leptos::ev::MouseEvent) -> bool {
    ev.detail() == 0
}

/// Focuses the first match once the page has redrawn: for the keyboard, when the button
/// just pressed is replaced by something else.
fn focus_soon(sel: &'static str) {
    request_animation_frame(move || {
        if let Some(e) = document()
            .query_selector(sel)
            .ok()
            .flatten()
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        {
            let _ = e.focus();
        }
    });
}

fn is_current(gen: u32) -> bool {
    GENERATION.load(Ordering::SeqCst) == gen
}

/// Starts the review's engines once the opening book is in. The screen waits for the book;
/// the engine download is several times bigger and needed later, so on a slow connection
/// the two downloading together would hold the board back without the engines being ready
/// any sooner.
fn warm_engines_after_book() {
    if review_core::book::can_grade() {
        engine::sf_warmup_review();
        return;
    }
    let alive = StoredValue::new(());
    spawn_local(async move {
        let _ = crate::services::assets::opening_book().await;
        // Not for a page that has already gone.
        if alive.try_get_value().is_some() {
            engine::sf_warmup_review();
        }
    });
}

/// Loads a chess.com or Lichess game by route params, then shows the review.
#[component]
pub fn SiteReview(site: Site, user: String, year: u32, month: u32, id: String) -> impl IntoView {
    let user = clean_username(&user);
    warm_engines_after_book();
    let state = RwSignal::new(None::<Result<ReviewData, api::ApiError>>);
    let retry = RwSignal::new(0u32);
    {
        let user = user.clone();
        Effect::new(move |_| {
            retry.track();
            let _ = state.try_set(None);
            let (user, id) = (user.clone(), id.clone());
            spawn_local(async move {
                // The review grades book moves, so the opening book loads alongside the game.
                let (game, book) = futures::join!(
                    load_game(site, &user, year, month, &id),
                    crate::services::assets::opening_book()
                );
                let res = match (game, book) {
                    (Err(e), _) => Err(e),
                    (Ok(_), Err(e)) => Err(api::ApiError::retryable(e)),
                    (Ok(data), Ok(())) => Ok(data),
                };
                if res.is_err() {
                    // No review to run: only the first engine stays (for Play and retries).
                    engine::sf_release_idle();
                }
                let _ = state.try_set(Some(res));
            });
        });
    }
    // A game opened from a pasted link has no player list to go back to.
    let back = if user.is_empty() {
        Route::Home
    } else {
        Route::Games {
            site,
            user,
            month: Some((year, month)),
        }
    };
    move || {
        match state.get() {
        None => view! { <div class="loading-page"><div class="spinner"></div><p class="muted">"Loading game…"</p></div> }.into_any(),
        Some(Err(e)) => view! { <ErrorBox err=e retry=retry icon="bq" back=("Back", back.clone())/> }.into_any(),
        Some(Ok(data)) => view! { <ReviewScreen data=data back=back.clone()/> }.into_any(),
    }
    }
}

#[component]
pub fn PgnReview() -> impl IntoView {
    match util::session_get("pgn").as_deref().map(pgn::parse) {
        Some(Ok(game)) => {
            warm_engines_after_book();
            let player = |name: &str, elo: &str, fallback: &str| Player {
                name: game.known_header(name).unwrap_or(fallback).to_string(),
                rating: game.header(elo).and_then(|v| v.parse().ok()),
            };
            let data = ReviewData {
                white: player("White", "WhiteElo", "White"),
                black: player("Black", "BlackElo", "Black"),
                // A game played here against Stockfish: "You" is the player.
                user_color: if game.header("White") == Some("You") {
                    Some(shakmaty::Color::White)
                } else if game.header("Black") == Some("You") {
                    Some(shakmaty::Color::Black)
                } else {
                    None
                },
                own: true,
                subtitle: [
                    game.known_header("Event").map(str::to_string),
                    game.known_header("Date").map(pgn_date),
                ]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
                link: None,
                game: Arc::new(game),
            };
            // The review grades book moves: wait for the opening book.
            let back = if data.user_color.is_some() { Route::Play } else { Route::Home };
            view! { <crate::services::assets::WithBook><ReviewScreen data=data.clone() back=back.clone()/></crate::services::assets::WithBook> }.into_any()
        }
        _ => view! {
            <div class="empty"><h1 class="visually-hidden">"Game review"</h1><div class="empty-ico" inner_html=crate::ui::icons::piece("wp")></div><p>"No PGN loaded. Paste one on the home page."</p>
            <button class="btn primary" on:click=move |_| go(Route::Home)>"Go home"</button></div>
        }
        .into_any(),
    }
}

/// A PGN date ("2026.11.18", "2026.11.??", "2026.??.??") written like the other dates
/// in the app: "Nov 18, 2026", "Nov 2026", "2026". Anything else is shown as it is.
fn pgn_date(d: &str) -> String {
    let parts: Vec<&str> = d.split(['.', '-', '/']).collect();
    let [y, m, day] = parts[..] else {
        return d.to_string();
    };
    let Ok(year) = y.parse::<u32>() else {
        return d.to_string();
    };
    let month = m
        .parse::<usize>()
        .ok()
        .filter(|m| (1..=12).contains(m))
        .map(|m| review_core::chesscom::MONTH_ABBR[m - 1]);
    let day = day.parse::<u32>().ok().filter(|d| (1..=31).contains(d));
    match (month, day) {
        (Some(m), Some(d)) => format!("{m} {d}, {year}"),
        (Some(m), None) => format!("{m} {year}"),
        _ => year.to_string(),
    }
}
