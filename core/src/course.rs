//! Opening courses: hand-written main lines with a note per move, plus the
//! spaced-repetition schedule used to review them.
use crate::pgn::{replay, san_tokens};
use shakmaty::{CastlingMode, Chess, Color, Move};
use std::sync::OnceLock;

const DATA: &str = include_str!("../data/courses.txt");

pub struct Step {
    pub san: String,
    pub mv: Move,
    /// Hand-written explanation; empty when the move speaks for itself.
    pub note: String,
}

pub struct Chapter {
    pub name: String,
    pub intro: String,
    /// The side the learner plays.
    pub side: Color,
    pub steps: Vec<Step>,
    /// Position before each step, plus the final one.
    pub positions: Vec<Chess>,
}

pub struct Course {
    pub slug: String,
    pub name: String,
    pub blurb: String,
    pub chapters: Vec<Chapter>,
}

impl Chapter {
    /// Plies the learner has to find.
    pub fn my_moves(&self) -> usize {
        (0..self.steps.len())
            .filter(|&i| self.turn(i) == self.side)
            .count()
    }
    pub fn turn(&self, ply: usize) -> Color {
        crate::pgn::turn_at(ply)
    }
}

impl Course {
    /// The side every chapter is played from, if they agree.
    pub fn side(&self) -> Option<Color> {
        let s = self.chapters.first()?.side;
        self.chapters.iter().all(|c| c.side == s).then_some(s)
    }
}

fn parse(text: &str) -> Result<Vec<Course>, String> {
    let mut out: Vec<Course> = Vec::new();
    // Moves of the chapter being read: (san, note).
    let mut pending: Vec<(String, String)> = Vec::new();
    let finish =
        |out: &mut Vec<Course>, pending: &mut Vec<(String, String)>| -> Result<(), String> {
            let Some(ch) = out.last_mut().and_then(|c| c.chapters.last_mut()) else {
                return Ok(());
            };
            if !ch.steps.is_empty() || pending.is_empty() {
                return Ok(());
            }
            let toks: Vec<String> = pending.iter().map(|(s, _)| s.clone()).collect();
            let (positions, played) = replay(Chess::default(), CastlingMode::Standard, &toks)
                .map_err(|e| format!("{}: {e:?}", ch.name))?;
            ch.steps = played
                .into_iter()
                .zip(pending.drain(..))
                .map(|(p, (_, note))| Step {
                    san: p.san,
                    mv: p.mv,
                    note,
                })
                .collect();
            ch.positions = positions;
            Ok(())
        };
    for raw in text.lines() {
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = l.splitn(3, '|').map(str::trim).collect();
        if let Some(rest) = l.strip_prefix("= ") {
            finish(&mut out, &mut pending)?;
            let p: Vec<&str> = rest.splitn(3, '|').map(str::trim).collect();
            out.push(Course {
                slug: p[0].to_string(),
                name: p.get(1).unwrap_or(&"").to_string(),
                blurb: p.get(2).unwrap_or(&"").to_string(),
                chapters: Vec::new(),
            });
        } else if let Some(rest) = l.strip_prefix("- ") {
            finish(&mut out, &mut pending)?;
            let p: Vec<&str> = rest.splitn(3, '|').map(str::trim).collect();
            let course = out.last_mut().ok_or("chapter before course")?;
            course.chapters.push(Chapter {
                side: if p[0] == "b" {
                    Color::Black
                } else {
                    Color::White
                },
                name: p.get(1).unwrap_or(&"").to_string(),
                intro: p.get(2).unwrap_or(&"").to_string(),
                steps: Vec::new(),
                positions: Vec::new(),
            });
        } else {
            let san = san_tokens(parts[0])
                .into_iter()
                .next()
                .ok_or(l.to_string())?;
            let note = parts.get(1).map(|n| n.to_string()).unwrap_or_default();
            pending.push((san, note));
        }
    }
    finish(&mut out, &mut pending)?;
    Ok(out)
}

pub fn courses() -> &'static [Course] {
    static ALL: OnceLock<Vec<Course>> = OnceLock::new();
    ALL.get_or_init(|| parse(DATA).unwrap_or_default())
}

/// Days until the next review after `level` clean drills in a row.
const INTERVALS: [u32; 5] = [1, 3, 7, 16, 35];
pub const MAX_LEVEL: u8 = INTERVALS.len() as u8;

