use crate::api;
use crate::app::{ctx, go, Route};
use crate::board::{board_svg, class_color, graph_svg, BoardState};
use crate::engine;
use crate::util::{self, format_date, game_id};
use leptos::prelude::*;
use leptos::task::spawn_local;
use review_core::book::Book;
use review_core::chesscom::{clean_username, Month};
use review_core::pgn::{self, Game};
use review_core::review::{review, Class, PosEval, Review};
use shakmaty::{uci::UciMove, Color, Position};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use wasm_bindgen::JsCast;

static GENERATION: AtomicU32 = AtomicU32::new(0);

#[derive(Clone)]
pub struct ReviewData {
    pub game: Arc<Game>,
    pub white: (String, Option<u32>),
    pub black: (String, Option<u32>),
    pub user_color: Option<Color>,
    pub subtitle: String,
    pub link: Option<String>,
    pub result: String,
}

fn header_rating(g: &Game, key: &str) -> Option<u32> {
    g.header(key).and_then(|v| v.parse().ok())
}

/// Loads a chess.com game by route params, then shows the review.
#[component]
pub fn ChessComReview(user: String, year: u32, month: u32, id: String) -> impl IntoView {
    let user = clean_username(&user);
    let state = RwSignal::new(None::<Result<ReviewData, String>>);
    {
        let user = user.clone();
        spawn_local(async move {
            let m = Month { year, month, url: format!("{}/player/{}/games/{year}/{month:02}", review_core::chesscom::API, user) };
            let res = match api::games(&m, &user).await {
                Err(e) => Err(e),
                Ok(list) => match list.into_iter().find(|g| game_id(&g.game.url) == id) {
                    None => Err("That game couldn't be found in this player's archive.".to_string()),
                    Some(s) => match pgn::parse(&s.game.pgn) {
                        Err(e) => Err(format!("Couldn't read this game: {e}")),
                        Ok(game) => {
                            let w = &s.game.white;
                            let b = &s.game.black;
                            let tc = s.game.time_class.clone();
                            let tc = if tc.is_empty() { String::new() } else { format!("{}{} · ", tc[..1].to_uppercase(), &tc[1..]) };
                            let result = game.header("Result").unwrap_or("*").to_string();
                            let ending = s.ending();
                            Ok(ReviewData {
                                white: (w.username.clone(), Some(w.rating)),
                                black: (b.username.clone(), Some(b.rating)),
                                user_color: Some(if s.user_is_white { Color::White } else { Color::Black }),
                                subtitle: format!("{tc}{} · {}{}", s.time_label(), format_date(s.game.end_time), if ending.is_empty() { String::new() } else { format!(" · {ending}") }),
                                link: Some(s.game.url.clone()),
                                result,
                                game: Arc::new(game),
                            })
                        }
                    },
                },
            };
            let _ = state.try_set(Some(res));
        });
    }
    let back_user = user.clone();
    move || match state.get() {
        None => view! { <div class="loading-page"><div class="spinner"></div><p class="muted">"Loading game…"</p></div> }.into_any(),
        Some(Err(e)) => {
            let u = back_user.clone();
            view! {
                <div class="empty"><div class="empty-ico">"♛"</div><p>{e}</p>
                <button class="btn primary" on:click=move |_| go(Route::Games { user: u.clone(), month: Some((year, month)) })>"← Back"</button></div>
            }.into_any()
        }
        Some(Ok(data)) => {
            let u = back_user.clone();
            view! { <ReviewScreen data=data back=Route::Games { user: u, month: Some((year, month)) }/> }.into_any()
        }
    }
}

#[component]
pub fn PgnReview() -> impl IntoView {
    let text = ctx().pasted_pgn.get_untracked().or_else(|| util::session_get("pgn"));
    let parsed = text.as_deref().map(pgn::parse);
    match parsed {
        Some(Ok(game)) => {
            let name = |k: &str, d: &str| game.header(k).filter(|v| !v.is_empty() && *v != "?").unwrap_or(d).to_string();
            let data = ReviewData {
                white: (name("White", "White"), header_rating(&game, "WhiteElo")),
                black: (name("Black", "Black"), header_rating(&game, "BlackElo")),
                user_color: None,
                subtitle: [game.header("Event"), game.header("Date")].into_iter().flatten().filter(|v| !v.is_empty() && !v.contains('?')).collect::<Vec<_>>().join(" · "),
                link: None,
                result: game.header("Result").unwrap_or("*").to_string(),
                game: Arc::new(game),
            };
            view! { <ReviewScreen data=data back=Route::Home/> }.into_any()
        }
        _ => view! {
            <div class="empty"><div class="empty-ico">"♟"</div><p>"No PGN loaded. Paste one on the home page."</p>
            <button class="btn primary" on:click=move |_| go(Route::Home)>"Go home"</button></div>
        }.into_any(),
    }
}

