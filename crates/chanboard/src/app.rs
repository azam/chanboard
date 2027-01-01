use std::fmt::Display;
use std::fs::remove_file;
use std::io::ErrorKind;
use std::path::Path;

use gpui_kit::accesskit::Uuid;
use gpui_kit::component::{Theme, ThemeMode, TitleBar};
use gpui_kit::{
  App, AppContext, Global, KeyBinding, SharedString, Subscription, TaskExt, WindowBounds,
  WindowDecorations, application, open_window, px, size,
};

use crate::actions;
use crate::assets::AppAssets;
use crate::error::Error;
use crate::http::AppFetcher;
use crate::session::Session;
use crate::ui::main::Main;

// Application constants
pub(crate) const APP_ID: &str = env!("APP_NAMESPACE"); // set at build.rs
pub(crate) const APP_NAME: &str = env!("CARGO_PKG_NAME");
pub(crate) const BIN_NAME: &str = env!("CARGO_BIN_NAME");
pub(crate) const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const APP_HOMEPAGE: &str = env!("CARGO_PKG_HOMEPAGE");
pub(crate) const APP_AUTHORS: &str = env!("CARGO_PKG_AUTHORS");
pub(crate) const CONFIG_FILE: &str = "config.toml";
pub(crate) const STATE_FILE: &str = "state.toml";
pub(crate) const BOARDS_FILE: &str = "boards.db";

// Useful variables
pub(crate) const EMPTY: SharedString = SharedString::new_static("");
pub(crate) const EMPTY_STRING: String = String::new();
pub(crate) const ZERO_STR: &'static str = "0";

pub(crate) struct Globals {
  _on_app_closed: Subscription,
}

impl Global for Globals {}

pub(crate) fn clean(config_dir: &Path, data_dir: &Path) -> Result<(), Error> {
  for path in [
    config_dir.join(CONFIG_FILE),
    config_dir.join(STATE_FILE),
    data_dir.join(BOARDS_FILE),
    data_dir.join(format!("{BOARDS_FILE}-wal")),
    data_dir.join(format!("{BOARDS_FILE}-shm")),
  ] {
    match remove_file(path) {
      Err(err) if err.kind() != ErrorKind::NotFound => return Err(err.into()),
      _ => {}
    }
  }
  Ok(())
}

pub(crate) fn run(config_dir: &Path, data_dir: &Path) -> Result<(), Error> {
  let config_dir = config_dir.to_path_buf();
  let data_dir = data_dir.to_path_buf();

  // TODO: Remove this on v0.1.0
  let prev_image_cache_dir = data_dir.join("pictures");
  let curr_image_cache_dir = crate::images::image_cache_dir(&data_dir);
  if prev_image_cache_dir.is_dir()
    && crate::utils::move_dir_entries(&prev_image_cache_dir, &curr_image_cache_dir).is_ok()
  {
    std::fs::remove_dir_all(prev_image_cache_dir)?;
  }

  application().with_assets(AppAssets).run(move |app| {
    run_inner(&config_dir, &data_dir, app);
  });
  Ok(())
}

