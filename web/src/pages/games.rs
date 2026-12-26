use crate::app::{go, ErrorBox, Route, Site};
use crate::pages::home;
use crate::services::api;
use crate::services::engine;
use crate::ui::icons::Ico;
use crate::util::{self, game_id};
use leptos::prelude::*;
use leptos::task::spawn_local;
use review_core::chesscom::{clean_username, record, GameSummary, Month, Outcome, Profile};
use std::sync::Arc;

type GamesState = Option<Result<Arc<Vec<GameSummary>>, api::ApiError>>;

/// Rows rendered at a time; big months (500+ games) stay snappy.
const PAGE: usize = 40;

/// Time-control filter: label and the `time_class` it keeps (None = all).
type Filter = (&'static str, Option<&'static str>);
const FILTERS: [Filter; 6] = [
    ("All", None),
    ("Bullet", Some("bullet")),
    ("Blitz", Some("blitz")),
    ("Rapid", Some("rapid")),
    ("Classical", Some("classical")),
    ("Daily", Some("daily")),
];

/// The filters a site has games for (chess.com has no classical).
fn filters(site: Site) -> impl Iterator<Item = Filter> {
    FILTERS
        .into_iter()
        .filter(move |f| site == Site::Lichess || f.0 != "Classical")
}

/// `<select>` value for a month; parsed back in `on_month`.
fn month_key(m: &Month) -> String {
    format!("{}-{}", m.year, m.month)
}

fn keeps(f: Filter, g: &GameSummary) -> bool {
    f.1.is_none_or(|tc| g.game.time_class == tc)
}

/// The other site, to look a player up there instead.
fn other_site(site: Site) -> Site {
    if site == Site::Lichess {
        Site::ChessCom
    } else {
        Site::Lichess
    }
}

/// A button that searches for the same name on the other site.
fn look_on_other(site: Site, user: String) -> impl IntoView {
    let other = other_site(site);
    let look = move |_| {
        other.remember();
        home::searched(other, &user);
        go(Route::Games {
            site: other,
            user: user.clone(),
            month: None,
        });
    };
    view! { <button class="btn" on:click=look>{format!("Look on {}", other.name())}</button> }
}

/// A game's day in the list: "5 Nov", with the year when it isn't this year.
fn short_date(unix: i64) -> String {
    if unix <= 0 {
        return String::new();
    }
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(unix as f64 * 1000.0));
    let month = review_core::chesscom::MONTH_ABBR[d.get_month() as usize % 12];
    let year = d.get_full_year();
    if year == js_sys::Date::new_0().get_full_year() {
        format!("{} {month}", d.get_date())
    } else {
        format!("{} {month} {year}", d.get_date())
    }
}

