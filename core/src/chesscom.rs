//! chess.com public API (https://api.chess.com/pub) JSON models.
use serde::Deserialize;

pub const API: &str = "https://api.chess.com/pub";

pub fn archives_url(username: &str) -> String {
    format!("{API}/player/{}/games/archives", clean_username(username))
}

pub fn month_url(username: &str, year: u32, month: u32) -> String {
    format!(
        "{API}/player/{}/games/{year}/{month:02}",
        clean_username(username)
    )
}

pub fn profile_url(username: &str) -> String {
    format!("{API}/player/{}", clean_username(username))
}

/// Normalise user input to a chess.com username (lowercase). Accepts "@name"
/// and pasted profile URLs. Returns "" when the input can't be a username.
pub fn clean_username(input: &str) -> String {
    let t = input.trim();
    let t = t
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_end_matches('/');
    let t = if t.contains('/') {
        // Only profile URLs (chess.com ".../member/<name>", ".../player/<name>" and the
        // player's game archive, ".../games/archive/<name>";
        // Lichess ".../@/<name>") carry a username.
        let parts: Vec<&str> = t.split('/').collect();
        match parts.iter().position(|p| {
            ["member", "player", "archive"]
                .iter()
                .any(|k| p.eq_ignore_ascii_case(k))
                || *p == "@"
        }) {
            Some(i) => parts.get(i + 1).copied().unwrap_or(""),
            None => "",
        }
    } else {
        t
    };
    let t = t.trim_start_matches('@');
    if t.is_empty()
        || !t
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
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

pub const MONTH_ABBR: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

impl Month {
    pub fn label(&self) -> String {
        if self.year == 0 {
            return "Latest games".into();
        }
        let abbr = (self.month as usize)
            .checked_sub(1)
            .and_then(|i| MONTH_ABBR.get(i))
            .unwrap_or(&"?");
        format!("{abbr} {}", self.year)
    }
}

/// "rapid" -> "Rapid".
pub fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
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
    months.sort_by_key(|m| std::cmp::Reverse((m.year, m.month)));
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

#[derive(Deserialize)]
struct LooseGames {
    games: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Win,
    Loss,
    Draw,
    /// Called off at the start: nobody scored.
    Aborted,
}

#[derive(Debug, Clone)]
pub struct GameSummary {
    pub game: ApiGame,
    pub user_is_white: bool,
    pub outcome: Outcome,
    pub reviewable: bool,
    /// Full moves played (counted once when parsed).
    pub moves: usize,
    /// The opening the site gives the game.
    pub opening: Option<String>,
}

impl GameSummary {
    /// "Rapid · 10 min · Nov 3, 2026 · checkmate" (date supplied by the caller).
    pub fn subtitle(&self, date: &str) -> String {
        let mut parts = vec![
            capitalize(&self.game.time_class),
            self.time_label(),
            date.to_string(),
            self.ending().to_string(),
        ];
        parts.retain(|p| !p.is_empty());
        parts.join(" · ")
    }
    /// Why the game can't be reviewed: "No moves played" / "Crazyhouse isn't supported".
    pub fn unsupported_reason(&self) -> String {
        let rules = self.game.rules.as_str();
        // A variant says so even when the site sends no moves for it.
        if matches!(rules, "" | "chess" | "chess960") {
            return "No moves played".into();
        }
        // Both sites run the words together ("kingofthehill", "kingOfTheHill").
        let name = match rules.to_ascii_lowercase().as_str() {
            "kingofthehill" => "King of the Hill".into(),
            "threecheck" => "Three-check".into(),
            "racingkings" => "Racing Kings".into(),
            _ => capitalize(rules),
        };
        format!("{name} isn\u{2019}t supported")
    }
    /// How the game ended, from the result codes.
    pub fn ending(&self) -> &'static str {
        let w = self.game.white.result.as_str();
        let b = self.game.black.result.as_str();
        let code = if w == "win" { b } else { w };
        match code {
            "checkmated" => "checkmate",
            "resigned" => "resignation",
            "timeout" => "timeout",
            "abandoned" => "abandonment",
            "agreed" => "agreement",
            "repetition" => "repetition",
            "stalemate" => "stalemate",
            "insufficient" => "insufficient material",
            "50move" => "50-move rule",
            "timevsinsufficient" => "timeout vs insufficient material",
            _ => "",
        }
    }
    /// "10 min", "3|2", "1 day"...
    pub fn time_label(&self) -> String {
        let tc = self.game.time_control.trim();
        if tc.is_empty() || tc == "-" {
            return String::new();
        }
        if let Some(d) = tc.strip_prefix("1/") {
            let secs: u64 = d.parse().unwrap_or(0);
            let days = (secs / 86400).max(1);
            return format!("{days} day{}", if days == 1 { "" } else { "s" });
        }
        let mut it = tc.split('+');
        let base: u64 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let inc: u64 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let base_str = if base == 0 {
            "0".into()
        } else if base >= 60 && base.is_multiple_of(60) {
            format!("{}", base / 60)
        } else if base >= 60 {
            format!("{:.1}", base as f64 / 60.0)
        } else {
            format!("{base}s")
        };
        if inc > 0 {
            format!("{base_str}|{inc}")
        } else if base >= 60 {
            format!("{base_str} min")
        } else {
            base_str
        }
    }
}

