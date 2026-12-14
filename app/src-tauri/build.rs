const COMMANDS: &[&str] = &[
    "get_status", "get_settings", "set_settings", "list_history", "acknowledge", "copy_text",
    "paste_again", "teach", "reload_rules", "get_dictionary", "set_dictionary", "get_corrections",
    "set_corrections", "get_prompt", "set_prompt", "run_eval", "download_models", "check_permissions",
    "open_permission_settings", "capture_hotkey", "test_recording", "set_paused", "open_main", "quit",
];

fn main() {
    // Declaring the app's commands makes them subject to capabilities (permissions/app.toml).
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri build");
}
