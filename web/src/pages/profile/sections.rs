//! Profile page sections: linked chess.com and Lichess accounts, appearance (theme and piece
//! set) and course progress.
use super::stats::plural;
use crate::util;
use leptos::prelude::*;

/// chess.com and Lichess accounts linked to the profile, with the scan's progress.
pub(super) fn linked_accounts() -> impl IntoView {
    use crate::app::Site;
    let sc = crate::services::scan::ctx();
    crate::services::scan::watch(sc);
    let row = move |site: Site| {
        let input = RwSignal::new(String::new());
        let busy = RwSignal::new(false);
        let err = RwSignal::new(None::<String>);
        let link = move || {
            let name = input.get_untracked().trim().to_string();
            if name.is_empty() || busy.get_untracked() {
                return;
            }
            busy.set(true);
            err.set(None);
            leptos::task::spawn_local(async move {
                // Checks the account exists before linking it.
                let r = crate::services::api::archives(site, &name).await;
                match r {
                    Ok(_) => {
                        // The name as the player writes it, when the site says.
                        let clean = review_core::chesscom::clean_username(&name);
                        let p = crate::services::api::profile(site, &clean).await;
                        let shown = p
                            .and_then(|p| {
                                p.url
                                    .and_then(|u| {
                                        u.trim_end_matches('/').rsplit('/').next().map(String::from)
                                    })
                                    .or(Some(p.username))
                            })
                            .filter(|n| n.eq_ignore_ascii_case(&clean))
                            .unwrap_or(clean);
                        busy.set(false);
                        input.set(String::new());
                        crate::services::scan::set_link(sc, site, &shown);
                    }
                    Err(e) => {
                        busy.set(false);
                        err.set(Some(e.msg));
                    }
                }
            });
        };
        let slug = if site == Site::Lichess {
            "lichess"
        } else {
            "chesscom"
        };
        view! {
            <div class="acct-link" data-site=slug>
                <span class="acct-link-site">{site.name()}</span>
                {move || match crate::services::scan::account(&sc.linked.get(), site) {
                    Some(name) => {
                        let games = crate::app::Route::Games { site, user: name.clone(), month: None }.to_hash();
                        let status = move || {
                            sc.found.track();
                            let p = sc.progress.get();
                            if p.site == Some(site) && p.update {
                                "Checking for new games\u{2026}".to_string()
                            } else if p.site == Some(site) && p.total > 0 {
                                format!("Scanning games\u{2026} {} of {} months", p.done, p.total)
                            } else {
                                let n = crate::services::scan::scanned_for(site);
                                let n = plural(n, "game scanned", "games scanned");
                                match crate::services::scan::checked_at(site) {
                                    Some(at) => format!("{n} \u{b7} checked {}", clock(at)),
                                    None => n,
                                }
                            }
                        };
                        view! {
                            <a class="acct-link-name" href=games>{name}</a>
                            <span class="muted small acct-link-status">{status}</span>
                            <button class="btn sm ghost" on:click=move |_| crate::services::scan::set_link(sc, site, "")>"Unlink"</button>
                        }.into_any()
                    }
                    None => view! {
                        <form class="acct-link-form" on:submit=move |ev| { ev.prevent_default(); link(); }>
                            <input type="text" autocapitalize="none" spellcheck="false" maxlength="40"
                                placeholder="Username" aria-label=format!("{} username", site.name())
                                prop:value=move || input.get() on:input=move |ev| input.set(event_target_value(&ev))/>
                            <button type="submit" class="btn sm" disabled=move || busy.get() || input.get().trim().is_empty()>
                                {move || if busy.get() { "Checking\u{2026}" } else { "Link" }}
                            </button>
                        </form>
                        <p class="err small" role="alert">{move || err.get()}</p>
                    }.into_any(),
                }}
            </div>
        }
    };
    let any = move || !sc.linked.get().accounts().is_empty();
    let scanning = move || sc.progress.get().total > 0;
    view! {
        <div class="acct-links">
            {row(Site::ChessCom)}
            {row(Site::Lichess)}
            <p class="err small">{move || sc.progress.get().error.map(|e| format!("Scan stopped: {e}"))}</p>
            {move || any().then(|| view! {
                <p class="muted small acct-links-note">
                    "Openings are read from every game you\u{2019}ve played with the opening book. Review a game for its accuracy too. "
                    <button class="link-btn" disabled=scanning
                        on:click=move |_| crate::services::scan::run(sc, true)>"Check for new games"</button>
                </p>
            })}
        </div>
    }
}

