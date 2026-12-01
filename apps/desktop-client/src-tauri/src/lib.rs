//! Thin desktop client shell (`docs/technical_prd.md` §8; `docs/implementation_plan.md` step P2.1).
//!
//! Phase 0: an empty window. Daemon spawn / attach, the tray, plugins and the CSP arrive in P2.1.

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .run(tauri::generate_context!())
        .expect("error while running the AI Office client");
}
