//! Play a friend: two devices share a room code (moves go through a small relay),
//! or one device is passed between players.
use crate::app::{go, Route};
use crate::board::{board_svg, piece_id_at, targets, BoardState, PlayBoard};
use crate::icons::Ico;
use crate::review_view::{ICON_FIRST, ICON_FLIP, ICON_LAST, ICON_NEXT, ICON_PREV};
use crate::{sound, util};
use leptos::prelude::*;
use review_core::duel::{Game, Offer};
use review_core::pgn::move_squares;
use review_core::puzzle::move_between;
use serde::{Deserialize, Serialize};
use shakmaty::{Chess, Color, Move, Position};
use std::time::Duration;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{MessageEvent, WebSocket};

/// Room codes: no 0/O, 1/I/L, so they're easy to read out and type.
const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
pub const LOCAL: &str = "local";

fn new_code() -> String {
    (0..4)
        .map(|_| ALPHABET[(js_sys::Math::random() * ALPHABET.len() as f64) as usize] as char)
        .collect()
}

/// A random id for this browser, so a reload keeps your seat.
fn my_id() -> String {
    if let Some(id) = util::store_get("pid") {
        return id;
    }
    let id = format!(
        "{:x}{:x}",
        (js_sys::Math::random() * 1e15) as u64,
        js_sys::Date::now() as u64
    );
    util::store_set("pid", &id);
    id
}

pub fn valid_code(c: &str) -> bool {
    c.len() == 4 && c.bytes().all(|b| ALPHABET.contains(&b))
}

