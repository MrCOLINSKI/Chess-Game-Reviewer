//! Famous games shown on the home page, each stopped at its defining move.

use review_core::review::Class;

pub struct Sample {
    /// Moves up to and including the key move.
    pub moves: &'static str,
    pub white: &'static str,
    pub black: &'static str,
    pub place: &'static str,
    pub class: Class,
    pub note: &'static str,
}

pub const SAMPLES: &[Sample] = &[
    Sample {
        moves: "1. e4 e5 2. Nf3 d6 3. d4 Bg4 4. dxe5 Bxf3 5. Qxf3 dxe5 6. Bc4 Nf6 7. Qb3 Qe7 8. Nc3 c6 9. Bg5 b5 10. Nxb5 cxb5 11. Bxb5+ Nbd7 12. O-O-O Rd8 13. Rxd7 Rxd7 14. Rd1 Qe6 15. Bxd7+ Nxd7 16. Qb8+",
        white: "Paul Morphy",
        black: "Duke Karl & Count Isouard",
        place: "Opera Game · Paris, 1858",
        class: Class::Brilliant,
        note: "Queen sacrifice · mate in 2",
    },
    Sample {
        moves: "1. e4 e5 2. f4 exf4 3. Bc4 Qh4+ 4. Kf1 b5 5. Bxb5 Nf6 6. Nf3 Qh6 7. d3 Nh5 8. Nh4 Qg5 9. Nf5 c6 10. g4 Nf6 11. Rg1 cxb5 12. h4 Qg6 13. h5 Qg5 14. Qf3 Ng8 15. Bxf4 Qf6 16. Nc3 Bc5 17. Nd5 Qxb2 18. Bd6 Bxg1 19. e5 Qxa1+ 20. Ke2 Na6 21. Nxg7+ Kd8 22. Qf6+",
        white: "Adolf Anderssen",
        black: "Lionel Kieseritzky",
        place: "The Immortal Game · London, 1851",
        class: Class::Brilliant,
        note: "Both rooks gone, now the queen · mate in 2",
    },
    Sample {
        moves: "1. e4 e5 2. Nf3 Nc6 3. Bc4 Bc5 4. b4 Bxb4 5. c3 Ba5 6. d4 exd4 7. O-O d3 8. Qb3 Qf6 9. e5 Qg6 10. Re1 Nge7 11. Ba3 b5 12. Qxb5 Rb8 13. Qa4 Bb6 14. Nbd2 Bb7 15. Ne4 Qf5 16. Bxd3 Qh5 17. Nf6+ gxf6 18. exf6 Rg8 19. Rad1 Qxf3 20. Rxe7+ Nxe7 21. Qxd7+",
        white: "Adolf Anderssen",
        black: "Jean Dufresne",
        place: "The Evergreen Game · Berlin, 1852",
        class: Class::Brilliant,
        note: "Queen sacrifice · mate in 4",
    },
    Sample {
        moves: "1. Nf3 Nf6 2. c4 g6 3. Nc3 Bg7 4. d4 O-O 5. Bf4 d5 6. Qb3 dxc4 7. Qxc4 c6 8. e4 Nbd7 9. Rd1 Nb6 10. Qc5 Bg4 11. Bg5 Na4 12. Qa3 Nxc3 13. bxc3 Nxe4 14. Bxe7 Qb6 15. Bc4 Nxc3 16. Bc5 Rfe8+ 17. Kf1 Be6",
        white: "Donald Byrne",
        black: "Bobby Fischer (13)",
        place: "Game of the Century · New York, 1956",
        class: Class::Brilliant,
        note: "Gives up the queen for a winning attack",
    },
    Sample {
        moves: "1. e4 d6 2. d4 Nf6 3. Nc3 g6 4. Be3 Bg7 5. Qd2 c6 6. f3 b5 7. Nge2 Nbd7 8. Bh6 Bxh6 9. Qxh6 Bb7 10. a3 e5 11. O-O-O Qe7 12. Kb1 a6 13. Nc1 O-O-O 14. Nb3 exd4 15. Rxd4 c5 16. Rd1 Nb6 17. g3 Kb8 18. Na5 Ba8 19. Bh3 d5 20. Qf4+ Ka7 21. Rhe1 d4 22. Nd5 Nbxd5 23. exd5 Qd6 24. Rxd4",
        white: "Garry Kasparov",
        black: "Veselin Topalov",
        place: "Kasparov\u{2019}s Immortal · Wijk aan Zee, 1999",
        class: Class::Brilliant,
        note: "Rook sacrifice starts a king hunt",
    },
    Sample {
        moves: "1. e4 c6 2. d4 d5 3. Nc3 dxe4 4. Nxe4 Nf6 5. Qd3 e5 6. dxe5 Qa5+ 7. Bd2 Qxe5 8. O-O-O Nxe4 9. Qd8+",
        white: "Richard R\u{e9}ti",
        black: "Savielly Tartakower",
        place: "Vienna, 1910",
        class: Class::Brilliant,
        note: "Queen sacrifice · mate in 3",
    },
    Sample {
        moves: "1. d4 e6 2. Nf3 f5 3. Nc3 Nf6 4. Bg5 Be7 5. Bxf6 Bxf6 6. e4 fxe4 7. Nxe4 b6 8. Ne5 O-O 9. Bd3 Bb7 10. Qh5 Qe7 11. Qxh7+",
        white: "Edward Lasker",
        black: "George Thomas",
        place: "London, 1912",
        class: Class::Brilliant,
        note: "The king gets marched up the board",
    },
    Sample {
        moves: "1. e4 e5 2. Nf3 d6 3. Bc4 Bg4 4. Nc3 g6 5. Nxe5",
        white: "Kermur de L\u{e9}gal",
        black: "Saint Brie",
        place: "L\u{e9}gal\u{2019}s Mate · Paris, 1750",
        class: Class::Brilliant,
        note: "Offers the queen · Bxd1 loses to mate",
    },
    Sample {
        moves: "1. d4 e6 2. e4 d5 3. Nc3 c5 4. Nf3 Nc6 5. exd5 exd5 6. Be2 Nf6 7. O-O Be7 8. Bg5 O-O 9. dxc5 Be6 10. Nd4 Bxc5 11. Nxe6 fxe6 12. Bg4 Qd6 13. Bh3 Rae8 14. Qd2 Bb4 15. Bxf6 Rxf6 16. Rad1 Qc5 17. Qe2 Bxc3 18. bxc3 Qxc3 19. Rxd5 Nd4 20. Qh5 Ref8 21. Re5 Rh6 22. Qg5 Rxh3 23. Rc5 Qg3",
        white: "Stepan Levitsky",
        black: "Frank Marshall",
        place: "The \u{201c}gold coins\u{201d} game · Breslau, 1912",
        class: Class::Brilliant,
        note: "Queen into three captures · every one loses",
    },
    Sample {
        moves: "1. e4 c6 2. d4 d5 3. Nc3 dxe4 4. Nxe4 Nd7 5. Ng5 Ngf6 6. Bd3 e6 7. N1f3 h6 8. Nxe6",
        white: "Deep Blue",
        black: "Garry Kasparov",
        place: "Game 6 · New York, 1997",
        class: Class::Great,
        note: "The knight sacrifice that ended the match",
    },
    Sample {
        moves: "1. e4 e5 2. Bc4 Nc6 3. Qh5 Nf6",
        white: "Every beginner",
        black: "Every beginner",
        place: "Scholar\u{2019}s Mate",
        class: Class::Blunder,
        note: "Qxf7# ends it on the spot",
    },
    Sample {
        moves: "1. f3 e5 2. g4",
        white: "Fool",
        black: "Anyone",
        place: "Fool\u{2019}s Mate",
        class: Class::Blunder,
        note: "Qh4# is the fastest mate there is",
    },
];
