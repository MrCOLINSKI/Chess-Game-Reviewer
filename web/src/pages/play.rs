//! A full game against Stockfish at a chosen strength, then a review of it in one click.
//! The game in progress is kept in local storage, so a reload carries on where it was.
use crate::app::{go, Route};
use crate::services::engine::{level_label, DEFAULT_LEVEL, FULL, LEVELS};
use crate::ui::board::{
    board_svg, choose_move, double_tap_guard, piece_id_at, premove_targets, targets, BoardState,
    PlayBoard,
};
use crate::ui::icons::{piece, Ico};
use crate::ui::sound;
use crate::util;
use leptos::prelude::*;
use review_core::pgn::move_squares;
use review_core::play::{ending, taken, to_pgn, Ending};
use review_core::puzzle::move_between;
use review_core::review::uci_to_move;
use shakmaty::{san::SanPlus, uci::UciMove, Chess, Color, Move, Position};
use std::time::Duration;

/// Saved game: "w|b;elo;uci uci …;result" (result empty while it's on).
const SAVE: &str = "play_game";

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    White,
    Black,
    Random,
}

#[derive(Clone, PartialEq)]
enum Over {
    Ended(Ending),
    Resigned,
}

impl Over {
    fn result(&self, side: Color) -> &'static str {
        match self {
            Over::Ended(e) => e.result,
            Over::Resigned if side == Color::White => "0-1",
            Over::Resigned => "1-0",
        }
    }
    /// The line shown when the game ends.
    fn text(&self, side: Color) -> String {
        match self {
            Over::Resigned => "You resigned.".into(),
            Over::Ended(e) if e.result == "1/2-1/2" => format!("Draw by {}.", e.reason),
            Over::Ended(e) => {
                let won = (e.result == "1-0") == (side == Color::White);
                if won {
                    "Checkmate. You win!".into()
                } else {
                    "Checkmate. Stockfish wins.".into()
                }
            }
        }
    }
}

/// A strength as the setup shows it: its size, and what that means.
fn level_parts(elo: u32) -> (String, &'static str) {
    let what = match elo {
        0..=500 => "Beginner",
        501..=900 => "Casual player",
        901..=1300 => "Club player",
        1301..=1800 => "Strong club player",
        1801..=2300 => "Expert",
        2301..FULL => "Master",
        _ => return ("Full".into(), "Stronger than any human"),
    };
    (elo.to_string(), what)
}

