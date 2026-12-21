#[cfg(not(target_arch = "wasm32"))]
uniffi::setup_scaffolding!();

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn transition(snapshot: String, action: String) -> String {
    serde_json::to_string(&meridian_core::booking::transition(&snapshot, &action)).unwrap()
}
