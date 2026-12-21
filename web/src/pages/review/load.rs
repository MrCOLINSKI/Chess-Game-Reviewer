//! Fetching the game to review: from the loaded game list, chess.com, Lichess or a PGN.
use super::*;

#[derive(Clone)]
pub struct Player {
    pub name: String,
    pub rating: Option<u32>,
}

impl Player {
    pub(super) fn label(&self) -> String {
        match self.rating {
            Some(r) => format!("{} ({r})", self.name),
            None => self.name.clone(),
        }
    }
}

#[derive(Clone)]
pub struct ReviewData {
    pub game: Arc<Game>,
    pub white: Player,
    pub black: Player,
    pub user_color: Option<Color>,
    pub subtitle: String,
    pub link: Option<String>,
}

pub(super) async fn load_game(
    site: Site,
    user: &str,
    year: u32,
    month: u32,
    id: &str,
) -> Result<ReviewData, api::ApiError> {
    let find = |list: Arc<Vec<review_core::chesscom::GameSummary>>| {
        list.iter().find(|g| game_id(&g.game.url) == id).cloned()
    };
    let m = match site {
        Site::ChessCom => Month {
            year,
            month,
            url: month_url(user, year, month),
        },
        Site::Lichess => review_core::lichess::month(user, year, month),
    };
    // Opened from the game list: the list is already loaded.
    let cached = (!user.is_empty())
        .then(|| api::cached_games(site, &m, user))
        .flatten()
        .and_then(find);
    let s = match (cached, site) {
        (Some(s), _) => Some(s),
        (None, Site::ChessCom) => find(api::games(site, &m, user).await?),
        // Lichess serves any game by id.
        (None, Site::Lichess) => {
            let g = api::lichess_game(id).await?;
            review_core::chesscom::summarize(vec![g], user)
                .into_iter()
                .next()
        }
    }
    .ok_or_else(|| {
        api::ApiError::fatal("That game couldn\u{2019}t be found in this player\u{2019}s archive.")
    })?;
    let game = pgn::parse(&s.game.pgn)
        .map_err(|e| api::ApiError::fatal(format!("Couldn\u{2019}t read this game: {e}")))?;
    Ok(ReviewData {
        white: Player {
            name: s.game.white.username.clone(),
            rating: Some(s.game.white.rating),
        },
        black: Player {
            name: s.game.black.username.clone(),
            rating: Some(s.game.black.rating),
        },
        user_color: Some(if s.user_is_white {
            Color::White
        } else {
            Color::Black
        }),
        subtitle: s.subtitle(&format_date(s.game.end_time)),
        // Only a web link becomes an "Open on" button.
        link: Some(s.game.url.clone()).filter(|u| u.starts_with("https://")),
        game: Arc::new(game),
    })
}
