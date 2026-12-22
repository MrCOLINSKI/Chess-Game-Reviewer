use crate::app::{go, Route, Site};
use crate::util;
use leptos::prelude::*;
use review_core::chesscom::clean_username;
use wasm_bindgen::JsCast;

#[component]
pub fn Home() -> impl IntoView {
    // Back from a name that wasn't found: it is in the box again, ready to correct.
    let retype = take_retype();
    let typed = TYPED.with(|t| t.borrow_mut().take());
    let typing = typed.is_some();
    let name = RwSignal::new(retype.clone().map(|(_, u)| u).or(typed).unwrap_or_default());
    let site = RwSignal::new(retype.map_or_else(Site::remembered, |(s, _)| s));
    let input_ref = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(i) = input_ref.get() {
            // Once the page is in the document (the element only, no signals, in the timer).
            set_timeout(
                move || {
                    if i.is_connected() && typing {
                        // Still typing: carry on after the last letter.
                        let _ = i.focus();
                        let end = i.value().encode_utf16().count() as u32;
                        let _ = i.set_selection_range(end, end);
                    } else if i.is_connected() && !i.value().is_empty() {
                        let _ = i.focus();
                        i.select();
                    }
                },
                std::time::Duration::ZERO,
            );
        }
    });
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
            // Saved to Recent once the site confirms the player exists (see `player_found`).
            searched(site.get_untracked(), &as_typed(&input, &u));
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
    if SENT.with(|s| s.take()) {
        set_timeout(
            move || {
                if name
                    .try_get_untracked()
                    .is_some_and(|n| !n.trim().is_empty())
                {
                    submit();
                }
            },
            std::time::Duration::ZERO,
        );
    }
    let show_hint = move || name.with(|n| !n.trim().is_empty()) && !valid();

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
            <p class="sub">"Enter your username, pick a game, and Stockfish 19 goes through it move by move: accuracy for both players, every blunder and missed chance, and the better move each time. Free, with no account needed."</p>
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
                <span class="search-icon" aria-hidden="true">"@"</span>
                <input
                    node_ref=input_ref
                    type="text"
                    placeholder=move || format!("{} username", site.get().name())
                    autocomplete="off"
                    autocapitalize="off"
                    spellcheck="false"
                    aria-label=move || format!("{} username", site.get().name())
                    aria-describedby=move || show_hint().then_some("name-hint")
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
            <p class="form-hint" id="name-hint" class:show=show_hint>
                {move || if name.with(|n| n.contains("chess.com/game")) {
                    "chess.com game links can\u{2019}t be opened here. Enter the username instead, then pick the game from the list."
                } else {
                    "Usernames only contain letters, numbers, _ and -. You can also paste a profile link, or a Lichess game link."
                }}
            </p>
            <RecentPlayers/>
            <div class="home-alt">
                <button class="link-btn" on:click=move |_| { crate::services::assets::prefetch_book(); show_pgn.update(|v| *v = !*v) }>
                    {move || if show_pgn.get() { "Hide PGN box" } else { "Or paste a PGN instead" }}
                </button>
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
                        <span class="err" role="alert">{move || pgn_err.get()}</span>
                        <button class="btn primary" on:click=review_pgn disabled=move || pgn.get().trim().is_empty()>"Review PGN"</button>
                    </div>
                </div>
            </Show>
        </section>
        <SampleReview/>
        </div>
        <KeepGoing/>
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
    // Reduced motion: no rotation; each game shows its key move and changes only when asked.
    let still = {
        let w: wasm_bindgen::JsValue = util::window().into();
        js_sys::Reflect::get(&w, &"matchMedia".into())
            .ok()
            .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
            .and_then(|f| f.call1(&w, &"(prefers-reduced-motion: reduce)".into()).ok())
            .and_then(|m| js_sys::Reflect::get(&m, &"matches".into()).ok())
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    };
    // Paused while the mouse is over the card or focus is inside it.
    let hovered = RwSignal::new(false);
    let focused = RwSignal::new(false);
    // Ply currently shown, counted back from the key move (0 = key move).
    let back = RwSignal::new(if still { 0 } else { LEAD_IN });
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
            if still || hovered.get_untracked() || focused.get_untracked() {
                return;
            }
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
        let s: &'static crate::pages::samples::Sample = &SAMPLES[idx.get()];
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
                    premove: None,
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
                <div class="sample-foot">
                    <p class="sample-note" class:shown=move || back.get() == 0>{s.note}</p>
                    // The same path as a pasted PGN: the game up to its key move.
                    <a class="sample-link" href=Route::Pgn.to_hash() on:click=move |_| {
                        let pgn = format!("[Event \"{}\"]\n[White \"{}\"]\n[Black \"{}\"]\n\n{}", s.place, s.white, s.black, s.moves);
                        util::session_set("pgn", &pgn);
                    }>"See the review"</a>
                </div>
            </div>
        }
        .into_any()
    };

    view! {
        <aside class="sample" class:instant=move || instant.get() aria-label="Famous games" on:wheel=on_wheel on:touchstart=on_touch_start on:touchend=on_touch_end
            on:pointerenter=move |ev: leptos::ev::PointerEvent| if ev.pointer_type() == "mouse" { hovered.set(true) }
            on:pointerleave=move |_| hovered.set(false)
            on:focusin=move |_| focused.set(true)
            on:focusout=move |_| focused.set(false)>
            {card}
            <div class="sample-dots" role="group" aria-label="Famous moves">
                {(0..n).map(|i| view! {
                    <button class="dot-btn" class:active=move || idx.get() == i aria-pressed=move || (idx.get() == i).to_string()
                        aria-label=format!("{} vs {}", SAMPLES[i].white, SAMPLES[i].black)
                        on:click=move |_| show(i, true)></button>
                }).collect_view()}
            </div>
        </aside>
    }
}

