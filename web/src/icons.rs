//! Move-classification and time-control icons, drawn as inline SVG.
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
    format!("icons/{}.png", c.css())
}

/// Icon in a 20x20 coordinate space, for embedding in other SVGs (board badge).
pub fn class_icon_inner(c: Class) -> String {
    format!(r#"<image href="{}" x="0" y="0" width="20" height="20"/>"#, icon_url(c))
}

/// Standalone icon (use with inner_html).
pub fn class_icon(c: Class) -> String {
    format!(r#"<img src="{}" alt="" width="100%" height="100%" draggable="false"/>"#, icon_url(c))
}

/// Time-control icons (bullet, blitz, rapid, daily).
pub fn time_icon(time_class: &str) -> &'static str {
    match time_class {
        "bullet" => r#"<img src="icons/tc-bullet.png" alt="" width="100%" height="100%"/>"#,
        "blitz" => r#"<img src="icons/tc-blitz.png" alt="" width="100%" height="100%"/>"#,
        "rapid" => r#"<img src="icons/tc-rapid.png" alt="" width="100%" height="100%"/>"#,
        "daily" => r##"<svg viewBox="0 0 20 20" aria-hidden="true"><circle cx="10" cy="10" r="4" fill="#e8a33d"/><g stroke="#e8a33d" stroke-width="1.8" stroke-linecap="round"><path d="M10 1.8v2.2M10 16v2.2M1.8 10h2.2M16 10h2.2M4.2 4.2l1.5 1.5M14.3 14.3l1.5 1.5M4.2 15.8l1.5-1.5M14.3 5.7l1.5-1.5"/></g></svg>"##,
        _ => r##"<svg viewBox="0 0 20 20" aria-hidden="true"><circle cx="10" cy="10" r="7.6" fill="none" stroke="#6ea851" stroke-width="2"/><path d="M10 5.6V10l3 2" fill="none" stroke="#6ea851" stroke-width="2" stroke-linecap="round"/></svg>"##,
    }
}