#[component]
pub fn Games(site: Site, user: String, month: Option<(u32, u32)>) -> impl IntoView {
    let user = clean_username(&user);
    let months = RwSignal::new(None::<Result<Vec<Month>, api::ApiError>>);
    let games = RwSignal::new(None::<Result<Arc<Vec<GameSummary>>, api::ApiError>>);
    let profile = RwSignal::new(None::<Profile>);
    // Coming Back from a review: the filter and list length as they were left. Another
    // month of the same player keeps the filter too (for this browser tab).
    let filter_key = format!("g_tc_{}_{}", site.name(), user.to_lowercase());
    let filter = RwSignal::new(
        util::history_get("g_filter")
            .or_else(|| util::session_get(&filter_key))
            .and_then(|f| filters(site).find(|x| x.0 == f))
            .unwrap_or(FILTERS[0]),
    );
    Effect::new(move |prev: Option<()>| {
        let f = filter.get();
        if prev.is_some() {
            util::session_set(&filter_key, f.0);
        }
    });
    let selected = RwSignal::new(None::<Month>);
    let retry = RwSignal::new(0u32);

    // Nothing to look up (a name of only spaces or symbols): archives() says so, without
    // a request.
    let has_user = !user.is_empty();
    {
        let user = user.clone();
        Effect::new(move |_| {
            retry.track();
            let user = user.clone();
            let _ = months.try_set(None);
            let _ = games.try_set(None);
            if month.is_none() && has_user {
                api::prefetch_newest(site, &user);
            }
            spawn_local(async move {
                let ms = api::archives(site, &user).await;
                // Recent: only players the site knows, spelt their way.
                match (&ms, profile.try_get_untracked().flatten()) {
                    (Ok(_), Some(p)) if p.closed() => home::forget_player(site, &user),
                    (Ok(_), p) => {
                        home::player_found(site, &user);
                        // The profile may have come first: its spelling wins either way.
                        if let Some(p) = p {
                            home::player_named(site, &p.username);
                        }
                    }
                    (Err(e), _) if !e.retry => home::forget_player(site, &user),
                    (Err(_), _) => {}
                }
                if let Ok(list) = &ms {
                    let requested = month.and_then(|(y, m)| {
                        list.iter().find(|x| x.year == y && x.month == m).cloned()
                    });
                    let pick = requested.clone().or_else(|| list.first().cloned());
                    // A month that isn't in the archive: point the URL at the month actually shown.
                    if let (Some((_, _)), None, Some(p)) = (month, &requested, &pick) {
                        // Not once another page has opened meanwhile.
                        if selected.try_get_untracked().is_none() {
                            return;
                        }
                        util::replace_hash(
                            &Route::Games {
                                site,
                                user: user.clone(),
                                month: Some((p.year, p.month)),
                            }
                            .to_hash(),
                        );
                        return;
                    }
                    let _ = selected.try_set(pick.clone());
                    let _ = months.try_set(Some(ms.clone()));
                    // chess.com can list the current month and then 404 it (read as no games):
                    // the newest month falls back to the last month with games, up to a year back.
                    // A month picked further down the list is shown as it is. (Lichess's first entry
                    // is the latest games: if that's empty, so is the rest.)
                    let newest = list.first() == pick.as_ref();
                    let tries = if site == Site::Lichess || (requested.is_some() && !newest) {
                        1
                    } else {
                        12
                    };
                    let mut shown = None;
                    for m in list
                        .iter()
                        .skip_while(|m| Some(*m) != pick.as_ref())
                        .take(tries)
                    {
                        let g = api::games(site, m, &user).await;
                        let found = !matches!(&g, Ok(v) if v.is_empty());
                        shown = Some((m.clone(), g));
                        if found {
                            break;
                        }
                    }
                    if let Some((m, g)) = shown {
                        let _ = selected.try_set(Some(m));
                        let _ = games.try_set(Some(g));
                    }
                } else {
                    let _ = months.try_set(Some(ms));
                }
            });
        });
    }
    // New games join the newest month's list by themselves while the page is open.
    let checked = RwSignal::new(Checked::Idle);
    let check = watch_new_games(site, user.clone(), month, months, selected, games, checked);
    if has_user {
        let user = user.clone();
        spawn_local(async move {
            let p = api::profile(site, &user).await;
            match &p {
                Some(p) if p.closed() => home::forget_player(site, &user),
                Some(p) => home::player_named(site, &p.username),
                None => {}
            }
            let shown = p.as_ref().map(|p| p.username.clone());
            // Still on this page: the tab title takes the player's own spelling.
            if profile.try_set(p).is_none() {
                if let (Some(name), Some(d)) = (shown, util::window().document()) {
                    d.set_title(&format!("{name}'s games \u{b7} Hindsight"));
                }
            }
        });
        // Get the engine and opening book ready while the user picks a game.
        engine::sf_warmup();
        spawn_local(async {
            if crate::services::assets::opening_book().await.is_ok() {
                // Build it now rather than when a review opens.
                review_core::book::Book::get();
            }
        });
    }

    let user_hdr = user.clone();
    let user_sel = user.clone();
    let user_list = user.clone();
    let user_other = user.clone();

    let on_month = move |ev: leptos::ev::Event| {
        let v = event_target_value(&ev);
        if let Some((y, m)) = v
            .split_once('-')
            .and_then(|(y, m)| Some((y.parse().ok()?, m.parse().ok()?)))
        {
            go(Route::Games {
                site,
                user: user_sel.clone(),
                month: Some((y, m)),
            });
        }
    };

    view! {
        <section class="games-page">
            <div class="profile-row">
                <button class="btn ghost" on:click=move |_| crate::app::back_to(Route::Home)><Ico name="back"/>"Back"</button>
                // No such player: no profile to show.
                <div class="profile" style=move || months.with(|m| matches!(m, Some(Err(e)) if !e.retry)).then_some("display:none")>
                    {move || match profile.get().and_then(|p| p.avatar) {
                        Some(src) => view! { <img class="avatar" src=src alt="" referrerpolicy="no-referrer"/> }.into_any(),
                        None => view! { <div class="avatar ph">{user_hdr.chars().next().unwrap_or('?').to_ascii_uppercase().to_string()}</div> }.into_any(),
                    }}
                    <div>
                        <h1 class="p-name">
                            {move || profile.get().and_then(|p| p.title).map(|t| view! { <span class="title-tag">{t}</span> })}
                            {move || profile.get().map(|p| p.username).filter(|u| !u.is_empty()).unwrap_or_else(|| user.clone())}
                        </h1>
                        <div class="muted small">{move || {
                            let closed = profile.with(|p| p.as_ref().is_some_and(|p| p.closed()));
                            format!("{} games{}", site.name(), if closed { " \u{b7} account closed" } else { "" })
                        }}</div>
                    </div>
                </div>
            </div>

            {move || match months.get() {
                None => view! { <SkeletonList/> }.into_any(),
                // No such player here: they may play on the other site.
                Some(Err(e)) if !e.retry && has_user => {
                    view! {
                        <div class="empty">
                            <div class="empty-ico" inner_html=crate::ui::icons::piece("bk")></div>
                            <p role="alert">{e.msg}</p>
                            <p class="empty-tip">{format!("Check the spelling, or look on {} if they play there.", other_site(site).name())}</p>
                            <div class="row center">
                                {look_on_other(site, user_other.clone())}
                                <button class="btn primary" on:click=move |_| crate::app::back_to(Route::Home)>"Search again"</button>
                            </div>
                        </div>
                    }.into_any()
                }
                Some(Err(e)) => view! { <ErrorBox err=e retry=retry icon="bk" back=("Search again", Route::Home)/> }.into_any(),
                Some(Ok(ms)) if ms.is_empty() => {
                    let shown = profile.get().map(|p| p.username).filter(|u| !u.is_empty()).unwrap_or_else(|| user_other.clone());
                    view! {
                        <div class="empty"><div class="empty-ico" inner_html=crate::ui::icons::piece("wp")></div>
                        <p>{format!("{shown} hasn\u{2019}t finished any games on {} yet.", site.name())}</p>
                        <div class="row center">
                            {look_on_other(site, user_other.clone())}
                            <button class="btn primary" on:click=move |_| crate::app::back_to(Route::Home)>"Search again"</button>
                        </div></div>
                    }.into_any()
                }
                Some(Ok(ms)) => {
                    let on_month = on_month.clone();
                    let user_list = user_list.clone();
                    view! {
                        <div class="toolbar">
                            <select class="select" on:change=on_month aria-label="Month">
                                {ms.iter().map(|m| {
                                    let v = month_key(m);
                                    // Follows the list: an empty newest month falls back to the one before.
                                    let key = v.clone();
                                    let is_sel = move || selected.with(|s| s.as_ref().is_some_and(|m| month_key(m) == key));
                                    view! { <option value=v selected=is_sel>{m.label()}</option> }
                                }).collect_view()}
                            </select>
                            <div class="chips">
                                {filters(site).map(|f| {
                                    // Time controls with no games this month are left out (once the month is in).
                                    let has_games = move || f.1.is_none() || filter.get() == f || games.with(|g| match g {
                                        Some(Ok(list)) => list.iter().any(|g| keeps(f, g)),
                                        _ => true,
                                    });
                                    view! {
                                        <button class="chip" class:active=move || filter.get() == f aria-pressed=move || (filter.get() == f).to_string()
                                            hidden=move || !has_games() on:click=move |_| filter.set(f)>{f.0}</button>
                                    }
                                }).collect_view()}
                            </div>
                            // An older month never changes: nothing to look for.
                            {move || follows(month, months, selected).then(|| view! {
                                <button class="btn ghost sm g-check" on:click=move |_| check(true)>
                                    <Ico name="restart"/><span aria-live="polite">{move || checked.get().label(site)}</span>
                                </button>
                            })}
                        </div>
                        <GameList site=site games=games retry=retry filter=filter user=user_list selected=selected/>
                    }.into_any()
                }
            }}
        </section>
    }
}

