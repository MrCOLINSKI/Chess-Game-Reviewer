//! Local static server for a release build (`web/dist`), with the right MIME types
//! for WASM and workers. Dev only; the site itself is static files on Cloudflare Pages.
//!
//! `cargo run -p tools --release --bin serve -- [port] [dir]` (defaults 8080, web/dist).
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};

fn mime(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript",
        "wasm" => "application/wasm",
        "css" => "text/css",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "ico" => "image/x-icon",
        "webp" => "image/webp",
        "bin" => "application/octet-stream",
        "tsv" | "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn handle(mut s: TcpStream, root: &Path) -> std::io::Result<()> {
    let mut first = String::new();
    let mut r = BufReader::new(s.try_clone()?);
    r.read_line(&mut first)?;
    // Drain the headers.
    loop {
        let mut l = String::new();
        if r.read_line(&mut l)? == 0 || l == "\r\n" || l == "\n" {
            break;
        }
    }
    let raw = first.split_whitespace().nth(1).unwrap_or("/");
    let path = raw.split(['?', '#']).next().unwrap_or("/");
    let rel = PathBuf::from(path.trim_start_matches('/'));
    // No escaping the root: checked before anything is read.
    if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return not_found(&mut s);
    }
    let mut file = root.join(&rel);
    if file.is_dir() {
        file = file.join("index.html");
    }
    match std::fs::read(&file) {
        Ok(body) => {
            write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                mime(&file),
                body.len()
            )?;
            s.write_all(&body)
        }
        Err(_) => not_found(&mut s),
    }
}

fn not_found(s: &mut TcpStream) -> std::io::Result<()> {
    s.write_all(
        b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot found",
    )
}

fn main() {
    let mut args = std::env::args().skip(1);
    let port = args.next().unwrap_or_else(|| "8080".into());
    let root = PathBuf::from(args.next().unwrap_or_else(|| "web/dist".into()));
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("port in use");
    eprintln!("serving {} on http://127.0.0.1:{port}/", root.display());
    for s in listener.incoming().flatten() {
        let root = root.clone();
        std::thread::spawn(move || {
            let _ = handle(s, &root);
        });
    }
}
