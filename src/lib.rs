#[cfg(all(target_arch = "wasm32", feature = "web"))]
include!("web.rs");
