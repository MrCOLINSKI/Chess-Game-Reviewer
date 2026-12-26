//! Lichess API (https://lichess.org/api) game export, mapped onto the chess.com
//! models so the game list and review screens work the same for both sites.
use crate::chesscom::{ApiGame, GameSummary, Month, Player};
use serde::Deserialize;

pub const SITE: &str = "https://lichess.org";
/// Games fetched for the "Latest games" entry.
pub const LATEST: u32 = 100;
/// Cap per month (Lichess streams ~20 games a second to anonymous clients).
const MONTH_MAX: u32 = 500;
const EXPORT_FLAGS: &str = "pgnInJson=true&clocks=false&evals=false&opening=true&literate=false";

/// The game id in a pasted Lichess game link ("lichess.org/q7ZvsdUF", ".../q7ZvsdUFabcd/black").
pub fn game_id_in(input: &str) -> Option<String> {
    let rest = input.trim().split("lichess.org/").nth(1)?;
    let seg = rest.split(['/', '?', '#']).next()?;
    // Site pages that happen to look like ids.
    const PAGES: [&str; 6] = [
        "training", "practice", "analysis", "streamer", "tutorial", "schedule",
    ];
    let ok = (seg.len() == 8 || seg.len() == 12)
        && seg.chars().all(|c| c.is_ascii_alphanumeric())
        && !PAGES.contains(&seg.to_ascii_lowercase().as_str());
    ok.then(|| seg[..8].to_string())
}

pub fn user_url(name: &str) -> String {
    format!("{SITE}/api/user/{name}")
}

/// One game by id, as JSON.
pub fn game_url(id: &str) -> String {
    format!("{SITE}/game/export/{id}?{EXPORT_FLAGS}")
}

fn games_url(name: &str, extra: &str) -> String {
    format!("{SITE}/api/games/user/{name}?{EXPORT_FLAGS}&{extra}")
}

/// Unix milliseconds at 00:00 UTC on the first of the month.
pub fn month_start_ms(year: u32, month: u32) -> i64 {
    // Days from 1970-01-01 to year-month-01 (Howard Hinnant's days_from_civil).
    let (y, m) = (year as i64 - (month <= 2) as i64, month as i64);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * 86_400_000
}

/// The "Latest games" entry: shown first, `year == 0`.
pub fn latest(name: &str) -> Month {
    Month {
        year: 0,
        month: 0,
        url: games_url(name, &format!("max={LATEST}")),
    }
}

/// The address of a player's very latest game: a small request to see if there's a new one.
pub fn newest_url(name: &str) -> String {
    games_url(name, "max=1")
}

pub fn month(name: &str, year: u32, month: u32) -> Month {
    if year == 0 {
        return latest(name);
    }
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let url = games_url(
        name,
        &format!(
            "since={}&until={}&max={MONTH_MAX}",
            month_start_ms(year, month),
            month_start_ms(ny, nm) - 1
        ),
    );
    Month { year, month, url }
}

