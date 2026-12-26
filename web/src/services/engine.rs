//! Stockfish 19 (WASM, in web workers) driven over UCI.
//!
//! One single-threaded engine per spare core, each searching its own positions.
//! Measured on a 4-core machine (87-move game, depth 14): 3 single-thread engines
//! 7.4 s, one 3-thread engine 57 s. The multithreaded WASM build scales badly at
//! review depths, so it isn't used.
use futures::channel::{mpsc, oneshot};
use futures::future::{select, Either};
use futures::lock::Mutex;
use futures::StreamExt;
use review_core::pgn::Game;
use review_core::review::{terminal_eval, PosEval};
use review_core::score::Score;
use review_core::uci::collect;
use shakmaty::{CastlingMode, Position};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use wasm_bindgen::prelude::*;
use web_sys::{ErrorEvent, MessageEvent, Worker};

/// WASM build (needs WebAssembly SIMD: Safari 16.4+, Chrome 91+, Firefox 89+).
const FILE_WASM: &str = "/stockfish/stockfish-19-lite-single.js";
/// Plain JavaScript build for browsers without WASM SIMD (older iPads and iPhones):
/// several times slower, but it runs anywhere.
const FILE_ASM: &str = "/stockfish/stockfish-19-asm.js";
const NO_ANSWER: &str = "Engine stopped responding";
const BOOT_MS: u64 = 30_000;
/// The JavaScript build takes much longer to load on the old devices that need it.
const BOOT_MS_JS: u64 = 90_000;
/// Engines unused this long are shut down to give their memory back; they boot again
/// on the next search.
const IDLE_MS: u64 = 60_000;

enum Msg {
    Line(String),
    Crash(String),
}

/// A running engine: its worker, the lines it sends, and the callbacks kept alive for it.
struct Running {
    worker: Worker,
    rx: Option<mpsc::UnboundedReceiver<Msg>>,
    _on_msg: Closure<dyn FnMut(MessageEvent)>,
    _on_err: Closure<dyn FnMut(ErrorEvent)>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.worker.set_onmessage(None);
        self.worker.set_onerror(None);
        self.worker.terminate();
    }
}

#[derive(Default)]
struct Slot {
    /// One search at a time per engine, in call order.
    turn: Mutex<()>,
    running: RefCell<Option<Running>>,
    /// The search under way is part of a game review (the only kind `sf_stop` stops).
    review: std::cell::Cell<bool>,
    /// Searches someone is waiting for (a line, a retried move, Play) queued on this engine:
    /// the review's own searches let them go first.
    waiting: std::cell::Cell<u32>,
    /// The review search under way was cut short for one of those: it is run again in full.
    cut: std::cell::Cell<bool>,
}

thread_local! {
    static SLOTS: Vec<Rc<Slot>> = (0..slot_count()).map(|_| Rc::new(Slot::default())).collect();
    /// Bumped by `sf_stop`: a review search asked for earlier but not yet sent to its engine
    /// (still waiting for the engine to load or to finish another search) is dropped.
    static STOPS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// Bumped whenever a search or warm-up starts: a pending release sees the engines are
    /// wanted again and leaves them running.
    static ACTIVITY: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// The idle timer, restarted after every search.
    static IDLE: RefCell<Option<leptos::prelude::TimeoutHandle>> = const { RefCell::new(None) };
}

/// What the device can take, worked out once.
#[derive(Clone, Copy)]
struct Device {
    /// WebAssembly SIMD available (else the JavaScript engine build is used).
    simd: bool,
    /// iPhone/iPad: Safari kills tabs that use much memory.
    ios: bool,
    cores: u32,
    /// GB, when the browser says (Chrome); Safari doesn't.
    memory: Option<f64>,
}

