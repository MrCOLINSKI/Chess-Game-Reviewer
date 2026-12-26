//! Data loading: the opening book and puzzle set fetched on demand, their URLs, failures and
//! recovery, request sharing.
//! Usage: cargo run -p e2e --bin data -- [baseUrl]   (SLOW=1 adds the 45 s timeout check)
use e2e::{Reply, Run, Tab};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

/// Data files (.txt) requested from the site.
fn data(p: &Tab) -> Vec<String> {
    p.requested(|u| u.split('?').next().is_some_and(|u| u.ends_with(".txt")))
}

fn clean(u: &str, prefix: &str) -> bool {
    u.strip_prefix(prefix)
        .and_then(|r| r.strip_prefix(".txt?v="))
        .is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A puzzle band: /puzzles/NN.txt?v=<hash>.
fn is_band(u: &str) -> bool {
    u.strip_prefix("/puzzles/").is_some_and(|r| {
        r.len() > 2 && r.as_bytes()[..2].iter().all(u8::is_ascii_digit) && clean(&r[2..], "")
    })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut run = Run::start("http://127.0.0.1:8080/").await?;
    let base = run.base.clone();

    // The book is fetched on first use only, once, with a clean versioned URL.
    {
        let p = run.tab(1280, 860).await?;
        p.mock_chesscom();
        p.goto(&base).await?;
        p.wait(".hero h1").await?;
        run.check(data(&p).is_empty(), "home page loads no data files");
        p.hash("#/openings").await?;
        p.wait(".crs-grid").await?;
        p.hash("#/").await?;
        p.wait(".hero h1").await?;
        p.eval("new MutationObserver(() => { if (document.querySelector('.loading-page')) window.__spun = true; }).observe(document.body, { childList: true, subtree: true })").await?;
        p.hash("#/openings").await?;
        p.wait(".crs-grid").await?;
        let spun = p.eval("!!window.__spun").await?.as_bool().unwrap_or(true);
        run.check(!spun, "openings shows no spinner once the book is loaded");
        let d = data(&p);
        run.check(
            d.len() == 1 && clean(&d[0], "/openings"),
            format!("one clean book request ({d:?})"),
        );
        p.hash("#/puzzles").await?;
        p.wait(".puzzles .board svg").await?;
        // The rest arrive in the background.
        p.until(20, || async {
            data(&p).iter().filter(|u| is_band(u)).count() >= 20
        })
        .await;
        let d = data(&p);
        let bands: Vec<&String> = d.iter().filter(|u| is_band(u)).collect();
        run.check(
            bands.len() == 20 && d.iter().all(|u| !u.contains("puzzles") || is_band(u)),
            format!("puzzles: the bands near the player first, then the rest in the background, clean URLs ({})", bands.len()),
        );
        // With the site open, puzzles keep coming after the connection drops.
        p.offline(true).await?;
        for _ in 0..4 {
            if p.click(".pz-tool", "Solution").await.is_err() || p.wait(".pz-next").await.is_err() {
                break;
            }
            let shown = board(&p).await;
            p.click(".pz-next", "").await.ok();
            // The next puzzle is on the board.
            p.until(10, || async { board(&p).await != shown }).await;
        }
        p.hash("#/").await?;
        p.wait(".hero h1").await?;
        p.hash("#/puzzles").await?;
        run.check(
            p.wait_for(".puzzles .board svg", "", 10).await,
            "offline: puzzles keep coming, also after leaving the page",
        );
        p.offline(false).await?;
        // Offline on purpose: files never loaded (the home page's icons) couldn't be fetched.
        let errors: Vec<String> = p
            .errors()
            .into_iter()
            .filter(|e| !e.contains("ERR_INTERNET_DISCONNECTED"))
            .collect();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // The book arriving while its page is being set up (prefetch, then straight to the page).
    {
        let p = run.tab(1280, 860).await?;
        p.goto(&base).await?;
        p.wait(".hero h1").await?;
        p.eval("document.querySelector('.search input').focus()")
            .await?;
        p.hash("#/openings").await?;
        run.check(
            p.wait_for(".crs-grid", "", 10).await,
            "openings shows after a prefetch started just before it",
        );
    }

    // Solving a puzzle: the rating moves once, a replay says it doesn't count, a wrong move
    // stays on the board until Retry. Every band serves one known puzzle (Black to solve:
    // after 1. b7, ...Rc3 2. Qxc3 Qxc3).
    {
        const PUZZLE: &str = "e2eP1\t6k1/2P2p1p/1P4p1/4qp2/5R1P/1Q4K1/6P1/2r5 w - - 9 39\tb6b7 c1c3 b3c3 e5c3\t1191\tcrushing endgame fork short\n";
        let p = run.tab(390, 844).await?;
        p.route(|u| {
            (u.contains("/puzzles/") && u.contains(".txt"))
                .then(|| Reply::Fake(200, "text/plain", PUZZLE.into()))
        });
        p.goto(&format!("{base}#/puzzles")).await?;
        p.wait(".puzzles .board-hit").await?;
        let scope = ".puzzles";
        // Waits until `n` moves of the line are on the board.
        let at = |n: usize| {
            let p = &p;
            async move {
                p.wait_for(&format!(".pz-main[data-step=\"{n}\"]"), "", 10)
                    .await
            }
        };
        let solve = || async {
            at(1).await;
            p.play(scope, "c1c3", true).await?;
            at(3).await;
            p.play(scope, "e5c3", true).await?;
            anyhow::Ok(p.wait_for(".pz-bubble-title", "Solved", 10).await)
        };
        run.check(solve().await?, "puzzle: playing the solution solves it");
        let rating = p.local("puz_rating").await;
        run.check(
            rating.is_some(),
            format!("puzzle: a rated solve saves the rating ({rating:?})"),
        );
        p.click(".pz-tool", "Again").await?;
        solve().await?;
        run.check(
            p.text(".pz-bubble-text").await.contains("Replays")
                && p.local("puz_rating").await == rating,
            "puzzle: a replay says it doesn't count and leaves the rating",
        );
        p.click(".pz-tool", "Again").await?;
        at(1).await;
        p.play(scope, "c1c2", true).await?;
        run.check(
            p.wait_for(".pz-retry", "Retry", 5).await,
            "puzzle: a wrong move offers Retry",
        );
        p.click(".pz-retry", "Retry").await?;
        run.check(solve().await?, "puzzle: Retry then the solution solves it");
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Failures show Retry and recover; a new visit tries again by itself.
    {
        let p = run.tab(1280, 860).await?;
        let book_down = Arc::new(AtomicBool::new(true));
        let puzzles_down = Arc::new(AtomicBool::new(true));
        let (b, z) = (book_down.clone(), puzzles_down.clone());
        p.route(move |u| {
            (u.contains("/openings.txt") && b.load(Relaxed))
                .then(|| Reply::Fake(503, "text/plain", "down".into()))
        });
        p.route(move |u| {
            (u.contains("/puzzles/") && z.load(Relaxed))
                .then(|| Reply::Fake(200, "text/html", "<!doctype html><p>not puzzles".into()))
        });
        p.goto(&format!("{base}#/openings")).await?;
        p.wait(".empty button").await?;
        run.check(
            p.text(".empty").await.contains("opening book"),
            "book failure says so, with Retry",
        );
        book_down.store(false, Relaxed);
        p.click(".empty button", "Retry").await?;
        run.check(
            p.wait_for(".crs-grid", "", 30).await,
            "book loads after Retry",
        );
        p.hash("#/puzzles").await?;
        p.wait(".puzzles .empty button").await?;
        run.check(
            p.text(".puzzles .empty").await.contains("puzzles"),
            "an error page instead of puzzles shows Retry",
        );
        p.hash("#/").await?;
        p.wait(".hero h1").await?;
        p.hash("#/puzzles").await?;
        run.check(
            p.wait_for(".puzzles .empty button", "", 30).await,
            "a failed puzzle set isn't kept: the next visit asks again",
        );
        puzzles_down.store(false, Relaxed);
        p.click(".puzzles .empty button", "").await?;
        run.check(
            p.wait_for(".puzzles .board svg", "", 30).await,
            "puzzles load after Retry",
        );
    }

    // The openings page shows with the book's lines alone; a review still waits for the
    // master-game positions, and grades by them.
    {
        let p = run.tab(1280, 860).await?;
        let down = Arc::new(AtomicBool::new(true));
        let d = down.clone();
        p.route(move |u| {
            (u.contains("/master_book.bin") && d.load(Relaxed))
                .then(|| Reply::Fake(503, "text/plain", "down".into()))
        });
        p.goto(&format!("{base}#/openings")).await?;
        run.check(
            p.wait_for(".crs-grid", "", 30).await,
            "openings show before the master-game file",
        );
        // 5...Bxf6 to 7...Nd7 are Book only by that file.
        p.eval(
            "sessionStorage.pgn = '1. d4 Nf6 2. c4 g6 3. Nc3 d5 4. Bg5 Bg7 5. Bxf6 Bxf6 \
             6. cxd5 c5 7. dxc5 Nd7 8. h4 *'",
        )
        .await?;
        p.hash("#/pgn").await?;
        let early = p.wait_for(".review", "", 1).await;
        down.store(false, Relaxed);
        p.wait(".review .board svg").await?;
        let graded = "document.querySelectorAll('.mv .mico[title=Book]').length === 14";
        let all = p
            .until(30, || async {
                p.eval(graded).await.is_ok_and(|v| v == true)
            })
            .await;
        run.check(
            !early && all,
            format!("a review after the openings page waits for the whole book ({early}, {all})"),
        );
    }

    // A review opened directly loads the game and the book together.
    {
        let p = run.tab(1280, 860).await?;
        p.mock_chesscom();
        p.goto(&format!("{base}#/r/testuser/2024/10/live-1001"))
            .await?;
        p.wait(".review .board svg").await?;
        p.wait_for(".progress.done, .rh-retry", "", 120).await;
        let first = p.eval("document.querySelector('.mv .mico')?.title").await?;
        let d = data(&p);
        run.check(
            d.len() == 1 && first == "Book",
            format!("direct review: one book request, book moves graded ({first})"),
        );
        run.check(
            p.text(".rh-title .opening").await.contains("Philidor"),
            "direct review: opening named",
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Two parts of a page asking for the same URL share one request.
    {
        let p = run.tab(1280, 860).await?;
        p.mock_lichess();
        p.goto(&format!("{base}#/lu/LichessUser")).await?;
        p.wait(".game:not(.skeleton)").await?;
        p.until(5, || async {
            p.requested(|u| u.starts_with("https://lichess.org"))
                .iter()
                .any(|u| u == "/api/user/lichessuser")
        })
        .await;
        let api = p.requested(|u| u.starts_with("https://lichess.org"));
        let profile = api.iter().filter(|u| *u == "/api/user/lichessuser").count();
        run.check(
            profile == 1,
            format!("Lichess profile fetched once ({api:?})"),
        );
        // A game opened from the list comes from the list, not a second request.
        p.click(".game:not([disabled])", "").await?;
        p.wait(".review .board svg").await?;
        let api = p.requested(|u| u.starts_with("https://lichess.org"));
        run.check(
            !api.iter().any(|u| u.starts_with("/game/export")),
            format!("game opened from the list isn't fetched again ({api:?})"),
        );
    }

    // A request that never answers gives up and offers Retry.
    if std::env::var("SLOW").is_ok() {
        let p = run.tab(1280, 860).await?;
        p.mock_chesscom();
        let hang = Arc::new(AtomicBool::new(true));
        let h = hang.clone();
        p.route(move |u| {
            (h.load(Relaxed) && u.starts_with("https://api.chess.com") && u.ends_with("archives"))
                .then_some(Reply::Hang)
        });
        p.goto(&format!("{base}#/u/testuser")).await?;
        let ok = p.wait_for(".empty button", "Retry", 70).await;
        run.check(ok, "a hung request ends in Retry");
        hang.store(false, Relaxed);
        if ok {
            p.click(".empty button", "Retry").await?;
            p.wait(".game:not(.skeleton)").await?;
        }
    }

    // Your lines: a short session on top, lines by course, each pickable.
    {
        let p = run.tab(390, 860).await?;
        p.init_script(
            "if (!sessionStorage.seeded) { sessionStorage.seeded = 1; \
             localStorage.setItem('crs_mem', 'italian/0:2:1;italian/1:1:999999;italian/2:0:0;traps/0:1:1'); }",
        )
        .await?;
        p.goto(&format!("{base}#/openings")).await?;
        p.click(".crs-review", "to review today").await?;
        p.wait(".review-list h1").await?;
        let groups = p
            .eval("[...document.querySelectorAll('.rv-group')].map(e => e.querySelector('.rv-g-name b').textContent + ':' + e.querySelectorAll('.rv-line').length + ':' + e.querySelectorAll('.rv-line.due').length).join('|')")
            .await?;
        run.check(
            groups
                .as_str()
                .is_some_and(|g| g.starts_with("Italian Game:3:1|") && g.ends_with(":1:1")),
            format!("your lines grouped by course ({groups})"),
        );
        run.check(
            p.exists(".rv-session", "2 lines due").await
                && p.exists(".rv-session-btns .btn", "Review 2 lines").await,
            format!("session card ({})", p.text(".rv-session").await),
        );
        // Pick a line that isn't due: practise it, then come back to the list.
        p.click(".rv-line.done .rv-play", "").await?;
        run.check(
            p.wait_for(".lesson", "", 10).await
                && p.eval("location.hash").await?.as_str() == Some("#/learn/italian/1/drill"),
            "a line that isn't due can be picked",
        );
        // Learning starts step by step: no walkthrough stage any more.
        p.hash("#/learn/italian/0").await?;
        p.wait(".crs-stage").await?;
        let stages = p
            .eval("[...document.querySelectorAll('.crs-stage')].map(e => e.textContent).join('|')")
            .await?;
        run.check(
            stages == "1Step by step|2From memory",
            format!("two lesson stages ({stages})"),
        );
        run.check(
            p.exists(".crs-stage.active", "Step by step").await
                && !p.exists(".crs-toolbar", "Watch").await,
            "lesson opens step by step",
        );
        p.hash("#/learn/review").await?;
        p.click(".rv-session-btns .btn", "Review 2 lines").await?;
        let h = p.eval("location.hash").await?;
        run.check(
            p.wait_for(".board", "", 10).await
                && h.as_str().is_some_and(|h| h.starts_with("#/learn/")),
            format!("the session starts the due lines ({h})"),
        );
        run.check(
            p.eval("sessionStorage.getItem('crs_review')")
                .await?
                .as_str()
                == Some("1"),
            "the session queues them",
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Counters: course and explorer lines both count as learned and come up for review;
    // lines that no longer exist don't count; an opening practised in two move orders
    // counts once, on the Openings page and the profile alike.
    {
        let p = run.tab(390, 860).await?;
        p.init_script(
            "if (!sessionStorage.seeded) { sessionStorage.seeded = 1; \
             localStorage.setItem('crs_mem', 'italian/0:2:1;book/0:1:1;gone/0:3:1;italian/99:2:1;italian/1:0:0'); \
             localStorage.setItem('crs_streak', Math.floor(Date.now() / 86400000) + ':4'); \
             localStorage.setItem('op_learned', '979,980'); }",
        )
        .await?;
        p.goto(&format!("{base}#/openings")).await?;
        p.wait(".crs-stats").await?;
        let stats = p.text(".crs-stats").await;
        run.check(
            stats.contains("4 day streak") && stats.contains("2 lines learned"),
            format!("streak and lines learned count course and explorer lines only ({stats})"),
        );
        run.check(
            p.exists(".crs-review", "lines to review today").await
                && p.text(".crs-review-n").await == "2",
            format!("both due lines counted ({})", p.text(".crs-review").await),
        );
        let head = p.text(".op-explorer-head, .openings .muted.small").await;
        run.check(
            p.exists(".muted.small", "1 opening practised").await,
            format!("two move orders of one opening count once ({head})"),
        );
        p.click(".crs-review", "to review today").await?;
        p.wait(".review-list h1").await?;
        let groups = p
            .eval(
                "[...document.querySelectorAll('.rv-g-name b')].map(e => e.textContent).join('|')",
            )
            .await?;
        run.check(
            groups == "Italian Game|From the opening explorer",
            format!("explorer line listed with the course lines ({groups})"),
        );
        run.check(
            p.exists(".rv-line.due", "Amar Opening").await,
            "explorer line shows its opening",
        );
        p.click(".rv-line.due .rv-play", "Amar Opening").await?;
        let h = p.eval("location.hash").await?;
        run.check(
            p.wait_for(".board", "", 10).await && h.as_str() == Some("#/openings/0/learn/drill"),
            format!("an explorer line is reviewed from memory ({h})"),
        );
        p.hash("#/account").await?;
        p.wait(".acct-tiles").await?;
        let ok = p.wait_for(".acct-tile", "1Openings practised", 10).await;
        let tiles = p
            .eval("[...document.querySelectorAll('.acct-tile')].map(e => e.textContent).join('|')")
            .await?;
        run.check(
            ok && tiles.as_str().is_some_and(|t| {
                t.contains("2Lines learned")
                    && t.contains("2Lines to review today")
                    && t.contains("4Day streak")
            }),
            format!("profile counts match the Openings page ({tiles})"),
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Retry your mistakes: after a review, the positions where a move lost a lot come back;
    // the engine's move counts, the game move doesn't, and the results add up.
    {
        let p = run.tab(390, 860).await?;
        p.goto(&base).await?;
        p.click(".link-btn", "Or paste a PGN instead").await?;
        p.wait(".pgn-box textarea").await?;
        // Typed keys can't include newlines: set it the way pasting does.
        p.eval("(() => { const t = document.querySelector('.pgn-box textarea'); \
                t.value = '[White \"Alice\"]\\n[Black \"Bob\"]\\n[Result \"0-1\"]\\n\\n1. e4 e5 2. Nf3 Nc6 3. Bc4 Nd4 4. Nxe5 Qg5 5. Nxf7 Qxg2 6. Rf1 Qxe4+ 7. Be2 Nf3# 0-1'; \
                t.dispatchEvent(new Event('input', { bubbles: true })); })()")
            .await?;
        p.click(".pgn-box button", "Review PGN").await?;
        let shown = p
            .wait_for(".retry-open", "Retry the mistakes (3)", 150)
            .await;
        run.check(
            shown,
            format!(
                "retry offered once the review is final ({})",
                p.text(".retry-open").await
            ),
        );
        if shown {
            p.click(".retry-open", "").await?;
            p.wait_text(".retry .pz-bubble", "White played 4. Nxe5, a mistake.")
                .await?;
            // The engine's move: 4. Nxd4.
            p.play(".retry .pz-main", "f3d4", false).await?;
            run.check(
                p.wait_for(".retry .pz-bubble", "Best move", 10).await,
                "the engine's move is right",
            );
            p.click(".retry .pz-next", "Next mistake").await?;
            p.wait_text(".retry .pz-bubble", "White played 5. Nxf7")
                .await?;
            // The game move again.
            p.play(".retry .pz-main", "e5f7", false).await?;
            run.check(
                p.wait_for(".retry .pz-bubble", "the game move", 10).await,
                "the game move doesn't count",
            );
            p.click(".retry .pz-tool", "Show best move").await?;
            p.click(".retry .pz-next", "Next mistake").await?;
            // Lost already, but it walks into mate in 1.
            p.wait_text(".retry .pz-bubble", "White played 7. Be2, a mistake.")
                .await?;
            p.click(".retry .pz-tool", "Show best move").await?;
            p.click(".retry .pz-next", "See results").await?;
            run.check(
                p.wait_for(".retry-score", "1 of 3", 5).await,
                format!("results add up ({})", p.text(".retry-done").await),
            );
            p.click(".retry-done .btn", "Back to review").await?;
            run.check(
                p.wait_for(".review .board svg", "", 5).await && !p.exists(".retry", "").await,
                "back to the review",
            );
            // The browser's own Back closes the retry too, and stays on the review.
            p.click(".retry-open", "").await?;
            p.wait(".retry .pz-bubble").await?;
            p.eval("history.back()").await?;
            run.check(
                p.until_js(5, "!document.querySelector('.retry') && !!document.querySelector('.review:not(.hidden) .board svg')").await,
                "Back during a retry returns to the review",
            );
            p.eval("history.forward()").await?;
            run.check(
                p.wait_for(".retry .pz-bubble", "", 5).await,
                "Forward opens the retry again",
            );
        }
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Your mistakes: reviewing your own game keeps its mistakes; practising one moves it
    // down the schedule, and that survives a reload.
    {
        let p = run.tab(390, 844).await?;
        p.goto(&base).await?;
        p.eval("sessionStorage.setItem('pgn', '[White \"You\"]\\n[Black \"Bob\"]\\n[Result \"0-1\"]\\n\\n1. e4 e5 2. Nf3 Nc6 3. Bc4 Nd4 4. Nxe5 Qg5 5. Nxf7 Qxg2 6. Rf1 Qxe4+ 7. Be2 Nf3# 0-1')").await?;
        p.hash("#/pgn").await?;
        let kept = p.wait_for(".kept-note", "", 150).await;
        run.check(
            kept,
            format!(
                "your own reviewed game keeps its mistakes ({})",
                p.text(".kept-note").await
            ),
        );
        if kept {
            p.click(".kept-note", "").await?;
            p.wait(".mis-list").await?;
            let rows = p.count(".mis-list .mis-row").await;
            run.check(
                rows >= 2,
                format!("Your mistakes lists the positions ({rows})"),
            );
            let state = "[...document.querySelectorAll('.mis-list .rv-line')].map(e => e.className + ':' + e.textContent).join('|')";
            let before = p.eval(state).await?;
            let deck = p.local("mis_deck").await;
            p.click(".mis-list .mis-row", "").await?;
            p.click(".retry .pz-tool", "Skip").await?;
            p.wait(".retry-done").await?;
            p.click(".retry-done .btn", "").await?;
            p.wait(".mis-list").await?;
            let after = p.eval(state).await?;
            run.check(
                after != before && p.local("mis_deck").await != deck,
                format!("practising one reschedules it ({after})"),
            );
            p.reload().await?;
            p.wait(".mis-list").await?;
            let again = p.eval(state).await?;
            run.check(again == after, format!("still so after a reload ({again})"));
        }
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // A game finished while the site was open in the background: it shows up in the games
    // list and in the profile on coming back, without a reload.
    {
        let p = run.tab(390, 844).await?;
        let more = Arc::new(AtomicBool::new(false));
        let ym = p
            .eval("new Date().toISOString().slice(0, 7).replace('-', '/')")
            .await?;
        let ym = ym.as_str().unwrap_or("").to_string();
        let played = more.clone();
        p.route(move |u| {
            let path = u.strip_prefix("https://api.chess.com/pub/player/fresh")?;
            let game = |id: u32, pgn: &str, end: u64| {
                serde_json::json!({
                    "url": format!("https://www.chess.com/game/live/{id}"), "pgn": pgn,
                    "time_control": "600", "end_time": end, "rated": true,
                    "time_class": "rapid", "rules": "chess",
                    "white": { "username": "fresh", "rating": 1500, "result": "win" },
                    "black": { "username": format!("rival{id}"), "rating": 1450, "result": "resigned" },
                })
            };
            Some(match path {
                "" => Reply::json(&serde_json::json!({ "username": "fresh" })),
                "/games/archives" => Reply::json(&serde_json::json!({
                    "archives": [format!("https://api.chess.com/pub/player/fresh/games/{ym}")]
                })),
                _ => {
                    let mut games = vec![game(1, "[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 3. Bc4 1-0", 1_730_000_000)];
                    if played.load(Relaxed) {
                        games.push(game(2, "[Result \"1-0\"]\n\n1. d4 d5 2. c4 e6 3. Nc3 1-0", 1_730_100_000));
                    }
                    Reply::json(&serde_json::json!({ "games": games }))
                }
            })
        });
        // Two minutes pass, then the tab is looked at again.
        let back = "(() => { const d = Date.now, by = 120000; Date.now = () => d() + by; \
                    document.dispatchEvent(new Event('visibilitychange', { bubbles: true })); })()";
        p.goto(&format!("{base}#/u/fresh")).await?;
        run.check(
            p.wait_for(".game", "rival1", 10).await && !p.exists(".game", "rival2").await,
            "the games so far are listed",
        );
        p.click(".g-check", "Check for new games").await?;
        run.check(
            p.wait_for(".g-check", "Nothing new on chess.com yet", 5)
                .await,
            "asked with nothing new, it says so",
        );
        // The page stays open and nobody touches it.
        more.store(true, Relaxed);
        run.check(
            p.wait_for(".game", "rival2", 30).await,
            "a new game shows by itself while the list is open",
        );
        more.store(false, Relaxed);
        p.reload().await?;
        p.wait_for(".game", "rival1", 10).await;
        more.store(true, Relaxed);
        p.eval(back).await?;
        run.check(
            p.wait_for(".game", "rival2", 5).await,
            "back on the games list, the new game is there",
        );
        more.store(false, Relaxed);
        p.hash("#/account").await?;
        p.reload().await?;
        p.wait(".acct-link[data-site=chesscom] input").await?;
        p.fill(".acct-link[data-site=chesscom] input", "fresh")
            .await?;
        p.click(".acct-link[data-site=chesscom] button", "Link")
            .await?;
        run.check(
            p.wait_for(".acct-link-status", "1 game scanned", 20).await
                && p.exists(".acct-link-status", "checked at").await,
            format!(
                "the linked account is scanned ({})",
                p.text(".acct-link-status").await
            ),
        );
        more.store(true, Relaxed);
        p.eval(back).await?;
        run.check(
            p.wait_for(".acct-link-status", "2 games scanned", 10).await,
            "back on the profile, the new game is there",
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Playing Stockfish: moves and replies, a reload carries on, take back, resign, and the
    // game goes straight to a review with the player's side known.
    {
        let p = run.tab(1280, 860).await?;
        p.goto(&format!("{base}#/play")).await?;
        p.wait(".pl-start").await?;
        p.eval("(() => { const s = document.querySelector('.pl-setup input[type=range]'); s.value = '0'; s.dispatchEvent(new Event('input', { bubbles: true })); })()").await?;
        p.click(".pl-start", "Start game").await?;
        p.wait(".play .board-hit").await?;
        p.play(".play .pz-main", "e2e4", false).await?;
        run.check(wait_moves(&p, 2).await, "Stockfish replies to a move");
        p.reload().await?;
        p.wait(".play .board-hit").await?;
        run.check(played(&p).await == 2, "a reload carries on with the game");
        p.click(".pz-tool", "Take back").await?;
        run.check(
            played(&p).await == 0,
            "take back removes the move and the reply",
        );
        p.play(".play .pz-main", "d2d4", false).await?;
        wait_moves(&p, 2).await;
        p.click(".pl-resign", "Resign").await?;
        run.check(
            p.wait_for(".pl-resign", "Sure?", 5).await
                && !p.text(".pl-status").await.contains("resigned"),
            "resigning asks first",
        );
        // A second tap straight away would count as a double tap.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        p.click(".pl-resign", "Sure?").await?;
        p.wait_text(".pl-status", "You resigned").await?;
        p.click(".pl-review", "Review this game").await?;
        run.check(
            p.wait_for(".review", "You", 20).await,
            "the game opens in the review",
        );
        run.check(
            p.wait_for(".review", "Game vs Stockfish", 5).await,
            "with the game's details",
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Review: where the game left the book, and a link to learn the line.
    {
        let p = run.tab(1280, 860).await?;
        p.goto(&base).await?;
        p.wait(".hero h1").await?;
        p.eval("sessionStorage.setItem('pgn', '[White \"You\"]\\n[Black \"Bot\"]\\n[Result \"*\"]\\n\\n1. e4 e5 2. Nf3 Nc6 3. Bc4 Bc5 4. Kf1 Nf6 5. d3 *')").await?;
        p.hash("#/pgn").await?;
        run.check(
            p.wait_for(".left-book", "Left the book with 4.Kf1 (you)", 20)
                .await
                && p.exists(".left-book a", "Learn the").await,
            format!(
                "review says where the game left the book ({})",
                p.text(".left-book").await
            ),
        );
    }

    // Daily puzzle: the same one after a reload, unrated, recorded once done. Themes: only
    // puzzles with the chosen theme come up.
    {
        let p = run.tab(1280, 860).await?;
        p.goto(&format!("{base}#/puzzles/daily")).await?;
        p.wait_text(".pz-daily-title", "Daily puzzle").await?;
        p.wait(".pz-meta").await.ok();
        p.click(".pz-tool", "Solution").await?;
        p.wait_text(".pz-next", "More puzzles").await?;
        let first = p.text(".pz-meta a").await;
        // Coming back the same day shows it done (the solution line), not a fresh start.
        p.reload().await?;
        p.wait(".pz-daily-title").await?;
        p.wait_text(".pz-next", "More puzzles").await?;
        let again = p.text(".pz-meta a").await;
        run.check(
            !first.is_empty() && first == again,
            format!("daily puzzle is the same after a reload, shown as done ({first} / {again})"),
        );
        run.check(
            p.local("puz_rating").await.is_none()
                && p.local("puz_daily")
                    .await
                    .is_some_and(|v| v.ends_with(":0")),
            "daily puzzle is unrated and recorded as done with help",
        );
        p.click(".pz-next", "More puzzles").await?;
        p.wait(".pz-theme select").await?;
        run.check(
            p.wait_for(".pz-daily-link", "Done today", 5).await,
            "puzzles page links the daily puzzle, marked done",
        );
        let mut shown = board(&p).await;
        p.eval("(() => { const s = document.querySelector('.pz-theme select'); s.value = 'fork'; s.dispatchEvent(new Event('change', { bubbles: true })); })()").await?;
        let mut forks = 0;
        for _ in 0..3 {
            // A new puzzle (from the theme) is on the board.
            p.until(10, || async { board(&p).await != shown }).await;
            p.click(".pz-tool", "Solution").await?;
            p.wait_text(".pz-next", "Next puzzle").await?;
            shown = board(&p).await;
            if p.text(".pz-panel .muted.small").await.contains("Fork") {
                forks += 1;
            }
            p.click(".pz-next", "Next puzzle").await?;
        }
        run.check(
            forks == 3,
            format!("theme picker: every puzzle is a fork ({forks} of 3)"),
        );
        run.check(
            p.local("puz_theme").await.as_deref() == Some("fork"),
            "the theme is remembered",
        );
    }

    // Openings: a family's lines grouped by variation; each opening listed once.
    {
        let p = run.tab(1280, 900).await?;
        p.goto(&format!("{base}#/openings")).await?;
        p.click(".chip", "All openings").await?;
        // Families and a family's variations go by how much they are played.
        let in_order = |sel: &str, names: &[&str]| {
            format!("(() => {{ const t = [...document.querySelectorAll('{sel}')].map(e => e.textContent); const at = {names:?}.map(n => t.indexOf(n)); return at.every((x, i) => x >= 0 && (!i || x > at[i - 1])); }})()")
        };
        p.click("button.more", "Show all").await?;
        run.check(
            p.eval(&in_order(
                ".op-card-name",
                &[
                    "Sicilian Defense",
                    "French Defense",
                    "Ruy Lopez",
                    "Nimzo-Indian Defense",
                    "Bongcloud Attack",
                ],
            ))
            .await?
                == true,
            "families listed most played first",
        );
        run.check(
            p.eval("['King\\'s Gambit Accepted', 'London System, with Be2'].every(n => ![...document.querySelectorAll('.op-card-name')].some(e => e.textContent.endsWith(n)))").await? == true,
            "one family per opening",
        );
        p.click(".op-card", "Sicilian Defense").await?;
        p.wait(".op-group").await?;
        let groups = p
            .eval("[...document.querySelectorAll('.op-group-name')].map(e => e.textContent)")
            .await?;
        let names: Vec<&str> = groups
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        run.check(
            !names.contains(&"Main line")
                && names.first() == Some(&"Sicilian Defense")
                && names.contains(&"Najdorf Variation")
                && names.contains(&"Dragon Variation"),
            format!("Sicilian grouped by variation ({} groups)", names.len()),
        );
        run.check(
            p.eval(&in_order(
                ".op-group-name",
                &["Closed", "Najdorf Variation", "Dragon Variation"],
            ))
            .await?
                == true,
            "a family's variations listed most played first",
        );
        run.check(
            p.wait_for(".op-group[open] .op-row", "English Attack", 5)
                .await,
            "every variation shows its lines",
        );
        run.check(
            p.eval("(() => { const n = document.querySelectorAll('.op-group-list .op-row, .op-group-one').length; return n === parseInt(document.querySelector('.count').textContent) && ![...document.querySelectorAll('.op-groups .op-moves')].some(e => e.textContent.includes('\u{2026}') || e.scrollWidth > e.clientWidth + 1); })()")
                .await?
                == true,
            "every line is listed with all its moves",
        );
        let dupes = p
            .eval("(() => { const t = [...document.querySelectorAll('.op-group-list .op-row b')].map(e => e.closest('.op-group').querySelector('.op-group-name').textContent + '/' + e.textContent); return t.length - new Set(t).size; })()")
            .await?;
        run.check(
            dupes == 0,
            format!("no duplicate openings in a group ({dupes})"),
        );
        let unnamed = p
            .eval("(() => [...document.querySelectorAll('.op-group-list .op-row b')].filter(e => e.textContent === 'Main line' || !e.textContent.trim()).length)()")
            .await?;
        run.check(
            unnamed == 0,
            format!("only named lines in a group ({unnamed} unnamed)"),
        );
        // A course's page lists the whole opening under its lessons; Back from a line
        // returns to it.
        p.goto(&format!("{base}#/learn/italian")).await?;
        run.check(
            p.wait_for(".crs-chs ~ .op-groups .op-group-name", "Two Knights Defense", 10)
                .await
                && p.eval("[...document.querySelectorAll('.op-group-name')].some(e => e.textContent === 'Italian Game')").await? == true,
            "a course lists every line of its opening under the lessons",
        );
        p.click(".op-group-one", "Italian Game").await?;
        p.click(".opening-page .btn", "Italian Game").await?;
        run.check(
            p.wait_for(".course-page .op-group-name", "Two Knights Defense", 5)
                .await,
            "back from a line returns to the course",
        );
        p.goto(&format!("{base}#/openings")).await?;
        p.fill("input[type=search]", "Giuoco Pianissimo").await?;
        let found = "[...document.querySelectorAll('.list .op-row .op-name')].filter(e => e.textContent.trim() === 'Italian Game: Classical Variation, Giuoco Pianissimo').length";
        p.until_js(5, &format!("{found} > 0")).await;
        let same = p.eval(found).await?;
        run.check(
            same == 1,
            format!("search lists an opening once, not per move order ({same})"),
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Piece sets: Merida by default; a picked set is used on every board and kept.
    {
        let p = run.tab(1100, 900).await?;
        p.goto(&format!("{base}#/account")).await?;
        p.wait(".piece-opt").await?;
        let vb = "document.getElementById('wn')?.getAttribute('viewBox') ?? 'g'";
        run.check(
            p.exists(".piece-opt.active", "Merida").await
                && p.eval(vb).await?.as_str() == Some("0 0 50 50"),
            "Merida pieces by default",
        );
        p.click(".piece-opt", "Kosal").await?;
        run.check(
            p.eval(vb).await?.as_str() == Some("0 0 81 81"),
            "picking a set swaps the pieces",
        );
        p.reload().await?;
        p.wait(".piece-opt").await?;
        run.check(
            p.exists(".piece-opt.active", "Kosal").await
                && p.local("pieces").await.as_deref() == Some("kosal"),
            "piece set kept after reload",
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Recent searches only list players that exist: a name chess.com doesn't know never gets
    // there, a real one does (spelt as on the profile), and a saved name that's gone (or
    // closed) drops off the home page; one the site can't answer for right now stays.
    {
        let p = run.tab(390, 844).await?;
        p.mock_chesscom();
        p.mock_lichess();
        p.route(|u| match u {
            // The profile link has the player's own capitals.
            "https://api.chess.com/pub/player/testuser" => Some(Reply::json(&serde_json::json!({
                "username": "testuser", "url": "https://www.chess.com/member/TestUser", "status": "premium",
            }))),
            "https://api.chess.com/pub/player/shutdown" => Some(Reply::json(&serde_json::json!({
                "username": "shutdown", "status": "closed:fair_play_violations",
            }))),
            u if u.starts_with("https://api.chess.com/pub/player/lichessuser") => {
                Some(Reply::Fake(404, "application/json", "{}".into()))
            }
            "https://api.chess.com/pub/player/flaky" => {
                Some(Reply::Fake(503, "text/plain", "busy".into()))
            }
            _ => None,
        });
        let recent = || async { p.local("recent_players").await.unwrap_or_default() };
        let home = || async {
            p.hash("#/").await?;
            p.wait(".hero h1").await
        };
        let search = |name: &'static str| {
            let p = &p;
            async move {
                p.fill(".search input", name).await?;
                p.click(".search button", "Find games").await
            }
        };
        p.goto(&base).await?;
        p.wait(".hero h1").await?;
        search("Nobody").await?;
        p.wait_text(".empty", "No chess.com player").await?;
        home().await?;
        p.sleep(500).await;
        run.check(
            !p.exists(".rp", "").await && !recent().await.to_lowercase().contains("nobody"),
            format!(
                "recent: a player that doesn't exist isn't listed ({:?})",
                recent().await
            ),
        );
        search("https://www.chess.com/member/testuser").await?;
        p.wait(".game:not(.skeleton)").await?;
        home().await?;
        run.check(
            p.wait_for(".rp", "TestUser", 10).await
                && p.count(".rp").await == 1
                && recent().await == "c:TestUser",
            format!(
                "recent: a real player is listed, spelt as on their profile ({:?})",
                recent().await
            ),
        );
        // Not on chess.com but on Lichess: one tap looks there, and it's kept as a Lichess name.
        search("lichessuser").await?;
        p.click(".empty button", "Look on Lichess").await?;
        p.wait(".game:not(.skeleton)").await?;
        home().await?;
        run.check(
            p.wait_for(".rp", "LichessUser", 10).await
                && recent().await == "l:LichessUser,c:TestUser",
            format!(
                "recent: a name found on the other site is kept for that site ({:?})",
                recent().await
            ),
        );
        p.click(".site-opt", "chess.com").await?;
        // Saved by an earlier visit (or an older version): gone, junk, closed, unreachable,
        // a second spelling, and a Lichess player spelt in lower case.
        p.eval("localStorage.setItem('recent_players', 'c:nobody,c:Bad Name,c:Shutdown,x:what,c:flaky,c:NOBODY,l:lichessuser')").await?;
        p.reload().await?;
        p.wait(".hero h1").await?;
        let settled = p
            .until_js(
                15,
                "localStorage.getItem('recent_players') === 'c:flaky,l:LichessUser'",
            )
            .await;
        run.check(
            settled,
            format!(
                "recent: saved names are checked again, gone and closed ones drop off ({:?})",
                recent().await
            ),
        );
        let shown = p
            .eval("[...document.querySelectorAll('.rp')].map(e => e.firstChild.textContent).join(',')")
            .await?;
        run.check(
            shown.as_str() == Some("flaky,LichessUser"),
            format!("recent: the home page shows the checked list ({shown})"),
        );
        // Searching a closed account: its games still show, but it isn't kept.
        search("shutdown").await?;
        p.wait(".game:not(.skeleton)").await?;
        run.check(
            p.wait_for(".profile", "account closed", 10).await,
            "a closed account says so",
        );
        home().await?;
        p.sleep(500).await;
        run.check(
            !recent().await.contains("hutdown"),
            format!(
                "recent: a closed account isn't listed ({:?})",
                recent().await
            ),
        );
        let errors: Vec<String> = p
            .errors()
            .into_iter()
            .filter(|e| !e.contains("503") && !e.contains("404"))
            .collect();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    run.finish().await;
    Ok(())
}

/// What the puzzle board shows (changes when a new puzzle comes up).
async fn board(p: &Tab) -> String {
    p.eval("[...document.querySelectorAll('.puzzles .board svg use')].map(e => e.getAttribute('href') + e.getAttribute('transform')).join()")
        .await
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

/// Moves on the board in the game against Stockfish.
async fn played(p: &e2e::Tab) -> u64 {
    p.eval("+document.querySelector('.pz-main')?.dataset.moves || 0")
        .await
        .ok()
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
}

/// Waits up to 30 s for at least `n` moves in the game against Stockfish.
async fn wait_moves(p: &e2e::Tab, n: u64) -> bool {
    for _ in 0..60 {
        if played(p).await >= n {
            return true;
        }
        p.sleep(500).await;
    }
    false
}
