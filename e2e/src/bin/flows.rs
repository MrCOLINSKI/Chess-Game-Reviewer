//! User flows: promotion (tap, drag, keyboard), a game against Stockfish played to the end
//! and reviewed, a course drilled with a wrong move, puzzle hints and solutions, Back and
//! Forward across pages, the dark theme kept, and the review driven by the keyboard.
//! Usage: cargo run -p e2e --bin flows -- [baseUrl]
use e2e::{Reply, Run, Tab};

/// The same puzzle set for every band.
fn puzzles(p: &Tab, set: &'static str) {
    p.route(move |u| {
        (u.contains("/puzzles/") && u.contains(".txt"))
            .then(|| Reply::Fake(200, "text/plain", set.into()))
    });
}

/// The ply of the current move in a review (-1: none).
async fn ply(p: &Tab) -> i64 {
    p.eval("Number(document.querySelector('.mv.current')?.dataset.ply ?? 0)")
        .await
        .ok()
        .and_then(|v| v.as_i64())
        .unwrap_or(-1)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut run = Run::start("http://127.0.0.1:8080/").await?;
    let base = run.base.clone();

    // Promotion against Stockfish: tapping, dragging and the keyboard all open the picker,
    // the piece picked is the one played, and Escape cancels.
    {
        let p = run.tab(390, 844).await?;
        // White to move, a pawn on b7 and b8 empty.
        const SEED: &str = "w;400;a2a4 b7b5 a4b5 a7a6 b5a6 c8b7 a6b7 b8c6;";
        let seed = format!("localStorage.setItem('play_game', {})", e2e::js_str(SEED));
        p.goto(&base).await?;
        p.wait(".hero h1").await?;
        p.eval(&seed).await?;
        p.hash("#/play").await?;
        let scope = ".play .pz-main";
        // Plays b7-b8 by `how`, picks `piece` and checks the move list says so.
        for (how, piece, san) in [
            ("tap", "Knight", "b8=N"),
            ("drag", "Rook", "b8=R"),
            ("keyboard", "Bishop", "b8=B"),
        ] {
            p.wait(".play .board-hit").await?;
            p.until_js(
                10,
                "document.querySelector('.pz-main')?.dataset.moves === '8'",
            )
            .await;
            match how {
                "tap" => p.play(scope, "b7b8", false).await?,
                "drag" => p.drag(scope, "b7", "b8", false).await?,
                _ => {
                    // The cursor starts on e2: three left and five up to b7, pick it up,
                    // one up and put it down.
                    p.eval("document.querySelector('.play .board-hit').focus()")
                        .await?;
                    for k in ["ArrowLeft"; 3].into_iter().chain(["ArrowUp"; 5]) {
                        p.press(k).await?;
                    }
                    p.press("Enter").await?;
                    p.press("ArrowUp").await?;
                    p.press("Enter").await?;
                }
            }
            let shown =
                p.wait_for(".promo .promo-pick", "", 5).await && p.count(".promo-pick").await == 4;
            run.check(shown, format!("{how}: promoting shows the four pieces"));
            if how == "keyboard" {
                let at = |name: &str| {
                    format!("document.activeElement?.matches('.promo-pick[aria-label={name}]') === true")
                };
                run.check(
                    p.until_js(5, &at("Queen")).await,
                    "keyboard: the picker takes focus, queen first",
                );
                // Escape puts the pawn back; then again, stepping down to the bishop.
                p.press("Escape").await?;
                run.check(
                    p.until_js(5, "!document.querySelector('.promo')").await
                        && p.exists(".pz-main[data-moves=\"8\"]", "").await,
                    "Escape closes the picker without a move",
                );
                // Focus is back on the board, its cursor on b8.
                run.check(
                    p.until_js(
                        5,
                        "document.activeElement?.matches('.play .board-hit') === true",
                    )
                    .await,
                    "focus goes back to the board",
                );
                for k in ["ArrowDown", "Enter", "ArrowUp", "Enter"] {
                    p.press(k).await?;
                }
                p.until_js(5, &at("Queen")).await;
                p.press("ArrowDown").await?;
                p.press("ArrowDown").await?;
                p.until_js(5, &at("Bishop")).await;
                p.press("Enter").await?;
            } else {
                p.click(&format!(".promo-pick[aria-label={piece}]"), "")
                    .await?;
            }
            let ok = p.wait_for(".pl-moves", san, 5).await;
            run.check(
                ok,
                format!(
                    "{how}: the {piece} picked is played ({})",
                    p.text(".pl-moves").await
                ),
            );
            // Wait for Stockfish's reply (it saves the game), then start again from the seed.
            p.until_js(
                30,
                "document.querySelector('.pz-main')?.dataset.moves === '10'",
            )
            .await;
            p.eval(&seed).await?;
            p.reload().await?;
        }
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Puzzle hints: the first rings the piece, the second shows the move; the solution
    // plays the line out.
    {
        const PUZZLE: &str = "e2eP1\t6k1/2P2p1p/1P4p1/4qp2/5R1P/1Q4K1/6P1/2r5 w - - 9 39\tb6b7 c1c3 b3c3 e5c3\t1191\tcrushing endgame fork short\n";
        let p = run.tab(1280, 860).await?;
        puzzles(&p, PUZZLE);
        p.goto(&format!("{base}#/puzzles")).await?;
        p.wait(".puzzles .board-hit").await?;
        p.wait_for(".pz-main[data-step=\"1\"]", "", 10).await;
        p.click(".pz-tool", "Hint").await?;
        run.check(
            p.wait_for(".sq-hint", "", 5).await && p.exists(".pz-tool", "Show move").await,
            "first hint rings the piece to move",
        );
        p.click(".pz-tool", "Show move").await?;
        run.check(
            p.wait_for(".pz-tool[disabled]", "Hint used", 5).await,
            "second hint shows the move and uses the hint up",
        );
        p.click(".pz-tool", "Solution").await?;
        run.check(
            p.until_js(
                15,
                "document.querySelector('.pz-main')?.dataset.step === '4'",
            )
            .await,
            format!(
                "the solution plays the line to the end ({})",
                p.text(".pz-bubble").await
            ),
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // A puzzle won by promoting to a knight: it asks which piece, and only the knight solves it.
    {
        const PUZZLE: &str = "e2eN1\t7k/p3P3/1p2rN1p/3p4/5K2/P4P1P/2r5/3R4 b - - 2 38\te6f6 f4e5 h8g7 e7e8n\t1191\tpromotion underPromotion\n";
        for (piece, bubble, what) in [
            (
                "Queen",
                ".pz-main[data-step=\"3\"]",
                "a queen doesn't solve it",
            ),
            (
                "Knight",
                ".pz-main[data-step=\"4\"]",
                "the knight solves it",
            ),
        ] {
            let p = run.tab(390, 844).await?;
            puzzles(&p, PUZZLE);
            p.goto(&format!("{base}#/puzzles")).await?;
            p.wait(".pz-main[data-step=\"1\"]").await?;
            p.play(".puzzles .pz-main", "f4e5", false).await?;
            p.wait(".pz-main[data-step=\"3\"]").await?;
            p.play(".puzzles .pz-main", "e7e8", false).await?;
            run.check(
                p.wait_for(".promo-pick", "", 5).await && p.count(".promo-pick").await == 4,
                "a puzzle promotion asks which piece",
            );
            p.click(&format!(".promo-pick[aria-label={piece}]"), "")
                .await?;
            // A wrong piece stays at the same step and offers another try.
            let retry = piece == "Knight" || p.wait_for(".pz-tool, .btn", "Retry", 5).await;
            run.check(p.wait_for(bubble, "", 5).await && retry, what);
            let errors = p.errors();
            run.check(errors.is_empty(), format!("no page errors {errors:?}"));
        }
    }

    // The review plays out the better line for a blunder, then goes back to the game.
    {
        const PGN: &str = "1. e4 e5 2. Nf3 d6 3. Bc4 Bg4 4. Nc3 g6 5. h3 Bh5 6. Nxe5 Bxd1 7. Bxf7+ Ke7 8. Nd5# 1-0";
        let p = run.tab(1280, 860).await?;
        p.init_script(&format!(
            "sessionStorage.setItem('pgn', {})",
            e2e::js_str(PGN)
        ))
        .await?;
        p.goto(&format!("{base}#/pgn")).await?;
        run.check(
            p.wait_for(".km", "Bxd1", 60).await,
            "the summary lists the blunder as a key moment",
        );
        p.click(".km", "Bxd1").await?;
        run.check(
            p.wait_for(".eline-why", "winning chances", 5).await,
            format!("it says what it cost ({})", p.text(".eline-why").await),
        );
        p.click(".eline-btn", "Better line").await?;
        run.check(
            p.until(20, || async { p.count(".eline-mv:not(.start)").await >= 3 })
                .await,
            "the better line plays out move by move",
        );
        p.click(".eline .btn", "Back to the game").await?;
        run.check(
            p.wait_for(".eline-btn", "Better line", 5).await
                && p.text(".mv.current").await.contains("Bxd1"),
            "going back returns to the same move",
        );
        // The move already on the board closes the line too.
        p.click(".eline-btn", "Better line").await?;
        p.wait(".eline.on").await?;
        p.click(".mv.current", "").await?;
        run.check(
            p.until_js(5, "!document.querySelector('.eline.on')").await,
            "tapping the current move goes back to the game",
        );
        // A key moment far down the page brings the board back into view.
        p.eval("window.scrollTo(0, document.body.scrollHeight)")
            .await?;
        p.click(".km", "Bxd1").await?;
        run.check(
            p.until_js(
                5,
                "document.querySelector('.review .board').getBoundingClientRect().top >= 40",
            )
            .await,
            "a key moment shows the board",
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // A line opened while the review is still going doesn't wait for it to finish.
    {
        const PGN: &str = "1. e4 e5 2. f4 exf4 3. Bc4 Qh4+ 4. Kf1 b5 5. Bxb5 Nf6 6. Nf3 Qh6 7. d3 Nh5 8. Nh4 Qg5 9. Nf5 c6 10. g4 Nf6 11. Rg1 cxb5 12. h4 Qg6 13. h5 Qg5 14. Qf3 Ng8 15. Bxf4 Qf6 16. Nc3 Bc5 17. Nd5 Qxb2 18. Bd6 Bxg1 19. e5 Qxa1+ 20. Ke2 Na6 21. Nxg7+ Kd8 22. Qf6+ Nxf6 23. Be7# 1-0";
        let p = run.tab(1280, 860).await?;
        p.init_script(&format!(
            "localStorage.setItem('depth', '18'); sessionStorage.setItem('pgn', {})",
            e2e::js_str(PGN)
        ))
        .await?;
        p.goto(&format!("{base}#/pgn")).await?;
        p.wait_for(".km", "", 60).await;
        // The last mistake or blunder: the review gets to it last.
        p.eval("[...document.querySelectorAll('.km')].filter(k => /Blunder|Mistake|Miss/.test(k.title)).pop()?.click()")
            .await?;
        p.wait(".eline-btn").await?;
        p.eval("document.querySelector('.eline-btn').click()")
            .await?;
        run.check(
            p.until(30, || async { p.count(".eline-mv:not(.start)").await >= 3 })
                .await
                && p.exists(".ptext", "Refining").await,
            format!(
                "a line comes ahead of the rest of the review ({})",
                p.text(".ptext").await
            ),
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Retrying a mistake on a phone held sideways: the task sits beside the board, and each
    // promotion is judged for the piece picked.
    {
        const PGN: &str = "[White \"You\"]\n[SetUp \"1\"]\n[FEN \"7k/1P4pp/8/8/8/2n5/6PP/6K1 w - - 0 40\"]\n\n40. b8=N Nb5 41. h3 *";
        let p = run.tab(844, 390).await?;
        p.init_script(&format!(
            "sessionStorage.setItem('pgn', {})",
            e2e::js_str(PGN)
        ))
        .await?;
        p.goto(&format!("{base}#/pgn")).await?;
        p.wait_for(".retry-open", "", 60).await;
        p.click(".retry-open", "").await?;
        run.check(
            p.wait_for(".pz-bubble", "You played 40. b8=N, a miss.", 5)
                .await,
            format!("the move is named ({})", p.text(".pz-bubble").await),
        );
        run.check(
            p.until_js(5, "(() => { const b = document.querySelector('.retry .pz-bubble').getBoundingClientRect(); return b.top >= 0 && b.bottom <= innerHeight; })()")
                .await,
            "the task is on screen beside the board",
        );
        for (piece, says) in [
            ("Knight", "the game move"),
            ("Bishop", "Not quite"),
            ("Rook", "Best move|Good move"),
        ] {
            p.play(".retry", "b7b8", false).await?;
            p.wait(".promo-pick").await?;
            p.click(&format!(".promo-pick[aria-label={piece}]"), "")
                .await?;
            let ok = p
                .until(20, || async {
                    let t = p.text(".pz-bubble").await;
                    says.split('|').any(|s| t.contains(s))
                })
                .await;
            run.check(ok, format!("{piece}: {}", p.text(".pz-bubble").await));
            if piece != "Rook" {
                p.click(".pz-retry", "").await?;
            }
        }
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Play to the end: a saved game one move from mate (the player has Black), mate, then
    // review it.
    {
        let p = run.tab(1280, 860).await?;
        p.init_script(
            "if (!sessionStorage.seeded) { sessionStorage.seeded = 1; \
             localStorage.setItem('play_game', 'b;400;f2f3 e7e5 g2g4;'); }",
        )
        .await?;
        p.goto(&format!("{base}#/play")).await?;
        p.wait(".play .board-hit").await?;
        p.play(".play .pz-main", "d8h4", true).await?;
        run.check(
            p.wait_for(".pl-status", "Checkmate. You win!", 10).await,
            format!("mate ends the game ({})", p.text(".pl-status").await),
        );
        p.click(".pl-review", "Review this game").await?;
        run.check(
            p.wait_for(".review .board svg", "", 20).await
                && p.wait_for(".review", "Game vs Stockfish", 5).await,
            "the finished game opens in the review",
        );
        run.check(
            p.until(10, || async { p.count(".mv").await == 4 }).await,
            format!("with all four moves ({})", p.count(".mv").await),
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // A course from memory: a wrong move isn't played and counts once; a second wrong try
    // brings the hint; the right move goes on.
    {
        let p = run.tab(390, 844).await?;
        p.goto(&format!("{base}#/learn/italian/0/drill")).await?;
        p.wait(".lesson .board-hit").await?;
        let scope = ".lesson";
        p.until_js(10, "!!document.querySelector('.crs-stage.active')")
            .await;
        p.play(scope, "a2a3", false).await?;
        run.check(
            p.wait_for(".crs-mistakes", "1 mistake", 5).await,
            format!("a wrong move counts ({})", p.text(".crs-mistakes").await),
        );
        p.play(scope, "h2h3", false).await?;
        run.check(
            p.wait_for(".crs-toolbar .pz-tool[disabled]", "Hint", 5)
                .await
                && p.text(".crs-mistakes").await.contains("1 mistake"),
            "a second wrong try shows the hint, still one mistake",
        );
        // Dragged this time. Pieces that don't move are never redrawn (it made them flash).
        p.eval("(() => { window.keep = [...document.querySelectorAll('.board-face use')]; })()")
            .await?;
        p.drag(scope, "e2", "e4", false).await?;
        run.check(
            p.wait_for(".crs-toolbar .pz-tool:not([disabled])", "Hint", 10)
                .await,
            "the right move goes on",
        );
        run.check(
            p.until_js(5, "(() => { const at = [...document.querySelectorAll('.board-face use')].map(e => e.getAttribute('transform')); return at.length === 32 && new Set(at).size === 32 && keep.filter(e => e.isConnected).length === 30 && !document.querySelector('.drag-ghost'); })()").await,
            "only the moved pieces were redrawn",
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Back and Forward move between pages, and each page shows again.
    {
        let p = run.tab(1280, 860).await?;
        p.mock_chesscom();
        p.goto(&base).await?;
        p.wait(".hero h1").await?;
        p.click("a[href^=\"#/\"]", "Puzzles").await?;
        p.wait(".puzzles .board svg").await?;
        p.click("a[href^=\"#/\"]", "Openings").await?;
        // The list it was on comes back too, not just the page.
        p.click(".chip", "All openings").await?;
        p.wait(".op-grid").await?;
        p.hash("#/u/testuser").await?;
        p.wait(".game:not(.skeleton)").await?;
        let steps = [
            ("history.back()", "#/openings", ".op-grid"),
            ("history.back()", "#/puzzles", ".puzzles .board svg"),
            ("history.back()", "", ".hero h1"),
            ("history.forward()", "#/puzzles", ".puzzles .board svg"),
            ("history.forward()", "#/openings", ".op-grid"),
            ("history.forward()", "#/u/testuser", ".game:not(.skeleton)"),
        ];
        for (go, hash, ready) in steps {
            p.eval(go).await?;
            let want = format!("location.hash === {}", e2e::js_str(hash));
            let ok = p.until_js(10, &want).await && p.wait_for(ready, "", 15).await;
            run.check(ok, format!("{go} shows {hash}"));
        }
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // Dark theme: picked on the profile page, kept across a reload, back to auto.
    {
        let p = run.tab(390, 844).await?;
        p.goto(&format!("{base}#/account")).await?;
        p.click(".acct-appearance .site-opt", "Dark").await?;
        // A dark page: the theme set and the background near black.
        let dark = "document.documentElement.dataset.theme === 'dark' && getComputedStyle(document.body).backgroundColor.match(/\\d+/g).slice(0, 3).every(c => +c < 60)";
        run.check(p.until_js(5, dark).await, "dark theme applies");
        p.reload().await?;
        p.wait(".acct-appearance").await?;
        run.check(
            p.until_js(5, dark).await && p.local("theme").await.as_deref() == Some("dark"),
            "dark theme kept after a reload",
        );
        p.click(".acct-appearance .site-opt", "Auto").await?;
        run.check(
            p.until_js(5, "!document.documentElement.dataset.theme")
                .await
                && p.local("theme").await.is_none(),
            "auto clears it",
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    // The review by keyboard: Home and End, arrows, and the board follows.
    {
        let p = run.tab(1280, 860).await?;
        p.goto(&base).await?;
        p.wait(".hero h1").await?;
        p.eval("sessionStorage.setItem('pgn', '[White \"A\"]\\n[Black \"B\"]\\n[Result \"1-0\"]\\n\\n1. e4 e5 2. Bc4 Nc6 3. Qh5 Nf6 4. Qxf7# 1-0')").await?;
        p.hash("#/pgn").await?;
        p.wait(".review .board svg").await?;
        p.until(10, || async { p.count(".mv").await == 7 }).await;
        let board = || p.eval("document.querySelector('.review .board')?.innerHTML ?? ''");
        p.press("End").await?;
        let end = p.until(5, || async { ply(&p).await == 7 }).await;
        let last = board().await?;
        run.check(
            end,
            format!("End goes to the last move ({})", ply(&p).await),
        );
        p.press("Home").await?;
        let home = p.until(5, || async { ply(&p).await <= 0 }).await;
        run.check(
            home && board().await? != last,
            format!("Home goes to the start ({})", ply(&p).await),
        );
        p.press("ArrowRight").await?;
        p.press("ArrowRight").await?;
        run.check(
            p.until(5, || async { ply(&p).await == 2 }).await,
            format!("ArrowRight steps forward ({})", ply(&p).await),
        );
        p.press("ArrowLeft").await?;
        run.check(
            p.until(5, || async { ply(&p).await == 1 }).await,
            format!("ArrowLeft steps back ({})", ply(&p).await),
        );
        let errors = p.errors();
        run.check(errors.is_empty(), format!("no page errors {errors:?}"));
    }

    run.finish().await;
    Ok(())
}
