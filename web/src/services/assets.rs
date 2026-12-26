//! Data files fetched when first needed instead of being compiled into the app: the opening
//! book (reviews and the openings pages) and the puzzle set. Each URL carries a hash of its
//! file (see `build.rs`), so browsers can keep them for good and still see a new version.
use crate::app::ErrorBox;
use crate::services::api::ApiError;
use futures::future::{FutureExt, LocalBoxFuture, Shared};
use leptos::prelude::*;
use std::cell::RefCell;
use std::thread::LocalKey;

/// (file, version): fetched as `file?v=version`.
const OPENINGS: (&str, &str) = ("/openings.txt", env!("OPENINGS_VERSION"));
/// Positions master games reach often beyond the named lines (see `review_core::book`).
const MASTER: (&str, &str) = ("/master_book.bin", env!("MASTER_VERSION"));

/// The puzzle set in rating bands, lowest first: (file, version, lowest rating, highest rating).
pub const PUZZLE_BANDS: &[(&str, &str, u16, u16)] =
    include!(concat!(env!("OUT_DIR"), "/puzzle_bands.rs"));

const BOOK_ERROR: &str =
    "Couldn\u{2019}t load the opening book. Check your connection and try again.";

/// Waits for `ms` milliseconds.
pub async fn sleep(ms: u64) {
    let (tx, rx) = futures::channel::oneshot::channel::<()>();
    set_timeout(
        move || {
            let _ = tx.send(());
        },
        std::time::Duration::from_millis(ms),
    );
    let _ = rx.await;
}

/// A versioned file from this site as text; `None` once a few tries have failed. A dropped
/// connection or a server error is tried again after a pause (a weak signal often recovers);
/// a missing file isn't.
pub async fn fetch_text(file: (&str, &str)) -> Option<String> {
    String::from_utf8(fetch_bytes(file).await?).ok()
}

/// A versioned file from this site as bytes, retried like `fetch_text`. While a new version
/// spreads, the old file can come back under the new one's URL, where the browser would keep
/// it for good: a file that doesn't match its version is asked for once more under a URL
/// nothing has kept.
pub async fn fetch_bytes((file, version): (&str, &str)) -> Option<Vec<u8>> {
    let bytes = fetch(file, version, "").await?.binary().await.ok()?;
    if format!("{:016x}", hash(&bytes)) == version {
        return Some(bytes);
    }
    let again = match fetch(file, version, &js_sys::Date::now().to_string()).await {
        Some(resp) => resp.binary().await.ok(),
        None => None,
    };
    Some(again.unwrap_or(bytes))
}

/// FNV-1a, as `build.rs` versions the files.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

async fn fetch(file: &str, version: &str, again: &str) -> Option<gloo_net::http::Response> {
    for wait in [0, 1_500, 4_000] {
        if wait > 0 {
            sleep(wait).await;
        }
        let mut query = vec![("v", version)];
        if !again.is_empty() {
            query.push(("again", again));
        }
        let mut req = gloo_net::http::Request::get(file).query(query);
        // Give up on a download that hangs, so the page can offer Retry.
        if let Ok(a) = web_sys::AbortController::new() {
            req = req.abort_signal(Some(&a.signal()));
            set_timeout(move || a.abort(), TIMEOUT);
        }
        let Ok(resp) = req.send().await else {
            continue;
        };
        match resp.status() {
            200 => return Some(resp),
            s if s == 429 || s >= 500 => {}
            _ => return None,
        }
    }
    None
}

/// Long enough for the largest file on a very slow connection.
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

type Loaded = Result<(), String>;
type Load = Shared<LocalBoxFuture<'static, Loaded>>;

thread_local! {
    /// The request for each of the opening book's two files.
    static LINES: RefCell<Option<Load>> = const { RefCell::new(None) };
    static MASTER_LOAD: RefCell<Option<Load>> = const { RefCell::new(None) };
}

