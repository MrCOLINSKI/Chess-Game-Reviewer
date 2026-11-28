use crate::api;
use crate::engine;
use crate::app::{go, Route};
use crate::util::{self, format_date, game_id};
use leptos::prelude::*;
use leptos::task::spawn_local;
use review_core::chesscom::{clean_username, GameSummary, Month, Outcome, Profile};

/// Rows rendered at a time; big months (500+ games) stay snappy.
const PAGE: usize = 40;

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Bullet,
    Blitz,
    Rapid,
    Daily,
}

impl Filter {
    fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Bullet => "Bullet",
            Filter::Blitz => "Blitz",
            Filter::Rapid => "Rapid",
            Filter::Daily => "Daily",
        }
    }
    fn matches(self, tc: &str) -> bool {
        match self {
            Filter::All => true,
            Filter::Bullet => tc == "bullet",
            Filter::Blitz => tc == "blitz",
            Filter::Rapid => tc == "rapid",
            Filter::Daily => tc == "daily",
        }
    }
}

#[component]
pub fn Games(user: String, month: Option<(u32, u32)>) -> impl IntoView {
    let user = clean_username(&user);
    let months = RwSignal::new(None::<Result<Vec<Month>, String>>);
    let games = RwSignal::new(None::<Result<Vec<GameSummary>, String>>);
    let profile = RwSignal::new(None::<Profile>);
    let filter = RwSignal::new(Filter::All);
    let selected = RwSignal::new(None::<Month>);
    let retry = RwSignal::new(0u32);

    {
        let user = user.clone();
        Effect::new(move |_| {
            retry.track();
            let user = user.clone();
            let _ = months.try_set(None);
            let _ = games.try_set(None);
            spawn_local(async move {
                let ms = api::archives(&user).await;
                if let Ok(list) = &ms {
                    if !list.is_empty() {
                        util::push_recent_user(&user);
                    }
                    let pick = month
                        .and_then(|(y, m)| list.iter().find(|x| x.year == y && x.month == m).cloned())
                        .or_else(|| list.first().cloned());
                    let _ = selected.try_set(pick.clone());
                    let _ = months.try_set(Some(ms.clone()));
                    if let Some(p) = pick {
                        let g = api::games(&p, &user).await;
                        let _ = games.try_set(Some(g));
                    }
                } else {
                    let _ = months.try_set(Some(ms));
                }
            });
        });
    }
    {
        let user = user.clone();
        spawn_local(async move {
            let p = api::profile(&user).await;
            let _ = profile.try_set(p);
        });
    }

    // Get the engine and opening book ready while the user picks a game.
    engine::sf_warmup();
    leptos::task::spawn_local(async {
        let _ = review_core::book::Book::get();
    });

    let user_hdr = user.clone();
    let user_sel = user.clone();
    let user_list = user.clone();

    let on_month = move |ev: leptos::ev::Event| {
        let v = event_target_value(&ev);
        if let Some((y, m)) = v.split_once('-').and_then(|(y, m)| Some((y.parse().ok()?, m.parse().ok()?))) {
            go(Route::Games { user: user_sel.clone(), month: Some((y, m)) });
        }
    };

    view! {
        <section class="games-page">
            <div class="profile-row">
                <button class="btn ghost" on:click=move |_| go(Route::Home)>"← Back"</button>
                <div class="profile">
                    {move || match profile.get().and_then(|p| p.avatar) {
                        Some(src) => view! { <img class="avatar" src=src alt="" referrerpolicy="no-referrer"/> }.into_any(),
                        None => view! { <div class="avatar ph">{user_hdr.chars().next().unwrap_or('?').to_ascii_uppercase().to_string()}</div> }.into_any(),
                    }}
                    <div>
                        <div class="p-name">
                            {move || profile.get().and_then(|p| p.title).map(|t| view! { <span class="title-tag">{t}</span> })}
                            {move || profile.get().map(|p| p.username).filter(|u| !u.is_empty()).unwrap_or_else(|| user.clone())}
                        </div>
                        <div class="muted small">"chess.com games"</div>
                    </div>
                </div>
            </div>

            {move || match months.get() {
                None => view! { <SkeletonList/> }.into_any(),
                Some(Err(e)) => view! {
                    <div class="empty">
                        <div class="empty-ico">"♚"</div>
                        <p>{e}</p>
                        <div class="row center">
                            <button class="btn" on:click=move |_| retry.update(|r| *r += 1)>"Retry"</button>
                            <button class="btn primary" on:click=move |_| go(Route::Home)>"Search again"</button>
                        </div>
                    </div>
                }.into_any(),
                Some(Ok(ms)) if ms.is_empty() => view! {
                    <div class="empty"><div class="empty-ico">"♙"</div><p>"This player hasn’t finished any games yet."</p>
                    <button class="btn primary" on:click=move |_| go(Route::Home)>"Search another player"</button></div>
                }.into_any(),
                Some(Ok(ms)) => {
                    let sel = selected.get().map(|m| format!("{}-{}", m.year, m.month)).unwrap_or_default();
                    let on_month = on_month.clone();
                    let user_list = user_list.clone();
                    view! {
                        <div class="toolbar">
                            <select class="select" on:change=on_month aria-label="Month">
                                {ms.iter().map(|m| {
                                    let v = format!("{}-{}", m.year, m.month);
                                    let is_sel = v == sel;
                                    view! { <option value=v selected=is_sel>{m.label()}</option> }
                                }).collect_view()}
                            </select>
                            <div class="chips">
                                {[Filter::All, Filter::Bullet, Filter::Blitz, Filter::Rapid, Filter::Daily].into_iter().map(|f| view! {
                                    <button class="chip" class:active=move || filter.get() == f on:click=move |_| filter.set(f)>{f.label()}</button>
                                }).collect_view()}
                            </div>
                        </div>
                        <GameList games=games filter=filter user=user_list selected=selected/>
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
    games: RwSignal<Option<Result<Vec<GameSummary>, String>>>,
    filter: RwSignal<Filter>,
    user: String,
    selected: RwSignal<Option<Month>>,
) -> impl IntoView {
    let visible = RwSignal::new(PAGE);
    Effect::new(move |_| {
        filter.track();
        games.track();
        visible.set(PAGE);
    });
    move || match games.get() {
        None => view! { <SkeletonList/> }.into_any(),
        Some(Err(e)) => view! { <div class="empty"><p>{e}</p></div> }.into_any(),
        Some(Ok(list)) => {
            let f = filter.get();
            let shown: Vec<GameSummary> = list.into_iter().filter(|g| f.matches(&g.game.time_class)).collect();
            if shown.is_empty() {
                return view! { <div class="empty"><div class="empty-ico">"♘"</div><p>"No games here. Try another month or filter."</p></div> }.into_any();
            }
            let month = selected.get_untracked();
            let count = shown.len();
            let limit = visible.get();
            let more = count.saturating_sub(limit);
            view! {
                <div class="muted small count">{format!("{count} game{}", if count == 1 { "" } else { "s" })}</div>
                <div class="list">
                    <div class="game-head" aria-hidden="true">
                        <span>"Time"</span><span>"Players"</span><span class="c">"Result"</span><span></span><span class="c">"Moves"</span><span class="r">"Date"</span>
                    </div>
                    {shown.into_iter().take(limit).map(|g| game_row(g, &user, month.clone())).collect_view()}
                </div>
                {(more > 0).then(|| view! {
                    <button class="btn more" on:click=move |_| visible.update(|v| *v += PAGE)>{format!("Show {} more", more.min(PAGE))}</button>
                })}
            }.into_any()
        }
    }
}

fn score(result: &str, other: &str) -> &'static str {
    if result == "win" {
        "1"
    } else if other == "win" {
        "0"
    } else {
        "½"
    }
}

fn game_row(g: GameSummary, user: &str, month: Option<Month>) -> impl IntoView {
    let (cls, sign, label) = match g.outcome {
        Outcome::Win => ("win", "+", "Won"),
        Outcome::Loss => ("loss", "−", "Lost"),
        Outcome::Draw => ("draw", "=", "Draw"),
    };
    let w = g.game.white.clone();
    let b = g.game.black.clone();
    let w_score = score(&w.result, &b.result);
    let b_score = score(&b.result, &w.result);
    let user_white = g.user_is_white;
    let moves = review_core::pgn::move_count(&g.game.pgn);
    let tc_label = g.time_label();
    let tc_icon = crate::icons::time_icon(&g.game.time_class);
    let ending = g.ending();
    let unsupported = {
        let r = g.game.rules.as_str();
        let mut c = r.chars();
        let name = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_else(|| "Variant".into());
        format!("{name} isn\u{2019}t supported")
    };
    let route = month.map(|m| Route::Review { user: user.to_string(), year: m.year, month: m.month, id: game_id(&g.game.url) });
    let reviewable = g.reviewable && route.is_some();
    let click = move |_| {
        if let Some(r) = route.clone() {
            if reviewable {
                go(r);
            }
        }
    };
    let title = if ending.is_empty() { label.to_string() } else { format!("{label} by {ending}") };
    let title2 = title.clone();
    view! {
        <button class="game" class:disabled=!reviewable on:click=click disabled=!reviewable title=title2>
            <span class="g-tc"><span class="g-tc-ico" inner_html=tc_icon></span><span class="g-tc-txt">{tc_label}</span></span>
            <span class="g-players">
                <span class="g-pl" class:me=user_white><span class="sq white"></span><span class="g-name">{w.username.clone()}</span><span class="rt">{format!("({})", w.rating)}</span></span>
                <span class="g-pl" class:me=!user_white><span class="sq black"></span><span class="g-name">{b.username.clone()}</span><span class="rt">{format!("({})", b.rating)}</span></span>
                {(!reviewable).then(|| view! { <span class="g-note">{unsupported.clone()}</span> })}
            </span>
            <span class="g-scores"><span>{w_score}</span><span>{b_score}</span></span>
            <span class=format!("g-res {cls}") title=title>{sign}</span>
            <span class="g-moves">{moves}</span>
            <span class="g-date">{format_date(g.game.end_time)}</span>
        </button>
    }
}
