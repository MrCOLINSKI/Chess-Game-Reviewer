use crate::app::{ctx, go, Route};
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
            go(Route::Games { user: u, month: None });
        }
    };

    let review_pgn = move |_| {
        let text = pgn.get_untracked();
        match review_core::pgn::parse(&text) {
            Ok(_) => {
                util::session_set("pgn", &text);
                ctx().pasted_pgn.set(Some(text));
                go(Route::Pgn);
            }
            Err(e) => pgn_err.set(Some(e.to_string())),
        }
    };

    view! {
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
        <section class="legend">
            <h2>"How moves are graded"</h2>
            <p class="muted">"Each move is scored by how much it lowered your winning chances compared with the engine\u{2019}s best move."</p>
            <ul class="legend-list">
                {review_core::review::Class::ALL.into_iter().map(|c| view! {
                    <li><span class="lg-ico" inner_html=crate::icons::class_icon(c)></span>
                    <b>{c.name()}</b><span class="muted">{legend_text(c)}</span></li>
                }).collect_view()}
            </ul>
        </section>
    }
}

fn legend_text(c: review_core::review::Class) -> &'static str {
    use review_core::review::Class::*;
    match c {
        Brilliant => "A sound piece sacrifice",
        Great => "The only move that holds the position",
        Best => "The engine\u{2019}s top choice",
        Excellent => "Costs under 2% win chance",
        Good => "Costs 2\u{2013}5%",
        Book => "Known opening theory",
        Forced => "The only legal move",
        Inaccuracy => "Costs 5\u{2013}10%",
        Mistake => "Costs 10\u{2013}20%",
        Miss => "Didn\u{2019}t punish the opponent\u{2019}s error",
        Blunder => "Costs 20% or more",
    }
}
