//! Plain-English notes on opening moves, and the book's alternatives at a position.
use crate::book::{lines, Line};
use shakmaty::{Chess, Color, Move, Position, Role, Square};

fn piece_name(r: Role) -> &'static str {
    match r {
        Role::Pawn => "pawn",
        Role::Knight => "knight",
        Role::Bishop => "bishop",
        Role::Rook => "rook",
        Role::Queen => "queen",
        Role::King => "king",
    }
}

/// What `mv` (played from `before`) does, in a sentence. `next` is the book's reply,
/// used to spot a pawn or piece being offered; `gambit` marks gambit lines.
pub fn move_note(before: &Chess, mv: &Move, next: Option<&Move>, gambit: bool) -> String {
    let after = before.clone().play(*mv).ok();
    let check = after.as_ref().is_some_and(|p| p.is_check());
    let to = mv.to();
    let sq = to.to_string();
    let role = mv.role();
    // Does the reply take what just moved?
    let offered = !mv.is_capture() && next.is_some_and(|n| n.is_capture() && n.to() == to);
    let first_move_of_piece = mv.from().is_some_and(|f| {
        let home = if before.turn() == Color::White { 0 } else { 7 };
        f.rank() as u32 == home
    });

    let mut s = if mv.is_castle() {
        "Castles: the king tucks away and a rook joins the game.".to_string()
    } else if let Some(cap) = mv.capture() {
        format!("Takes the {} on {sq}.", piece_name(cap))
    } else if mv.is_promotion() {
        "Promotes the pawn.".to_string()
    } else {
        match role {
            Role::Pawn => {
                let f = to.file().char();
                let central = matches!(sq.as_str(), "d4" | "e4" | "d5" | "e5");
                if central {
                    "Grabs a share of the centre.".into()
                } else if matches!(sq.as_str(), "c4" | "c5" | "f4" | "f5") {
                    "Hits the centre from the side.".into()
                } else if matches!(sq.as_str(), "g3" | "b3" | "g6" | "b6") {
                    "Makes room to fianchetto the bishop.".into()
                } else if matches!(f, 'a' | 'b' | 'g' | 'h') {
                    "Gains space on the wing.".into()
                } else if matches!(f, 'd' | 'e') {
                    "Supports the centre and opens a path for a bishop.".into()
                } else {
                    "Supports the centre.".into()
                }
            }
            Role::Knight if first_move_of_piece => {
                if matches!(sq.as_str(), "c3" | "f3" | "c6" | "f6") {
                    "Develops the knight toward the centre.".into()
                } else {
                    "Develops the knight.".into()
                }
            }
            Role::Knight => "Moves the knight again.".into(),
            Role::Bishop if matches!(sq.as_str(), "g2" | "b2" | "g7" | "b7") => {
                "Fianchettoes the bishop onto the long diagonal.".into()
            }
            Role::Bishop if first_move_of_piece => "Develops the bishop.".into(),
            Role::Bishop => "Moves the bishop again.".into(),
            Role::Queen if before.fullmoves().get() <= 5 => "Brings the queen out early.".into(),
            Role::Queen => "Moves the queen.".into(),
            Role::Rook => "Brings the rook into play.".into(),
            Role::King => "Moves the king.".into(),
        }
    };
    // Taking something cheaper where the reply takes back: giving material on purpose.
    let sacrifice = mv.capture().is_some_and(|c| value(c) < value(role))
        && next.is_some_and(|n| n.is_capture() && n.to() == to);
    if sacrifice {
        s.push_str(&format!(
            " A {} sacrifice: it can be taken back.",
            piece_name(role)
        ));
    }
    if !mv.is_capture() && !offered {
        if let Some(after) = &after {
            if let Some(extra) = pressure(after, to, role) {
                s.push(' ');
                s.push_str(&extra);
            }
        }
    }
    if offered {
        s.push_str(if gambit && role == Role::Pawn {
            " It can be taken: this is the gambit, a pawn for time."
        } else {
            " It can be taken straight away."
        });
    }
    if check {
        s.push_str(" Check!");
    }
    s
}

fn value(r: Role) -> u32 {
    match r {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 100,
    }
}

