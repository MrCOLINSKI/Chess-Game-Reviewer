//! Openings trainer: browse every named line of the book (Lichess `chess-openings`, CC0),
//! step through it, or practise it against the board.

mod book;
mod browse;
mod game;
mod line;
mod rows;
mod trainer;

pub use book::{mark_learned, practised_count};
pub use browse::Openings;
pub use line::Opening;
