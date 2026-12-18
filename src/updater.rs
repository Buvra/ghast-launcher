//! GhastLauncher config, manifest fetcher, streaming HTTPS downloader, ZIP extractor,
//! SHA-256 integrity verifier, and GhastClient.exe process runner.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const LAUNCHER_VERSION: &str = "1.0.0";
pub const MANIFEST_URL: &str = "https://api.ghastmc.com/api/launcher/manifest";
pub const DEFAULT_SERVER: &str = "play.ghastmc.com";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LauncherConfig {
    pub username: String,
    pub recent_usernames: Vec<String>,
    pub render_distance: u32,
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    pub auto_connect: bool,
    pub on_launch: String, // "minimize" | "keep" | "close"
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            username: String::new(),
            recent_usernames: Vec::new(),
            render_distance: 12,
            width: 1280,
            height: 720,
            fullscreen: false,
            auto_connect: true,
            on_launch: "minimize".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Announcement {
    pub tag: String,
    pub title: String,
    pub body: String,
    pub date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteManifest {
    pub online_api: bool,
    pub client_version: String,
    pub mc_version: String,
    pub download_url: String,
    pub exe_sha256: String,
    pub zip_sha256: String,
    pub zip_size_bytes: u64,
    pub launcher_version: String,
    pub launcher_download_url: String,
    pub force_update: bool,
    pub maintenance: bool,
    pub maintenance_message: String,
    pub server_address: String,
    pub website_url: String,
    pub store_url: String,
    pub discord_url: String,
    pub online_client_players: u64,
    pub changelog: Vec<String>,
    pub announcements: Vec<Announcement>,
}

impl Default for RemoteManifest {
    fn default() -> Self {
        Self {
            online_api: false,
            client_version: "3.0.0".to_string(),
            mc_version: "1.21.11 / 26.3".to_string(),
            download_url: "https://api.ghastmc.com/downloads/GhastClient-v3.zip".to_string(),
            exe_sha256: String::new(),
            zip_sha256: String::new(),
            zip_size_bytes: 141_495_985,
            launcher_version: LAUNCHER_VERSION.to_string(),
            launcher_download_url: String::new(),
            force_update: false,
            maintenance: false,
            maintenance_message: String::new(),
            server_address: DEFAULT_SERVER.to_string(),
            website_url: "https://ghastmc.com".to_string(),
            store_url: "https://ghastmc.com/shop".to_string(),
            discord_url: "https://ghastmc.com".to_string(),
            online_client_players: 0,
            changelog: vec![
                "Anti-Injection Kernel DACL & Dinamik .text Koruması aktif".to_string(),
                "3D Kozmetik Stüdyosu (31 Kanat, 21 Pelerin, 14 Pet, 32 Ultra-HD Skin + Özel PNG)"
                    .to_string(),
                "Vulkan Çoklu Çizim (MDI) motoru & TAB GhastMC logosu".to_string(),
            ],
            announcements: vec![
                Announcement {
                    tag: "GÜNCELLEME".to_string(),
                    title: "GhastClient v3.0 Yayında!".to_string(),
                    body: "Vulkan yüksek FPS motoru, 3D kozmetikler ve çekirdek seviyesi hile korumasıyla oyuna hemen katıl."
                        .to_string(),
                    date: "v3.0.0".to_string(),
                },
                Announcement {
                    tag: "SUNUCU".to_string(),
                    title: "play.ghastmc.com — Yeni Nesil Survival".to_string(),
                    body: "Dinamik borsa, gelişmiş çiftçi otomasyonu ve GhastClient doğrulanmış oyuncu avantajları aktif!"
                        .to_string(),
                    date: "Aktif".to_string(),
                },
            ],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct InstalledMeta {
    pub version: String,
    pub exe_sha256: String,
    pub installed_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallStatus {
    pub installed: bool,
    pub portable: bool,
    pub install_dir: String,
    pub exe_path: String,
    pub installed_version: String,
    pub installed_sha256: String,
    pub has_resources: bool,
    pub update_available: bool,
    pub hash_mismatch: bool,
    pub integrity_verified: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProgressEvent {
    pub stage: String, // "idle" | "downloading" | "verifying" | "extracting" | "done" | "error" | "cancelled"
    pub percent: f64,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_mbps: f64,
    pub message: String,
}

pub fn app_data_root() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA")
        && !local.trim().is_empty()
    {
        return PathBuf::from(local).join("GhastClient");
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("GhastClientData")))
        .unwrap_or_else(|| PathBuf::from("GhastClientData"))
}

pub fn webview_data_dir() -> PathBuf {
    let dir = app_data_root().join("launcher-webview");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn managed_client_dir() -> PathBuf {
    app_data_root().join("client")
}

pub fn cache_dir() -> PathBuf {
    app_data_root().join("cache")
}

pub fn config_path() -> PathBuf {
    app_data_root().join("launcher_config.json")
}

pub fn load_config() -> LauncherConfig {
    let path = config_path();
    let mut cfg = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<LauncherConfig>(s.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default();
    cfg.render_distance = cfg.render_distance.clamp(4, 32);
    if cfg.width < 800 || cfg.width > 3840 {
        cfg.width = 1280;
    }
    if cfg.height < 600 || cfg.height > 2160 {
        cfg.height = 720;
    }
    if !matches!(cfg.on_launch.as_str(), "minimize" | "keep" | "close") {
        cfg.on_launch = "minimize".to_string();
    }
    cfg
}

pub fn save_config(cfg: &LauncherConfig) -> io::Result<()> {
    let root = app_data_root();
    fs::create_dir_all(&root)?;
    let json = serde_json::to_string_pretty(cfg).unwrap_or_else(|_| "{}".to_string());
    fs::write(config_path(), json)
}

pub fn is_valid_username(name: &str) -> bool {
    let len = name.len();
    (3..=16).contains(&len)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub fn sha256_file_upper(path: &Path) -> io::Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        let _ = write!(&mut hex, "{b:02X}");
    }
    Ok(hex)
}

fn resolve_active_install_dir() -> (PathBuf, bool) {
    // 1) Check portable installation right beside GhastLauncher.exe
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling_client = dir.join("GhastClient.exe");
        let sibling_res = dir.join("resources");
        if sibling_client.is_file() && sibling_res.is_dir() {
            return (dir.to_path_buf(), true);
        }
    }
    // 2) Standard AppData managed installation
    (managed_client_dir(), false)
}

pub fn detect_install_status(manifest: &RemoteManifest, verify_hash_now: bool) -> InstallStatus {
    let (dir, portable) = resolve_active_install_dir();
    let exe_path = dir.join("GhastClient.exe");
    let has_exe = exe_path.is_file();
    let has_resources = dir.join("resources").is_dir();
    let installed = has_exe && has_resources;

    let meta_path = dir.join("installed.json");
    let mut meta: InstalledMeta = fs::read_to_string(&meta_path)
        .ok()
        .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default();

    if installed && (verify_hash_now || meta.exe_sha256.is_empty()) {
        if let Ok(actual) = sha256_file_upper(&exe_path) {
            meta.exe_sha256 = actual;
            if meta.version.is_empty() {
                meta.version = if portable {
                    manifest.client_version.clone()
                } else {
                    "3.0.0".to_string()
                };
            }
            let _ = fs::write(
                &meta_path,
                serde_json::to_string_pretty(&meta).unwrap_or_default(),
            );
        }
    }

    let expected_sha = manifest.exe_sha256.trim().to_ascii_uppercase();
    let actual_sha = meta.exe_sha256.trim().to_ascii_uppercase();
    let hash_mismatch = installed
        && !expected_sha.is_empty()
        && !actual_sha.is_empty()
        && expected_sha != actual_sha;
    let ver_mismatch = installed
        && manifest.online_api
        && !manifest.client_version.is_empty()
        && !meta.version.is_empty()
        && meta.version != manifest.client_version;
    let update_available = installed && (ver_mismatch || hash_mismatch);
    let integrity_verified = installed && !hash_mismatch && !actual_sha.is_empty();

    InstallStatus {
        installed,
        portable,
        install_dir: dir.to_string_lossy().to_string(),
        exe_path: exe_path.to_string_lossy().to_string(),
        installed_version: if installed {
            if meta.version.is_empty() {
                "3.0.0".to_string()
            } else {
                meta.version
            }
        } else {
            String::new()
        },
        installed_sha256: actual_sha,
        has_resources,
        update_available,
        hash_mismatch,
        integrity_verified,
    }
}

pub fn fetch_manifest() -> RemoteManifest {
    let mut fallback = RemoteManifest::default();
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(4))
        .timeout_read(Duration::from_secs(5))
        .user_agent(&format!("GhastMC-Launcher/{LAUNCHER_VERSION}"))
        .build();

    let Ok(resp) = agent
        .get(MANIFEST_URL)
        .set("X-Ghast-Client", &format!("GhastMC-Launcher/{LAUNCHER_VERSION}"))
        .call()
    else {
        return fallback;
    };
    let Ok(val) = resp.into_json::<serde_json::Value>() else {
        return fallback;
    };
    if !val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        return fallback;
    }

    fallback.online_api = true;
    if let Some(s) = val.get("client_version").and_then(|v| v.as_str())
        && !s.trim().is_empty()
    {
        fallback.client_version = s.trim().to_string();
    }
    if let Some(s) = val.get("mc_version").and_then(|v| v.as_str())
        && !s.trim().is_empty()
    {
        fallback.mc_version = s.trim().to_string();
    }
    if let Some(s) = val.get("download_url").and_then(|v| v.as_str())
        && s.trim().starts_with("https://")
    {
        fallback.download_url = s.trim().to_string();
    }
    if let Some(s) = val.get("exe_sha256").and_then(|v| v.as_str()) {
        let h = s.trim().to_ascii_uppercase();
        if h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
            fallback.exe_sha256 = h;
        }
    }
    if let Some(s) = val.get("zip_sha256").and_then(|v| v.as_str()) {
        let h = s.trim().to_ascii_uppercase();
        if h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
            fallback.zip_sha256 = h;
        }
    }
    if let Some(n) = val.get("zip_size_bytes").and_then(|v| v.as_u64())
        && n > 0
    {
        fallback.zip_size_bytes = n;
    }
    if let Some(s) = val.get("launcher_version").and_then(|v| v.as_str())
        && !s.trim().is_empty()
    {
        fallback.launcher_version = s.trim().to_string();
    }
    if let Some(s) = val.get("launcher_download_url").and_then(|v| v.as_str())
        && s.trim().starts_with("https://")
    {
        fallback.launcher_download_url = s.trim().to_string();
    }
    if let Some(b) = val.get("force_update").and_then(|v| v.as_bool()) {
        fallback.force_update = b;
    }
    if let Some(b) = val.get("maintenance").and_then(|v| v.as_bool()) {
        fallback.maintenance = b;
    }
    if let Some(s) = val.get("maintenance_message").and_then(|v| v.as_str()) {
        fallback.maintenance_message = s.trim().to_string();
    }
    if let Some(s) = val.get("server_address").and_then(|v| v.as_str())
        && !s.trim().is_empty()
    {
        fallback.server_address = s.trim().to_string();
    }
    if let Some(s) = val.get("website_url").and_then(|v| v.as_str())
        && s.trim().starts_with("https://")
    {
        fallback.website_url = s.trim().to_string();
    }
    if let Some(s) = val.get("store_url").and_then(|v| v.as_str())
        && s.trim().starts_with("https://")
    {
        fallback.store_url = s.trim().to_string();
    }
    if let Some(s) = val.get("discord_url").and_then(|v| v.as_str())
        && s.trim().starts_with("https://")
    {
        fallback.discord_url = s.trim().to_string();
    }
    if let Some(n) = val.get("online_client_players").and_then(|v| v.as_u64()) {
        fallback.online_client_players = n;
    }
    if let Some(arr) = val.get("changelog").and_then(|v| v.as_array()) {
        let items: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect();
        if !items.is_empty() {
            fallback.changelog = items;
        }
    }
    if let Some(arr) = val.get("announcements").and_then(|v| v.as_array()) {
        let items: Vec<Announcement> = arr
            .iter()
            .filter_map(|v| serde_json::from_value::<Announcement>(v.clone()).ok())
            .collect();
        if !items.is_empty() {
            fallback.announcements = items;
        }
    }
    fallback
}

/// Downloads the official client ZIP over HTTPS, verifies SHA-256, and extracts cleanly.
pub fn download_and_install(
    manifest: &RemoteManifest,
    cancel: &Arc<AtomicBool>,
    mut on_progress: impl FnMut(ProgressEvent),
) -> Result<InstallStatus, String> {
    let url = manifest.download_url.trim();
    if !url.starts_with("https://") {
        return Err("Güvenlik: İndirme bağlantısı HTTPS olmak zorundadır.".to_string());
    }

    let cdir = cache_dir();
    fs::create_dir_all(&cdir).map_err(|e| format!("Önbellek klasörü oluşturulamadı: {e}"))?;
    let zip_part = cdir.join("GhastClient-download.zip.part");
    let zip_final = cdir.join("GhastClient-download.zip");

    on_progress(ProgressEvent {
        stage: "downloading".to_string(),
        percent: 0.0,
        downloaded_bytes: 0,
        total_bytes: manifest.zip_size_bytes,
        speed_mbps: 0.0,
        message: "İndirme sunucusuna bağlanılıyor...".to_string(),
    });

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(12))
        .timeout_read(Duration::from_secs(45))
        .user_agent(&format!("GhastMC-Launcher/{LAUNCHER_VERSION}"))
        .build();

    let resp = agent
        .get(url)
        .set("X-Ghast-Client", &format!("GhastMC-Launcher/{LAUNCHER_VERSION}"))
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => {
                "Sunucuda kurulum paketi henüz yüklü değil (404). Admin panelinden ZIP bağlantısını ayarlayabilir veya 'Yerel ZIP'ten Kur' ile kurabilirsin.".to_string()
            }
            other => format!("İndirme sunucusuna ulaşılamadı: {other}"),
        })?;

    let header_len = resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let total_bytes = if header_len > 0 {
        header_len
    } else {
        manifest.zip_size_bytes
    };

    let mut reader = resp.into_reader();
    let mut out = File::create(&zip_part)
        .map_err(|e| format!("İndirme dosyası oluşturulamadı: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    let started = Instant::now();
    let mut last_emit = Instant::now();

    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = fs::remove_file(&zip_part);
            return Err("__CANCELLED__".to_string());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("İndirme sırasında bağlantı kesildi: {e}"))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])
            .map_err(|e| format!("Diske yazma hatası: {e}"))?;
        hasher.update(&buf[..n]);
        downloaded += n as u64;

        if last_emit.elapsed() >= Duration::from_millis(120) {
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            let mbps = (downloaded as f64 / (1024.0 * 1024.0)) / elapsed;
            let pct = if total_bytes > 0 {
                ((downloaded as f64 / total_bytes as f64) * 75.0).min(75.0)
            } else {
                35.0
            };
            on_progress(ProgressEvent {
                stage: "downloading".to_string(),
                percent: pct,
                downloaded_bytes: downloaded,
                total_bytes,
                speed_mbps: mbps,
                message: format!(
                    "GhastClient v{} indiriliyor... ({:.1} MB / {:.1} MB)",
                    manifest.client_version,
                    downloaded as f64 / (1024.0 * 1024.0),
                    total_bytes.max(downloaded) as f64 / (1024.0 * 1024.0)
                ),
            });
            last_emit = Instant::now();
        }
    }
    out.flush().map_err(|e| format!("Disk flush hatası: {e}"))?;
    drop(out);

    let expected_zip_sha = manifest.zip_sha256.trim().to_ascii_uppercase();
    if !expected_zip_sha.is_empty() {
        let mut actual_zip_hex = String::with_capacity(64);
        for b in hasher.finalize() {
            let _ = write!(&mut actual_zip_hex, "{b:02X}");
        }
        if actual_zip_hex != expected_zip_sha {
            let _ = fs::remove_file(&zip_part);
            return Err("İndirilen ZIP paketi SHA-256 doğrulamasından geçemedi!".to_string());
        }
    }

    let _ = fs::remove_file(&zip_final);
    fs::rename(&zip_part, &zip_final)
        .map_err(|e| format!("İndirilen paket taşınamadı: {e}"))?;

    let status = extract_zip_archive(&zip_final, manifest, cancel, &mut on_progress)?;
    let _ = fs::remove_file(&zip_final);
    Ok(status)
}

