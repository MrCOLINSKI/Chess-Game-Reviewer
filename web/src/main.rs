mod app;
mod pages;
mod services;
mod ui;
mod util;

fn main() {
    console_error_panic_hook::set_once();
    // Keys earlier versions kept that nothing reads any more.
    util::store_remove("recent_users");
    util::store_remove("puz_hist");
    util::set_theme(&util::theme(), false);
    services::update::watch();
    ui::height::watch();
    ui::sound::unlock_on_first_gesture();
    // The placeholders from index.html; the app draws the real ones.
    if let Some(d) = util::window().document() {
        pages::home::keep_typed(&d);
        for id in ["boot", "boot-home"] {
            if let Some(el) = d.get_element_by_id(id) {
                el.remove();
            }
        }
    }
    leptos::mount::mount_to_body(app::App);
}