/// What the piece that just landed on `at` now presses on: a pin, an attacked
/// piece, or the weak f7/f2 pawn. `after` has the opponent to move.
fn pressure(after: &Chess, at: Square, role: Role) -> Option<String> {
    let board = after.board();
    let us = !after.turn();
    let enemy = |sq: Square| board.piece_at(sq).filter(|p| p.color != us);
    // Pins: a slider looking through one enemy piece at a more valuable one.
    let dirs: &[(i32, i32)] = match role {
        Role::Bishop => &[(1, 1), (1, -1), (-1, 1), (-1, -1)],
        Role::Rook => &[(1, 0), (-1, 0), (0, 1), (0, -1)],
        Role::Queen => &[
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
        ],
        _ => &[],
    };
    for &(df, dr) in dirs {
        let mut hits = Vec::new();
        let (mut f, mut r) = (at.file() as i32 + df, at.rank() as i32 + dr);
        while (0..8).contains(&f) && (0..8).contains(&r) && hits.len() < 2 {
            let sq = Square::new((r * 8 + f) as u32);
            if let Some(p) = board.piece_at(sq) {
                hits.push((sq, p));
            }
            f += df;
            r += dr;
        }
        if let [(s1, p1), (_, p2)] = hits[..] {
            if p1.color != us
                && p2.color != us
                && p1.role != Role::King
                && value(p2.role) >= 5
                && value(p2.role) > value(p1.role)
            {
                return Some(format!(
                    "Pins the {} on {s1} to the {}.",
                    piece_name(p1.role),
                    piece_name(p2.role)
                ));
            }
        }
    }
    let attacked =
        shakmaty::attacks::attacks(at, shakmaty::Piece { color: us, role }, board.occupied());
    // A piece (not a pawn) now under attack, biggest first.
    if let Some((sq, p)) = attacked
        .into_iter()
        .filter_map(|sq| enemy(sq).map(|p| (sq, p)))
        .filter(|(_, p)| !matches!(p.role, Role::Pawn | Role::King))
        .max_by_key(|(_, p)| value(p.role))
    {
        return Some(format!("Attacks the {} on {sq}.", piece_name(p.role)));
    }
    let weak = if us == Color::White {
        Square::F7
    } else {
        Square::F2
    };
    if !(attacked.contains(weak) && enemy(weak).is_some_and(|p| p.role == Role::Pawn)) {
        return None;
    }
    let defenders = board.attacks_to(weak, !us, board.occupied());
    let king_only = defenders.count() == 1
        && defenders
            .into_iter()
            .all(|sq| board.role_at(sq) == Some(Role::King));
    Some(if king_only {
        format!("Eyes the weak {weak} pawn, guarded only by the king.")
    } else {
        format!("Eyes the {weak} pawn.")
    })
}

/// Whether `moves` begins with `prefix`.
fn starts_with<S: AsRef<str>>(moves: &[&str], prefix: &[S]) -> bool {
    moves.len() >= prefix.len() && moves.iter().zip(prefix).all(|(m, p)| *m == p.as_ref())
}

/// Book moves from the position after `prefix`: each next move (SAN) with the
/// index of its main line (the shortest that plays it) and how many lines use it.
pub fn alternatives<S: AsRef<str>>(prefix: &[S]) -> Vec<(&'static str, usize, usize)> {
    let all = lines();
    let mut out: Vec<(&'static str, usize, usize)> = Vec::new();
    for (i, l) in all.iter().enumerate() {
        let Some(&next) = l.moves.get(prefix.len()) else {
            continue;
        };
        if !starts_with(&l.moves, prefix) {
            continue;
        }
        match out.iter_mut().find(|(m, _, _)| *m == next) {
            Some((_, best, n)) => {
                *n += 1;
                if l.moves.len() < all[*best].moves.len() {
                    *best = i;
                }
            }
            None => out.push((next, i, 1)),
        }
    }
    out.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(b.0)));
    out
}

/// Where a game left the opening book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deviation {
    /// The ply of the first move that isn't a book move (0 = White's first).
    pub ply: usize,
    /// Book moves there (SAN, up to three, those with the most theory first) and the main
    /// line of the first.
    pub book: Vec<&'static str>,
    pub line: usize,
}

