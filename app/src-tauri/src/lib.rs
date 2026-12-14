pub mod asr;
pub mod cli;
pub mod audio;
pub mod cleanup;
pub mod commands;
pub mod cues;
mod quiet;
pub mod engine;
pub mod hotkey;
pub mod llm;
pub mod models;
pub mod paste;
pub mod permissions;
pub mod pill;
pub mod settings;
pub mod state;
pub mod store;
pub mod tray;

use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Manager, WindowEvent};

use crate::engine::{EngineEvent, EngineMsg};
use crate::state::{DictationState, Msg, Shared, SharedState};

/// `--reload` on a second launch asks the running instance to re-read prompt, dictionary and
/// corrections (used by the skill's teach.sh); `--press <ms>` presses the dictation key for that
/// long, as if held (end-to-end tests without a hand on the keyboard); `--open <route>` shows the
/// main window.
fn handle_args(app: &AppHandle, args: &[String]) {
    if let Some(ms) = args.iter().position(|a| a == "--press").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<u64>().ok()) {
        let tx = app.state::<SharedState>().tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Key(hotkey::KeyEvent::Down, std::time::Instant::now()));
            std::thread::sleep(std::time::Duration::from_millis(ms));
            let _ = tx.send(Msg::Key(hotkey::KeyEvent::Up, std::time::Instant::now()));
        });
        return;
    }
    if args.iter().any(|a| a == "--reload") {
        let shared = app.state::<SharedState>();
        let (reply, answer) = oneshot::channel();
        shared.engine.send(EngineMsg::Reload { reply });
        std::thread::spawn(move || match answer.recv() {
            Ok(Ok(())) => log::info!("rules reloaded (--reload)"),
            other => log::warn!("--reload: {other:?}"),
        });
        return;
    }
    let route = args.iter().position(|a| a == "--open").and_then(|i| args.get(i + 1)).cloned();
    commands::show_main(app, route.as_deref().unwrap_or("/"));
}

/// Plain-text log at `~/voice-dictate/app.log`, rotated to `app.log.1` at 5 MB.
struct FileLog {
    path: PathBuf,
    file: Mutex<Option<std::fs::File>>,
}

const LOG_MAX: u64 = 5 * 1024 * 1024;

impl log::Log for FileLog {
    fn enabled(&self, meta: &log::Metadata) -> bool {
        meta.level() <= log::Level::Info || meta.target().starts_with("dixi_lib")
    }
    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!("{} {:<5} {} {}\n", store::now_rfc3339(), record.level(), record.target(), record.args());
        if cfg!(debug_assertions) {
            eprint!("{line}");
        }
        let mut guard = self.file.lock().unwrap();
        if std::fs::metadata(&self.path).map(|m| m.len() > LOG_MAX).unwrap_or(false) {
            *guard = None;
            let _ = std::fs::rename(&self.path, self.path.with_extension("log.1"));
        }
        if guard.is_none() {
            *guard = std::fs::OpenOptions::new().create(true).append(true).open(&self.path).ok();
        }
        if let Some(f) = guard.as_mut() {
            let _ = f.write_all(line.as_bytes());
        }
    }
    fn flush(&self) {}
}