fn room_url(code: &str) -> String {
    let loc = util::window().location();
    format!(
        "{}{}#/play/{code}",
        loc.origin().unwrap_or_default(),
        loc.pathname().unwrap_or_else(|_| "/".into())
    )
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum Msg {
    State(Game),
    Peers { n: u32 },
}

#[component]
pub fn PlayLobby() -> impl IntoView {
    // "w", "b" or "r" (random).
    let pick = RwSignal::new(util::store_get("play_side").unwrap_or_else(|| "r".into()));
    let code = RwSignal::new(String::new());
    let err = RwSignal::new(None::<&'static str>);
    let create = move |_| {
        let c = new_code();
        let p = pick.get_untracked();
        util::store_set("play_side", &p);
        util::session_set("play_new", &format!("{c}:{p}"));
        go(Route::PlayRoom(c));
    };
    let join = move || {
        let c: String = code
            .get_untracked()
            .to_ascii_uppercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        if valid_code(&c) {
            go(Route::PlayRoom(c));
        } else {
            err.set(Some("Codes are 4 letters and digits, like K7QM."));
        }
    };
    let sides = [("w", "White"), ("r", "Random"), ("b", "Black")];
    view! {
        <section class="play-lobby">
            <div class="play-intro">
                <h1>"Play a friend"</h1>
                <p class="sub">"Two phones on any connection: one starts a game, the other scans the code or types it in. Or share one device."</p>
            </div>
            <div class="play-cards">
                <div class="card play-card">
                    <h2>"Start a game"</h2>
                    <div class="site-pick" role="group" aria-label="Your colour">
                        {sides.into_iter().map(|(k, label)| view! {
                            <button type="button" class="site-opt" class:active=move || pick.get() == k
                                aria-pressed=move || (pick.get() == k).to_string() on:click=move |_| pick.set(k.to_string())>{label}</button>
                        }).collect_view()}
                    </div>
                    <button class="btn primary play-go" on:click=create>"Create game"</button>
                    <p class="muted small">"You get a code and a QR code for your friend."</p>
                </div>
                <div class="card play-card">
                    <h2>"Join a game"</h2>
                    <form class="search play-join" on:submit=move |ev| { ev.prevent_default(); join(); }>
                        <input type="text" placeholder="Code" maxlength="6" autocapitalize="characters" autocomplete="off" spellcheck="false"
                            aria-label="Game code"
                            prop:value=move || code.get()
                            on:input=move |ev| { err.set(None); code.set(event_target_value(&ev).to_ascii_uppercase()) }/>
                        <button class="btn primary" type="submit">"Join"</button>
                    </form>
                    {move || err.get().map(|e| view! { <p class="err small">{e}</p> })}
                    <p class="muted small">"Or scan your friend’s QR code with the camera app."</p>
                </div>
                <div class="card play-card">
                    <h2>"One device"</h2>
                    <p class="muted small">"Pass the phone, or play across the table."</p>
                    <button class="btn play-go" on:click=move |_| go(Route::PlayRoom(LOCAL.into()))>"Pass and play"</button>
                </div>
            </div>
        </section>
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Net {
    Connecting,
    Online,
    Offline,
}

/// Everything the socket callbacks touch (all Copy, so they can be captured freely).
#[derive(Clone, Copy)]
struct Link {
    game: RwSignal<Game>,
    peers: RwSignal<u32>,
    net: RwSignal<Net>,
    /// No game at this code (and we didn't create it).
    missing: RwSignal<bool>,
    ws: StoredValue<Option<WebSocket>, LocalStorage>,
    alive: StoredValue<bool>,
    tries: StoredValue<u32>,
    got_state: StoredValue<bool>,
    me: StoredValue<String>,
    /// Colour asked for when creating ("w"/"b"/"r"), if we're creating this room.
    create: StoredValue<Option<String>>,
}

impl Link {
    fn send(self, g: &Game) {
        if let Some(ws) = self.ws.try_get_value().flatten() {
            if let Ok(s) = serde_json::to_string(&Msg::State(g.clone())) {
                let _ = ws.send_with_str(&s);
            }
        }
    }

    /// Make a new game here, with us in the seat we asked for.
    fn start(self, pref: Option<String>) {
        let me = self.me.get_value();
        let white = match pref.as_deref() {
            Some("w") => true,
            Some("b") => false,
            _ => js_sys::Math::random() < 0.5,
        };
        let mut g = if white {
            Game::new(Some(me), None)
        } else {
            Game::new(None, Some(me))
        };
        g.v = self.game.get_untracked().v.max(1);
        self.missing.set(false);
        self.game.set(g.clone());
        self.send(&g);
    }

    fn on_text(self, text: &str) {
        if text == "pong" {
            return;
        }
        let Ok(msg) = serde_json::from_str::<Msg>(text) else {
            return;
        };
        match msg {
            Msg::Peers { n } => {
                let _ = self.peers.try_set(n);
            }
            Msg::State(g) => {
                self.got_state.set_value(true);
                let _ = self.missing.try_set(false);
                let Some(cur) = self.game.try_get_untracked() else {
                    return;
                };
                if g.newer_than(&cur) {
                    // The other player's move: play its sound.
                    if g.round == cur.round
                        && g.moves.len() == cur.moves.len() + 1
                        && g.moves.starts_with(&cur.moves)
                    {
                        let (ps, ms) = g.replay();
                        if let (Some(p), Some(m)) = (ps.get(ps.len().saturating_sub(2)), ms.last()) {
                            sound::play_move(p, m);
                        }
                    }
                    self.game.set(g.clone());
                    let mut mine = g;
                    if mine.sit(&self.me.get_value(), None) {
                        self.game.set(mine.clone());
                        self.send(&mine);
                    }
                } else if cur.newer_than(&g) && cur.v > 0 {
                    // We have changes the room missed (e.g. made while it reconnected).
                    self.send(&cur);
                }
            }
        }
    }
}

fn connect(code: String, l: Link) {
    if !l.alive.try_get_value().unwrap_or(false) {
        return;
    }
    let loc = util::window().location();
    let proto = if loc.protocol().unwrap_or_default() == "https:" { "wss" } else { "ws" };
    let url = format!("{proto}://{}/api/room/{code}", loc.host().unwrap_or_default());
    let Ok(ws) = WebSocket::new(&url) else {
        retry(code, l);
        return;
    };
    let _ = l.net.try_set(Net::Connecting);

    let ws2 = ws.clone();
    let onopen = Closure::<dyn Fn()>::new(move || {
        if !l.alive.try_get_value().unwrap_or(false) {
            let _ = ws2.close();
            return;
        }
        l.tries.set_value(0);
        let _ = l.net.try_set(Net::Online);
        // The room sends its game straight away; if nothing comes, it's new.
        set_timeout(
            move || {
                if l.alive.try_get_value() != Some(true) || l.got_state.get_value() {
                    return;
                }
                if l.game.get_untracked().v > 0 {
                    // We already had the game (the room expired?): put it back.
                    l.send(&l.game.get_untracked());
                } else if let Some(pref) = l.create.get_value() {
                    l.create.set_value(None);
                    l.start(Some(pref));
                } else {
                    l.missing.set(true);
                }
            },
            Duration::from_millis(900),
        );
    });
    let onmsg = Closure::<dyn Fn(MessageEvent)>::new(move |e: MessageEvent| {
        if let Some(t) = e.data().as_string() {
            l.on_text(&t);
        }
    });
    let ws3 = ws.clone();
    let code2 = code.clone();
    let onclose = Closure::<dyn Fn()>::new(move || {
        // Only react for the current socket.
        let current = l
            .ws
            .try_get_value()
            .flatten()
            .is_some_and(|w| w == ws3);
        if !current {
            return;
        }
        l.ws.set_value(None);
        let _ = l.net.try_set(Net::Offline);
        let _ = l.peers.try_set(0);
        retry(code2.clone(), l);
    });
    ws.set_onopen(Some(onopen.as_ref().unchecked_ref()));
    ws.set_onmessage(Some(onmsg.as_ref().unchecked_ref()));
    ws.set_onclose(Some(onclose.as_ref().unchecked_ref()));
    onopen.forget();
    onmsg.forget();
    onclose.forget();
    if let Some(old) = l.ws.get_value() {
        let _ = old.close();
    }
    l.got_state.set_value(false);
    l.ws.set_value(Some(ws));
}

fn retry(code: String, l: Link) {
    if !l.alive.try_get_value().unwrap_or(false) {
        return;
    }
    let n = l.tries.get_value();
    l.tries.set_value(n + 1);
    let ms = (500u64 << n.min(4)).min(8000);
    set_timeout(move || {
        if l.ws.try_get_value().flatten().is_none() {
            connect(code, l)
        }
    }, Duration::from_millis(ms));
}

/// Inline SVG QR code for a link.
fn qr_svg(url: &str) -> String {
    use qrcode::render::svg;
    qrcode::QrCode::new(url.as_bytes())
        .map(|c| {
            c.render::<svg::Color>()
                .min_dimensions(168, 168)
                .quiet_zone(true)
                .dark_color(svg::Color("#1d2420"))
                .light_color(svg::Color("#ffffff"))
                .build()
        })
        .unwrap_or_default()
}

#[component]
pub fn PlayRoom(code: String) -> impl IntoView {
    let local = code == LOCAL;
    let me = if local { LOCAL.to_string() } else { my_id() };
    let create = util::session_get("play_new")
        .and_then(|s| s.strip_prefix(&format!("{code}:")).map(str::to_string));
    let start = if local {
        util::session_get("play_local")
            .and_then(|s| serde_json::from_str::<Game>(&s).ok())
            .unwrap_or_else(|| Game::new(Some(LOCAL.into()), Some(LOCAL.into())))
    } else {
        Game::default()
    };
    let link = Link {
        game: RwSignal::new(start),
        peers: RwSignal::new(0),
        net: RwSignal::new(if local { Net::Online } else { Net::Connecting }),
        missing: RwSignal::new(false),
        ws: StoredValue::new_local(None),
        alive: StoredValue::new(true),
        tries: StoredValue::new(0),
        got_state: StoredValue::new(false),
        me: StoredValue::new(me.clone()),
        create: StoredValue::new(create),
    };
    let game = link.game;

    if !local {
        connect(code.clone(), link);
        // Phones drop sockets in the background: reconnect as soon as the tab is back.
        let code2 = code.clone();
        let vis = Closure::<dyn Fn()>::new(move || {
            let visible = util::window()
                .document()
                .is_some_and(|d| d.visibility_state() == web_sys::VisibilityState::Visible);
            if visible && link.alive.try_get_value() == Some(true) && link.ws.get_value().is_none() {
                link.tries.set_value(0);
                connect(code2.clone(), link);
            }
        });
        if let Some(d) = util::window().document() {
            let _ = d.add_event_listener_with_callback("visibilitychange", vis.as_ref().unchecked_ref());
        }
        vis.forget();
        // Keep the socket warm through idle proxies.
        let ping = set_interval_with_handle(
            move || {
                if let Some(ws) = link.ws.try_get_value().flatten() {
                    if ws.ready_state() == WebSocket::OPEN {
                        let _ = ws.send_with_str("ping");
                    }
                }
            },
            Duration::from_secs(25),
        )
        .ok();
        on_cleanup(move || {
            link.alive.set_value(false);
            if let Some(p) = ping {
                p.clear();
            }
            if let Some(ws) = link.ws.get_value() {
                let _ = ws.close();
            }
        });
    }

    // Derived game view.
    let replay = Memo::new(move |_| game.with(|g| g.replay()));
    let len = move || replay.with(|(_, ms)| ms.len());
    let my_color = move || {
        if local {
            None
        } else {
            game.with(|g| g.color_of(&link.me.get_value()))
        }
    };
    let outcome = Memo::new(move |_| game.with(|g| g.outcome()));
    let seated = move || game.with(|g| g.white.is_some() && g.black.is_some());

    // Viewing an earlier move (None: follow the game).
    let view_ply = RwSignal::new(None::<usize>);
    let ply = move || view_ply.get().unwrap_or_else(len).min(len());
    let selected = RwSignal::new(None::<u8>);
    let lifted = RwSignal::new(None::<u8>);
    let flipped = RwSignal::new(false);
    let auto_flip = RwSignal::new(local && util::store_get("play_autoflip").as_deref() == Some("1"));
    // Face your own side; follow the side to move when auto-flipping on one device.
    Effect::new(move |prev: Option<Option<Color>>| {
        let c = my_color();
        if c != prev.flatten() {
            flipped.set(c == Some(Color::Black));
        }
        c
    });
    Effect::new(move |_| {
        let n = len();
        if auto_flip.get() {
            flipped.set(n % 2 == 1);
        }
    });
    let round = Memo::new(move |_| game.with(|g| g.round));
    Effect::new(move |_| {
        round.track();
        view_ply.set(None);
        selected.set(None);
    });
    if local {
        Effect::new(move |_| {
            if let Ok(s) = serde_json::to_string(&game.get()) {
                util::session_set("play_local", &s);
            }
        });
    }

    let can_move = move || {
        let n = len();
        view_ply.get_untracked().is_none_or(|p| p >= n)
            && outcome.with_untracked(|o| o.is_none())
            && link.net.get_untracked() == Net::Online
            && (local || (seated() && my_color() == Some(if n % 2 == 0 { Color::White } else { Color::Black })))
    };

    let act = move |f: &dyn Fn(&mut Game) -> bool| {
        let mut g = game.get_untracked();
        if f(&mut g) {
            game.set(g.clone());
            if !local {
                link.send(&g);
            }
        }
    };

    let play = move |m: Move| {
        let before = replay.with_untracked(|(ps, _)| ps.last().cloned());
        let me = link.me.get_value();
        act(&|g| g.play(&me, m, local));
        if let Some(b) = before {
            sound::play_move(&b, &m);
        }
        if outcome.with_untracked(|o| o.is_some()) {
            sound::play("solved");
        }
    };

    let on_square = move |sq: u8| {
        if !can_move() {
            return;
        }
        let Some(pos) = replay.with_untracked(|(ps, _)| ps.last().cloned()) else {
            return;
        };
        let own = pos
            .board()
            .piece_at(shakmaty::Square::new(sq as u32))
            .is_some_and(|pc| pc.color == pos.turn());
        match selected.get_untracked() {
            Some(f) if f == sq => selected.set(None),
            Some(_) if own => selected.set(Some(sq)),
            Some(from) => {
                if let Some(mv) = move_between(&pos, from, sq, None) {
                    selected.set(None);
                    play(mv);
                }
            }
            None if own => selected.set(Some(sq)),
            None => {}
        }
    };
    // Whose pieces can be picked up: yours, or the side to move on one device.
    let side = Signal::derive(move || {
        if local {
            if len() % 2 == 0 { Color::White } else { Color::Black }
        } else {
            my_color().unwrap_or(Color::White)
        }
    });

    let drawn = StoredValue::new(0usize);
    let board_html = move || {
        let p = ply();
        let slide = drawn.get_value().wrapping_add(1) == p;
        drawn.set_value(p);
        replay.with(|(ps, ms)| {
            let pos: &Chess = &ps[p];
            let sel = selected.get();
            let tg = sel.map(|f| targets(pos, f)).unwrap_or_default();
            board_svg(&BoardState {
                pos,
                flipped: flipped.get(),
                last: (p > 0).then(|| move_squares(&ms[p - 1])),
                badge: None,
                arrow: None,
                slide,
                selected: sel,
                targets: &tg,
                verdict: None,
                lifted: lifted.get(),
                hint: None,
            })
        })
    };
    let goto = move |p: usize| {
        selected.set(None);
        view_ply.set(if p >= len() { None } else { Some(p) });
    };
    let step = move |d: i32| goto((ply() as i32 + d).clamp(0, len() as i32) as usize);
    let kb = window_event_listener(leptos::ev::keydown, move |ev| {
        let typing = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|e| matches!(e.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"));
        if typing {
            return;
        }
        match ev.key().as_str() {
            "ArrowLeft" => step(-1),
            "ArrowRight" => step(1),
            _ => {}
        }
    });
    on_cleanup(move || kb.remove());

    let sans = Memo::new(move |_| {
        replay.with(|(ps, ms)| {
            ps.iter()
                .zip(ms)
                .map(|(p, m)| shakmaty::san::San::from_move(p, *m).to_string())
                .collect::<Vec<_>>()
        })
    });
    let move_list = move || {
        sans.with(|sans| {
            if sans.is_empty() {
                return view! { <p class="muted small play-nomoves">"No moves yet."</p> }.into_any();
            }
            (0..sans.len().div_ceil(2))
                .map(|r| {
                    let cell = |i: usize| {
                        sans.get(i).cloned().map(|s| {
                            view! {
                                <button class="mv" class:current=move || ply() == i + 1
                                    on:click=move |_| goto(i + 1)><span class="san">{s}</span></button>
                            }
                        })
                    };
                    view! { <div class="mrow"><span class="mno">{format!("{}.", r + 1)}</span>{cell(2 * r)}{cell(2 * r + 1)}</div> }
                })
                .collect_view()
                .into_any()
        })
    };

    let color_name = |c: Color| if c == Color::White { "White" } else { "Black" };
    let friend_here = move || link.peers.get() >= 2;

    // The main message above the board.
    let headline = move || -> (String, String, &'static str) {
        let n = len();
        let turn = if n % 2 == 0 { Color::White } else { Color::Black };
        if let Some(o) = outcome.get() {
            let title = match (o.winner, my_color()) {
                (None, _) => "Draw".to_string(),
                (Some(w), Some(c)) if w == c => "You won".to_string(),
                (Some(_), Some(_)) => "You lost".to_string(),
                (Some(w), None) => format!("{} wins", color_name(w)),
            };
            return (title, format!("By {}. {}", o.why, o.result.replace("1/2", "½")), "end");
        }
        if !local && link.net.get() != Net::Online {
            return (
                "Reconnecting…".into(),
                "Your moves will go through once you’re back online.".into(),
                "wait",
            );
        }
        if local {
            return (
                format!("{} to move", color_name(turn)),
                if n == 0 { "Tap a piece, or drag it.".into() } else { String::new() },
                if turn == Color::White { "white" } else { "black" },
            );
        }
        let Some(mine) = my_color() else {
            return ("Watching".into(), "Both seats are taken.".into(), "wait");
        };
        if !seated() {
            return (
                "Waiting for your friend".into(),
                format!("You play {}. Send them this code.", color_name(mine)),
                "wait",
            );
        }
        if turn == mine {
            ("Your move".into(), format!("You play {}.", color_name(mine)), if mine == Color::White { "white" } else { "black" })
        } else {
            (
                "Their move".into(),
                if friend_here() { "Your friend is thinking…".into() } else { "Your friend left the page. Their seat stays theirs.".into() },
                "wait",
            )
        }
    };

    // Offers from the other player.
    let incoming = move || {
        game.with(|g| {
            g.offer
                .clone()
                .filter(|(by, _)| local || *by != link.me.get_value())
                .map(|(_, k)| k)
        })
    };
    let outgoing = move || {
        (!local)
            .then(|| {
                game.with(|g| {
                    g.offer
                        .clone()
                        .filter(|(by, _)| *by == link.me.get_value())
                        .map(|(_, k)| k)
                })
            })
            .flatten()
    };
    let offer_text = |k: Offer| match k {
        Offer::Draw => "offers a draw",
        Offer::Takeback => "asks to take back their move",
        Offer::Rematch => "wants a rematch (colours swap)",
    };
    let confirm_resign = RwSignal::new(false);
    let resign = move |_| {
        if !confirm_resign.get_untracked() {
            confirm_resign.set(true);
            set_timeout(move || { let _ = confirm_resign.try_set(false); }, Duration::from_secs(3));
            return;
        }
        confirm_resign.set(false);
        let me = link.me.get_value();
        if local {
            // The side to move resigns.
            let loser = if len() % 2 == 0 { "0-1" } else { "1-0" };
            act(&|g| {
                g.result = Some(loser.into());
                g.reason = Some("resign".into());
                g.v += 1;
                true
            });
        } else {
            act(&|g| g.resign(&me));
        }
        sound::play("solved");
    };
    let propose = move |k: Offer| {
        let me = link.me.get_value();
        act(&|g| g.propose(&me, k));
    };
    let accept = move |_| {
        let me = link.me.get_value();
        act(&|g| g.accept(&me));
    };
    let decline = move |_| act(&|g| g.clear_offer());
    // One device: undo and new game happen straight away.
    let local_undo = move |_| {
        act(&|g| {
            if g.moves.is_empty() {
                return false;
            }
            g.moves.pop();
            g.result = None;
            g.reason = None;
            g.v += 1;
            true
        })
    };
    let local_new = move |_| {
        act(&|g| {
            *g = Game {
                v: g.v + 1,
                round: g.round + 1,
                ..Game::new(Some(LOCAL.into()), Some(LOCAL.into()))
            };
            true
        })
    };

    let review = move |_| {
        let g = game.get_untracked();
        let (w, b) = match my_color() {
            Some(Color::White) => ("You", "Friend"),
            Some(Color::Black) => ("Friend", "You"),
            None => ("White", "Black"),
        };
        let d = js_sys::Date::new_0();
        let date = format!("{}.{:02}.{:02}", d.get_full_year(), d.get_month() + 1, d.get_date());
        util::session_set("pgn", &g.pgn(w, b, &date));
        go(Route::Pgn);
    };

    let url = room_url(&code);
    let qr = qr_svg(&url);
    let copied = RwSignal::new(false);
    let share = {
        let url = url.clone();
        let code = code.clone();
        move |_| {
            let nav = util::window().navigator();
            let can_share = js_sys::Reflect::has(&nav, &"share".into()).unwrap_or(false);
            if can_share {
                let data = web_sys::ShareData::new();
                data.set_title("Play chess with me");
                data.set_text(&format!("Join my game on Hindsight. Code {code}"));
                data.set_url(&url);
                let _ = nav.share_with_data(&data);
            } else {
                let _ = nav.clipboard().write_text(&url);
                copied.set(true);
                set_timeout(move || { let _ = copied.try_set(false); }, Duration::from_secs(2));
            }
        }
    };
    let show_invite = move || !local && !seated() && my_color().is_some();
    let code_view = code.clone();
    let code_missing = code.clone();

    let actions = move || {
        let over = outcome.with(|o| o.is_some());
        let n = len();
        if local {
            return view! {
                <button class="btn" disabled=move || len() == 0 on:click=local_undo><Ico name="back"/>"Undo"</button>
                <button class="btn" class:primary=over on:click=local_new><Ico name="restart"/>"New game"</button>
                {(!over).then(|| view! {
                    <button class="btn" on:click=resign>{move || if confirm_resign.get() { "Tap again to resign" } else { "Resign" }}</button>
                })}
                {over.then(|| view! { <button class="btn" on:click=review><Ico name="gauge"/>"Review game"</button> })}
                <button class="btn" class:active=move || auto_flip.get() aria-pressed=move || auto_flip.get().to_string()
                    on:click=move |_| { let v = !auto_flip.get_untracked(); util::store_set("play_autoflip", if v { "1" } else { "0" }); auto_flip.set(v); if !v { flipped.set(false) } }>
                    {move || if auto_flip.get() { "Auto-flip: on" } else { "Auto-flip: off" }}</button>
            }.into_any();
        }
        if my_color().is_none() || !seated() {
            return ().into_any();
        }
        let me = link.me.get_value();
        let can_takeback = game.with(|g| g.takeback_plies(&me) > 0);
        if over {
            view! {
                <button class="btn primary" disabled=move || outgoing() == Some(Offer::Rematch) on:click=move |_| propose(Offer::Rematch)>
                    <Ico name="restart"/>{move || if outgoing() == Some(Offer::Rematch) { "Rematch asked" } else { "Rematch" }}</button>
                <button class="btn" on:click=review><Ico name="gauge"/>"Review game"</button>
            }.into_any()
        } else {
            view! {
                <button class="btn" disabled=move || !can_takeback || outgoing().is_some() on:click=move |_| propose(Offer::Takeback)>"Takeback"</button>
                <button class="btn" disabled=move || n == 0 || outgoing().is_some() on:click=move |_| propose(Offer::Draw)>"Offer draw"</button>
                <button class="btn" class:danger=move || confirm_resign.get() on:click=resign>{move || if confirm_resign.get() { "Tap again" } else { "Resign" }}</button>
            }.into_any()
        }
    };

    view! {
        <section class="play-page">
            <div class="review-head">
                <button class="btn ghost" on:click=move |_| go(Route::Play)><Ico name="back"/>"Play"</button>
                <div class="review-title">
                    <h2>{if local { "Pass and play".to_string() } else { format!("Game {code_view}") }}</h2>
                    {(!local).then(|| view! {
                        <div class="play-net muted small">
                            <span class="net-dot" class:on=move || link.net.get() == Net::Online && friend_here() class:off=move || link.net.get() != Net::Online></span>
                            {move || match link.net.get() {
                                Net::Connecting => "Connecting…",
                                Net::Offline => "Offline. Retrying…",
                                Net::Online if friend_here() => "Friend connected",
                                Net::Online => "Friend not connected",
                            }}
                        </div>
                    })}
                </div>
            </div>
            {move || link.missing.get().then(|| {
                let c = code_missing.clone();
                view! {
                    <div class="empty">
                        <div class="empty-ico" inner_html=crate::icons::piece("bp")></div>
                        <p>{format!("No game with the code {c} yet. Check it with your friend, or start one with this code.")}</p>
                        <div class="row center">
                            <button class="btn" on:click=move |_| go(Route::Play)>"Back"</button>
                            <button class="btn primary" on:click=move |_| link.start(None)>"Start it here"</button>
                        </div>
                    </div>
                }
            })}
            <div class="pz-layout" class:hidden=move || link.missing.get() class:waiting=show_invite>
                <div class="pz-main">
                    {move || {
                        let (title, text, kind) = headline();
                        let ico = match kind {
                            "white" => view! { <span class="pz-side" inner_html=crate::icons::piece("wk")></span> }.into_any(),
                            "black" => view! { <span class="pz-side" inner_html=crate::icons::piece("bk")></span> }.into_any(),
                            "end" => view! { <span class="pz-ico good" inner_html=crate::icons::ui("check")></span> }.into_any(),
                            _ => view! { <span class="spinner sm"></span> }.into_any(),
                        };
                        view! {
                            <div class="pz-bubble" class:good={kind == "end"}>
                                <div class="pz-bubble-title">{ico}{title}</div>
                                {(!text.is_empty()).then(|| view! { <div class="pz-bubble-text">{text}</div> })}
                            </div>
                        }
                    }}
                    {move || incoming().map(|k| view! {
                        <div class="card play-offer">
                            <div>{if local { "Undo?" } else { "Your friend " }}{if local { "" } else { offer_text(k) }}</div>
                            <div class="row">
                                <button class="btn" on:click=decline>"No"</button>
                                <button class="btn primary" on:click=accept>"Accept"</button>
                            </div>
                        </div>
                    })}
                    <PlayBoard html=Signal::derive(board_html) flipped=flipped selected=selected lifted=lifted
                        piece_at=move |sq: u8| replay.with_untracked(|(ps, _)| piece_id_at(&ps[ply()], sq))
                        on_square=on_square side=side/>
                    <div class="controls">
                        <button class="btn icon" aria-label="Start" on:click=move |_| goto(0) inner_html=ICON_FIRST></button>
                        <button class="btn icon" aria-label="Previous move" on:click=move |_| step(-1) inner_html=ICON_PREV></button>
                        <button class="btn icon" aria-label="Next move" on:click=move |_| step(1) inner_html=ICON_NEXT></button>
                        <button class="btn icon" aria-label="Latest move" on:click=move |_| goto(len()) inner_html=ICON_LAST></button>
                        <button class="btn icon" aria-label="Flip board" on:click=move |_| flipped.update(|f| *f = !*f) inner_html=ICON_FLIP></button>
                    </div>
                </div>
                <div class="panel pz-panel">
                    {move || show_invite().then(|| {
                        let share = share.clone();
                        let code = code.clone();
                        let qr = qr.clone();
                        view! {
                            <div class="card play-invite">
                                <div class="muted small">"Game code"</div>
                                <div class="play-code">{code}</div>
                                <div class="play-qr" inner_html=qr></div>
                                <p class="muted small">"Your friend scans this with the camera, or opens Play and types the code."</p>
                                <button class="btn primary" on:click=share>{move || if copied.get() { "Link copied" } else { "Share link" }}</button>
                            </div>
                        }
                    })}
                    {move || outgoing().map(|k| view! {
                        <div class="card play-offer">
                            <div class="muted">{match k { Offer::Draw => "Draw offered.", Offer::Takeback => "Takeback asked.", Offer::Rematch => "Rematch asked." }}" Waiting for your friend."</div>
                            <button class="btn" on:click=decline>"Cancel"</button>
                        </div>
                    })}
                    <div class="row pz-actions">{actions}</div>
                    <div class="card movelist">{move_list}</div>
                </div>
            </div>
        </section>
    }
}