/// Installs or updates GhastClient cleanly from a local `GhastClient-v3.zip` archive.
pub fn extract_zip_archive(
    zip_path: &Path,
    manifest: &RemoteManifest,
    cancel: &Arc<AtomicBool>,
    mut on_progress: impl FnMut(ProgressEvent),
) -> Result<InstallStatus, String> {
    let file = File::open(zip_path).map_err(|e| format!("ZIP dosyası açılamadı: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("Geçersiz veya bozuk ZIP arşivi: {e}"))?;

    let target_dir = managed_client_dir();
    fs::create_dir_all(&target_dir).map_err(|e| format!("Kurulum klasörü açılamadı: {e}"))?;

    // Check if the ZIP contains GhastClient.exe (either at root or 1 folder deep)
    let mut strip_prefix: Option<String> = None;
    let mut found_exe = false;
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i)
            && let Some(enclosed) = entry.enclosed_name()
        {
            let comps: Vec<_> = enclosed.components().collect();
            if comps.len() == 1
                && enclosed
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("GhastClient.exe"))
            {
                found_exe = true;
                strip_prefix = None;
                break;
            } else if comps.len() == 2
                && enclosed
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("GhastClient.exe"))
            {
                found_exe = true;
                strip_prefix = Some(comps[0].as_os_str().to_string_lossy().to_string());
            }
        }
    }
    if !found_exe {
        return Err("Seçilen ZIP paketi geçerli bir GhastClient.exe içermiyor!".to_string());
    }

    let total_entries = archive.len().max(1);
    let mut last_emit = Instant::now();
    let mut copy_buf = vec![0u8; 128 * 1024];

    on_progress(ProgressEvent {
        stage: "extracting".to_string(),
        percent: 76.0,
        downloaded_bytes: 0,
        total_bytes: total_entries as u64,
        speed_mbps: 0.0,
        message: "Oyun dosyaları çıkartılıyor...".to_string(),
    });

    for i in 0..total_entries {
        if cancel.load(Ordering::Relaxed) {
            return Err("__CANCELLED__".to_string());
        }
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("ZIP okuma hatası: {e}"))?;
        let Some(enclosed) = entry.enclosed_name() else {
            continue; // Skip unsafe traversal entries
        };
        let rel = if let Some(ref pref) = strip_prefix {
            match enclosed.strip_prefix(pref) {
                Ok(r) if !r.as_os_str().is_empty() => r.to_path_buf(),
                _ => continue,
            }
        } else {
            enclosed
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let dest = target_dir.join(&rel);
        if entry.is_dir() {
            let _ = fs::create_dir_all(&dest);
            continue;
        }
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }

        // Write GhastClient.exe atomically via .new so half-written executables never occur
        let is_exe = rel
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("GhastClient.exe"));
        let write_target = if is_exe {
            target_dir.join("GhastClient.exe.new")
        } else {
            dest.clone()
        };

        let mut out = File::create(&write_target).map_err(|e| {
            format!(
                "Dosya yazılamadı ({}): {e}. Oyun açıksa kapatıp tekrar dene.",
                rel.display()
            )
        })?;
        loop {
            let n = entry
                .read(&mut copy_buf)
                .map_err(|e| format!("ZIP çıkarma hatası: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&copy_buf[..n])
                .map_err(|e| format!("Diske yazma hatası: {e}"))?;
        }
        drop(out);

        if is_exe {
            let _ = fs::remove_file(&dest);
            fs::rename(&write_target, &dest).map_err(|e| {
                format!("GhastClient.exe güncellenemedi (oyun açık olabilir): {e}")
            })?;
        }

        if last_emit.elapsed() >= Duration::from_millis(120) || i + 1 == total_entries {
            let frac = (i + 1) as f64 / total_entries as f64;
            on_progress(ProgressEvent {
                stage: "extracting".to_string(),
                percent: 76.0 + frac * 20.0,
                downloaded_bytes: (i + 1) as u64,
                total_bytes: total_entries as u64,
                speed_mbps: 0.0,
                message: format!("Dosyalar çıkartılıyor... ({} / {})", i + 1, total_entries),
            });
            last_emit = Instant::now();
        }
    }

    on_progress(ProgressEvent {
        stage: "verifying".to_string(),
        percent: 97.0,
        downloaded_bytes: 0,
        total_bytes: 0,
        speed_mbps: 0.0,
        message: "GhastClient.exe SHA-256 bütünlüğü doğrulanıyor...".to_string(),
    });

    let exe_path = target_dir.join("GhastClient.exe");
    let actual_sha = sha256_file_upper(&exe_path)
        .map_err(|e| format!("GhastClient.exe doğrulanamadı: {e}"))?;

    let expected_exe_sha = manifest.exe_sha256.trim().to_ascii_uppercase();
    if manifest.online_api && !expected_exe_sha.is_empty() && actual_sha != expected_exe_sha {
        // Still keep files if user installed a custom local ZIP offline; reject only if remote manifest mismatches
        return Err(format!(
            "SHA-256 uyuşmazlığı! Beklenen: {}…, Bulunan: {}…",
            &expected_exe_sha[..12],
            &actual_sha[..12]
        ));
    }

    let meta = InstalledMeta {
        version: manifest.client_version.clone(),
        exe_sha256: actual_sha,
        installed_at: format!("{:?}", std::time::SystemTime::now()),
    };
    let _ = fs::write(
        target_dir.join("installed.json"),
        serde_json::to_string_pretty(&meta).unwrap_or_default(),
    );

    let status = detect_install_status(manifest, false);
    on_progress(ProgressEvent {
        stage: "done".to_string(),
        percent: 100.0,
        downloaded_bytes: 0,
        total_bytes: 0,
        speed_mbps: 0.0,
        message: format!("GhastClient v{} kuruldu ve doğrulandı!", manifest.client_version),
    });
    Ok(status)
}

