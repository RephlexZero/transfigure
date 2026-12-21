mod components;
mod engine;
mod shapes;
mod state;
mod types;
pub mod utils;

fn main() {
    console_error_panic_hook::set_once();

    // The conversion workers load this same module, and have no page.
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };

    leptos::mount::mount_to_body(components::App);

    // Drop the static first paint from index.html now the app is up.
    if let Some(boot) = document.get_element_by_id("boot") {
        boot.remove();
    }

    wasm_bindgen_futures::spawn_local(engine::keep_offline());
}
