//! `precompress web/dist`: writes `<file>.br` (brotli, strongest level) next to every file the
//! worker sends precompressed (server/src/lib.rs, `precompressed_type`). The CDN only
//! compresses on the fly at a fast level; this is 10-20% smaller.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn wanted(rel: &str) -> bool {
    let top = !rel.contains('/') && (rel.starts_with("web-") || rel.starts_with("style-"));
    let dir = rel.starts_with("stockfish/") || rel.starts_with("puzzles/");
    let ext = rel.rsplit_once('.').map(|(_, e)| e);
    let book = rel == "master_book.bin";
    book || ((top || dir || rel == "openings.txt")
        && matches!(ext, Some("wasm" | "js" | "css" | "txt")))
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            files(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

fn main() -> std::io::Result<()> {
    let root = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "web/dist".into()));
    let mut all = Vec::new();
    files(&root, &mut all)?;
    let (mut before, mut after) = (0, 0);
    for path in all {
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if !wanted(&rel) {
            continue;
        }
        let data = fs::read(&path)?;
        let mut packed = Vec::with_capacity(data.len() / 3);
        {
            let mut w = brotli::CompressorWriter::new(&mut packed, 1 << 16, 11, 24);
            w.write_all(&data)?;
        }
        let mut name = path.into_os_string();
        name.push(".br");
        fs::write(&name, &packed)?;
        before += data.len();
        after += packed.len();
        println!("{rel}: {} -> {} bytes", data.len(), packed.len());
    }
    println!("total {before} -> {after} bytes");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::wanted;

    #[test]
    fn picks_build_files() {
        assert!(wanted("web-12ab_bg.wasm") && wanted("web-12ab.js") && wanted("style-1.css"));
        assert!(wanted("stockfish/stockfish-19-lite-single.wasm") && wanted("puzzles/03.txt"));
        assert!(wanted("openings.txt") && wanted("master_book.bin"));
        assert!(!wanted("other.bin") && !wanted("puzzles/master_book.bin.br"));
        assert!(!wanted("index.html") && !wanted("brand/icon.svg") && !wanted("web-1.wasm.br"));
        assert!(!wanted("_worker.js/index.js"));
    }
}
