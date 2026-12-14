//! With an app manifest (build.rs `COMMANDS`), Tauri rejects every app command the ACL does not
//! allow, so a command registered in lib.rs but missing from build.rs or permissions/app.toml
//! fails in the built app with "not allowed by ACL". The three lists must match.

use std::collections::BTreeSet;

fn read(path: &str) -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/").to_string() + path).unwrap()
}

/// The quoted words between `start` and the next `end`.
fn quoted(src: &str, start: &str, end: &str) -> BTreeSet<String> {
    let from = src.find(start).unwrap_or_else(|| panic!("{start} not found")) + start.len();
    let body = &src[from..from + src[from..].find(end).unwrap()];
    body.split('"').skip(1).step_by(2).map(str::to_string).collect()
}

#[test]
fn every_registered_command_is_allowed() {
    let lib = read("src/lib.rs");
    let from = lib.find("generate_handler![").unwrap();
    let handler = &lib[from..from + lib[from..].find(']').unwrap()];
    let registered: BTreeSet<String> = handler
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
        .filter_map(|w| w.strip_prefix("commands::"))
        .map(str::to_string)
        .collect();
    assert!(registered.len() > 20, "parsed {registered:?}");
    let manifest = quoted(&read("build.rs"), "const COMMANDS: &[&str] = &[", "];");
    let allowed = quoted(&read("permissions/app.toml"), "commands.allow = [", "]");
    assert_eq!(registered, manifest, "build.rs COMMANDS vs lib.rs generate_handler!");
    assert_eq!(registered, allowed, "permissions/app.toml allow-app-commands vs lib.rs generate_handler!");
}
