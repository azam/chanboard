use std::cell::Cell;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{IndexPath, Selectable, Sizable, TitleBar, v_flex};
use gpui_kit::{
  App, AppContext, ClipboardItem, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
  ObjectFit, ParentElement, Pixels, Render, RetainAllImageCache, SharedString, Size, Styled,
  StyledImage, Subscription, WeakEntity, Window, WindowBounds, WindowDecorations, WindowKind, div,
  img, px, rems, size,
};

use crate::actions;
use crate::session::Session;
use crate::ui::header::Header;

pub(crate) struct ImageViewer {
  session: WeakEntity<Session>,
  url: SharedString,
  path: PathBuf,
  image_cache: Entity<RetainAllImageCache>,
  image_size: Option<Size<Pixels>>,
  viewport: Rc<Cell<Option<Size<Pixels>>>>,
  fit_to_window: bool,
  zoom_percent: u32,
  zoom_state: Entity<SelectState<Vec<SharedString>>>,
  focus: FocusHandle,
  _zoom_subscription: Subscription,
}

impl ImageViewer {
  const ID: &'static str = "image_viewer";
  const CONTAINER_ID: &'static str = "image_viewer-container";
  const IMAGE_ID: &'static str = "image_viewer-image";
  const FIT_ID: &'static str = "image_viewer-fit";
  const COPY_LINK_ID: &'static str = "image_viewer-copy_link";
  const OPEN_LINK_ID: &'static str = "image_viewer-open_link";
  const PARENT_RATIO: f32 = 0.75;
  const MIN_WIDTH: f32 = 240.;
  const MIN_HEIGHT: f32 = 240.;
  const ZOOM_PERCENTS: [u32; 6] = [25, 50, 75, 100, 150, 200];
  const DEFAULT_ZOOM_INDEX: usize = 3;
  const FIT_INDEX: usize = 0;

  pub(crate) fn open(
    session: WeakEntity<Session>,
    url: String,
    path: PathBuf,
    window: &mut Window,
    app: &mut App,
  ) {
    let parent_bounds = window.bounds();
    let mut opts = TitleBar::window_options();
    opts.window_decorations = Some(WindowDecorations::Client);
    opts.app_id = Some(Self::ID.to_string());
    opts.window_min_size = Some(size(px(Self::MIN_WIDTH), px(Self::MIN_HEIGHT)));
    opts.window_bounds = Some(WindowBounds::centered(
      window.display(app).map(|d| d.id()),
      size(
        (parent_bounds.size.width * Self::PARENT_RATIO).max(px(Self::MIN_WIDTH)),
        (parent_bounds.size.height * Self::PARENT_RATIO).max(px(Self::MIN_HEIGHT)),
      ),
      app,
    ));
    opts.kind = WindowKind::Dialog;
    opts.focus = true;
    let title = SharedString::from(url);
    gpui_kit::open_window(opts, app, move |window, app| {
      let focus = app.focus_handle();
      focus.focus(window, app);
      app.new(|cx| Self::new(session, title, path, focus, window, cx))
    })
    .detach();
  }

  fn new(
    session: WeakEntity<Session>,
    url: SharedString,
    path: PathBuf,
    focus: FocusHandle,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let image_cache = RetainAllImageCache::new(cx);
    let image_size = image_pixel_size(&path);
    let (app_name_label, image_viewer_label, fit_label) = label!(
      session,
      cx,
      "app_name",
      "image_viewer-title",
      "image_viewer-fit"
    );
    window.set_window_title(&format!("{app_name_label}: {image_viewer_label}"));
    let mut zoom_items = vec![fit_label];
    zoom_items.extend(
      Self::ZOOM_PERCENTS
        .iter()
        .map(|percent| SharedString::from(format!("{percent}%"))),
    );
    let zoom_state = cx.new(|cx| {
      SelectState::new(
        zoom_items,
        Some(IndexPath::new(Self::FIT_INDEX)),
        window,
        cx,
      )
      .searchable(false)
    });
    let _zoom_subscription = cx.subscribe_in(&zoom_state, window, |this, _, event, _, cx| {
      let SelectEvent::Confirm(Some(value)) = event else {
        return;
      };
      if let Some(percent) = value.strip_suffix('%').and_then(|value| value.parse().ok()) {
        this.zoom_percent = percent;
        this.fit_to_window = false;
      } else {
        this.fit_to_window = true;
      }
      cx.notify();
    });
    Self {
      session,
      url,
      path,
      image_cache,
      image_size,
      viewport: Rc::new(Cell::new(None)),
      fit_to_window: true,
      zoom_percent: Self::ZOOM_PERCENTS[Self::DEFAULT_ZOOM_INDEX],
      zoom_state,
      focus,
      _zoom_subscription,
    }
  }