#[component]
fn SkeletonList() -> impl IntoView {
    view! { <div class="list">{(0..6).map(|_| view! { <div class="game skeleton"></div> }).collect_view()}</div> }
}

#[component]
fn GameList(
    site: Site,
    games: RwSignal<GamesState>,
    retry: RwSignal<u32>,
    filter: RwSignal<Filter>,
    user: String,
    selected: RwSignal<Option<Month>>,
) -> impl IntoView {
    let visible = RwSignal::new(
        util::history_get("g_rows")
            .and_then(|v| v.parse().ok())
            .unwrap_or(PAGE),
    );
    Effect::new(move |_| {
        util::history_set("g_filter", filter.get().0);
        util::history_set("g_rows", &visible.get().to_string());
    });
    // A new filter starts at the first page. (A new month is a new page altogether.)
    Effect::new(move |prev: Option<()>| {
        filter.track();
        // Only when it changed: a set re-runs everything that reads it, even with the same value.
        if prev.is_some() && visible.get_untracked() != PAGE {
            visible.set(PAGE);
        }
    });
    // Rebuilt when the month or filter changes; "Show more" only appends a page of rows.
    move || {
        let f = filter.get();
        let count = games.with(|g| match g {
            None => None,
            Some(Err(e)) => Some(Err(e.clone())),
            Some(Ok(list)) => Some(Ok(list.iter().filter(|g| keeps(f, g)).count())),
        });
        match count {
            None => view! { <SkeletonList/> }.into_any(),
            Some(Err(e)) => view! { <ErrorBox err=e retry=retry/> }.into_any(),
            Some(Ok(0)) => {
                let when = match selected.get_untracked() {
                    Some(m) if m.year != 0 => format!(" in {}", m.label()),
                    _ => String::new(),
                };
                let any = games.with_untracked(|g| matches!(g, Some(Ok(l)) if !l.is_empty()));
                let msg = match f.1 {
                    Some(_) if any => format!("No {} games{when}.", f.0.to_lowercase()),
                    _ if when.is_empty() => format!("No games on {} yet.", site.name()),
                    _ => format!("No games{when}. Pick another month above."),
                };
                view! {
                    <div class="empty"><div class="empty-ico" inner_html=crate::ui::icons::piece("wn")></div><p>{msg}</p>
                    {(f.1.is_some() && any).then(|| view! {
                        <button class="btn primary" on:click=move |_| filter.set(FILTERS[0])>"Show all games"</button>
                    })}
                    </div>
                }.into_any()
            }
            Some(Ok(count)) => {
                let Some(month) = selected.get_untracked() else {
                    return ().into_any();
                };
                let (won, drew, lost) = games.with_untracked(|g| match g {
                    Some(Ok(list)) => record(list.iter().filter(|g| keeps(f, g))),
                    _ => (0, 0, 0),
                });
                let user = user.clone();
                // Clone only the rows of one page.
                let page_rows = move |p: usize| {
                    games.with_untracked(|g| match g {
                        Some(Ok(list)) => list
                            .iter()
                            .filter(|g| keeps(f, g))
                            .skip(p * PAGE)
                            .take(PAGE)
                            .map(|g| game_row(site, g, &user, &month))
                            .collect_view(),
                        _ => Vec::new(),
                    })
                };
                let pages = move || 0..visible.get().min(count).div_ceil(PAGE);
                let more = move || count.saturating_sub(visible.get());
                view! {
                <div class="g-record">
                    <span class="g-record-n"><b>{count}</b>{if count == 1 { " game" } else { " games" }}</span>
                    <span class="acct-wdl" aria-hidden="true">
                        <span class="w" style=format!("flex:{won}")></span><span class="d" style=format!("flex:{drew}")></span><span class="l" style=format!("flex:{lost}")></span>
                    </span>
                    <span class="muted small">{format!("{won} won \u{b7} {drew} drawn \u{b7} {lost} lost")}</span>
                    // Someone who has never opened a review: say what to do here.
                    {util::store_get("last_review").is_none().then(|| view! { <span class="muted small g-tip">"Pick a game to review it."</span> })}
                </div>
                <div class="list">
                    <For each=pages key=|p| *p children=page_rows/>
                </div>
                {move || (more() > 0).then(|| view! {
                    <button class="btn more" on:click=move |_| visible.update(|v| *v += PAGE)>{format!("Show {} more", more().min(PAGE))}</button>
                })}
            }.into_any()
            }
        }
    }
}

