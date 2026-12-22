//! Playing out an engine line on the review board: the better move and what follows
//! it, or the reply a bad move allowed. The engine finds the line a move at a time,
//! so its first moves show at once and the rest arrive as they are found.
use super::*;
use shakmaty::san::SanPlus;
use shakmaty::{Chess, Move};

/// Moves in a line (both sides), counting the first one.
const LINE_PLIES: usize = 6;
/// Per-move search time: a line takes a few seconds even on a phone.
const LINE_MS: u32 = 1500;

/// Grades that get the "why" strip under the board.
fn explained(c: Class) -> bool {
    matches!(
        c,
        Class::Inaccuracy | Class::Mistake | Class::Miss | Class::Blunder
    )
}

#[derive(Clone)]
pub(super) struct Line {
    /// The game position it starts from (`game.positions[base]`).
    pub base: usize,
    /// The better line (from before the move), or what the move allowed (after it).
    pub better: bool,
    /// "Instead of 13. Bf4" / "After 13. Bf4".
    pub title: String,
    /// positions[0] is the start; positions[i] follows moves[i - 1].
    pub positions: Vec<Chess>,
    /// Each move with its SAN and its squares for the board.
    pub moves: Vec<(Move, String, (u8, u8))>,
    /// The engine's verdict on each position, once known.
    pub scores: Vec<Option<Score>>,
    /// Position on the board (0: the start).
    pub at: usize,
    pub done: bool,
}

impl Line {
    pub fn last(&self) -> usize {
        self.positions.len() - 1
    }
    /// The evaluation at the move shown, or the latest one before it.
    pub fn score(&self) -> Option<Score> {
        self.scores[..=self.at.min(self.last())]
            .iter()
            .rev()
            .find_map(|s| *s)
    }
}

/// The line, the run finding it, and what the review screen needs to start one.
#[derive(Clone, Copy)]
pub(super) struct LineState {
    pub line: RwSignal<Option<Line>>,
    /// Bumped to stop the search for a line that's no longer shown.
    pub run: StoredValue<u32>,
}

impl LineState {
    pub fn new() -> Self {
        Self {
            line: RwSignal::new(None),
            run: StoredValue::new(0),
        }
    }
    pub fn active(&self) -> bool {
        self.line
            .try_with_untracked(Option::is_some)
            .unwrap_or(false)
    }
    /// Back to the game's own moves.
    pub fn close(&self) {
        if self.active() {
            self.run.update_value(|r| *r = r.wrapping_add(1));
            self.line.set(None);
        }
    }
    /// Steps through the line; false when no line is shown.
    pub fn step(&self, d: isize) -> bool {
        self.line
            .try_update(|l| match l {
                Some(l) => {
                    l.at = l.at.saturating_add_signed(d).min(l.last());
                    true
                }
                None => false,
            })
            .unwrap_or(false)
    }
    pub fn goto(&self, at: usize) {
        self.line.update(|l| {
            if let Some(l) = l {
                l.at = at.min(l.last());
            }
        });
    }

    /// Starts finding the line from `game.positions[base]`, first move shown at once.
    fn start(
        &self,
        game: &Arc<Game>,
        evals: RwSignal<Vec<Option<PosEval>>>,
        base: usize,
        better: bool,
        depth: u32,
    ) {
        let token = self.run.get_value().wrapping_add(1);
        self.run.set_value(token);
        let start = game.positions[base].clone();
        let known = evals.with_untracked(|v| v.get(base).cloned().flatten());
        // The game's move this line is about: the one played from here, or just before.
        let at = if better { base } else { base - 1 };
        let played = format!("{} {}", number(&game.positions[at]), game.moves[at].san);
        let title = if better {
            format!("Better than {played}")
        } else {
            format!("What {played} allows")
        };
        self.line.set(Some(Line {
            base,
            better,
            title,
            positions: vec![start.clone()],
            moves: Vec::new(),
            scores: vec![known.as_ref().map(|e| e.score)],
            at: 0,
            done: false,
        }));
        let (line, run) = (self.line, self.run);
        // Deep enough to be sound, short enough to come quickly.
        let depth = depth.clamp(12, 16);
        spawn_local(async move {
            let mut pos = start;
            let mut known = known;
            for i in 0..=LINE_PLIES {
                let e = match known.take() {
                    Some(e) => e,
                    None => match engine::analyze_position(&pos, depth, LINE_MS).await {
                        Ok(e) => e,
                        Err(_) => break,
                    },
                };
                if run.try_get_value() != Some(token) {
                    return;
                }
                let mv = (i < LINE_PLIES)
                    .then(|| {
                        e.best
                            .as_deref()
                            .and_then(|u| review_core::review::uci_to_move(&pos, u))
                    })
                    .flatten();
                let next = mv.map(|m| {
                    let san = SanPlus::from_move(pos.clone(), m).to_string();
                    let mut after = pos.clone();
                    after.play_unchecked(m);
                    (m, san, after)
                });
                let first = i == 0;
                let _ = line.try_update(|l| {
                    if let Some(l) = l {
                        l.scores[i] = Some(e.score);
                        if let Some((m, san, after)) = &next {
                            let sq = review_core::pgn::move_squares(m);
                            l.moves.push((*m, san.clone(), sq));
                            l.positions.push(after.clone());
                            l.scores.push(None);
                            // The line opens on its first move.
                            if first {
                                l.at = 1;
                            }
                        }
                    }
                });
                match next {
                    Some((_, _, after)) => pos = after,
                    None => break,
                }
            }
            if run.try_get_value() == Some(token) {
                let _ = line.try_update(|l| {
                    if let Some(l) = l {
                        l.done = true;
                    }
                });
            }
        });
    }
}

