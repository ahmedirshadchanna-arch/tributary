#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager as _, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tributary_engine::{bridge, Link, Manager, NewJob, Settings, Snapshot, Status};

type Engine<'a> = State<'a, Arc<Manager>>;
type Reply<T> = Result<T, String>;

fn text<E: std::fmt::Display>(e: E) -> String {
    format!("{e:#}")
}

#[tauri::command]
fn snapshot(m: Engine) -> Snapshot {
    m.snapshot()
}

#[tauri::command]
fn add(m: Engine, job: NewJob) -> Reply<u64> {
    m.add(job).map_err(text)
}

#[tauri::command]
fn pause(m: Engine, id: u64) -> Reply<()> {
    m.pause(id).map_err(text)
}

#[tauri::command]
fn resume(m: Engine, id: u64) -> Reply<()> {
    m.resume(id).map_err(text)
}

#[tauri::command]
fn restart(m: Engine, id: u64) -> Reply<()> {
    m.restart(id).map_err(text)
}

#[tauri::command]
fn remove(m: Engine, id: u64, delete_file: bool) -> Reply<()> {
    m.remove(id, delete_file).map_err(text)
}

#[tauri::command]
fn save_settings(m: Engine, settings: Settings) -> Reply<()> {
    m.save_settings(settings).map_err(text)
}

#[tauri::command]
async fn replace_link(m: Engine<'_>, id: u64, url: String) -> Reply<()> {
    let link = Link { url, ..Default::default() };
    m.replace_link(id, link).await.map_err(text)
}

fn explorer(arg: impl AsRef<std::ffi::OsStr>) -> Reply<()> {
    Command::new("explorer").arg(arg).spawn().map(|_| ()).map_err(text)
}

#[tauri::command]
fn show_in_folder(m: Engine, id: u64) -> Reply<()> {
    let (path, done) = m.file_path(id).ok_or("No such download.")?;
    let folder = path.parent().unwrap_or(Path::new("."));
    if done && path.exists() {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            return Command::new("explorer")
                .raw_arg(format!("/select,\"{}\"", path.display()))
                .spawn()
                .map(|_| ())
                .map_err(text);
        }
    }
    explorer(folder)
}

/// Opens a finished file. Programs are only revealed, never launched from here.
#[tauri::command]
fn open_file(m: Engine, id: u64) -> Reply<()> {
    let (path, done) = m.file_path(id).ok_or("No such download.")?;
    if !done || !path.exists() {
        return Err("The file is not there. It may have been moved or deleted.".into());
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    const SAFE: &[&str] = &[
        "mp4", "mkv", "webm", "mov", "avi", "mp3", "m4a", "flac", "wav", "ogg", "opus", "pdf", "txt", "csv",
        "epub", "png", "jpg", "jpeg", "gif", "webp", "zip", "rar", "7z", "gz", "xz", "tar", "zst",
    ];
    if SAFE.contains(&ext.as_str()) {
        explorer(&path)
    } else {
        show_in_folder(m, id)
    }
}

/// Opens the page a download came from, in the default browser.
#[tauri::command]
fn open_page(m: Engine, id: u64) -> Reply<()> {
    let url = m.referer(id).ok_or("The source page was not recorded.")?;
    explorer(url)
}

/// Chromium browsers found on this PC: name, program, extensions page.
fn installed_browsers() -> Vec<(&'static str, std::path::PathBuf, &'static str)> {
    let known = [
        ("Microsoft Edge", r"Microsoft\Edge\Application\msedge.exe", "edge://extensions"),
        ("Google Chrome", r"Google\Chrome\Application\chrome.exe", "chrome://extensions"),
        ("Brave", r"BraveSoftware\Brave-Browser\Application\brave.exe", "brave://extensions"),
        ("Vivaldi", r"Vivaldi\Application\vivaldi.exe", "vivaldi://extensions"),
        ("Opera", r"Programs\Opera\opera.exe", "opera://extensions"),
    ];
    let roots: Vec<_> = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].iter().filter_map(std::env::var_os).collect();
    known
        .into_iter()
        .filter_map(|(name, file, page)| {
            let path = roots.iter().map(|r| Path::new(r).join(file)).find(|p| p.is_file())?;
            Some((name, path, page))
        })
        .collect()
}

fn extension_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().skip(1).take(4).map(|a| a.join("extension")).find(|d| d.join("manifest.json").is_file())
}

#[tauri::command]
fn browsers() -> Vec<&'static str> {
    installed_browsers().into_iter().map(|b| b.0).collect()
}

/// Opens the browser's extensions page and the folder to load, and leaves the
/// pairing code in that folder so nothing has to be typed. Returns the folder.
#[tauri::command]
fn setup_browser(m: Engine, name: String) -> Reply<String> {
    let (_, program, page) = installed_browsers().into_iter().find(|b| b.0 == name).ok_or("That browser was not found.")?;
    let dir = extension_dir().ok_or("The extension folder is missing. Keep it next to the app.")?;
    let s = m.settings();
    let pairing = serde_json::json!({ "token": s.token, "port": s.bridge_port });
    std::fs::write(dir.join("pairing.json"), pairing.to_string()).map_err(text)?;
    Command::new(program).arg(page).spawn().map_err(text)?;
    explorer(&dir)?;
    Ok(dir.display().to_string())
}

/// The small window that follows one download: file info, progress, then completion.
fn download_window(app: &AppHandle, id: u64, prompt: bool) {
    let label = format!("dl-{id}");
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
        .title("Tributary download")
        .inner_size(600.0, if prompt { 330.0 } else { 470.0 })
        .resizable(true)
        .center()
        .focused(true)
        // It has to appear over the browser that just sent the link.
        .always_on_top(true)
        // The page's title carries the live percentage to the taskbar.
        .on_document_title_changed(|w, title| {
            let _ = w.set_title(&title);
        })
        .initialization_script(format!("window.__download = {{ id: {id}, prompt: {prompt} }};"))
        .build();
    if let Err(e) = built {
        eprintln!("could not open the download window: {e}");
    }
}

