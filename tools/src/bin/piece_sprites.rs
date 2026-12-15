//! Builds a piece sprite for the site from a folder of 12 piece SVGs (wK.svg … bP.svg,
//! the layout of Lichess's piece sets). Each piece becomes `<svg id="wk" viewBox=…
//! width="40" height="40">`, so the board's `<use href="#wk">` draws it in a 40-unit square.
//! Ids, class names and `<style>` rules are prefixed with the piece id, because all twelve
//! share one document and their own names collide ("a", ".st1").
//!
//! Usage: cargo run -p tools --bin piece_sprites -- <dir> <out.svg> "<credit line>"
use regex::{Captures, Regex};
use std::fs;

const PIECES: [&str; 12] = [
    "wK", "wQ", "wR", "wB", "wN", "wP", "bK", "bQ", "bR", "bB", "bN", "bP",
];
/// Attributes of a piece's root `<svg>` that change how its shapes are drawn.
const KEEP: [&str; 9] = [
    "fill-rule",
    "clip-rule",
    "fill",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "shape-rendering",
];

fn piece(text: &str, id: &str) -> String {
    let comments = Regex::new(r"(?s)<!--.*?-->|<\?xml.*?\?>|<!DOCTYPE[^>]*>").unwrap();
    let text = comments.replace_all(text, "");
    let root = Regex::new(r"(?s)<svg\b([^>]*)>(.*)</svg>").unwrap();
    let caps = root.captures(&text).expect("an <svg> root");
    let (attrs, inner) = (&caps[1], &caps[2]);
    let attr = Regex::new(r#"([\w:-]+)\s*=\s*"([^"]*)""#).unwrap();
    let mut view_box = String::from("0 0 45 45");
    let mut kept = String::new();
    for a in attr.captures_iter(attrs) {
        match &a[1] {
            "viewBox" => view_box = a[2].to_string(),
            k if KEEP.contains(&k) => kept.push_str(&format!(r#" {k}="{}""#, &a[2])),
            _ => {}
        }
    }
    let p = |s: &str| format!("{id}-{s}");
    // Names inside the piece, then every reference to them.
    let inner = Regex::new(r#"\bid="([^"]+)""#)
        .unwrap()
        .replace_all(inner, |c: &Captures| format!(r#"id="{}""#, p(&c[1])));
    let inner = Regex::new(r"url\(#([^)]+)\)")
        .unwrap()
        .replace_all(&inner, |c: &Captures| format!("url(#{})", p(&c[1])));
    let inner = Regex::new(r##"((?:xlink:)?href)="#([^"]+)""##)
        .unwrap()
        .replace_all(&inner, |c: &Captures| {
            format!(r##"{}="#{}""##, &c[1], p(&c[2]))
        });
    let inner = Regex::new(r#"\bclass="([^"]+)""#)
        .unwrap()
        .replace_all(&inner, |c: &Captures| {
            let names: Vec<String> = c[1].split_whitespace().map(p).collect();
            format!(r#"class="{}""#, names.join(" "))
        });
    let selector = Regex::new(r"([.#])([A-Za-z_][\w-]*)").unwrap();
    let inner = Regex::new(r"(?s)(<style[^>]*>)(.*?)(</style>)")
        .unwrap()
        .replace_all(&inner, |c: &Captures| {
            // Only selectors: the parts before each "{".
            let rules = Regex::new(r"([^{}]+)(\{[^}]*\})").unwrap();
            let body = rules.replace_all(&c[2], |r: &Captures| {
                format!(
                    "{}{}",
                    selector.replace_all(&r[1], |s: &Captures| format!("{}{}", &s[1], p(&s[2]))),
                    &r[2]
                )
            });
            format!("{}{}{}", &c[1], body, &c[3])
        });
    let inner = Regex::new(r">\s+<").unwrap().replace_all(&inner, "><");
    format!(
        r#"<svg id="{id}" viewBox="{view_box}" width="40" height="40"{kept}>{}</svg>"#,
        inner.trim()
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (dir, out, credit) = (&args[1], &args[2], args.get(3).cloned().unwrap_or_default());
    let mut sprite = format!(
        "<!-- {credit} -->\n<svg xmlns=\"http://www.w3.org/2000/svg\" aria-hidden=\"true\" width=\"0\" height=\"0\" style=\"position:absolute;width:0;height:0;overflow:hidden\">\n"
    );
    for name in PIECES {
        let text = fs::read_to_string(format!("{dir}/{name}.svg")).expect(name);
        sprite.push_str(&piece(&text, &name.to_lowercase()));
        sprite.push('\n');
    }
    sprite.push_str("</svg>\n");
    fs::write(out, sprite).expect("write");
}
