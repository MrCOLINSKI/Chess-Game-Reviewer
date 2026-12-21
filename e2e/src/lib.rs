//! Browser test harness: Chromium over the DevTools protocol, with fake chess.com and
//! Lichess APIs (the real ones are unreachable from CI), request logs, page-error capture,
//! offline mode and simple waits.
//!
//! The tests are the binaries in `src/bin` (`cargo run -p e2e --bin smoke -- <url>`).

pub mod mock;

use anyhow::{anyhow, Result};
use chromiumoxide::browser::{Browser, BrowserConfig};
use chromiumoxide::cdp::browser_protocol::dom::SetFileInputFilesParams;
use chromiumoxide::cdp::browser_protocol::emulation::SetDeviceMetricsOverrideParams;
use chromiumoxide::cdp::browser_protocol::fetch::{
    ContinueRequestParams, EventRequestPaused, FulfillRequestParams, HeaderEntry,
};
// Offline emulation the same way Playwright's setOffline does it.
#[allow(deprecated)]
use chromiumoxide::cdp::browser_protocol::network::{
    EmulateNetworkConditionsParams, EventRequestWillBeSent, SetBypassServiceWorkerParams,
};
use chromiumoxide::cdp::browser_protocol::page::{
    EventJavascriptDialogOpening, HandleJavaScriptDialogParams,
};
use chromiumoxide::cdp::browser_protocol::target::CreateTargetParams;
use chromiumoxide::cdp::js_protocol::runtime::{EventConsoleApiCalled, EventExceptionThrown};
use chromiumoxide::page::ScreenshotParams;
use chromiumoxide::Page;
use futures::StreamExt;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The Chromium that ships in this environment; `CHROME` overrides it.
const CHROME: &str = "/opt/pw-browsers/chromium";

/// How a request is answered.
pub enum Reply {
    /// A made-up response: status, content type, body.
    Fake(u16, &'static str, String),
    /// Never answered.
    Hang,
}

impl Reply {
    pub fn json(v: &Value) -> Reply {
        Reply::Fake(200, "application/json", v.to_string())
    }
}

/// Picks a reply for a URL, or `None` to let it through.
pub type Route = Arc<dyn Fn(&str) -> Option<Reply> + Send + Sync>;

pub struct Run {
    browser: Browser,
    pub base: String,
    failures: Vec<String>,
}

impl Run {
    /// Starts Chromium; the base URL is the first argument (default: the local server).
    pub async fn start(default_base: &str) -> Result<Run> {
        let base = std::env::args()
            .nth(1)
            .unwrap_or_else(|| default_base.to_string());
        let chrome = std::env::var("CHROME").unwrap_or_else(|_| CHROME.into());
        // E2E_PROFILE_DIR: a Chrome profile of its own, so several runs can share a machine.
        let profile =
            std::env::var("E2E_PROFILE_DIR").unwrap_or_else(|_| "/tmp/chromiumoxide-runner".into());
        let config = BrowserConfig::builder()
            .chrome_executable(chrome)
            .user_data_dir(profile)
            .no_sandbox()
            .new_headless_mode()
            .enable_request_intercept()
            .viewport(None)
            .request_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| anyhow!(e))?;
        let (browser, mut handler) = Browser::launch(config).await?;
        tokio::spawn(async move { while handler.next().await.is_some() {} });
        Ok(Run {
            browser,
            base,
            failures: Vec::new(),
        })
    }

    /// A new tab in its own browser context (fresh storage), at this size.
    pub async fn tab(&self, width: u32, height: u32) -> Result<Tab> {
        let ctx = self
            .browser
            .create_browser_context(Default::default())
            .await?;
        let page = self
            .browser
            .new_page(
                CreateTargetParams::builder()
                    .url("about:blank")
                    .browser_context_id(ctx)
                    .build()
                    .map_err(|e| anyhow!(e))?,
            )
            .await?;
        Tab::new(page, width, height).await
    }

    /// How many tabs the browser has open (all contexts).
    pub async fn pages(&self) -> usize {
        self.browser.pages().await.map_or(0, |p| p.len())
    }

    pub fn check(&mut self, ok: bool, what: impl AsRef<str>) {
        let what = what.as_ref();
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            self.failures.push(what.to_string());
        }
    }

    /// Prints the summary and exits non-zero on failures.
    pub async fn finish(mut self) {
        let _ = self.browser.close().await;
        if self.failures.is_empty() {
            println!("all passed");
        } else {
            println!("{} failed", self.failures.len());
            std::process::exit(1);
        }
    }
}