/// "1." for White's move, "1..." for Black's, from the position it's played in.
fn number(pos: &Chess) -> String {
    let n = pos.fullmoves().get();
    if pos.turn() == Color::White {
        format!("{n}.")
    } else {
        format!("{n}\u{2026}")
    }
}

/// Under the board, for a move that went wrong: how much it cost, and buttons that
/// play out the better line or what the move allowed. While a line is shown: its moves.
pub(super) fn line_strip(
    game: Arc<Game>,
    evals: RwSignal<Vec<Option<PosEval>>>,
    cur_move: Memo<Option<review_core::review::MoveReview>>,
    ply: RwSignal<usize>,
    ls: LineState,
    user_color: Option<Color>,
    depth: RwSignal<u32>,
) -> impl IntoView {
    // Lines need the standard castling rules the engine helpers use.
    let standard = game.mode == shakmaty::CastlingMode::Standard;
    // What the strip says for the move shown: only changes when that move's grade or
    // its two evaluations do, not with every engine result.
    let why = {
        let game = game.clone();
        Memo::new(move |_| {
            let p = ply.get();
            let m = cur_move.get().filter(|m| explained(m.class))?;
            let (before, after) = evals.with(|v| (v[p - 1].clone(), v[p].clone()));
            let (before, after) = (before?, after?);
            let mover = game.positions[p - 1].turn();
            let pct = |s: Score| {
                let w = s.white_win_pct();
                (if mover == Color::White { w } else { 100.0 - w }).round()
            };
            let who = match user_color {
                Some(c) if c == mover => "Your",
                Some(_) => "Your opponent\u{2019}s",
                None if mover == Color::White => "White\u{2019}s",
                None => "Black\u{2019}s",
            };
            let (from, to) = (pct(before.score), pct(after.score));
            let text = if from > to {
                format!("{who} winning chances: {from:.0}%\u{a0}\u{2192}\u{a0}{to:.0}%")
            } else {
                format!("{who} winning chances stay at {to:.0}%")
            };
            let played = played_uci(&game, p);
            let better = standard && before.best.is_some() && before.best != played;
            let allows = standard && after.best.is_some();
            Some((p, text, better, allows, class_color(m.class)))
        })
    };
    move || {
        if let Some(view) = ls.line.with(|l| l.as_ref().map(|l| line_view(l, ls))) {
            return Some(view);
        }
        let (p, text, better, allows, color) = why.get()?;
        let (g1, g2) = (game.clone(), game.clone());
        Some(
            view! {
                <div class="eline" style=format!("--c:{color}")>
                    <p class="eline-why">{text}</p>
                    <div class="eline-acts">
                        {better.then(|| view! {
                            <button class="btn sm eline-btn" on:click=move |_| ls.start(&g1, evals, p - 1, true, depth.get_untracked())>
                                <Ico name="play"/>"Better line"
                            </button>
                        })}
                        {allows.then(|| view! {
                            <button class="btn sm eline-btn" on:click=move |_| ls.start(&g2, evals, p, false, depth.get_untracked())>
                                <Ico name="play"/>"What it allows"
                            </button>
                        })}
                    </div>
                </div>
            }
            .into_any(),
        )
    }
}

/// The played move at `ply` (1-based) in UCI, to tell it apart from the engine's choice.
fn played_uci(game: &Game, ply: usize) -> Option<String> {
    let m = &game.moves.get(ply - 1)?.mv;
    Some(shakmaty::uci::UciMove::from_move(*m, shakmaty::CastlingMode::Standard).to_string())
}

fn line_view(l: &Line, ls: LineState) -> AnyView {
    let (title, label) = (l.title.clone(), l.title.clone());
    let moves = l
        .moves
        .iter()
        .enumerate()
        .map(|(i, (_, san, _))| {
            let pos = &l.positions[i];
            // Numbered at the start and on each of White's moves.
            let no = (i == 0 || pos.turn() == Color::White).then(|| number(pos));
            let at = i + 1;
            let current = l.at == at;
            view! {
                <button class="eline-mv" class:current=current aria-current=current.then_some("step") on:click=move |_| ls.goto(at)>
                    {no.map(|n| view! { <span class="eline-no">{n}</span> })}{san.clone()}
                </button>
            }
        })
        .collect_view();
    let busy = !l.done;
    let start = l.at == 0;
    view! {
        <div class="eline on" role="group" aria-label=label>
            <div class="eline-head">
                <span class="eline-title">{title}</span>
                <button class="btn ghost sm" on:click=move |_| ls.close()>"Back to the game"</button>
            </div>
            <div class="eline-moves">
                <button class="eline-mv start" class:current=start on:click=move |_| ls.goto(0) aria-label="Start of the line">"\u{2022}"</button>
                {moves}
                {busy.then(|| view! { <span class="spinner sm" aria-label="Finding the line"></span> })}
            </div>
        </div>
    }
    .into_any()
}
