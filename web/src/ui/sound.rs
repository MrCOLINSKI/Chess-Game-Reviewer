//! Board sounds, synthesized with Web Audio (no audio files to download or license);
//! the muted state is remembered.
use crate::util;
use shakmaty::{Chess, Move, Position};
use std::cell::RefCell;
use web_sys::{
    AudioBuffer, AudioContext, AudioContextState, AudioNode, AudioScheduledSourceNode,
    BiquadFilterType, OscillatorType,
};

thread_local! {
    static CTX: RefCell<Option<(AudioContext, AudioBuffer)>> = const { RefCell::new(None) };
}

pub fn muted() -> bool {
    util::store_get("muted").as_deref() == Some("1")
}

pub fn set_muted(m: bool) {
    util::store_set("muted", if m { "1" } else { "0" });
}

/// The shared audio context (created on first use, after a user gesture) and a
/// quarter second of white noise for the knock sounds.
fn context() -> Option<(AudioContext, AudioBuffer)> {
    CTX.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            let ac = AudioContext::new().ok()?;
            let rate = ac.sample_rate();
            let len = (rate * 0.25) as u32;
            let buf = ac.create_buffer(1, len, rate).ok()?;
            let data: Vec<f32> = (0..len)
                .map(|_| (js_sys::Math::random() * 2.0 - 1.0) as f32)
                .collect();
            buf.copy_to_channel(&data, 0).ok()?;
            *c = Some((ac, buf));
        }
        let (ac, buf) = c.as_ref()?;
        // Suspended, or "interrupted" on iOS after a call.
        if ac.state() != AudioContextState::Running {
            let _ = ac.resume();
        }
        Some((ac.clone(), buf.clone()))
    })
}

/// Creates (or wakes) the audio context on the first tap, click or key press anywhere:
/// browsers only allow sound after a gesture, and a context started then is ready by the
/// time the first move sound plays.
pub fn unlock_on_first_gesture() {
    use wasm_bindgen::{closure::Closure, JsCast};
    let Some(w) = web_sys::window() else { return };
    let f = Closure::<dyn Fn()>::new(|| {
        if !muted() {
            let _ = context();
        }
    });
    let opts = web_sys::AddEventListenerOptions::new();
    opts.set_once(true);
    opts.set_passive(true);
    opts.set_capture(true);
    // A touch only counts as a gesture once it ends, so pointerup too.
    for name in ["pointerdown", "pointerup", "keydown"] {
        let _ = w.add_event_listener_with_callback_and_add_event_listener_options(
            name,
            f.as_ref().unchecked_ref(),
            &opts,
        );
    }
    // Lives for the page: it's one small closure, called at most three times.
    f.forget();
}

/// Wooden "tock": a filtered noise burst plus a short low thump.
fn knock(c: &AudioContext, noise: &AudioBuffer, t: f64, pitch: f32, vol: f32) -> Option<()> {
    let out: &AudioNode = &c.destination();
    let n = c.create_buffer_source().ok()?;
    n.set_buffer(Some(noise));
    let bp = c.create_biquad_filter().ok()?;
    bp.set_type(BiquadFilterType::Bandpass);
    bp.frequency().set_value(pitch);
    bp.q().set_value(3.0);
    let g = c.create_gain().ok()?;
    g.gain().set_value_at_time(vol, t).ok()?;
    g.gain()
        .exponential_ramp_to_value_at_time(0.001, t + 0.07)
        .ok()?;
    n.connect_with_audio_node(&bp).ok()?;
    bp.connect_with_audio_node(&g).ok()?;
    g.connect_with_audio_node(out).ok()?;
    let src: &AudioScheduledSourceNode = n.as_ref();
    src.start_with_when(t).ok()?;
    src.stop_with_when(t + 0.08).ok()?;

    let o = c.create_oscillator().ok()?;
    o.frequency().set_value_at_time(pitch / 8.0, t).ok()?;
    o.frequency()
        .exponential_ramp_to_value_at_time(pitch / 16.0, t + 0.08)
        .ok()?;
    let og = c.create_gain().ok()?;
    og.gain().set_value_at_time(vol * 0.9, t).ok()?;
    og.gain()
        .exponential_ramp_to_value_at_time(0.001, t + 0.09)
        .ok()?;
    o.connect_with_audio_node(&og).ok()?;
    og.connect_with_audio_node(out).ok()?;
    o.start_with_when(t).ok()?;
    o.stop_with_when(t + 0.1).ok()
}

fn tone(
    c: &AudioContext,
    t: f64,
    freq: f32,
    dur: f64,
    vol: f32,
    kind: OscillatorType,
) -> Option<()> {
    let o = c.create_oscillator().ok()?;
    o.set_type(kind);
    o.frequency().set_value(freq);
    let g = c.create_gain().ok()?;
    g.gain().set_value_at_time(0.0001, t).ok()?;
    g.gain()
        .exponential_ramp_to_value_at_time(vol, t + 0.01)
        .ok()?;
    g.gain()
        .exponential_ramp_to_value_at_time(0.001, t + dur)
        .ok()?;
    o.connect_with_audio_node(&g).ok()?;
    g.connect_with_audio_node(&c.destination()).ok()?;
    o.start_with_when(t).ok()?;
    o.stop_with_when(t + dur + 0.02).ok()
}

/// kind: move | capture | castle | check | promote | wrong | solved
fn sfx(kind: &str) -> Option<()> {
    use OscillatorType::{Sine, Square, Triangle};
    let (c, n) = context()?;
    let t = c.current_time() + 0.005;
    match kind {
        "capture" => {
            knock(&c, &n, t, 1500.0, 0.9)?;
            knock(&c, &n, t + 0.035, 900.0, 0.6)
        }
        "castle" => {
            knock(&c, &n, t, 1900.0, 0.7)?;
            knock(&c, &n, t + 0.09, 1700.0, 0.7)
        }
        "check" => {
            knock(&c, &n, t, 1900.0, 0.7)?;
            tone(&c, t + 0.02, 880.0, 0.18, 0.12, Triangle)
        }
        "promote" => {
            knock(&c, &n, t, 1900.0, 0.7)?;
            tone(&c, t + 0.03, 660.0, 0.12, 0.1, Sine)?;
            tone(&c, t + 0.1, 990.0, 0.18, 0.1, Sine)
        }
        "wrong" => {
            tone(&c, t, 220.0, 0.16, 0.16, Square)?;
            tone(&c, t + 0.12, 165.0, 0.22, 0.14, Square)
        }
        "solved" => {
            tone(&c, t, 523.0, 0.18, 0.14, Triangle)?;
            tone(&c, t + 0.1, 659.0, 0.18, 0.14, Triangle)?;
            tone(&c, t + 0.2, 784.0, 0.32, 0.16, Triangle)
        }
        _ => knock(&c, &n, t, 1900.0, 0.7),
    }
}

pub fn play(kind: &str) {
    if !muted() {
        let _ = sfx(kind);
    }
}

/// The sound for `m` played from `before`.
pub fn play_move(before: &Chess, m: &Move) {
    if muted() {
        return;
    }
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
