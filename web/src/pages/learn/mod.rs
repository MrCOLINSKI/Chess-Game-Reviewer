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

use review_core::course::{courses, format_memory, parse_memory, Course, Memory};

const KEY: &str = "crs_mem";

pub fn today() -> u32 {
    (js_sys::Date::now() / 86_400_000.0).floor() as u32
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

/// The chapters due today in the course picked on the review page (all if none).
fn due_picked() -> Vec<(usize, usize)> {
    let pick = crate::util::session_get("crs_filter").and_then(|s| course_index(&s));
    due()
        .into_iter()
        .filter(|(ci, _)| pick.is_none_or(|p| p == *ci))
        .collect()
}

/// Every chapter due for review today: (course, chapter).
pub fn due() -> Vec<(usize, usize)> {
    let mem = all_memory();
    let t = today();
    courses()
        .iter()
        .enumerate()
        .flat_map(|(ci, c)| (0..c.chapters.len()).map(move |i| (ci, i, chapter_key(c, i))))
        .filter(|(_, _, k)| mem.iter().any(|(mk, m)| mk == k && m.is_due(t)))
        .map(|(ci, i, _)| (ci, i))
        .collect()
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
