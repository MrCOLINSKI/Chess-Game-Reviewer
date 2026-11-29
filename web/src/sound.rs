//! Board sounds (synthesized in `sound.js`); muted state is remembered.
use crate::util;
use shakmaty::{Chess, Move, Position};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/sound.js")]
extern "C" {
    fn sfx(kind: &str);
}

pub fn muted() -> bool {
    util::store_get("muted").as_deref() == Some("1")
}

pub fn set_muted(m: bool) {
    util::store_set("muted", if m { "1" } else { "0" });
}

pub fn play(kind: &str) {
    if !muted() {
        sfx(kind);
    }
}

/// The sound for `m` played from `before`.
pub fn play_move(before: &Chess, m: &Move) {
    let check = before.clone().play(*m).is_ok_and(|p| p.is_check());
    play(if check {
        "check"
    } else if m.is_castle() {
        "castle"
    } else if m.is_promotion() {
        "promote"
    } else if m.is_capture() {
        "capture"
    } else {
        "move"
    });
}
