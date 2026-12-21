//! The review screen: board, eval bar and graph, move list, accuracies and controls.
use super::*;

#[component]
pub(super) fn ReviewScreen(data: ReviewData, back: Route) -> impl IntoView {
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
    // "Retry your mistakes" open over the review.
    let retrying = RwSignal::new(false);
    // The player's own mistakes from this game kept in "Your mistakes".
    let kept = RwSignal::new(0usize);
    let user_color = data.user_color;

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
    // The player's own game, once reviewed: logged for the profile's favourite openings.
    if let Some(color) = data.user_color {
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

    // Once the review is final: the player's own mistakes (both sides' when it's not their game).
    let retry_button = move |r: &Review, done: bool| {
        let n = review_core::retry::mistakes(r, user_color).len();
        (done && n > 0).then(|| {
            let label = if user_color.is_some() {
                "Retry your mistakes"
            } else {
                "Retry the mistakes"
            };
            view! {
                <button class="btn primary retry-open" on:click=move |_| {
                    retrying.set(true);
                    crate::util::window().scroll_to_with_x_and_y(0.0, 0.0);
                }><Ico name="restart"/>{format!("{label} ({n})")}</button>
            }
        })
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
                {retry_button(&r, done && refined.get() == progress.get().1)}
                {move || (kept.get() > 0).then(|| view! {
                    <a class="kept-note" href="#/puzzles/mistakes">
                        {format!("{} saved to Your mistakes", if kept.get() == 1 { "1 position".to_string() } else { format!("{} positions", kept.get()) })}
                        <span aria-hidden="true">"\u{203a}"</span>
                    </a>
                })}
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

    let game_retry = game.clone();
    let title = format!("{} vs {}", data.white.name, data.black.name);
    let ReviewData { subtitle, link, .. } = data;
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
                            on_close=move |_| retrying.set(false)/>
                    }
                }
            }
        </Show>
        <section class="review" class:hidden=move || retrying.get()>
            <div class="review-head">
                <button class="btn ghost" on:click=move |_| crate::app::back_to(back.clone())><Ico name="back"/>"Back"</button>
                <div class="rh-title">
                    <h2>{title}<span class="result-tag">{result}</span></h2>
                    <div class="muted small">{subtitle}</div>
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
                            view! { <a class="btn ghost sm" href=l target="_blank" rel="noopener">{format!("Open on {site}")}<Ico name="external"/></a> }
                        })}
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
                </div>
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
