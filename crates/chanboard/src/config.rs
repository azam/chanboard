use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::http::USER_AGENT_DEFAULT;
use crate::labels::{DEFAULT_LANG, DEFAULT_LOCALE};
use crate::theme::{Axis, ColorScheme};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Config {
  #[serde(
    skip_serializing_if = "Option::is_none",
    default = "Config::default_lang"
  )]
  pub(crate) lang: Option<String>,
  #[serde(
    skip_serializing_if = "Option::is_none",
    default = "Config::default_locale"
  )]
  pub(crate) locale: Option<String>,
  #[serde(
    skip_serializing_if = "Option::is_none",
    default = "Config::default_time_zone",
    with = "jiff::fmt::serde::tz::optional"
  )]
  pub(crate) time_zone: Option<TimeZone>,
  #[serde(
    skip_serializing_if = "Option::is_none",
    default = "Config::default_post_font"
  )]
  pub(crate) post_font: Option<String>,
  #[serde(
    skip_serializing_if = "Option::is_none",
    default = "Config::default_color_scheme"
  )]
  pub(crate) color_scheme: Option<ColorScheme>,
  #[serde(
    skip_serializing_if = "Option::is_none",
    default = "Config::default_threads_layout"
  )]
  pub(crate) threads_layout: Option<Axis>,
  #[serde(
    skip_serializing_if = "Option::is_none",
    default = "Config::default_threads_reload_interval_secs"
  )]
  pub(crate) threads_reload_interval_secs: Option<u64>,
  #[serde(
    skip_serializing_if = "Option::is_none",
    default = "Config::default_link_detection"
  )]
  pub(crate) link_detection: Option<LinkDetection>,
  #[serde(
    skip_serializing_if = "Option::is_none",
    default = "Config::default_image_user_agent"
  )]
  pub(crate) image_user_agent: Option<String>,
  #[serde(
    skip_serializing_if = "Option::is_none",
    default = "Config::default_thumbnail_size"
  )]
  pub(crate) thumbnail_size: Option<ThumbnailSize>,
}

impl Config {
  /// Default threads reload interval in seconds
  pub(crate) const DEFAULT_THREADS_RELOAD_INTERVAL_SECS: u64 = 5;

  /// Maximum threads reload interval in seconds
  pub(crate) const MAX_THREADS_RELOAD_INTERVAL_SECS: u64 = 24 * 60 * 60;

  #[inline(always)]
  pub(crate) fn default_lang() -> Option<String> {
    None
  }

  #[inline(always)]
  pub(crate) fn resolve_lang(&self) -> String {
    self
      .lang
      .clone()
      .unwrap_or_else(|| DEFAULT_LANG.to_string())
  }

  #[inline(always)]
  pub(crate) fn default_locale() -> Option<String> {
    None
  }

  #[inline(always)]
  pub(crate) fn resolve_locale(&self) -> String {
    self
      .locale
      .clone()
      .unwrap_or_else(|| DEFAULT_LOCALE.to_string())
  }

  #[inline(always)]
  pub(crate) fn default_time_zone() -> Option<TimeZone> {
    None
  }

  #[inline(always)]
  pub(crate) fn resolve_time_zone(&self) -> TimeZone {
    self.time_zone.clone().unwrap_or_else(TimeZone::system)
  }

  #[inline(always)]
  pub(crate) fn default_post_font() -> Option<String> {
    None
  }

  #[inline(always)]
  pub(crate) fn default_color_scheme() -> Option<ColorScheme> {
    None
  }

  #[inline(always)]
  pub(crate) fn resolve_color_scheme(&self) -> ColorScheme {
    self.color_scheme.clone().unwrap_or(ColorScheme::Dark)
  }

  #[inline(always)]
  pub(crate) fn default_threads_layout() -> Option<Axis> {
    None
  }

  #[inline(always)]
  pub(crate) fn resolve_threads_layout(&self) -> Axis {
    self.threads_layout.clone().unwrap_or(Axis::Vertical)
  }

  #[inline(always)]
  pub(crate) fn default_threads_reload_interval_secs() -> Option<u64> {
    None
  }

  /// Seconds between two reloads of the threads table from the store. It is not reloaded by itself when
  /// this is 0.
  #[inline(always)]
  pub(crate) fn resolve_threads_reload_interval_secs(&self) -> u64 {
    self
      .threads_reload_interval_secs
      .unwrap_or(Self::DEFAULT_THREADS_RELOAD_INTERVAL_SECS)
  }

  #[inline(always)]
  pub(crate) fn default_link_detection() -> Option<LinkDetection> {
    None
  }

  #[inline(always)]
  pub(crate) fn resolve_link_detection(&self) -> LinkDetection {
    self.link_detection.unwrap_or_default()
  }

  #[inline(always)]
  pub(crate) fn default_image_user_agent() -> Option<String> {
    None
  }

  /// User agent for image requests.
  pub(crate) fn resolve_image_user_agent(&self) -> String {
    self
      .image_user_agent
      .clone()
      .filter(|value| !value.trim().is_empty())
      .unwrap_or_else(|| USER_AGENT_DEFAULT.to_string())
  }

  #[inline(always)]
  pub(crate) fn default_thumbnail_size() -> Option<ThumbnailSize> {
    None
  }

  #[inline(always)]
  pub(crate) fn resolve_thumbnail_size(&self) -> ThumbnailSize {
    self.thumbnail_size.unwrap_or_default()
  }
}

impl Default for Config {
  fn default() -> Self {
    Self {
      lang: Self::default_lang(),
      locale: Self::default_locale(),
      time_zone: Self::default_time_zone(),
      post_font: Self::default_post_font(),
      color_scheme: Self::default_color_scheme(),
      threads_layout: Self::default_threads_layout(),
      threads_reload_interval_secs: Self::default_threads_reload_interval_secs(),
      link_detection: Self::default_link_detection(),
      image_user_agent: Self::default_image_user_agent(),
      thumbnail_size: Self::default_thumbnail_size(),
    }
  }
}

/// Size of the picture thumbnails shown under posts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ThumbnailSize {
  /// 80 by 80.
  Small,
  /// 160 by 160.
  #[default]
  Medium,
  /// 320 by 320.
  Large,
}

impl ThumbnailSize {
  /// Width and height of the thumbnail.
  pub(crate) fn pixels(self) -> f32 {
    match self {
      Self::Small => 80.,
      Self::Medium => 160.,
      Self::Large => 320.,
    }
  }
}

/// Which plain text in a post body becomes a web link.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LinkDetection {
  /// `http://` and `https://` only.
  Strict,
  /// Also a scheme missing its leading letters, such as `ttp://`, `s://`, `://host`, or `/host`.
  /// A missing scheme opens as `https`.
  #[default]
  Lenient,
  /// Also domain-like text without a scheme, such as `example.com/xyz`.
  Loose,
  /// No links in plain text.
  None,
}