  fn zoom_select_index(&self) -> usize {
    if self.fit_to_window {
      Self::FIT_INDEX
    } else {
      Self::ZOOM_PERCENTS
        .iter()
        .position(|percent| *percent == self.zoom_percent)
        .map(|index| index + 1)
        .unwrap_or(Self::DEFAULT_ZOOM_INDEX + 1)
    }
  }

  fn sync_zoom_select(&self, window: &mut Window, cx: &mut Context<Self>) {
    let index = self.zoom_select_index();
    self.zoom_state.update(cx, |state, cx| {
      state.set_selected_index(Some(IndexPath::new(index)), window, cx);
    });
  }

  fn render_image(&self) -> impl IntoElement {
    let image = img(self.path.clone()).image_cache(&self.image_cache);
    if let Some(image_size) = self.image_size {
      let scale = if self.fit_to_window {
        self.viewport.get().map_or(1., |viewport| {
          (viewport.width / image_size.width)
            .min(viewport.height / image_size.height)
            .min(1.)
        })
      } else {
        self.zoom_percent as f32 / 100.
      };
      image
        .w(image_size.width * scale)
        .h(image_size.height * scale)
        .object_fit(ObjectFit::Fill)
    } else {
      image.object_fit(ObjectFit::None)
    }
  }
}

impl Render for ImageViewer {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let (app_name_label, image_viewer_label, fit_label, zoom_label, copy_label, open_label) = label!(
      self.session,
      cx,
      "app_name",
      "image_viewer-title",
      "image_viewer-fit",
      "image_viewer-zoom",
      "posts-copy_link",
      "posts-open_link"
    );
    let window_title = format!("{app_name_label}: {image_viewer_label}");
    window.set_window_title(&window_title);
    let copy_url = self.url.clone();
    let open_url = self.url.clone();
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
              .child(div().w_full().truncate().child(window_title)),
          ),
        ),
      )
      .child(
        Header::new(self.url.clone())
          .right(
            Button::new(Self::COPY_LINK_ID)
              .ghost()
              .small()
              .icon(IconName::Copy)
              .tooltip(copy_label)
              .on_click(move |_, _, app| {
                app.write_to_clipboard(ClipboardItem::new_string(copy_url.to_string()));
              }),
          )
          .right(
            Button::new(Self::OPEN_LINK_ID)
              .ghost()
              .small()
              .icon(IconName::ExternalLink)
              .tooltip(open_label)
              .on_click(move |_, _, app| app.open_url(&open_url)),
          )
          .right(
            Select::new(&self.zoom_state)
              .small()
              .w(rems(6.))
              .menu_width(rems(6.))
              .accessibility_label(zoom_label),
          )
          .right(
            Button::new(Self::FIT_ID)
              .ghost()
              .small()
              .icon(IconName::Scan)
              .tooltip(fit_label)
              .selected(self.fit_to_window)
              .on_click(cx.listener(|this, _, window, cx| {
                this.fit_to_window = !this.fit_to_window;
                this.sync_zoom_select(window, cx);
                cx.notify();
              })),
          ),
      )
      .child(
        div()
          .debug_selector(|| Self::CONTAINER_ID.to_string())
          .flex_1()
          .min_h_0()
          .min_w_0()
          .w_full()
          .on_children_prepainted({
            let viewport = self.viewport.clone();
            move |bounds, window, _| {
              let Some(size) = bounds.first().map(|bounds| bounds.size) else {
                return;
              };
              if viewport.get() != Some(size) {
                viewport.set(Some(size));
                window.refresh();
              }
            }
          })
          .child(
            div()
              .id(Self::CONTAINER_ID)
              .size_full()
              .overflow_scrollbar()
              .child(
                div()
                  .min_w_full()
                  .min_h_full()
                  .flex()
                  .items_center()
                  .justify_center()
                  .child(
                    div()
                      .debug_selector(|| Self::IMAGE_ID.to_string())
                      .child(self.render_image()),
                  ),
              ),
          ),
      )
      .on_action(cx.listener(|_, _: &actions::Close, window, _| {
        window.remove_window();
      }))
  }
}

fn image_pixel_size(path: &Path) -> Option<Size<Pixels>> {
  let bytes = std::fs::read(path).ok()?;
  if let Ok(format) = image::guess_format(&bytes)
    && let Ok((width, height)) =
      image::ImageReader::with_format(std::io::Cursor::new(bytes.as_slice()), format)
        .into_dimensions()
  {
    return Some(size(px(width as f32), px(height as f32)));
  }
  if !is_svg_file(path).ok()? {
    return None;
  }
  let text = std::str::from_utf8(&bytes).ok()?;
  let width = svg_length(text, "width")?;
  let height = svg_length(text, "height")?;
  Some(size(px(width), px(height)))
}

