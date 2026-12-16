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
mod profile;
mod puzzles;
mod review_view;
mod samples;
mod saved;
mod scan;
mod sound;
mod update;
mod util;

fn main() {
    console_error_panic_hook::set_once();
    // Keys earlier versions kept that nothing reads any more.
    util::store_remove("recent_users");
    util::store_remove("puz_hist");
    util::set_theme(&util::theme(), false);
    update::watch();
    // The placeholder top bar from index.html; the app draws the real one.
    if let Some(boot) = util::window()
        .document()
        .and_then(|d| d.get_element_by_id("boot"))
    {
        boot.remove();
    }
    leptos::mount::mount_to_body(app::App);
}
