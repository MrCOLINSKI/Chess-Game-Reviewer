//! Openings trainer: browse every named line of the book (Lichess `chess-openings`, CC0),
//! step through it, or practise it against the board.

mod book;
mod browse;
mod game;
mod line;
mod rows;
mod trainer;

pub use book::{mark_learned, popularity, practised_count};
pub use browse::Openings;
pub use line::Opening;
pub use rows::CourseLines;

/// What to say when a move tried in practice isn't this line's but is played in another:
/// `name` is the opening it leads to, empty when there is none.
pub fn also_book(name: &str) -> String {
    let which = if name.is_empty() {
        String::new()
    } else {
        format!(" ({name})")
    };
    format!("Also a book move{which}, but not in this line. Try again.")
}
