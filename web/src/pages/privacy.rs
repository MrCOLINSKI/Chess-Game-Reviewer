//! What the site stores, where, and for how long.
use crate::app::{go, Route};
use leptos::prelude::*;

#[component]
pub fn Privacy() -> impl IntoView {
    view! {
        <article class="privacy">
            <p class="pv-kicker">"Privacy"</p>
            <h1>"What Hindsight keeps, and what it doesn\u{2019}t"</h1>
            <p class="pv-lede">"Short version: no cookies, no ads, no tracking. Your progress lives in your browser unless you make a profile to sync it."</p>

            <div class="pv-facts">
                <div class="pv-fact"><b>"No cookies"</b><span>"Nothing to accept, so there\u{2019}s no banner."</span></div>
                <div class="pv-fact"><b>"No tracking"</b><span>"No analytics, ads or third-party scripts."</span></div>
                <div class="pv-fact"><b>"Profiles are optional"</b><span>"Everything works without signing in."</span></div>
            </div>

            <section>
                <h2>"In your browser"</h2>
                <p>"Your settings and progress are saved in your browser\u{2019}s local storage: theme, pieces, sound, puzzle rating, opening lines, mistakes saved from your reviewed games and the game you\u{2019}re playing. It stays on your device and is only used to make the site work. Clearing your browser\u{2019}s site data removes it."</p>
            </section>

            <section>
                <h2>"Games and the engine"</h2>
                <p>"When you look up a player, your browser asks the public chess.com or Lichess API for their games, so those sites see that request like any visit. Stockfish runs on your device: games you review aren\u{2019}t sent to us, unless you make a profile (see below)."</p>
            </section>

            <section>
                <h2>"If you make a profile"</h2>
                <p>"A profile keeps your progress in sync across devices. It\u{2019}s stored with Cloudflare, which hosts the site, and holds:"</p>
                <ul class="pv-list">
                    <li><b>"Your username"</b>" and when you made the profile."</li>
                    <li><b>"A check for your password, not the password."</b>" Your browser scrambles the password before sending it, and the server scrambles it again, so nobody can read it back, us included."</li>
                    <li><b>"Your progress"</b>": puzzle rating, opening lines, streaks and settings, any chess.com or Lichess names you link, and the openings and mistakes saved from games you reviewed (the position, the move and your opponent\u{2019}s username)."</li>
                    <li><b>"Your picture"</b>", if you add one."</li>
                    <li><b>"Sign-in sessions"</b>", which expire after 180 days."</li>
                </ul>
                <p>"To stop spam and password guessing, your IP address is kept briefly next to sign-ups (one hour) and failed sign-ins (15 minutes), then deleted automatically."</p>
            </section>

            <section>
                <h2>"Deleting it"</h2>
                <p>"Delete your profile any time from the Profile page: your username, password check, progress, picture and sessions are removed straight away. Progress on your device stays until you clear it."</p>
                <button class="btn" on:click=move |_| go(Route::Account)>"Go to Profile"</button>
            </section>

            <section>
                <h2>"The rest"</h2>
                <p>"We don\u{2019}t sell or share your data, and nothing is used for ads. Hindsight isn\u{2019}t affiliated with chess.com or Lichess. Under 13? Ask a parent before making a profile."</p>
            </section>

            <p class="pv-updated">"Last updated 20 December 2026"</p>
        </article>
    }
}
