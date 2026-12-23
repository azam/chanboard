use std::str::FromStr;

use gpui_kit::component::ThemeMode;
use serde::{Deserialize, Serialize};

use crate::error::Error;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub(crate) enum ColorScheme {
  Light = Self::KEY_LIGHT,
  Dark = Self::KEY_DARK,
}

impl ColorScheme {
  const NAME_LIGHT: &'static str = "light";
  const NAME_DARK: &'static str = "dark";
  const KEY_LIGHT: u8 = 1;
  const KEY_DARK: u8 = 2;

  #[inline]
  pub(crate) fn name(&self) -> &'static str {
    match self {
      ColorScheme::Light => Self::NAME_LIGHT,
      ColorScheme::Dark => Self::NAME_DARK,
    }
  }
}

impl FromStr for ColorScheme {
  type Err = Error;

  fn from_str(s: &str) -> Result<Self, Self::Err> {
    match s {
      Self::NAME_LIGHT => Ok(Self::Light),
      Self::NAME_DARK => Ok(Self::Dark),
      _ => Err(Error::InvalidColorScheme),
    }
  }
}

impl TryFrom<u8> for ColorScheme {
  type Error = Error;

  fn try_from(value: u8) -> Result<Self, Self::Error> {
    match value {
      Self::KEY_LIGHT => Ok(Self::Light),
      Self::KEY_DARK => Ok(Self::Dark),
      _ => Err(Error::InvalidColorScheme),
    }
  }
}

impl From<&ColorScheme> for ThemeMode {
  fn from(value: &ColorScheme) -> Self {
    match value {
      ColorScheme::Light => ThemeMode::Light,
      ColorScheme::Dark => ThemeMode::Dark,
    }
  }
}

impl From<ColorScheme> for ThemeMode {
  fn from(value: ColorScheme) -> Self {
    Self::from(&value)
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Axis {
  Horizontal,
  Vertical,
}
