//! Search to a finished review on fake chess.com data; fails on page errors.
//! Usage: cargo run -p e2e --bin smoke -- [baseUrl]   (SHOT_DIR=dir saves screenshots)
use e2e::Run;

/// The main pages, each with something that shows once it has loaded.
const ROUTES: &[(&str, &str)] = &[
    ("#/", ".hero h1"),
    ("#/u/testuser", ".game:not(.skeleton)"),
    ("#/r/testuser/2024/10/live-1001", ".review .board svg"),
    ("#/puzzles", ".puzzles .board svg"),
    ("#/puzzles/daily", ".board svg"),
    ("#/puzzles/mistakes", "h1"),
    ("#/openings", ".crs-grid"),
    ("#/openings/family/Sicilian%20Defense", ".op-group"),
    ("#/learn/review", "h1, .empty"),
    ("#/play", ".play"),
    ("#/account", ".piece-opt"),
    ("#/privacy", "h1"),
];

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut run = Run::start("http://127.0.0.1:8080/").await?;
    let shots = std::env::var("SHOT_DIR").ok();
    let shot = |name: &str| shots.as_ref().map(|d| format!("{d}/{name}"));
    let p = run.tab(1360, 900).await?;
    p.mock_chesscom();
    p.goto(&run.base).await?;
    // index.html shows the home page's headline while the app downloads: the same words.
    p.wait(".hero h1").await?;
    let same = p
        .eval("(async () => { const d = new DOMParser().parseFromString(await (await fetch('/')).text(), 'text/html'); return ['.hero h1', '.hero .sub'].every(s => d.querySelector('#boot-home ' + s).textContent.trim() === document.querySelector(s).textContent.trim()) && !document.querySelector('#boot-home'); })()")
        .await?;
    run.check(
        same.as_bool() == Some(true),
        "the headline shown while loading matches the page",
    );
    p.fill(".search input", "TestUser").await?;
    p.click(".search button", "").await?;
    p.wait(".game:not(.skeleton)").await?;
    let games = p.count(".game").await;
    run.check(games == 5, format!("5 games listed ({games})"));
    if let Some(f) = shot("games.png") {
        p.screenshot(&f).await?;
    }
    p.click(".game", "Duke_Karl").await?;
    p.wait(".board svg").await?;
    run.check(
        // Once complete, a review with mistakes shows its Retry button in place of the progress.
        p.wait_for(".progress.done, .rh-retry", "", 120).await,
        "review finishes",
    );
    p.press("End").await?;
    let cur = || async {
        p.eval("Number(document.querySelector('.mv.current')?.dataset.ply ?? -1)")
            .await
            .ok()
            .and_then(|v| v.as_i64())
            .unwrap_or(-1)
    };
    let last = cur().await;
    run.check(
        last > 20,
        format!("End jumps to the last move (ply {last})"),
    );
    println!("comment: {}", p.text(".comment").await);
    let acc = p
        .eval("[...document.querySelectorAll('.acc-num')].map(e => e.textContent).join(' / ')")
        .await?;
    println!("accuracy: {acc}");
    let nums: Vec<f64> = acc
        .as_str()
        .unwrap_or_default()
        .split(" / ")
        .filter_map(|x| x.trim().parse().ok())
        .collect();
    run.check(
        nums.len() == 2 && nums.iter().all(|a| (0.0..=100.0).contains(a)),
        format!("both accuracies shown, 0-100 ({acc})"),
    );
    if let Some(f) = shot("review.png") {
        p.screenshot(&f).await?;
    }
    for _ in 0..9 {
        p.press("ArrowLeft").await?;
    }
    if let Some(f) = shot("review-mid.png") {
        p.screenshot(&f).await?;
    }
    println!("mid comment: {}", p.text(".comment").await);
    let mid = cur().await;
    run.check(mid == last - 9, format!("arrow keys step back ({mid})"));
    p.click(".mv[data-ply=\"10\"]", "").await?;
    let picked = cur().await;
    run.check(
        picked == 10,
        format!("clicking a move jumps to it ({picked})"),
    );
    p.press("ArrowRight").await?;
    let next = cur().await;
    run.check(next == 11, format!("ArrowRight steps forward ({next})"));
    let classes = p
        .eval("[...document.querySelectorAll('.mv .mico')].map(e => e.title).join(',')")
        .await?;
    println!("classes: {classes}");
    run.check(
        classes.as_str().is_some_and(|c| c.starts_with("Book")),
        "moves graded, opening moves as Book",
    );
    // Logged once the review is final.
    p.until(10, || async {
        p.local("games_log")
            .await
            .is_some_and(|l| l.contains("Philidor"))
    })
    .await;
    let log = p.local("games_log").await.unwrap_or_default();
    run.check(
        log.contains("|w|1|") && log.contains("Philidor"),
        format!("the player's reviewed game is logged for their openings ({log})"),
    );
    let errors = p.errors();
    run.check(errors.is_empty(), format!("no page errors {errors:?}"));

    // No link opens a new tab: none marked target=_blank, no window.open, and following the
    // site's own links stays in this tab.
    let p = run.tab(1280, 860).await?;
    p.mock_chesscom();
    p.init_script("window.__opened = 0; window.open = () => { window.__opened++; return null; };")
        .await?;
    p.goto(&run.base).await?;
    p.wait(".hero h1").await?;
    let before = run.pages().await;
    let blank = "document.querySelectorAll('a[target=_blank], a[target=\"_blank\"], form[target=_blank]').length";
    for (route, ready) in ROUTES {
        p.hash(route).await?;
        let shown = p.wait_for(ready, "", 30).await;
        let n = p.eval(blank).await?.as_u64().unwrap_or(99);
        run.check(
            shown && n == 0,
            format!("{route}: no links open a new tab ({n})"),
        );
        // Each page names itself first in the tab title (Home is the site's own name).
        let title = p.eval("document.title").await?;
        let title = title.as_str().unwrap_or_default();
        let named = if *route == "#/" {
            title.starts_with("Hindsight")
        } else {
            title.ends_with(" \u{b7} Hindsight") && title.len() > " \u{b7} Hindsight".len()
        };
        run.check(named, format!("{route}: page title ({title})"));
    }
    // An unknown address shows Home, and the address bar says so.
    p.hash("#/no/such/page").await?;
    let fixed = p.until_js(5, "location.hash === '#/'").await;
    run.check(fixed, "an unknown page falls back to Home's address");
    p.hash("#/").await?;
    p.wait(".hero h1").await?;
    for (text, hash) in [
        // The footer's link first, from the short home page (nothing loads while it scrolls).
        ("Privacy", "#/privacy"),
        ("Puzzles", "#/puzzles"),
        ("Openings", "#/openings"),
        ("Review", "#/"),
    ] {
        p.click("a[href^=\"#/\"]", text).await?;
        let want = format!("location.hash === {}", e2e::js_str(hash));
        let moved = p.until_js(5, &want).await;
        let pages = run.pages().await;
        run.check(
            moved && pages == before,
            format!("the {text} link opens in the same tab ({pages} tabs, {before} before)"),
        );
    }
    // Leaving a page the moment it opens: nothing it scheduled (next-frame scrolls,
    // timers) may touch it once it's gone.
    for (route, _) in ROUTES {
        p.eval(&format!(
            "location.hash = {}; setTimeout(() => location.hash = '#/', 0)",
            e2e::js_str(route)
        ))
        .await?;
        p.sleep(150).await;
    }
    p.sleep(500).await;
    let opened = p.eval("window.__opened").await?.as_u64().unwrap_or(0);
    run.check(opened == 0, format!("nothing calls window.open ({opened})"));
    let errors = p.errors();
    run.check(errors.is_empty(), format!("no page errors {errors:?}"));

    // Phone width: no page is wider than the screen.
    let p = run.tab(390, 844).await?;
    p.mock_chesscom();
    p.goto(&run.base).await?;
    p.wait(".hero h1").await?;
    for (route, ready) in ROUTES {
        p.hash(route).await?;
        let shown = p.wait_for(ready, "", 30).await;
        // Give late content (images, the engine's first lines) a moment to land, then measure.
        let fits = "document.documentElement.scrollWidth <= innerWidth";
        let stable = p.until_js(2, &format!("!({fits})")).await;
        let width = p
            .eval("`${document.documentElement.scrollWidth} > ${innerWidth}`")
            .await?;
        run.check(shown && !stable, format!("{route} fits 390 px ({width})"));
    }
    let errors = p.errors();
    run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    run.finish().await;
    Ok(())
}
