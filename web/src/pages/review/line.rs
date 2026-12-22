//! Playing out an engine line on the review board: the better move and what follows
//! it, or the reply a bad move allowed. The engine finds the line a move at a time,
//! so its first moves show at once and the rest arrive as they are found.
use super::*;
use shakmaty::san::SanPlus;
use shakmaty::{Chess, Move};

/// The button that closes a line.
const BACK: &str = ".eline-back";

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
    /// The run that finds it: another line, or the same one started over, has another id.
    pub id: u32,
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
    /// Closes the line from the keyboard: focus goes back to the button that opened it.
    pub fn close_to_button(&self) {
        let better = self
            .line
            .try_with_untracked(|l| l.as_ref().map(|l| l.better));
        self.close();
        focus_soon(if better.flatten() == Some(true) {
            ".eline-btn[data-line=better]"
        } else {
            ".eline-btn[data-line=allows]"
        });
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
        let Some(token) = self.run.try_get_value().map(|r| r.wrapping_add(1)) else {
            return;
        };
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
            id: token,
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

    /// Keeps the line shown in step with the review: one started on the quick first pass
    /// starts over when the deeper pass prefers another move (the comment names that one),
    /// and closes when the game's own move turns out to be the best.
    pub fn follow(
        &self,
        game: Arc<Game>,
        evals: RwSignal<Vec<Option<PosEval>>>,
        depth: RwSignal<u32>,
    ) {
        let ls = *self;
        Effect::new(move |_| {
            let Some((base, better, first)) = ls.line.with(|l| {
                l.as_ref()
                    .and_then(|l| Some((l.base, l.better, l.moves.first()?.0)))
            }) else {
                return;
            };
            let best = evals.with(|v| {
                let e = v.get(base)?.as_ref()?;
                review_core::review::uci_to_move(&game.positions[base], e.best.as_deref()?)
            });
            match best {
                Some(b) if b == first => {}
                Some(b) if better && b == game.moves[base].mv => ls.close(),
                Some(_) => ls.start(&game, evals, base, better, depth.get_untracked()),
                None => {}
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

/// Beside the move's comment (under the board on phones), for a move that went wrong: how much it cost, and buttons that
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
    // What the strip says for the move shown: only changes when that move's grade or
    // its two evaluations do, not with every engine result.
    let why = {
        let game = game.clone();
        Memo::new(move |_| {
            let p = ply.get();
            cur_move.get().filter(|m| explained(m.class))?;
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
            let better = before
                .best
                .as_ref()
                .is_some_and(|b| *b != game.moves[p - 1].uci);
            let allows = after.best.is_some();
            Some((p, text, better, allows))
        })
    };
    // Built once per line: the moves are added to it, so a tap or the keyboard's place is
    // never lost to a redraw.
    let open = Memo::new(move |_| ls.line.with(Option::is_some));
    move || {
        if open.get() {
            return Some(line_view(ls));
        }
        let (p, text, better, allows) = why.get()?;
        let (g1, g2) = (game.clone(), game.clone());
        Some(
            view! {
                <div class="eline">
                    <p class="eline-why">{text}</p>
                    <div class="eline-acts">
                        {better.then(|| view! {
                            <button class="btn sm eline-btn" data-line="better" on:click=move |ev| {
                                ls.start(&g1, evals, p - 1, true, depth.get_untracked());
                                if by_keyboard(&ev) { focus_soon(BACK) }
                            }>
                                <Ico name="play"/>"Better line"
                            </button>
                        })}
                        {allows.then(|| view! {
                            <button class="btn sm eline-btn" data-line="allows" on:click=move |ev| {
                                ls.start(&g2, evals, p, false, depth.get_untracked());
                                if by_keyboard(&ev) { focus_soon(BACK) }
                            }>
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

/// The line on the board: its title, its moves and the way back to the game.
fn line_view(ls: LineState) -> AnyView {
    let title = Memo::new(move |_| {
        ls.line
            .with(|l| l.as_ref().map(|l| l.title.clone()).unwrap_or_default())
    });
    let at = Memo::new(move |_| ls.line.with(|l| l.as_ref().map(|l| l.at)));
    let busy = Memo::new(move |_| ls.line.with(|l| l.as_ref().is_some_and(|l| !l.done)));
    // (line, place in it, number, move): numbered at the start and on each of White's moves.
    let moves = move || {
        ls.line.with(|l| {
            let Some(l) = l else { return Vec::new() };
            l.moves
                .iter()
                .zip(&l.positions)
                .enumerate()
                .map(|(i, ((_, san, _), pos))| {
                    let no = (i == 0 || pos.turn() == Color::White).then(|| number(pos));
                    (l.id, i + 1, no, san.clone())
                })
                .collect::<Vec<_>>()
        })
    };
    view! {
        <div class="eline on" role="group" aria-label=title>
            <div class="eline-head">
                <span class="eline-title">{title}</span>
                <button class="btn ghost sm eline-back" on:click=move |ev| {
                    if by_keyboard(&ev) { ls.close_to_button() } else { ls.close() }
                }>"Back to the game"</button>
            </div>
            <div class="eline-moves">
                <button class="eline-mv start" class:current=move || at.get() == Some(0) on:click=move |_| ls.goto(0) aria-label="Start of the line">"\u{2022}"</button>
                <For each=moves key=|m| (m.0, m.1) let:m>
                    <button class="eline-mv" class:current=move || at.get() == Some(m.1) aria-current=move || (at.get() == Some(m.1)).then_some("step") on:click=move |_| ls.goto(m.1)>
                        {m.2.map(|n| view! { <span class="eline-no">{n}</span> })}{m.3}
                    </button>
                </For>
                <Show when=move || busy.get()><span class="spinner sm" role="img" aria-label="Finding the line"></span></Show>
            </div>
        </div>
    }
    .into_any()
}
