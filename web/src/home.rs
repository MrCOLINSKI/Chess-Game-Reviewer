use crate::app::{go, Route};
use crate::util;
use leptos::prelude::*;
use review_core::chesscom::clean_username;

#[component]
pub fn Home() -> impl IntoView {
    let name = RwSignal::new(String::new());
    let show_pgn = RwSignal::new(false);
    let pgn = RwSignal::new(String::new());
    let pgn_err = RwSignal::new(None::<String>);
    let recent = util::recent_users();

    let submit = move || {
        let u = clean_username(&name.get_untracked());
        if !u.is_empty() {
            go(Route::Games {
                user: u,
                month: None,
            });
        }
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
            <h1>"Review your chess.com games"</h1>
            <p class="sub">"Pick any game you played and Stockfish 19 goes through it move by move: accuracy for both players, every blunder and missed chance, and the better move each time. It runs in your browser."</p>
            <form class="search" on:submit=move |ev| { ev.prevent_default(); submit(); }>
                <span class="search-icon">"@"</span>
                <input
                    type="text"
                    placeholder="chess.com username"
                    autocomplete="off"
                    autocapitalize="off"
                    spellcheck="false"
                    aria-label="chess.com username"
                    on:focus=move |_| crate::engine::sf_warmup()
                    prop:value=move || name.get()
                    on:input=move |ev| name.set(event_target_value(&ev))
                />
                <button type="submit" class="btn primary" disabled=move || clean_username(&name.get()).is_empty()>"Find games"</button>
            </form>
            <p class="hint" class:show=move || { let n = name.get(); !n.trim().is_empty() && clean_username(&n).is_empty() }>
                "Usernames only contain letters, numbers, _ and -. You can also paste your chess.com profile link."
            </p>
            {(!recent.is_empty()).then(|| view! {
                <div class="recent">
                    <span class="muted">"Recent:"</span>
                    {recent.into_iter().map(|u| {
                        let u2 = u.clone();
                        view! { <button class="chip" on:click=move |_| go(Route::Games { user: u2.clone(), month: None })>{u}</button> }
                    }).collect_view()}
                </div>
            })}
            <button class="link-btn" on:click=move |_| show_pgn.update(|v| *v = !*v)>
                {move || if show_pgn.get() { "Hide PGN box" } else { "Or paste a PGN instead" }}
            </button>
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
                    <li><span class="lg-ico" inner_html=crate::icons::class_icon(c)></span>
                    <b>{c.name()}</b><span class="muted">{c.describe()}</span></li>
                }).collect_view()}
            </ul>
        </section>
    }
}

/// Famous games on the home page, each stopped at its key move. Rotates on its
/// own every few seconds; the dots jump to one (and restart the timer).
#[component]
fn SampleReview() -> impl IntoView {
    use crate::samples::SAMPLES;
    use shakmaty::{Color, Position};
    const EVERY: std::time::Duration = std::time::Duration::from_secs(6);

    let idx = RwSignal::new(0usize);
    // Bumped when a dot is clicked so the next switch waits a full interval.
    let last_pick = RwSignal::new(0f64);
    if let Ok(h) = set_interval_with_handle(
        move || {
            if js_sys::Date::now() - last_pick.get_untracked() >= EVERY.as_millis() as f64 - 50.0 {
                idx.update(|i| *i = (*i + 1) % SAMPLES.len());
            }
        },
        EVERY,
    ) {
        on_cleanup(move || h.clear());
    }

    let card = move || {
        let s = &SAMPLES[idx.get()];
        let Ok(g) = review_core::pgn::parse(s.moves) else {
            return ().into_any();
        };
        let ply = g.moves.len();
        let mv = &g.moves[ply - 1];
        let before = &g.positions[ply - 1];
        let after = &g.positions[ply];
        let black_moved = before.turn() == Color::Black;
        let board = crate::board::board_svg(&crate::board::BoardState {
            pos: after,
            flipped: black_moved,
            last: Some((mv.from, mv.to)),
            badge: Some((mv.to, s.class)),
            arrow: None,
            check: after.is_check(),
        });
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
        let num = before.fullmoves().get();
        let key = view! {
            <span class="mv current" style=format!("--c:{}", crate::icons::class_color(s.class))>
                <span class="mico" inner_html=crate::icons::class_icon(s.class)></span>
                <span class="san">{mv.san.clone()}</span>
            </span>
        };
        let row = if black_moved {
            view! { <div class="mrow"><span class="mno">{format!("{num}.")}</span><span class="mv">{g.moves[ply - 2].san.clone()}</span>{key}</div> }.into_any()
        } else {
            view! { <div class="mrow"><span class="mno">{format!("{num}.")}</span>{key}<span class="mv"></span></div> }.into_any()
        };
        view! {
            <div class="sample-body">
                <div class="sample-head">
                    <span class="sample-tag">{s.class.name()}</span>
                    <span class="muted sample-place">{s.place}</span>
                </div>
                <div class="sample-player"><span class=format!("sq {top_sq}")></span>{top}</div>
                <div class="board" inner_html=board></div>
                <div class="sample-player"><span class=format!("sq {bottom_sq}")></span>{bottom}</div>
                <div class="sample-moves">{row}</div>
                <p class="sample-note">{s.note}</p>
            </div>
        }
        .into_any()
    };

    view! {
        <aside class="sample" aria-label="Famous moves">
            {card}
            <div class="sample-dots" role="tablist">
                {(0..SAMPLES.len()).map(|i| view! {
                    <button class="dot-btn" class:active=move || idx.get() == i role="tab"
                        aria-label=format!("{} vs {}", SAMPLES[i].white, SAMPLES[i].black)
                        on:click=move |_| { idx.set(i); last_pick.set(js_sys::Date::now()); }></button>
                }).collect_view()}
            </div>
        </aside>
    }
}
