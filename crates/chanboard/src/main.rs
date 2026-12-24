#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod assets;
mod config;
mod error;
pub(crate) mod events;
pub(crate) mod html;
pub(crate) mod http;
pub(crate) mod images;
mod labels;
#[macro_use]
mod macros;
mod jobs;
mod session;
mod state;
mod theme;
pub(crate) mod types;
mod ui;

/// Actions
pub(crate) mod actions {
  gpui_kit::actions!(
    app,
    [
      Maximize,
      Minimize,
      Quit,
      Close,
      Settings,
      About,
      ToggleJobs,
      ScheduledThreads
    ]
  );
}

use std::path::PathBuf;
use std::process::exit;

use crate::app::{APP_AUTHORS, APP_NAME, APP_VERSION, BIN_NAME, clean, run};

/// Starts the process over with a fixed mmap threshold for glibc's allocator, which reads it only at
/// startup. By default the threshold grows with the pictures decoded, and each decoding thread
/// then keeps their freed memory for itself: hundreds of MiB that never go back to the system.
#[cfg(all(feature = "mmap-threshold", target_os = "linux", target_env = "gnu"))]
fn restart_with_mmap_threshold() {
  use std::os::unix::process::CommandExt;

  const MMAP_THRESHOLD: &str = "MALLOC_MMAP_THRESHOLD_";
  // glibc's own initial threshold, in bytes.
  const MMAP_THRESHOLD_BYTES: &str = "131072";

  // Also set once the process has started over.
  if std::env::var_os(MMAP_THRESHOLD).is_some() {
    return;
  }
  let Ok(exe) = std::env::current_exe() else {
    return;
  };
  // Returns only when it fails. The app works without it.
  let err = std::process::Command::new(exe)
    .args(std::env::args_os().skip(1))
    .env(MMAP_THRESHOLD, MMAP_THRESHOLD_BYTES)
    .exec();
  eprintln!("failed setting the mmap threshold: {err}");
}

fn main() {
  #[cfg(all(feature = "mmap-threshold", target_os = "linux", target_env = "gnu"))]
  restart_with_mmap_threshold();

  // Default dirs for dev environment is target/(BIN_NAME)
  #[cfg(any(debug_assertions, test))]
  let (config_dir, data_dir) = {
    let base_dir = PathBuf::from("target").join(BIN_NAME);
    (base_dir.join("config"), base_dir.join("data"))
  };

  // Default dirs for release environment uses XDG dirs
  #[cfg(all(not(debug_assertions), not(test)))]
  let (config_dir, data_dir) = {
    use etcetera::{AppStrategy, AppStrategyArgs, choose_app_strategy};

    let app_strategy = match choose_app_strategy(AppStrategyArgs {
      top_level_domain: format!("io.azam.{APP_NAME}"),
      author: "azam".to_string(),
      app_name: APP_NAME.to_string(),
    }) {
      Ok(app_strategy) => app_strategy,
      Err(err) => {
        eprintln!("{err}");
        exit(1);
      }
    };
    (app_strategy.config_dir(), app_strategy.data_dir())
  };

  // Parse arguments
  let matches = clap::Command::new(APP_NAME)
    .display_name(APP_NAME)
    .bin_name(BIN_NAME)
    .author(APP_AUTHORS)
    .version(APP_VERSION)
    .arg(clap::arg!(--config <DIR> "Config directory"))
    .arg(clap::arg!(--data <DIR> "Data directory"))
    .arg(clap::arg!(--clean "Clean config and data directory"))
    .get_matches();
  let config_dir = matches
    .get_one::<String>("config")
    .map(PathBuf::from)
    .unwrap_or(config_dir);
  let data_dir = matches
    .get_one::<String>("data")
    .map(PathBuf::from)
    .unwrap_or(data_dir);

  // Cleans dir and exit
  if matches.get_flag("clean") {
    if let Err(err) = clean(&config_dir, &data_dir) {
      eprintln!("{err}");
      exit(1);
    }
    exit(0);
  }

  // Run app
  if let Err(err) = run(&config_dir, &data_dir) {
    eprintln!("{err}");
    exit(1);
  }
  exit(0);
}
