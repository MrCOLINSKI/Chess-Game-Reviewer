//! "Your mistakes": positions from the player's own reviewed games where a move went wrong,
//! practised as puzzles and brought back on a widening schedule (see
//! `review_core::mistakes`).
use crate::app::Route;
use crate::pages::learn::today;
use crate::pages::review::retry::{RetryMistakes, Spot};
use crate::ui::board::{board_svg, BoardState};
use crate::ui::icons::Ico;
use crate::util;
use leptos::prelude::*;
use review_core::mistakes::{self, Card};
use review_core::pgn::Game;
use review_core::review::{uci_to_move, PosEval, Review};
use shakmaty::{CastlingMode, Chess, Color, Position, Square};

const KEY: &str = "mis_deck";
/// Positions in one sitting.
const SESSION: usize = 10;
/// Rows drawn with a board before "Show all".
const FIRST_ROWS: usize = 20;

pub fn deck() -> Vec<Card> {
    util::store_get(KEY)
        .map(|s| mistakes::parse(&s))
        .unwrap_or_default()
}

fn save(deck: &[Card]) {
    util::store_set(KEY, &mistakes::format(deck));
}

/// Saves `side`'s mistakes from a finished review of their own game; returns how many of
/// this game's positions are saved (new or from an earlier review).
pub fn save_review(
    game: &Game,
    review: &Review,
    evals: &[Option<PosEval>],
    side: Color,
    vs: &str,
) -> usize {
    let new = mistakes::from_review(game, review, evals, side, vs, today());
    if new.is_empty() {
        return 0;
    }
    let ids: Vec<String> = new.iter().map(|c| c.id.clone()).collect();
    let mut d = deck();
    if mistakes::add(&mut d, new) > 0 {
        save(&d);
    }
    d.iter().filter(|c| ids.contains(&c.id)).count()
}

fn sq(s: &str) -> Option<u8> {
    Square::from_ascii(s.as_bytes()).ok().map(|q| q as u8)
}

fn position(c: &Card) -> Option<Chess> {
    let fen = c.fen.parse().ok()?;
    let (pos, _) = review_core::pgn::start_position(&fen, CastlingMode::Standard)?;
    Some(pos)
}

fn last_squares(c: &Card) -> Option<(u8, u8)> {
    Some((sq(c.last.get(0..2)?)?, sq(c.last.get(2..4)?)?))
}

/// "today", "yesterday", "3 days ago", "2 weeks ago".
fn ago(day: u32, t: u32) -> String {
    match t.saturating_sub(day) {
        0 => "today".into(),
        1 => "yesterday".into(),
        n @ 2..=13 => format!("{n} days ago"),
        n => format!("{} weeks ago", n / 7),
    }
}

fn in_days(n: u32) -> String {
    match n {
        0 => "today".into(),
        1 => "tomorrow".into(),
        n => format!("in {n} days"),
    }
}

fn spot(c: &Card, t: u32) -> Option<Spot> {
    let pos = position(c)?;
    let played = uci_to_move(&pos, &c.played)?;
    let played_san = shakmaty::san::San::from_move(&pos, played).to_string();
    Some(Spot {
        best: uci_to_move(&pos, &c.best),
        score: Some(c.score),
        grade: c.class.name().to_lowercase(),
        move_no: c.move_no(),
        who: "You",
        from: Some(format!("vs {} \u{b7} {}", c.vs, ago(c.day, t))),
        last: last_squares(c),
        played,
        played_san,
        pos,
    })
}

