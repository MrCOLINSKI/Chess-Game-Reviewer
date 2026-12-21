//! Pieces of the review screen: move cells, grade wording and the eval bar label.
use super::*;

pub(super) fn move_cell(game: &Game, rev: Memo<Review>, i: usize, ply: RwSignal<usize>) -> AnyView {
    let san = game.moves[i].san.clone();
    let target = i + 1;
    // Per-cell memo: only cells whose class actually changes touch the DOM.
    let class = Memo::new(move |_| rev.with(|r| r.moves[i].as_ref().map(|m| m.class)));
    let aria = {
        let san = san.clone();
        move || match class.get() {
            Some(c) => format!("{san} ({})", c.name()),
            None => san.clone(),
        }
    };
    view! {
        <button
            class="mv"
            class:current=move || ply.get() == target
            aria-current=move || (ply.get() == target).then_some("step")
            style=move || class.get().map(|c| format!("--c:{}", class_color(c))).unwrap_or_default()
            data-ply=target.to_string()
            data-class=move || class.get().map(|c| c.name().to_ascii_lowercase())
            aria-label=aria
            on:click=move |_| ply.set(target)
        >
            {move || class.get().map(|c| view! { <span class="mico" title=c.name() inner_html=class_icon(c)></span> })}
            <span class="san">{san}</span>
        </button>
    }
    .into_any()
}

/// Comment text with the grade word ("brilliant", "blunder", ...) in bold, which CSS colours.
pub(super) fn grade_words(comment: &str, class: Class) -> AnyView {
    let word = class.name().to_lowercase();
    match comment.find(&word) {
        Some(i) => {
            let (a, rest) = comment.split_at(i);
            let (w, b) = rest.split_at(word.len());
            view! { {a.to_string()}<b>{w.to_string()}</b>{b.to_string()} }.into_any()
        }
        None => comment.to_string().into_any(),
    }
}

/// The evaluation in the bar: no sign (the side it sits on says who is better), and whole
/// pawns from 10 up, so it always fits the narrow bar.
pub(super) fn bar_label(s: Score) -> String {
    let l = s.label();
    let l = l.trim_start_matches(['+', '-']);
    match l.parse::<f64>() {
        Ok(v) if v >= 9.95 => format!("{v:.0}"),
        _ => l.to_string(),
    }
}
