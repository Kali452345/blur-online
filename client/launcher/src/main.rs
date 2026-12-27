#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod embedded;
mod engine;
mod game;
mod logger;
mod platform;

use blur_online_core::provision;
use blur_online_core::runtime::extract_runtime;
use blur_online_core::settings::AppPaths;
use std::sync::Arc;

fn main() {
    let mut paths = AppPaths::discover();
    let _ = paths.ensure();
    let logger = Arc::new(logger::Logger::new(&paths.log_dir));
    logger.info(&format!(
        "Blur Online {} starting; server={} network={}",
        env!("CARGO_PKG_VERSION"),
        provision::endpoint(),
        provision::NETWORK_NAME
    ));

    let old_runtime = paths.runtime_dir.clone();
    let location = platform::protected_runtime_dir().map(|dir| paths.runtime_dir = dir);

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--selftest") {
        selftest(&paths, location, &logger);
        return;
    }

    if !platform::is_admin() {
        platform::message_box(
            "Blur Online",
            "Administrator approval is required to create the virtual adapter, load the WinDivert driver and add the Windows firewall rules.",
        );
        return;
    }

    let Some(_guard) = platform::single_instance() else {
        platform::message_box("Blur Online", "Blur Online is already open.");
        return;
    };

    let manifest = embedded::manifest();
    let runtime_dir = paths.runtime_dir.join(&manifest.version);
    if location.is_ok() {
        platform::retire_old_runtime(&old_runtime, &paths.runtime_dir, &manifest.version);
    }
    let runtime_error = match location
        .and_then(|()| extract_runtime(embedded::RUNTIME_ZIP, &manifest, &runtime_dir))
    {
        Ok(_) => {
            logger.info(&format!("runtime {} verified", manifest.version));
            None
        }
        Err(e) => {
            logger.error(&format!("runtime extraction failed: {e}"));
            Some(format!(
                "The bundled networking runtime could not be prepared:\n{e}"
            ))
        }
    };
    if let Some(e) = &runtime_error {
        platform::message_box("Blur Online", e);
    }

    let settings = blur_online_core::settings::Settings::load(&paths.settings_file);
    let mut viewport = egui::ViewportBuilder::default()
        .with_transparent(true)
        .with_inner_size([1000.0, 720.0])
        .with_min_inner_size([860.0, 600.0])
        .with_title("Blur Online");
    if let Some([w, h]) = settings.window_size {
        if w >= 860.0 && h >= 600.0 {
            viewport = viewport.with_inner_size([w, h]);
        }
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let paths_for_app = paths.clone();
    let logger_for_app = logger.clone();
    let result = eframe::run_native(
        "Blur Online",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::App::new(
                cc,
                paths_for_app,
                logger_for_app,
                runtime_dir,
                runtime_error,
            )))
        }),
    );
    if let Err(e) = result {
        logger.error(&format!("UI failed: {e}"));
        platform::message_box(
            "Blur Online",
            &format!("Blur Online could not open its window:\n{e}"),
        );
    }
}

fn selftest(paths: &AppPaths, location: Result<(), String>, logger: &logger::Logger) {
    use std::io::Write;
    let manifest = embedded::manifest();
    let runtime_dir = paths.runtime_dir.join(&manifest.version);
    let mut report = String::new();
    let mut fail = 0;
    let mut check = |name: &str, ok: bool, detail: String| {
        if !ok {
            fail += 1;
        }
        report.push_str(&format!(
            "{} {name}: {detail}\r\n",
            if ok { "PASS" } else { "FAIL" }
        ));
    };
    check(
        "provisioned",
        provision::is_provisioned(),
        format!(
            "endpoint={} network={}",
            provision::endpoint(),
            provision::NETWORK_NAME
        ),
    );
    check(
        "embedded_zip_sha256",
        blur_online_core::runtime::sha256_bytes(embedded::RUNTIME_ZIP) == manifest.zip_sha256,
        format!(
            "version={} files={}",
            manifest.version,
            manifest.files.len()
        ),
    );
    match location.and_then(|()| extract_runtime(embedded::RUNTIME_ZIP, &manifest, &runtime_dir)) {
        Ok(dir) => {
            check("runtime_extract", true, dir.to_string_lossy().to_string());
            for f in &manifest.files {
                let p = dir.join(&f.name);
                let ok = blur_online_core::runtime::sha256_file(&p)
                    .map(|h| h == f.sha256)
                    .unwrap_or(false);
                check("integrity", ok, f.name.clone());
            }
        }
        Err(e) => check("runtime_extract", false, e),
    }
    check(
        "admin",
        platform::is_admin(),
        platform::is_admin().to_string(),
    );
    check(
        "game_detected",
        game::detect().is_some(),
        format!("{:?}", game::detect()),
    );
    check(
        "core_firewall_rules",
        blur_online_core::firewall::install_commands("x", Some("y")).len() == 6,
        "generated".into(),
    );
    let out = paths.data_dir.join("selftest.txt");
    if let Some(parent) = out.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut f) = std::fs::File::create(&out) {
        let _ = f.write_all(report.as_bytes());
    }
    logger.info(&format!(
        "selftest finished, failures={fail}, report={}",
        out.display()
    ));
}