pub fn spawn_game(cfg: &LauncherConfig, manifest: &RemoteManifest, status: &InstallStatus) -> Result<Child, String> {
    if !status.installed {
        return Err("GhastClient henüz kurulu değil. Önce 'İndir ve Kur' butonuna tıkla.".to_string());
    }
    if manifest.maintenance {
        let msg = if manifest.maintenance_message.is_empty() {
            "Sunucu şu an bakımda. Lütfen kısa süre sonra tekrar dene.".to_string()
        } else {
            manifest.maintenance_message.clone()
        };
        return Err(msg);
    }
    if manifest.force_update && status.update_available {
        return Err(format!(
            "Zorunlu güncelleme mevcut (v{}). Oyuna girmeden önce güncellemelisin.",
            manifest.client_version
        ));
    }
    let username = cfg.username.trim();
    if !is_valid_username(username) {
        return Err("Geçerli bir kullanıcı adı gir (3-16 karakter, harf/rakam/_).".to_string());
    }

    let install_dir = PathBuf::from(&status.install_dir);
    let exe_path = PathBuf::from(&status.exe_path);
    if !exe_path.is_file() {
        return Err("GhastClient.exe bulunamadı. Lütfen dosyaları onar.".to_string());
    }

    let mut cmd = Command::new(&exe_path);
    cmd.current_dir(&install_dir);
    let res_dir = install_dir.join("resources");
    if res_dir.is_dir() {
        cmd.arg("--resources").arg(&res_dir);
    }
    cmd.arg("--username").arg(username);
    cmd.arg("--render-distance").arg(cfg.render_distance.clamp(4, 32).to_string());
    cmd.arg("--width").arg(cfg.width.clamp(800, 3840).to_string());
    cmd.arg("--height").arg(cfg.height.clamp(600, 2160).to_string());
    if cfg.fullscreen {
        cmd.arg("--fullscreen");
    }
    if cfg.auto_connect {
        let server = if manifest.server_address.trim().is_empty() {
            DEFAULT_SERVER
        } else {
            manifest.server_address.trim()
        };
        cmd.arg("--server").arg(server);
    }

    cmd.spawn()
        .map_err(|e| format!("GhastClient.exe başlatılamadı: {e}"))
}