fn is_svg_bytes(buf: &[u8]) -> bool {
  let text = match std::str::from_utf8(buf) {
    Ok(s) => s,
    Err(e) => match std::str::from_utf8(&buf[..e.valid_up_to()]) {
      Ok(s) => s,
      Err(_) => return false,
    },
  };
  let trimmed = text.trim_start_matches('\u{feff}').trim_start();
  trimmed.starts_with("<svg")
    || (trimmed.starts_with("<?xml") && trimmed.contains("<svg"))
    || (trimmed.starts_with("<!--") && trimmed.contains("<svg"))
    || trimmed.starts_with("<!DOCTYPE svg")
}

fn is_svg_file(path: &Path) -> std::io::Result<bool> {
  let mut file = File::open(path)?;
  let mut header = [0u8; 4096];
  let n = file.read(&mut header)?;
  Ok(is_svg_bytes(&header[..n]))
}

fn svg_length(svg: &str, name: &str) -> Option<f32> {
  let key = format!("{name}=\"");
  let start = svg.find(&key)? + key.len();
  let end = svg[start..].find('"')? + start;
  svg[start..end].trim_end_matches("px").parse().ok()
}

#[cfg(test)]
mod tests {
  use gpui_kit::base::Root;
  use gpui_kit::{
    AppContext, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px, size,
  };

  use super::*;
  use crate::session::Session;

