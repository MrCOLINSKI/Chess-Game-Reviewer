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

/// A real example on the home page: Morphy's 16. Qb8+!! from the Opera Game (Paris, 1858),
/// drawn with the same board, icons and eval bar as the review screen.
#[component]
fn SampleReview() -> impl IntoView {
    use review_core::review::Class;
    const OPERA: &str = "1. e4 e5 2. Nf3 d6 3. d4 Bg4 4. dxe5 Bxf3 5. Qxf3 dxe5 6. Bc4 Nf6 7. Qb3 Qe7 8. Nc3 c6 9. Bg5 b5 10. Nxb5 cxb5 11. Bxb5+ Nbd7 12. O-O-O Rd8 13. Rxd7 Rxd7 14. Rd1 Qe6 15. Bxd7+ Nxd7 16. Qb8+";
    let board = review_core::pgn::parse(OPERA).ok().map(|g| {
        let ply = g.moves.len();
        let mv = &g.moves[ply - 1];
        crate::board::board_svg(&crate::board::BoardState {
            pos: &g.positions[ply],
            flipped: false,
            last: Some((mv.from, mv.to)),
            badge: Some((mv.to, Class::Brilliant)),
            arrow: None,
            check: true,
        })
    });
    let icon =
        |c: Class| view! { <span class="mico" inner_html=crate::icons::class_icon(c)></span> };
    view! {
        <aside class="sample" aria-label="Example review">
            <div class="sample-head">
                <span class="sample-tag">"Example review"</span>
                <span class="muted">"Paris, 1858"</span>
            </div>
            <div class="sample-player"><span class="sq black"></span>"Duke Karl & Count Isouard"</div>
            <div class="board" inner_html=board.unwrap_or_default()></div>
            <div class="sample-player"><span class="sq white"></span>"Paul Morphy"</div>
            <div class="sample-moves">
                <div class="mrow"><span class="mno">"15."</span>
                    <span class="mv">{icon(Class::Best)}<span class="san">"Bxd7+"</span></span>
                    <span class="mv">{icon(Class::Forced)}<span class="san">"Nxd7"</span></span>
                </div>
                <div class="mrow"><span class="mno">"16."</span>
                    <span class="mv current">{icon(Class::Brilliant)}<span class="san">"Qb8+"</span></span>
                    <span class="mv sample-note">"Brilliant · mate in 2"</span>
                </div>
            </div>
        </aside>
    }
}