fn outcome_for(p: &Player, other: &Player) -> Outcome {
    if p.result == "aborted" || other.result == "aborted" {
        return Outcome::Aborted;
    }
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
    let games = match serde_json::from_str::<GamesResp>(json) {
        Ok(r) => r.games,
        // One game in an unexpected shape doesn't cost the whole month.
        Err(_) => {
            let r: LooseGames = serde_json::from_str(json).map_err(|e| e.to_string())?;
            r.games
                .into_iter()
                .filter_map(|g| serde_json::from_value(g).ok())
                .collect()
        }
    };
    Ok(summarize(games, username))
}

/// The opening in a PGN's headers: Lichess's `Opening`, or the name in chess.com's `ECOUrl`
/// (which has no apostrophes; the common ones are put back).
fn opening_name(pgn: &str) -> Option<String> {
    let tag = |t: &str| {
        let v = pgn.split_once(&format!("[{t} \""))?.1.split('"').next()?;
        (!v.is_empty() && v != "?").then_some(v)
    };
    if let Some(o) = tag("Opening") {
        return Some(o.to_string());
    }
    let name = crate::book::name_from_eco_url(tag("ECOUrl")?)?;
    // The link of a game without an opening: "Undefined".
    if name == "Undefined" {
        return None;
    }
    let name = name.replacen("Ruy Lopez Opening", "Ruy Lopez", 1);
    let mut out = String::new();
    // The colon goes after the first word that ends an opening's own name.
    let mut colon = name.starts_with("Ruy Lopez ");
    let words: Vec<&str> = name.split(' ').collect();
    for (i, w) in words.iter().enumerate() {
        out.push_str(match *w {
            "Queens" => "Queen\u{2019}s",
            "Kings" => "King\u{2019}s",
            "Bishops" => "Bishop\u{2019}s",
            "Petrovs" => "Petrov\u{2019}s",
            "Alekhines" => "Alekhine\u{2019}s",
            "Birds" => "Bird\u{2019}s",
            w => w,
        });
        let Some(next) = words.get(i + 1) else { break };
        let ends = matches!(
            *w,
            "Defense" | "Opening" | "Game" | "System" | "Accepted" | "Declined"
        );
        if (colon && i == 1) || (!colon && ends) {
            out.push(':');
            colon = true;
        }
        let hyphen = matches!((*w, *next), ("Caro", "Kann") | ("Semi", "Slav"))
            || (matches!(*w, "Nimzo" | "Bogo") && *next == "Indian");
        out.push(if hyphen { '-' } else { ' ' });
    }
    Some(out)
}

/// Games won, drawn and lost (aborted ones are none of these).
pub fn record<'a>(games: impl Iterator<Item = &'a GameSummary>) -> (usize, usize, usize) {
    games.fold((0, 0, 0), |(w, d, l), g| match g.outcome {
        Outcome::Win => (w + 1, d, l),
        Outcome::Draw => (w, d + 1, l),
        Outcome::Loss => (w, d, l + 1),
        Outcome::Aborted => (w, d, l),
    })
}