/// The request in `slot`, shared by everyone who needs it while it runs; `start` makes it.
/// A failed one is dropped, so the next call tries again.
async fn shared<F>(slot: &'static LocalKey<RefCell<Option<Load>>>, start: fn() -> F) -> Loaded
where
    F: std::future::Future<Output = Loaded> + 'static,
{
    let load = slot.with(|s| {
        s.borrow_mut()
            .get_or_insert_with(|| start().boxed_local().shared())
            .clone()
    });
    let result = load.await;
    if result.is_err() {
        slot.with(|s| *s.borrow_mut() = None);
    }
    result
}

/// Loads the book's lines into the core once: all the openings and learn pages need. Never
/// enough to grade a game: anything that does waits for [`opening_book`].
pub async fn opening_lines() -> Loaded {
    if review_core::book::is_loaded() {
        return Ok(());
    }
    shared(&LINES, || async {
        match fetch_text(OPENINGS).await.map(review_core::book::set_data) {
            Some(true) => Ok(()),
            _ => Err(BOOK_ERROR.to_string()),
        }
    })
    .await
}

/// Loads everything a review grades book moves with: the lines, and the positions master
/// games reach. It only returns early when both are in (`can_grade`), so lines loaded by an
/// openings page never pass for the whole book. If the second file can't be had after
/// several tries, reviews go ahead with the book ending at the named lines, and the next
/// call asks for it again.
pub async fn opening_book() -> Loaded {
    if review_core::book::can_grade() {
        return Ok(());
    }
    let master = shared(&MASTER_LOAD, || async {
        match fetch_bytes(MASTER).await {
            Some(bytes) if review_core::book::set_master(&bytes) => Ok(()),
            _ => Err(String::new()),
        }
    });
    let (lines, _) = futures::future::join(opening_lines(), master).await;
    lines
}

/// Starts loading the opening book without waiting for it (a review is likely next).
pub fn prefetch_book() {
    leptos::task::spawn_local(async {
        let _ = opening_book().await;
    });
}

/// Shows `children` once the whole opening book is loaded ([`opening_book`]), for pages that
/// grade a game: a spinner until then, Retry on failure.
#[component]
pub fn WithBook(children: ChildrenFn) -> impl IntoView {
    let ready = review_core::book::can_grade();
    when_loaded(ready, || opening_book().boxed_local(), children)
}

/// Shows `children` once the book's lines are loaded ([`opening_lines`]), for the openings
/// and learn pages. The rest of the book follows, ready for a review.
#[component]
pub fn WithLines(children: ChildrenFn) -> impl IntoView {
    let load = || {
        async {
            let lines = opening_lines().await;
            if lines.is_ok() {
                prefetch_book();
            }
            lines
        }
        .boxed_local()
    };
    when_loaded(review_core::book::is_loaded(), load, children)
}

fn when_loaded(
    ready: bool,
    load: fn() -> LocalBoxFuture<'static, Loaded>,
    children: ChildrenFn,
) -> impl IntoView {
    let state = RwSignal::new(ready.then_some(Ok::<(), String>(())));
    let retry = RwSignal::new(0u32);
    Effect::new(move |_| {
        retry.track();
        // Already showing the page; setting the state again would rebuild it.
        if matches!(state.get_untracked(), Some(Ok(()))) {
            return;
        }
        // Retrying after an error: back to the spinner.
        if state.get_untracked().is_some() {
            state.set(None);
        }
        // Also when the book arrived since this was created: this returns at once then.
        leptos::task::spawn_local(async move {
            let result = load().await;
            let _ = state.try_set(Some(result));
        });
    });
    move || match state.get() {
        None => view! { <div class="loading-page"><div class="spinner"></div></div> }.into_any(),
        Some(Err(e)) => view! { <ErrorBox err=ApiError::retryable(e) retry=retry/> }.into_any(),
        Some(Ok(())) => children().into_any(),
    }
}
