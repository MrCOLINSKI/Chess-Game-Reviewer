//! Plain-English notes on opening moves, and the book's alternatives at a position.
use crate::book::{lines, Book};
use shakmaty::san::San;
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
/// used to spot a pawn or piece being offered; `gambit` marks the named moves of
/// gambit lines.
pub fn move_note(before: &Chess, mv: &Move, next: Option<&Move>, gambit: bool) -> String {
    let after = before.clone().play(*mv).ok();
    let us = before.turn();
    let to = mv.to();
    let role = mv.role();
    let captured = mv.capture();
    // The reply takes what just moved: what that costs once every recapture is in.
    let loss = after
        .as_ref()
        .filter(|_| next.is_some_and(|n| n.is_capture() && n.to() == to))
        .map(|p| takes_on(p, to));

    let mut s = if mv.is_castle() {
        "Castles: the king tucks away and a rook joins the game.".to_string()
    } else if mv.is_en_passant() {
        "Takes the pawn en passant.".to_string()
    } else if let Some(cap) = captured {
        format!("Takes the {} on {to}.", piece_name(cap))
    } else if mv.is_promotion() {
        String::new()
    } else {
        quiet_note(before, mv, to, role)
    };
    if let Some(p) = mv.promotion() {
        if !s.is_empty() {
            s.push(' ');
        }
        s.push_str(&format!("Promotes to a {}.", piece_name(p)));
    }
    match (loss, captured) {
        // Taking something cheaper where the reply takes back for good, so not a trade.
        (Some(l), Some(c)) if l > value(c) as i32 && role != Role::Pawn => s.push_str(&format!(
            " It can be taken back: a {} for a {}.",
            piece_name(role),
            piece_name(c)
        )),
        (Some(l), None) => {
            let down = after.as_ref().is_some_and(|p| material(p, us) - l < 0);
            s.push_str(if gambit && role == Role::Pawn && down {
                " It can be taken: this is the gambit, a pawn for time."
            } else if l > 0 {
                " It can be taken straight away."
            } else if next.is_some_and(|n| value(n.role()) == value(role)) {
                " It offers a trade."
            } else {
                " It can be taken, and taken back."
            });
        }
        (None, None) => {
            if let Some(extra) = after.as_ref().and_then(|p| pressure(p, to, role)) {
                s.push(' ');
                s.push_str(&extra);
            }
        }
        _ => {}
    }
    if let Some(p) = &after {
        if p.is_checkmate() {
            s.push_str(" Checkmate!");
        } else if p.is_check() {
            s.push_str(" Check!");
        }
    }
    s
}

/// The sentence for a move that takes nothing.
fn quiet_note(before: &Chess, mv: &Move, to: Square, role: Role) -> String {
    let us = before.turn();
    let board = before.board();
    // Ranks counted from the mover's side, 0 being the back rank.
    let rank = |sq: Square| {
        let r = sq.rank() as u32;
        if us == Color::White {
            r
        } else {
            7 - r
        }
    };
    let from = mv.from().unwrap_or(to);
    let file = |sq: Square| sq.file().char();
    // Whether the mover's bishop is still on its first square, on this file.
    let bishop_home = |f: char| {
        board
            .by_color(us)
            .into_iter()
            .any(|sq| rank(sq) == 0 && file(sq) == f && board.role_at(sq) == Some(Role::Bishop))
    };
    let home = rank(from) == 0;
    let text = match role {
        Role::Pawn => {
            let first = rank(from) == 1;
            let n = rank(to);
            // The bishop this pawn's move lets out, and whether it goes to b2/g2 (b7/g7).
            let lets_out = match file(to) {
                'd' | 'b' => bishop_home('c'),
                'e' | 'g' => bishop_home('f'),
                _ => false,
            };
            match (file(to), n) {
                ('d' | 'e', 3) => "Grabs a share of the centre.",
                ('d' | 'e', 2) if first && lets_out => {
                    "Supports the centre and opens a path for a bishop."
                }
                ('d' | 'e' | 'c' | 'f', 2) => "Supports the centre.",
                ('d' | 'e', 4) => "Gains space in the centre.",
                ('c' | 'f', 3) => "Hits the centre from the side.",
                ('b' | 'g', 2) if lets_out => "Makes room to fianchetto the bishop.",
                ('a' | 'b' | 'g' | 'h', 2) => {
                    let covers = shakmaty::attacks::pawn_attacks(us, to)
                        .into_iter()
                        .map(|sq| sq.to_string())
                        .collect::<Vec<_>>()
                        .join(" and ");
                    return format!("Covers {covers}.");
                }
                ('a' | 'b' | 'g' | 'h', _) => "Gains space on the wing.",
                _ => "Pushes the pawn on.",
            }
        }
        Role::Knight if home && matches!(file(from), 'b' | 'g') => {
            if rank(to) == 2 && matches!(file(to), 'c' | 'f') {
                "Develops the knight towards the centre."
            } else {
                "Develops the knight."
            }
        }
        Role::Knight => "Moves the knight again.",
        Role::Bishop if rank(to) == 1 && matches!(file(to), 'b' | 'g') => {
            "Fianchettoes the bishop onto the long diagonal."
        }
        Role::Bishop if home && matches!(file(from), 'c' | 'f') => "Develops the bishop.",
        Role::Bishop => "Moves the bishop again.",
        Role::Queen if home && before.fullmoves().get() <= 5 => "Brings the queen out early.",
        Role::Queen => "Moves the queen.",
        Role::Rook if home => "Brings the rook into play.",
        Role::Rook => "Moves the rook.",
        Role::King => "Moves the king.",
    };
    text.to_string()
}

