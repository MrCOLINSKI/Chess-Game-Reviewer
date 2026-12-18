use crate::app::{go, Route, Site};
use crate::util;
use leptos::prelude::*;
use review_core::chesscom::clean_username;
use wasm_bindgen::JsCast;

#[component]
pub fn Home() -> impl IntoView {
    let name = RwSignal::new(String::new());
    let site = RwSignal::new(Site::remembered());
    let pick = move |s: Site| {
        site.set(s);
        s.remember();
        crate::services::api::preconnect(s);
    };
    // A pasted link says which site it's from.
    Effect::new(move |_| {
        let n = name.get();
        if n.contains("lichess.org") && site.get_untracked() != Site::Lichess {
            pick(Site::Lichess);
        } else if n.contains("chess.com") && site.get_untracked() != Site::ChessCom {
            pick(Site::ChessCom);
        }
    });
    let show_pgn = RwSignal::new(false);
    let pgn = RwSignal::new(String::new());
    let pgn_err = RwSignal::new(None::<String>);

    let submit = move || {
        let input = name.get_untracked();
        // A Lichess game link goes straight to that game's review.
        if let Some(id) = review_core::lichess::game_id_in(&input) {
            go(Route::Review {
                site: Site::Lichess,
                user: String::new(),
                year: 0,
                month: 0,
                id,
            });
            return;
        }
        let u = clean_username(&input);
        if !u.is_empty() {
            go(Route::Games {
                site: site.get_untracked(),
                user: u,
                month: None,
            });
        }
    };
    let valid = move || {
        let n = name.get();
        !clean_username(&n).is_empty() || review_core::lichess::game_id_in(&n).is_some()
    };

    let review_pgn = move |_| {
        let text = pgn.get_untracked();
        match review_core::pgn::parse(&text) {
            Ok(_) => {
                util::session_set("pgn", &text);
                go(Route::Pgn);
            }
            Err(e) => pgn_err.set(Some(e.to_string())),
        }
    };

    view! {
        <div class="home-top">
        <section class="hero">
            <h1>"Review your chess.com and Lichess games"</h1>
            <p class="sub">"Pick any game you played and Stockfish 19 goes through it move by move: accuracy for both players, every blunder and missed chance, and the better move each time. It runs in your browser."</p>
            <div class="site-pick" role="group" aria-label="Where you play">
                {[Site::ChessCom, Site::Lichess].into_iter().map(|s| view! {
                    <button type="button" class="site-opt" class:active=move || site.get() == s
                        aria-pressed=move || (site.get() == s).to_string() on:click=move |_| pick(s)>{s.name()}</button>
                }).collect_view()}
            </div>
            <form class="search" on:submit=move |ev| {
                ev.prevent_default();
                if valid() {
                    submit();
                } else if let Some(i) = document().query_selector(".search input").ok().flatten() {
                    let _ = i.unchecked_into::<web_sys::HtmlElement>().focus();
                }
            }>
                <span class="search-icon">"@"</span>
                <input
                    type="text"
                    placeholder=move || format!("{} username", site.get().name())
                    autocomplete="off"
                    autocapitalize="off"
                    spellcheck="false"
                    aria-label=move || format!("{} username", site.get().name())
                    on:focus=move |_| {
                        // A review is likely next: start the engine and the opening book,
                        // and open the connection to the site's API.
                        crate::services::engine::sf_warmup();
                        crate::services::assets::prefetch_book();
                        crate::services::api::preconnect(site.get_untracked());
                    }
                    prop:value=move || name.get()
                    on:input=move |ev| name.set(event_target_value(&ev))
                />
                <button type="submit" class="btn primary">"Find games"</button>
            </form>
            <p class="form-hint" class:show=move || { let n = name.get(); !n.trim().is_empty() && !valid() }>
                "Usernames only contain letters, numbers, _ and -. You can also paste a profile link, or a Lichess game link."
            </p>
            <div class="home-alt">
                <button class="link-btn" on:click=move |_| { crate::services::assets::prefetch_book(); show_pgn.update(|v| *v = !*v) }>
                    {move || if show_pgn.get() { "Hide PGN box" } else { "Or paste a PGN instead" }}
                </button>
                <a class="link-btn" href="#/play">"Play Stockfish"</a>
            </div>
            <Show when=move || show_pgn.get()>
                <div class="pgn-box">
                    <textarea
                        class:invalid=move || pgn_err.get().is_some()
                        rows="7"
                        placeholder="[Event \"...\"]\n1. e4 e5 2. Nf3 ..."
                        aria-label="PGN"
                        prop:value=move || pgn.get()
                        on:input=move |ev| { pgn.set(event_target_value(&ev)); pgn_err.set(None); }
                    ></textarea>
                    <div class="row">
                        <span class="err">{move || pgn_err.get()}</span>
                        <button class="btn primary" on:click=review_pgn disabled=move || pgn.get().trim().is_empty()>"Review PGN"</button>
                    </div>
                </div>
            </Show>
        </section>
        <SampleReview/>
        </div>
        <section class="legend">
            <h2>"How moves are graded"</h2>
            <p class="muted">"Each move is scored by how much it lowered your winning chances compared with the engine\u{2019}s best move."</p>
            <ul class="legend-list">
                {review_core::review::Class::ALL.into_iter().map(|c| view! {
                    <li><span class="lg-ico" inner_html=crate::ui::icons::class_icon(c)></span>
                    <b>{c.name()}</b><span class="muted">{c.describe()}</span></li>
                }).collect_view()}
            </ul>
        </section>
    }
}

