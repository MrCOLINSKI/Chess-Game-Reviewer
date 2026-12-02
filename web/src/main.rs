mod api;
mod app;
mod assets;
mod board;
mod engine;
mod games;
mod home;
mod icons;
mod learn;
mod openings;
mod puzzles;
mod review_view;
mod samples;
mod saved;
mod sound;
mod util;

fn main() {
    console_error_panic_hook::set_once();
    // Searched usernames are no longer remembered; drop the old list.
    util::store_remove("recent_users");
    leptos::mount::mount_to_body(app::App);
}