/// Review state of a chapter: `level` clean drills so far (0 = never drilled), and the day
/// (days since the Unix epoch) it is next due.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Memory {
    pub level: u8,
    pub due: u32,
}

impl Memory {
    /// After a drill from memory on `today`: a clean run waits longer each time,
    /// a run with mistakes starts the ladder again and is due tomorrow. A clean run before
    /// the line is due changes nothing, so playing it five times in a row doesn't master it.
    pub fn after_drill(self, mistakes: u32, today: u32) -> Memory {
        if mistakes == 0 && self.level > 0 && self.due > today {
            self
        } else if mistakes == 0 {
            let level = self.level.saturating_add(1).min(MAX_LEVEL);
            Memory {
                level,
                due: today + INTERVALS[level as usize - 1],
            }
        } else {
            Memory {
                level: 1,
                due: today + 1,
            }
        }
    }
    pub fn is_due(self, today: u32) -> bool {
        self.level > 0 && self.due <= today
    }
    /// The day of the last drill from memory (due minus the wait it set); 0 if never drilled.
    pub fn drilled_on(self) -> u32 {
        match self.level {
            0 => 0,
            l => self
                .due
                .saturating_sub(INTERVALS[(l.min(MAX_LEVEL) - 1) as usize]),
        }
    }
}

/// "italian/0:2:20100;..." to and from (chapter key, memory) pairs.
pub fn parse_memory(s: &str) -> Vec<(String, Memory)> {
    s.split(';')
        .filter_map(|e| {
            let mut p = e.rsplitn(3, ':');
            let due = p.next()?.parse().ok()?;
            let level = p.next()?.parse::<u8>().ok()?.min(MAX_LEVEL);
            Some((p.next()?.to_string(), Memory { level, due }))
        })
        .collect()
}

pub fn format_memory(all: &[(String, Memory)]) -> String {
    all.iter()
        .map(|(k, m)| format!("{k}:{}:{}", m.level, m.due))
        .collect::<Vec<_>>()
        .join(";")
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::Position;

    #[test]
    fn bundled_courses_parse_and_are_legal() {
        let all = parse(DATA).expect("courses parse");
        assert!(all.len() >= 8);
        for c in &all {
            assert!(!c.chapters.is_empty(), "{}", c.slug);
            for ch in &c.chapters {
                assert!(ch.steps.len() >= 10, "{} is short", ch.name);
                assert_eq!(ch.positions.len(), ch.steps.len() + 1);
                assert!(ch.my_moves() >= 5);
            }
        }
        let fried = &all[0].chapters[3];
        assert!(fried.name.contains("Fried Liver"));
        assert_eq!(fried.steps[10].san, "Nxf7");
        let legal = &all.iter().find(|c| c.slug == "traps").unwrap().chapters[0];
        assert!(legal.positions.last().unwrap().is_checkmate());
    }

    /// Each chapter's moves reach the opening it is about, by the book's own names.
    #[test]
    fn chapters_teach_what_they_say() {
        let about: [(&str, &[&str]); 9] = [
            (
                "italian",
                &[
                    "Giuoco Pianissimo",
                    "Classical Variation",
                    "Two Knights Defense",
                    "Fried Liver Attack",
                ],
            ),
            ("ruy", &["Closed", "Berlin Defense", "Exchange Variation"]),
            ("london", &["London System", "London System"]),
            (
                "qg",
                &[
                    "Queen's Gambit Declined: Tartakower",
                    "Queen's Gambit Accepted",
                    "Slav Defense",
                ],
            ),
            (
                "sicilian",
                &[
                    "Najdorf Variation, English Attack",
                    "Alapin Variation",
                    "Smith-Morra Gambit",
                ],
            ),
            (
                "carokann",
                &[
                    "Classical Variation",
                    "Advance Variation",
                    "Exchange Variation",
                ],
            ),
            (
                "kid",
                &["King's Indian Defense: Orthodox Variation", "London System"],
            ),
            (
                "kingsgambit",
                &["Kieseritzky Gambit", "King's Gambit Declined: Classical"],
            ),
            (
                "traps",
                &[
                    "Philidor Defense",
                    "Blackburne-Kostić Gambit",
                    "Englund Gambit",
                    "Queen's Gambit Declined",
                    "Lasker Trap",
                    "Stafford Gambit",
                    "Siberian Variation",
                ],
            ),
        ];
        assert_eq!(about.len(), courses().len());
        for (c, (slug, names)) in courses().iter().zip(about) {
            assert_eq!(c.slug, slug);
            assert_eq!(c.chapters.len(), names.len(), "{slug}");
            for (ch, name) in c.chapters.iter().zip(names) {
                let reached = crate::book::Book::get()
                    .openings_along(&ch.positions)
                    .pop()
                    .flatten()
                    .unwrap();
                assert!(reached.name.contains(name), "{}: {}", ch.name, reached.name);
            }
        }
    }

    #[test]
    fn schedule() {
        let m = Memory::default();
        assert!(!m.is_due(100));
        let m = m.after_drill(0, 100);
        assert_eq!(m, Memory { level: 1, due: 101 });
        assert!(!m.is_due(100) && m.is_due(101));
        let m = m.after_drill(0, 101).after_drill(0, 104);
        assert_eq!(m, Memory { level: 3, due: 111 });
        assert_eq!(m.after_drill(2, 111), Memory { level: 1, due: 112 });
        // Practising again before it's due: no progress, same date; a mistake still counts.
        let early = Memory { level: 1, due: 101 };
        assert_eq!(early.after_drill(0, 100), early);
        assert_eq!(early.after_drill(0, 100).after_drill(0, 100), early);
        assert_eq!(early.after_drill(1, 100), early);
        assert_eq!(m.after_drill(1, 105), Memory { level: 1, due: 106 });
        let mut top = m;
        for _ in 0..9 {
            top = top.after_drill(0, top.due);
        }
        assert_eq!(top.level, MAX_LEVEL);
        let all = vec![
            ("italian/0".to_string(), m),
            ("traps/3".into(), Memory { level: 1, due: 5 }),
        ];
        assert_eq!(parse_memory(&format_memory(&all)), all);
        assert!(parse_memory("").is_empty() && parse_memory("junk").is_empty());
    }

    #[test]
    fn corrupt_levels_are_clamped() {
        let m = Memory {
            level: 255,
            due: 10,
        };
        assert_eq!(m.after_drill(0, 10).level, MAX_LEVEL);
        let back = parse_memory("italian/0:255:20100;traps/1:200:5");
        assert_eq!(back[0].1.level, MAX_LEVEL);
        assert_eq!(back[1].1.level, MAX_LEVEL);
        assert!(parse_memory("x:256:5").is_empty());
    }
}