fn start_analysis(game: Arc<Game>, depth: u32, evals: RwSignal<Vec<Option<PosEval>>>, error: RwSignal<Option<String>>, engine_label: RwSignal<String>) {
    let my_gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    engine::sf_stop();
    engine::sf_new_game();
    let _ = error.try_set(None);
    let n = game.positions.len();
    let _ = evals.try_set(vec![None; n]);
    spawn_local(async move {
        for i in 0..n {
            if GENERATION.load(Ordering::SeqCst) != my_gen {
                return;
            }
            match engine::analyze(&game, i, depth).await {
                Ok(e) => {
                    if GENERATION.load(Ordering::SeqCst) != my_gen {
                        return;
                    }
                    let _ = evals.try_update(|v| {
                        if i < v.len() {
                            v[i] = Some(e)
                        }
                    });
                    if i == 0 || i == 1 {
                        let _ = engine_label.try_set(engine::sf_mode());
                    }
                }
                Err(msg) => {
                    // A superseded run (user navigated / changed depth) is expected to fail quietly.
                    if GENERATION.load(Ordering::SeqCst) == my_gen {
                        let _ = error.try_set(Some(msg));
                    }
                    return;
                }
            }
        }
    });
}

fn uci_squares(pos: &shakmaty::Chess, uci_str: &str, mode: shakmaty::CastlingMode) -> Option<(u8, u8)> {
    let m = UciMove::from_ascii(uci_str.as_bytes()).ok()?.to_move(pos).ok()?;
    Some(pgn::move_squares(&m, mode))
}

