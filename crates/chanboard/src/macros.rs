/// `hex_rgb!(0x3a3a44)` → opaque [`Rgba`], valid in a `const` item.
///
/// Channels are `byte / 255.0`, matching [`gpui_kit::rgb`]. Alpha is `1.0`.
/// Bring it into scope with `use crate::hex_rgb`.
#[macro_export]
macro_rules! hex_rgb {
  ($hex:expr) => {{
    const HEX: u32 = $hex;
    const fn channel(byte: u32) -> f32 {
      byte as f32 / 255.0
    }
    ::gpui_kit::Rgba {
      r: channel((HEX >> 16) & 0xff),
      g: channel((HEX >> 8) & 0xff),
      b: channel(HEX & 0xff),
      a: 1.0,
    }
  }};
}

/// `hex_rgba!(0x3a3a4480)` → 50% transparent [`Rgba`], valid in a `const` item.
///
/// Channels are `byte / 255.0`, matching [`gpui_kit::rgb`]. Alpha is last part.
/// Bring it into scope with `use crate::hex_rgba`.
#[macro_export]
macro_rules! hex_rgba {
  ($hex:expr) => {{
    const HEX: u32 = $hex;
    const fn channel(byte: u32) -> f32 {
      byte as f32 / 255.0
    }
    ::gpui_kit::Rgba {
      r: channel((HEX >> 24) & 0xff),
      g: channel((HEX >> 16) & 0xff),
      b: channel((HEX >> 8) & 0xff),
      a: channel(HEX & 0xff),
    }
  }};
}

/// Reads labels from an `Entity<Session>` or a `WeakEntity<Session>`.
pub(crate) trait ReadSessionLabels {
  fn read_session_labels<C, R>(
    &self,
    cx: &C,
    read: impl FnOnce(&crate::session::Session, &::gpui_kit::App) -> R,
  ) -> Option<R>
  where
    C: ::gpui_kit::AppContext;
}

impl ReadSessionLabels for ::gpui_kit::Entity<crate::session::Session> {
  fn read_session_labels<C, R>(
    &self,
    cx: &C,
    read: impl FnOnce(&crate::session::Session, &::gpui_kit::App) -> R,
  ) -> Option<R>
  where
    C: ::gpui_kit::AppContext,
  {
    Some(self.read_with(cx, read))
  }
}

impl ReadSessionLabels for ::gpui_kit::WeakEntity<crate::session::Session> {
  fn read_session_labels<C, R>(
    &self,
    cx: &C,
    read: impl FnOnce(&crate::session::Session, &::gpui_kit::App) -> R,
  ) -> Option<R>
  where
    C: ::gpui_kit::AppContext,
  {
    self.read_with(cx, read).ok()
  }
}

impl<T: ReadSessionLabels + ?Sized> ReadSessionLabels for &T {
  fn read_session_labels<C, R>(
    &self,
    cx: &C,
    read: impl FnOnce(&crate::session::Session, &::gpui_kit::App) -> R,
  ) -> Option<R>
  where
    C: ::gpui_kit::AppContext,
  {
    (**self).read_session_labels(cx, read)
  }
}

pub(crate) fn fallback_label(id: &crate::labels::LabelId) -> ::gpui_kit::SharedString {
  ::gpui_kit::SharedString::from(id.as_ref())
}