/// The first move of `sans` played where the book had a move but not that one. `None`
/// when the game follows the book until its theory runs out (or it transposes).
pub fn left_book<S: AsRef<str>>(sans: &[S]) -> Option<Deviation> {
    for ply in 0..sans.len() {
        let alts = alternatives(&sans[..ply]);
        let &(_, line, _) = alts.first()?;
        if !alts.iter().any(|(m, _, _)| *m == sans[ply].as_ref()) {
            let book = alts.iter().take(3).map(|a| a.0).collect();
            return Some(Deviation { ply, book, line });
        }
    }
    None
}

/// The named line that best describes where `prefix` has got to (the longest named
/// line that `prefix` starts with).
pub fn named_so_far<S: AsRef<str>>(prefix: &[S]) -> Option<&'static Line> {
    lines()
        .iter()
        .filter(|l| !l.moves.is_empty() && l.moves.len() <= prefix.len())
        .filter(|l| l.moves.iter().zip(prefix).all(|(m, p)| *m == p.as_ref()))
        .max_by_key(|l| l.moves.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note_at(name: &str, ply: usize) -> String {
        let l = lines().iter().find(|l| l.name == name).unwrap();
        let (ps, ms) = l.play();
        move_note(&ps[ply], &ms[ply], ms.get(ply + 1), l.is_gambit())
    }

    #[test]
    fn notes_read_right() {
        assert_eq!(note_at("Italian Game", 0), "Grabs a share of the centre.");
        assert_eq!(
            note_at("Italian Game", 2),
            "Develops the knight toward the centre."
        );
        assert_eq!(
            note_at("Italian Game", 4),
            "Develops the bishop. Eyes the weak f7 pawn, guarded only by the king."
        );
        assert_eq!(
            note_at("Ruy Lopez", 4),
            "Develops the bishop. Attacks the knight on c6."
        );
        let bg5 = lines()
            .iter()
            .find(|l| {
                l.moves
                    .starts_with(&["d4", "d5", "c4", "e6", "Nc3", "Nf6", "Bg5"])
            })
            .unwrap();
        let (ps, ms) = bg5.play();
        assert_eq!(
            move_note(&ps[6], &ms[6], ms.get(7), false),
            "Develops the bishop. Pins the knight on f6 to the queen."
        );
        assert!(
            note_at("King's Gambit Accepted", 2).contains("this is the gambit"),
            "{}",
            note_at("King's Gambit Accepted", 2)
        );
        assert_eq!(
            note_at("King's Gambit Accepted", 3),
            "Takes the pawn on f4."
        );
        assert!(
            note_at("Italian Game: Two Knights Defense, Fried Liver Attack", 10)
                .starts_with("Takes the pawn on f7.")
        );
    }

    #[test]
    fn alternatives_after_e4_e5() {
        let alts = alternatives(&["e4", "e5"]);
        assert!(alts.iter().any(|(m, _, _)| *m == "Nf3"));
        assert!(alts.iter().any(|(m, _, _)| *m == "f4"));
        assert_eq!(alts[0].0, "Nf3", "most-played first");
        let (_, i, _) = alts.iter().find(|(m, _, _)| *m == "f4").unwrap();
        assert_eq!(lines()[*i].name, "King's Gambit");
        assert_eq!(
            named_so_far(&["e4", "e5", "Nf3", "Nc6", "Bc4"])
                .unwrap()
                .name,
            "Italian Game"
        );
    }
}

#[cfg(test)]
mod left_book_tests {
    use super::*;

    #[test]
    fn finds_the_first_move_off_book() {
        // 1. e4 e5 2. Nf3 then 2... Ke7, which no book line plays.
        let d = left_book(&["e4", "e5", "Nf3", "Ke7", "Bc4"]).unwrap();
        assert_eq!(d.ply, 3);
        assert!(alternatives(&["e4", "e5", "Nf3"])
            .iter()
            .any(|a| a.0 == d.book[0]));
        assert_eq!(left_book(&["e4", "e5"]), None);
        // A first move the book doesn't know at all.
        assert_eq!(
            left_book(&["h4"]).map(|d| d.ply),
            alternatives::<&str>(&[])
                .iter()
                .all(|a| a.0 != "h4")
                .then_some(0)
        );
    }
}
