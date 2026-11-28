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

const W: &str = "#fff";

fn text(t: &str, size: f64) -> String {
    format!(r#"<text x="10" y="{:.1}" text-anchor="middle" font-size="{size}" font-weight="800" fill="{W}" font-family="Arial, Helvetica, sans-serif" letter-spacing="-0.6">{t}</text>"#, 10.0 + size * 0.36)
}

/// Glyph drawn in a 20x20 box on top of the coloured disc.
fn glyph(c: Class) -> String {
    match c {
        Class::Brilliant => text("!!", 11.5),
        Class::Great => text("!", 12.5),
        Class::Inaccuracy => text("?!", 10.5),
        Class::Mistake => text("?", 12.5),
        Class::Blunder => text("??", 10.5),
        Class::Best => format!(r#"<path fill="{W}" d="M10 4.2l1.75 3.85 4.2.45-3.13 2.85.9 4.13L10 13.35 6.28 15.48l.9-4.13L4.05 8.5l4.2-.45z"/>"#),
        Class::Excellent => format!(r#"<path fill="{W}" d="M5.2 9.2h2.2v6.3H5.2z M8.2 9.3l2.4-3.9c.45-.7 1.6-.4 1.6.45v2.6h2.4c.85 0 1.45.8 1.2 1.6l-1.1 4.1c-.17.65-.75 1.1-1.42 1.1H8.2z"/>"#),
        Class::Good => format!(r#"<path fill="none" stroke="{W}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" d="M5.8 10.4l2.9 2.9 5.6-6"/>"#),
        Class::Book => format!(r#"<path fill="{W}" d="M4.4 6.3c2-.55 3.9-.35 5.1.75v7.6c-1.3-.95-3.1-1.15-5.1-.65z M15.6 6.3c-2-.55-3.9-.35-5.1.75v7.6c1.3-.95 3.1-1.15 5.1-.65z"/>"#),
        Class::Miss => format!(r#"<path fill="none" stroke="{W}" stroke-width="2.6" stroke-linecap="round" d="M6.6 6.6l6.8 6.8 M13.4 6.6l-6.8 6.8"/>"#),
        Class::Forced => format!(r#"<path fill="none" stroke="{W}" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round" d="M5.2 10h9 M10.8 6.4l3.6 3.6-3.6 3.6"/>"#),
    }
}

/// Icon contents in a 20x20 coordinate space (disc + glyph), for embedding in other SVGs.
pub fn class_icon_inner(c: Class) -> String {
    format!(
        r#"<circle cx="10" cy="10.6" r="9.4" fill="rgba(0,0,0,0.22)"/><circle cx="10" cy="10" r="9.4" fill="{}"/>{}"#,
        class_color(c),
        glyph(c)
    )
}

/// Standalone icon (use with inner_html).
pub fn class_icon(c: Class) -> String {
    format!(r#"<svg viewBox="0 0 20 21" width="100%" height="100%" aria-hidden="true">{}</svg>"#, class_icon_inner(c))
}

/// Time-control icons (bullet, blitz, rapid, daily).
pub fn time_icon(time_class: &str) -> &'static str {
    match time_class {
        "bullet" => r##"<svg viewBox="0 0 20 20" aria-hidden="true"><path fill="#c9a23a" d="M4 13.5l6.5-6.5c1.8-1.8 4.6-2.2 6-2.5-.3 1.4-.7 4.2-2.5 6L7.5 17z"/><path fill="#a7832a" d="M3 14.5l2.5 2.5-1.5 1.5L1.5 16z"/></svg>"##,
        "blitz" => r##"<svg viewBox="0 0 20 20" aria-hidden="true"><path fill="#e3b341" d="M11.5 1.5L4 11h5l-1.5 7.5L15.5 8h-5z"/></svg>"##,
        "daily" => r##"<svg viewBox="0 0 20 20" aria-hidden="true"><circle cx="10" cy="10" r="4" fill="#e8a33d"/><g stroke="#e8a33d" stroke-width="1.8" stroke-linecap="round"><path d="M10 1.8v2.2M10 16v2.2M1.8 10h2.2M16 10h2.2M4.2 4.2l1.5 1.5M14.3 14.3l1.5 1.5M4.2 15.8l1.5-1.5M14.3 5.7l1.5-1.5"/></g></svg>"##,
        _ => r##"<svg viewBox="0 0 20 20" aria-hidden="true"><circle cx="10" cy="10" r="7.6" fill="none" stroke="#6ea851" stroke-width="2"/><path d="M10 5.6V10l3 2" fill="none" stroke="#6ea851" stroke-width="2" stroke-linecap="round"/></svg>"##,
    }
}