pub struct Tab {
    pub page: Arc<Page>,
    routes: Arc<Mutex<Vec<Route>>>,
    /// Page errors and console errors.
    pub errors: Arc<Mutex<Vec<String>>>,
    /// Every URL requested.
    pub requests: Arc<Mutex<Vec<String>>>,
}

impl Tab {
    async fn new(page: Page, width: u32, height: u32) -> Result<Tab> {
        let page = Arc::new(page);
        page.execute(SetDeviceMetricsOverrideParams::new(
            width as i64,
            height as i64,
            1.0,
            false,
        ))
        .await?;
        // Requests skip the site's service worker, so faked and failed downloads reach the
        // page. (The worker itself isn't tested here: under this driver it now and then never
        // starts. Offline use is checked in a real browser, see docs/development.md.)
        page.execute(SetBypassServiceWorkerParams::new(true))
            .await?;
        // E2E_CPU_SLOWDOWN=4: a slower machine (like CI's), to catch timing bugs locally.
        if let Some(rate) = std::env::var("E2E_CPU_SLOWDOWN")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
        {
            page.execute(
                chromiumoxide::cdp::browser_protocol::emulation::SetCpuThrottlingRateParams::new(
                    rate,
                ),
            )
            .await?;
        }
        let tab = Tab {
            page: page.clone(),
            routes: Arc::default(),
            errors: Arc::default(),
            requests: Arc::default(),
        };

        let mut paused = page.event_listener::<EventRequestPaused>().await?;
        let (p, routes) = (page.clone(), tab.routes.clone());
        tokio::spawn(async move {
            while let Some(ev) = paused.next().await {
                let url = ev.request.url.clone();
                let reply = {
                    let routes = routes.lock().unwrap();
                    routes.iter().rev().find_map(|r| r(&url))
                };
                let id = ev.request_id.clone();
                let _ = match reply {
                    None => p.execute(ContinueRequestParams::new(id)).await.map(|_| ()),
                    Some(Reply::Hang) => Ok(()),
                    Some(Reply::Fake(status, ctype, body)) => {
                        let params = FulfillRequestParams::builder()
                            .request_id(id)
                            .response_code(status as i64)
                            .response_headers(vec![
                                HeaderEntry::new("content-type", ctype),
                                HeaderEntry::new("access-control-allow-origin", "*"),
                            ])
                            .body(base64(body.as_bytes()))
                            .build()
                            .expect("fulfill params");
                        p.execute(params).await.map(|_| ())
                    }
                };
            }
        });

        let mut sent = page.event_listener::<EventRequestWillBeSent>().await?;
        let requests = tab.requests.clone();
        tokio::spawn(async move {
            while let Some(ev) = sent.next().await {
                requests.lock().unwrap().push(ev.request.url.clone());
            }
        });
        let mut thrown = page.event_listener::<EventExceptionThrown>().await?;
        let errors = tab.errors.clone();
        tokio::spawn(async move {
            while let Some(ev) = thrown.next().await {
                let d = &ev.exception_details;
                let msg = d
                    .exception
                    .as_ref()
                    .and_then(|e| e.description.clone())
                    .unwrap_or_else(|| d.text.clone());
                errors.lock().unwrap().push(format!("pageerror: {msg}"));
            }
        });
        let mut console = page.event_listener::<EventConsoleApiCalled>().await?;
        let errors = tab.errors.clone();
        tokio::spawn(async move {
            while let Some(ev) = console.next().await {
                if format!("{:?}", ev.r#type).to_lowercase() == "error" {
                    let text: Vec<String> = ev
                        .args
                        .iter()
                        .map(|a| {
                            a.value
                                .as_ref()
                                .map(|v| v.to_string())
                                .or_else(|| a.description.clone())
                                .unwrap_or_default()
                        })
                        .collect();
                    errors
                        .lock()
                        .unwrap()
                        .push(format!("console: {}", text.join(" ")));
                }
            }
        });
        // Confirm dialogs are accepted.
        let mut dialogs = page
            .event_listener::<EventJavascriptDialogOpening>()
            .await?;
        let p = page.clone();
        tokio::spawn(async move {
            while dialogs.next().await.is_some() {
                let _ = p.execute(HandleJavaScriptDialogParams::new(true)).await;
            }
        });
        Ok(tab)
    }

    /// Answers matching requests (routes added later win).
    pub fn route(&self, r: impl Fn(&str) -> Option<Reply> + Send + Sync + 'static) {
        self.routes.lock().unwrap().push(Arc::new(r));
    }

    /// Runs before every page load (e.g. to seed localStorage).
    pub async fn init_script(&self, js: &str) -> Result<()> {
        self.page.evaluate_on_new_document(js.to_string()).await?;
        Ok(())
    }

    pub async fn goto(&self, url: &str) -> Result<()> {
        self.page.goto(url).await?;
        Ok(())
    }

