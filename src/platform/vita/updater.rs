//! PS Vita startup OTA self-patcher (`check_and_apply_vita_update`).
//! Discovers PC LAN server or `ux0:data/rustcraft/updater.txt` URL, updates `mods/` & `soundtracks/`,
//! verifies new `eboot.bin` (`SCE\0` + SHA-256), and hands off swap + reboot to `app0:updater.bin`.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::core::build_info::BUILD_INFO;
use crate::platform::ota::{
    discover_lan_server, extract_assets_zip, http_download_verified, http_get_text, join_ota_url,
    sha256_file, verify_manifest_hmac, OtaConfig, OtaManifest,
};

use super::ffi::*;
use super::updater_ui::VitaUpdaterUi;

const CONFIG_PATH: &str = "ux0:data/rustcraft/updater.txt";
const DATA_ROOT: &str = "ux0:data/rustcraft";
const UPDATE_DIR: &str = "ux0:data/rustcraft/update";
const LAST_SERVER_PATH: &str = "ux0:data/rustcraft/update/last_server.txt";
const ASSETS_HASH_PATH: &str = "ux0:data/rustcraft/update/assets_sha256.txt";
const EBOOT_CACHE_PATH: &str = "ux0:data/rustcraft/update/eboot_hash_cache.txt";
const LAST_ATTEMPT_PATH: &str = "ux0:data/rustcraft/update/last_attempt.txt";
const STAGED_EBOOT_PATH: &str = "ux0:data/rustcraft/update/eboot.bin.new";
const STAGED_ASSETS_PATH: &str = "ux0:data/rustcraft/update/assets.zip";

