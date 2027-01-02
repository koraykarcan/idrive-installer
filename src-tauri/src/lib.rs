pub mod commands;
pub mod core;
pub mod releases;
pub mod units;

use commands::AppState;
use core::http::build_http_client;
use core::logger::Logger;
use releases::ReleaseCache;
use std::path::PathBuf;

fn app_data_root() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("idrive-installer")
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let root = app_data_root();
    let logger = Logger::new(root.join("logs"));
    let cache_dir = root.join("cache");
    let tools_dir = root.join("tools");
    let _ = std::fs::create_dir_all(&cache_dir);
    let _ = std::fs::create_dir_all(&tools_dir);

    units::idrivedeck::find_open_installer(&tools_dir, &logger);

    let logger_for_setup = logger.clone();
    let state = AppState {
        logger,
        pending_update: Default::default(),
        cache_dir,
        tools_dir,
        http_client: build_http_client().expect("failed to initialize HTTP client"),
        release_cache: ReleaseCache::default(),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(state)
        .setup(move |app| {
            logger_for_setup.attach_app(app.handle().clone());
            logger_for_setup.info(
                "app",
                format!(
                    "iDrive Installer v{} started on {}/{}",
                    env!("CARGO_PKG_VERSION"),
                    std::env::consts::OS,
                    std::env::consts::ARCH
                ),
            );
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::get_catalog,
            commands::get_logs,
            commands::clear_logs,
            commands::save_logs_to_file,
            commands::discover_units_cmd,
            commands::list_usb_drives_cmd,
            commands::eject_usb_drive_cmd,
            commands::fetch_releases_cmd,
            commands::download_release_cmd,
            commands::probe_unit_cmd,
            commands::identify_unit_cmd,
            commands::check_nbt_cmd,
            commands::save_unit_logs_cmd,
            commands::make_nbt_ssh_permanent_cmd,
            commands::switch_nbt_online_cmd,
            commands::install_ssh_package_cmd,
            commands::uninstall_ssh_package_cmd,
            commands::reboot_unit_cmd,
            commands::prepare_nbt_usb_cmd,
            commands::write_nbt_off_stick_cmd,
            commands::prepare_cic_usb_cmd,
            commands::read_cic_usb_logs_cmd,
            commands::write_nbt_ssh_usb_cmd,
            commands::launch_bavarian_ssh_cmd,
            commands::launch_xayanix_evo_ssh_cmd,
            commands::open_idrivedeck_cmd,
            commands::idrivedeck_state_cmd,
            commands::check_app_update_cmd,
            commands::install_app_update_cmd,
        ])
        .run(tauri::generate_context!())
        .expect("error while running iDrive Installer");
}