fn game_row(site: Site, g: &GameSummary, user: &str, month: &Month) -> impl IntoView {
    let (cls, label) = match g.outcome {
        Outcome::Win => ("win", "Won"),
        Outcome::Loss => ("loss", "Lost"),
        Outcome::Draw => ("draw", "Drew"),
        Outcome::Aborted => ("draw", "Aborted"),
    };
    let route = Route::Review {
        site,
        user: user.to_string(),
        year: month.year,
        month: month.month,
        id: game_id(&g.game.url),
    };
    let reviewable = g.reviewable;
    // A disabled button never fires, so unreviewable rows need no check here.
    let click = move |_| go(route.clone());
    let (them, me) = if g.user_is_white {
        (&g.game.black, &g.game.white)
    } else {
        (&g.game.white, &g.game.black)
    };
    // The dot is the opponent's colour, as it sits by their name.
    let theirs = if g.user_is_white { "black" } else { "white" };
    let under = if reviewable {
        g.opening.clone()
    } else {
        Some(g.unsupported_reason().to_string())
    };
    // The computer and anonymous players have no rating.
    let rating = |r: u32| (r > 0).then(|| r.to_string());
    view! {
        <button class="game" on:click=click disabled=!reviewable>
            <span class=format!("g-res {cls}")><b>{label}</b><span class="g-how">{g.ending()}</span></span>
            <span class="g-main">
                <span class="g-pl">
                    <span class=format!("sq {theirs}") title=format!("They played {theirs}")><span class="visually-hidden">{format!("against, playing {theirs}: ")}</span></span>
                    <b class="g-name">{them.username.clone()}</b>
                    {rating(them.rating).map(|r| view! { <span class="rt">{r}</span> })}
                </span>
                <span class="g-open">{under}</span>
            </span>
            <span class="g-tc"><span class="g-tc-ico" inner_html=crate::ui::icons::time_icon(&g.game.time_class)></span><span class="g-tc-txt">{g.time_label()}</span></span>
            <span class="g-mine">{rating(me.rating).map(|r| view! { <span class="g-unit">"you "</span>{r} })}</span>
            <span class="g-moves">{g.moves}<span class="g-unit">" moves"</span></span>
            <span class="g-date">{short_date(g.game.end_time)}</span>
        </button>
    }
}