fn device() -> Device {
    thread_local! {
        static D: Device = {
            let nav = crate::util::window().navigator();
            // A module using one SIMD instruction (from wasm-feature-detect).
            const SIMD: [u8; 31] = [
                0, 97, 115, 109, 1, 0, 0, 0, 1, 5, 1, 96, 0, 1, 123, 3, 2, 1, 0, 10, 10, 1, 8, 0,
                65, 0, 253, 15, 253, 98, 11,
            ];
            let forced_js = crate::util::store_get("sf_build").as_deref() == Some("js");
            let simd = !forced_js
                && js_sys::WebAssembly::validate(&js_sys::Uint8Array::from(&SIMD[..]).into())
                    .unwrap_or(false);
            let ua = nav.user_agent().unwrap_or_default();
            let touch_mac = ua.contains("Macintosh") && nav.max_touch_points() > 1;
            Device {
                simd,
                ios: ua.contains("iPhone") || ua.contains("iPad") || ua.contains("iPod") || touch_mac,
                cores: (nav.hardware_concurrency() as u32).max(1),
                memory: js_sys::Reflect::get(&nav, &"deviceMemory".into())
                    .ok()
                    .and_then(|v| v.as_f64()),
            }
        };
    }
    D.with(|d| *d)
}

/// Weak or memory-tight device: fewer engines, smaller hash, lighter defaults.
pub fn low_end() -> bool {
    let d = device();
    !d.simd || d.ios || d.cores <= 4 || d.memory.is_some_and(|m| m <= 4.0)
}

/// Using the slow JavaScript engine build.
pub fn compat_engine() -> bool {
    !device().simd
}

fn hash_mb() -> u32 {
    if low_end() {
        16
    } else {
        32
    }
}

/// Engines to run: one per core but one, at most 4; 2 on iPhones, iPads and
/// low-memory devices; 1 for the JavaScript build.
fn slot_count() -> u32 {
    let d = device();
    if !d.simd {
        return 1;
    }
    let max = if d.ios || d.memory.is_some_and(|m| m <= 4.0) {
        2
    } else {
        4
    };
    d.cores.saturating_sub(1).clamp(1, max)
}

fn slot(i: u32) -> Rc<Slot> {
    SLOTS.with(|s| s[(i as usize).min(s.len() - 1)].clone())
}

/// How many searches can run at once.
pub fn sf_slots() -> u32 {
    SLOTS.with(|s| s.len() as u32)
}

/// Stops every running game-review search (each still answers with its best move so
/// far). A move being searched for Play or a retried move is left alone.
pub fn sf_stop() {
    STOPS.with(|c| c.set(c.get().wrapping_add(1)));
    SLOTS.with(|s| {
        for sl in s.iter().filter(|sl| sl.review.get()) {
            if let Some(r) = sl.running.borrow().as_ref() {
                let _ = r.worker.post_message(&"stop".into());
            }
        }
    });
}

/// Starts the first engine before it's needed; the rest boot on their first search,
/// so a visitor who never opens a review doesn't compile several engines.
pub fn sf_warmup() {
    bump_activity();
    leptos::task::spawn_local(async {
        let s = slot(0);
        let _turn = s.turn.lock().await;
        let _ = boot(&s).await;
        arm_idle();
    });
}

/// Starts every engine a review will use, while its game and the opening book load.
pub fn sf_warmup_review() {
    bump_activity();
    for i in 0..sf_slots() {
        leptos::task::spawn_local(async move {
            let s = slot(i);
            let _turn = s.turn.lock().await;
            let _ = boot(&s).await;
            arm_idle();
        });
    }
}

fn bump_activity() {
    ACTIVITY.with(|c| c.set(c.get().wrapping_add(1)));
}

/// Shuts down the extra engines (all but the first) once their searches finish, unless
/// another search starts first. Called when a review is done or closed: Play and the
/// retried moves only use the first engine.
pub fn sf_release_idle() {
    release(1);
}

/// Shuts down engines `from..` once each is free, unless any search starts meanwhile.
fn release(from: u32) {
    let at = ACTIVITY.with(|c| c.get());
    leptos::task::spawn_local(async move {
        for i in from..sf_slots() {
            let s = slot(i);
            // (An engine still loading holds its turn: it goes once it has loaded.)
            let _turn = s.turn.lock().await;
            if ACTIVITY.with(|c| c.get()) != at {
                return;
            }
            drop(s.running.borrow_mut().take());
        }
    });
}