    pub async fn reload(&self) -> Result<()> {
        self.page.reload().await?;
        Ok(())
    }

    /// Navigates within the app.
    pub async fn hash(&self, h: &str) -> Result<()> {
        self.eval(&format!("location.hash = {}", js_str(h))).await?;
        Ok(())
    }

    pub async fn eval(&self, js: &str) -> Result<Value> {
        let r = self.page.evaluate(js.to_string()).await?;
        Ok(r.value().cloned().unwrap_or(Value::Null))
    }

    /// The first element matching `sel` whose text contains `text` ("" = any), as a JS
    /// expression.
    fn find(sel: &str, text: &str) -> String {
        format!(
            "[...document.querySelectorAll({})].find(e => e.textContent.includes({}))",
            js_str(sel),
            js_str(text)
        )
    }

    pub async fn exists(&self, sel: &str, text: &str) -> bool {
        self.eval(&format!("!!{}", Self::find(sel, text)))
            .await
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    /// Waits up to `secs` for an element (with that text); true if it showed up.
    pub async fn wait_for(&self, sel: &str, text: &str, secs: u64) -> bool {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if self.exists(sel, text).await {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        false
    }

    /// Polls `f` every 100 ms for up to `secs`; true once it returns true.
    pub async fn until<F, Fut>(&self, secs: u64, mut f: F) -> bool
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = bool>,
    {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            if f().await {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Polls a JS expression until it is `true`.
    pub async fn until_js(&self, secs: u64, js: &str) -> bool {
        self.until(secs, || async {
            self.eval(js).await.ok().and_then(|v| v.as_bool()) == Some(true)
        })
        .await
    }

    /// Waits for an element, failing after 30 s.
    pub async fn wait(&self, sel: &str) -> Result<()> {
        self.wait_text(sel, "").await
    }

    pub async fn wait_text(&self, sel: &str, text: &str) -> Result<()> {
        if self.wait_for(sel, text, 30).await {
            Ok(())
        } else {
            Err(anyhow!("timed out waiting for {sel} {text:?}"))
        }
    }

    /// Clicks the first element matching `sel` (with that text) with the mouse.
    /// Retries when the page redraws the element between finding and clicking it.
    pub async fn click(&self, sel: &str, text: &str) -> Result<()> {
        let mut last = None;
        for _ in 0..4 {
            match self.click_once(sel, text).await {
                Ok(()) => return Ok(()),
                Err(e) => last = Some(e),
            }
            self.sleep(150).await;
        }
        Err(last.unwrap_or_else(|| anyhow!("click {sel} {text:?} failed")))
    }

    async fn click_once(&self, sel: &str, text: &str) -> Result<()> {
        self.wait_text(sel, text).await?;
        let mark = "data-e2e-target";
        self.eval(&format!(
            "document.querySelectorAll('[{mark}]').forEach(e => e.removeAttribute('{mark}')); {}.setAttribute('{mark}', '')",
            Self::find(sel, text)
        ))
        .await?;
        self.page
            .find_element(format!("[{mark}]"))
            .await?
            .click()
            .await?;
        Ok(())
    }

    /// The middle of a square ("e4") of the play board inside `scope`, on screen.
    /// `flipped`: the board is drawn from Black's side.
    async fn square_point(
        &self,
        scope: &str,
        sq: &str,
        flipped: bool,
    ) -> Result<chromiumoxide::layout::Point> {
        let b = sq.as_bytes();
        let (file, rank) = ((b[0] - b'a') as f64, (b[1] - b'1') as f64);
        let (fx, fy) = if flipped {
            (7.0 - file, rank)
        } else {
            (file, 7.0 - rank)
        };
        let r = self
            .eval(&format!(
                "(() => {{ const r = document.querySelector({}).getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; }})()",
                js_str(&format!("{scope} .board-hit"))
            ))
            .await?;
        let v: Vec<f64> = r
            .as_array()
            .ok_or_else(|| anyhow!("no board in {scope}"))?
            .iter()
            .filter_map(|x| x.as_f64())
            .collect();
        let [left, top, w, h] = v[..] else {
            return Err(anyhow!("no board in {scope}"));
        };
        Ok(chromiumoxide::layout::Point::new(
            left + (fx + 0.5) * w / 8.0,
            top + (fy + 0.5) * h / 8.0,
        ))
    }

    /// Clicks a square ("e4") of the play board inside `scope`, with the mouse.
    /// `flipped`: the board is drawn from Black's side.
    pub async fn click_square(&self, scope: &str, sq: &str, flipped: bool) -> Result<()> {
        let point = self.square_point(scope, sq, flipped).await?;
        self.page.click(point).await?;
        Ok(())
    }

    /// Drags the piece on `from` to `to` ("e7", "e8") with the mouse, in small steps.
    pub async fn drag(&self, scope: &str, from: &str, to: &str, flipped: bool) -> Result<()> {
        use chromiumoxide::cdp::browser_protocol::input::{
            DispatchMouseEventParams, DispatchMouseEventType, MouseButton,
        };
        let a = self.square_point(scope, from, flipped).await?;
        let b = self.square_point(scope, to, flipped).await?;
        let event = |kind: DispatchMouseEventType, x: f64, y: f64, buttons: i64| {
            DispatchMouseEventParams::builder()
                .r#type(kind)
                .x(x)
                .y(y)
                .button(MouseButton::Left)
                .buttons(buttons)
                .click_count(1)
                .build()
                .map_err(|e| anyhow!(e))
        };
        self.page
            .execute(event(DispatchMouseEventType::MouseMoved, a.x, a.y, 0)?)
            .await?;
        self.page
            .execute(event(DispatchMouseEventType::MousePressed, a.x, a.y, 1)?)
            .await?;
        for i in 1..=8 {
            let t = f64::from(i) / 8.0;
            let (x, y) = (a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            self.page
                .execute(event(DispatchMouseEventType::MouseMoved, x, y, 1)?)
                .await?;
        }
        self.page
            .execute(event(DispatchMouseEventType::MouseReleased, b.x, b.y, 0)?)
            .await?;
        Ok(())
    }

    /// Plays a move ("e2e4") on the play board by clicking its two squares.
    pub async fn play(&self, scope: &str, uci: &str, flipped: bool) -> Result<()> {
        self.click_square(scope, &uci[0..2], flipped).await?;
        self.sleep(150).await;
        self.click_square(scope, &uci[2..4], flipped).await
    }

    /// Types into an input (focused by clicking).
    pub async fn fill(&self, sel: &str, text: &str) -> Result<()> {
        self.click(sel, "").await?;
        self.page
            .find_element(":focus")
            .await?
            .type_str(text)
            .await?;
        Ok(())
    }

    /// Presses a key ("End", "ArrowLeft"…) on the page.
    pub async fn press(&self, key: &str) -> Result<()> {
        // Looking up a node can race a redraw or reload; try again.
        let mut last = None;
        for _ in 0..4 {
            match self.page.find_element("body").await {
                Ok(body) => return Ok(body.press_key(key).await.map(|_| ())?),
                Err(e) => last = Some(e),
            }
            self.sleep(150).await;
        }
        Err(last.map_or_else(|| anyhow!("press {key} failed"), Into::into))
    }

    pub async fn text(&self, sel: &str) -> String {
        self.eval(&format!(
            "document.querySelector({})?.textContent ?? ''",
            js_str(sel)
        ))
        .await
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
    }

    pub async fn count(&self, sel: &str) -> usize {
        self.eval(&format!(
            "document.querySelectorAll({}).length",
            js_str(sel)
        ))
        .await
        .ok()
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize
    }

    pub async fn local(&self, key: &str) -> Option<String> {
        self.eval(&format!("localStorage.getItem({})", js_str(key)))
            .await
            .ok()
            .and_then(|v| v.as_str().map(String::from))
    }

    pub async fn set_files(&self, sel: &str, path: &str) -> Result<()> {
        let el = self.page.find_element(sel).await?;
        self.page
            .execute(
                SetFileInputFilesParams::builder()
                    .files(vec![path.to_string()])
                    .backend_node_id(el.backend_node_id)
                    .build()
                    .map_err(|e| anyhow!(e))?,
            )
            .await?;
        Ok(())
    }

    #[allow(deprecated)]
    pub async fn offline(&self, on: bool) -> Result<()> {
        self.page
            .execute(EmulateNetworkConditionsParams::new(on, 0.0, -1.0, -1.0))
            .await?;
        Ok(())
    }

    pub async fn screenshot(&self, path: &str) -> Result<()> {
        self.page
            .save_screenshot(ScreenshotParams::builder().build(), path)
            .await?;
        Ok(())
    }

    pub fn errors(&self) -> Vec<String> {
        self.errors.lock().unwrap().clone()
    }

    /// Requested URLs (path + query) on this site matching `f`.
    pub fn requested(&self, f: impl Fn(&str) -> bool) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter_map(|u| {
                let rest = u.split_once("://")?.1;
                let path = &rest[rest.find('/')?..];
                f(u).then(|| path.to_string())
            })
            .collect()
    }

    pub async fn sleep(&self, ms: u64) {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }
}

/// A Rust string as a JS string literal.
pub fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64() {
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"M"), "TQ==");
    }
}
