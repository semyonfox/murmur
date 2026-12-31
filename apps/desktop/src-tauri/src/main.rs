// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use clap::Parser;
use murmur_app_lib::CliArgs;

fn main() {
    let cli_args = CliArgs::parse();

    #[cfg(target_os = "linux")]
    if cli_args.status {
        std::process::exit(murmur_app_lib::status::print(
            cli_args.follow,
            cli_args.json,
        ));
    }

    #[cfg(target_os = "linux")]
    if let [installed, data] = cli_args.finish_update.as_slice() {
        std::process::exit(murmur_app_lib::updates::finish(installed, data));
    }

    #[cfg(target_os = "linux")]
    {
        // the DMABUF renderer crashes on the proprietary nvidia driver
        // (https://github.com/tauri-apps/tauri/issues/9394), but WebKitGTK 2.54's
        // fallback only repaints animated regions of a transparent window, which
        // strips the overlay card. so only disable it where it is known to crash,
        // and leave an explicit user setting alone
        if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
            && std::path::Path::new("/sys/module/nvidia").exists()
        {
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
    }

    #[cfg(target_os = "windows")]
    {
        // Avoid overlay/capture layer crashes (#2049). Set before backend
        // initialization, preserving user overrides.
        if std::env::var_os("VK_LOADER_LAYERS_DISABLE").is_none()
            && !murmur_app_lib::env_flag_enabled("MURMUR_KEEP_VULKAN_IMPLICIT_LAYERS")
        {
            std::env::set_var("VK_LOADER_LAYERS_DISABLE", "~implicit~");
        }
    }

    murmur_app_lib::run(cli_args)
}