/// (Re)starts the idle timer: a minute without a search shuts every engine down.
fn arm_idle() {
    IDLE.with(|h| {
        let mut h = h.borrow_mut();
        if let Some(old) = h.take() {
            old.clear();
        }
        *h =
            leptos::prelude::set_timeout_with_handle(|| release(0), Duration::from_millis(IDLE_MS))
                .ok();
    });
}

fn sleep(ms: u64) -> oneshot::Receiver<()> {
    let (tx, rx) = oneshot::channel();
    leptos::prelude::set_timeout(
        move || {
            let _ = tx.send(());
        },
        Duration::from_millis(ms),
    );
    rx
}

fn post(w: &Worker, cmd: &str) {
    let _ = w.post_message(&cmd.into());
}

/// Next line from the engine, or an error if it crashed or `deadline` fired first.
async fn next_line(
    rx: &mut mpsc::UnboundedReceiver<Msg>,
    deadline: &mut oneshot::Receiver<()>,
    late: &str,
) -> Result<String, String> {
    match select(rx.next(), deadline).await {
        Either::Left((Some(Msg::Line(l)), _)) => Ok(l),
        Either::Left((Some(Msg::Crash(e)), _)) => Err(e),
        Either::Left((None, _)) => Err("Engine stopped".into()),
        Either::Right(_) => Err(late.into()),
    }
}

/// Starts the slot's worker if it isn't running and waits for `readyok`.
async fn boot(s: &Slot) -> Result<(), String> {
    if s.running.borrow().is_some() {
        return Ok(());
    }
    let file = if device().simd { FILE_WASM } else { FILE_ASM };
    let worker = Worker::new(file).map_err(|e| format!("Engine failed to start: {e:?}"))?;
    let (tx, mut rx) = mpsc::unbounded();
    let t = tx.clone();
    let on_msg = Closure::<dyn FnMut(MessageEvent)>::new(move |ev: MessageEvent| {
        if let Some(l) = ev.data().as_string() {
            let _ = t.unbounded_send(Msg::Line(l));
        }
    });
    let on_err = Closure::<dyn FnMut(ErrorEvent)>::new(move |ev: ErrorEvent| {
        // A file that couldn't be loaded reports a plain event with no message, and
        // `ev.message()` would throw on that.
        let m = js_sys::Reflect::get(&ev, &"message".into())
            .ok()
            .and_then(|m| m.as_string())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "it couldn\u{2019}t be loaded".into());
        let _ = tx.unbounded_send(Msg::Crash(format!("Engine crashed: {m}")));
    });
    worker.set_onmessage(Some(on_msg.as_ref().unchecked_ref()));
    worker.set_onerror(Some(on_err.as_ref().unchecked_ref()));
    for c in [
        "uci",
        &format!("setoption name Hash value {}", hash_mb()),
        "isready",
    ] {
        post(&worker, c);
    }
    let mut running = Running {
        worker,
        rx: None,
        _on_msg: on_msg,
        _on_err: on_err,
    };
    let mut deadline = sleep(if device().simd { BOOT_MS } else { BOOT_MS_JS });
    loop {
        match next_line(&mut rx, &mut deadline, "Engine took too long to load").await {
            Ok(l) if l == "readyok" => break,
            Ok(_) => {}
            Err(e) => return Err(e), // `running` drops here: the worker is terminated
        }
    }
    running.rx = Some(rx);
    *s.running.borrow_mut() = Some(running);
    Ok(())
}

/// Counts a search in `Slot::waiting` until its turn comes, or until it is given up: a count
/// left behind would keep reviews giving way for ever.
struct Waiting<'a>(&'a Slot);

impl<'a> Waiting<'a> {
    fn new(s: &'a Slot) -> Self {
        s.waiting.set(s.waiting.get() + 1);
        Waiting(s)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.waiting.set(self.0.waiting.get() - 1);
    }
}

/// Waits for the engine. A review asks for its next position the moment one ends, before
/// anyone queued behind it gets a look in, so a review's search gives way to those first.
async fn take_turn(s: &Slot, review: bool) -> futures::lock::MutexGuard<'_, ()> {
    if !review {
        let _waiting = Waiting::new(s);
        // A deep review search can take many seconds: it stops now and is done again.
        if s.review.get() && !s.cut.replace(true) {
            if let Some(r) = s.running.borrow().as_ref() {
                post(&r.worker, "stop");
            }
        }
        return s.turn.lock().await;
    }
    loop {
        let turn = s.turn.lock().await;
        if s.waiting.get() == 0 {
            return turn;
        }
        // Letting go wakes whoever is next; go to the back of the queue behind them.
        drop(turn);
        let mut yielded = false;
        std::future::poll_fn(|cx| {
            if std::mem::replace(&mut yielded, true) {
                std::task::Poll::Ready(())
            } else {
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            }
        })
        .await;
    }
}

