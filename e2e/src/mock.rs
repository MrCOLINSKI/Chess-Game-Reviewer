//! Fake chess.com and Lichess APIs with a handful of known games.
use crate::{Reply, Tab};
use serde_json::{json, Value};

const OPERA: &str = r#"[Event "Live Chess"]
[Site "Chess.com"]
[White "testuser"]
[Black "Duke_Karl"]
[Result "1-0"]
[WhiteElo "1850"]
[BlackElo "1790"]

1. e4 {[%clk 0:09:58]} 1... e5 2. Nf3 d6 3. d4 Bg4 4. dxe5 Bxf3 5. Qxf3 dxe5 6. Bc4 Nf6 7. Qb3 Qe7 8. Nc3 c6 9. Bg5 b5 10. Nxb5 cxb5 11. Bxb5+ Nbd7 12. O-O-O Rd8 13. Rxd7 Rxd7 14. Rd1 Qe6 15. Bxd7+ Nxd7 16. Qb8+ Nxb8 17. Rd8# 1-0"#;

const SCHOLAR: &str = r#"[White "foo"]
[Black "testuser"]
[Result "1-0"]

1. e4 e5 2. Bc4 Nc6 3. Qh5 Nf6 4. Qxf7# 1-0"#;

const FOOLS: &str = r#"[White "bar"]
[Black "testuser"]
[Result "0-1"]

1. f3 e5 2. g4 Qh4# 0-1"#;

fn chesscom_games() -> Value {
    #[allow(clippy::too_many_arguments)]
    fn g(
        id: u32,
        pgn: &str,
        white: &str,
        black: &str,
        wr: &str,
        br: &str,
        tc: &str,
        class: &str,
        end: u64,
        rules: &str,
    ) -> Value {
        json!({
            "url": format!("https://www.chess.com/game/live/{id}"), "pgn": pgn, "time_control": tc,
            "end_time": end, "rated": true, "time_class": class, "rules": rules,
            "white": { "username": white, "rating": 1500, "result": wr },
            "black": { "username": black, "rating": 1450, "result": br },
        })
    }
    json!({ "games": [
        g(1001, OPERA, "testuser", "Duke_Karl", "win", "checkmated", "600", "rapid", 1730000000, "chess"),
        g(1002, SCHOLAR, "foo", "testuser", "win", "checkmated", "180+2", "blitz", 1730100000, "chess"),
        g(1003, FOOLS, "bar", "TestUser", "checkmated", "win", "60", "bullet", 1730200000, "chess"),
        g(1004, "[Variant \"Crazyhouse\"]\n1. e4", "testuser", "zed", "win", "resigned", "180", "blitz", 1730300000, "crazyhouse"),
        g(1005, "[White \"testuser\"]\n[Black \"ghost\"]\n[Result \"1-0\"]\n\n1-0", "testuser", "ghost", "win", "abandoned", "600", "rapid", 1730050000, "chess"),
    ]})
}

/// chess.com: "nobody" doesn't exist, "emptyuser" has no games, everyone else has five
/// games in 2024/10 and none in 2024/09.
pub fn chesscom(url: &str) -> Option<Reply> {
    let path = url.strip_prefix("https://api.chess.com")?;
    let player = path.split("/player/").nth(1).unwrap_or("");
    let user = player.split('/').next().unwrap_or("");
    let not_found = || Reply::Fake(404, "application/json", json!({}).to_string());
    Some(if user == "nobody" {
        Reply::Fake(
            404,
            "application/json",
            json!({ "code": 0, "message": "not found" }).to_string(),
        )
    } else if path.ends_with("/games/archives") {
        if user == "emptyuser" {
            Reply::json(&json!({ "archives": [] }))
        } else {
            Reply::json(&json!({ "archives": [
                format!("https://api.chess.com/pub/player/{user}/games/2024/09"),
                format!("https://api.chess.com/pub/player/{user}/games/2024/10"),
            ]}))
        }
    } else if path.ends_with("/games/2024/10") {
        Reply::json(&chesscom_games())
    } else if path.ends_with("/games/2024/09") {
        Reply::json(&json!({ "games": [] }))
    } else if !player.is_empty() && !player.contains('/') {
        Reply::json(&json!({ "username": user, "avatar": null }))
    } else {
        not_found()
    })
}

