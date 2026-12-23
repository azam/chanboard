use gpui_kit::component::dialog::{DialogEntrance, DialogId};
use gpui_kit::component::{ActiveTheme, TitleBar, WindowExt, v_flex};
use gpui_kit::{
  App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ObjectFit,
  ParentElement, Render, Styled, StyledImage, Task, TitlebarOptions, WeakEntity, Window,
  WindowBounds, WindowDecorations, WindowHandle, WindowKind, WindowOptions, div, img, px, size,
};

use crate::actions;
use crate::app::{APP_NAME, APP_VERSION};
use crate::assets::APP_ICON_PATH;
use crate::session::{HasWeakSession, Session};

pub(crate) struct About {
  session: WeakEntity<Session>,
  focus: FocusHandle,
}

impl About {
  const ID: &'static str = "about";
  const ICON_ID: &'static str = "about-icon";

  pub(crate) fn new(
    session: WeakEntity<Session>,
    window: &mut Window,
    cx: &mut App,
  ) -> Entity<Self> {
    let focus = cx.focus_handle();
    focus.focus(window, cx);
    cx.new(|_| Self { session, focus })
  }

  pub(crate) fn open(
    session: &Entity<Session>,
    _window: &mut Window,
    app: &mut App,
  ) -> Task<Result<WindowHandle<About>, anyhow::Error>> {
    let about_label = label!(session, app, "about-title");
    let options = WindowOptions {
      titlebar: Some(TitlebarOptions {
        title: Some(about_label),
        ..Default::default()
      }),
      window_bounds: Some(WindowBounds::centered(None, size(px(320.), px(480.)), app)),
      window_min_size: Some(size(px(320.), px(480.))),
      // TODO: Client decorations do not work here. It does not render anything other tham the img. why?
      window_decorations: Some(WindowDecorations::Server),
      focus: true,
      kind: WindowKind::Dialog,
      is_resizable: false,
      is_minimizable: false,
      ..TitleBar::window_options()
    };
    app.open_window(options, {
      let session = session.downgrade();
      move |window, app| Self::new(session, window, app)
    })
  }

  pub(crate) fn open_dialog(
    session: &Entity<Session>,
    window: &mut Window,
    app: &mut App,
  ) -> DialogId {
    let about_label = label!(session, app, "about-title");
    window.open_dialog(app, move |dialog, _window, cx| {
      dialog
        .w(px(320.))
        .h(px(480.))
        .title(about_label.clone())
        .entrance(DialogEntrance::None)
        .child(
          v_flex()
            .id(Self::ID)
            .size_full()
            .items_center()
            .text_color(cx.theme().foreground)
            .child(
              img(APP_ICON_PATH)
                .id(Self::ICON_ID)
                .size(px(256.))
                .flex_shrink_0()
                .object_fit(ObjectFit::Contain)
                .with_loading(|| div().child("Loading image...").into_any_element())
                .with_fallback(|| div().child("Image unavailable").into_any_element()),
            )
            .child(APP_NAME)
            .child(APP_VERSION),
        )
    })
  }
}

impl HasWeakSession for About {
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

impl Render for About {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    v_flex()
      .id(Self::ID)
      .track_focus(&self.focus)
      .key_context(Self::ID)
      .size_full()
      .items_center()
      .text_color(cx.theme().foreground)
      .child(
        img(APP_ICON_PATH)
          .id(Self::ICON_ID)
          .size(px(256.))
          .p_16()
          .flex_shrink_0()
          .object_fit(ObjectFit::Contain)
          .with_loading(|| div().child("Loading image...").into_any_element())
          .with_fallback(|| div().child("Image unavailable").into_any_element()),
      )
      .child(APP_NAME)
      .child(APP_VERSION)
      .on_action(cx.listener(|_, _: &actions::Close, window, _| {
        println!("About::on_action(Close)");
        window.remove_window();
      }))
  }
}