const RECENT: &str = "recent_players";
/// Names kept in Recent.
const RECENT_KEEP: usize = 4;

/// Players searched before, newest first: (site, username). Anything that can't be a
/// username (saved by an older version, or edited by hand) is left out, and so is a second
/// spelling of the same player.
fn recent() -> Vec<(Site, String)> {
    let mut list: Vec<(Site, String)> = Vec::new();
    for e in util::store_get(RECENT).unwrap_or_default().split(',') {
        let Some((s, u)) = e.split_once(':') else {
            continue;
        };
        let site = match s {
            "c" => Site::ChessCom,
            "l" => Site::Lichess,
            _ => continue,
        };
        let u = u.trim();
        if !clean_username(u).eq_ignore_ascii_case(u)
            || list
                .iter()
                .any(|(s, x)| *s == site && x.eq_ignore_ascii_case(u))
        {
            continue;
        }
        list.push((site, u.to_string()));
    }
    list.truncate(RECENT_KEEP);
    list
}

fn site_code(site: Site) -> &'static str {
    if site == Site::Lichess {
        "l"
    } else {
        "c"
    }
}

fn recent_text(list: &[(Site, String)]) -> String {
    let text: Vec<String> = list
        .iter()
        .map(|(s, u)| format!("{}:{u}", site_code(*s)))
        .collect();
    text.join(",")
}

fn save_recent(list: &[(Site, String)]) {
    util::store_set(RECENT, &recent_text(list));
}