/// Famous games on the home page. Each one plays its last few moves on the
/// board, stops on the key move with its grade, holds, then the next game
/// starts. The mouse wheel, a swipe or the dots switch games directly.
#[component]
fn SampleReview() -> impl IntoView {
    use crate::pages::samples::SAMPLES;
    use shakmaty::{Color, Position};
    use std::sync::Arc;

    /// Moves played out before the key move.
    const LEAD_IN: usize = 6;
    /// One tick per move; the key move is then held for HOLD ticks.
    const TICK_MS: u32 = 1000;
    const HOLD: u32 = 6;

    let n = SAMPLES.len();
    let idx = RwSignal::new(0usize);
    // Ply currently shown, counted back from the key move (0 = key move).
    let back = RwSignal::new(LEAD_IN);
    let held = RwSignal::new(0u32);
    // Direction of the last switch, so the next game slides in from that side.
    let dir = RwSignal::new(1i8);

    // When the user switches (wheel, swipe, dot) everything is instant: the game
    // appears on its key move with no transitions. Auto-rotation animates.
    let instant = RwSignal::new(false);
    let show = move |i: usize, by_user: bool| {
        let (cur, next) = (idx.get_untracked(), i % n);
        dir.set(if next >= cur { 1 } else { -1 });
        instant.set(by_user);
        back.set(if by_user { 0 } else { LEAD_IN });
        held.set(0);
        idx.set(next);
    };
    let step_game = move |d: isize, by_user: bool| {
        show(
            (idx.get_untracked() as isize + d).rem_euclid(n as isize) as usize,
            by_user,
        );
        // wrap-around keeps the direction of travel
        dir.set(if d < 0 { -1 } else { 1 });
    };

    if let Ok(h) = set_interval_with_handle(
        move || {
            if back.get_untracked() > 0 {
                back.update(|b| *b -= 1);
            } else if held.get_untracked() < HOLD {
                held.update(|h| *h += 1);
            } else {
                step_game(1, false);
            }
        },
        std::time::Duration::from_millis(TICK_MS.into()),
    ) {
        on_cleanup(move || h.clear());
    }

    // Mouse wheel / trackpad: small deltas add up to one "notch" (~80px) per game,
    // with a short gap between switches so one flick doesn't spin through every game.
    let wheel_acc = RwSignal::new(0f64);
    let last_event = RwSignal::new(0f64);
    let last_switch = RwSignal::new(0f64);
    let on_wheel = move |ev: leptos::ev::WheelEvent| {
        let d = if ev.delta_y().abs() >= ev.delta_x().abs() {
            ev.delta_y()
        } else {
            ev.delta_x()
        };
        // Lines / pages (Firefox) to pixels.
        let d = match ev.delta_mode() {
            1 => d * 40.0,
            2 => d * 400.0,
            _ => d,
        };
        ev.prevent_default();
        let now = js_sys::Date::now();
        if now - last_event.get_untracked() > 400.0 {
            wheel_acc.set(0.0);
        }
        last_event.set(now);
        wheel_acc.update(|a| *a += d);
        let acc = wheel_acc.get_untracked();
        if acc.abs() >= 80.0 && now - last_switch.get_untracked() > 120.0 {
            wheel_acc.set(0.0);
            last_switch.set(now);
            step_game(if acc > 0.0 { 1 } else { -1 }, true);
        }
    };
    // Horizontal swipe on touch screens (vertical swipes still scroll the page).
    let touch_start = RwSignal::new(None::<(i32, i32)>);
    let on_touch_start = move |ev: leptos::ev::TouchEvent| {
        touch_start.set(ev.touches().get(0).map(|t| (t.client_x(), t.client_y())));
    };
    let on_touch_end = move |ev: leptos::ev::TouchEvent| {
        if let (Some((x0, y0)), Some(t)) =
            (touch_start.get_untracked(), ev.changed_touches().get(0))
        {
            let (dx, dy) = (t.client_x() - x0, t.client_y() - y0);
            if dx.abs() > 40 && dx.abs() > dy.abs() * 2 {
                step_game(if dx < 0 { 1 } else { -1 }, true);
            }
        }
        touch_start.set(None);
    };

    let card = move || {
        let s = &SAMPLES[idx.get()];
        let Ok(g) = review_core::pgn::parse(s.moves) else {
            return ().into_any();
        };
        let g = Arc::new(g);
        let key_ply = g.moves.len();
        let black_moved = g.positions[key_ply - 1].turn() == Color::Black;
        let (top, bottom) = if black_moved {
            (s.white, s.black)
        } else {
            (s.black, s.white)
        };
        let (top_sq, bottom_sq) = if black_moved {
            ("white", "black")
        } else {
            ("black", "white")
        };
        let class = s.class;
        let shown = move || key_ply.saturating_sub(back.get()).max(1);

        let board = {
            let g = g.clone();
            move || {
                let ply = shown();
                let mv = &g.moves[ply - 1];
                let pos = &g.positions[ply];
                crate::ui::board::board_svg(&crate::ui::board::BoardState {
                    pos,
                    flipped: black_moved,
                    last: Some((mv.from, mv.to)),
                    badge: (ply == key_ply).then_some((mv.to, class)),
                    arrow: None,
                    slide: !instant.get_untracked(),
                    selected: None,
                    targets: &[],
                    verdict: None,
                    lifted: None,
                    hint: None,
                })
            }
        };
        let row = {
            let g = g.clone();
            move || {
                let ply = shown();
                let is_key = ply == key_ply;
                let before = &g.positions[ply - 1];
                let num = before.fullmoves().get();
                let san = g.moves[ply - 1].san.clone();
                let cell = view! {
                    <span class="mv" class:current=is_key style=format!("--c:{}", crate::ui::icons::class_color(class))>
                        {is_key.then(|| view! { <span class="mico" inner_html=crate::ui::icons::class_icon(class)></span> })}
                        <span class="san">{san}</span>
                    </span>
                };
                if before.turn() == Color::Black {
                    let prev = g.moves[ply - 2].san.clone();
                    view! { <div class="mrow"><span class="mno">{format!("{num}.")}</span><span class="mv"><span class="san">{prev}</span></span>{cell}</div> }.into_any()
                } else {
                    view! { <div class="mrow"><span class="mno">{format!("{num}.")}</span>{cell}<span class="mv"></span></div> }.into_any()
                }
            }
        };
        view! {
            <div class="sample-body" class:from-left=move || dir.get_untracked() < 0>
                <div class="sample-head">
                    <span class="sample-tag">{class.name()}</span>
                    <span class="muted sample-place">{s.place}</span>
                </div>
                <div class="sample-player"><span class=format!("sq {top_sq}")></span>{top}</div>
                <div class="board" inner_html=board></div>
                <div class="sample-player"><span class=format!("sq {bottom_sq}")></span>{bottom}</div>
                <div class="sample-moves">{row}</div>
                <p class="sample-note" class:shown=move || back.get() == 0>{s.note}</p>
            </div>
        }
        .into_any()
    };

    view! {
        <aside class="sample" class:instant=move || instant.get() aria-label="Famous moves" on:wheel=on_wheel on:touchstart=on_touch_start on:touchend=on_touch_end>
            {card}
            <div class="sample-dots" role="tablist">
                {(0..n).map(|i| view! {
                    <button class="dot-btn" class:active=move || idx.get() == i role="tab"
                        aria-label=format!("{} vs {}", SAMPLES[i].white, SAMPLES[i].black)
                        on:click=move |_| show(i, true)></button>
                }).collect_view()}
            </div>
        </aside>
    }
}
