use crate::app::{ctx, go, ErrorBox, Route, Site, DEPTHS};
use crate::services::api;
use crate::services::engine;
use crate::services::saved;
use crate::ui::board::{board_svg, graph_svg, BoardState};
use crate::ui::icons::class_color;
use crate::ui::icons::class_icon;
use crate::ui::icons::Ico;
use crate::util::{self, format_date, game_id};
use leptos::prelude::*;
use leptos::task::spawn_local;
use review_core::book::Book;
use review_core::chesscom::{clean_username, month_url, Month};
use review_core::pgn::{self, Game};
use review_core::review::{review, Class, PosEval, Review};
use review_core::score::Score;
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

fn is_current(gen: u32) -> bool {
    GENERATION.load(Ordering::SeqCst) == gen
}

#[derive(Clone)]
pub struct Player {
    pub name: String,
    pub rating: Option<u32>,
}

impl Player {
    fn label(&self) -> String {
        match self.rating {
            Some(r) => format!("{} ({r})", self.name),
            None => self.name.clone(),
        }
    }
}

#[derive(Clone)]
pub struct ReviewData {
    pub game: Arc<Game>,
    pub white: Player,
    pub black: Player,
    pub user_color: Option<Color>,
    pub subtitle: String,
    pub link: Option<String>,
}

async fn load_game(
    site: Site,
    user: &str,
    year: u32,
    month: u32,
    id: &str,
) -> Result<ReviewData, api::ApiError> {
    let find = |list: Vec<review_core::chesscom::GameSummary>| {
        list.into_iter().find(|g| game_id(&g.game.url) == id)
    };
    let m = match site {
        Site::ChessCom => Month {
            year,
            month,
            url: month_url(user, year, month),
        },
        Site::Lichess => review_core::lichess::month(user, year, month),
    };
    // Opened from the game list: the list is already loaded.
    let cached = (!user.is_empty())
        .then(|| api::cached_games(site, &m, user))
        .flatten()
        .and_then(find);
    let s = match (cached, site) {
        (Some(s), _) => Some(s),
        (None, Site::ChessCom) => find(api::games(site, &m, user).await?),
        // Lichess serves any game by id.
        (None, Site::Lichess) => {
            let g = api::lichess_game(id).await?;
            review_core::chesscom::summarize(vec![g], user)
                .into_iter()
                .next()
        }
    }
    .ok_or_else(|| {
        api::ApiError::fatal("That game couldn\u{2019}t be found in this player\u{2019}s archive.")
    })?;
    let game = pgn::parse(&s.game.pgn)
        .map_err(|e| api::ApiError::fatal(format!("Couldn\u{2019}t read this game: {e}")))?;
    Ok(ReviewData {
        white: Player {
            name: s.game.white.username.clone(),
            rating: Some(s.game.white.rating),
        },
        black: Player {
            name: s.game.black.username.clone(),
            rating: Some(s.game.black.rating),
        },
        user_color: Some(if s.user_is_white {
            Color::White
        } else {
            Color::Black
        }),
        subtitle: s.subtitle(&format_date(s.game.end_time)),
        // Only a web link becomes an "Open on" button.
        link: Some(s.game.url.clone()).filter(|u| u.starts_with("https://")),
        game: Arc::new(game),
    })
}

/// Loads a chess.com or Lichess game by route params, then shows the review.
#[component]
pub fn SiteReview(site: Site, user: String, year: u32, month: u32, id: String) -> impl IntoView {
    let user = clean_username(&user);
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
            let player = |name: &str, elo: &str, fallback: &str| Player {
                name: game.known_header(name).unwrap_or(fallback).to_string(),
                rating: game.header(elo).and_then(|v| v.parse().ok()),
            };
            let data = ReviewData {
                white: player("White", "WhiteElo", "White"),
                black: player("Black", "BlackElo", "Black"),
                user_color: None,
                subtitle: ["Event", "Date"].iter().filter_map(|k| game.known_header(k)).collect::<Vec<_>>().join(" · "),
                link: None,
                        game: Arc::new(game),
            };
            // The review grades book moves: wait for the opening book.
            view! { <crate::services::assets::WithBook><ReviewScreen data=data.clone() back=Route::Home/></crate::services::assets::WithBook> }.into_any()
        }
        _ => view! {
            <div class="empty"><div class="empty-ico" inner_html=crate::ui::icons::piece("bp")></div><p>"No PGN loaded. Paste one on the home page."</p>
            <button class="btn primary" on:click=move |_| go(Route::Home)>"Go home"</button></div>
        }
        .into_any(),
    }
}

