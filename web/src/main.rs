mod api;
mod app;
mod board;
mod engine;
mod games;
mod home;
mod icons;
mod review_view;
mod samples;
mod saved;
mod util;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(app::App);
}
