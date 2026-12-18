//! Data files fetched when first needed instead of being compiled into the app: the opening
//! book (reviews and the openings pages) and the puzzle set. Each URL carries a hash of its
//! file (see `build.rs`), so browsers can keep them for good and still see a new version.
use crate::app::ErrorBox;
use crate::services::api::ApiError;
use futures::future::{FutureExt, LocalBoxFuture, Shared};
use leptos::prelude::*;
use std::cell::RefCell;

/// (file, version): fetched as `file?v=version`.
const OPENINGS: (&str, &str) = ("openings.txt", env!("OPENINGS_VERSION"));
/// Positions master games reach often beyond the named lines (see `review_core::book`).
const MASTER: (&str, &str) = ("master_book.bin", env!("MASTER_VERSION"));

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
    let resp = fetch(file).await?;
    resp.text().await.ok()
}

/// A versioned file from this site as bytes, retried like `fetch_text`.
pub async fn fetch_bytes(file: (&str, &str)) -> Option<Vec<u8>> {
    let resp = fetch(file).await?;
    resp.binary().await.ok()
}

async fn fetch((file, version): (&str, &str)) -> Option<gloo_net::http::Response> {
    for wait in [0, 1_500, 4_000] {
        if wait > 0 {
            sleep(wait).await;
        }
        let Ok(resp) = gloo_net::http::Request::get(file)
            .query([("v", version)])
            .send()
            .await
        else {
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

type Load = Shared<LocalBoxFuture<'static, Result<(), String>>>;

thread_local! {
    /// The opening book request, shared by everyone who needs it while it runs.
    static BOOK: RefCell<Option<Load>> = const { RefCell::new(None) };
}

/// Loads the opening book into the core once; later calls return straight away. Callers at
/// the same time share one request, and a failed load is tried again on the next call.
pub async fn opening_book() -> Result<(), String> {
    if review_core::book::is_loaded() {
        return Ok(());
    }
    let load = BOOK.with(|b| {
        b.borrow_mut()
            .get_or_insert_with(|| {
                async {
                    let (text, master) =
                        futures::future::join(fetch_text(OPENINGS), fetch_bytes(MASTER)).await;
                    // Without it reviews still work, with the book ending at the named lines.
                    if let Some(bytes) = master {
                        review_core::book::set_master(&bytes);
                    }
                    match text.map(review_core::book::set_data) {
                        Some(true) => Ok(()),
                        _ => Err(BOOK_ERROR.to_string()),
                    }
                }
                .boxed_local()
                .shared()
            })
            .clone()
    });
    let result = load.await;
    if result.is_err() {
        BOOK.with(|b| *b.borrow_mut() = None);
    }
    result
}

/// Starts loading the opening book without waiting for it (a review is likely next).
pub fn prefetch_book() {
    leptos::task::spawn_local(async {
        let _ = opening_book().await;
    });
}

/// Shows `children` once the opening book is loaded: a spinner until then, Retry on failure.
#[component]
pub fn WithBook(children: ChildrenFn) -> impl IntoView {
    let state = RwSignal::new(review_core::book::is_loaded().then_some(Ok::<(), String>(())));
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
            let result = opening_book().await;
            let _ = state.try_set(Some(result));
        });
    });
    move || match state.get() {
        None => view! { <div class="loading-page"><div class="spinner"></div></div> }.into_any(),
        Some(Err(e)) => view! { <ErrorBox err=ApiError::retryable(e) retry=retry/> }.into_any(),
        Some(Ok(())) => children().into_any(),
    }
}
