fn main() {
    // The shell's own commands are listed, so each needs a permission in `capabilities/`
    // (`allow-daemon-endpoint`, …) instead of being open to every window by default.
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "daemon_endpoint",
            "save_text_file",
            "quit_service",
            "report_office_state",
        ]),
    ))
    .expect("failed to run tauri-build");
}
