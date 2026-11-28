//! chess.com public API (https://api.chess.com/pub) JSON models.
use serde::Deserialize;

pub const API: &str = "https://api.chess.com/pub";

pub fn archives_url(username: &str) -> String {
    format!("{API}/player/{}/games/archives", clean_username(username))
}

pub fn profile_url(username: &str) -> String {
    format!("{API}/player/{}", clean_username(username))
}

/// Normalise user input to a chess.com username (lowercase). Accepts "@name"
/// and pasted profile URLs. Returns "" when the input can't be a username.
pub fn clean_username(input: &str) -> String {
    let t = input.trim();
    let t = t.split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    let t = if t.contains('/') {
        // Only profile URLs (".../member/<name>" or ".../player/<name>") carry a username.
        let parts: Vec<&str> = t.split('/').collect();
        match parts.iter().position(|p| p.eq_ignore_ascii_case("member") || p.eq_ignore_ascii_case("player")) {
            Some(i) => parts.get(i + 1).copied().unwrap_or(""),
            None => "",
        }
    } else {
        t
    };
    let t = t.trim_start_matches('@');
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return String::new();
    }
    t.to_ascii_lowercase()
}

#[derive(Debug, Deserialize)]
pub struct Archives {
    pub archives: Vec<String>,
}

/// One month entry, e.g. url ".../games/2024/05" -> (2024, 5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Month {
    pub year: u32,
    pub month: u32,
    pub url: String,
}

impl Month {
    pub fn label(&self) -> String {
        const N: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        format!("{} {}", N.get(self.month as usize - 1).unwrap_or(&"?"), self.year)
    }
}

/// Newest month first.
pub fn parse_archives(json: &str) -> Result<Vec<Month>, String> {
    let a: Archives = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut months: Vec<Month> = a
        .archives
        .into_iter()
        .filter_map(|url| {
            let mut parts = url.trim_end_matches('/').rsplit('/');
            let month = parts.next()?.parse().ok()?;
            let year = parts.next()?.parse().ok()?;
            if !(1..=12).contains(&month) {
                return None;
            }
            Some(Month { year, month, url })
        })
        .collect();
    months.sort_by(|a, b| (b.year, b.month).cmp(&(a.year, a.month)));
    Ok(months)
}

#[derive(Debug, Deserialize, Clone)]
pub struct Player {
    pub username: String,
    #[serde(default)]
    pub rating: u32,
    #[serde(default)]
    pub result: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct ApiGame {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub pgn: String,
    #[serde(default)]
    pub time_control: String,
    #[serde(default)]
    pub end_time: i64,
    #[serde(default)]
    pub rated: bool,
    #[serde(default)]
    pub time_class: String,
    #[serde(default)]
    pub rules: String,
    pub white: Player,
    pub black: Player,
}

#[derive(Debug, Deserialize)]
struct GamesResp {
    games: Vec<ApiGame>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Win,
    Loss,
    Draw,
}

#[derive(Debug, Clone)]
pub struct GameSummary {
    pub game: ApiGame,
    pub user_is_white: bool,
    pub outcome: Outcome,
    pub reviewable: bool,
}

impl GameSummary {
    pub fn opponent(&self) -> &Player {
        if self.user_is_white { &self.game.black } else { &self.game.white }
    }
    pub fn me(&self) -> &Player {
        if self.user_is_white { &self.game.white } else { &self.game.black }
    }
    /// How the game ended, from the result codes.
    pub fn ending(&self) -> &'static str {
        let w = self.game.white.result.as_str();
        let b = self.game.black.result.as_str();
        let code = if w == "win" { b } else if b == "win" { w } else { w };
        match code {
            "checkmated" => "checkmate",
            "resigned" => "resignation",
            "timeout" => "time",
            "abandoned" => "abandonment",
            "agreed" => "agreement",
            "repetition" => "repetition",
            "stalemate" => "stalemate",
            "insufficient" => "insufficient material",
            "50move" => "50-move rule",
            "timevsinsufficient" => "timeout vs insufficient",
            _ => "",
        }
    }
    /// "10 min", "3|2", "1 day"...
    pub fn time_label(&self) -> String {
        let tc = &self.game.time_control;
        if let Some(d) = tc.strip_prefix("1/") {
            let secs: u64 = d.parse().unwrap_or(0);
            let days = (secs / 86400).max(1);
            return format!("{days} day{}", if days == 1 { "" } else { "s" });
        }
        let mut it = tc.split('+');
        let base: u64 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let inc: u64 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let base_str = if base >= 60 && base % 60 == 0 { format!("{}", base / 60) } else if base >= 60 { format!("{:.1}", base as f64 / 60.0) } else { format!("{base}s") };
        if inc > 0 { format!("{base_str}|{inc}") } else if base >= 60 { format!("{base_str} min") } else { base_str }
    }
}