/// The part of a month played since `since_ms`: checking for new games needn't download the
/// whole month again (Lichess streams about 20 games a second).
pub fn month_since(name: &str, year: u32, month: u32, since_ms: i64) -> Month {
    let mut m = self::month(name, year, month);
    let start = month_start_ms(year, month);
    if since_ms > start {
        m.url = m
            .url
            .replace(&format!("since={start}&"), &format!("since={since_ms}&"));
    }
    m
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct User {
    #[serde(default)]
    pub username: String,
    #[serde(default, rename = "createdAt")]
    pub created_at: i64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub disabled: bool,
}

pub fn parse_user(json: &str) -> Option<User> {
    serde_json::from_str(json).ok()
}

/// "Latest games", then every month from now back to the account's creation.
pub fn months(name: &str, created_ms: i64, now_year: u32, now_month: u32) -> Vec<Month> {
    let mut out = vec![latest(name)];
    let created_days = created_ms.div_euclid(86_400_000);
    let (mut y, mut m) = (now_year, now_month);
    while y >= 1970 && month_start_ms(y, m) / 86_400_000 + 31 > created_days {
        out.push(month(name, y, m));
        if m == 1 {
            y -= 1;
            m = 12;
        } else {
            m -= 1;
        }
    }
    out
}

#[derive(Debug, Deserialize)]
struct LUser {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct LPlayer {
    #[serde(default)]
    user: Option<LUser>,
    #[serde(default)]
    rating: Option<u32>,
    #[serde(default, rename = "aiLevel")]
    ai_level: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct LPlayers {
    white: LPlayer,
    black: LPlayer,
}

#[derive(Debug, Deserialize)]
struct LClock {
    #[serde(default)]
    initial: u32,
    #[serde(default)]
    increment: u32,
}

#[derive(Debug, Deserialize)]
struct LGame {
    id: String,
    #[serde(default)]
    variant: String,
    #[serde(default)]
    speed: String,
    #[serde(default, rename = "lastMoveAt")]
    last_move_at: i64,
    #[serde(default, rename = "createdAt")]
    created_at: i64,
    #[serde(default)]
    status: String,
    #[serde(default)]
    winner: Option<String>,
    players: LPlayers,
    #[serde(default)]
    clock: Option<LClock>,
    #[serde(default, rename = "daysPerTurn")]
    days_per_turn: Option<u32>,
    #[serde(default)]
    pgn: String,
}

fn player(p: &LPlayer, result: &str) -> Player {
    let username = match (&p.user, p.ai_level) {
        (Some(u), _) if !u.name.is_empty() => u.name.clone(),
        (_, Some(l)) => format!("Stockfish level {l}"),
        _ => "Anonymous".into(),
    };
    Player {
        username,
        rating: p.rating.unwrap_or(0),
        result: result.into(),
    }
}

/// Lichess's status as chess.com's result code for the side that didn't win.
fn loss_code(status: &str) -> &'static str {
    match status {
        "mate" => "checkmated",
        "resign" => "resigned",
        "outoftime" => "timeout",
        "timeout" | "noStart" | "cheat" => "abandoned",
        _ => "lose",
    }
}

fn draw_code(status: &str) -> &'static str {
    match status {
        "stalemate" => "stalemate",
        "insufficientMaterialClaim" => "insufficient",
        "aborted" | "noStart" => "aborted",
        // Flagged with nothing left to mate with.
        "outoftime" => "timevsinsufficient",
        // Lichess says only "draw" for agreement, repetition and the 50-move rule alike.
        _ => "draw",
    }
}

fn convert(g: LGame) -> ApiGame {
    let (w, b) = match g.winner.as_deref() {
        Some("white") => ("win", loss_code(&g.status)),
        Some("black") => (loss_code(&g.status), "win"),
        _ => (draw_code(&g.status), draw_code(&g.status)),
    };
    let time_control = match (&g.clock, g.days_per_turn) {
        (Some(c), _) => format!("{}+{}", c.initial, c.increment),
        (None, Some(d)) => format!("1/{}", d as u64 * 86_400),
        _ => String::new(),
    };
    let time_class = match g.speed.as_str() {
        "ultraBullet" | "bullet" => "bullet",
        "blitz" => "blitz",
        "rapid" => "rapid",
        "classical" => "classical",
        "correspondence" => "daily",
        s => s,
    }
    .to_string();
    // From-position games carry their FEN in the PGN, which the parser reads.
    let rules = match g.variant.as_str() {
        "standard" | "fromPosition" | "" => "chess",
        "chess960" => "chess960",
        v => v,
    }
    .to_string();
    let end = if g.last_move_at > 0 {
        g.last_move_at
    } else {
        g.created_at
    };
    ApiGame {
        url: format!("{SITE}/{}", g.id),
        pgn: g.pgn,
        time_control,
        end_time: end / 1000,
        time_class,
        rules,
        white: player(&g.players.white, w),
        black: player(&g.players.black, b),
    }
}

/// One game as `/game/export` returns it.
pub fn parse_game(json: &str) -> Option<ApiGame> {
    serde_json::from_str::<LGame>(json).ok().map(convert)
}

/// A user's games as NDJSON (one game per line), as `parse_games` summaries; newest first.
/// A game that can't be read is left out rather than losing the whole list; it's an error
/// only when nothing can be read.
pub fn parse_games(ndjson: &str, username: &str) -> Result<Vec<GameSummary>, String> {
    let mut games = Vec::new();
    let mut first_error = None;
    for line in ndjson.lines().filter(|l| !l.trim().is_empty()) {
        match serde_json::from_str::<LGame>(line) {
            Ok(g) => games.push(convert(g)),
            Err(e) => {
                first_error.get_or_insert_with(|| e.to_string());
            }
        }
    }
    match first_error {
        Some(e) if games.is_empty() => Err(e),
        _ => Ok(crate::chesscom::summarize(games, username)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = r#"{"id":"q7ZvsdUF","rated":true,"variant":"standard","speed":"blitz","perf":"blitz","createdAt":1514505150384,"lastMoveAt":1514505592843,"status":"mate","players":{"white":{"user":{"name":"Lance5500","id":"lance5500"},"rating":2389,"ratingDiff":4},"black":{"user":{"name":"TryingHard87","id":"tryinghard87"},"rating":2498,"ratingDiff":-4}},"winner":"white","moves":"e4 e5","pgn":"[Event \"Rated Blitz game\"]\n[White \"Lance5500\"]\n[Black \"TryingHard87\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0\n","clock":{"initial":300,"increment":3,"totalTime":420}}"#;

    #[test]
    fn maps_a_game() {
        let ndjson = format!(
            "{LINE}\n{}\n",
            LINE.replace("q7ZvsdUF", "abcd1234")
                .replace(r#""winner":"white","#, "")
                .replace(r#""status":"mate""#, r#""status":"stalemate""#)
        );
        let gs = parse_games(&ndjson, "tryinghard87").unwrap();
        assert_eq!(gs.len(), 2);
        let g = &gs[0];
        assert_eq!(g.game.url, "https://lichess.org/q7ZvsdUF");
        assert!(!g.user_is_white && g.reviewable && g.moves == 4);
        assert_eq!(g.outcome, crate::chesscom::Outcome::Loss);
        assert_eq!(g.ending(), "checkmate");
        assert_eq!(g.time_label(), "5|3");
        assert_eq!(g.game.time_class, "blitz");
        assert_eq!(gs[1].outcome, crate::chesscom::Outcome::Draw);
        assert_eq!(gs[1].ending(), "stalemate");
        let drawn = |status: &str| {
            let line = LINE
                .replace(r#""winner":"white","#, "")
                .replace(r#""status":"mate""#, &format!(r#""status":"{status}""#));
            parse_games(&line, "x").unwrap().remove(0)
        };
        assert_eq!(
            drawn("outoftime").ending(),
            "timeout vs insufficient material"
        );
        assert_eq!(drawn("draw").ending(), "");
        assert_eq!(drawn("draw").outcome, crate::chesscom::Outcome::Draw);
        let ai = LINE.replace(r#""black":{"user":{"name":"TryingHard87","id":"tryinghard87"},"rating":2498,"ratingDiff":-4}"#, r#""black":{"aiLevel":3}"#);
        assert_eq!(parse_game(&ai).unwrap().black.username, "Stockfish level 3");
        let zh = LINE.replace(r#""variant":"standard""#, r#""variant":"crazyhouse""#);
        assert!(!parse_games(&zh, "x").unwrap()[0].reviewable);
        // One unreadable game doesn't lose the others; nothing readable is an error.
        let mixed = format!("{LINE}\n{{\"id\":5}}\n");
        assert_eq!(parse_games(&mixed, "x").unwrap().len(), 1);
        assert!(parse_games("{\"id\":5}\n", "x").is_err());
        assert!(parse_games("", "x").unwrap().is_empty());
    }

    #[test]
    fn game_links() {
        assert_eq!(
            game_id_in("https://lichess.org/q7ZvsdUF").as_deref(),
            Some("q7ZvsdUF")
        );
        assert_eq!(
            game_id_in("lichess.org/q7ZvsdUFab12/black#3").as_deref(),
            Some("q7ZvsdUF")
        );
        assert_eq!(game_id_in("https://lichess.org/@/DrNykterstein"), None);
        assert_eq!(game_id_in("https://lichess.org/training"), None);
        assert_eq!(
            crate::chesscom::clean_username("https://lichess.org/@/DrNykterstein"),
            "drnykterstein"
        );
    }

    #[test]
    fn months_back_to_signup() {
        assert_eq!(month_start_ms(1970, 1), 0);
        assert_eq!(month_start_ms(2024, 3), 1_709_251_200_000);
        // Joined 15 Oct 2024: Latest, Dec, Nov, Oct.
        let ms = months("bob", month_start_ms(2024, 10) + 14 * 86_400_000, 2024, 12);
        let ym: Vec<(u32, u32)> = ms.iter().map(|m| (m.year, m.month)).collect();
        assert_eq!(ym, vec![(0, 0), (2024, 12), (2024, 11), (2024, 10)]);
        assert!(
            ms[1].url.contains("since=1733011200000") && ms[1].url.contains("until=1735689599999")
        );
        // Checking for new games: only the end of the month, never before its start.
        assert!(month_since("bob", 2024, 12, 1_734_000_000_000)
            .url
            .contains("since=1734000000000&until=1735689599999"));
        assert_eq!(month_since("bob", 2024, 12, 5), month("bob", 2024, 12));
        let u =
            parse_user(r#"{"id":"bob","username":"Bob","createdAt":1700000000000,"title":"FM"}"#)
                .unwrap();
        assert_eq!(
            (u.username.as_str(), u.title.as_deref()),
            ("Bob", Some("FM"))
        );
    }
}