  fn write_svg(dir: &Path, width: u32, height: u32) -> PathBuf {
    let path = dir.join("large.svg");
    std::fs::write(
      &path,
      format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><rect width="{width}" height="{height}" fill="red"/></svg>"#
      ),
    )
    .expect("picture");
    path
  }

  fn open_viewer(
    path: PathBuf,
    cx: &mut TestAppContext,
  ) -> (
    Entity<ImageViewer>,
    VisualTestContext,
    Entity<Session>,
    tempfile::TempDir,
  ) {
    cx.update(gpui_kit::init);
    let dir = tempfile::tempdir().expect("temp dir");
    let session =
      cx.update(|app| app.new(|cx| Session::try_new(dir.path(), dir.path(), cx).expect("session")));
    let window = cx.open_window(size(px(320.), px(240.)), |window, cx| {
      let focus = cx.focus_handle();
      focus.focus(window, cx);
      let view = cx.new(|cx| {
        ImageViewer::new(
          session.downgrade(),
          "large.svg".into(),
          path.clone(),
          focus,
          window,
          cx,
        )
      });
      Root::new(view.clone(), window, cx)
    });
    let view = window
      .update(cx, |root, _, _| {
        root
          .view()
          .clone()
          .downcast::<ImageViewer>()
          .expect("viewer")
      })
      .expect("window");
    let cx = VisualTestContext::from_window(window.into(), cx);
    (view, cx, session, dir)
  }

  fn wait_for_image(cx: &mut VisualTestContext) -> gpui_kit::Bounds<Pixels> {
    let mut image = None;
    for _ in 0..20 {
      cx.run_until_parked();
      cx.update(|window, cx| {
        window.draw(cx).clear(cx);
      });
      image = cx.debug_bounds(ImageViewer::IMAGE_ID);
      if image.is_some_and(|bounds| bounds.size.width > px(0.)) {
        break;
      }
    }
    image.expect("image")
  }

  #[gpui_kit::test]
  fn a_large_image_overflows_the_viewer_and_can_scroll(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_svg(dir.path(), 800, 600);
    let (view, mut cx, _session, _dir) = open_viewer(path, cx);
    view.update(&mut cx, |this, cx| {
      this.fit_to_window = false;
      this.zoom_percent = 100;
      cx.notify();
    });
    let image = wait_for_image(&mut cx);
    let container = cx
      .debug_bounds(ImageViewer::CONTAINER_ID)
      .expect("container");
    assert!(
      image.size.width > container.size.width && image.size.height > container.size.height,
      "image {image:?} container {container:?}"
    );
    assert!(image.size.width >= px(800.));
    assert!(image.size.height >= px(600.));

    let before = image.origin;
    cx.simulate_event(ScrollEvent {
      position: container.center(),
      delta: ScrollDelta::Pixels(point(px(-40.), px(0.))),
      ..Default::default()
    });
    cx.update(|window, cx| {
      window.draw(cx).clear(cx);
    });
    let after_x = cx
      .debug_bounds(ImageViewer::IMAGE_ID)
      .expect("image")
      .origin;
    assert!(after_x.x < before.x, "{before:?} -> {after_x:?}");
    cx.simulate_event(ScrollEvent {
      position: container.center(),
      delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
      ..Default::default()
    });
    cx.update(|window, cx| {
      window.draw(cx).clear(cx);
    });
    let after_y = cx
      .debug_bounds(ImageViewer::IMAGE_ID)
      .expect("image")
      .origin;
    assert!(after_y.y < after_x.y, "{after_x:?} -> {after_y:?}");
  }

  #[test]
  fn svg_fallback_requires_an_svg_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let svg = dir.path().join("picture.svg");
    std::fs::write(
      &svg,
      r#"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="600"></svg>"#,
    )
    .expect("svg");
    assert_eq!(image_pixel_size(&svg), Some(size(px(800.), px(600.))));

    let text = dir.path().join("not-svg");
    std::fs::write(&text, r#"width="800" height="600""#).expect("text");
    assert_eq!(image_pixel_size(&text), None);
  }

  #[gpui_kit::test]
  fn zoom_reads_an_extensionless_cached_image(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("cached");
    image::RgbImage::from_pixel(800, 600, image::Rgb([255, 0, 0]))
      .save_with_format(&path, image::ImageFormat::Png)
      .expect("picture");
    assert_eq!(image_pixel_size(&path), Some(size(px(800.), px(600.))));
    let (view, mut cx, _session, _dir) = open_viewer(path, cx);
    view.update(&mut cx, |this, cx| {
      this.fit_to_window = false;
      this.zoom_percent = 100;
      cx.notify();
    });
    let image = wait_for_image(&mut cx);
    assert_eq!(image.size, size(px(800.), px(600.)));
    view.update(&mut cx, |this, cx| {
      this.zoom_percent = 50;
      cx.notify();
    });
    cx.update(|window, cx| {
      window.draw(cx).clear(cx);
    });
    let zoomed = wait_for_image(&mut cx);
    assert_eq!(zoomed.size, size(px(400.), px(300.)));
  }

  #[gpui_kit::test]
  fn fit_to_window_and_zoom_are_exclusive(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_svg(dir.path(), 800, 600);
    let (view, mut cx, _session, _dir) = open_viewer(path, cx);
    assert!(view.read_with(&cx, |this, _| this.fit_to_window));
    assert_eq!(
      view.read_with(&cx, |this, cx| this.zoom_state.read(cx).selected_index(cx)),
      Some(IndexPath::new(ImageViewer::FIT_INDEX))
    );

    cx.update(|window, cx| {
      view.update(cx, |this, cx| {
        this.zoom_percent = 50;
        this.fit_to_window = false;
        this.sync_zoom_select(window, cx);
        cx.notify();
      });
    });
    cx.update(|window, cx| {
      window.draw(cx).clear(cx);
    });
    let zoomed = wait_for_image(&mut cx);
    assert_eq!(zoomed.size, size(px(400.), px(300.)));
    assert_eq!(
      view.read_with(&cx, |this, cx| this.zoom_state.read(cx).selected_index(cx)),
      Some(IndexPath::new(2))
    );

    cx.update(|window, cx| {
      view.update(cx, |this, cx| {
        this.fit_to_window = true;
        this.sync_zoom_select(window, cx);
        cx.notify();
      });
    });
    let mut fitted = wait_for_image(&mut cx);
    for _ in 0..10 {
      let container = cx
        .debug_bounds(ImageViewer::CONTAINER_ID)
        .expect("container");
      if fitted.size.width <= container.size.width && fitted.size.height <= container.size.height {
        break;
      }
      cx.update(|window, cx| {
        window.draw(cx).clear(cx);
      });
      fitted = wait_for_image(&mut cx);
    }
    let container = cx
      .debug_bounds(ImageViewer::CONTAINER_ID)
      .expect("container");
    assert!(fitted.size.width > px(0.) && fitted.size.height > px(0.));
    assert!(
      fitted.size.width <= container.size.width && fitted.size.height <= container.size.height,
      "fitted {fitted:?} container {container:?}"
    );
    assert!(view.read_with(&cx, |this, _| this.fit_to_window));
    assert_eq!(
      view.read_with(&cx, |this, cx| this.zoom_state.read(cx).selected_index(cx)),
      Some(IndexPath::new(ImageViewer::FIT_INDEX))
    );

    cx.update(|window, cx| {
      view.update(cx, |this, cx| {
        this.fit_to_window = false;
        this.sync_zoom_select(window, cx);
        cx.notify();
      });
    });
    assert!(!view.read_with(&cx, |this, _| this.fit_to_window));
    assert_eq!(
      view.read_with(&cx, |this, cx| this.zoom_state.read(cx).selected_index(cx)),
      Some(IndexPath::new(2))
    );
  }
}