/// A lesson for any line of the opening book: its named moves plus the usual
/// continuation, each with a generated note. Built on first use and kept.
pub fn book_chapter(index: usize) -> Option<&'static Chapter> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: OnceLock<Mutex<HashMap<usize, &'static Chapter>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(c) = cache.lock().ok()?.get(&index) {
        return Some(c);
    }
    let line = crate::book::lines().get(index)?;
    let (positions, played) =
        replay(Chess::default(), CastlingMode::Standard, &line.full_moves()).ok()?;
    if played.is_empty() {
        return None;
    }
    let gambit = line.is_gambit();
    let named = line.moves.len();
    let moves: Vec<Move> = played.iter().map(|p| p.mv).collect();
    let steps = played
        .into_iter()
        .enumerate()
        .map(|(i, p)| Step {
            note: crate::teach::move_note(
                &positions[i],
                &p.mv,
                moves.get(i + 1),
                gambit && i < named,
            ),
            san: p.san,
            mv: p.mv,
        })
        .collect();
    let intro = if line.full_moves().len() > named {
        format!(
            "The {} named moves, then how strong players usually carry on. Each move comes with a short reason.",
            named
        )
    } else {
        "Each move comes with a short reason.".to_string()
    };
    let ch: &'static Chapter = Box::leak(Box::new(Chapter {
        name: line.title(),
        intro,
        side: line.side(),
        steps,
        positions,
    }));
    cache.lock().ok()?.insert(index, ch);
    Some(ch)
}

#[cfg(test)]
mod book_tests {
    #[test]
    fn every_book_line_makes_a_lesson() {
        let n = crate::book::lines().len();
        assert!(n > 1000);
        for i in 0..n {
            let ch = super::book_chapter(i).unwrap_or_else(|| panic!("line {i}"));
            assert_eq!(ch.positions.len(), ch.steps.len() + 1);
            assert!(ch.steps.iter().all(|s| !s.note.is_empty()), "line {i}");
            assert!(ch.my_moves() > 0);
        }
    }
}