/// Depth of the quick first pass: rough but fast, so the review is usable in seconds.
const QUICK_DEPTH: u32 = 8;
const QUICK_MOVETIME_MS: u32 = 800;

/// Shallow searches are fast enough on their own; only deeper ones get a quick first pass.
fn has_quick_pass(depth: u32) -> bool {
    depth > QUICK_DEPTH + 2
}

/// Analysis progress shared with the view.
#[derive(Clone, Copy)]
struct Progress {
    evals: RwSignal<Vec<Option<PosEval>>>,
    /// Positions analysed at the final depth so far.
    refined: RwSignal<usize>,
    /// The review came from the browser's saved reviews.
    from_cache: RwSignal<bool>,
    error: RwSignal<Option<String>>,
}

/// Quick pass over every position, then a refining pass at `depth` that
/// replaces each evaluation. Finished reviews are saved and reused.
/// Returns the run's generation.
fn start_analysis(game: Arc<Game>, depth: u32, p: Progress) -> u32 {
    let gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    engine::sf_stop();
    let n = game.positions.len();
    let _ = p.error.try_set(None);

    if let Some(saved) = saved::load(&game, depth) {
        let _ = p.evals.try_set(saved);
        let _ = p.refined.try_set(n);
        let _ = p.from_cache.try_set(true);
        return gen;
    }
    let _ = p.evals.try_set(vec![None; n]);
    let _ = p.refined.try_set(0);
    let _ = p.from_cache.try_set(false);

    spawn_local(async move {
        let quick = has_quick_pass(depth);
        let passes: &[(u32, u32, bool)] = if quick {
            &[
                (QUICK_DEPTH, QUICK_MOVETIME_MS, false),
                (depth, engine::MOVETIME_MS, true),
            ]
        } else {
            &[(depth, engine::MOVETIME_MS, true)]
        };
        // After a quick pass, positions only Book/Forced moves touch keep their rough eval.
        let deep = quick.then(|| review_core::review::needs_deep_eval(&game));
        for &(d, movetime, last) in passes {
            let todo: Vec<usize> = match (&deep, last) {
                (Some(deep), true) => (0..n).filter(|&i| deep[i]).collect(),
                _ => (0..n).collect(),
            };
            if last {
                let _ = p.refined.try_set(n - todo.len());
            }
            // Each engine pulls the next position, so they stay near each other in the game.
            let queue = Rc::new(RefCell::new(todo.into_iter()));
            let workers = (0..engine::sf_slots()).map(|slot| {
                let (queue, game) = (queue.clone(), game.clone());
                async move {
                    loop {
                        let Some(i) = queue.borrow_mut().next() else {
                            return;
                        };
                        if !is_current(gen) {
                            return;
                        }
                        // The second-best line only feeds Great/Brilliant, which the final pass decides.
                        let multipv = if last { 2 } else { 1 };
                        let result = engine::analyze(&game, i, d, movetime, multipv, slot).await;
                        // A superseded run (user navigated / changed depth) stops quietly.
                        if !is_current(gen) {
                            return;
                        }
                        match result {
                            Ok(e) => {
                                let _ = p.evals.try_update(|v| v[i] = Some(e));
                                if last {
                                    let _ = p.refined.try_update(|r| *r += 1);
                                }
                            }
                            Err(msg) => {
                                let _ = p.error.try_set(Some(msg));
                                queue.borrow_mut().by_ref().for_each(drop);
                                return;
                            }
                        }
                    }
                }
            });
            futures::future::join_all(workers).await;
            if !is_current(gen) || p.error.try_get_untracked().flatten().is_some() {
                return;
            }
        }
        if let Some(v) = p.evals.try_get_untracked() {
            saved::save(&game, depth, &v);
        }
    });
    gen
}