/// Checks LAN / configured HTTP server for a newer Vita build and applies it before GXM init.
pub fn check_and_apply_vita_update() {
    if is_skip_button_held() {
        crate::vita_log!("OTA skipped: L-Trigger / Circle held during boot.");
        return;
    }

    let cfg = std::fs::read_to_string(CONFIG_PATH)
        .map(|s| OtaConfig::parse(&s))
        .unwrap_or_default();
    if !cfg.enabled {
        crate::vita_log!("OTA disabled in updater.txt.");
        return;
    }
    let Some(ref signing_key) = cfg.signing_key else {
        crate::vita_log!("OTA skipped: signing_key is required in updater.txt.");
        return;
    };

    let mut candidates: Vec<(String, Duration)> = Vec::new();
    if cfg.lan_discovery {
        if let Some(lan_url) =
            discover_lan_server("vita", Duration::from_millis(cfg.lan_timeout_ms))
        {
            crate::vita_log!("OTA LAN server discovered at {}", lan_url);
            push_unique_url(&mut candidates, lan_url, Duration::from_millis(900));
        }
    }
    if let Some(custom_url) = cfg.custom_url {
        push_unique_url(&mut candidates, custom_url, Duration::from_millis(2200));
    }
    if let Ok(saved_url) = std::fs::read_to_string(LAST_SERVER_PATH) {
        let trimmed = saved_url.trim();
        if !trimmed.is_empty() {
            push_unique_url(
                &mut candidates,
                trimmed.to_string(),
                Duration::from_millis(850),
            );
        }
    }

    if candidates.is_empty() {
        return;
    }

    let mut resolved = None;
    for (base_url, timeout) in candidates {
        let manifest_url = join_ota_url(&base_url, "manifest.txt");
        match http_get_text(&manifest_url, timeout) {
            Ok(text) => {
                if !verify_manifest_hmac(&text, signing_key) {
                    crate::vita_log!("OTA rejected unsigned or invalid manifest from {}", manifest_url);
                    continue;
                }
                if let Some(manifest) = OtaManifest::parse(&text) {
                    resolved = Some((base_url, manifest));
                    break;
                }
            }
            Err(err) => {
                crate::vita_log!("OTA manifest fetch {} failed: {}", manifest_url, err);
            }
        }
    }

    let Some((base_url, manifest)) = resolved else {
        return;
    };

    let _ = std::fs::create_dir_all(UPDATE_DIR);
    let _ = std::fs::write(LAST_SERVER_PATH, &base_url);

    let mut ui: Option<VitaUpdaterUi> = None;

    if manifest.vita.has_assets() {
        let installed_assets = std::fs::read_to_string(ASSETS_HASH_PATH)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if installed_assets != manifest.vita.assets_sha256 {
            crate::vita_log!("OTA updating Vita assets bundle...");
            let assets_url = join_ota_url(&base_url, &manifest.vita.assets_url);
            let staged_assets = Path::new(STAGED_ASSETS_PATH);
            let meta = format!(
                "Build {}  |  SHA {}",
                manifest.vita.version,
                &manifest.vita.assets_sha256[..8]
            );
            if download_with_ui(
                &mut ui,
                "Pobieranie zasobow (mods / soundtracks)...",
                &meta,
                &assets_url,
                staged_assets,
                manifest.vita.assets_size,
                &manifest.vita.assets_sha256,
            ) {
                if let Some(ref mut screen) = ui {
                    screen.render(
                        "Rozpakowywanie zasobow na ux0:data/rustcraft...",
                        &meta,
                        Some(1.0),
                        "Weryfikacja SHA-256 zakonczona pomyslnie",
                        "Prosze czekac...",
                    );
                }
                match extract_assets_zip(staged_assets, Path::new(DATA_ROOT)) {
                    Ok(count) => {
                        crate::vita_log!("OTA extracted {} asset files.", count);
                        let _ = std::fs::write(ASSETS_HASH_PATH, &manifest.vita.assets_sha256);
                    }
                    Err(err) => crate::vita_log!("OTA asset extract failed: {}", err),
                }
                let _ = std::fs::remove_file(staged_assets);
            }
        }
    }

    if !manifest.vita.has_binary() {
        return;
    }

    let Some(current_sha) = resolve_running_eboot_sha256() else {
        crate::vita_log!("OTA could not compute SHA-256 of app0:eboot.bin.");
        return;
    };

    if current_sha.eq_ignore_ascii_case(&manifest.vita.sha256) {
        let _ = std::fs::remove_file(LAST_ATTEMPT_PATH);
        crate::vita_log!(
            "OTA eboot.bin already matches server ({})",
            &current_sha[..12]
        );
        return;
    }

    let last_attempt = std::fs::read_to_string(LAST_ATTEMPT_PATH)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if last_attempt == manifest.vita.sha256 {
        crate::vita_log!(
            "OTA skipping SHA {} (previous apply attempt did not replace eboot.bin)",
            &last_attempt[..12]
        );
        return;
    }

    let eboot_url = join_ota_url(&base_url, &manifest.vita.url);
    let staged_eboot = Path::new(STAGED_EBOOT_PATH);
    let meta = format!(
        "Build {}  |  SHA {}",
        manifest.vita.version,
        &manifest.vita.sha256[..8]
    );
    crate::vita_log!("OTA downloading new eboot.bin from {}", eboot_url);

    if !download_with_ui(
        &mut ui,
        "Pobieranie nowego silnika PS Vita (eboot.bin)...",
        &meta,
        &eboot_url,
        staged_eboot,
        manifest.vita.size,
        &manifest.vita.sha256,
    ) {
        return;
    }

    if !verify_fself_header(staged_eboot) {
        crate::vita_log!("OTA rejected staged file: invalid SCE FSELF magic header.");
        let _ = std::fs::remove_file(staged_eboot);
        if let Some(ref mut screen) = ui {
            screen.render_error("Nieprawidlowy naglowek pliku eboot.bin (brak SCE)");
            unsafe {
                sceKernelDelayThread(1_200_000);
            }
        }
        return;
    }

    let _ = std::fs::write(LAST_ATTEMPT_PATH, &manifest.vita.sha256);
    unsafe {
        sceIoSync(b"ux0:\0".as_ptr(), 0);
    }

    if let Some(ref mut screen) = ui {
        screen.render(
            "Instalowanie latki i ponowne uruchamianie gry...",
            &meta,
            Some(1.0),
            "Suma kontrolna SHA-256 zweryfikowana",
            "Nie wylaczaj konsoli PS Vita",
        );
    }
    // DLACZEGO: Free temporary CDRAM framebuffers before handing control to `sceAppMgrLoadExec`.
    drop(ui);

    launch_updater_or_fallback();
}

fn push_unique_url(list: &mut Vec<(String, Duration)>, url: String, timeout: Duration) {
    if !list.iter().any(|(u, _)| u == &url) {
        list.push((url, timeout));
    }
}

fn resolve_running_eboot_sha256() -> Option<String> {
    let eboot_path = Path::new("app0:eboot.bin");
    let len = std::fs::metadata(eboot_path).ok()?.len();
    let cache_prefix = format!("{BUILD_INFO}|{len}|");

    if let Ok(cached) = std::fs::read_to_string(EBOOT_CACHE_PATH) {
        if let Some(hash) = cached.trim().strip_prefix(&cache_prefix) {
            if hash.len() == 64 {
                return Some(hash.to_ascii_lowercase());
            }
        }
    }

    let hash = sha256_file(eboot_path).ok()?;
    let _ = std::fs::create_dir_all(UPDATE_DIR);
    let _ = std::fs::write(EBOOT_CACHE_PATH, format!("{cache_prefix}{hash}"));
    Some(hash)
}