/// Runs one search on engine `i`: sends `cmds`, returns every scored info line and the
/// bestmove line. A crashed or silent engine is restarted on the next search.
/// `review`: part of a game review, so `sf_stop` stops it.
async fn search(
    i: u32,
    cmds: &[String],
    movetime_ms: u32,
    review: bool,
) -> Result<Vec<String>, String> {
    bump_activity();
    // `None`: cut short for a search someone is waiting for. Its half-done answer is thrown
    // away, so a review's grades never depend on what else the engine was asked.
    // A phone that was locked or in another app comes back past the time limit with a frozen
    // engine: the position is searched once more, on a fresh one.
    let mut again = true;
    let result = loop {
        match search_on(i, cmds, movetime_ms, review).await {
            Ok(None) => {}
            Err(e) if again && e == NO_ANSWER => again = false,
            Ok(Some(lines)) => break Ok(lines),
            Err(e) => break Err(e),
        }
    };
    arm_idle();
    result
}

async fn search_on(
    i: u32,
    cmds: &[String],
    movetime_ms: u32,
    review: bool,
) -> Result<Option<Vec<String>>, String> {
    let s = slot(i);
    let asked = STOPS.with(|c| c.get());
    let stopped = || review && STOPS.with(|c| c.get()) != asked;
    let _turn = take_turn(&s, review).await;
    // A search dropped midway takes the reply channel with it: start that engine afresh.
    if s.running.borrow().as_ref().is_some_and(|r| r.rx.is_none()) {
        drop(s.running.borrow_mut().take());
    }
    boot(&s).await?;
    if stopped() {
        return Err("Analysis stopped".into());
    }
    let (mut rx, worker) = {
        let mut r = s.running.borrow_mut();
        let r = r.as_mut().ok_or("Engine not running")?;
        (r.rx.take().ok_or("Engine busy")?, r.worker.clone())
    };
    s.review.set(review);
    s.cut.set(false);
    for c in cmds {
        post(&worker, c);
    }
    let mut deadline = sleep(movetime_ms as u64 + 20_000);
    let mut lines = Vec::new();
    let result = loop {
        match next_line(&mut rx, &mut deadline, NO_ANSWER).await {
            Ok(l) if l.starts_with("bestmove") => {
                lines.push(l);
                break Ok(lines);
            }
            Ok(l) => {
                if l.starts_with("info") && l.contains(" score ") {
                    lines.push(l);
                }
            }
            Err(e) => break Err(e),
        }
    };
    s.review.set(false);
    match &result {
        Ok(_) => {
            if let Some(r) = s.running.borrow_mut().as_mut() {
                r.rx = Some(rx);
            }
        }
        // Throw the engine away; the next search boots a fresh one.
        Err(_) => drop(s.running.borrow_mut().take()),
    }
    if s.cut.take() && !stopped() {
        return result.map(|_| None);
    }
    result.map(Some)
}

/// Full-strength analysis of one position on engine `slot` (`review`: see `search`).
async fn sf_analyze(
    fen: &str,
    depth: u32,
    movetime: u32,
    multipv: u32,
    chess960: bool,
    slot: u32,
    review: bool,
) -> Result<Vec<String>, String> {
    let cmds = [
        // Fresh hash per search: grades then don't depend on which engine searched what
        // before, so re-running a review gives the same result (measured: same median time).
        "ucinewgame".to_string(),
        "setoption name UCI_LimitStrength value false".into(),
        format!("setoption name MultiPV value {multipv}"),
        format!("setoption name UCI_Chess960 value {chess960}"),
        format!("position fen {fen}"),
        format!("go depth {depth} movetime {movetime}"),
    ];
    search(slot, &cmds, movetime, review).await
}

