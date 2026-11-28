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
                ctx().pasted_pgn.set(Some(text));
                go(Route::Pgn);
            }
            Err(e) => pgn_err.set(Some(e.to_string())),
        }
    };

    view! {
        <section class="hero">
            <div class="hero-glow"></div>
            <h1>"Find out where your game "<span class="grad">"turned"</span>"."</h1>
            <p class="sub">"Enter your chess.com username, pick a game and get a full Stockfish 19 review — accuracy, brilliant moves, blunders and the best alternatives. Free, and it all runs in your browser."</p>
            <form class="search" on:submit=move |ev| { ev.prevent_default(); submit(); }>
                <span class="search-icon">"@"</span>
                <input
                    type="text"
                    placeholder="chess.com username"
                    autocomplete="off"
                    autocapitalize="off"
                    spellcheck="false"
                    aria-label="chess.com username"
                    prop:value=move || name.get()
                    on:input=move |ev| name.set(event_target_value(&ev))
                />
                <button type="submit" class="btn primary" disabled=move || clean_username(&name.get()).is_empty()>"Find games"</button>
            </form>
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
        <section class="features">
            <div class="feature"><span class="f-ico" style="background:#26c2b0">"!!"</span><div><b>"Move-by-move labels"</b><p>"Brilliant, great, best, mistakes, misses and blunders — with the better move shown on the board."</p></div></div>
            <div class="feature"><span class="f-ico" style="background:#5b8fd6">"%"</span><div><b>"Accuracy scores"</b><p>"See how precisely each side played, plus an evaluation graph of the whole game."</p></div></div>
            <div class="feature"><span class="f-ico" style="background:#7fbf4d">"⚡"</span><div><b>"Fast & private"</b><p>"Rust + WebAssembly with multi-threaded Stockfish. Nothing is uploaded anywhere."</p></div></div>
        </section>
    }
}
