//! One line per player, above and below a board: face, name, the pieces they've taken and
//! how far ahead they are. Used while playing and in reviews.
use crate::ui::icons::piece;
use leptos::prelude::*;
use shakmaty::{Color, Role};

fn id(c: Color, r: char) -> String {
    format!("{}{r}", if c == Color::White { 'w' } else { 'b' })
}

/// `extra`: what goes at the right end of the line.
#[component]
pub fn PlayerLine(
    #[prop(into)] name: Signal<String>,
    #[prop(into)] rating: Signal<Option<String>>,
    #[prop(into)] colour: Signal<Color>,
    /// The pieces they've taken, and their lead in points (`play::taken`).
    #[prop(into)]
    taken: Signal<(Vec<Role>, i32)>,
    #[prop(into)] turn: Signal<bool>,
    #[prop(optional, into)] extra: ViewFn,
) -> impl IntoView {
    view! {
        <div class="pl-who" class:turn=turn>
            <span class="pl-face" inner_html=move || piece(&id(colour.get(), 'k'))></span>
            <span class="pl-name" title=name>
                <b>{name}</b>
                {move || rating.get().map(|r| view! { <span class="muted">{r}</span> })}
            </span>
            {move || {
                let (roles, lead) = taken.get();
                view! {
                    <span class="pl-taken" aria-hidden="true">
                        {roles.chunk_by(|a, b| a == b).map(|g| view! {
                            <span class="pl-group" inner_html=piece(&id(!colour.get(), g[0].char())).repeat(g.len())></span>
                        }).collect_view()}
                        {(lead > 0).then(|| format!("+{lead}"))}
                    </span>
                }
            }}
            {extra.run()}
        </div>
    }
}