/// A move from Stockfish limited to roughly `elo` (1320-3190), for games against it.
async fn sf_play(fen: &str, elo: u32, movetime: u32) -> Result<Vec<String>, String> {
    let cmds = [
        "setoption name UCI_LimitStrength value true".to_string(),
        format!("setoption name UCI_Elo value {elo}"),
        "setoption name MultiPV value 1".into(),
        "setoption name UCI_Chess960 value false".into(),
        format!("position fen {fen}"),
        format!("go movetime {movetime}"),
    ];
    search(0, &cmds, movetime, false).await
}

/// Bot strengths offered, weakest first. Below 1320 a shallow search with a weighted
/// random pick (`WEAK_LEVELS`); 1350-2500 Stockfish's own `UCI_Elo`; the top is full strength.
pub const LEVELS: [u32; 11] = [
    400, 600, 800, 1000, 1200, 1350, 1600, 1900, 2200, 2500, FULL,
];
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

/// Stockfish's move (UCI) at about `elo` strength.
pub async fn play(fen: &str, elo: u32) -> Result<String, String> {
    if let Some(w) = review_core::uci::WEAK_LEVELS.iter().find(|w| w.elo == elo) {
        let r = collect(&sf_analyze(fen, w.depth, 400, w.multipv, false, 0, false).await?);
        return review_core::uci::weighted_pick(&r.lines, w.temp, js_sys::Math::random())
            .or(r.bestmove)
            .ok_or_else(|| "Engine returned no move".into());
    }
    let out = if elo >= FULL {
        sf_analyze(fen, 40, 1000, 1, false, 0, false).await?
    } else {
        sf_play(fen, elo, 400).await?
    };
    collect(&out)
        .bestmove
        .ok_or_else(|| "Engine returned no move".into())
}

/// Status-line name of the engine setup; "loading" until the first result.
pub fn label(started: bool) -> String {
    match sf_slots() {
        _ if !started => "Loading Stockfish 19…".into(),
        _ if compat_engine() => "Stockfish 19 (compatibility mode)".into(),
        1 => "Stockfish 19".into(),
        n => format!("Stockfish 19 · {n} engines"),
    }
}

/// Hard cap per position so one sharp position can't stall the review.
pub const MOVETIME_MS: u32 = 15000;

/// One position on its own (not part of a game), e.g. after a move tried again.
pub async fn analyze_position(
    pos: &shakmaty::Chess,
    depth: u32,
    movetime_ms: u32,
) -> Result<PosEval, String> {
    if let Some(t) = terminal_eval(pos) {
        return Ok(t);
    }
    let fen = shakmaty::fen::Fen::from_position(pos, shakmaty::EnPassantMode::Legal).to_string();
    let chess960 = pos.castles().mode() == CastlingMode::Chess960;
    let out = sf_analyze(&fen, depth, movetime_ms, 1, chess960, 0, false).await?;
    let r = collect(&out);
    let first = r
        .lines
        .first()
        .ok_or_else(|| "Engine returned no evaluation".to_string())?;
    let turn = pos.turn();
    Ok(PosEval {
        score: Score::from_uci(first.score, turn),
        best: r.bestmove.or_else(|| first.pv.first().cloned()),
        second: None,
    })
}

pub async fn analyze(
    game: &Game,
    ply: usize,
    depth: u32,
    movetime_ms: u32,
    multipv: u32,
    slot: u32,
) -> Result<PosEval, String> {
    let pos = &game.positions[ply];
    if let Some(t) = review_core::review::game_eval(game, ply) {
        return Ok(t);
    }
    let out = sf_analyze(
        &game.fen_at(ply),
        depth,
        movetime_ms,
        multipv,
        game.mode == CastlingMode::Chess960,
        slot,
        true,
    )
    .await?;
    let r = collect(&out);
    let first = r
        .lines
        .first()
        .ok_or_else(|| "Engine returned no evaluation".to_string())?;
    let turn = pos.turn();
    Ok(PosEval {
        score: Score::from_uci(first.score, turn),
        best: r.bestmove.or_else(|| first.pv.first().cloned()),
        second: r.second.map(|s| Score::from_uci(s, turn)),
    })
}
