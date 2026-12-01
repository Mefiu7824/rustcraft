//! PS Vita startup OTA self-patcher (`check_and_apply_vita_update`).
//! Discovers PC LAN server or `ux0:data/rustcraft/updater.txt` URL, updates `mods/` & `soundtracks/`,
//! verifies new `eboot.bin` (`SCE\0` + SHA-256), and hands off swap + reboot to `app0:updater.bin`.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::core::build_info::BUILD_INFO;
use crate::features::rendering::font::{draw_text, measure_text};
use crate::platform::ota::{
    discover_lan_server, extract_assets_zip, http_download_verified, http_get_text, join_ota_url,
    sha256_file, OtaConfig, OtaManifest,
};

use super::display::VitaDisplay;
use super::ffi::*;

const CONFIG_PATH: &str = "ux0:data/rustcraft/updater.txt";
const DATA_ROOT: &str = "ux0:data/rustcraft";
const UPDATE_DIR: &str = "ux0:data/rustcraft/update";
const LAST_SERVER_PATH: &str = "ux0:data/rustcraft/update/last_server.txt";
const ASSETS_HASH_PATH: &str = "ux0:data/rustcraft/update/assets_sha256.txt";
const EBOOT_CACHE_PATH: &str = "ux0:data/rustcraft/update/eboot_hash_cache.txt";
const LAST_ATTEMPT_PATH: &str = "ux0:data/rustcraft/update/last_attempt.txt";
const STAGED_EBOOT_PATH: &str = "ux0:data/rustcraft/update/eboot.bin.new";
const STAGED_ASSETS_PATH: &str = "ux0:data/rustcraft/update/assets.zip";

const UI_W: usize = 960;
const UI_H: usize = 540;

/// Checks LAN / configured HTTP server for a newer Vita build and applies it before GXM init.
pub fn check_and_apply_vita_update() {
    if is_skip_button_held() {
        crate::vita_log!("OTA skipped: L-Trigger held during boot.");
        return;
    }

    let cfg = std::fs::read_to_string(CONFIG_PATH)
        .map(|s| OtaConfig::parse(&s))
        .unwrap_or_default();
    if !cfg.enabled {
        crate::vita_log!("OTA disabled in updater.txt.");
        return;
    }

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
            if download_with_ui(
                &mut ui,
                "Updating Assets (mods & soundtracks)",
                &manifest.vita.version,
                &assets_url,
                staged_assets,
                manifest.vita.assets_size,
                &manifest.vita.assets_sha256,
            ) {
                if let Some(ref mut screen) = ui {
                    screen.render("Extracting mods & soundtracks...", &manifest.vita.version, 1.0, "");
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
        crate::vita_log!("OTA eboot.bin already matches server ({})", &current_sha[..12]);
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
    crate::vita_log!("OTA downloading new eboot.bin from {}", eboot_url);

    if !download_with_ui(
        &mut ui,
        "Downloading PS Vita Patch (eboot.bin)",
        &manifest.vita.version,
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
        return;
    }

    let _ = std::fs::write(LAST_ATTEMPT_PATH, &manifest.vita.sha256);
    unsafe {
        sceIoSync(b"ux0:\0".as_ptr(), 0);
    }

    if let Some(ref mut screen) = ui {
        screen.render(
            "Applying update & restarting...",
            &manifest.vita.version,
            1.0,
            "Please wait",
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
    version: &str,
    url: &str,
    dest: &Path,
    expected_size: u64,
    expected_sha: &str,
) -> bool {
    if ui.is_none() {
        *ui = VitaUpdaterUi::new();
    }
    let mut last_draw = Instant::now() - Duration::from_millis(100);
    let res = http_download_verified(
        url,
        dest,
        expected_size,
        expected_sha,
        Duration::from_secs(3),
        |done, total| {
            if is_skip_button_held() {
                return false;
            }
            if last_draw.elapsed() >= Duration::from_millis(33) || (total > 0 && done == total) {
                last_draw = Instant::now();
                let frac = if total > 0 {
                    (done as f32 / total as f32).clamp(0.0, 1.0)
                } else {
                    0.5
                };
                let detail = format!(
                    "{:.1} / {:.1} MB ({:.0}%)   [O] Skip",
                    done as f32 / (1024.0 * 1024.0),
                    total as f32 / (1024.0 * 1024.0),
                    frac * 100.0
                );
                if let Some(ref mut screen) = ui {
                    screen.render(stage_title, version, frac, &detail);
                }
            }
            true
        },
    );

    if let Err(err) = res {
        crate::vita_log!("OTA download failed: {}", err);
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

    // Fallback when `app0:updater.bin` was not bundled in the original base VPK:
    // unmount `app0:` to release the read-only lock on `ux0:app/RUSTCRAFT/` and swap directly.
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

struct VitaUpdaterUi {
    display: VitaDisplay,
    pixels: Vec<u32>,
}

impl VitaUpdaterUi {
    fn new() -> Option<Self> {
        let display = VitaDisplay::new().ok()?;
        Some(Self {
            display,
            pixels: vec![0x0012_161F; UI_W * UI_H],
        })
    }

    fn render(&mut self, status: &str, version: &str, progress: f32, detail: &str) {
        self.pixels.fill(0x0012_161F);
        fill_rect(&mut self.pixels, 180, 170, 600, 200, 0x001D_2432);
        fill_rect(&mut self.pixels, 180, 170, 600, 4, 0x004A_D974);

        draw_centered(&mut self.pixels, "RUSTCRAFT AUTO-UPDATER", 200, 3, 0x00FF_FFFF);
        if !version.is_empty() {
            draw_centered(&mut self.pixels, version, 236, 2, 0x0090_A4AE);
        }
        draw_centered(&mut self.pixels, status, 268, 2, 0x00E0_E6ED);

        let bar_x = 230;
        let bar_y = 304;
        let bar_w = 500;
        let bar_h = 22;
        fill_rect(&mut self.pixels, bar_x, bar_y, bar_w, bar_h, 0x000D_1117);
        let fill_w = ((bar_w as f32) * progress.clamp(0.0, 1.0)).round() as usize;
        if fill_w > 0 {
            fill_rect(&mut self.pixels, bar_x, bar_y, fill_w, bar_h, 0x004A_D974);
        }

        if !detail.is_empty() {
            draw_centered(&mut self.pixels, detail, 338, 2, 0x00B0_BEC5);
        }

        self.display.present(&self.pixels, UI_W, UI_H);
    }
}

fn fill_rect(buf: &mut [u32], x: usize, y: usize, w: usize, h: usize, color: u32) {
    let x_end = (x + w).min(UI_W);
    let y_end = (y + h).min(UI_H);
    for row in y.min(UI_H)..y_end {
        let start = row * UI_W + x.min(UI_W);
        let end = row * UI_W + x_end;
        buf[start..end].fill(color);
    }
}

fn draw_centered(buf: &mut [u32], text: &str, y: i32, scale: i32, color: u32) {
    let w = measure_text(text, scale, 1);
    let x = ((UI_W as i32) - w) / 2;
    draw_text(text, x, y, scale, 1, |px, py| {
        if px >= 0 && (px as usize) < UI_W && py >= 0 && (py as usize) < UI_H {
            buf[(py as usize) * UI_W + (px as usize)] = color;
        }
    });
}