/// Opens windows for downloads the browser sends and for ones that finish.
fn watch_downloads(app: AppHandle, manager: Arc<Manager>) {
    std::thread::spawn(move || {
        let mut before: std::collections::HashMap<u64, Status> = manager.status().into_iter().collect();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(250));
            let settings = manager.settings();
            for id in manager.take_announced() {
                download_window(&app, id, settings.confirm_start);
            }
            let now = manager.status();
            for &(id, status) in &now {
                if status == Status::Completed && before.get(&id).is_some_and(|s| *s != Status::Completed) && settings.show_windows {
                    download_window(&app, id, false);
                }
            }
            before = now.into_iter().collect();
        }
    });
}

// Window-creating commands are async: building one from a sync command deadlocks on Windows.
#[tauri::command]
async fn show_download(app: AppHandle, id: u64) {
    download_window(&app, id, false);
}

#[tauri::command]
fn close_window(window: WebviewWindow) {
    let _ = window.close();
}

#[tauri::command]
fn resize_window(window: WebviewWindow, height: f64) {
    let _ = window.set_size(tauri::LogicalSize::new(600.0, height.clamp(200.0, 800.0)));
}

#[tauri::command]
fn keep_on_top(window: WebviewWindow, on: bool) {
    let _ = window.set_always_on_top(on);
}

#[tauri::command]
async fn inspect(m: Engine<'_>, id: u64) -> Reply<()> {
    m.inspect(id).await.map_err(text)
}

#[tauri::command]
fn save_as(m: Engine, id: u64, path: String) -> Reply<()> {
    m.save_as(id, Path::new(path.trim())).map_err(text)
}

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
/// Passed when Windows starts us: stay in the tray.
const HIDDEN: &str = "--hidden";

fn registry(args: &[&str]) -> Reply<bool> {
    let mut c = Command::new("reg");
    c.args(args).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    Ok(c.status().map_err(text)?.success())
}

#[tauri::command]
fn autostart() -> Reply<bool> {
    registry(&["query", RUN_KEY, "/v", "Tributary"])
}

#[tauri::command]
fn set_autostart(on: bool) -> Reply<()> {
    let ok = if on {
        let exe = std::env::current_exe().map_err(text)?;
        let command = format!("\"{}\" {HIDDEN}", exe.display());
        registry(&["add", RUN_KEY, "/v", "Tributary", "/t", "REG_SZ", "/d", &command, "/f"])?
    } else {
        !autostart()? || registry(&["delete", RUN_KEY, "/v", "Tributary", "/f"])?
    };
    ok.then_some(()).ok_or_else(|| "Windows did not accept the startup setting.".into())
}

/// On the first run, start with Windows. Later runs respect the choice and
/// only refresh the path in case the app was moved.
fn init_autostart(data: &Path) {
    let marker = data.join("autostart-initialized");
    if !marker.exists() {
        if set_autostart(true).is_ok() {
            let _ = std::fs::write(marker, "");
        }
    } else if autostart() == Ok(true) {
        let _ = set_autostart(true);
    }
}

fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// The icon by the clock. Closing the window leaves the app here, still downloading.
fn add_tray(app: &tauri::App) -> tauri::Result<()> {
    let item = |id: &str, label: &str| MenuItem::with_id(app, id, label, true, None::<&str>);
    let menu = Menu::with_items(
        app,
        &[
            &item("open", "Open Tributary")?,
            &item("pause", "Pause all")?,
            &item("resume", "Resume all")?,
            &PredefinedMenuItem::separator(app)?,
            &item("quit", "Quit")?,
        ],
    )?;
    let mut tray = TrayIconBuilder::new()
        .tooltip("Tributary")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let manager = app.state::<Arc<Manager>>().inner().clone();
            match event.id().as_ref() {
                "open" => show_window(app),
                "pause" => manager.pause_all(),
                "resume" => manager.resume_all(),
                "quit" => {
                    let app = app.clone();
                    tauri::async_runtime::spawn(async move {
                        manager.shutdown().await;
                        app.exit(0);
                    });
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

fn main() {
    let runtime = tokio::runtime::Runtime::new().expect("async runtime");
    tauri::async_runtime::set(runtime.handle().clone());
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !args.iter().any(|a| a == HIDDEN) {
                show_window(app);
            }
        }))
        .on_window_event(|window, event| {
            // Only the main window hides to the tray; download windows really close.
            if let (WindowEvent::CloseRequested { api, .. }, "main") = (event, window.label()) {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .setup(move |app| {
            let database = app.path().app_data_dir()?.join("tributary.db");
            let _inside = runtime.enter();
            let manager = Manager::open(&database)?;
            runtime.spawn(bridge::serve(manager.clone()));
            watch_downloads(app.handle().clone(), manager.clone());
            app.manage(manager);
            app.manage(runtime);
            add_tray(app)?;
            // Development builds must not register themselves to start with Windows.
            if !cfg!(debug_assertions) {
                init_autostart(&app.path().app_data_dir()?);
            }
            if !std::env::args().any(|a| a == HIDDEN) {
                show_window(app.handle());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            snapshot, add, pause, resume, restart, remove, save_settings, replace_link, show_in_folder, open_file, open_page, browsers, setup_browser, autostart, set_autostart, show_download, close_window, resize_window, keep_on_top, inspect, save_as
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tributary");
}
