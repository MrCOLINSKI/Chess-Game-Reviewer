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
                <p>"Your browser keeps these on your device, only to make the site work:"</p>
                <ul class="pv-list">
                    <li>"Your settings (theme, pieces, sound, engine depth, opponent strength)"</li>
                    <li>"Your puzzle rating, streaks, puzzles you\u{2019}ve seen and the opening lines you\u{2019}ve learned"</li>
                    <li>"Reviews you\u{2019}ve run and players you\u{2019}ve looked up"</li>
                    <li>"Openings from your linked accounts\u{2019} games"</li>
                    <li>"Mistakes saved from your reviewed games"</li>
                    <li>"The game you\u{2019}re playing against Stockfish"</li>
                    <li>"If you\u{2019}re signed in: your username, your picture and a key that keeps you signed in"</li>
                    <li>"An offline copy of the app and its data, so it loads fast and works without a connection"</li>
                </ul>
                <p>"Clearing your browser\u{2019}s site data removes all of it."</p>
            </section>

            <section>
                <h2>"Games and the engine"</h2>
                <p>"When you look up a player or link an account, your browser asks the public chess.com or Lichess API for their games, so those sites see that request like any visit. Stockfish runs on your device: games you review aren\u{2019}t sent to us, unless you make a profile (see below)."</p>
            </section>

            <section>
                <h2>"If you make a profile"</h2>
                <p>"A profile keeps your progress in sync across devices. It\u{2019}s stored with Cloudflare, which hosts the site, and holds:"</p>
                <ul class="pv-list">
                    <li><b>"Your username"</b>", and when you made the profile."</li>
                    <li><b>"A check for your password, not the password."</b>" Your browser scrambles the password before sending it, and the server scrambles it again, so nobody can read it back, us included."</li>
                    <li><b>"Your progress"</b>": puzzle rating, whether you did today\u{2019}s puzzle, course and opening lines, streaks, any chess.com or Lichess names you link, the games you reviewed (opening, colour, result, accuracy and the day) and the mistakes saved from them (the position, the move and your opponent\u{2019}s username). Also when it was last saved."</li>
                    <li><b>"Your picture"</b>", if you add one."</li>
                    <li><b>"Sign-in sessions"</b>", which expire after about six months without use."</li>
                </ul>
                <p>"To stop spam and password guessing, your IP address is kept briefly next to sign-ups (one hour) and sign-ins (15 minutes), then deleted automatically."</p>
            </section>

            <section>
                <h2>"Deleting it"</h2>
                <p>"Delete your profile any time from the Profile page: your username, password check, progress and picture are removed straight away, and every sign-in stops working. Two things stay for a while and then delete themselves: records of sign-ins on your other devices, which hold your username (up to six months), and a random number marking the profile as deleted (one hour). Progress on your device stays until you clear it."</p>
                <button class="btn" on:click=move |_| go(Route::Account)>"Go to Profile"</button>
            </section>

            <section>
                <h2>"The rest"</h2>
                <p>"We don\u{2019}t sell or share your data, and nothing is used for ads. Hindsight isn\u{2019}t affiliated with chess.com or Lichess. Under 13? Ask a parent before making a profile."</p>
            </section>

            <p class="pv-updated">"Last updated 22 December 2026"</p>
        </article>
    }
}
