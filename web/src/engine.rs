//! Rust side of the Stockfish bridge. JS only shuttles UCI strings.
use review_core::pgn::Game;
use review_core::review::{terminal_eval, PosEval};
use review_core::score::Score;
use review_core::uci::collect;
use shakmaty::{CastlingMode, Position};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/engine.js")]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn sf_analyze(
        fen: &str,
        depth: u32,
        movetime: u32,
        multipv: u32,
        chess960: bool,
        slot: u32,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn sf_play(fen: &str, elo: u32, movetime: u32) -> Result<JsValue, JsValue>;
    pub fn sf_slots() -> u32;
    pub fn sf_stop();
    pub fn sf_warmup();
}

/// Stockfish's move (UCI) at about `elo` strength.
pub async fn play(fen: &str, elo: u32) -> Result<String, String> {
    let out = sf_play(fen, elo, 400)
        .await
        .map_err(|e| e.as_string().unwrap_or_else(|| "Engine error".into()))?;
    let lines: Vec<String> = js_sys::Array::from(&out)
        .iter()
        .filter_map(|x| x.as_string())
        .collect();
    collect(&lines)
        .bestmove
        .ok_or_else(|| "Engine returned no move".into())
}

/// Status-line name of the engine setup; "loading" until the first result.
pub fn label(started: bool) -> String {
    match sf_slots() {
        _ if !started => "Loading Stockfish 19…".into(),
        1 => "Stockfish 19".into(),
        n => format!("Stockfish 19 · {n} engines"),
    }
}

/// Hard cap per position so one sharp position can't stall the review.
pub const MOVETIME_MS: u32 = 15000;

pub async fn analyze(
    game: &Game,
    ply: usize,
    depth: u32,
    movetime_ms: u32,
    multipv: u32,
    slot: u32,
) -> Result<PosEval, String> {
    let pos = &game.positions[ply];
    if let Some(t) = terminal_eval(pos) {
        return Ok(t);
    }
    let out = sf_analyze(
        &game.fen_at(ply),
        depth,
        movetime_ms,
        multipv,
        game.mode == CastlingMode::Chess960,
        slot,
    )
    .await
    .map_err(|e| e.as_string().unwrap_or_else(|| "Engine error".into()))?;
    let lines: Vec<String> = js_sys::Array::from(&out)
        .iter()
        .filter_map(|x| x.as_string())
        .collect();
    let r = collect(&lines);
    let first = r
        .lines
        .first()
        .ok_or_else(|| "Engine returned no evaluation".to_string())?;
    let turn = pos.turn();
    Ok(PosEval {
        score: Score::from_uci(first.score, turn),
        best: r.bestmove.or_else(|| first.pv.first().cloned()),
        second: r.lines.get(1).map(|l| Score::from_uci(l.score, turn)),
    })
}