/// Games as list rows from `username`'s side; newest first.
pub fn summarize(games: Vec<ApiGame>, username: &str) -> Vec<GameSummary> {
    let user = clean_username(username);
    let mut out: Vec<GameSummary> = games
        .into_iter()
        .map(|g| {
            let user_is_white = g.white.username.eq_ignore_ascii_case(&user)
                || !g.black.username.eq_ignore_ascii_case(&user);
            let outcome = if user_is_white {
                outcome_for(&g.white, &g.black)
            } else {
                outcome_for(&g.black, &g.white)
            };
            let reviewable = (g.rules == "chess" || g.rules == "chess960" || g.rules.is_empty())
                && !g.pgn.is_empty();
            let moves = crate::pgn::move_count(&g.pgn);
            let reviewable = reviewable && moves > 0;
            let opening = opening_name(&g.pgn);
            GameSummary {
                game: g,
                user_is_white,
                outcome,
                reviewable,
                moves,
                opening,
            }
        })
        .collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.game.end_time));
    out
}

#[derive(Debug, Deserialize, Clone, Default)]
pub struct Profile {
    #[serde(default)]
    pub avatar: Option<String>,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub title: Option<String>,
    /// Profile page, ".../member/MrColinski": the name as the player writes it.
    #[serde(default)]
    pub url: Option<String>,
    /// "basic", "premium", … or "closed", "closed:fair_play_violations".
    #[serde(default)]
    pub status: Option<String>,
}

impl Profile {
    /// The account is closed: the player can't be looked up any more.
    pub fn closed(&self) -> bool {
        self.status
            .as_deref()
            .is_some_and(|s| s.starts_with("closed"))
    }
}

