//! Search to a finished review on fake chess.com data; fails on page errors.
//! Usage: cargo run -p e2e --bin smoke -- [baseUrl]   (SHOT_DIR=dir saves screenshots)
use e2e::Run;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut run = Run::start("http://127.0.0.1:8080/").await?;
    let shots = std::env::var("SHOT_DIR").ok();
    let shot = |name: &str| shots.as_ref().map(|d| format!("{d}/{name}"));
    let p = run.tab(1360, 900).await?;
    p.mock_chesscom();
    p.goto(&run.base).await?;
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
        p.wait_for(".progress.done", "", 120).await,
        "review finishes",
    );
    p.press("End").await?;
    println!("comment: {}", p.text(".comment").await);
    let acc = p
        .eval("[...document.querySelectorAll('.acc-num')].map(e => e.textContent).join(' / ')")
        .await?;
    println!("accuracy: {acc}");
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
    let classes = p
        .eval("[...document.querySelectorAll('.mv .mico')].map(e => e.title).join(',')")
        .await?;
    println!("classes: {classes}");
    run.check(
        classes.as_str().is_some_and(|c| c.starts_with("Book")),
        "moves graded, opening moves as Book",
    );
    p.sleep(300).await;
    let log = p.local("games_log").await.unwrap_or_default();
    run.check(
        log.contains("|w|1|") && log.contains("Philidor"),
        format!("the player's reviewed game is logged for their openings ({log})"),
    );
    let errors = p.errors();
    run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    run.finish().await;
    Ok(())
}
