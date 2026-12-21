//! Opening courses: learn a hand-written line move by move, then play it from memory.
//! Lines played cleanly come back for review after longer and longer gaps.
mod courses;
mod drill;
mod lesson;
mod play_on;
mod review;
mod texts;

pub use courses::{courses_section, CoursePage};
pub use lesson::{BookLesson, Lesson};
pub use review::{Review, ReviewList};

use drill::Src;
use review_core::course::{courses, format_memory, parse_memory, Course, Memory};

const KEY: &str = "crs_mem";

/// Today as a day number in the player's own time zone, so reviews come due and streaks
/// roll over at their midnight (course lines, mistakes).
pub fn local_day() -> u32 {
    let d = js_sys::Date::new_0();
    let offset_ms = d.get_timezone_offset() * 60_000.0;
    ((d.get_time() - offset_ms) / 86_400_000.0).floor() as u32
}

/// Today as a UTC day number: the daily puzzle, the same for everyone.
pub fn utc_day() -> u32 {
    (js_sys::Date::now() / 86_400_000.0).floor() as u32
}

/// The day reviews and streaks count by: [`local_day`].
pub fn today() -> u32 {
    local_day()
}

pub fn chapter_key(c: &Course, i: usize) -> String {
    format!("{}/{i}", c.slug)
}

pub fn all_memory() -> Vec<(String, Memory)> {
    crate::util::store_get(KEY)
        .map(|s| parse_memory(&s))
        .unwrap_or_default()
}

/// The chapter's review state; `None` if it was never opened.
pub fn memory(key: &str) -> Option<Memory> {
    all_memory()
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, m)| m)
}

fn save(key: &str, m: Memory) {
    let mut all = all_memory();
    match all.iter_mut().find(|(k, _)| k == key) {
        Some((_, old)) => *old = m,
        None => all.push((key.to_string(), m)),
    }
    crate::util::store_set(KEY, &format_memory(&all));
}

/// Every line with a review state that still exists: course chapters and opening lines
/// learned from the explorer.
fn tracked() -> Vec<(Src, Memory)> {
    all_memory()
        .into_iter()
        .filter_map(|(k, m)| Some((Src::from_key(&k)?, m)))
        .collect()
}

/// Lines played cleanly from memory at least once.
pub fn lines_learned() -> usize {
    tracked().iter().filter(|(_, m)| m.level >= 1).count()
}

/// Every line due for review today, the longest-waiting first.
fn due_lines() -> Vec<Src> {
    let t = today();
    let mut due: Vec<(Src, Memory)> = tracked().into_iter().filter(|(_, m)| m.is_due(t)).collect();
    due.sort_by_key(|(_, m)| m.due);
    due.into_iter().map(|(s, _)| s).collect()
}

/// How many lines are due for review today.
pub fn due_count() -> usize {
    due_lines().len()
}

/// The lines due today for the course picked on the review page (all if none; opening
/// lines from the explorer only show under all).
fn due_picked() -> Vec<Src> {
    let pick = crate::util::session_get("crs_filter").and_then(|s| course_index(&s));
    due_lines()
        .into_iter()
        .filter(|s| match (pick, s) {
            (None, _) => true,
            (Some(p), Src::Course(c, _)) => p == *c,
            (Some(_), Src::Book(_)) => false,
        })
        .collect()
}

/// Lines still to come in this review session: the due ones, capped by what is left of a
/// session of a set length.
fn session_left() -> usize {
    let due = due_picked().len();
    crate::util::session_get("crs_left")
        .and_then(|v| v.parse::<usize>().ok())
        .map_or(due, |l| l.min(due))
}

/// Days in a row with at least one line played from memory: (last day, count).
fn streak_raw() -> (u32, u32) {
    crate::util::store_get("crs_streak")
        .and_then(|s| {
            let (d, n) = s.split_once(':')?;
            Some((d.parse().ok()?, n.parse().ok()?))
        })
        .unwrap_or((0, 0))
}

/// The current streak; 0 once a day has been missed.
pub fn streak() -> u32 {
    let (d, n) = streak_raw();
    if d + 1 >= today() {
        n
    } else {
        0
    }
}

fn bump_streak() -> u32 {
    let t = today();
    let (d, n) = streak_raw();
    let n = if d == t {
        n
    } else if d + 1 == t {
        n + 1
    } else {
        1
    };
    crate::util::store_set("crs_streak", &format!("{t}:{n}"));
    n
}

pub fn course_index(slug: &str) -> Option<usize> {
    courses().iter().position(|c| c.slug == slug)
}