fn outcome_for(p: &Player, other: &Player) -> Outcome {
    if p.result == "win" {
        Outcome::Win
    } else if other.result == "win" {
        Outcome::Loss
    } else {
        Outcome::Draw
    }
}

/// Parse a monthly games response; newest game first.
pub fn parse_games(json: &str, username: &str) -> Result<Vec<GameSummary>, String> {
    let r: GamesResp = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let user = clean_username(username);
    let mut out: Vec<GameSummary> = r
        .games
        .into_iter()
        .map(|g| {
            let user_is_white = g.white.username.eq_ignore_ascii_case(&user)
                || !g.black.username.eq_ignore_ascii_case(&user);
            let outcome = if user_is_white { outcome_for(&g.white, &g.black) } else { outcome_for(&g.black, &g.white) };
            let reviewable = (g.rules == "chess" || g.rules == "chess960" || g.rules.is_empty()) && !g.pgn.is_empty();
            GameSummary { game: g, user_is_white, outcome, reviewable }
        })
        .collect();
    out.sort_by(|a, b| b.game.end_time.cmp(&a.game.end_time));
    Ok(out)
}

#[derive(Debug, Deserialize, Clone, Default)]
pub struct Profile {
    #[serde(default)]
    pub avatar: Option<String>,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

pub fn parse_profile(json: &str) -> Option<Profile> {
    serde_json::from_str(json).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn username_cleanup() {
        assert_eq!(clean_username("  Hikaru "), "hikaru");
        assert_eq!(clean_username("@MagnusCarlsen"), "magnuscarlsen");
        assert_eq!(clean_username("https://www.chess.com/member/Some_User-1/"), "some_user-1");
        assert_eq!(clean_username("https://www.chess.com/member/testuser?tab=games"), "testuser");
        assert_eq!(clean_username("https://www.chess.com/game/live/1001"), "");
        assert_eq!(clean_username("Hikaru Nakamura"), "");
        assert_eq!(clean_username("test%20user"), "");
        assert_eq!(clean_username(""), "");
        assert_eq!(archives_url("Bob"), "https://api.chess.com/pub/player/bob/games/archives");
    }

    #[test]
    fn archives_sorted_newest_first() {
        let m = parse_archives(r#"{"archives":["https://api.chess.com/pub/player/x/games/2023/12","https://api.chess.com/pub/player/x/games/2024/02","bad"]}"#).unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].year, m[0].month), (2024, 2));
        assert_eq!(m[0].label(), "Feb 2024");
        assert!(parse_archives("{}").is_err());
    }

    #[test]
    fn games_outcome_and_side() {
        let j = r#"{"games":[
          {"url":"u1","pgn":"1. e4","time_control":"600","end_time":10,"rated":true,"time_class":"rapid","rules":"chess",
           "white":{"username":"Alice","rating":1500,"result":"win"},"black":{"username":"bob","rating":1400,"result":"resigned"}},
          {"url":"u2","pgn":"1. e4","time_control":"180+2","end_time":20,"rules":"chess",
           "white":{"username":"carl","rating":1500,"result":"agreed"},"black":{"username":"alice","rating":1400,"result":"agreed"}},
          {"url":"u3","pgn":"x","time_control":"1/86400","end_time":5,"rules":"crazyhouse",
           "white":{"username":"alice","rating":1500,"result":"checkmated"},"black":{"username":"z","rating":1,"result":"win"}}
        ]}"#;
        let g = parse_games(j, "ALICE").unwrap();
        assert_eq!(g[0].game.url, "u2");
        assert!(!g[0].user_is_white);
        assert_eq!(g[0].outcome, Outcome::Draw);
        assert_eq!(g[0].time_label(), "3|2");
        assert_eq!(g[1].outcome, Outcome::Win);
        assert_eq!(g[1].ending(), "resignation");
        assert_eq!(g[1].time_label(), "10 min");
        assert_eq!(g[2].outcome, Outcome::Loss);
        assert!(!g[2].reviewable);
        assert_eq!(g[2].time_label(), "1 day");
        assert_eq!(g[2].ending(), "checkmate");
    }
}
