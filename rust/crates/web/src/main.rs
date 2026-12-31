pub mod api;
#[cfg(target_arch = "wasm32")]
mod app;
pub mod persistence;

#[cfg(target_arch = "wasm32")]
fn main() {
    yew::Renderer::<app::App>::new().render();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("pf-web targets wasm32-unknown-unknown; run trunk serve from crates/web");
}
