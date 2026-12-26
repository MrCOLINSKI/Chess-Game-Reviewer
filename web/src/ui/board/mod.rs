//! The chess board: piece sets, the drawn board and graph (`svg`), and the playable board (`play`).
mod patch;
mod play;
mod svg;
use leptos::prelude::*;
pub use play::{choose_move, close_promotion, double_tap_guard, PlayBoard};
use review_core::review::Class;
use shakmaty::{Chess, Color, Position, Role};
use std::fmt::Write;
pub use svg::{board_svg, graph_svg};

/// Piece sets: (stored key, label, sprite). Each sprite defines "wk" … "bp" in a 40-unit square.
pub const PIECE_SETS: [(&str, &str, &str); 4] = [
    ("merida", "Merida", include_str!("pieces/merida.svg")),
    ("celtic", "Celtic", include_str!("pieces/celtic.svg")),
    ("kosal", "Kosal", include_str!("pieces/kosal.svg")),
    ("classic", "Classic", include_str!("pieces/classic.svg")),
];

/// The piece set picked on this device (Merida unless another was chosen).
pub fn piece_set() -> &'static str {
    let saved = crate::util::store_get("pieces").unwrap_or_default();
    PIECE_SETS
        .iter()
        .find(|(k, _, _)| *k == saved)
        .map_or(PIECE_SETS[0].0, |(k, _, _)| k)
}

pub fn sprite(set: &str) -> &'static str {
    PIECE_SETS
        .iter()
        .find(|(k, _, _)| *k == set)
        .map_or(PIECE_SETS[0].2, |(_, _, s)| s)
}

/// The piece set shown everywhere; changing it redraws every board.
#[derive(Clone, Copy)]
pub struct Pieces(pub RwSignal<&'static str>);
const SQ: f64 = 40.0;

pub struct BoardState<'a> {
    pub pos: &'a Chess,
    pub flipped: bool,
    pub last: Option<(u8, u8)>,
    pub badge: Option<(u8, Class)>,
    pub arrow: Option<(u8, u8)>,
    /// Animate the last move's piece sliding in from its origin square.
    pub slide: bool,
    /// Picked-up piece and where it can go (puzzles).
    pub selected: Option<u8>,
    pub targets: &'a [u8],
    /// Puzzle feedback: a tick (true) or cross (false) badge on a square.
    pub verdict: Option<(u8, bool)>,
    /// Piece being dragged: drawn faded on its square.
    pub lifted: Option<u8>,
    /// Puzzle hint: a bold ring on the piece that moves.
    pub hint: Option<u8>,
    /// A move queued for when it's your turn (from, to).
    pub premove: Option<(u8, u8)>,
}

fn xy(sq: u8, flipped: bool) -> (f64, f64) {
    let file = (sq % 8) as f64;
    let rank = (sq / 8) as f64;
    if flipped {
        ((7.0 - file) * SQ, rank * SQ)
    } else {
        (file * SQ, (7.0 - rank) * SQ)
    }
}

fn square(o: &mut String, x: f64, y: f64, attrs: &str) {
    let _ = write!(
        o,
        r#"<rect x="{x}" y="{y}" width="{SQ}" height="{SQ}" {attrs}/>"#
    );
}

fn piece_id(color: Color, role: Role) -> String {
    format!(
        "{}{}",
        if color == Color::White { 'w' } else { 'b' },
        role.char()
    )
}

/// Squares the piece on `from` can move to.
pub fn targets(pos: &Chess, from: u8) -> Vec<u8> {
    pos.legal_moves()
        .iter()
        .map(review_core::pgn::move_squares)
        .filter(|&(f, _)| f == from)
        .map(|(_, t)| t)
        .collect()
}

/// Sprite id of the piece on `sq` ("wN"), if any.
pub fn piece_id_at(pos: &Chess, sq: u8) -> Option<String> {
    pos.board()
        .piece_at(shakmaty::Square::new(sq as u32))
        .map(|p| piece_id(p.color, p.role))
}

/// Squares the piece on `from` could go to once the opponent has moved: its moves on an
/// empty board (pawns: pushes and captures; kings: castling from the home square).
pub fn premove_targets(pos: &Chess, from: u8) -> Vec<u8> {
    use shakmaty::{attacks, Bitboard, Square};
    let sq = Square::new(from as u32);
    let Some(piece) = pos.board().piece_at(sq) else {
        return Vec::new();
    };
    let mut bb = match piece.role {
        Role::Pawn => {
            let mut b = attacks::pawn_attacks(piece.color, sq);
            let (step, home): (i32, u8) = if piece.color == Color::White {
                (8, 1)
            } else {
                (-8, 6)
            };
            let one = from as i32 + step;
            if (0..64).contains(&one) {
                b.add(Square::new(one as u32));
                if from / 8 == home {
                    b.add(Square::new((one + step) as u32));
                }
            }
            b
        }
        _ => attacks::attacks(sq, piece, Bitboard::EMPTY),
    };
    if piece.role == Role::King {
        let home = if piece.color == Color::White { 4 } else { 60 };
        let rights = pos.castles().castling_rights();
        if from == home {
            for (rook, to) in [(home + 3, home + 2), (home - 4, home - 2)] {
                if rights.contains(Square::new(rook as u32)) {
                    bb.add(Square::new(to as u32));
                }
            }
        }
    }
    bb.into_iter().map(|s| s as u8).collect()
}