/// chess.com's API gives the username in lower case; the profile link keeps its capitals.
pub fn parse_profile(json: &str) -> Option<Profile> {
    let mut p: Profile = serde_json::from_str(json).ok()?;
    if let Some(shown) = p
        .url
        .as_deref()
        .and_then(|u| u.trim_end_matches('/').rsplit('/').next())
    {
        if shown.eq_ignore_ascii_case(&p.username) {
            p.username = shown.to_string();
        }
    }
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aborted_and_unreadable_games() {
        let game = |white: &str, black: &str, rating: &str| {
            format!(
                r#"{{"url":"https://www.chess.com/game/live/1","pgn":"1. e4 e5 *","rules":"chess","white":{{"username":"a","rating":{rating},"result":"{white}"}},"black":{{"username":"b","rating":900,"result":"{black}"}}}}"#
            )
        };
        let month = format!(
            r#"{{"games":[{},{},{}]}}"#,
            game("aborted", "aborted", "800"),
            game("win", "resigned", "800"),
            game("win", "resigned", "null"),
        );
        let games = parse_games(&month, "a").unwrap();
        assert_eq!(games.len(), 2, "one bad game doesn't cost the month");
        assert_eq!(
            record(games.iter()),
            (1, 0, 0),
            "an aborted game is no draw"
        );
        assert!(games.iter().any(|g| g.outcome == Outcome::Aborted));
        assert!(parse_games("{}", "a").is_err());
    }

    #[test]
    fn openings_from_headers() {
        let eco = |u: &str| opening_name(&format!("[ECOUrl \"{u}\"]\n\n1. e4 e5"));
        assert_eq!(
            eco("https://www.chess.com/openings/Queens-Gambit-Declined-3.Nc3-Nf6").as_deref(),
            Some("Queen\u{2019}s Gambit Declined")
        );
        for (slug, name) in [
            (
                "Caro-Kann-Defense-Advance-Variation",
                "Caro-Kann Defense: Advance Variation",
            ),
            (
                "Ruy-Lopez-Opening-Berlin-Defense",
                "Ruy Lopez: Berlin Defense",
            ),
            (
                "Italian-Game-Two-Knights-Defense",
                "Italian Game: Two Knights Defense",
            ),
            ("Kings-Gambit", "King\u{2019}s Gambit"),
        ] {
            assert_eq!(
                eco(&format!("https://www.chess.com/openings/{slug}")).as_deref(),
                Some(name)
            );
        }
        assert_eq!(eco("https://www.chess.com/openings/Undefined"), None);
        assert_eq!(
            opening_name("[ECO \"C50\"]\n[Opening \"Italian Game\"]\n").as_deref(),
            Some("Italian Game")
        );
        assert_eq!(opening_name("[Opening \"?\"]\n1. e4"), None);
    }

    #[test]
    fn username_cleanup() {
        assert_eq!(clean_username("  Hikaru "), "hikaru");
        assert_eq!(clean_username("@MagnusCarlsen"), "magnuscarlsen");
        assert_eq!(
            clean_username("https://www.chess.com/member/Some_User-1/"),
            "some_user-1"
        );
        assert_eq!(
            clean_username("https://www.chess.com/member/testuser?tab=games"),
            "testuser"
        );
        assert_eq!(
            clean_username("https://www.chess.com/games/archive/Some_User?gameType=live"),
            "some_user"
        );
        assert_eq!(clean_username("https://www.chess.com/games/archive"), "");
        assert_eq!(clean_username("https://www.chess.com/game/live/1001"), "");
        assert_eq!(clean_username("Hikaru Nakamura"), "");
        assert_eq!(clean_username("test%20user"), "");
        assert_eq!(clean_username("name:x"), "");
        assert_eq!(clean_username(""), "");
        assert_eq!(
            archives_url("Bob"),
            "https://api.chess.com/pub/player/bob/games/archives"
        );
    }

    #[test]
    fn profile_name_keeps_its_capitals() {
        let p = parse_profile(
            r#"{"username":"mrcolinski","url":"https://www.chess.com/member/MrColinski"}"#,
        )
        .unwrap();
        assert_eq!(p.username, "MrColinski");
        // A link that isn't this player's leaves the name alone.
        let p = parse_profile(r#"{"username":"abc","url":"https://www.chess.com/member/Other"}"#)
            .unwrap();
        assert_eq!(p.username, "abc");
        assert!(!p.closed());
    }

    #[test]
    fn closed_accounts() {
        for (status, closed) in [
            ("closed", true),
            ("closed:fair_play_violations", true),
            ("premium", false),
            ("basic", false),
        ] {
            let p = parse_profile(&format!(r#"{{"username":"x","status":"{status}"}}"#)).unwrap();
            assert_eq!(p.closed(), closed, "{status}");
        }
    }

    #[test]
    fn archives_sorted_newest_first() {
        let m = parse_archives(r#"{"archives":["https://api.chess.com/pub/player/x/games/2023/12","https://api.chess.com/pub/player/x/games/2024/02","bad"]}"#).unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].year, m[0].month), (2024, 2));
        assert_eq!(m[0].label(), "Feb 2024");
        let odd = |month| {
            Month {
                year: 2024,
                month,
                url: String::new(),
            }
            .label()
        };
        assert_eq!(
            (odd(0), odd(13)),
            ("? 2024".to_string(), "? 2024".to_string())
        );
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
        assert_eq!(
            g[1].subtitle("Jan 1, 2026"),
            "Rapid · 10 min · Jan 1, 2026 · resignation"
        );
        assert_eq!(
            g[2].unsupported_reason(),
            "Crazyhouse isn\u{2019}t supported"
        );
        assert_eq!(g[1].moves, 1);
        let reason = |rules: &str, pgn: &str| {
            let mut s = g[1].clone();
            s.game.rules = rules.into();
            s.game.pgn = pgn.into();
            summarize(vec![s.game], "alice")[0].unsupported_reason()
        };
        assert_eq!(reason("chess", ""), "No moves played");
        assert_eq!(
            reason("kingOfTheHill", "1. e4"),
            "King of the Hill isn\u{2019}t supported"
        );
        assert_eq!(
            reason("threecheck", ""),
            "Three-check isn\u{2019}t supported"
        );
    }

    #[test]
    fn time_labels_and_endings() {
        let game = |tc: &str, w: &str, b: &str| {
            let j = format!(
                r#"{{"games":[{{"url":"u","pgn":"1. e4","time_control":"{tc}","end_time":1,"rules":"chess",
                 "white":{{"username":"a","rating":1,"result":"{w}"}},"black":{{"username":"b","rating":1,"result":"{b}"}}}}]}}"#
            );
            parse_games(&j, "a").unwrap().remove(0)
        };
        assert_eq!(game("", "win", "timeout").time_label(), "");
        assert_eq!(game("0+1", "win", "timeout").time_label(), "0|1");
        assert_eq!(game("30", "win", "timeout").time_label(), "30s");
        assert_eq!(game("90+1", "win", "timeout").time_label(), "1.5|1");
        assert_eq!(game("60", "win", "timeout").ending(), "timeout");
        assert_eq!(
            game("60", "timevsinsufficient", "timevsinsufficient").ending(),
            "timeout vs insufficient material"
        );
        assert_eq!(game("", "win", "timeout").subtitle(""), "timeout");
    }
}
