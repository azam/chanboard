use std::borrow::Cow;
use std::path::Path;

use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::component::{Icon, IconNameExt};
use gpui_kit::{
  AnyElement, App, AssetSource, Entity, IntoElement, RenderOnce, SharedString, Styled, Window, svg,
};
use include_dir::{Dir, File, include_dir};

// APP_ASSETS_DIR env var is set at build.rs
pub(crate) const ASSETS: Dir<'static> = include_dir!("$APP_ASSETS_DIR");
pub(crate) const APP_ICON_PATH: &str = "icons/app.svg";
pub(crate) const APP_OUTLINE_ICON_PATH: &str = "icons/app_outline.svg";

icon_assets!(
  ExtraIcons,
  [
    BetweenVerticalStart,
    ChevronsLeftRightEllipsis,
    Funnel,
    MessagesSquare,
    MessageSquare,
    RotateCwFadingClock,
    Scan,
    Timer,
    TimerOff,
    Trash,
  ]
);

pub(crate) struct AppAssets;

impl AssetSource for AppAssets {
  fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
    if let Some(file) = ASSETS.get_file(Path::new(path)) {
      return Ok(Some(Cow::Borrowed(File::contents(file))));
    }
    if let Some(bytes) = ExtraIcons.load(path)? {
      return Ok(Some(bytes));
    }
    Assets.load(path)
  }

  fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
    let mut paths = Assets.list(path)?;
    paths.extend(ExtraIcons.list(path)?);
    for file in ASSETS.files() {
      let name = file.path().to_string_lossy();
      if name.starts_with(path) {
        paths.push(SharedString::from(name));
      }
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
  }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, IntoElement)]
pub enum AppIconName {
  // Original
  App,
  AppOutline,
  // Default https://github.com/longbridge/gpui-kit/tree/main/crates/assets/assets/icons
  // Lucide https://lucide.dev/icons
}

impl AppIconName {
  pub fn path(self) -> SharedString {
    match self {
      Self::App => APP_ICON_PATH,
      Self::AppOutline => APP_OUTLINE_ICON_PATH,
    }
    .into()
  }

  #[inline(always)]
  fn build_icon(self) -> Icon {
    Icon::default().path(self.path())
  }
}

impl RenderOnce for AppIconName {
  fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
    let text_style = window.text_style();
    svg()
      .path(self.path())
      .flex_shrink_0()
      .size(text_style.font_size.to_pixels(window.rem_size()))
      .text_color(text_style.color)
  }
}

impl From<AppIconName> for Icon {
  fn from(value: AppIconName) -> Self {
    value.build_icon()
  }
}

impl IconNameExt for AppIconName {
  fn view(self, cx: &mut App) -> Entity<Icon> {
    self.build_icon().view(cx)
  }
}

impl From<AppIconName> for AnyElement {
  fn from(value: AppIconName) -> Self {
    value.build_icon().into_any_element()
  }
}