fn init_log(data_dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(data_dir);
    let logger = FileLog { path: data_dir.join("app.log"), file: Mutex::new(None) };
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let data_dir = settings::data_dir();
    init_log(&data_dir);
    let initial = settings::load(&data_dir);
    paste::set_paragraph_key(initial.paragraph_key);
    log::info!("Dixi starting, data dir {}", data_dir.display());

    // CLI entry points run before Tauri (and before single-instance forwarding) and exit.
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--selftest") {
        let wav = args.get(i + 1).cloned().unwrap_or_default();
        std::process::exit(cli::selftest(&data_dir, &initial, &wav));
    }
    if let Some(i) = args.iter().position(|a| a == "--clean") {
        let text = args.get(i + 1).cloned().unwrap_or_default();
        std::process::exit(cli::clean(&data_dir, &initial, &text));
    }
    if args.iter().any(|a| a == "--eval") {
        std::process::exit(cli::eval(&data_dir, &initial));
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| handle_args(app, &args[1..])))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let handle = app.handle().clone();
            let (msg_tx, msg_rx) = channel::<Msg>();
            let (engine_tx, engine_rx) = channel::<EngineEvent>();
            let engine = engine::start_engine(data_dir.clone(), initial.clone(), engine_tx);
            let store = store::Store::new(data_dir.clone());
            let last = store.list_history(50, 0).ok().and_then(|h| h.into_iter().find(|e| e.mode != "learn"));
            let shared: SharedState = Arc::new(Shared {
                data_dir: data_dir.clone(),
                store,
                settings: Mutex::new(initial.clone()),
                state: Mutex::new(DictationState::IDLE),
                engine,
                hotkey: Mutex::new(None),
                models: Mutex::new(models::model_status(&data_dir)),
                last: Mutex::new(last),
                tx: msg_tx.clone(),
            });
            app.manage(shared.clone());

            // Hotkey events feed the state loop.
            let (key_tx, key_rx) = channel();
            *shared.hotkey.lock().unwrap() = Some(hotkey::start_hotkey_listener(initial.hotkey.clone(), key_tx));
            std::thread::spawn(move || {
                for ev in key_rx {
                    if msg_tx.send(Msg::Key(ev, std::time::Instant::now())).is_err() {
                        break;
                    }
                }
            });
            state::spawn_loop(handle.clone(), msg_rx);

            // Engine model statuses update the shared status, tray and UI.
            let h = handle.clone();
            std::thread::spawn(move || {
                for ev in engine_rx {
                    let shared = h.state::<SharedState>();
                    {
                        let mut m = shared.models.lock().unwrap();
                        match ev {
                            EngineEvent::Asr(s) => m.0 = s,
                            EngineEvent::Llm(s) => m.1 = s,
                            // the status reads the readout from the engine handle
                            EngineEvent::Backend(..) => {}
                        }
                    }
                    commands::emit_status(&h);
                }
            });

            tray::create(&handle)?;
            pill::init(&handle);

            if !initial.onboarded {
                commands::show_main(&handle, "/onboarding");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the main window hides it; the app lives in the menu bar.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::open_about,
            commands::delete_history,
            commands::clear_history,
            commands::get_footprint,
            commands::get_settings,
            commands::set_settings,
            commands::list_history,
            commands::acknowledge,
            commands::copy_text,
            commands::paste_again,
            commands::paste_as_spoken,
            commands::reject_change,
            commands::remove_correction,
            commands::restore_correction,
            commands::get_kept,
            commands::forget_kept,
            commands::teach,
            commands::reload_rules,
            commands::get_dictionary,
            commands::set_dictionary,
            commands::get_corrections,
            commands::set_corrections,
            commands::get_prompt,
            commands::set_prompt,
            commands::run_eval,
            commands::download_models,
            commands::check_permissions,
            commands::open_permission_settings,
            commands::capture_hotkey,
            commands::test_recording,
            commands::set_paused,
            commands::open_main,
            commands::quit,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                log::info!("Dixi exiting");
                // Free the models first (ggml-metal asserts in its exit-time destructor while they
                // are alive), waiting at most 3 s for a job in progress; then leave without running
                // static destructors at all, as a second guard.
                if let Some(shared) = app.try_state::<SharedState>() {
                    let engine = shared.engine.clone();
                    let (done_tx, done_rx) = channel::<()>();
                    std::thread::spawn(move || {
                        engine.shutdown();
                        let _ = done_tx.send(());
                    });
                    let _ = done_rx.recv_timeout(std::time::Duration::from_secs(3));
                }
                unsafe extern "C" {
                    fn _exit(code: i32) -> !;
                }
                unsafe { _exit(0) }
            }
        });
}
