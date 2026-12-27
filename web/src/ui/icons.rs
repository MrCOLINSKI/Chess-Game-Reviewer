//! Move-classification and time-control icons (this project's own, in `assets/icons`), and
//! the interface icons, drawn as inline SVG.
use review_core::review::Class;

pub fn class_color(c: Class) -> &'static str {
    match c {
        Class::Brilliant => "#1baca6",
        Class::Great => "#5c8bb0",
        Class::Best => "#81b64c",
        Class::Excellent => "#96bc4b",
        Class::Good => "#95b776",
        Class::Book => "#a88865",
        Class::Forced => "#96a0a8",
        Class::Inaccuracy => "#f7c045",
        Class::Mistake => "#ffa459",
        Class::Miss => "#ff7769",
        Class::Blunder => "#fa412d",
    }
}

fn icon_url(c: Class) -> String {
    format!("/icons/{}.svg", c.name().to_ascii_lowercase())
}

/// Icon in a 20x20 coordinate space, for embedding in other SVGs (board badge).
pub fn class_icon_inner(c: Class) -> String {
    format!(
        r#"<image href="{}" x="0" y="0" width="20" height="20"/>"#,
        icon_url(c)
    )
}

fn img(src: &str) -> String {
    format!(
        r#"<img src="{src}" alt="" width="100%" height="100%" draggable="false" loading="lazy" decoding="async"/>"#
    )
}

/// Standalone icon (use with inner_html).
pub fn class_icon(c: Class) -> String {
    img(&icon_url(c))
}

/// Time-control icons (bullet, blitz, rapid, daily).
pub fn time_icon(time_class: &str) -> String {
    match time_class {
        "bullet" | "blitz" | "rapid" => img(&format!("/icons/tc-{time_class}.svg")),
        "daily" => r##"<svg viewBox="0 0 20 20" aria-hidden="true"><circle cx="10" cy="10" r="4" fill="#e8a33d"/><g stroke="#e8a33d" stroke-width="1.8" stroke-linecap="round"><path d="M10 1.8v2.2M10 16v2.2M1.8 10h2.2M16 10h2.2M4.2 4.2l1.5 1.5M14.3 14.3l1.5 1.5M4.2 15.8l1.5-1.5M14.3 5.7l1.5-1.5"/></g></svg>"##.into(),
        _ => img("/icons/tc-rapid.svg"),
    }
}

/// Interface icons: one hand-drawn set (24-unit grid, 2px rounded strokes, current text
/// colour) instead of emoji, which look different on every device.
pub fn ui(name: &str) -> &'static str {
    match name {
        "back" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M19 12H5.5M11 6l-6 6 6 6"/></svg>"#
        }
        "next" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M5 12h13.5M13 6l6 6-6 6"/></svg>"#
        }
        "restart" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M4.5 13.5a7.6 7.6 0 1 0 2.4-6.6L4.5 9.3"/><path d="M4.2 4.6v4.9h4.9"/></svg>"#
        }
        "skip" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M5.5 6.5 13 12l-7.5 5.5z" class="f"/><path d="M17.5 6.5v11"/></svg>"#
        }
        "play" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M7.5 5.5 18.5 12l-11 6.5z" class="f"/></svg>"#
        }
        "pause" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M8.5 6v12M15.5 6v12"/></svg>"#
        }
        "check" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>"#
        }
        "cross" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/></svg>"#
        }
        "bulb" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M9.2 17.5h5.6M10.2 20.5h3.6"/><path d="M12 3.5a5.8 5.8 0 0 0-3.4 10.5c.6.5 1 1.2 1 2v.5h4.8V16c0-.8.4-1.5 1-2A5.8 5.8 0 0 0 12 3.5z"/></svg>"#
        }
        "book" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M12 6.6C10 5.1 7.2 4.6 3.8 5v12.6c3.4-.4 6.2.1 8.2 1.6 2-1.5 4.8-2 8.2-1.6V5c-3.4-.4-6.2.1-8.2 1.6zM12 6.6v12.6"/></svg>"#
        }
        "gauge" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M4.6 17.5a8.4 8.4 0 1 1 14.8 0"/><path d="M12 13.5l3.8-4.3"/><circle cx="12" cy="13.5" r="1.4" class="f"/></svg>"#
        }
        "eye" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M2.8 12s3.4-6.3 9.2-6.3 9.2 6.3 9.2 6.3-3.4 6.3-9.2 6.3S2.8 12 2.8 12z"/><circle cx="12" cy="12" r="2.8"/></svg>"#
        }
        "search" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><circle cx="10.8" cy="10.8" r="6.3"/><path d="M15.6 15.6l4.6 4.6"/></svg>"#
        }
        "external" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M13.5 5H19v5.5M19 5l-8 8"/><path d="M17.5 14v4a1.5 1.5 0 0 1-1.5 1.5H6.5A1.5 1.5 0 0 1 5 18V8.5A1.5 1.5 0 0 1 6.5 7h4"/></svg>"#
        }
        "camera" => {
            r#"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui"><path d="M4 8h3l1.6-2.4h6.8L17 8h3v11H4z"/><circle cx="12" cy="13" r="3.4"/></svg>"#
        }
        // Two-tone flame for streaks and combos; keeps its own colours.
        "flame" => {
            r##"<svg viewBox="0 0 24 24" aria-hidden="true" class="ui-flame"><path d="M12.2 2.6c.5 3 2.4 4.5 3.9 6.4 1.4 1.8 2.4 3.7 2.4 6A6.5 6.5 0 0 1 12 21.5 6.5 6.5 0 0 1 5.5 15c0-2.6 1.3-4.6 2.9-6.1.2 1.7.8 2.8 1.9 3.5-.3-3.4.4-6.7 1.9-9.8z" fill="#ef7d2d"/><path d="M12.1 12.3c1.6 1.4 3 2.8 3 4.7a3.1 3.1 0 0 1-6.2 0c0-1.3.7-2.4 1.6-3.2.1.8.5 1.3 1.1 1.6-.2-1.1 0-2.1.5-3.1z" fill="#ffc94d"/></svg>"##
        }
        _ => "",
    }
}

/// A chess piece from the board's piece set ("wn", "bk"…) as a standalone icon.
pub fn piece(id: &str) -> String {
    format!(
        r##"<svg viewBox="0 0 40 40" aria-hidden="true" class="ui-piece"><use href="#{id}"/></svg>"##
    )
}

/// An interface icon as an element.
#[leptos::component]
pub fn Ico(name: &'static str) -> impl leptos::IntoView {
    use leptos::prelude::*;
    view! { <span class="ico" inner_html=ui(name)></span> }
}
