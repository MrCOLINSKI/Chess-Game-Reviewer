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

/// Bot strengths offered, weakest first. Below 1320 a shallow search with a weighted
/// random pick (`WEAK_LEVELS`); 1350-2500 Stockfish's own `UCI_Elo`; the top is full strength.
pub const LEVELS: [u32; 11] = [400, 600, 800, 1000, 1200, 1350, 1600, 1900, 2200, 2500, FULL];
pub const FULL: u32 = 3200;
pub const DEFAULT_LEVEL: u32 = 1000;

pub fn level_label(elo: u32) -> String {
    match elo {
        FULL => "Full strength".into(),
        400 => "~400 · beginner".into(),
        600 | 800 => format!("~{elo} · casual"),
        1000 | 1200 => format!("~{elo} · club"),
        _ => format!("~{elo} Elo"),
    }
}

fn lines_of(out: JsValue) -> Vec<String> {
    js_sys::Array::from(&out).iter().filter_map(|x| x.as_string()).collect()
}

/// Stockfish's move (UCI) at about `elo` strength.
pub async fn play(fen: &str, elo: u32) -> Result<String, String> {
    let err = |e: JsValue| e.as_string().unwrap_or_else(|| "Engine error".into());
    if let Some(w) = review_core::uci::WEAK_LEVELS.iter().find(|w| w.elo == elo) {
        let out = sf_analyze(fen, w.depth, 400, w.multipv, false, 0).await.map_err(err)?;
        let r = collect(&lines_of(out));
        return review_core::uci::weighted_pick(&r.lines, w.temp, js_sys::Math::random())
            .or(r.bestmove)
            .ok_or_else(|| "Engine returned no move".into());
    }
    let out = if elo >= FULL {
        sf_analyze(fen, 40, 1000, 1, false, 0).await
    } else {
        sf_play(fen, elo, 400).await
    }
    .map_err(err)?;
    collect(&lines_of(out))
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