#[component]
fn ReviewScreen(data: ReviewData, back: Route) -> impl IntoView {
    let game = data.game.clone();
    let n = game.moves.len();
    let ply = RwSignal::new(0usize);
    let flipped = RwSignal::new(data.user_color == Some(Color::Black));
    let evals = RwSignal::new(vec![None::<PosEval>; n + 1]);
    let error = RwSignal::new(None::<String>);
    let engine_label = RwSignal::new("Loading Stockfish 19…".to_string());
    let depth = ctx().depth;
    let restart = RwSignal::new(0u32);
    let show_arrow = RwSignal::new(true);

    {
        let game = game.clone();
        Effect::new(move |_| {
            restart.track();
            let d = depth.get();
            start_analysis(game.clone(), d, evals, error, engine_label);
        });
    }
    on_cleanup(|| {
        GENERATION.fetch_add(1, Ordering::SeqCst);
        engine::sf_stop();
    });

    let rev = {
        let game = game.clone();
        Memo::new(move |_| review(&game, &evals.get()))
    };
    let progress = Memo::new(move |_| {
        let v = evals.get();
        let done = v.iter().filter(|e| e.is_some()).count();
        (done, v.len())
    });

    let opening = Book::get().opening_of(&game.positions);

    // keyboard navigation
    let kb = window_event_listener(leptos::ev::keydown, move |ev| {
        if let Some(t) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) {
            let tag = t.tag_name();
            if tag == "INPUT" || tag == "TEXTAREA" || tag == "SELECT" {
                return;
            }
        }
        match ev.key().as_str() {
            "ArrowLeft" => { ply.update(|p| *p = p.saturating_sub(1)); ev.prevent_default(); }
            "ArrowRight" => { ply.update(|p| *p = (*p + 1).min(n)); ev.prevent_default(); }
            "ArrowUp" | "Home" => { ply.set(0); ev.prevent_default(); }
            "ArrowDown" | "End" => { ply.set(n); ev.prevent_default(); }
            "f" | "F" => flipped.update(|f| *f = !*f),
            _ => {}
        }
    });
    on_cleanup(move || kb.remove());

    // board
    let board_html = {
        let game = game.clone();
        move || {
            let p = ply.get();
            let r = rev.get();
            let pos = &game.positions[p];
            let last = (p > 0).then(|| (game.moves[p - 1].from, game.moves[p - 1].to));
            let mr = if p > 0 { r.moves.get(p - 1).cloned().flatten() } else { None };
            let badge = mr.as_ref().map(|m| (game.moves[p - 1].to, m.class));
            let arrow = if show_arrow.get() {
                mr.as_ref()
                    .filter(|m| !matches!(m.class, Class::Best | Class::Book | Class::Forced | Class::Brilliant | Class::Great))
                    .and_then(|m| m.best_uci.as_deref())
                    .and_then(|u| uci_squares(&game.positions[p - 1], u, game.mode))
            } else {
                None
            };
            board_svg(&BoardState { pos, flipped: flipped.get(), last, badge, arrow, check: pos.is_check() })
        }
    };

    // eval bar values
    let cur_eval = move || {
        let p = ply.get();
        let v = evals.get();
        (0..=p).rev().find_map(|i| v.get(i).cloned().flatten()).map(|e| e.score)
    };
    let bar_white_pct = move || cur_eval().map(|s| s.white_win_pct()).unwrap_or(50.0);
    let bar_label = move || cur_eval().map(|s| s.label()).unwrap_or_else(|| "…".into());

    // graph
    let graph_html = move || {
        let v = evals.get();
        let pts: Vec<Option<f64>> = v.iter().map(|e| e.as_ref().map(|e| e.score.white_win_pct())).collect();
        let marks: Vec<(usize, Class)> = rev
            .get()
            .moves
            .iter()
            .flatten()
            .filter(|m| matches!(m.class, Class::Brilliant | Class::Great | Class::Mistake | Class::Miss | Class::Blunder))
            .map(|m| (m.ply, m.class))
            .collect();
        graph_svg(&pts, &marks, ply.get())
    };
    let graph_click = move |ev: leptos::ev::MouseEvent| {
        if let Some(el) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) {
            let rect = el.get_bounding_client_rect();
            if rect.width() > 0.0 {
                let frac = ((ev.client_x() as f64 - rect.left()) / rect.width()).clamp(0.0, 1.0);
                ply.set((frac * n as f64).round() as usize);
            }
        }
    };

    // current move comment
    let comment = {
        let game = game.clone();
        move || {
            let p = ply.get();
            if p == 0 {
                return view! { <div class="comment neutral"><span class="c-text">"Starting position. Use ← → or the buttons below, or tap a move."</span></div> }.into_any();
            }
            let r = rev.get();
            match r.moves.get(p - 1).cloned().flatten() {
                None => view! { <div class="comment neutral"><span class="spinner sm"></span><span class="c-text">{format!("Analyzing {}…", game.moves[p - 1].san)}</span></div> }.into_any(),
                Some(m) => {
                    let ev = evals.get().get(p).cloned().flatten().map(|e| e.score.label()).unwrap_or_default();
                    let color = class_color(m.class);
                    view! {
                        <div class="comment" style=format!("--c:{color}")>
                            <span class="c-ico" inner_html=crate::icons::class_icon(m.class)></span>
                            <span class="c-text">{m.comment.clone()}</span>
                            <span class="c-eval">{ev}</span>
                        </div>
                    }.into_any()
                }
            }
        }
    };

    // move list
    let list_ref = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        let p = ply.get();
        let _ = rev.get();
        if let Some(list) = list_ref.get() {
            if p == 0 {
                list.set_scroll_top(0);
                return;
            }
            if let Ok(Some(cur)) = list.query_selector(&format!("[data-ply=\"{p}\"]")) {
                if let Ok(cur) = cur.dyn_into::<web_sys::HtmlElement>() {
                    let top = cur.offset_top() as f64;
                    let h = cur.offset_height() as f64;
                    let view_top = list.scroll_top() as f64;
                    let view_h = list.client_height() as f64;
                    if top < view_top + 4.0 {
                        list.set_scroll_top((top - 40.0).max(0.0) as i32);
                    } else if top + h > view_top + view_h - 4.0 {
                        list.set_scroll_top((top + h - view_h + 40.0) as i32);
                    }
                }
            }
        }
    });
    let moves_view = {
        let game = game.clone();
        move || {
            let r = rev.get();
            let mut rows = Vec::new();
            let start_black = game.positions[0].turn() == Color::Black;
            let start_no = game.positions[0].fullmoves().get();
            let mut i = 0;
            let mut row_no = start_no;
            while i < n {
                let mut cells = Vec::new();
                if i == 0 && start_black {
                    cells.push(view! { <span class="mv empty">"…"</span> }.into_any());
                } else {
                    cells.push(move_cell(&game, &r, i, ply));
                    i += 1;
                }
                if i < n {
                    cells.push(move_cell(&game, &r, i, ply));
                    i += 1;
                }
                rows.push(view! { <div class="mrow"><span class="mno">{format!("{row_no}.")}</span>{cells}</div> });
                row_no += 1;
            }
            rows.collect_view()
        }
    };

    // summary
    let summary = {
        let white = data.white.clone();
        let black = data.black.clone();
        move || {
            let r: Review = rev.get();
            let (d, t) = progress.get();
            let complete = d == t;
            let acc = |a: Option<f64>| if complete { a.map(|a| format!("{a:.1}")).unwrap_or_else(|| "—".into()) } else { "…".into() };
            let rows = Class::ALL
                .iter()
                .enumerate()
                .map(|(k, c)| {
                    let wc = r.white.counts[k].1;
                    let bc = r.black.counts[k].1;
                    let color = class_color(*c);
                    view! {
                        <div class="crow" class:zero=wc + bc == 0>
                            <span class="cnum" style=format!("color:{color}")>{wc}</span>
                            <span class="cname"><span class="cico" inner_html=crate::icons::class_icon(*c)></span>{c.name()}</span>
                            <span class="cnum" style=format!("color:{color}")>{bc}</span>
                        </div>
                    }
                })
                .collect_view();
            let rating = |r: Option<u32>| r.map(|r| format!("({r})")).unwrap_or_default();
            view! {
                <div class="acc-row">
                    <div class="acc white-side">
                        <div class="acc-name"><span class="dot white"></span>{white.0.clone()}<span class="rt">{rating(white.1)}</span></div>
                        <div class="acc-num">{acc(r.white.accuracy)}</div>
                        <div class="muted small">"Accuracy"</div>
                    </div>
                    <div class="acc black-side">
                        <div class="acc-name"><span class="dot black"></span>{black.0.clone()}<span class="rt">{rating(black.1)}</span></div>
                        <div class="acc-num">{acc(r.black.accuracy)}</div>
                        <div class="muted small">"Accuracy"</div>
                    </div>
                </div>
                <div class="counts">{rows}</div>
            }
        }
    };

    let depth_select = move |ev: leptos::ev::Event| {
        if let Ok(d) = event_target_value(&ev).parse::<u32>() {
            util::store_set("depth", &d.to_string());
            depth.set(d);
        }
    };

    let (top_name, bottom_name) = {
        let w = data.white.clone();
        let b = data.black.clone();
        (move || if flipped.get() { w.clone() } else { b.clone() }, {
            let w = data.white.clone();
            let b = data.black.clone();
            move || if flipped.get() { b.clone() } else { w.clone() }
        })
    };
    let fmt_player = |p: (String, Option<u32>)| format!("{}{}", p.0, p.1.map(|r| format!(" ({r})")).unwrap_or_default());

    let subtitle = data.subtitle.clone();
    let link = data.link.clone();
    let result = data.result.clone();
    let title = format!("{} vs {}", data.white.0, data.black.0);
    let opening_name = opening.map(|o| format!("{} · {}", o.eco, o.name));
    let back2 = back.clone();

    view! {
        <section class="review">
            <div class="review-head">
                <button class="btn ghost" on:click=move |_| go(back2.clone())>"← Back"</button>
                <div class="rh-title">
                    <h2>{title}<span class="result-tag">{result}</span></h2>
                    <div class="muted small">{subtitle}</div>
                    {opening_name.map(|o| view! { <div class="opening">{o}</div> })}
                </div>
                <div class="rh-tools">
                    <label class="muted small" for="depth">"Depth"</label>
                    <select id="depth" class="select sm" on:change=depth_select>
                        {[(10u32, "Quick (10)"), (14, "Normal (14)"), (18, "Deep (18)"), (22, "Max (22)")].into_iter().map(|(d, l)| {
                            view! { <option value=d.to_string() selected=move || depth.get() == d>{l}</option> }
                        }).collect_view()}
                    </select>
                    {link.map(|l| view! { <a class="btn ghost sm" href=l target="_blank" rel="noopener"><img src="brand/chesscom-pawn.svg" alt="" width="11" height="15"/>"Open on chess.com"</a> })}
                </div>
            </div>

            <div class="progress" class:done=move || { let (d, t) = progress.get(); d == t }>
                <div class="bar" style:width=move || { let (d, t) = progress.get(); format!("{}%", d as f64 / t.max(1) as f64 * 100.0) }></div>
                <span class="ptext">{move || {
                    let (d, t) = progress.get();
                    if let Some(e) = error.get() { format!("{e}.") }
                    else if d == t { format!("Review complete · {}", engine_label.get()) }
                    else { format!("Analyzing {} / {} positions · {}", d, t, engine_label.get()) }
                }}</span>
            </div>

            <Show when=move || error.get().is_some()>
                <div class="engine-err"><span>"The analysis stopped before finishing."</span>
                <button class="btn sm" on:click=move |_| restart.update(|r| *r += 1)>"Restart analysis"</button></div>
            </Show>

            <div class="review-grid">
                <div class="board-col">
                    <div class="pname top">{move || fmt_player(top_name())}</div>
                    <div class="board-wrap">
                        <div class="evalbar" class:flipped=move || flipped.get() title="Evaluation">
                            <div class="eb-white" style:height=move || format!("{:.1}%", bar_white_pct())></div>
                            <span class="eb-label" class:onwhite=move || { bar_white_pct() >= 50.0 }>{bar_label}</span>
                        </div>
                        <div class="board" inner_html=board_html></div>
                    </div>
                    <div class="pname bottom">{move || fmt_player(bottom_name())}</div>
                    <div class="controls">
                        <button class="btn icon" title="Start (↑)" aria-label="First move" on:click=move |_| ply.set(0)>"⏮"</button>
                        <button class="btn icon" title="Previous (←)" aria-label="Previous move" on:click=move |_| ply.update(|p| *p = p.saturating_sub(1))>"◀"</button>
                        <button class="btn icon" title="Next (→)" aria-label="Next move" on:click=move |_| ply.update(|p| *p = (*p + 1).min(n))>"▶"</button>
                        <button class="btn icon" title="End (↓)" aria-label="Last move" on:click=move |_| ply.set(n)>"⏭"</button>
                        <button class="btn icon" title="Flip board (F)" aria-label="Flip board" on:click=move |_| flipped.update(|f| *f = !*f)>"⇅"</button>
                        <button class="btn icon wide" class:active=move || show_arrow.get() aria-pressed=move || show_arrow.get().to_string() title="Show the better move as an arrow" on:click=move |_| show_arrow.update(|a| *a = !*a)>{move || if show_arrow.get() { "Hints on" } else { "Hints off" }}</button>
                    </div>
                </div>

                <div class="panel">
                    {comment}
                    <div class="card graph" on:click=graph_click title="Click to jump">
                        <div class="graph-inner" inner_html=graph_html></div>
                    </div>
                    <div class="card movelist" node_ref=list_ref>{moves_view}</div>
                    <div class="card summary">{summary}</div>
                </div>
            </div>
        </section>
    }
}

fn move_cell(game: &Game, r: &Review, i: usize, ply: RwSignal<usize>) -> AnyView {
    let san = game.moves[i].san.clone();
    let class = r.moves.get(i).cloned().flatten().map(|m| m.class);
    let target = i + 1;
    let icon = class.map(|c| {
        view! { <span class="mico" title=c.name() inner_html=crate::icons::class_icon(c)></span> }
    });
    let aria = match class { Some(c) => format!("{} ({})", game.moves[i].san, c.name()), None => game.moves[i].san.clone() };
    let css = class.map(|c| format!("mv cls-{}", c.css())).unwrap_or_else(|| "mv".into());
    view! {
        <button class=css class:current=move || ply.get() == target data-ply=target.to_string() aria-label=aria on:click=move |_| ply.set(target)>{icon}<span class="san">{san}</span></button>
    }
    .into_any()
}
