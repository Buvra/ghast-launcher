#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod mc_ping;
mod updater;
mod win_utils;

use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::WindowExtWindows;
use tao::window::WindowBuilder;
use wry::{WebContext, WebViewBuilder};

const INDEX_HTML: &str = include_str!("../assets/index.html");
const LOGO_PNG: &[u8] = include_bytes!("../assets/ghast_crown.png");

#[derive(Debug)]
enum UserEvent {
    EvalJs(String),
    DragWindow,
    MinimizeWindow,
    RestoreWindow,
    CloseWindow,
}

#[derive(Debug, Deserialize)]
struct IpcMessage {
    cmd: String,
    #[serde(default)]
    payload: serde_json::Value,
}

struct SharedState {
    config: Mutex<updater::LauncherConfig>,
    manifest: Mutex<updater::RemoteManifest>,
    busy: AtomicBool,
    game_running: AtomicBool,
    cancel_flag: Arc<AtomicBool>,
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn send_event(proxy: &EventLoopProxy<UserEvent>, kind: &str, data: serde_json::Value) {
    let envelope = json!({ "type": kind, "data": data });
    if let Ok(serialized) = serde_json::to_string(&envelope) {
        let js = format!("window.__ghastEvent && window.__ghastEvent({serialized});");
        let _ = proxy.send_event(UserEvent::EvalJs(js));
    }
}

fn push_full_state(proxy: &EventLoopProxy<UserEvent>, state: &Arc<SharedState>, verify_hash: bool) {
    let cfg = state.config.lock().unwrap().clone();
    let manifest = state.manifest.lock().unwrap().clone();
    let install = updater::detect_install_status(&manifest, verify_hash);
    send_event(
        proxy,
        "state",
        json!({
            "launcher_version": updater::LAUNCHER_VERSION,
            "config": cfg,
            "manifest": manifest,
            "install": install,
            "busy": state.busy.load(Ordering::Relaxed),
            "game_running": state.game_running.load(Ordering::Relaxed),
        }),
    );
}

fn spawn_refresh_remote(proxy: EventLoopProxy<UserEvent>, state: Arc<SharedState>, show_toast: bool) {
    std::thread::spawn(move || {
        let manifest = updater::fetch_manifest();
        let server_addr = manifest.server_address.clone();
        *state.manifest.lock().unwrap() = manifest.clone();
        push_full_state(&proxy, &state, false);

        let ping = mc_ping::ping_minecraft_server(&server_addr);
        send_event(&proxy, "ping", serde_json::to_value(&ping).unwrap_or_default());

        if show_toast {
            if manifest.online_api {
                send_event(
                    &proxy,
                    "toast",
                    json!({ "kind": "ok", "text": format!("Güncelleme kontrolü tamamlandı (v{})", manifest.client_version) }),
                );
            } else {
                send_event(
                    &proxy,
                    "toast",
                    json!({ "kind": "warn", "text": "API sunucusuna şu an ulaşılamıyor — yerel mod aktif." }),
                );
            }
        }
    });
}

fn handle_ipc(raw: String, proxy: EventLoopProxy<UserEvent>, state: Arc<SharedState>) {
    let Ok(msg) = serde_json::from_str::<IpcMessage>(&raw) else {
        return;
    };
    match msg.cmd.as_str() {
        "drag" => {
            let _ = proxy.send_event(UserEvent::DragWindow);
        }
        "minimize" => {
            let _ = proxy.send_event(UserEvent::MinimizeWindow);
        }
        "close" => {
            let _ = proxy.send_event(UserEvent::CloseWindow);
        }
        "init" => {
            push_full_state(&proxy, &state, false);
            spawn_refresh_remote(proxy, state, false);
        }
        "refresh" => {
            spawn_refresh_remote(proxy, state, true);
        }
        "ping_now" => {
            let addr = state.manifest.lock().unwrap().server_address.clone();
            std::thread::spawn(move || {
                let ping = mc_ping::ping_minecraft_server(&addr);
                send_event(&proxy, "ping", serde_json::to_value(&ping).unwrap_or_default());
            });
        }
        "save_config" => {
            let mut cfg = state.config.lock().unwrap().clone();
            if let Some(u) = msg.payload.get("username").and_then(|v| v.as_str()) {
                let clean = u.trim().to_string();
                cfg.username = clean.clone();
                if updater::is_valid_username(&clean) {
                    cfg.recent_usernames.retain(|x| !x.eq_ignore_ascii_case(&clean));
                    cfg.recent_usernames.insert(0, clean);
                    cfg.recent_usernames.truncate(6);
                }
            }
            if let Some(rd) = msg.payload.get("render_distance").and_then(|v| v.as_u64()) {
                cfg.render_distance = (rd as u32).clamp(4, 32);
            }
            if let Some(w) = msg.payload.get("width").and_then(|v| v.as_u64()) {
                cfg.width = (w as u32).clamp(800, 3840);
            }
            if let Some(h) = msg.payload.get("height").and_then(|v| v.as_u64()) {
                cfg.height = (h as u32).clamp(600, 2160);
            }
            if let Some(fs_on) = msg.payload.get("fullscreen").and_then(|v| v.as_bool()) {
                cfg.fullscreen = fs_on;
            }
            if let Some(ac) = msg.payload.get("auto_connect").and_then(|v| v.as_bool()) {
                cfg.auto_connect = ac;
            }
            if let Some(ol) = msg.payload.get("on_launch").and_then(|v| v.as_str())
                && matches!(ol, "minimize" | "keep" | "close")
            {
                cfg.on_launch = ol.to_string();
            }
            let _ = updater::save_config(&cfg);
            *state.config.lock().unwrap() = cfg;
            push_full_state(&proxy, &state, false);
            if msg.payload.get("silent").and_then(|v| v.as_bool()) != Some(true) {
                send_event(&proxy, "toast", json!({ "kind": "ok", "text": "Ayarlar kaydedildi." }));
            }
        }
        "reset_config" => {
            let cur_user = state.config.lock().unwrap().username.clone();
            let mut def = updater::LauncherConfig::default();
            def.username = cur_user;
            let _ = updater::save_config(&def);
            *state.config.lock().unwrap() = def;
            push_full_state(&proxy, &state, false);
            send_event(&proxy, "toast", json!({ "kind": "ok", "text": "Ayarlar varsayılana sıfırlandı." }));
        }
        "open_url" => {
            if let Some(url) = msg.payload.get("url").and_then(|v| v.as_str()) {
                win_utils::open_https_url(url);
            }
        }
        "open_folder" => {
            let manifest = state.manifest.lock().unwrap().clone();
            let status = updater::detect_install_status(&manifest, false);
            win_utils::open_folder(&PathBuf::from(status.install_dir));
        }
        "verify_files" => {
            if state.busy.swap(true, Ordering::SeqCst) {
                return;
            }
            std::thread::spawn(move || {
                send_event(
                    &proxy,
                    "progress",
                    serde_json::to_value(updater::ProgressEvent {
                        stage: "verifying".to_string(),
                        percent: 50.0,
                        downloaded_bytes: 0,
                        total_bytes: 0,
                        speed_mbps: 0.0,
                        message: "GhastClient.exe SHA-256 bütünlüğü denetleniyor...".to_string(),
                    })
                    .unwrap_or_default(),
                );
                let manifest = updater::fetch_manifest();
                *state.manifest.lock().unwrap() = manifest.clone();
                let st = updater::detect_install_status(&manifest, true);
                state.busy.store(false, Ordering::SeqCst);
                push_full_state(&proxy, &state, false);
                send_event(
                    &proxy,
                    "progress",
                    serde_json::to_value(updater::ProgressEvent {
                        stage: "idle".to_string(),
                        percent: 0.0,
                        downloaded_bytes: 0,
                        total_bytes: 0,
                        speed_mbps: 0.0,
                        message: String::new(),
                    })
                    .unwrap_or_default(),
                );
                let (kind, text) = if !st.installed {
                    ("warn", "GhastClient henüz kurulu değil.")
                } else if st.hash_mismatch {
                    ("err", "GhastClient.exe güncel değil veya değiştirilmiş — 'Güncelle' ile onar!")
                } else {
                    ("ok", "Tüm dosyalar ve SHA-256 imzası doğrulandı ✓")
                };
                send_event(&proxy, "toast", json!({ "kind": kind, "text": text }));
            });
        }
        "cancel_download" => {
            state.cancel_flag.store(true, Ordering::Relaxed);
        }
        "download_install" => {
            if state.game_running.load(Ordering::Relaxed) {
                send_event(&proxy, "toast", json!({ "kind": "warn", "text": "Güncelleme için önce açık GhastClient oyununu kapat." }));
                return;
            }
            if state.busy.swap(true, Ordering::SeqCst) {
                return;
            }
            state.cancel_flag.store(false, Ordering::Relaxed);
            push_full_state(&proxy, &state, false);
            std::thread::spawn(move || {
                let manifest = updater::fetch_manifest();
                *state.manifest.lock().unwrap() = manifest.clone();
                let cancel = state.cancel_flag.clone();
                let proxy_cb = proxy.clone();
                let res = updater::download_and_install(&manifest, &cancel, move |ev| {
                    send_event(&proxy_cb, "progress", serde_json::to_value(&ev).unwrap_or_default());
                });
                state.busy.store(false, Ordering::SeqCst);
                push_full_state(&proxy, &state, false);
                match res {
                    Ok(_) => {
                        send_event(&proxy, "toast", json!({ "kind": "ok", "text": format!("GhastClient v{} başarıyla kuruldu!", manifest.client_version) }));
                    }
                    Err(e) if e == "__CANCELLED__" => {
                        send_event(
                            &proxy,
                            "progress",
                            serde_json::to_value(updater::ProgressEvent {
                                stage: "idle".to_string(),
                                percent: 0.0,
                                downloaded_bytes: 0,
                                total_bytes: 0,
                                speed_mbps: 0.0,
                                message: String::new(),
                            })
                            .unwrap_or_default(),
                        );
                        send_event(&proxy, "toast", json!({ "kind": "warn", "text": "İndirme iptal edildi." }));
                    }
                    Err(e) => {
                        send_event(
                            &proxy,
                            "progress",
                            serde_json::to_value(updater::ProgressEvent {
                                stage: "error".to_string(),
                                percent: 0.0,
                                downloaded_bytes: 0,
                                total_bytes: 0,
                                speed_mbps: 0.0,
                                message: e.clone(),
                            })
                            .unwrap_or_default(),
                        );
                        send_event(&proxy, "toast", json!({ "kind": "err", "text": e }));
                    }
                }
            });
        }
        "install_local_zip" => {
            if state.game_running.load(Ordering::Relaxed) {
                send_event(&proxy, "toast", json!({ "kind": "warn", "text": "Kurulum için önce açık GhastClient oyununu kapat." }));
                return;
            }
            if state.busy.swap(true, Ordering::SeqCst) {
                return;
            }
            state.cancel_flag.store(false, Ordering::Relaxed);
            std::thread::spawn(move || {
                let picked = win_utils::pick_client_zip();
                let Some(zip_path) = picked else {
                    state.busy.store(false, Ordering::SeqCst);
                    return;
                };
                push_full_state(&proxy, &state, false);
                let mut manifest = state.manifest.lock().unwrap().clone();
                // Allow installing any official local ZIP offline without remote hash lock blocking local tests
                manifest.online_api = false;
                let cancel = state.cancel_flag.clone();
                let proxy_cb = proxy.clone();
                let res = updater::extract_zip_archive(&zip_path, &manifest, &cancel, move |ev| {
                    send_event(&proxy_cb, "progress", serde_json::to_value(&ev).unwrap_or_default());
                });
                state.busy.store(false, Ordering::SeqCst);
                push_full_state(&proxy, &state, false);
                match res {
                    Ok(_) => {
                        send_event(&proxy, "toast", json!({ "kind": "ok", "text": "Yerel ZIP paketinden GhastClient kuruldu!" }));
                    }
                    Err(e) => {
                        send_event(
                            &proxy,
                            "progress",
                            serde_json::to_value(updater::ProgressEvent {
                                stage: "error".to_string(),
                                percent: 0.0,
                                downloaded_bytes: 0,
                                total_bytes: 0,
                                speed_mbps: 0.0,
                                message: e.clone(),
                            })
                            .unwrap_or_default(),
                        );
                        send_event(&proxy, "toast", json!({ "kind": "err", "text": e }));
                    }
                }
            });
        }
        "launch" => {
            if state.busy.load(Ordering::Relaxed) {
                return;
            }
            if state.game_running.load(Ordering::Relaxed) {
                send_event(&proxy, "toast", json!({ "kind": "warn", "text": "GhastClient zaten çalışıyor." }));
                return;
            }
            let mut cfg = state.config.lock().unwrap().clone();
            if let Some(u) = msg.payload.get("username").and_then(|v| v.as_str()) {
                let clean = u.trim().to_string();
                cfg.username = clean.clone();
                if updater::is_valid_username(&clean) {
                    cfg.recent_usernames.retain(|x| !x.eq_ignore_ascii_case(&clean));
                    cfg.recent_usernames.insert(0, clean);
                    cfg.recent_usernames.truncate(6);
                    let _ = updater::save_config(&cfg);
                    *state.config.lock().unwrap() = cfg.clone();
                }
            }
            let manifest = state.manifest.lock().unwrap().clone();
            let status = updater::detect_install_status(&manifest, false);
            match updater::spawn_game(&cfg, &manifest, &status) {
                Ok(mut child) => {
                    state.game_running.store(true, Ordering::SeqCst);
                    push_full_state(&proxy, &state, false);
                    send_event(
                        &proxy,
                        "toast",
                        json!({ "kind": "ok", "text": format!("GhastClient başlatıldı ({})", cfg.username) }),
                    );
                    let on_launch = cfg.on_launch.clone();
                    if on_launch == "close" {
                        let _ = proxy.send_event(UserEvent::CloseWindow);
                        return;
                    }
                    if on_launch == "minimize" {
                        let _ = proxy.send_event(UserEvent::MinimizeWindow);
                    }
                    std::thread::spawn(move || {
                        let exit_status = child.wait().ok();
                        state.game_running.store(false, Ordering::SeqCst);
                        push_full_state(&proxy, &state, false);
                        if on_launch == "minimize" {
                            let _ = proxy.send_event(UserEvent::RestoreWindow);
                        }
                        if let Some(st) = exit_status
                            && !st.success()
                            && let Some(code) = st.code()
                            && code == 0xDEAD
                        {
                            send_event(
                                &proxy,
                                "toast",
                                json!({ "kind": "err", "text": "GhastClient Anti-Cheat koruması nedeniyle sonlandırıldı (0xDEAD)." }),
                            );
                        }
                    });
                }
                Err(e) => {
                    send_event(&proxy, "toast", json!({ "kind": "err", "text": e }));
                }
            }
        }
        _ => {}
    }
}

fn main() {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("GhastMC Launcher")
        .with_inner_size(LogicalSize::new(1060.0, 640.0))
        .with_min_inner_size(LogicalSize::new(980.0, 600.0))
        .with_decorations(false)
        .with_resizable(false)
        .build(&event_loop)
        .expect("Failed to create launcher window");

    // Center window on primary monitor
    if let Some(monitor) = window.current_monitor() {
        let mon_size = monitor.size();
        let win_size = window.outer_size();
        let x = mon_size.width.saturating_sub(win_size.width) / 2;
        let y = mon_size.height.saturating_sub(win_size.height) / 2;
        window.set_outer_position(tao::dpi::PhysicalPosition::new(x as i32, y as i32));
    }

    win_utils::apply_window_chrome(window.hwnd());

    let state = Arc::new(SharedState {
        config: Mutex::new(updater::load_config()),
        manifest: Mutex::new(updater::RemoteManifest::default()),
        busy: AtomicBool::new(false),
        game_running: AtomicBool::new(false),
        cancel_flag: Arc::new(AtomicBool::new(false)),
    });

    // Embed official Golden-Crown Ghast PNG directly into HTML as a data URI (zero network lag)
    let logo_b64 = encode_base64(LOGO_PNG);
    let html_filled = INDEX_HTML.replace("__GHAST_LOGO_DATA_URI__", &format!("data:image/png;base64,{logo_b64}"));

    let mut web_context = WebContext::new(Some(updater::webview_data_dir()));
    let ipc_proxy = proxy.clone();
    let ipc_state = state.clone();

    let webview = WebViewBuilder::with_web_context(&mut web_context)
        .with_background_color((5, 8, 17, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_html(html_filled)
        .with_ipc_handler(move |req| {
            handle_ipc(req.body().clone(), ipc_proxy.clone(), ipc_state.clone());
        })
        .build(&window)
        .expect("Failed to initialize Edge WebView2");

    // Periodic server ping refresh every 30s while open
    {
        let bg_proxy = proxy.clone();
        let bg_state = state.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(30));
            let addr = bg_state.manifest.lock().unwrap().server_address.clone();
            let ping = mc_ping::ping_minecraft_server(&addr);
            send_event(&bg_proxy, "ping", serde_json::to_value(&ping).unwrap_or_default());
        });
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::EvalJs(js)) => {
                let _ = webview.evaluate_script(&js);
            }
            Event::UserEvent(UserEvent::DragWindow) => {
                let _ = window.drag_window();
            }
            Event::UserEvent(UserEvent::MinimizeWindow) => {
                window.set_minimized(true);
            }
            Event::UserEvent(UserEvent::RestoreWindow) => {
                window.set_minimized(false);
                window.set_focus();
            }
            Event::UserEvent(UserEvent::CloseWindow) => {
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