/// What the button that looks for new games says.
#[derive(Clone, Copy, PartialEq)]
enum Checked {
    Idle,
    /// Asked for with the button (the page's own checks stay quiet).
    Checking,
    Nothing,
    New(usize),
    Failed,
}

impl Checked {
    fn label(self, site: Site) -> String {
        match self {
            Checked::Idle => "Check for new games".into(),
            Checked::Checking => "Checking\u{2026}".into(),
            Checked::Nothing => format!("Nothing new on {} yet", site.name()),
            Checked::New(1) => "1 new game".into(),
            Checked::New(n) => format!("{n} new games"),
            Checked::Failed => "Couldn\u{2019}t check. Try again".into(),
        }
    }
}

/// Whether the page shows the player's newest games (not an older month picked from the list).
fn follows(
    month: Option<(u32, u32)>,
    months: RwSignal<Option<Result<Vec<Month>, api::ApiError>>>,
    selected: RwSignal<Option<Month>>,
) -> bool {
    let Some(sel) = selected.get() else {
        return false;
    };
    month.is_none()
        || months.with(|l| matches!(l, Some(Ok(l)) if l.first().is_some_and(|m| *m == sel)))
}

/// Looks for new games while the page is open: every few seconds, at once when it is looked
/// at again, and when the returned function is called (`true`: from the button, so the
/// answer is shown). One request at a time, none while the page is hidden.
fn watch_new_games(
    site: Site,
    user: String,
    month: Option<(u32, u32)>,
    months: RwSignal<Option<Result<Vec<Month>, api::ApiError>>>,
    selected: RwSignal<Option<Month>>,
    games: RwSignal<GamesState>,
    checked: RwSignal<Checked>,
) -> impl Fn(bool) + Copy + Send + Sync + 'static {
    /// How often to look at each site, a long list (a bigger answer), and after an error.
    const LICHESS_MS: f64 = 10_000.0;
    const CHESS_COM_MS: f64 = 20_000.0;
    const LONG_MS: f64 = 60_000.0;
    const LONG_LIST: usize = 400;
    /// Coming back can fire several events at once.
    const APART_MS: f64 = 2_000.0;

    let user = StoredValue::new(user);
    let busy = StoredValue::new(false);
    // The last check (the page's own loading counts as one).
    let last = StoredValue::new(js_sys::Date::now());
    let wait = StoredValue::new(CHESS_COM_MS);

    let check = move |asked: bool| {
        // Gone, still loading, or already looking.
        let Some(user) = user.try_get_value() else {
            return;
        };
        if asked {
            let _ = checked.try_set(Checked::Checking);
        }
        if busy.try_get_value() != Some(false) {
            return;
        }
        let Some(Some(Ok(list))) = months.try_get_untracked() else {
            let _ = checked.try_set(Checked::Idle);
            return;
        };
        let known = match games.try_get_untracked() {
            Some(Some(Ok(g))) => g,
            Some(Some(Err(_))) => Arc::new(vec![]),
            _ => {
                let _ = checked.try_set(Checked::Idle);
                return;
            }
        };
        busy.set_value(true);
        last.set_value(js_sys::Date::now());
        spawn_local(async move {
            let found = async {
                // The first game of a month starts a new list on chess.com.
                let now = js_sys::Date::new_0();
                let current = (now.get_utc_full_year(), now.get_utc_month() + 1);
                let mut newest = list.first().cloned();
                let mut new_list = None;
                if site == Site::ChessCom
                    && month.is_none()
                    && newest.as_ref().is_none_or(|m| (m.year, m.month) != current)
                {
                    let fresh = api::archives_within(site, &user, 0.0).await?;
                    if fresh.first() != newest.as_ref() {
                        newest = fresh.first().cloned();
                        new_list = Some(fresh);
                    }
                }
                let Some(m) = newest.filter(|m| month.is_none_or(|ym| ym == (m.year, m.month)))
                else {
                    return Ok(None);
                };
                let now = api::new_games(site, &m, &user, &known).await?;
                Ok::<_, api::ApiError>(now.map(|g| (m, new_list, g)))
            }
            .await;
            let _ = busy.try_set_value(false);
            let _ = last.try_set_value(js_sys::Date::now());
            let every = match (&found, site) {
                (Err(_), _) => LONG_MS,
                (_, Site::Lichess) => LICHESS_MS,
                _ if known.len() > LONG_LIST => LONG_MS,
                _ => CHESS_COM_MS,
            };
            let _ = wait.try_set_value(every);
            let asked = checked.try_get_untracked() == Some(Checked::Checking);
            let say = match found {
                Err(_) if asked => Checked::Failed,
                Ok(Some((m, new_list, now)))
                    if !now.is_empty() && last_end(&now) != last_end(&known) =>
                {
                    let new = now
                        .iter()
                        .filter(|n| !known.iter().any(|g| g.game.url == n.game.url))
                        .count();
                    // A new month would replace the list being read further down: only say so
                    // (and look again), until the top of the page is back in view.
                    let reading = util::window().scroll_y().unwrap_or(0.0) > 200.0;
                    if reading && selected.try_get_untracked().flatten().as_ref() != Some(&m) {
                        let _ = checked.try_set(Checked::New(new));
                        return;
                    }
                    // The month first: the list reads it when the games change.
                    if selected.try_get_untracked().flatten().as_ref() != Some(&m) {
                        let _ = selected.try_set(Some(m));
                    }
                    let _ = games.try_set(Some(Ok(now)));
                    if let Some(l) = new_list {
                        let _ = months.try_set(Some(Ok(l)));
                    }
                    if new == 0 {
                        Checked::Idle
                    } else {
                        Checked::New(new)
                    }
                }
                _ if asked => Checked::Nothing,
                _ => return,
            };
            let _ = checked.try_set(say);
            set_timeout(
                move || {
                    if checked.try_get_untracked() == Some(say) {
                        let _ = checked.try_set(Checked::Idle);
                    }
                },
                std::time::Duration::from_secs(6),
            );
        });
    };

    let visible = || util::window().document().is_some_and(|d| !d.hidden());
    let after = move |ms: f64| {
        last.try_get_value()
            .is_some_and(|t| js_sys::Date::now() - t >= ms)
    };
    let timer = set_interval_with_handle(
        move || {
            if visible() && after(wait.try_get_value().unwrap_or(LONG_MS)) {
                check(false);
            }
        },
        std::time::Duration::from_secs(2),
    )
    .ok();
    let look = move || {
        if visible() && after(APART_MS) {
            check(false);
        }
    };
    let shown = window_event_listener(leptos::ev::visibilitychange, move |_| look());
    // Beside another window the page is never hidden, but it does get the focus back.
    let focus = window_event_listener(leptos::ev::focus, move |_| look());
    let online = window_event_listener(leptos::ev::online, move |_| look());
    on_cleanup(move || {
        shown.remove();
        focus.remove();
        online.remove();
        if let Some(t) = timer {
            t.clear();
        }
    });
    // Opened from a copy kept in memory (coming back from a review): look right after.
    set_timeout(look, std::time::Duration::from_millis(2_500));
    check
}

/// How many games a list has and when its latest one ended: different once a new one is in.
fn last_end(games: &[GameSummary]) -> (usize, i64) {
    let last = games.iter().map(|g| g.game.end_time).max();
    (games.len(), last.unwrap_or(0))
}