/// A time as the player's clock shows it: "at 14:05" today, else "yesterday" or "3 days ago".
fn clock(ms: f64) -> String {
    let then = js_sys::Date::new(&ms.into());
    let day = |d: &js_sys::Date| (d.get_full_year(), d.get_month(), d.get_date());
    if day(&then) == day(&js_sys::Date::new_0()) {
        return format!("at {:02}:{:02}", then.get_hours(), then.get_minutes());
    }
    let days = ((js_sys::Date::now() - ms) / 86_400_000.0).floor();
    if days < 1.0 {
        "yesterday".into()
    } else {
        plural(days as usize, "day ago", "days ago")
    }
}

/// Light, dark or the system's choice; kept per device.
pub(super) fn appearance() -> impl IntoView {
    let theme = RwSignal::new(util::theme());
    let opt = move |value: &'static str, label: &'static str| {
        view! {
            <button type="button" class="site-opt" class:active=move || theme.get() == value
                aria-pressed=move || (theme.get() == value).to_string()
                on:click=move |_| { util::set_theme(value, true); theme.set(value.to_string()); }>{label}</button>
        }
    };
    let pieces = expect_context::<crate::ui::board::Pieces>().0;
    let sets = crate::ui::board::PIECE_SETS
        .iter()
        .map(|&(key, label, _)| {
            view! {
                <button type="button" class="piece-opt" class:active=move || pieces.get() == key
                    aria-pressed=move || (pieces.get() == key).to_string()
                    on:click=move |_| { util::store_set("pieces", key); pieces.set(key); }>
                    // Drawn from the set's own sprite so each option shows its pieces.
                    <span class="piece-opt-img" inner_html=piece_sample(key)></span>
                    <span>{label}</span>
                </button>
            }
        })
        .collect_view();
    view! {
        <div class="acct-appearance">
            <span class="acct-fav-label">"Appearance"</span>
            <div class="site-pick" role="group" aria-label="Appearance">
                {opt("", "Auto")}{opt("light", "Light")}{opt("dark", "Dark")}
            </div>
        </div>
        <div class="acct-appearance acct-pieces">
            <span class="acct-fav-label">"Pieces"</span>
            <div class="piece-pick" role="group" aria-label="Piece set">{sets}</div>
        </div>
    }
}

/// A white and a black knight from one piece set, as a standalone picture (an image, so its
/// ids and styles can't clash with the set in use).
fn piece_sample(key: &str) -> String {
    let sprite = crate::ui::board::sprite(key);
    let pick = |id: &str| {
        let start = sprite.find(&format!(r#"id="{id}""#)).unwrap_or(0);
        let open = sprite[..start].rfind('<').unwrap_or(0);
        let tag = &sprite[open..start];
        let close = if tag.starts_with("<svg") {
            "</svg>"
        } else {
            "</g>"
        };
        // Nested elements of the same kind: find the matching close by counting.
        let name = if close == "</svg>" { "<svg" } else { "<g" };
        let (mut depth, mut i) = (0i32, open);
        while i < sprite.len() {
            if sprite[i..].starts_with(name) {
                depth += 1;
                i += name.len();
            } else if sprite[i..].starts_with(close) {
                depth -= 1;
                i += close.len();
                if depth == 0 {
                    break;
                }
            } else {
                i += sprite[i..].chars().next().map_or(1, char::len_utf8);
            }
        }
        sprite[open..i].to_string()
    };
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 80 40"><g>{}</g><g transform="translate(40 0)">{}</g></svg>"#,
        pick("wn"),
        pick("bn")
    );
    let data: String = js_sys::encode_uri_component(&svg).into();
    format!(r#"<img alt="" src="data:image/svg+xml,{data}">"#)
}

pub(super) fn course_rows() -> impl IntoView {
    let mem = crate::pages::learn::all_memory();
    review_core::course::courses()
        .iter()
        .enumerate()
        .map(|(ci, c)| {
            let total = c.chapters.len();
            let done = (0..total)
                .filter(|&i| {
                    let k = crate::pages::learn::chapter_key(c, i);
                    mem.iter().any(|(mk, m)| *mk == k && m.level >= 1)
                })
                .count();
            view! {
                <a class="acct-course" href=crate::app::Route::Course(ci).to_hash()>
                    <span class="acct-course-name">{c.name.clone()}</span>
                    <span class="op-bar"><span style=format!("width:{}%", done * 100 / total.max(1))></span></span>
                    <span class="muted small">{format!("{done}/{total}")}</span>
                </a>
            }
        })
        .collect_view()
}