fn lichess_games() -> Vec<Value> {
    #[allow(clippy::too_many_arguments)]
    fn g(
        id: &str,
        pgn: &str,
        white: &str,
        black: &str,
        winner: &str,
        status: &str,
        speed: &str,
        at: u64,
        variant: &str,
    ) -> Value {
        json!({
            "id": id, "rated": true, "variant": variant, "speed": speed, "perf": speed,
            "createdAt": at - 600000, "lastMoveAt": at, "status": status,
            "players": {
                "white": { "user": { "name": white, "id": white.to_lowercase() }, "rating": 1720 },
                "black": { "user": { "name": black, "id": black.to_lowercase() }, "rating": 1690 },
            },
            "winner": winner, "pgn": pgn, "clock": { "initial": 300, "increment": 3, "totalTime": 420 },
        })
    }
    vec![
        g(
            "OperaGm1",
            OPERA,
            "LichessUser",
            "Duke_Karl",
            "white",
            "mate",
            "blitz",
            1730200000000,
            "standard",
        ),
        g(
            "Scholar1",
            SCHOLAR,
            "foo",
            "LichessUser",
            "white",
            "mate",
            "rapid",
            1730100000000,
            "standard",
        ),
        g(
            "Fools001",
            FOOLS,
            "bar",
            "LichessUser",
            "black",
            "mate",
            "classical",
            1730000000000,
            "standard",
        ),
        g(
            "Zh000001",
            "[Variant \"Crazyhouse\"]\n1. e4",
            "LichessUser",
            "zed",
            "white",
            "resign",
            "blitz",
            1729900000000,
            "crazyhouse",
        ),
    ]
}

fn param(url: &str, name: &str) -> Option<u64> {
    let q = url.split_once('?')?.1;
    q.split('&')
        .find_map(|kv| kv.strip_prefix(&format!("{name}=")))?
        .parse()
        .ok()
}

/// Lichess: user profile, NDJSON game export (with since/until) and single-game export.
pub fn lichess(url: &str) -> Option<Reply> {
    let path = url.strip_prefix("https://lichess.org")?;
    let path_only = path.split('?').next().unwrap_or("");
    Some(if path_only.starts_with("/api/user/nobody") {
        Reply::Fake(404, "application/json", "{}".into())
    } else if path_only.starts_with("/api/user/") {
        Reply::json(
            &json!({ "id": "lichessuser", "username": "LichessUser", "createdAt": 1725321600000u64, "title": "FM" }),
        )
    } else if path_only.starts_with("/api/games/user/") {
        let since = param(url, "since").unwrap_or(0);
        let until = param(url, "until").unwrap_or(u64::MAX);
        let body: String = lichess_games()
            .into_iter()
            .filter(|g| (since..=until).contains(&g["lastMoveAt"].as_u64().unwrap_or(0)))
            .map(|g| g.to_string() + "\n")
            .collect();
        Reply::Fake(200, "application/x-ndjson", body)
    } else if let Some(id) = path_only.strip_prefix("/game/export/") {
        match lichess_games().into_iter().find(|g| g["id"] == id) {
            Some(g) => Reply::json(&g),
            None => Reply::Fake(404, "text/plain", "Not found".into()),
        }
    } else {
        Reply::Fake(404, "application/json", "{}".into())
    })
}

impl Tab {
    pub fn mock_chesscom(&self) {
        self.route(chesscom);
    }
    pub fn mock_lichess(&self) {
        self.route(lichess);
    }
}
