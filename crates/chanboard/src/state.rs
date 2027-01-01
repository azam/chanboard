use std::fmt::Display;
use std::str::FromStr;

use gpui_kit::{Bounds, Pixels, Point, Size, WindowBounds, point, px, size};
use kanichan::{BoardId, SortDirection, ThreadId};
use ordermap::OrderMap;
use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::ui::main::Main;
use crate::ui::threads::{ThreadsColumns, ThreadsFilter};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct State {
  #[serde(default = "State::default_window_type")]
  pub(crate) window_type: WindowType,
  #[serde(default)]
  pub(crate) main_display_uuid: Option<String>,
  #[serde(default = "State::default_main_size")]
  pub(crate) main_size: Size<Pixels>,
  #[serde(default = "State::default_main_origin")]
  pub(crate) main_origin: Point<Pixels>,
  #[serde(default = "State::default_main_boards_size")]
  pub(crate) main_boards_size: Pixels,
  #[serde(default = "State::default_main_threads_size")]
  pub(crate) main_threads_size: Pixels,
  #[serde(default = "State::default_boards_starred_size")]
  pub(crate) boards_starred_size: Pixels,
  #[serde(default = "State::default_boards_scheduled_size")]
  pub(crate) boards_scheduled_size: Pixels,
  #[serde(default = "State::default_threads_columns")]
  pub(crate) threads_columns: OrderMap<ThreadsColumns, f32>,
  #[serde(default = "State::default_threads_sort_by")]
  pub(crate) threads_sort_by: ThreadsColumns,
  #[serde(default = "State::default_threads_sort_direction")]
  pub(crate) threads_sort_direction: SortDirection,
  #[serde(default)]
  pub(crate) threads_filter_opened: bool,
  #[serde(default, skip_serializing_if = "ThreadsFilter::is_empty")]
  pub(crate) threads_filter: ThreadsFilter,
  #[serde(default)]
  pub(crate) selected_board: Option<BoardId>,
  #[serde(default)]
  pub(crate) selected_thread: Option<ThreadId>,
  #[serde(default)]
  pub(crate) posts_item_position: usize,
  #[serde(default)]
  pub(crate) posts_tab_position: usize,
}

impl State {
  pub(crate) fn main_window_bounds(&self) -> WindowBounds {
    let bounds = Bounds::new(self.main_origin, self.main_size);
    match self.window_type {
      WindowType::Windowed => WindowBounds::Windowed(bounds),
      WindowType::Maximized => WindowBounds::Maximized(bounds),
      WindowType::Fullscreen => WindowBounds::Fullscreen(bounds),
    }
  }

  fn default_window_type() -> WindowType {
    WindowType::Windowed
  }

  fn default_main_size() -> Size<Pixels> {
    size(px(Main::MIN_WIDTH), px(Main::MIN_HEIGHT))
  }

  fn default_main_origin() -> Point<Pixels> {
    point(px(50.), px(50.))
  }

  fn default_main_boards_size() -> Pixels {
    px(240.)
  }

  fn default_main_threads_size() -> Pixels {
    px(480.)
  }

  fn default_boards_starred_size() -> Pixels {
    px(240.)
  }

  fn default_boards_scheduled_size() -> Pixels {
    px(240.)
  }

  fn default_threads_columns() -> OrderMap<ThreadsColumns, f32> {
    OrderMap::from([
      (
        ThreadsColumns::Velocity,
        ThreadsColumns::Velocity.default_width(),
      ),
      (
        ThreadsColumns::CreatedAt,
        ThreadsColumns::CreatedAt.default_width(),
      ),
      (
        ThreadsColumns::FetchedPostAt,
        ThreadsColumns::FetchedPostAt.default_width(),
      ),
      (
        ThreadsColumns::PostCount,
        ThreadsColumns::PostCount.default_width(),
      ),
      (
        ThreadsColumns::FetchedPostCount,
        ThreadsColumns::FetchedPostCount.default_width(),
      ),
      (
        ThreadsColumns::Title,
        ThreadsColumns::Title.default_width(),
      ),
    ])
  }

  fn default_threads_sort_by() -> ThreadsColumns {
    ThreadsColumns::CreatedAt
  }

  fn default_threads_sort_direction() -> SortDirection {
    SortDirection::Desc
  }
}

impl Default for State {
  fn default() -> Self {
    Self {
      window_type: Self::default_window_type(),
      main_display_uuid: None,
      main_size: Self::default_main_size(),
      main_origin: Self::default_main_origin(),
      main_boards_size: Self::default_main_boards_size(),
      main_threads_size: Self::default_main_threads_size(),
      boards_starred_size: Self::default_boards_starred_size(),
      boards_scheduled_size: Self::default_boards_scheduled_size(),
      threads_columns: Self::default_threads_columns(),
      threads_sort_by: Self::default_threads_sort_by(),
      threads_sort_direction: Self::default_threads_sort_direction(),
      threads_filter_opened: false,
      threads_filter: ThreadsFilter::default(),
      selected_board: None,
      selected_thread: None,
      posts_item_position: 0,
      posts_tab_position: 0,
    }
  }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WindowType {
  #[default]
  Windowed = Self::KEY_WINDOWED,
  Maximized = Self::KEY_MAXIMIZED,
  Fullscreen = Self::KEY_FULLSCREEN,
}

impl WindowType {
  const NAME_WINDOWED: &'static str = "windowed";
  const NAME_MAXIMIZED: &'static str = "maximized";
  const NAME_FULLSCREEN: &'static str = "fullscreen";
  const KEY_WINDOWED: u8 = 1;
  const KEY_MAXIMIZED: u8 = 2;
  const KEY_FULLSCREEN: u8 = 3;

  #[inline]
  pub const fn name(&self) -> &'static str {
    match self {
      Self::Windowed => Self::NAME_WINDOWED,
      Self::Maximized => Self::NAME_MAXIMIZED,
      Self::Fullscreen => Self::NAME_FULLSCREEN,
    }
  }

  #[inline]
  pub const fn key(&self) -> u8 {
    match self {
      Self::Windowed => Self::KEY_WINDOWED,
      Self::Maximized => Self::KEY_MAXIMIZED,
      Self::Fullscreen => Self::KEY_FULLSCREEN,
    }
  }
}

impl Display for WindowType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str(self.name())
  }
}

impl FromStr for WindowType {
  type Err = Error;

  fn from_str(s: &str) -> Result<Self, Self::Err> {
    match s {
      Self::NAME_WINDOWED => Ok(Self::Windowed),
      Self::NAME_MAXIMIZED => Ok(Self::Maximized),
      Self::NAME_FULLSCREEN => Ok(Self::Fullscreen),
      _ => Err(Error::InvalidWindowType),
    }
  }
}

impl TryFrom<u8> for WindowType {
  type Error = Error;

  fn try_from(value: u8) -> Result<Self, Self::Error> {
    match value {
      Self::KEY_WINDOWED => Ok(Self::Windowed),
      Self::KEY_MAXIMIZED => Ok(Self::Maximized),
      Self::KEY_FULLSCREEN => Ok(Self::Fullscreen),
      _ => Err(Error::InvalidWindowType),
    }
  }
}

impl From<WindowBounds> for WindowType {
  fn from(value: WindowBounds) -> Self {
    match value {
      WindowBounds::Windowed(_) => Self::Windowed,
      WindowBounds::Maximized(_) => Self::Maximized,
      WindowBounds::Fullscreen(_) => Self::Fullscreen,
    }
  }
}
