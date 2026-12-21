//! Running Stockfish over a game: a quick pass, then the chosen depth, cached when done.
use super::*;

/// Depth of the quick first pass: rough but fast, so the review is usable in seconds.
pub(super) const QUICK_DEPTH: u32 = 8;
pub(super) const QUICK_MOVETIME_MS: u32 = 800;
/// Results reach the screen in batches at most this often: each update regrades the
/// game and redraws the graph, so one per engine result was most of the page's work.
const FLUSH_MS: u64 = 120;

/// Shallow searches are fast enough on their own; only deeper ones get a quick first pass.
pub(super) fn has_quick_pass(depth: u32) -> bool {
    depth > QUICK_DEPTH + 2
}

/// Engine results not yet on screen: (ply, evaluation, from the final pass).
type Pending = Rc<RefCell<Vec<(usize, PosEval, bool)>>>;

/// Puts the waiting results on screen in one update (a no-op when there are none).
fn flush(pending: &Pending, p: Progress) {
    let batch = std::mem::take(&mut *pending.borrow_mut());
    if batch.is_empty() {
        return;
    }
    let refined = batch.iter().filter(|r| r.2).count();
    let _ = p.evals.try_update(|v| {
        for (i, e, _) in batch {
            v[i] = Some(e);
        }
    });
    if refined > 0 {
        let _ = p.refined.try_update(|r| *r += refined);
    }
}

/// Analysis progress shared with the view.
#[derive(Clone, Copy)]
pub(super) struct Progress {
    pub(super) evals: RwSignal<Vec<Option<PosEval>>>,
    /// Positions analysed at the final depth so far.
    pub(super) refined: RwSignal<usize>,
    /// The review came from the browser's saved reviews.
    pub(super) from_cache: RwSignal<bool>,
    pub(super) error: RwSignal<Option<String>>,
}

/// Quick pass over every position, then a refining pass at `depth` that
/// replaces each evaluation. Finished reviews are saved and reused.
/// Returns the run's generation.
pub(super) fn start_analysis(game: Arc<Game>, depth: u32, p: Progress) -> u32 {
    let gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    engine::sf_stop();
    let n = game.positions.len();
    let _ = p.error.try_set(None);

    if let Some(saved) = saved::load(&game, depth) {
        let _ = p.evals.try_set(saved);
        let _ = p.refined.try_set(n);
        let _ = p.from_cache.try_set(true);
        // Nothing to search: the extra engines started for it can go.
        engine::sf_release_idle();
        return gen;
    }
    let _ = p.evals.try_set(vec![None; n]);
    let _ = p.refined.try_set(0);
    let _ = p.from_cache.try_set(false);

    spawn_local(async move {
        let pending: Pending = Rc::default();
        let quick = has_quick_pass(depth);
        let passes: &[(u32, u32, bool)] = if quick {
            &[
                (QUICK_DEPTH, QUICK_MOVETIME_MS, false),
                (depth, engine::MOVETIME_MS, true),
            ]
        } else {
            &[(depth, engine::MOVETIME_MS, true)]
        };
        // After a quick pass, positions only Book/Forced moves touch keep their rough eval.
        let deep = quick.then(|| review_core::review::needs_deep_eval(&game));
        for &(d, movetime, last) in passes {
            let todo: Vec<usize> = match (&deep, last) {
                (Some(deep), true) => (0..n).filter(|&i| deep[i]).collect(),
                _ => (0..n).collect(),
            };
            if last {
                let _ = p.refined.try_set(n - todo.len());
            }
            // Each engine pulls the next position, so they stay near each other in the game.
            let queue = Rc::new(RefCell::new(todo.into_iter()));
            let workers = (0..engine::sf_slots()).map(|slot| {
                let (queue, game, pending) = (queue.clone(), game.clone(), pending.clone());
                async move {
                    loop {
                        let Some(i) = queue.borrow_mut().next() else {
                            return;
                        };
                        if !is_current(gen) {
                            return;
                        }
                        // The second-best line only feeds Great/Brilliant, which the final pass decides.
                        let multipv = if last { 2 } else { 1 };
                        let result = engine::analyze(&game, i, d, movetime, multipv, slot).await;
                        // A superseded run (user navigated / changed depth) stops quietly.
                        if !is_current(gen) {
                            return;
                        }
                        match result {
                            Ok(e) => {
                                let first = {
                                    let mut b = pending.borrow_mut();
                                    b.push((i, e, last));
                                    b.len() == 1
                                };
                                // The first result of a batch sets off its flush.
                                if first {
                                    let pending = pending.clone();
                                    set_timeout(
                                        move || {
                                            if is_current(gen) {
                                                flush(&pending, p);
                                            }
                                        },
                                        std::time::Duration::from_millis(FLUSH_MS),
                                    );
                                }
                            }
                            Err(msg) => {
                                let _ = p.error.try_set(Some(msg));
                                queue.borrow_mut().by_ref().for_each(drop);
                                return;
                            }
                        }
                    }
                }
            });
            futures::future::join_all(workers).await;
            if !is_current(gen) {
                return;
            }
            // Everything from this pass on screen before the next one starts.
            flush(&pending, p);
            if p.error.try_get_untracked().flatten().is_some() {
                return;
            }
        }
        if let Some(v) = p.evals.try_get_untracked() {
            saved::save(&game, depth, &v);
        }
        // Play and retried moves only need the first engine.
        engine::sf_release_idle();
    });
    gen
}
