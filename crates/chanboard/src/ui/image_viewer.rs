use std::path::PathBuf;

use gpui_kit::component::{TitleBar, v_flex};
use gpui_kit::{
  App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ObjectFit,
  ParentElement, Render, RetainAllImageCache, SharedString, Styled, StyledImage, Window,
  WindowBounds, WindowDecorations, WindowKind, div, img, px, size,
};

use crate::actions;

pub(crate) struct ImageViewer {
  url: SharedString,
  path: PathBuf,
  image_cache: Entity<RetainAllImageCache>,
  focus: FocusHandle,
}

impl ImageViewer {
  const ID: &'static str = "image_viewer";

  pub(crate) fn open(url: String, path: PathBuf, app: &mut App) {
    let mut opts = TitleBar::window_options();
    opts.window_decorations = Some(WindowDecorations::Client);
    opts.app_id = Some(Self::ID.to_string());
    opts.window_min_size = Some(size(px(320.), px(240.)));
    opts.window_bounds = Some(WindowBounds::centered(None, size(px(800.), px(600.)), app));
    opts.kind = WindowKind::Dialog;
    opts.focus = true;
    let title = SharedString::from(url);
    gpui_kit::open_window(opts, app, move |window, app| {
      let focus = app.focus_handle();
      focus.focus(window, app);
      let image_cache = RetainAllImageCache::new(app);
      app.new(|_| Self {
        url: title,
        path,
        image_cache,
        focus,
      })
    })
    .detach();
  }
}

impl Render for ImageViewer {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    v_flex()
      .id(Self::ID)
      .track_focus(&self.focus)
      .key_context(Self::ID)
      .size_full()
      .child(
        TitleBar::new().child(
          // Thank you opus for fixing this. This fixes long title overlaps with window controls.
          div().flex_1().h_full().child(
            div()
              .absolute()
              .size_full()
              .flex()
              .items_center()
              .child(div().w_full().truncate().child(self.url.clone())),
          ),
        ),
      )
      .child(
        div().flex_1().min_h_0().w_full().child(
          img(self.path.clone())
            .image_cache(&self.image_cache)
            .size_full()
            .object_fit(ObjectFit::Contain),
        ),
      )
      .on_action(cx.listener(|_, _: &actions::Close, window, _| {
        window.remove_window();
      }))
  }
}