#[component]
fn ReviewScreen(data: ReviewData, back: Route) -> impl IntoView {
    let game = data.game.clone();
    let n = game.moves.len();
    let ply = RwSignal::new(0usize);
    let flipped = RwSignal::new(data.user_color == Some(Color::Black));
    let evals = RwSignal::new(vec![None::<PosEval>; n + 1]);
    let error = RwSignal::new(None::<String>);
    let refined = RwSignal::new(0usize);
    let from_cache = RwSignal::new(false);
    let analysis = Progress {
        evals,
        refined,
        from_cache,
        error,
    };
    let depth = ctx().depth;
    let restart = RwSignal::new(0u32);
    let show_arrow = RwSignal::new(true);

    // Navigation shared by buttons, keyboard and clicks.
    // Sound for the move now on the board (not on first render).
    {
        let game = game.clone();
        Effect::new(move |prev: Option<usize>| {
            let p = ply.get();
            if prev.is_some_and(|q| q != p) && p > 0 {
                crate::ui::sound::play_move(&game.positions[p - 1], &game.moves[p - 1].mv);
            }
            p
        });
    }
    let goto = move |p: usize| ply.set(p.min(n));
    let step = move |d: isize| ply.update(|p| *p = p.saturating_add_signed(d).min(n));
    let flip = move || flipped.update(|f| *f = !*f);

    // This screen's analysis run; closing the screen stops it, but not a run that
    // another review screen has started since.
    let run = Arc::new(AtomicU32::new(0));
    {
        let (game, run) = (game.clone(), run.clone());
        Effect::new(move |_| {
            restart.track();
            run.store(
                start_analysis(game.clone(), depth.get(), analysis),
                Ordering::SeqCst,
            );
        });
    }
    on_cleanup(move || {
        if is_current(run.load(Ordering::SeqCst)) {
            GENERATION.fetch_add(1, Ordering::SeqCst);
            engine::sf_stop();
        }
    });

    let rev = {
        let game = game.clone();
        Memo::new(move |_| evals.with(|v| review(&game, v)))
    };
    let progress =
        Memo::new(move |_| evals.with(|v| (v.iter().filter(|e| e.is_some()).count(), v.len())));
    let complete = Memo::new(move |_| {
        let (d, t) = progress.get();
        d == t
    });
    // Latest known evaluation at or before the current ply (drives the eval bar).
    let cur_eval = Memo::new(move |_| {
        let p = ply.get();
        evals.with(|v| {
            v[..=p.min(v.len() - 1)]
                .iter()
                .rev()
                .find_map(|e| e.as_ref().map(|e| e.score))
        })
    });
    let white_pct = Memo::new(move |_| cur_eval.get().map(Score::white_win_pct).unwrap_or(50.0));

    // Opening reached at each ply (book names), plus the game's overall opening for
    // the header, falling back to chess.com's own name when the book has none.
    let openings = Arc::new(Book::get().openings_along(&game.positions));
    let fmt_opening = |o: &review_core::book::Opening| format!("{} · {}", o.eco, o.name);
    let opening_name = openings
        .iter()
        .rev()
        .find_map(|o| o.as_ref().map(fmt_opening))
        .or_else(|| {
            game.header("ECOUrl")
                .and_then(review_core::book::name_from_eco_url)
        });
    // The player's own game, once reviewed: logged for the profile's favourite openings.
    if let Some(color) = data.user_color {
        let book_name = openings
            .iter()
            .rev()
            .find_map(|o| o.as_ref().map(|o| o.name.to_string()));
        let name = book_name.or_else(|| {
            game.header("ECOUrl")
                .and_then(review_core::book::name_from_eco_url)
        });
        let game = game.clone();
        // Once every position has its final-depth evaluation (not after the quick pass).
        let positions = game.positions.len();
        Effect::new(move |done: Option<bool>| {
            if done == Some(true) || refined.get() < positions || !complete.get() {
                return done.unwrap_or(false);
            }
            if let Some(name) = &name {
                let white = color == Color::White;
                let side = rev.with_untracked(|r| {
                    if white {
                        r.white.accuracy
                    } else {
                        r.black.accuracy
                    }
                });
                crate::pages::profile::record_game(review_core::played::Played {
                    id: review_core::cache::game_key(&game),
                    opening: name.clone(),
                    white,
                    score: review_core::played::score(game.result(), white),
                    accuracy: side.map(|a| a.round().clamp(0.0, 100.0) as u8),
                    day: crate::pages::learn::today(),
                });
            }
            true
        });
    }
    // Shown for the whole game (fixed height, no layout jumps) when it has a book opening.
    let has_opening = openings.iter().any(Option::is_some);
    let opening_now = move || {
        openings[ply.get()]
            .as_ref()
            .map(fmt_opening)
            .unwrap_or_default()
    };

    let kb = window_event_listener(leptos::ev::keydown, move |ev| {
        let typing = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|t| matches!(t.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"));
        // Leave typing and browser shortcuts (Ctrl+F, Alt+←, …) alone.
        if typing || ev.ctrl_key() || ev.meta_key() || ev.alt_key() {
            return;
        }
        match ev.key().as_str() {
            "ArrowLeft" => step(-1),
            "ArrowRight" => step(1),
            "ArrowUp" | "Home" => goto(0),
            "ArrowDown" | "End" => goto(n),
            "f" | "F" => flip(),
            _ => return,
        }
        ev.prevent_default();
    });
    on_cleanup(move || kb.remove());

    // Swiping across the board steps through the game (left: next move, right: back).
    // Vertical swipes still scroll the page (`touch-action: pan-y`).
    let swipe_start = StoredValue::new(None::<(i32, i32, i32)>);
    let swipe_down = move |ev: leptos::ev::PointerEvent| {
        if ev.pointer_type() != "mouse" && ev.is_primary() {
            swipe_start.set_value(Some((ev.pointer_id(), ev.client_x(), ev.client_y())));
        }
    };
    let swipe_up = move |ev: leptos::ev::PointerEvent| {
        let Some((id, x, y)) = swipe_start.get_value() else {
            return;
        };
        swipe_start.set_value(None);
        let (dx, dy) = (ev.client_x() - x, ev.client_y() - y);
        if id == ev.pointer_id() && dx.abs() >= 40 && dx.abs() * 2 > dy.abs() * 3 {
            step(if dx < 0 { 1 } else { -1 });
        }
    };
    let swipe_cancel = move |_: leptos::ev::PointerEvent| swipe_start.set_value(None);

    let board_html = {
        let game = game.clone();
        move || {
            let p = ply.get();
            let pos = &game.positions[p];
            let mr = if p > 0 {
                rev.with(|r| r.moves[p - 1].clone())
            } else {
                None
            };
            let last = (p > 0).then(|| (game.moves[p - 1].from, game.moves[p - 1].to));
            let badge = mr.as_ref().map(|m| (game.moves[p - 1].to, m.class));
            let arrow = mr
                .filter(|m| show_arrow.get() && m.class.shows_hint())
                .and_then(|m| m.best_squares);
            board_svg(&BoardState {
                pos,
                flipped: flipped.get(),
                last,
                badge,
                arrow,
                slide: false,
                selected: None,
                targets: &[],
                verdict: None,
                lifted: None,
                hint: None,
            })
        }
    };

    // Graph body only changes when evals do; the cursor line moves separately.
    let graph_html = move || {
        let pts: Vec<Option<f64>> = evals.with(|v| {
            v.iter()
                .map(|e| e.as_ref().map(|e| e.score.white_win_pct()))
                .collect()
        });
        let marks: Vec<(usize, Class)> = rev.with(|r| {
            r.moves
                .iter()
                .flatten()
                .filter(|m| m.class.is_notable())
                .map(|m| (m.ply, m.class))
                .collect()
        });
        graph_svg(&pts, &marks)
    };
    let graph_cursor = move || format!("{:.3}%", ply.get() as f64 / n.max(1) as f64 * 100.0);
    let graph_click = move |ev: leptos::ev::MouseEvent| {
        if let Some(el) = ev
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        {
            let rect = el.get_bounding_client_rect();
            if rect.width() > 0.0 {
                let frac = ((ev.client_x() as f64 - rect.left()) / rect.width()).clamp(0.0, 1.0);
                goto((frac * n as f64).round() as usize);
            }
        }
    };

    let comment = {
        let game = game.clone();
        move || {
            let p = ply.get();
            if p == 0 {
                return view! { <div class="comment"><span class="c-text">"Start of the game. Step through with ← →, or tap any move."</span></div> }.into_any();
            }
            match rev.with(|r| r.moves[p - 1].clone()) {
                None => view! { <div class="comment"><span class="spinner sm"></span><span class="c-text">{format!("Analyzing {}…", game.moves[p - 1].san)}</span></div> }.into_any(),
                Some(m) => {
                    let eval = evals.with(|v| v[p].as_ref().map(|e| e.score.label())).unwrap_or_default();
                    view! {
                        <div class="comment" style=format!("--c:{}", class_color(m.class))>
                            <span class="c-ico" inner_html=class_icon(m.class)></span>
                            <span class="c-text">{grade_words(&m.comment, m.class)}</span>
                            <span class="c-eval">{eval}</span>
                        </div>
                    }
                    .into_any()
                }
            }
        }
    };

    // Keep the current move visible inside the list (never scroll the page).
    let list_ref = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        let p = ply.get();
        let Some(list) = list_ref.get() else { return };
        if p == 0 {
            list.set_scroll_top(0);
            return;
        }
        let Some(cur) = list
            .query_selector(&format!("[data-ply=\"{p}\"]"))
            .ok()
            .flatten()
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        else {
            return;
        };
        let (top, h) = (cur.offset_top(), cur.offset_height());
        let (view_top, view_h) = (list.scroll_top(), list.client_height());
        if top < view_top + 4 {
            list.set_scroll_top((top - 40).max(0));
        } else if top + h > view_top + view_h - 4 {
            list.set_scroll_top(top + h - view_h + 40);
        }
    });

    // Rows are built once; each cell only re-renders when its own class changes.
    let moves_view = {
        let start_black = game.positions[0].turn() == Color::Black;
        let mut row_no = game.positions[0].fullmoves().get();
        let mut cells: Vec<AnyView> = Vec::with_capacity(n + 1);
        if start_black {
            cells.push(view! { <span class="mv empty">"…"</span> }.into_any());
        }
        cells.extend((0..n).map(|i| move_cell(&game, rev, i, ply)));
        let mut rows = Vec::new();
        let mut it = cells.into_iter();
        while let Some(a) = it.next() {
            let b = it.next();
            rows.push(view! { <div class="mrow"><span class="mno">{format!("{row_no}.")}</span>{a}{b}</div> });
            row_no += 1;
        }
        rows
    };

    let summary = {
        let (white, black) = (data.white.clone(), data.black.clone());
        move || {
            let r: Review = rev.get();
            let done = complete.get();
            let acc = |a: Option<f64>| match (done, a) {
                (false, _) => "…".to_string(),
                (true, Some(a)) => format!("{a:.1}"),
                (true, None) => "—".to_string(),
            };
            let side = |cls: &'static str, dot: &'static str, p: &Player, a: Option<f64>| {
                let rating = p.rating.map(|r| format!("({r})")).unwrap_or_default();
                view! {
                    <div class=format!("acc {cls}")>
                        <div class="acc-name"><span class=format!("dot {dot}")></span><span class="nm">{p.name.clone()}</span><span class="rt">{rating}</span></div>
                        <div class="acc-num">{acc(a)}</div>
                        <div class="muted small">"Accuracy"</div>
                    </div>
                }
            };
            let rows = r
                .white
                .counts
                .iter()
                .zip(&r.black.counts)
                .map(|(&(c, wc), &(_, bc))| {
                    let color = class_color(c);
                    view! {
                        <div class="crow" class:zero=wc + bc == 0>
                            <span class="cnum" style=format!("color:{color}")>{wc}</span>
                            <span class="cname"><span class="cico" inner_html=class_icon(c)></span>{c.name()}</span>
                            <span class="cnum" style=format!("color:{color}")>{bc}</span>
                        </div>
                    }
                })
                .collect_view();
            view! {
                <div class="acc-row">
                    {side("white-side", "white", &white, r.white.accuracy)}
                    {side("black-side", "black", &black, r.black.accuracy)}
                </div>
                <div class="counts">{rows}</div>
            }
        }
    };

    let depth_select = move |ev: leptos::ev::Event| {
        if let Ok(d) = event_target_value(&ev).parse::<u32>() {
            ctx().set_depth(d);
        }
    };

    let (white_label, black_label) = (data.white.label(), data.black.label());
    let top_name = {
        let (w, b) = (white_label.clone(), black_label.clone());
        move || if flipped.get() { w.clone() } else { b.clone() }
    };
    let bottom_name = move || {
        if flipped.get() {
            black_label.clone()
        } else {
            white_label.clone()
        }
    };

    let title = format!("{} vs {}", data.white.name, data.black.name);
    let ReviewData { subtitle, link, .. } = data;
    let result = data.game.result().to_string();

    view! {
        <section class="review">
            <div class="review-head">
                <button class="btn ghost" on:click=move |_| go(back.clone())><Ico name="back"/>"Back"</button>
                <div class="rh-title">
                    <h2>{title}<span class="result-tag">{result}</span></h2>
                    <div class="muted small">{subtitle}</div>
                    {opening_name.map(|o| view! { <div class="opening">{o}</div> })}
                </div>
                <div class="rh-tools">
                    <label class="muted small" for="depth">"Depth"</label>
                    <select id="depth" class="select sm" on:change=depth_select>
                        {DEPTHS.into_iter().map(|(d, l)| {
                            view! { <option value=d.to_string() selected=move || depth.get() == d>{l}</option> }
                        }).collect_view()}
                    </select>
                    {link.map(|l| {
                        let site = if l.contains("lichess.org") { "Lichess" } else { "chess.com" };
                        view! { <a class="btn ghost sm" href=l target="_blank" rel="noopener">{format!("Open on {site}")}<Ico name="external"/></a> }
                    })}
                </div>
            </div>

            <div class="progress" class:done=move || refined.get() == progress.get().1>
                <div class="bar" style:width=move || {
                    // first half: quick pass, second half: refining pass
                    let (d, t) = progress.get();
                    let r = refined.get();
                    let frac = if r == t { 1.0 } else { (d + r) as f64 / (2 * t.max(1)) as f64 };
                    format!("{}%", frac * 100.0)
                }></div>
                <span class="ptext">{move || {
                    let (d, t) = progress.get();
                    match error.get() {
                        Some(e) => format!("{e}."),
                        None if from_cache.get() => "Review complete · saved review".to_string(),
                        None if refined.get() == t => format!("Review complete · {}", engine::label(true)),
                        None if d == t => format!("Refining at depth {} · {} / {t}", depth.get(), refined.get()),
                        None if !has_quick_pass(depth.get()) => format!("Analyzing at depth {} · {d} / {t} · {}", depth.get(), engine::label(d > 0)),
                        None => format!("Quick look · {d} / {t} positions · {}", engine::label(d > 0)),
                    }
                }}</span>
            </div>

            <Show when=move || error.get().is_some()>
                <div class="engine-err"><span>"The analysis stopped before finishing."</span>
                <button class="btn sm" on:click=move |_| restart.update(|r| *r += 1)>"Restart analysis"</button></div>
            </Show>

            <div class="review-grid">
                <div class="board-col">
                    <div class="pname">{top_name}</div>
                    <div class="board-wrap">
                        <div class="evalbar" class:white-top=move || flipped.get() class:white-ahead=move || { white_pct.get() >= 50.0 } title="Evaluation">
                            <div class="eb-white" style:height=move || format!("{:.1}%", white_pct.get())></div>
                            <span class="eb-label">{move || cur_eval.get().map(bar_label).unwrap_or_else(|| "…".into())}</span>
                        </div>
                        <div class="board" inner_html=board_html on:pointerdown=swipe_down on:pointerup=swipe_up on:pointercancel=swipe_cancel></div>
                    </div>
                    <div class="pname">{bottom_name}</div>
                    <div class="controls">
                        <button class="btn icon" title="Start (↑)" aria-label="First move" on:click=move |_| goto(0) inner_html=ICON_FIRST></button>
                        <button class="btn icon" title="Previous (←)" aria-label="Previous move" on:click=move |_| step(-1) inner_html=ICON_PREV></button>
                        <button class="btn icon" title="Next (→)" aria-label="Next move" on:click=move |_| step(1) inner_html=ICON_NEXT></button>
                        <button class="btn icon" title="End (↓)" aria-label="Last move" on:click=move |_| goto(n) inner_html=ICON_LAST></button>
                        <button class="btn icon" title="Flip board (F)" aria-label="Flip board" on:click=move |_| flip() inner_html=ICON_FLIP></button>
                        <button class="btn icon wide" class:active=move || show_arrow.get() aria-pressed=move || show_arrow.get().to_string() title="Show the better move as an arrow" on:click=move |_| show_arrow.update(|a| *a = !*a)>{move || if show_arrow.get() { "Hints on" } else { "Hints off" }}</button>
                    </div>
                </div>

                <div class="panel">
                    {has_opening.then(|| view! {
                        <div class="opening-now" title="Opening so far">
                            <img src="icons/book.png" alt="" width="18" height="18" style:visibility=move || if ply.get() == 0 { "hidden" } else { "visible" }/>
                            <span>{opening_now}</span>
                        </div>
                    })}
                    {comment}
                    <div class="card graph" on:click=graph_click title="Click to jump">
                        <div class="graph-inner">
                            <div class="graph-body" inner_html=graph_html></div>
                            <div class="g-cur" style:left=graph_cursor></div>
                        </div>
                    </div>
                    <div class="card movelist" node_ref=list_ref>{moves_view}</div>
                    <div class="card summary">{summary}</div>
                </div>
            </div>
        </section>
    }
}