/// Fetches labels from an `Entity<Session>` or a `WeakEntity<Session>`.
///
/// `label!(session, app)` → `()`.
/// `label!(session, app, "a")` → `SharedString`.
/// `label!(session, app, "a", "b")` → `(SharedString, SharedString)`.
///
/// Each id is fetched with `Session::label`, in order. Bring it into scope with `use crate::label`.
/// A released `WeakEntity` falls back to the label ids.
#[macro_export]
macro_rules! label {
  ($session:expr, $app:expr $(,)?) => {{
    let _session = &$session;
    let _app = &$app;
  }};
  ($session:expr, $app:expr, $id:expr $(,)?) => {{
    let id = $crate::labels::LabelId::from($id);
    $crate::macros::ReadSessionLabels::read_session_labels(&$session, $app, |session, app| {
      session.label(id.clone(), app)
    })
    .unwrap_or_else(|| $crate::macros::fallback_label(&id))
  }};
  ($session:expr, $app:expr, $($id:expr),+ $(,)?) => {{
    let ids = [$($crate::labels::LabelId::from($id)),+];
    let labels = $crate::macros::ReadSessionLabels::read_session_labels(&$session, $app, |session, app| {
      ids.each_ref().map(|id| session.label(id.clone(), app))
    })
    .unwrap_or_else(|| ids.each_ref().map($crate::macros::fallback_label));
    let mut labels = labels.into_iter();
    ($({
      let _ = &$id;
      labels.next().expect("label")
    },)+)
  }};
}

#[cfg(test)]
mod tests {
  pub const TEST_RGB: ::gpui_kit::Rgba = hex_rgb!(0x0a1b2c);
  pub const TEST_RGBA: ::gpui_kit::Rgba = hex_rgba!(0x0a1b2c3d);

  #[test]
  fn hex_rgb_macro_matches_gpui_rgb() {
    assert_eq!(TEST_RGB, ::gpui_kit::rgb(0x0a1b2c));
    assert_eq!(hex_rgb!(0xffffff), ::gpui_kit::rgb(0xffffff));
    assert_eq!(hex_rgb!(0x000000).a, 1.0);
  }

  #[test]
  fn hex_rgba_macro_matches_gpui_rgba() {
    assert_eq!(TEST_RGBA, ::gpui_kit::rgba(0x0a1b2c3d));
    assert_eq!(hex_rgba!(0xffffffff), ::gpui_kit::rgba(0xffffffff));
    assert_eq!(hex_rgba!(0x00000000).a, 0.0);
    assert_eq!(hex_rgba!(0x000000ff).a, 1.0);
  }

  #[test]
  fn label_macro_returns_unit_string_or_tuple() {
    use gpui_kit::AppContext;

    use crate::session::Session;

    let cx = ::gpui_kit::TestAppContext::single();
    let dir = tempfile::tempdir().expect("temp dir");
    let config_dir = dir.path().join("config");
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(&config_dir).expect("config dir");
    std::fs::create_dir_all(&data_dir).expect("data dir");

    let session =
      cx.update(|app| app.new(|cx| Session::try_new(&config_dir, &data_dir, cx).expect("session")));

    cx.update(|app| {
      let none: () = label!(session, app);
      assert_eq!(none, ());
      let none_trailing: () = label!(session, app,);
      assert_eq!(none_trailing, ());

      let one: ::gpui_kit::SharedString = label!(session, app, "menu_bar-menu");
      let expected = session.read_with(app, |session, app| session.label("menu_bar-menu", app));
      assert_eq!(one, expected);
      let one_trailing: ::gpui_kit::SharedString = label!(session, app, "menu_bar-menu",);
      assert_eq!(one_trailing, expected);

      let many: (
        ::gpui_kit::SharedString,
        ::gpui_kit::SharedString,
        ::gpui_kit::SharedString,
      ) = label!(session, app, "menu_bar-menu", "menu_bar-settings", "quit",);
      assert_eq!(
        many,
        session.read_with(app, |session, app| {
          (
            session.label("menu_bar-menu", app),
            session.label("menu_bar-settings", app),
            session.label("quit", app),
          )
        })
      );

      let weak = session.downgrade();
      let one_weak: ::gpui_kit::SharedString = label!(weak, app, "menu_bar-menu");
      assert_eq!(one_weak, expected);
      let many_weak: (
        ::gpui_kit::SharedString,
        ::gpui_kit::SharedString,
        ::gpui_kit::SharedString,
      ) = label!(&weak, app, "menu_bar-menu", "menu_bar-settings", "quit");
      assert_eq!(many_weak, many);
    });
  }
}