/// The position as a small board, from the side to move.
fn thumb(c: &Card) -> String {
    let Some(pos) = position(c) else {
        return String::new();
    };
    board_svg(&BoardState {
        flipped: pos.turn() == Color::Black,
        pos: &pos,
        last: last_squares(c),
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

/// "23... Qxd4, a blunder".
fn title(c: &Card) -> String {
    let san = position(c)
        .and_then(|p| {
            let m = uci_to_move(&p, &c.played)?;
            Some(shakmaty::san::San::from_move(&p, m).to_string())
        })
        .unwrap_or_default();
    let grade = c.class.name().to_lowercase();
    let a = if grade.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    format!("{} {san}, {a} {grade}", c.move_no())
}

#[component]
pub fn MyMistakes() -> impl IntoView {
    // The cards being practised (by id); empty shows the overview.
    let session = RwSignal::new(Vec::<String>::new());
    // Bumped when a sitting ends, so the overview reads the new schedule.
    let finished = RwSignal::new(false);
    // Every row shown, not just the newest few.
    let show_all = RwSignal::new(false);

    let start = move |ids: Vec<String>| {
        session.set(ids);
        util::window().scroll_to_with_x_and_y(0.0, 0.0);
    };

    move || {
        let ids = session.get();
        let t = today();
        let all = deck();
        // A card can be gone (dropped from a full deck in another tab) or damaged: with
        // nothing left to practise, the overview.
        let ready = ids
            .iter()
            .any(|id| all.iter().any(|c| &c.id == id && spot(c, t).is_some()));
        if ready {
            let cards: Vec<Card> = ids
                .iter()
                .filter_map(|id| all.iter().find(|c| &c.id == id).cloned())
                .collect();
            let spots: Vec<Spot> = cards.iter().filter_map(|c| spot(c, t)).collect();
            let ids_in_order: Vec<String> = cards
                .iter()
                .filter(|c| spot(c, t).is_some())
                .map(|c| c.id.clone())
                .collect();
            let on_result = move |(i, ok): (usize, bool)| {
                let Some(id) = ids_in_order.get(i) else {
                    return;
                };
                let mut d = deck();
                if let Some(c) = d.iter_mut().find(|c| &c.id == id) {
                    c.after_try(ok, today());
                    save(&d);
                }
            };
            return view! {
                <RetryMistakes spots=spots title="Your mistakes" back="Done"
                    note="Find a better move than the one you played. Get it first time and it comes back later; miss it and it\u{2019}s back tomorrow."
                    on_result=on_result again_at_end=false
                    on_close=move |_| { finished.set(true); session.set(Vec::new()); }/>
            }
            .into_any();
        }

        // New mistakes from another device show here, but never interrupt practice above.
        crate::pages::profile::ctx().pulled.track();
        let back = view! {
            <button class="btn ghost back" on:click=move |_| crate::app::back_to(Route::Puzzles)><Ico name="back"/>"Puzzles"</button>
        };
        if all.is_empty() {
            return view! {
                <section class="openings review-list mis">
                    {back}
                    <h1>"Your mistakes"</h1>
                    <div class="mis-empty">
                        <div class="mis-empty-text">
                            <b class="rv-next-name">"Nothing here yet"</b>
                            <p class="muted">"Review one of your own games. Every mistake, miss and blunder you made is kept here as a puzzle, and keeps coming back until you find the better move."</p>
                            <div class="rv-session-btns">
                                <a class="btn primary" href="#/">"Find your games"</a>
                                <a class="link-btn" href="#/play">"or play Stockfish"</a>
                            </div>
                        </div>
                    </div>
                </section>
            }
            .into_any();
        }

        let due: Vec<usize> = mistakes::due(&all, t);
        let n_due = due.len();
        let games = {
            let mut g: Vec<&str> = all
                .iter()
                .map(|c| c.id.split(':').next().unwrap_or(""))
                .collect();
            g.sort_unstable();
            g.dedup();
            g.len()
        };
        let top = match due.first() {
            Some(&i) => {
                let c = all[i].clone();
                let size = n_due.min(SESSION);
                let ids: Vec<String> = due.iter().take(size).map(|&i| all[i].id.clone()).collect();
                view! {
                    <div class="rv-session">
                        <div class="op-thumb rv-next-board" aria-hidden="true" inner_html=thumb(&c)></div>
                        <div class="rv-session-text">
                            {finished.get_untracked().then(|| view! { <span class="rv-done-note">"Done for now. Nice work."</span> })}
                            <span class="muted small">{format!("{n_due} position{} to practise \u{b7} next up", if n_due == 1 { "" } else { "s" })}</span>
                            <b class="rv-next-name">{title(&c)}</b>
                            <span class="muted">{format!("vs {} \u{b7} {}", c.vs, ago(c.day, t))}</span>
                            <div class="rv-session-btns">
                                <button class="btn primary" on:click=move |_| start(ids.clone())>
                                    {format!("Practise {size}")}
                                </button>
                            </div>
                        </div>
                    </div>
                }
                .into_any()
            }
            None => {
                let next = mistakes::next_due(&all, t);
                // Early practice: the ones coming back soonest.
                let mut soon: Vec<usize> = (0..all.len()).collect();
                soon.sort_by_key(|&i| all[i].mem.due);
                let ids: Vec<String> = soon
                    .iter()
                    .take(SESSION)
                    .map(|&i| all[i].id.clone())
                    .collect();
                view! {
                    <div class="rv-session caught">
                        <div class="rv-session-text">
                            <b class="rv-next-name">{if finished.get_untracked() { "Done. All caught up." } else { "All caught up" }}</b>
                            <span class="muted">{match next {
                                Some(d) => format!("The next ones come back {}.", in_days(d.saturating_sub(t))),
                                None => String::new(),
                            }}</span>
                            <div class="rv-session-btns">
                                <button class="btn" on:click=move |_| start(ids.clone())>"Practise anyway"</button>
                            </div>
                        </div>
                    </div>
                }
                .into_any()
            }
        };

        // Newest first.
        let mut recent: Vec<Card> = all.clone();
        recent.sort_by_key(|c| std::cmp::Reverse(c.day));
        let total = recent.len();
        let row = move |c: &Card| {
            let (when, cls) = if c.is_due(t) {
                ("To practise".to_string(), "due")
            } else {
                (
                    format!("Back {}", in_days(c.mem.due.saturating_sub(t))),
                    "done",
                )
            };
            let id = c.id.clone();
            view! {
                <div class=format!("rv-line {cls}")>
                    <button class="rv-play mis-row" on:click=move |_| start(vec![id.clone()])>
                        <span class="op-thumb mis-thumb" aria-hidden="true" inner_html=thumb(c)></span>
                        <span class="rv-name">
                            <b>{title(c)}</b>
                            <span class="muted small">{format!("vs {} \u{b7} {}", c.vs, ago(c.day, t))}</span>
                        </span>
                        <span class="rv-when"><span class="rv-state"></span>{when}</span>
                    </button>
                </div>
            }
        };
        // Boards are costly to draw: the newest first, the rest when asked for.
        let first = recent.iter().take(FIRST_ROWS).map(row).collect_view();
        let rest = (total > FIRST_ROWS).then_some({
            move || {
                if show_all.get() {
                    recent[FIRST_ROWS..]
                        .iter()
                        .map(row)
                        .collect_view()
                        .into_any()
                } else {
                    view! {
                        <button class="btn ghost mis-more" on:click=move |_| show_all.set(true)>
                            {format!("Show all {total}")}
                        </button>
                    }
                    .into_any()
                }
            }
        });
        let rows = view! { {first}{rest} };

        view! {
            <section class="openings review-list mis">
                {back}
                <h1>"Your mistakes"</h1>
                <p class="muted mis-lede">{format!(
                    "{} position{} from {games} game{} you reviewed. Find the better move and each one waits longer before it comes back.",
                    all.len(), if all.len() == 1 { "" } else { "s" }, if games == 1 { "" } else { "s" }
                )}</p>
                {top}
                <div class="rv-group mis-list">
                    <div class="rv-lines">{rows}</div>
                </div>
            </section>
        }
        .into_any()
    }
}