fn move_cell(game: &Game, rev: Memo<Review>, i: usize, ply: RwSignal<usize>) -> AnyView {
    let san = game.moves[i].san.clone();
    let target = i + 1;
    // Per-cell memo: only cells whose class actually changes touch the DOM.
    let class = Memo::new(move |_| rev.with(|r| r.moves[i].as_ref().map(|m| m.class)));
    let aria = {
        let san = san.clone();
        move || match class.get() {
            Some(c) => format!("{san} ({})", c.name()),
            None => san.clone(),
        }
    };
    view! {
        <button
            class="mv"
            class:current=move || ply.get() == target
            style=move || class.get().map(|c| format!("--c:{}", class_color(c))).unwrap_or_default()
            data-ply=target.to_string()
            data-class=move || class.get().map(|c| c.name().to_ascii_lowercase())
            aria-label=aria
            on:click=move |_| ply.set(target)
        >
            {move || class.get().map(|c| view! { <span class="mico" title=c.name() inner_html=class_icon(c)></span> })}
            <span class="san">{san}</span>
        </button>
    }
    .into_any()
}

/// Comment text with the grade word ("brilliant", "blunder", ...) in bold, which CSS colours.
fn grade_words(comment: &str, class: Class) -> AnyView {
    let word = class.name().to_lowercase();
    match comment.find(&word) {
        Some(i) => {
            let (a, rest) = comment.split_at(i);
            let (w, b) = rest.split_at(word.len());
            view! { {a.to_string()}<b>{w.to_string()}</b>{b.to_string()} }.into_any()
        }
        None => comment.to_string().into_any(),
    }
}

/// The evaluation in the bar: no sign (the side it sits on says who is better), and whole
/// pawns from 10 up, so it always fits the narrow bar.
fn bar_label(s: Score) -> String {
    let l = s.label();
    let l = l.trim_start_matches(['+', '-']);
    match l.parse::<f64>() {
        Ok(v) if v >= 9.95 => format!("{v:.0}"),
        _ => l.to_string(),
    }
}