fn verify_fself_header(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && magic == *b"SCE\0"
}

fn is_skip_button_held() -> bool {
    unsafe {
        let mut pad = SceCtrlData::default();
        sceCtrlPeekBufferPositive(0, &mut pad, 1);
        (pad.buttons & (SCE_CTRL_LTRIGGER | SCE_CTRL_CIRCLE)) != 0
    }
}

fn download_with_ui(
    ui: &mut Option<VitaUpdaterUi>,
    stage_title: &str,
    version_meta: &str,
    url: &str,
    dest: &Path,
    expected_size: u64,
    expected_sha: &str,
) -> bool {
    if ui.is_none() {
        *ui = VitaUpdaterUi::new();
    }
    if let Some(ref mut screen) = ui {
        screen.render(
            stage_title,
            version_meta,
            None,
            "Laczenie z serwerem OTA...",
            "[O] lub [L] Pomin aktualizacje",
        );
    }

    let start_time = Instant::now();
    let mut last_draw = Instant::now() - Duration::from_millis(100);
    let mut cancelled_by_user = false;
    let res = http_download_verified(
        url,
        dest,
        expected_size,
        expected_sha,
        Duration::from_secs(3),
        |done, total| {
            if is_skip_button_held() {
                cancelled_by_user = true;
                return false;
            }
            if last_draw.elapsed() >= Duration::from_millis(33) || (total > 0 && done == total) {
                last_draw = Instant::now();
                let elapsed = start_time.elapsed().as_secs_f32().max(0.05);
                let mb_done = done as f32 / (1024.0 * 1024.0);
                let mb_speed = mb_done / elapsed;
                let (frac, stats) = if total > 0 {
                    let f = (done as f32 / total as f32).clamp(0.0, 1.0);
                    let mb_total = total as f32 / (1024.0 * 1024.0);
                    (
                        Some(f),
                        format!("{mb_done:.2} / {mb_total:.2} MB   |   {mb_speed:.1} MB/s"),
                    )
                } else {
                    (None, format!("{mb_done:.2} MB   |   {mb_speed:.1} MB/s"))
                };
                if let Some(ref mut screen) = ui {
                    screen.render(
                        stage_title,
                        version_meta,
                        frac,
                        &stats,
                        "[O] lub [L] Pomin aktualizacje",
                    );
                }
            }
            true
        },
    );

    if let Err(err) = res {
        crate::vita_log!("OTA download failed: {}", err);
        if !cancelled_by_user {
            if let Some(ref mut screen) = ui {
                let short_err: String = err.chars().take(54).collect();
                screen.render_error(&short_err);
                unsafe {
                    sceKernelDelayThread(1_200_000);
                }
            }
        }
        false
    } else {
        true
    }
}

fn launch_updater_or_fallback() {
    if Path::new("app0:updater.bin").exists() {
        crate::vita_log!("OTA launching app0:updater.bin via sceAppMgrLoadExec...");
        let rc = unsafe {
            sceAppMgrLoadExec(
                b"app0:updater.bin\0".as_ptr(),
                core::ptr::null(),
                core::ptr::null(),
            )
        };
        crate::vita_log!("sceAppMgrLoadExec returned 0x{:08X}", rc as u32);
    }

    crate::vita_log!("OTA attempting direct app0: unmount swap fallback...");
    unsafe {
        let _ = sceAppMgrUmount(b"app0:\0".as_ptr());
        let dst_tmp = "ux0:app/RUSTCRAFT/eboot.bin.tmp";
        let dst_final = "ux0:app/RUSTCRAFT/eboot.bin";
        if std::fs::copy(STAGED_EBOOT_PATH, dst_tmp).is_ok() {
            let _ = sceIoRemove(b"ux0:app/RUSTCRAFT/eboot.bin\0".as_ptr());
            if sceIoRename(
                b"ux0:app/RUSTCRAFT/eboot.bin.tmp\0".as_ptr(),
                b"ux0:app/RUSTCRAFT/eboot.bin\0".as_ptr(),
            ) == 0
                || std::fs::rename(dst_tmp, dst_final).is_ok()
            {
                let _ = std::fs::remove_file(STAGED_EBOOT_PATH);
                sceIoSync(b"ux0:\0".as_ptr(), 0);
                let uri_rc =
                    sceAppMgrLaunchAppByUri(0x20000, b"psgm:play?titleid=RUSTCRAFT\0".as_ptr());
                if uri_rc < 0 {
                    let _ =
                        sceAppMgrLaunchAppByName(0x60000, b"RUSTCRAFT\0".as_ptr(), b"\0".as_ptr());
                }
                sceKernelDelayThread(300_000);
                sceKernelExitProcess(0);
            }
        }
    }
}