fn run_inner(config_dir: &Path, data_dir: &Path, app: &mut App) {
  let is_new_state = !config_dir.join(STATE_FILE).is_file();

  app.set_app_identity(APP_ID, APP_NAME);
  app.set_http_client(AppFetcher::installed());

  let session = app.new(|cx| match Session::try_new(config_dir, data_dir, cx) {
    Ok(session) => session,
    Err(err) => fatal_error(err, cx),
  });
  let jobs = crate::jobs::Jobs::new(&session, app);
  if session.read(app).jobs.set(jobs).is_err() {
    fatal_error("jobs are already set", app);
  }

  // TODO: resolve an unset color scheme from OS prefs
  let mode = ThemeMode::from(session.read(app).config().resolve_color_scheme());

  gpui_kit::init(app);
  Theme::change(mode, None, app);
  // Theme::update(app, |theme| {
  //   theme.accent_foreground = hex_rgb!(0x87de87).into();
  //   theme.accent = hex_rgb!(0x7c5d99).into();
  // });
  // menu::set_menus(session.clone(), app);
  // let window_size = session.read(app).state.read(app).main_size();
  // let opts = WindowOptions {
  //   app_id: Some(APP_NAME.into()),
  //   window_decorations: Some(WindowDecorations::Client),
  //   window_bounds: Some(WindowBounds::Windowed(Bounds {
  //     origin: point(px(80.), px(60.)),
  //     size: window_size,
  //   })),
  //   window_min_size: Some(size(px(400.), px(400.))),
  //   titlebar: Some(TitlebarOptions {
  //     title: Some(APP_NAME.into()),
  //     ..Default::default()
  //   }),
  //   ..Default::default()
  // };

  let mut opts = TitleBar::window_options();
  opts.window_decorations = Some(WindowDecorations::Client);
  opts.app_id = Some(APP_ID.to_string());
  opts.window_min_size = Some(size(px(Main::MIN_WIDTH), px(Main::MIN_HEIGHT)));
  opts.display_id = if is_new_state {
    // Use the first display, instead of active/primary which is None on Wayland
    app.displays().first().map(|display| display.id())
  } else {
    // Match using uuid, since display id u64 may change
    if let Some(state_uuid) = session
      .read(app)
      .state()
      .main_display_uuid
      .as_deref()
      .map(Uuid::parse_str)
      .and_then(Result::ok)
    {
      app
        .displays()
        .iter()
        .find(|display| {
          display
            .uuid()
            .ok()
            .filter(|uuid| uuid == &state_uuid)
            .is_some()
        })
        .map(|display| display.id())
    } else {
      None
    }
  };
  opts.window_bounds = if is_new_state {
    if let Some(display) = app.displays().first() {
      // Scale down from display size
      let ratio = 0.5;
      let bounds_size = size(
        (display.visible_bounds().size.width * ratio).max(px(Main::MIN_WIDTH)),
        (display.visible_bounds().size.height * ratio).max(px(Main::MIN_HEIGHT)),
      );
      Some(WindowBounds::centered(Some(display.id()), bounds_size, app))
    } else {
      // Default state values
      Some(session.read(app).state().main_window_bounds())
    }
  } else {
    // Read from saved state
    Some(session.read(app).state().main_window_bounds())
  };

  let session_clone = session.clone();
  let main_task = open_window(opts, app, move |window, app| {
    app.new(|cx| Main::new(session_clone.clone(), window, cx))
  });

  // Keep window handle in session
  let session_clone = session.clone();
  app
    .spawn(async move |app| {
      let (main_handle, _) = main_task.await?;
      session_clone.update(app, |session, cx| {
        if session.main_handle.set(main_handle).is_err() {
          fatal_error("main handle is already set", cx);
        }
      });
      anyhow::Ok(())
    })
    .detach_and_log_err(app);

  // On main window closed
  let session_clone = session.clone();
  let _on_app_closed = app.on_window_closed(move |app, window_id| {
    let Some(main_handle) = session_clone.read(app).main_handle.get() else {
      return;
    };
    if main_handle.window_id() == window_id && app.windows().is_empty() {
      app.quit();
    }
  });
  app.set_global(Globals { _on_app_closed });

  // Key bindings
  app.bind_keys([
    #[cfg(target_os = "windows")]
    KeyBinding::new("alt-f4", actions::Quit, None),
    #[cfg(target_os = "macos")]
    KeyBinding::new("cmd-q", actions::Quit, None),
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    KeyBinding::new("ctrl-q", actions::Quit, None),
    KeyBinding::new("escape", actions::Close, None),
  ]);

  app.on_action(|_: &actions::Quit, app| {
    // TODO: gpui-fast-linux panics on Wayland here (re-entrant borrow in `drop_window`).
    app.quit();
  });
  app.activate(true);
}

fn fatal_error(err: impl Display, app: &mut App) -> ! {
  eprintln!("fatal error: {err:#}");
  app.quit();
  std::process::exit(1);
}