#[component]
pub fn Play() -> impl IntoView {
    // The engine downloads while a strength and colour are picked (or a saved game resumes).
    crate::services::engine::sf_warmup();
    let elo = RwSignal::new(
        util::store_get("play_elo")
            .and_then(|v| v.parse().ok())
            .filter(|e| LEVELS.contains(e))
            .unwrap_or(DEFAULT_LEVEL),
    );
    let pick = RwSignal::new(match util::store_get("play_side").as_deref() {
        Some("b") => Pick::Black,
        Some("r") => Pick::Random,
        _ => Pick::White,
    });
    // The game: positions (start first), moves, SAN, the player's side.
    let positions = RwSignal::new(vec![Chess::default()]);
    let moves = RwSignal::new(Vec::<Move>::new());
    let sans = RwSignal::new(Vec::<String>::new());
    let side = RwSignal::new(Color::White);
    let playing = RwSignal::new(false);
    let over = RwSignal::new(None::<Over>);
    let thinking = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let selected = RwSignal::new(None::<u8>);
    let lifted = RwSignal::new(None::<u8>);
    // A move queued during Stockfish's turn, played as soon as it's yours (if legal).
    let premove = RwSignal::new(None::<(u8, u8)>);
    // Bumped to drop an engine reply that's no longer wanted (takeback, new game).
    let token = RwSignal::new(0u32);
    let drawn = StoredValue::new(usize::MAX);

    let save = move || {
        let s = if side.get_untracked() == Color::White {
            "w"
        } else {
            "b"
        };
        let ucis: Vec<String> = moves.with_untracked(|ms| {
            ms.iter()
                .map(|m| m.to_uci(shakmaty::CastlingMode::Standard).to_string())
                .collect()
        });
        let res = over.with_untracked(|o| {
            o.as_ref()
                .map(|o| o.result(side.get_untracked()))
                .unwrap_or("")
        });
        let resigned = matches!(over.get_untracked(), Some(Over::Resigned));
        util::store_set(
            SAVE,
            &format!(
                "{s};{};{};{res}{}",
                elo.get_untracked(),
                ucis.join(" "),
                if resigned { ";r" } else { "" }
            ),
        );
    };

    let push = move |m: Move| {
        let Some(pos) = positions.with_untracked(|p| p.last().cloned()) else {
            return;
        };
        let san = SanPlus::from_move(pos.clone(), m).to_string();
        sound::play_move(&pos, &m);
        let Ok(next) = pos.play(m) else { return };
        // A piece picked up for a premove that has just been taken is let go.
        if selected.get_untracked().is_some_and(|s| {
            next.board().color_at(shakmaty::Square::new(s.into())) != Some(side.get_untracked())
        }) {
            selected.set(None);
        }
        positions.update(|v| v.push(next));
        moves.update(|v| v.push(m));
        sans.update(|v| v.push(san));
        if let Some(e) = positions.with_untracked(|p| ending(p)) {
            let won = (e.result == "1-0") == (side.get_untracked() == Color::White);
            // Nothing left to premove.
            selected.set(None);
            premove.set(None);
            over.set(Some(Over::Ended(e)));
            if e.result != "1/2-1/2" && won {
                set_timeout(|| sound::play("solved"), Duration::from_millis(180));
            }
        }
        save();
    };

    let engine_turn = move || {
        // Only on Stockfish's turn (a take back can land between a move and this).
        let theirs = positions.with_untracked(|p| p.last().map(Position::turn))
            != Some(side.get_untracked());
        if over.get_untracked().is_some() || !theirs || thinking.get_untracked() {
            return;
        }
        let t = token.get_untracked();
        let Some(pos) = positions.with_untracked(|p| p.last().cloned()) else {
            return;
        };
        let fen =
            shakmaty::fen::Fen::from_position(&pos, shakmaty::EnPassantMode::Legal).to_string();
        let strength = elo.get_untracked();
        thinking.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            let res = crate::services::engine::play(&fen, strength).await;
            if token.try_get_untracked() != Some(t) {
                return;
            }
            thinking.set(false);
            match res.ok().and_then(|u| uci_to_move(&pos, &u)) {
                Some(m) => push(m),
                None => error.set(Some("Stockfish couldn\u{2019}t move.".into())),
            }
        });
    };

    let to_move = move || positions.with(|p| p.last().map(Position::turn)) == Some(side.get());
    let your_turn = move || playing.get() && over.get().is_none() && to_move() && !thinking.get();
    let your_turn_now = move || {
        playing.get_untracked()
            && over.get_untracked().is_none()
            && !thinking.get_untracked()
            && positions.with_untracked(|p| p.last().map(Position::turn))
                == Some(side.get_untracked())
    };

    let start = move |_| {
        token.update(|t| *t += 1);
        let s = match pick.get_untracked() {
            Pick::White => Color::White,
            Pick::Black => Color::Black,
            Pick::Random if js_sys::Math::random() < 0.5 => Color::White,
            Pick::Random => Color::Black,
        };
        util::store_set("play_elo", &elo.get_untracked().to_string());
        util::store_set(
            "play_side",
            match pick.get_untracked() {
                Pick::White => "w",
                Pick::Black => "b",
                Pick::Random => "r",
            },
        );
        side.set(s);
        positions.set(vec![Chess::default()]);
        moves.set(Vec::new());
        sans.set(Vec::new());
        over.set(None);
        error.set(None);
        selected.set(None);
        premove.set(None);
        thinking.set(false);
        playing.set(true);
        save();
        if s == Color::Black {
            engine_turn();
        }
    };

    // Carry on with a saved game.
    if let Some(v) = util::store_get(SAVE) {
        let parts: Vec<&str> = v.split(';').collect();
        if let [s, e, ucis, res, rest @ ..] = parts.as_slice() {
            side.set(if *s == "b" {
                Color::Black
            } else {
                Color::White
            });
            if let Some(e) = e.parse().ok().filter(|e| LEVELS.contains(e)) {
                elo.set(e);
            }
            for u in ucis.split_whitespace() {
                let pos = positions.with_untracked(|p| p.last().cloned());
                let m =
                    pos.and_then(|p| u.parse::<UciMove>().ok()?.to_move(&p).ok().map(|m| (p, m)));
                let Some((p, m)) = m else { break };
                let san = SanPlus::from_move(p.clone(), m).to_string();
                let Ok(next) = p.play(m) else { break };
                positions.update(|v| v.push(next));
                moves.update(|v| v.push(m));
                sans.update(|v| v.push(san));
            }
            if rest.first() == Some(&"r") {
                over.set(Some(Over::Resigned));
            } else if !res.is_empty() {
                over.set(positions.with_untracked(|p| ending(p)).map(Over::Ended));
            }
            playing.set(true);
            if over.get_untracked().is_none() && !to_move() {
                engine_turn();
            }
        }
    }

    // Takes back the player's last move (and the engine's reply to it).
    let takeback = move |_| {
        token.update(|t| *t += 1);
        thinking.set(false);
        let n = moves.with_untracked(Vec::len);
        let me_last = positions.with_untracked(|p| p.last().map(Position::turn))
            != Some(side.get_untracked());
        let back = if me_last { 1 } else { 2 }.min(n);
        // Never leave the engine to move at the start as White's opponent.
        let back = if n - back == 0 && side.get_untracked() == Color::Black {
            n.saturating_sub(1)
        } else {
            back
        };
        if back == 0 {
            return;
        }
        positions.update(|v| v.truncate(v.len() - back));
        moves.update(|v| v.truncate(n - back));
        sans.update(|v| v.truncate(n - back));
        over.set(None);
        error.set(None);
        selected.set(None);
        premove.set(None);
        save();
    };

    let resign = move |_| {
        token.update(|t| *t += 1);
        thinking.set(false);
        premove.set(None);
        over.set(Some(Over::Resigned));
        save();
    };

    // Resigning takes a second tap, so a stray one doesn't end the game: the moves played
    // when it was first tapped, until the offer lapses.
    let asked = RwSignal::new(None::<usize>);
    let asking = move || asked.get() == Some(moves.with(Vec::len));
    let ask_resign = move |ev| {
        if asked.get_untracked() == Some(moves.with_untracked(Vec::len)) {
            asked.set(None);
            resign(ev);
            return;
        }
        let now = moves.with_untracked(Vec::len);
        asked.set(Some(now));
        set_timeout(
            move || {
                if asked.try_get_untracked() == Some(Some(now)) {
                    asked.set(None);
                }
            },
            Duration::from_secs(4),
        );
    };

    // Before the player's first move there's nothing to resign: back to the settings.
    let fresh = move || moves.with(Vec::len) <= usize::from(side.get() == Color::Black);
    let abort = move || {
        token.update(|t| *t += 1);
        thinking.set(false);
        premove.set(None);
        selected.set(None);
        util::store_remove(SAVE);
        playing.set(false);
    };

    let review = move |_| {
        let s = side.get_untracked();
        let bot = format!("Stockfish ({})", level_label(elo.get_untracked()));
        let (white, black) = if s == Color::White {
            ("You".to_string(), bot)
        } else {
            (bot, "You".to_string())
        };
        let res = over.with_untracked(|o| o.as_ref().map(|o| o.result(s)).unwrap_or("*"));
        let d = js_sys::Date::new_0();
        let date = format!(
            "{}.{:02}.{:02}",
            d.get_full_year(),
            d.get_month() + 1,
            d.get_date()
        );
        let mut headers = vec![
            ("Event", "Game vs Stockfish".to_string()),
            ("Date", date),
            ("White", white),
            ("Black", black),
            ("Result", res.to_string()),
        ];
        let e = elo.get_untracked();
        if e < FULL {
            headers.push((
                if s == Color::White {
                    "BlackElo"
                } else {
                    "WhiteElo"
                },
                e.to_string(),
            ));
        }
        let text = sans.with_untracked(|sv| to_pgn(&headers, sv, res));
        util::session_set("pgn", &text);
        go(Route::Pgn);
    };

    let play_mine = move |m: Move| {
        push(m);
        set_timeout(
            move || {
                // The page may have gone in the meantime.
                if token.try_get_untracked().is_some() {
                    engine_turn();
                }
            },
            Duration::from_millis(150),
        );
    };
    // `ask`: let the player pick the promotion piece (premoves always make a queen).
    let try_move = move |from: u8, to: u8, ask: bool| {
        let Some(pos) = positions.with_untracked(|p| p.last().cloned()) else {
            return;
        };
        if !ask {
            if let Some(m) = move_between(&pos, from, to, None) {
                selected.set(None);
                play_mine(m);
            }
            return;
        }
        let n = moves.with_untracked(Vec::len);
        let played = choose_move(&pos, from, to, move |m| {
            // Only if the game hasn't moved on while the piece was being picked.
            if moves.try_with_untracked(Vec::len) == Some(n) && your_turn_now() {
                play_mine(m);
            }
        });
        if played {
            selected.set(None);
        }
    };

    // Play the queued move once it's your turn; drop it if it isn't legal any more.
    Effect::new(move |_| {
        if !your_turn() {
            return;
        }
        let Some((from, to)) = premove.get_untracked() else {
            return;
        };
        premove.set(None);
        set_timeout(
            move || {
                if token.try_get_untracked().is_some() && your_turn() {
                    try_move(from, to, false);
                }
            },
            Duration::from_millis(90),
        );
    });

    let on_square = move |sq: u8| {
        if !playing.get_untracked() || over.get_untracked().is_some() {
            return;
        }
        let Some(pos) = positions.with_untracked(|p| p.last().cloned()) else {
            return;
        };
        let own = |s: u8| {
            pos.board()
                .piece_at(shakmaty::Square::new(s as u32))
                .is_some_and(|p| p.color == side.get_untracked())
        };
        if !your_turn() {
            // Stockfish's turn: pick a premove (tap elsewhere to cancel it).
            match selected.get_untracked() {
                Some(from) if from == sq => selected.set(None),
                // Tapping another of your pieces picks it instead; dragging onto one
                // queues a recapture.
                Some(from)
                    if premove_targets(&pos, from).contains(&sq)
                        && (!own(sq) || lifted.get_untracked().is_some()) =>
                {
                    selected.set(None);
                    premove.set(Some((from, sq)));
                }
                _ if own(sq) => {
                    premove.set(None);
                    selected.set(Some(sq));
                }
                _ => {
                    selected.set(None);
                    premove.set(None);
                }
            }
            return;
        }
        match selected.get_untracked() {
            Some(from) if from == sq => selected.set(None),
            Some(_) if own(sq) => selected.set(Some(sq)),
            Some(from) => try_move(from, sq, true),
            None if own(sq) => selected.set(Some(sq)),
            None => {}
        }
    };

    let board = move || {
        positions.with(|ps| {
            let pos = ps.last().expect("start position");
            let n = ps.len();
            let slide = drawn.get_value().wrapping_add(1) == n;
            drawn.set_value(n);
            let sel = selected.get();
            let tg = match sel {
                Some(f) if your_turn() => targets(pos, f),
                Some(f) => premove_targets(pos, f),
                None => Vec::new(),
            };
            board_svg(&BoardState {
                pos,
                flipped: side.get() == Color::Black,
                last: moves.with(|m| m.last().map(move_squares)),
                badge: None,
                arrow: None,
                slide,
                selected: sel,
                targets: &tg,
                verdict: None,
                lifted: lifted.get(),
                hint: None,
                premove: premove.get(),
            })
        })
    };
    let piece_at =
        move |sq: u8| positions.with_untracked(|ps| ps.last().and_then(|p| piece_id_at(p, sq)));

    let status = move || {
        if let Some(o) = over.get() {
            return o.text(side.get());
        }
        if let Some(e) = error.get() {
            return e;
        }
        let waiting = thinking.get() || !to_move();
        if waiting && premove.get().is_some() {
            "Stockfish is thinking\u{2026} Premove set.".into()
        } else if waiting {
            "Stockfish is thinking\u{2026}".into()
        } else if positions.with(|p| p.last().is_some_and(|p| p.is_check())) {
            "Check. Your move.".into()
        } else {
            "Your move.".into()
        }
    };

    let move_list = move || {
        sans.with(|s| {
            s.chunks(2)
                .enumerate()
                .map(|(i, pair)| {
                    view! {
                        <li><span class="pl-no">{i + 1}"."</span><span>{pair[0].clone()}</span><span>{pair.get(1).cloned().unwrap_or_default()}</span></li>
                    }
                })
                .collect_view()
        })
    };

    let setup = move || {
        let level = move || LEVELS.iter().position(|&e| e == elo.get()).unwrap_or(0);
        let start_board = move || {
            board_svg(&BoardState {
                pos: &Chess::default(),
                flipped: pick.get() == Pick::Black,
                last: None,
                badge: None,
                arrow: None,
                slide: false,
                selected: None,
                targets: &[],
                verdict: None,
                lifted: None,
                hint: None,
                premove: None,
            })
        };
        view! {
            <div class="pz-layout pl-new">
                <div class="pl-preview" aria-hidden="true" inner_html=start_board></div>
                <div class="panel pl-setup">
                    <h1>"Play Stockfish"</h1>
                    <div class="pl-field">
                        <div class="pl-level">
                            <span class="pl-elo">{move || level_parts(elo.get()).0}</span>
                            <span class="muted">{move || level_parts(elo.get()).1}</span>
                        </div>
                        <input type="range" class="pl-range" min="0" max=(LEVELS.len() - 1).to_string() step="1"
                            aria-label="Stockfish strength" aria-valuetext=move || level_label(elo.get())
                            prop:value=move || level().to_string()
                            style:--at=move || format!("{}%", level() * 100 / (LEVELS.len() - 1))
                            on:input=move |ev| {
                                if let Some(&e) = event_target_value(&ev).parse::<usize>().ok().and_then(|i| LEVELS.get(i)) { elo.set(e) }
                            }/>
                        <div class="pl-ends muted" aria-hidden="true"><span>"Easier"</span><span>"Harder"</span></div>
                    </div>
                    <div class="pl-field"><span>"You play"</span>
                        <div class="pl-sides" role="group" aria-label="Your colour">
                            {[(Pick::White, "White", "wk"), (Pick::Random, "Random", ""), (Pick::Black, "Black", "bk")].into_iter().map(|(p, l, id)| view! {
                                <button type="button" class="pl-side" class:active=move || pick.get() == p
                                    aria-pressed=move || (pick.get() == p).to_string() on:click=move |_| pick.set(p)>
                                    <span class="pl-king" class:both=id.is_empty() inner_html=if id.is_empty() { piece("wk") + &piece("bk") } else { piece(id) }></span>
                                    {l}
                                </button>
                            }).collect_view()}
                        </div>
                    </div>
                    <button class="btn primary pl-start" on:click=start>"Start game"</button>
                    <p class="muted small">"No clock, and you can take moves back. Review the game when it\u{2019}s over."</p>
                </div>
            </div>
        }
    };

    // One line per player, above and below the board: name, what they've taken, and the lead.
    let player = move |me: bool| {
        let colour = move || if me { side.get() } else { !side.get() };
        let id =
            move |c: Color, r: char| format!("{}{r}", if c == Color::White { 'w' } else { 'b' });
        let theirs = move || !me && thinking.get() && over.get().is_none();
        view! {
            <div class="pl-who" class:turn=move || over.get().is_none() && to_move() == me>
                <span class="pl-face" inner_html=move || piece(&id(colour(), 'k'))></span>
                <span class="pl-name">
                    <b>{if me { "You" } else { "Stockfish" }}</b>
                    {(!me).then(|| view! { <span class="muted">{move || level_parts(elo.get()).0}</span> })}
                </span>
                {move || {
                    let (roles, lead) = positions.with(|ps| moves.with(|ms| taken(ps, ms, colour())));
                    view! {
                        <span class="pl-taken" aria-hidden="true">
                            {roles.chunk_by(|a, b| a == b).map(|g| view! {
                                <span class="pl-group" inner_html=piece(&id(!colour(), g[0].char())).repeat(g.len())></span>
                            }).collect_view()}
                            {(lead > 0).then(|| format!("+{lead}"))}
                        </span>
                    }
                }}
                <span class="pl-dots" class:on=theirs aria-hidden="true"><i></i><i></i><i></i></span>
            </div>
        }
    };

    // The newest move stays in view once the list scrolls.
    let list_el = NodeRef::<leptos::html::Ol>::new();
    Effect::new(move |_| {
        sans.track();
        request_animation_frame(move || {
            if let Some(el) = list_el.try_get_untracked().flatten() {
                el.set_scroll_top(el.scroll_height());
            }
        });
    });

    let one_tap = double_tap_guard();
    let game_panel = move || {
        view! {
            <div class="panel pl-panel" on:click:capture=one_tap>
                <h1 class="visually-hidden">"Play Stockfish"</h1>
                <p class="pl-status" role="status" class:over=move || over.get().is_some() data-over=move || over.get().is_some().then_some("1")>{status}</p>
                {move || (error.get().is_some() && over.get().is_none()).then(|| view! {
                    <button class="btn pl-retry" on:click=move |_| engine_turn()>"Retry"</button>
                })}
                <ol class="pl-moves" node_ref=list_el aria-label="Moves">{move_list}</ol>
                {move || if over.get().is_some() {
                    view! {
                        <div class="pl-actions">
                            <button class="btn primary pl-review" on:click=review disabled=move || moves.with(Vec::is_empty)>"Review this game"</button>
                            <button class="btn" on:click=move |_| { util::store_remove(SAVE); playing.set(false) }>"New game"</button>
                        </div>
                    }.into_any()
                } else {
                    view! {
                        <div class="pz-toolbar">
                            <button class="pz-tool" on:click=takeback disabled=move || moves.with(Vec::is_empty) || (moves.with(Vec::len) == 1 && side.get() == Color::Black)>
                                <span class="pz-tool-ico"><Ico name="restart"/></span>"Take back"</button>
                            <button class="pz-tool pl-resign" on:click=move |ev| if fresh() { abort() } else { ask_resign(ev) }>
                                <span class="pz-tool-ico" inner_html=crate::ui::icons::ui("cross")></span>{move || if fresh() { "Cancel" } else if asking() { "Sure?" } else { "Resign" }}</button>
                        </div>
                    }.into_any()
                }}
            </div>
        }
    };

    view! {
        <section class="puzzles play">
            {move || if playing.get() {
                view! {
                    <div class="pz-layout">
                        <div class="pz-main" data-moves=move || moves.with(Vec::len)>
                            {player(false)}
                            <PlayBoard html=Signal::derive(board) flipped=Signal::derive(move || side.get() == Color::Black)
                                selected=selected lifted=lifted piece_at=piece_at on_square=on_square side=Signal::derive(move || side.get())/>
                            {player(true)}
                        </div>
                        {game_panel}
                    </div>
                }.into_any()
            } else {
                setup().into_any()
            }}
        </section>
    }
}
