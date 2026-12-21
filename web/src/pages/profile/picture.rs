//! The profile picture: shrinking and saving it, and the round avatar shown in the top bar
//! and on the profile page.
use super::sync::{authed, ctx, send, session, status_error, with_json, Sync, PIC};
use crate::util;
use gloo_net::http::Request;
use leptos::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// Side of the square picture kept for a profile (px).
const PIC_SIZE: u32 = 192;

/// The chosen image cropped to a centred square and shrunk to a small JPEG data URL.
pub(super) async fn shrink(file: web_sys::File) -> Result<String, String> {
    let bad = || "That file couldn\u{2019}t be read as a picture.".to_string();
    let url = web_sys::Url::create_object_url_with_blob(&file).map_err(|_| bad())?;
    let img = web_sys::HtmlImageElement::new().map_err(|_| bad())?;
    img.set_src(&url);
    let loaded = JsFuture::from(img.decode()).await;
    let _ = web_sys::Url::revoke_object_url(&url);
    loaded.map_err(|_| bad())?;
    let (w, h) = (img.natural_width() as f64, img.natural_height() as f64);
    let side = w.min(h);
    if side < 1.0 {
        return Err(bad());
    }
    let canvas: web_sys::HtmlCanvasElement = util::window()
        .document()
        .and_then(|d| d.create_element("canvas").ok())
        .ok_or_else(bad)?
        .unchecked_into();
    canvas.set_width(PIC_SIZE);
    canvas.set_height(PIC_SIZE);
    let ctx: web_sys::CanvasRenderingContext2d = canvas
        .get_context("2d")
        .ok()
        .flatten()
        .ok_or_else(bad)?
        .unchecked_into();
    let s = PIC_SIZE as f64;
    // JPEG has no transparency: see-through parts of a PNG or WebP turn white, not black.
    ctx.set_fill_style_str("#fff");
    ctx.fill_rect(0.0, 0.0, s, s);
    ctx.draw_image_with_html_image_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
        &img,
        (w - side) / 2.0,
        (h - side) / 2.0,
        side,
        side,
        0.0,
        0.0,
        s,
        s,
    )
    .map_err(|_| bad())?;
    for q in [0.85, 0.7, 0.5] {
        let data = canvas
            .to_data_url_with_type_and_encoder_options("image/jpeg", &JsValue::from_f64(q))
            .map_err(|_| bad())?;
        if data.len() < 46_000 {
            return Ok(data);
        }
    }
    Err(bad())
}

/// Saves (or with `None` removes) the profile picture.
pub(super) async fn set_picture(s: Sync, pic: Option<String>) -> Result<(), String> {
    let Some(sess) = session() else { return Ok(()) };
    let body = serde_json::json!({ "picture": pic.clone().unwrap_or_default() });
    match send(with_json(
        authed(Request::put("/api/account/picture"), &sess),
        &body,
    ))
    .await
    {
        Ok((200, _)) => {
            match &pic {
                Some(p) => util::store_set(PIC, p),
                None => util::store_remove(PIC),
            }
            s.picture.set(pic);
            Ok(())
        }
        Ok((429, _)) => {
            Err("That\u{2019}s a lot of new pictures for one day. Try again tomorrow.".into())
        }
        Ok((c, _)) => Err(status_error(c).to_string()),
        Err(e) => Err(e.to_string()),
    }
}

const ICON: &str = r#"<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="8.5" r="3.6"/><path d="M5.5 19.5a6.5 6.5 0 0 1 13 0"/></svg>"#;

/// A round profile picture: the photo, else the name's first letter, else a person icon.
#[component]
pub fn Avatar(#[prop(optional)] class: &'static str) -> impl IntoView {
    let s = ctx();
    view! {
        <span class=format!("avatar-c {class}")>
            {move || match (s.picture.get(), s.who.get()) {
                (Some(p), Some(_)) => view! { <img src=p alt=""/> }.into_any(),
                (_, Some(n)) => view! { <span class="avatar-letter">{n.chars().next().unwrap_or('?').to_uppercase().to_string()}</span> }.into_any(),
                _ => view! { <span class="avatar-none" inner_html=ICON></span> }.into_any(),
            }}
        </span>
    }
}

/// Top bar link to the profile page.
#[component]
pub fn ProfileButton(active: Signal<bool>) -> impl IntoView {
    let s = ctx();
    view! {
        <a class="profile-btn" href="#/account" class:on=move || s.who.get().is_some()
            class:active=move || active.get()
            aria-current=move || active.get().then_some("page")
            aria-label=move || match s.who.get() { Some(n) => format!("Profile: {n}"), None => "Profile".into() }
            title=move || match s.who.get() { Some(n) => format!("Signed in as {n}"), None => "Sign in to sync progress".into() }>
            <Avatar/>
        </a>
    }
}
