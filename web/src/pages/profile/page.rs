//! The profile page: the sign-in form when signed out, the profile when signed in.
use super::picture::{set_picture, shrink, Avatar};
use super::sections::{appearance, course_rows, linked_accounts};
use super::stats::{ago, favourites, month_year, stats, tiles};
use super::sync::{ctx, enter, leave, sync_now, valid_name, Status};
use crate::util;
use leptos::prelude::*;

#[component]
pub fn Account() -> impl IntoView {
    let s = ctx();
    let name = RwSignal::new(String::new());
    let pass = RwSignal::new(String::new());
    let create = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let err = RwSignal::new(None::<String>);
    // Re-renders "x min ago".
    let tick = RwSignal::new(0u32);
    if let Ok(t) = set_interval_with_handle(
        move || tick.update(|n| *n += 1),
        std::time::Duration::from_secs(20),
    ) {
        on_cleanup(move || t.clear());
    }

    let ok = move || valid_name(name.get().trim()) && pass.get().len() >= 8;
    let submit = move || {
        if busy.get_untracked() || !ok() {
            return;
        }
        busy.set(true);
        err.set(None);
        leptos::task::spawn_local(async move {
            let r = enter(
                s,
                name.get_untracked(),
                pass.get_untracked(),
                create.get_untracked(),
            )
            .await;
            busy.set(false);
            match r {
                Ok(()) => pass.set(String::new()),
                Err(e) => err.set(Some(e.to_string())),
            }
        });
    };
    let out = move |delete: bool| {
        if delete
            && !util::window()
                .confirm_with_message(
                    "Delete this profile and the progress saved with it? Progress on this device stays.",
                )
                .unwrap_or(false)
        {
            return;
        }
        busy.set(true);
        err.set(None);
        leptos::task::spawn_local(async move {
            let r = leave(s, delete).await;
            busy.set(false);
            if let Err(e) = r {
                err.set(Some(e.to_string()));
            }
        });
    };
    let picture = move |pic: Option<web_sys::File>| {
        busy.set(true);
        err.set(None);
        leptos::task::spawn_local(async move {
            let r = match pic {
                Some(f) => match shrink(f).await {
                    Ok(p) => set_picture(s, Some(p)).await,
                    Err(e) => Err(e),
                },
                None => set_picture(s, None).await,
            };
            busy.set(false);
            if let Err(e) = r {
                err.set(Some(e));
            }
        });
    };
    let on_file = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let file = input.files().and_then(|f| f.get(0));
        input.set_value("");
        if let Some(f) = file {
            picture(Some(f));
        }
    };

    let signed_in = move || {
        // Redrawn when a sync brings progress from another device.
        s.pulled.track();
        let st = stats();
        view! {
            <div class="acct-head">
                <label class="acct-pic" title="Change picture">
                    <Avatar class="big"/>
                    <span class="acct-pic-edit" inner_html=crate::ui::icons::ui("camera")></span>
                    <input type="file" accept="image/*" class="visually-hidden" on:change=on_file
                        disabled=move || busy.get() aria-label="Change profile picture"/>
                </label>
                <div class="acct-id">
                    <h1>{move || s.who.get().unwrap_or_default()}</h1>
                    <p class="muted acct-meta">
                        {move || s.since.get().map(|t| format!("Member since {}", month_year(t)))}
                        <span class="acct-sync" class:bad=move || matches!(s.status.get(), Status::Failed(_))>{move || {
                            tick.track();
                            match s.status.get() {
                                Status::Idle => "Not synced yet".to_string(),
                                Status::Syncing => "Syncing\u{2026}".into(),
                                Status::Synced(t) => format!("Synced {}", ago(t)),
                                Status::Failed(e) => format!("Not synced: {e}"),
                            }
                        }}</span>
                    </p>
                </div>
                <div class="acct-head-btns">
                    <button class="btn acct-sync-btn" disabled=move || busy.get() || s.status.get() == Status::Syncing
                        on:click=move |_| sync_now(s)>"Sync now"</button>
                    {move || s.picture.get().is_some().then(|| view! {
                        <button class="link-btn acct-pic-remove" disabled=move || busy.get() on:click=move |_| picture(None)>"Remove picture"</button>
                    })}
                </div>
            </div>
            <p class="err" role="alert">{move || err.get()}</p>
            {tiles(&st)}
            <h2 class="op-section">"Your openings"</h2>
            {favourites()}
            <h2 class="op-section">"Linked accounts"</h2>
            {linked_accounts()}
            <h2 class="op-section">"Courses"</h2>
            <div class="acct-courses">{course_rows()}</div>
            {appearance()}
            <div class="acct-foot">
                <button class="btn acct-signout" disabled=move || busy.get() on:click=move |_| out(false)>"Sign out"</button>
                <button class="btn ghost acct-delete" disabled=move || busy.get() on:click=move |_| out(true)>"Delete profile"</button>
            </div>
        }
    };
    let signed_out = move || {
        let st = stats();
        view! {
            <div class="acct-split">
                <form class="acct-form" on:submit=move |ev| { ev.prevent_default(); submit(); }>
                    <span class="acct-pic"><Avatar class="big"/></span>
                    <h1>{move || if create.get() { "Create a profile" } else { "Sign in" }}</h1>
                    {move || match s.status.get() {
                        Status::Failed(e) => Some(view! { <p class="err" role="status">{e}</p> }),
                        _ => None,
                    }}
                    <p class="muted">"Keep your courses, openings and puzzle rating on every device."</p>
                    <label>"Username"
                        <input type="text" autocomplete="username" autocapitalize="none" spellcheck="false" maxlength="24" aria-describedby="acct-hint"
                            prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                    </label>
                    <label>"Password"
                        <input type="password" minlength="8" aria-describedby="acct-hint"
                            autocomplete=move || if create.get() { "new-password" } else { "current-password" }
                            prop:value=move || pass.get() on:input=move |ev| pass.set(event_target_value(&ev))/>
                    </label>
                    <p class="form-hint show" id="acct-hint">{move || if create.get() {
                        "3\u{2013}24 letters, numbers, - or _. Password at least 8 characters. There\u{2019}s no email, so write the password down: it can\u{2019}t be reset."
                    } else { "" }}</p>
                    <button type="submit" class="btn primary acct-submit" disabled=move || busy.get() || !ok()>
                        {move || match (busy.get(), create.get()) {
                            (true, _) => "Please wait\u{2026}",
                            (false, true) => "Create profile",
                            (false, false) => "Sign in",
                        }}
                    </button>
                    <p class="err" role="alert">{move || err.get()}</p>
                    <button type="button" class="link-btn" on:click=move |_| { create.update(|c| *c = !*c); err.set(None); }>
                        {move || if create.get() { "I already have a profile" } else { "New here? Create a profile" }}
                    </button>
                </form>
                <div class="acct-preview">
                    <h2 class="op-section">"On this device"</h2>
                    <p class="muted small">{match super::sync::owner() {
                        Some(name) => format!("This is {name}\u{2019}s progress. It is only added to {name}\u{2019}s profile: signing in with another one opens that profile\u{2019}s own."),
                        None => "Signing in keeps all of this and adds it to your profile.".into(),
                    }}</p>
                    {st.any().then(|| tiles(&st))}
                    {favourites()}
                    <h2 class="op-section">"Linked accounts"</h2>
                    {linked_accounts()}
                    {appearance()}
                </div>
            </div>
        }
    };
    view! {
        <section class="acct">
            {move || if s.who.get().is_some() { signed_in().into_any() } else { signed_out().into_any() }}
        </section>
    }
}