/// The name typed on the home page, waiting for the site to confirm the player exists.
/// Kept for the tab (a reload of the games page still counts), and in memory for when
/// the browser won't store anything.
const PENDING: &str = "pending_player";
thread_local! {
    static PENDING_MEM: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// A search for `typed` on `site`: it joins Recent once the site confirms the player.
pub fn searched(site: Site, typed: &str) {
    util::session_remove(RETYPE);
    let v = format!("{}:{typed}", site_code(site));
    util::session_set(PENDING, &v);
    PENDING_MEM.with(|p| *p.borrow_mut() = Some(v));
}

/// The pending name if it is `user` on `site`, as it was typed.
fn pending(site: Site, user: &str) -> Option<String> {
    let p = util::session_get(PENDING).or_else(|| PENDING_MEM.with(|p| p.borrow().clone()))?;
    let (code, typed) = p.split_once(':')?;
    (code == site_code(site) && typed.eq_ignore_ascii_case(user)).then(|| typed.to_string())
}

/// A name just searched for that doesn't exist, put back in the search box on the way
/// back so a typo can be fixed. Never saved to Recent.
const RETYPE: &str = "retype_player";

thread_local! {
    /// What was typed in index.html's search box before the app had started.
    static TYPED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// The search was already sent from there.
    static SENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Keeps what is in the placeholder search box, if it is being used, for the real one.
pub fn keep_typed(d: &web_sys::Document) {
    let Some(i) = d
        .query_selector("#boot-home input")
        .ok()
        .flatten()
        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
    else {
        return;
    };
    let used = d.active_element().is_some_and(|a| a == *i.as_ref());
    if used || !i.value().is_empty() {
        TYPED.with(|t| *t.borrow_mut() = Some(i.value()));
        let sent = d.query_selector("#boot-home[data-go]").ok().flatten();
        SENT.with(|s| s.set(sent.is_some()));
    }
}

fn take_retype() -> Option<(Site, String)> {
    let v = util::session_get(RETYPE)?;
    util::session_remove(RETYPE);
    let (code, typed) = v.split_once(':')?;
    let site = match code {
        "l" => Site::Lichess,
        _ => Site::ChessCom,
    };
    Some((site, typed.to_string()))
}

fn clear_pending() {
    util::session_remove(PENDING);
    PENDING_MEM.with(|p| *p.borrow_mut() = None);
}

/// The games page found this player: a name searched from the home page joins Recent,
/// spelt as it was typed until the profile gives the player's own spelling. Names that
/// don't exist never get there.
pub fn player_found(site: Site, user: &str) {
    let Some(typed) = pending(site, user) else {
        return;
    };
    clear_pending();
    let mut list = recent();
    list.retain(|(s, u)| !(*s == site && u.eq_ignore_ascii_case(user)));
    list.insert(0, (site, typed));
    list.truncate(RECENT_KEEP);
    save_recent(&list);
}

/// The player's own spelling ("MagnusCarlsen" from the profile link) replaces the typed one.
pub fn player_named(site: Site, shown: &str) {
    let mut list = recent();
    let mut changed = false;
    for (s, u) in &mut list {
        if *s == site && u.eq_ignore_ascii_case(shown) && u != shown {
            *u = shown.to_string();
            changed = true;
        }
    }
    if changed {
        save_recent(&list);
    }
}

/// No such player, or the account is closed: off the Recent list, and a search for them
/// that is still waiting never gets there.
pub fn forget_player(site: Site, user: &str) {
    if let Some(typed) = pending(site, user) {
        clear_pending();
        util::session_set(RETYPE, &format!("{}:{typed}", site_code(site)));
    }
    let mut list = recent();
    let n = list.len();
    list.retain(|(s, u)| !(*s == site && u.eq_ignore_ascii_case(user)));
    if list.len() != n {
        save_recent(&list);
    }
}

/// The username as it was typed ("MagnusCarlsen"), found in the input (a name or a
/// profile link); `clean` is its lower-case form.
fn as_typed(input: &str, clean: &str) -> String {
    input
        .split(['/', '?', '#', '@', ' '])
        .map(str::trim)
        .find(|p| p.eq_ignore_ascii_case(clean))
        .unwrap_or(clean)
        .to_string()
}

/// One-tap links back to players searched before. Each is looked up again, one after
/// another (usually from the cache): a player who no longer exists, or whose account is
/// closed, drops off; one the site can't answer for right now (offline) stays.
#[component]
fn RecentPlayers() -> impl IntoView {
    let list = RwSignal::new(recent());
    // Clear out what `recent` leaves out, so it isn't read again.
    if util::store_get(RECENT).is_some_and(|s| s != recent_text(&list.get_untracked())) {
        save_recent(&list.get_untracked());
    }
    let names = list.get_untracked();
    if !names.is_empty() {
        leptos::task::spawn_local(async move {
            for (site, user) in names {
                match crate::services::api::lookup(site, &user).await {
                    Ok(Some(p)) => player_named(site, &p.username),
                    Ok(None) => forget_player(site, &user),
                    Err(_) => continue,
                }
                if list.try_set(recent()).is_some() {
                    // The page has gone: stop checking.
                    return;
                }
            }
        });
    }
    move || {
        let l = list.get();
        (!l.is_empty()).then(|| {
            view! {
                <div class="recent-players">
                    <span class="muted small">"Recent"</span>
                    {l.into_iter().map(|(site, user)| {
                        let href = Route::Games { site, user: user.to_ascii_lowercase(), month: None }.to_hash();
                        let tag = if site == Site::Lichess { "Lichess" } else { "chess.com" };
                        let title = format!("{user} on {tag}");
                        view! { <a class="rp" href=href title=title>{user}<span class="rp-site">{tag}</span></a> }
                    }).collect_view()}
                </div>
            }
        })
    }
}

/// What to do next: today's puzzle, opening lines, puzzles and a game against Stockfish,
/// each with the visitor's own progress.
#[component]
fn KeepGoing() -> impl IntoView {
    use crate::pages::learn;
    use crate::ui::icons::{piece, ui};
    use review_core::course::courses;

    let (daily_title, daily_sub) = match crate::pages::puzzles::daily_done() {
        Some(true) => (
            "Daily puzzle",
            "Solved first try. A new one tomorrow.".to_string(),
        ),
        Some(false) => (
            "Daily puzzle",
            "Solved with help. A new one tomorrow.".to_string(),
        ),
        None => (
            "Daily puzzle",
            "The same position for everyone today. Can you find it?".to_string(),
        ),
    };

    let due = learn::due_count();
    let last = util::store_get("crs_last").and_then(|k| {
        let (slug, i) = k.split_once('/')?;
        let ci = learn::course_index(slug)?;
        let i: usize = i.parse().ok()?;
        courses()[ci]
            .chapters
            .get(i)
            .map(|ch| (ci, i, ch.name.clone()))
    });
    let (op_title, op_sub, op_href) = if due > 0 {
        (
            format!(
                "{due} opening line{} to review",
                if due == 1 { "" } else { "s" }
            ),
            "Play them from memory before you forget them.".to_string(),
            Route::ReviewDue.to_hash(),
        )
    } else if let Some((ci, i, ch)) = last {
        (
            format!("Continue the {}", courses()[ci].name),
            format!("Chapter {}: {ch}", i + 1),
            Route::Lesson(ci, i, false).to_hash(),
        )
    } else {
        let first = courses().first();
        (
            "Learn an opening".to_string(),
            first.map_or(
                "Short lines with the reason for every move.".to_string(),
                |c| {
                    format!(
                        "Start with the {}: {} short lines.",
                        c.name,
                        c.chapters.len()
                    )
                },
            ),
            first.map_or(Route::Openings.to_hash(), |_| Route::Course(0).to_hash()),
        )
    };

    let rating: Option<u32> = util::store_get("puz_rating").and_then(|v| v.parse().ok());
    let played: u32 = util::store_get("puz_played")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let pz_sub = match rating {
        Some(r) if played > 0 => format!("Rating {r} \u{b7} {played} solved or tried"),
        _ => "Tactics from real games, picked near your level.".to_string(),
    };

    // Saved mistakes from the visitor's own games, once there are any.
    let mistakes = {
        let all = crate::pages::puzzles::mine::deck();
        let due = review_core::mistakes::due(&all, learn::today()).len();
        (!all.is_empty()).then(|| {
            (
                ui("restart").to_string(),
                if due > 0 {
                    format!("{due} of your mistakes to practise")
                } else {
                    "Your mistakes".to_string()
                },
                if due > 0 {
                    "Positions from your games. Find the better move this time.".to_string()
                } else {
                    format!("All caught up \u{b7} {} saved from your games", all.len())
                },
                Route::Mistakes.to_hash(),
            )
        })
    };
    // The review opened last (stored by the review page), to pick up where it was left.
    let last_review = util::store_get("last_review").and_then(|h| match Route::parse(&h) {
        Route::Review { user, .. } => Some((
            piece("wq").to_string(),
            "Continue your last review".to_string(),
            if user.is_empty() {
                "The game you were looking at, where you left it.".to_string()
            } else {
                format!("{user}\u{2019}s game, where you left it.")
            },
            h,
        )),
        // A pasted game lives in this tab only.
        Route::Pgn if util::session_get("pgn").is_some_and(|p| !p.trim().is_empty()) => Some((
            piece("wq").to_string(),
            "Continue your last review".to_string(),
            "The game you pasted, where you left it.".to_string(),
            h,
        )),
        _ => None,
    });
    let rows = [
        last_review,
        Some((
            piece("wn"),
            daily_title.to_string(),
            daily_sub,
            Route::DailyPuzzle.to_hash(),
        )),
        mistakes,
        Some((ui("book").to_string(), op_title, op_sub, op_href)),
        Some((
            ui("bulb").to_string(),
            "Puzzles".to_string(),
            pz_sub,
            Route::Puzzles.to_hash(),
        )),
        Some((
            piece("bk"),
            "Play Stockfish".to_string(),
            "A full game at your strength, then review it.".to_string(),
            Route::Play.to_hash(),
        )),
    ];
    view! {
        <section class="next">
            <h2>"Keep improving"</h2>
            <div class="next-list">
                {rows.into_iter().flatten().map(|(ico, title, sub, href)| view! {
                    <a class="next-row" href=href>
                        <span class="next-ico" inner_html=ico></span>
                        <span class="next-text"><b>{title}</b><span class="muted">{sub}</span></span>
                        <span class="next-go" aria-hidden="true">"\u{203a}"</span>
                    </a>
                }).collect_view()}
            </div>
        </section>
    }
}