/// What the side to move wins by taking on `sq`, each side taking back with its cheapest
/// piece as long as that pays.
fn takes_on(pos: &Chess, sq: Square) -> i32 {
    let Some(m) = pos
        .capture_moves()
        .into_iter()
        .filter(|m| m.to() == sq)
        .min_by_key(|m| value(m.role()))
    else {
        return 0;
    };
    let won = m.capture().map_or(0, |c| value(c) as i32);
    let mut next = pos.clone();
    next.play_unchecked(m);
    (won - takes_on(&next, sq)).max(0)
}

/// Pieces and pawns of `us` minus the other side's.
fn material(pos: &Chess, us: Color) -> i32 {
    let sum = |c| {
        let board = pos.board();
        board
            .by_color(c)
            .into_iter()
            .filter_map(|sq| board.role_at(sq))
            .filter(|r| *r != Role::King)
            .map(|r| value(r) as i32)
            .sum::<i32>()
    };
    sum(us) - sum(!us)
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
        if let [(s1, p1), (s2, p2)] = hits[..] {
            // A pawn can still move along the file it is "pinned" on.
            let slides = p1.role == Role::Pawn && df == 0;
            // Something the slider gains by taking: worth more than it, or unguarded.
            let target = value(p2.role) > value(role)
                || board
                    .attacks_to(s2, !us, board.occupied().without(s1))
                    .is_empty();
            if p1.color != us
                && p2.color != us
                && p1.role != Role::King
                && value(p2.role) >= 5
                && value(p2.role) > value(p1.role)
                && target
                && !slides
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
    pub book: Vec<String>,
    pub line: usize,
}

/// The first move of `sans` (from the standard start) that leaves the book while the book
/// still had a move there. Judged by the position, as the review's Book grades are, so a
/// different order of moves is still book. `None` when the game follows the book until its
/// theory runs out.
pub fn left_book<S: AsRef<str>>(sans: &[S]) -> Option<Deviation> {
    let book = Book::get();
    let mut pos = Chess::default();
    for (ply, san) in sans.iter().enumerate() {
        let mv = San::from_ascii(san.as_ref().trim_end_matches(['+', '#']).as_bytes())
            .ok()?
            .to_move(&pos)
            .ok()?;
        let mut next = pos.clone();
        next.play_unchecked(mv);
        if !book.reaches(&next) {
            let moves = book.moves_at(&pos);
            return Some(Deviation {
                ply,
                line: moves.first()?.1,
                book: moves.iter().take(3).map(|m| m.0.to_string()).collect(),
            });
        }
        pos = next;
    }
    None
}

/// When `mv`, tried in a line that goes another way, is one of the book's main moves too
/// (its four with the most theory, and Book in a review): the opening it leads to, or an
/// empty name when that position has none of its own. Odd moves that happen to have a name
/// (1. h4) are simply wrong there.
pub fn other_book_move(before: &Chess, mv: Move) -> Option<&'static str> {
    let book = Book::get();
    let after = before.clone().play(mv).ok()?;
    let san = San::from_move(before, mv);
    let main = book
        .moves_at(before)
        .iter()
        .take(4)
        .any(|(m, _, _)| m.san == san);
    (main && book.contains(&after)).then(|| book.name(&after).map_or("", |o| o.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note_at(name: &str, ply: usize) -> String {
        let l = lines().iter().find(|l| l.name == name).unwrap();
        let (ps, ms) = l.play();
        move_note(&ps[ply], &ms[ply], ms.get(ply + 1), l.is_gambit())
    }

    /// The note on `sans[ply]`.
    fn note_of(sans: &[&str], ply: usize) -> String {
        let g = crate::pgn::parse(&sans.join(" ")).unwrap();
        let next = g.moves.get(ply + 1).map(|m| &m.mv);
        move_note(&g.positions[ply], &g.moves[ply].mv, next, false)
    }

    #[test]
    fn notes_read_right() {
        assert_eq!(note_at("Italian Game", 0), "Grabs a share of the centre.");
        assert_eq!(
            note_at("Italian Game", 2),
            "Develops the knight towards the centre."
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
                == "Takes the pawn on f7. It can be taken back: a knight for a pawn."
        );
        // 1. e4 e5 2. Nf3 Nc6 3. d4 exd4 4. Nxd4 Nxd4 5. Qxd4 is a trade, not a sacrifice.
        assert_eq!(
            note_of(&["e4", "e5", "Nf3", "Nc6", "d4", "exd4", "Nxd4", "Nxd4"], 6),
            "Takes the pawn on d4."
        );
        // Both bishops are out: ...b6 or g3 has nothing to fianchetto.
        assert_eq!(
            note_of(&["d4", "d5", "Bf4", "c6", "b3"], 4),
            "Covers a4 and c4."
        );
        assert_eq!(note_of(&["e4", "e5", "h3"], 2), "Covers g4.");
        assert_eq!(
            note_of(&["e4", "d5", "e5", "f5", "exf6"], 4),
            "Takes the pawn en passant."
        );
        assert_eq!(
            note_of(&["f3", "e5", "g4", "Qh4#"], 3),
            "Brings the queen out early. Checkmate!"
        );
    }

    #[test]
    fn other_book_moves_are_named() {
        let g = crate::pgn::parse("1. e4 e5 2. Nf3 Nc6 3. d4").unwrap();
        let start = &g.positions[0];
        let mv = |pos: &Chess, san: &str| San::from_ascii(san.as_bytes()).unwrap().to_move(pos);
        let other = |pos: &Chess, san: &str| other_book_move(pos, mv(pos, san).unwrap());
        assert_eq!(other(&g.positions[4], "d4"), Some("Scotch Game"));
        assert_eq!(other(start, "d4"), Some("Queen's Pawn Game"));
        assert_eq!(other(start, "a3"), None);
        assert_eq!(other(start, "h4"), None);
        assert_eq!(other(&g.positions[4], "Ke2"), None);
    }

    #[test]
    fn alternatives_after_e4_e5() {
        let alts = alternatives(&["e4", "e5"]);
        assert!(alts.iter().any(|(m, _, _)| *m == "Nf3"));
        assert!(alts.iter().any(|(m, _, _)| *m == "f4"));
        assert_eq!(alts[0].0, "Nf3", "most-played first");
        let (_, i, _) = alts.iter().find(|(m, _, _)| *m == "f4").unwrap();
        assert_eq!(lines()[*i].name, "King's Gambit");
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
        assert_eq!(left_book(&["e4", "e5", "Qh5+"]), None);
        // By another order of moves it is still book, and the suggestions still show.
        let by_c4 = ["c4", "d5", "d4", "e6", "Nf3", "Nf6", "Rg1"];
        let d = left_book(&by_c4).unwrap();
        assert_eq!(d.ply, 6);
        assert!(d.book.iter().any(|m| m == "Nc3"), "{d:?}");
        assert_eq!(left_book(&by_c4[..6]), None);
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
