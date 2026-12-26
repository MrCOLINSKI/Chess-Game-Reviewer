//! The review screen: board, eval bar and graph, move list, accuracies and controls.
use super::line::{line_strip, LineState};
use super::*;
use crate::ui::player::PlayerLine;

/// Where the panel sits under the board, the comment above it (see style.css).
const ONE_COLUMN: &str = "(max-width: 759px), (orientation: portrait) and (max-width: 1100px)";

/// Marks the history entry a review's retry is open in.
const RETRY_ENTRY: &str = "retry";

#[component]
pub(super) fn ReviewScreen(data: ReviewData, back: Route) -> impl IntoView {
    let game = data.game.clone();
    let n = game.moves.len();
    // Back from another page (or from chess.com after "Open on"): the move it was left on.
    let ply = RwSignal::new(
        util::history_get("ply")
            .and_then(|p| p.parse::<usize>().ok())
            .unwrap_or(0)
            .min(n),
    );
    // Home offers this review again ("Continue where you left off").
    util::store_set("last_review", &util::current_hash());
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
    // "Retry your mistakes" open over the review.
    let retrying = RwSignal::new(false);
    // The player's own mistakes from this game kept in "Your mistakes".
    let kept = RwSignal::new(0usize);
    let user_color = data.user_color;
    // An engine line being played out on the board instead of the game.
    let ls = LineState::new();
    ls.follow(game.clone(), evals, depth);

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
    // The move on screen is kept in the history entry, a moment after stepping stops
    // (browsers limit how often the entry can be rewritten).
    {
        let timer = StoredValue::new(None::<TimeoutHandle>);
        Effect::new(move |_| {
            let p = ply.get();
            if let Some(t) = timer.get_value() {
                t.clear();
            }
            let hash = util::current_hash();
            let save = move || {
                // Not once another page has taken over the history entry.
                if util::current_hash() == hash {
                    util::history_set("ply", &p.to_string());
                }
            };
            timer.set_value(
                set_timeout_with_handle(save, std::time::Duration::from_millis(400)).ok(),
            );
        });
        on_cleanup(move || {
            if let Some(t) = timer.get_value() {
                t.clear();
            }
        });
    }
    let goto = move |p: usize| {
        ls.close();
        ply.set(p.min(n));
    };
    // Steps through the line on the board when one is shown, else the game.
    let step = move |d: isize| {
        if !ls.step(d) {
            ply.update(|p| *p = p.saturating_add_signed(d).min(n));
        }
    };
    // Going to a move of the game closes the line, the one it started from included.
    Effect::new(move |prev: Option<()>| {
        ply.track();
        if prev.is_some() {
            ls.close();
        }
    });
    // Sound for each move stepped to in the line.
    Effect::new(move |prev: Option<Option<(usize, bool, usize)>>| {
        let now = ls
            .line
            .with(|l| l.as_ref().map(|l| (l.base, l.better, l.at)));
        if let (Some(Some((b, k, a))), Some((b2, k2, a2))) = (prev, now) {
            if (b, k) == (b2, k2) && a2 > 0 && a2 != a {
                ls.line.with_untracked(|l| {
                    if let Some(l) = l {
                        crate::ui::sound::play_move(&l.positions[a2 - 1], &l.moves[a2 - 1].0);
                    }
                });
            }
        }
        now
    });
    let flip = move || flipped.update(|f| *f = !*f);

    // This screen's analysis run; closing the screen stops it, but not a run that
    // another review screen has started since.
    let run = Arc::new(AtomicU32::new(0));
    {
        let (game, run) = (game.clone(), run.clone());
        Effect::new(move |_| {
            restart.track();
            // A line belongs to the review it was opened in.
            ls.close();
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
        // Extra engines go once their last search ends, unless another review starts.
        engine::sf_release_idle();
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
        if let Some(s) = ls.line.with(|l| l.as_ref().map(|l| l.score())) {
            return s;
        }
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
    // Where the game left the book: the move, who played it, and the book's moves there.
    // (Not when it came back into the book by transposition.)
    let left_book = {
        let sans: Vec<&str> = game.moves.iter().map(|m| m.san.as_str()).collect();
        let standard = game.positions.first() == Some(&shakmaty::Chess::default());
        standard
            .then(|| review_core::teach::left_book(&sans))
            .flatten()
            .filter(|d| {
                game.positions
                    .get(d.ply + 1)
                    .is_some_and(|p| !Book::get().on_line(p))
            })
            .map(|d| {
                let white = d.ply % 2 == 0;
                let who = match data.user_color {
                    Some(c) if (c == shakmaty::Color::White) == white => "you",
                    Some(_) => "your opponent",
                    None if white => "White",
                    None => "Black",
                };
                let no = review_core::pgn::move_number(d.ply);
                let book: Vec<String> = d.book.iter().map(|m| format!("{no}{m}")).collect();
                let book = match book.as_slice() {
                    [a] => a.clone(),
                    [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
                    [] => String::new(),
                };
                (d.ply, format!("{no}{}", sans[d.ply]), who, book, d.line)
            })
    };
    let odds = game.extra_material();
    // The player's own game, once reviewed: logged for the profile's favourite openings.
    if let Some(color) = data.user_color.filter(|_| data.own) {
        let vs = if color == Color::White {
            data.black.name.clone()
        } else {
            data.white.name.clone()
        };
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
            kept.set(rev.with_untracked(|r| {
                crate::pages::puzzles::mine::save_review(
                    &game,
                    r,
                    &evals.get_untracked(),
                    color,
                    &vs,
                )
            }));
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
        // Leave typing and browser shortcuts (Ctrl+F, Alt+←, …) alone, and the hidden
        // review while its mistakes are being retried.
        if typing
            || ev.ctrl_key()
            || ev.meta_key()
            || ev.alt_key()
            || retrying.try_get_untracked().unwrap_or(true)
        {
            return;
        }
        match ev.key().as_str() {
            "ArrowLeft" => step(-1),
            "ArrowRight" => step(1),
            // Up and Down keep scrolling the page.
            "Home" => goto(0),
            "End" => goto(n),
            "f" | "F" => flip(),
            "Escape" if ls.active() => ls.close_to_button(),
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
            // A line being played out: its position, the move that led there, and an
            // arrow to its next move.
            if let Some(svg) = ls.line.with(|l| {
                l.as_ref().map(|l| {
                    let next = (show_arrow.get() && l.at < l.moves.len()).then(|| l.moves[l.at].2);
                    board_svg(&BoardState {
                        pos: &l.positions[l.at],
                        flipped: flipped.get(),
                        last: l.at.checked_sub(1).map(|i| l.moves[i].2),
                        badge: None,
                        arrow: next,
                        slide: false,
                        selected: None,
                        targets: &[],
                        verdict: None,
                        lifted: None,
                        hint: None,
                        premove: None,
                    })
                })
            }) {
                return svg;
            }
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
                premove: None,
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

    // The current move's review. Only its own move's grade (not every engine result)
    // re-renders it, and screen readers hear each new comment.
    let cur_move = Memo::new(move |_| {
        let p = ply.get();
        (p > 0)
            .then(|| rev.with(|r| r.moves[p - 1].clone()))
            .flatten()
    });
    let start_hint = if media("(pointer: coarse)") {
        "Start of the game. Swipe across the board or tap a move to step through."
    } else {
        "Start of the game. Step through with \u{2190} \u{2192}, or click any move."
    };
    let comment_body = {
        let game = game.clone();
        move || {
            let p = ply.get();
            if p == 0 {
                return view! { <span class="c-text">{start_hint}</span> }.into_any();
            }
            match cur_move.get() {
                None => view! { <span class="spinner sm"></span><span class="c-text">{format!("Analysing {}\u{2026}", game.moves[p - 1].san)}</span> }.into_any(),
                Some(m) => {
                    let eval = move || evals.with(|v| v[p].as_ref().map(|e| e.score.label())).unwrap_or_default();
                    view! {
                        <span class="c-ico" inner_html=class_icon(m.class)></span>
                        <span class="c-text">{grade_words(&m.comment, m.class)}</span>
                        <span class="c-eval">{eval}</span>
                    }
                    .into_any()
                }
            }
        }
    };
    let comment_style = move || {
        cur_move
            .with(|m| m.as_ref().map(|m| format!("--c:{}", class_color(m.class))))
            .unwrap_or_default()
    };
    // Phones and upright tablets: stepping with the comment scrolled out of sight brings it back (with the
    // board and controls right under it).
    let comment_ref = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |prev: Option<usize>| {
        let p = ply.get();
        if prev.is_some_and(|q| q != p) && media(ONE_COLUMN) {
            if let Some(c) = comment_ref.get_untracked() {
                // Above the screen or under the sticky top bar.
                if c.get_bounding_client_rect().top() < 64.0 {
                    c.scroll_into_view();
                }
            }
        }
        p
    });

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

    // Once the review is final: the player's own mistakes (both sides' when it's not their game).
    let final_done = Memo::new(move |_| complete.get() && refined.get() == progress.get().1);
    let mistakes =
        Memo::new(move |_| rev.with(|r| review_core::retry::mistakes(r, user_color).len()));
    let can_retry = Memo::new(move |_| final_done.get() && mistakes.get() > 0);
    let retry_label = if user_color.is_some() {
        "Retry your mistakes"
    } else {
        "Retry the mistakes"
    };
    // What had focus (and where the page was) when the retry opened: both come back after.
    let opener = StoredValue::new_local(None::<(web_sys::HtmlElement, f64)>);
    let open_retry = move |ev: leptos::ev::MouseEvent| {
        let el = ev
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok());
        let w = crate::util::window();
        // Its search would keep the engine from checking the first moves tried.
        ls.close();
        opener.set_value(el.map(|e| (e, w.scroll_y().unwrap_or(0.0))));
        util::history_open(RETRY_ENTRY);
        retrying.set(true);
        w.scroll_to_with_x_and_y(0.0, 0.0);
    };
    let close_retry = move || {
        retrying.set(false);
        if let Some((el, y)) = opener.get_value() {
            request_animation_frame(move || {
                crate::util::window().scroll_to_with_x_and_y(0.0, y);
                let _ = el.focus();
            });
        }
    };
    // The retry has its own history entry: Back closes it, Forward (or a reload) opens it.
    let leave_retry = move || {
        let back = util::history_get(RETRY_ENTRY).is_some()
            && util::window().history().is_ok_and(|h| h.back().is_ok());
        if !back {
            close_retry();
        }
    };
    let here = util::current_hash();
    let pop = window_event_listener(leptos::ev::popstate, move |_| {
        // Another page: this one is about to go.
        if util::current_hash() != here {
            return;
        }
        let want = util::history_get(RETRY_ENTRY).is_some();
        match retrying.try_get_untracked() {
            Some(true) if !want => close_retry(),
            Some(false) if want && can_retry.try_get_untracked() == Some(true) => {
                ls.close();
                retrying.set(true);
            }
            _ => {}
        }
    });
    on_cleanup(move || pop.remove());
    Effect::new(move |opened: Option<bool>| {
        let opened = opened.unwrap_or(false);
        if !opened && can_retry.get() && util::history_get(RETRY_ENTRY).is_some() {
            retrying.set(true);
        }
        opened || can_retry.get()
    });
    // Built once; only the numbers change as the analysis goes.
    let accs = Memo::new(move |_| rev.with(|r| (r.white.accuracy, r.black.accuracy)));
    let counts = Memo::new(move |_| {
        rev.with(|r| {
            r.white
                .counts
                .iter()
                .zip(&r.black.counts)
                .map(|(&(_, w), &(_, b))| (w, b))
                .collect::<Vec<_>>()
        })
    });
    // The moves worth looking at, in game order, once the review is in: a tap jumps there.
    let moments = Memo::new(move |_| {
        if !complete.get() {
            return Vec::new();
        }
        rev.with(|r| {
            r.moves
                .iter()
                .enumerate()
                .filter_map(|(i, m)| m.as_ref().map(|m| (i, m.class)))
                .filter(|&(_, c)| c.is_notable())
                .collect::<Vec<_>>()
        })
    });
    let key_moments = {
        let game = game.clone();
        let any = Memo::new(move |_| moments.with(|m| !m.is_empty()));
        move || {
            let game = game.clone();
            any.get().then(|| {
                let item = move |(i, c): (usize, Class)| {
                    let pos = &game.positions[i];
                    let no = pos.fullmoves().get();
                    let dots = if pos.turn() == Color::White { "." } else { "\u{2026}" };
                    let label = format!("{no}{dots} {}", game.moves[i].san);
                    let aria = format!("{label}, {}", c.name());
                    view! {
                        <li><button class="km" class:current=move || ply.get() == i + 1 style=format!("--c:{}", class_color(c)) aria-label=aria title=c.name() on:click=move |_| { goto(i + 1); show_board() }>
                            <span class="km-ico" inner_html=class_icon(c)></span>{label}
                        </button></li>
                    }
                };
                view! {
                    <div class="card key-moments">
                        <h2 class="km-head">"Key moments"</h2>
                        <ul class="km-list"><For each=move || moments.get() key=|m| *m children=item/></ul>
                    </div>
                }
            })
        }
    };
    let summary = {
        let (white, black) = (data.white.clone(), data.black.clone());
        let acc = move |white: bool| {
            let a = accs.with(|a| if white { a.0 } else { a.1 });
            match (complete.get(), a) {
                (false, _) => "\u{2026}".to_string(),
                (true, Some(a)) => format!("{a:.1}"),
                (true, None) => "\u{2014}".to_string(),
            }
        };
        let side = move |cls: &'static str, dot: &'static str, p: &Player, is_white: bool| {
            let rating = p.rating.map(|r| format!("({r})")).unwrap_or_default();
            view! {
                <div class=format!("acc {cls}")>
                    <div class="acc-name" title=p.label()><span class=format!("dot {dot}")></span><span class="nm">{p.name.clone()}</span><span class="rt">{rating}</span></div>
                    <div class="acc-num">{move || acc(is_white)}</div>
                    <div class="muted small">"Accuracy"</div>
                </div>
            }
        };
        let count = move |i: usize, white: bool| {
            move || {
                counts.with(|c| {
                    c.get(i)
                        .map(|&(w, b)| if white { w } else { b })
                        .unwrap_or(0)
                })
            }
        };
        let rows = Class::ALL
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                let color = class_color(c);
                view! {
                    <div class="crow" class:zero=move || counts.with(|v| v.get(i).is_none_or(|&(w, b)| w + b == 0))>
                        <span class="cnum" style=format!("--c:{color}")>{count(i, true)}</span>
                        <span class="cname"><span class="cico" inner_html=class_icon(c)></span>{c.name()}</span>
                        <span class="cnum" style=format!("--c:{color}")>{count(i, false)}</span>
                    </div>
                }
            })
            .collect_view();
        view! {
            <div class="acc-row">
                {side("white-side", "white", &white, true)}
                {side("black-side", "black", &black, false)}
            </div>
            <div class="counts">{rows}</div>
            {move || (kept.get() > 0).then(|| view! {
                <a class="kept-note" href="#/puzzles/mistakes">
                    {format!("{} saved to Your mistakes", if kept.get() == 1 { "1 position".to_string() } else { format!("{} positions", kept.get()) })}
                    <span aria-hidden="true">"\u{203a}"</span>
                </a>
            })}
        }
    };

    // first half: quick pass, second half: refining pass
    let progress_frac = move || {
        let (d, t) = progress.get();
        let r = refined.get();
        if r == t {
            1.0
        } else {
            (d + r) as f64 / (2 * t.max(1)) as f64
        }
    };
    let depth_select = move |ev: leptos::ev::Event| {
        if let Ok(d) = event_target_value(&ev).parse::<u32>() {
            ctx().set_depth(d);
        }
    };

    // Each player's line by the board: name, taken pieces, and their accuracy once it's in.
    let line_game = StoredValue::new((data.white.clone(), data.black.clone(), game.clone()));
    let player_line = move |top: bool| {
        let colour = Memo::new(move |_| {
            if top == flipped.get() {
                Color::White
            } else {
                Color::Black
            }
        });
        let who = move |f: fn(&Player) -> Option<String>| {
            Signal::derive(move || {
                line_game
                    .with_value(|(w, b, _)| f(if colour.get() == Color::White { w } else { b }))
            })
        };
        let name = who(|p| Some(p.name.clone()));
        let taken = Memo::new(move |_| {
            let i = ply.get();
            line_game.with_value(|(_, _, g)| {
                let ms: Vec<_> = g.moves[..i].iter().map(|m| m.mv).collect();
                review_core::play::taken(&g.positions[..=i], &ms, colour.get())
            })
        });
        let turn =
            move || line_game.with_value(|(_, _, g)| g.positions[ply.get()].turn() == colour.get());
        let acc = move || {
            let a = accs.with(|a| {
                if colour.get() == Color::White {
                    a.0
                } else {
                    a.1
                }
            });
            a.filter(|_| complete.get()).map(|a| {
                view! { <span class="pl-acc" title="Accuracy"><b>{format!("{a:.1}")}</b><span class="muted">"accuracy"</span></span> }
            })
        };
        view! {
            <PlayerLine name=Signal::derive(move || name.get().unwrap_or_default())
                rating=who(|p| p.rating.map(|r| r.to_string()))
                colour=colour taken=taken turn=Signal::derive(turn)
                extra=move || view! { {acc} }/>
        }
    };

    let game_retry = game.clone();
    let game_line = game.clone();
    let title = format!("{} vs {}", data.white.name, data.black.name);
    let ReviewData { subtitle, link, .. } = data;
    // "*": unfinished, or a game cut short (like the home page's famous moments).
    let result = data.game.result().to_string();

    view! {
        <Show when=move || retrying.get()>
            {
                let game = game_retry.clone();
                move || {
                    let r = rev.get_untracked();
                    let plies = review_core::retry::mistakes(&r, user_color);
                    let own = user_color.is_some();
                    let spots = game_spots(&game, &evals.get_untracked(), &r, &plies, own);
                    view! {
                        <RetryMistakes spots=spots
                            title=if own { "Retry your mistakes" } else { "Retry the mistakes" }
                            back="Back to review"
                            note="Positions from this game where a move lost a lot. Any move the engine rates as good counts, not only its first choice."
                            on_close=move |_| leave_retry()/>
                    }
                }
            }
        </Show>
        <section class="review" class:complete=complete class:hidden=move || retrying.get() class:has-now=has_opening>
            <div class="review-head">
                <button class="btn ghost" on:click=move |_| crate::app::back_to(back.clone())><Ico name="back"/>"Back"</button>
                <div class="rh-title">
                    <h1 class="rv-title"><span class="rv-names">{title}</span>{(result != "*").then(|| view! { <span class="result-tag">{result}</span> })}</h1>
                    <div class="muted small rv-sub">{subtitle}</div>
                    {opening_name.map(|o| view! { <div class="opening">{o}</div> })}
                    {left_book.map(|(p, mv, who, book, line)| view! {
                        <div class="left-book">
                            "Left the book with "
                            <button class="link-btn" title="Show this move" on:click=move |_| ply.set(p + 1)>{mv}</button>
                            {format!(" ({who}). Book moves: {book}. ")}
                            <a href=Route::Opening(line, false).to_hash()>{format!("Learn the {}", line_name(line))}</a>
                        </div>
                    })}
                </div>
                <div class="rh-side">
                    <div class="rh-tools">
                        <label class="muted small" for="depth">"Depth"</label>
                        <select id="depth" class="select sm" on:change=depth_select>
                            {DEPTHS.into_iter().map(|(d, l)| {
                                view! { <option value=d.to_string() selected=move || depth.get() == d>{l}</option> }
                            }).collect_view()}
                        </select>
                        {link.map(|l| {
                            let site = if l.contains("lichess.org") { "Lichess" } else { "chess.com" };
                            // Same tab: coming Back returns to this move (kept in the history entry).
                            view! { <a class="btn ghost sm" href=l rel="noopener" on:click=move |_| util::history_set("ply", &ply.get_untracked().to_string())>{format!("Open on {site}")}<Ico name="external"/></a> }
                        })}
                    </div>
                    <Show when=move || !can_retry.get() fallback=move || view! {
                        <button class="btn primary sm rh-retry retry-open" on:click=open_retry><Ico name="restart"/>{move || format!("{retry_label} ({})", mistakes.get())}</button>
                    }>
                    <div class="progress" class:done=move || refined.get() == progress.get().1
                        role="progressbar" aria-label="Analysis progress" aria-valuemin="0" aria-valuemax="100"
                        aria-valuenow=move || format!("{:.0}", progress_frac() * 100.0)>
                        <div class="bar" style:width=move || format!("{}%", progress_frac() * 100.0)></div>
                        <span class="ptext">{move || {
                            let (d, t) = progress.get();
                            match error.get() {
                                Some(e) => format!("{e}."),
                                None if from_cache.get() => "Review complete · loaded from earlier".to_string(),
                                None if refined.get() == t => format!("Review complete · {}", engine::label(true)),
                                None if d == t => format!("Refining at depth {} · {} / {t}", depth.get(), refined.get()),
                                None if !has_quick_pass(depth.get()) => format!("Analysing at depth {} · {d} / {t} · {}", depth.get(), engine::label(d > 0)),
                                None => format!("Quick look · {d} / {t} positions · {}", engine::label(d > 0)),
                            }
                        }}</span>
                    </div>
                    </Show>
                </div>
            </div>

            <Show when=move || error.get().is_some()>
                <div class="engine-err">
                {if odds {
                    view! { <span>"This game starts with extra pieces, which Stockfish can\u{2019}t analyse. You can still play through the moves."</span> }.into_any()
                } else {
                    view! {
                        <span>"The analysis stopped before finishing."</span>
                        <button class="btn sm" on:click=move |_| restart.update(|r| *r += 1)>"Restart analysis"</button>
                    }.into_any()
                }}
                </div>
            </Show>

            <div class="review-grid">
                <div class="board-col">
                    {player_line(true)}
                    <div class="board-wrap">
                        <div class="evalbar" class:white-top=move || flipped.get() class:white-ahead=move || { white_pct.get() >= 50.0 } title="Evaluation"
                            role="img" aria-label=move || cur_eval.get().map(|s| format!("Evaluation {}", s.label())).unwrap_or_else(|| "Evaluation not ready".into())>
                            <div class="eb-white" style:height=move || format!("{:.1}%", white_pct.get())></div>
                            <span class="eb-label">{move || cur_eval.get().map(bar_label).unwrap_or_else(|| "…".into())}</span>
                        </div>
                        <div class="board" inner_html=board_html on:pointerdown=swipe_down on:pointerup=swipe_up on:pointercancel=swipe_cancel></div>
                    </div>
                    {player_line(false)}
                    <div class="controls" role="group" aria-label="Move through the game">
                        <button class="btn icon" title="Start (Home)" aria-label="First move" on:click=move |_| goto(0) inner_html=ICON_FIRST></button>
                        <button class="btn icon" title="Previous (←)" aria-label="Previous move" on:click=move |_| step(-1) inner_html=ICON_PREV></button>
                        <button class="btn icon" title="Next (→)" aria-label="Next move" on:click=move |_| step(1) inner_html=ICON_NEXT></button>
                        <button class="btn icon" title="End (End)" aria-label="Last move" on:click=move |_| goto(n) inner_html=ICON_LAST></button>
                        <button class="btn icon" title="Flip board (F)" aria-label="Flip board" on:click=move |_| flip() inner_html=ICON_FLIP></button>
                        <button class="btn icon wide" class:active=move || show_arrow.get() aria-pressed=move || show_arrow.get().to_string() title="Show the better move as an arrow" on:click=move |_| show_arrow.update(|a| *a = !*a)>{move || if show_arrow.get() { "Hints on" } else { "Hints off" }}</button>
                    </div>
                </div>

                <div class="panel">
                    {has_opening.then(|| view! {
                        <div class="opening-now" title="Opening so far">
                            <img src="/icons/book.png" alt="" width="18" height="18" style:visibility=move || if ply.get() == 0 { "hidden" } else { "visible" }/>
                            <span>{opening_now}</span>
                        </div>
                    })}
                    <div class="comment" node_ref=comment_ref style=comment_style aria-live="polite" aria-atomic="true">{comment_body}</div>
                    {line_strip(game_line.clone(), evals, cur_move, ply, ls, user_color, depth)}
                    <div class="card graph" on:click=graph_click title="Click to jump" aria-hidden="true">
                        <div class="graph-inner">
                            <div class="graph-body" inner_html=graph_html></div>
                            <div class="g-cur" style:left=graph_cursor></div>
                        </div>
                    </div>
                    {key_moments}
                    <div class="card movelist" node_ref=list_ref role="group" aria-label="Moves">{moves_view}</div>
                    <div class="card summary">{summary}</div>
                </div>
            </div>
        </section>
    }
}

/// A book line's short name for a link: the variation, or the opening when it has none.
fn line_name(i: usize) -> String {
    review_core::book::lines()
        .get(i)
        .map(|l| {
            l.name
                .rsplit(':')
                .next()
                .unwrap_or(l.name)
                .split(',')
                .next()
                .unwrap_or_default()
                .trim()
                .to_string()
        })
        .unwrap_or_else(|| "line".into())
}

/// Scrolls up to the board when it's out of sight: the key moments are far below it.
fn show_board() {
    let find = |sel| document().query_selector(sel).ok().flatten();
    let hidden = find(".review .board").is_some_and(|b| b.get_bounding_client_rect().top() < 40.0);
    if let Some(grid) = find(".review-grid").filter(|_| hidden) {
        grid.scroll_into_view();
    }
}

/// Whether a CSS media query matches (e.g. a touch screen, a phone-width layout).
fn media(q: &str) -> bool {
    let w = crate::util::window();
    js_sys::Reflect::get(&w, &"matchMedia".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .and_then(|f| f.call1(&w, &q.into()).ok())
        .and_then(|m| js_sys::Reflect::get(&m, &"matches".into()).ok())
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}
