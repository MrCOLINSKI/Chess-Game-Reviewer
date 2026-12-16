//! Profiles: create on one device, sign in on another, progress merges both ways, picture.
//! Needs the API: npx wrangler pages dev web/dist --kv PROFILES --port 8790 (fresh state
//! each run: profiles per address are limited to 5 an hour).
//! Usage: cargo run -p e2e --bin profile -- [baseUrl]
use e2e::{js_str, Run, Tab};

/// A phone-sized "device" with this progress already stored.
async fn device(run: &Run, store: &[(&str, &str)]) -> anyhow::Result<Tab> {
    let p = run.tab(390, 800).await?;
    let sets: String = store
        .iter()
        .map(|(k, v)| format!("localStorage.setItem({}, {});", js_str(k), js_str(v)))
        .collect();
    p.init_script(&format!(
        "if (!sessionStorage.seeded) {{ sessionStorage.seeded = 1; {sets} }}"
    ))
    .await?;
    p.goto(&format!("{}#/account", run.base)).await?;
    p.wait(".acct h1").await?;
    Ok(p)
}

async fn enter(p: &Tab, name: &str, pass: &str, create: bool) -> anyhow::Result<()> {
    if create {
        p.click(".link-btn", "Create a profile").await?;
    }
    p.fill("input[autocomplete=username]", name).await?;
    p.fill("input[type=password]", pass).await?;
    p.click("button[type=submit]", "").await
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut run = Run::start("http://localhost:8790/").await?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs()
        % 100_000;
    let name = format!("E2e{stamp}");

    let a = device(
        &run,
        &[
            ("crs_mem", "italian/0:2:20000"),
            ("op_learned", "4,7"),
            ("puz_rating", "1100"),
            ("puz_played", "30"),
            ("depth", "14"),
            ("games_log", "g1|w|1|80|100|Italian Game: Two Knights Defense;g2|w|0|70|101|Italian Game: Giuoco Piano"),
        ],
    )
    .await?;
    run.check(a.exists("h1", "Sign in").await, "signed out: sign-in form");
    run.check(
        a.exists(".acct-tile-n", "1100").await,
        "signed out: this device's progress shown",
    );
    let disabled = a
        .eval("document.querySelector('button[type=submit]').disabled")
        .await?;
    run.check(disabled == true, "submit disabled until valid");
    enter(&a, &name, "correct horse", true).await?;
    a.wait_text(".acct-sync", "Synced").await?;
    run.check(
        a.text(".acct h1").await == name,
        "signed in after creating, name keeps its capitals",
    );
    run.check(
        a.exists(".profile-btn.on", "").await,
        "top bar shows signed in",
    );
    run.check(
        a.exists(".profile-btn .avatar-letter", "E").await,
        "no picture yet: the first letter",
    );

    let b = device(
        &run,
        &[
            ("crs_mem", "ruy/1:1:20001"),
            ("op_learned", "7,9"),
            ("puz_rating", "800"),
            ("puz_played", "5"),
            (
                "games_log",
                "g3|b|h|90|102|Sicilian Defense: Najdorf Variation",
            ),
        ],
    )
    .await?;
    enter(&b, &name, "wrong password!", false).await?;
    run.check(
        b.wait_for(".err", "Wrong username or password", 30).await,
        "wrong password refused",
    );
    let b = device(
        &run,
        &[
            ("crs_mem", "ruy/1:1:20001"),
            ("op_learned", "7,9"),
            ("puz_rating", "800"),
            ("puz_played", "5"),
            (
                "games_log",
                "g3|b|h|90|102|Sicilian Defense: Najdorf Variation",
            ),
        ],
    )
    .await?;
    enter(&b, &name.to_lowercase(), "correct horse", false).await?;
    b.wait_text(".acct-sync", "Synced").await?;
    run.check(b.text(".acct h1").await == name, "sign-in ignores case");
    run.check(
        b.local("op_learned").await.as_deref() == Some("4,7,9"),
        "B got learned openings merged",
    );
    let mem = b.local("crs_mem").await.unwrap_or_default();
    run.check(
        mem.contains("italian/0:2:20000") && mem.contains("ruy/1:1:20001"),
        "B has both devices' course lines",
    );
    run.check(
        b.local("puz_rating").await.as_deref() == Some("1100"),
        "B took the puzzle rating with more games",
    );
    run.check(
        b.local("depth").await.is_none(),
        "preferences stay per device",
    );
    let log = b.local("games_log").await.unwrap_or_default();
    run.check(
        log.matches('|').count() == 15,
        format!("B has both devices' reviewed games ({log})"),
    );
    run.check(
        b.wait_for(".acct-fav-top", "Italian Game", 10).await,
        "favorite opening shown from all reviewed games",
    );
    run.check(
        b.exists(".acct-fav-meta", "100% of your White games").await,
        "favorite opening counts games per side",
    );

    // A picks up B's additions on its next sync.
    a.click("button", "Sync now").await?;
    let mut got = false;
    for _ in 0..50 {
        if a.local("op_learned").await.as_deref() == Some("4,7,9") {
            got = true;
            break;
        }
        a.sleep(200).await;
    }
    run.check(got, "A got B's progress");

    // Link a chess.com account: every game in it is scanned for openings, split by side.
    a.mock_chesscom();
    b.mock_chesscom();
    a.fill(".acct-link[data-site=chesscom] input", "TestUser")
        .await?;
    a.click(".acct-link[data-site=chesscom] button", "Link")
        .await?;
    run.check(
        a.wait_for(".acct-link-status", "3 games scanned", 30).await,
        "linked account's games scanned",
    );
    run.check(
        a.exists(".acct-link-name", "testuser").await,
        "linked name shown",
    );
    let heads = a
        .eval("[...document.querySelectorAll('.acct-side-head')].map(e => e.textContent).join('|')")
        .await?;
    run.check(
        heads == "As White3 games|As Black3 games",
        format!("favorites split by side, scanned + reviewed games ({heads})"),
    );
    run.check(
        a.exists(".acct-fav-list", "Philidor Defense").await,
        "scanned game's opening listed",
    );
    // Cloudflare KV can serve the previous copy for up to a minute at other edges.
    let mut followed = false;
    for _ in 0..10 {
        b.click("button", "Sync now").await?;
        if b.wait_for(".acct-link-name", "testuser", 10).await {
            followed = true;
            break;
        }
    }
    run.check(followed, "link follows to the other device");
    run.check(
        b.wait_for(".acct-link-status", "3 games scanned", 30).await,
        "other device scans it too",
    );

    // A picture set on A shows on B after reloading. A full-page screenshot stands in for a
    // big photo, so the test also checks it gets shrunk.
    let png = std::env::temp_dir().join(format!("hindsight-e2e-pic-{}.png", std::process::id()));
    let png = png.to_string_lossy().into_owned();
    a.screenshot(&png).await?;
    a.set_files("input[type=file]", &png).await?;
    run.check(
        a.wait_for(".acct-head img", "", 15).await,
        "picture shows after upload",
    );
    let _ = std::fs::remove_file(&png);
    let pic = a.local("profile_pic").await.unwrap_or_default();
    run.check(
        pic.starts_with("data:image/jpeg;base64,") && pic.len() < 46_000,
        format!("picture shrunk to a small JPEG ({} bytes)", pic.len()),
    );
    b.reload().await?;
    run.check(
        b.wait_for(".topbar .profile-btn img", "", 15).await,
        "picture follows to the other device",
    );

    // Signed in across a reload; sign out keeps local progress.
    run.check(
        b.wait_for(".acct h1", &name, 15).await,
        "session survives reload",
    );
    let red = b
        .eval("getComputedStyle(document.querySelector('.acct-signout')).backgroundColor")
        .await?;
    run.check(
        red == "rgb(201, 65, 59)",
        format!("sign out is red ({red})"),
    );
    b.click("button", "Sign out").await?;
    b.wait_text("h1", "Sign in").await?;
    run.check(
        b.local("op_learned").await.as_deref() == Some("4,7,9"),
        "sign out keeps this device's progress",
    );
    run.check(
        b.local("profile_pic").await.is_none(),
        "sign out forgets the picture",
    );

    // Appearance: dark on request, kept across reloads, per device.
    a.click(".acct-appearance .site-opt", "Dark").await?;
    let bg = "getComputedStyle(document.body).backgroundColor";
    run.check(a.eval(bg).await? == "rgb(21, 23, 21)", "dark theme applies");
    let bar = a
        .eval(
            "[...document.querySelectorAll('meta[name=theme-color]')].map(m => m.media).join('|')",
        )
        .await?;
    run.check(
        bar == "not all|all",
        format!("browser bar follows the chosen theme ({bar})"),
    );
    a.reload().await?;
    a.wait(".acct-appearance").await?;
    let theme = a.eval("document.documentElement.dataset.theme").await?;
    run.check(theme == "dark", "dark theme kept after reload");
    run.check(
        b.eval(bg).await? != "rgb(21, 23, 21)",
        "theme is per device",
    );
    a.click(".acct-appearance .site-opt", "Auto").await?;

    // Unlinking drops the scanned games.
    a.click(".acct-link button", "Unlink").await?;
    run.check(
        a.wait_for(".acct-link[data-site=chesscom] input", "", 10)
            .await,
        "unlinked: link form back",
    );
    run.check(
        a.local("scan_chesscom").await.is_none(),
        "unlinked: scanned games dropped",
    );

    // Delete: the name can't sign in any more.
    a.click("button", "Delete profile").await?;
    a.wait(".acct-form").await?;
    // Cloudflare KV can serve the old record for up to a minute at other edges.
    let mut refused = false;
    for _ in 0..7 {
        let c = device(&run, &[]).await?;
        enter(&c, &name, "correct horse", false).await?;
        for _ in 0..100 {
            if c.exists(".err", "Wrong username or password").await
                || c.exists(".acct-head", "").await
            {
                break;
            }
            c.sleep(100).await;
        }
        if c.exists(".err", "Wrong username or password").await {
            refused = true;
            break;
        }
        c.sleep(10_000).await;
    }
    run.check(refused, "deleted profile can't sign in");

    for (n, p) in [("A", &a), ("B", &b)] {
        let errors = p.errors();
        run.check(
            errors.is_empty(),
            format!("no page errors on {n} {errors:?}"),
        );
    }
    run.finish().await;
    Ok(())
}
