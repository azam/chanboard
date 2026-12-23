use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::{
  App, AppContext, Asset, Entity, EntityId, ImageAssetLoader, ImageCache, ImageCacheError,
  RenderImage, Resource, Task, WeakEntity, Window,
};
use image::imageops::thumbnail;
use image::{Frame, ImageBuffer, Rgba};
use smallvec::SmallVec;

type Loaded = Result<Arc<RenderImage>, ImageCacheError>;

enum Thumbnail {
  /// Dropping the task cancels the load.
  Loading(#[allow(dead_code)] Task<()>),
  Loaded(Loaded),
}

/// Pictures shrunk to the size they are shown at. gpui's own cache keeps every picture at full
/// size until the app quits; this one keeps small copies until [`Thumbnails::clear`].
pub(crate) struct Thumbnails {
  this: WeakEntity<Self>,
  /// Longest side of a shown thumbnail, in logical pixels.
  size: f32,
  /// Longest side of the kept thumbnails, in device pixels.
  side: u32,
  items: HashMap<Arc<Path>, Thumbnail>,
}

impl Thumbnails {
  pub(crate) fn new(size: f32, app: &mut App) -> Entity<Self> {
    let thumbnails = app.new(|cx| Self {
      this: cx.weak_entity(),
      size,
      side: 0,
      items: HashMap::new(),
    });
    app
      .observe_release(&thumbnails, |this, app| this.clear(None, app))
      .detach();
    thumbnails
  }

  /// Thumbnails of another size are made again the next time they are shown.
  pub(crate) fn set_size(&mut self, size: f32) {
    self.size = size;
  }

  /// Frees every thumbnail and cancels the running loads. `window` is the window being updated,
  /// if any.
  pub(crate) fn clear(&mut self, mut window: Option<&mut Window>, app: &mut App) {
    for (_, item) in self.items.drain() {
      if let Thumbnail::Loaded(Ok(image)) = item {
        app.drop_image(image, window.as_deref_mut());
      }
    }
  }

  /// The thumbnail of the picture at `path`, or `None` while it loads. `view` is notified once it
  /// has loaded.
  fn get(&mut self, path: &Arc<Path>, view: EntityId, app: &mut App) -> Option<Loaded> {
    match self.items.get(path) {
      Some(Thumbnail::Loaded(loaded)) => return Some(loaded.clone()),
      Some(Thumbnail::Loading(_)) => return None,
      None => {}
    }
    let picture = ImageAssetLoader::load(Resource::Path(path.clone()), app);
    let task = app.spawn({
      let this = self.this.clone();
      let path = path.clone();
      let side = self.side;
      async move |cx| {
        // Decoded and shrunk in one go, so few full-size pictures exist at the same time.
        let loaded = cx
          .background_spawn(async move { picture.await.map(|picture| shrink(picture, side)) })
          .await;
        if let Err(err) = &loaded {
          eprintln!("Thumbnails: {}: {err:#}", path.display());
        }
        let _ = this.update(cx, |this, cx| {
          this.items.insert(path, Thumbnail::Loaded(loaded));
          App::notify(cx, view);
        });
      }
    });
    self.items.insert(path.clone(), Thumbnail::Loading(task));
    None
  }
}

impl ImageCache for Thumbnails {
  fn load(&mut self, resource: &Resource, window: &mut Window, app: &mut App) -> Option<Loaded> {
    let Resource::Path(path) = resource else {
      return Some(Err(ImageCacheError::Asset(
        "only picture files have thumbnails".into(),
      )));
    };
    let side = (self.size * window.scale_factor()).ceil() as u32;
    if side != self.side {
      self.clear(Some(&mut *window), app);
      self.side = side;
    }
    self.get(path, window.current_view(), app)
  }
}

/// `picture` with every frame shrunk to fit `side` by `side`. A smaller picture is kept as is.
fn shrink(picture: Arc<RenderImage>, side: u32) -> Arc<RenderImage> {
  let mut frames = SmallVec::<[Frame; 1]>::with_capacity(picture.frame_count());
  for ix in 0..picture.frame_count() {
    let size = picture.size(ix);
    let (Ok(width), Ok(height)) = (u32::try_from(size.width.0), u32::try_from(size.height.0))
    else {
      return picture;
    };
    let longest = width.max(height);
    if longest <= side {
      return picture;
    }
    // The channels are in BGRA order, which does not matter for shrinking.
    let Some(frame) = picture
      .as_bytes(ix)
      .and_then(|bytes| ImageBuffer::<Rgba<u8>, &[u8]>::from_raw(width, height, bytes))
    else {
      return picture;
    };
    let scale = f64::from(side) / f64::from(longest);
    let fit = |length: u32| ((f64::from(length) * scale).round() as u32).clamp(1, side.max(1));
    frames.push(Frame::from_parts(
      thumbnail(&frame, fit(width), fit(height)),
      0,
      0,
      picture.delay(ix),
    ));
  }
  Arc::new(RenderImage::new(frames))
}

#[cfg(test)]
mod tests {
  use std::time::Duration;

  use gpui_kit::TestAppContext;
  use image::{Delay, RgbaImage};

  use super::*;

  const COLOR: Rgba<u8> = Rgba([10, 20, 30, 255]);

  fn picture(width: u32, height: u32, frames: usize) -> Arc<RenderImage> {
    let delay = Delay::from_saturating_duration(Duration::from_millis(70));
    let frame = Frame::from_parts(RgbaImage::from_pixel(width, height, COLOR), 0, 0, delay);
    Arc::new(RenderImage::new(SmallVec::<[Frame; 1]>::from_elem(
      frame, frames,
    )))
  }

  fn dimensions(image: &RenderImage, ix: usize) -> (i32, i32) {
    let size = image.size(ix);
    (size.width.0, size.height.0)
  }

  #[test]
  fn pictures_shrink_to_fit_and_keep_their_frames() {
    let shrunk = shrink(picture(400, 200, 3), 100);
    assert_eq!(shrunk.frame_count(), 3);
    for ix in 0..3 {
      assert_eq!(dimensions(&shrunk, ix), (100, 50));
      assert_eq!(Duration::from(shrunk.delay(ix)), Duration::from_millis(70));
    }
    assert_eq!(
      shrunk.as_bytes(0).map(|bytes| &bytes[..4]),
      Some(&COLOR.0[..])
    );
    // A very long picture keeps at least one pixel of its short side.
    assert_eq!(dimensions(&shrink(picture(2000, 2, 1), 100), 0), (100, 1));
  }

  #[test]
  fn small_pictures_are_kept() {
    let small = picture(80, 60, 1);
    assert_eq!(shrink(small.clone(), 100).id, small.id);
  }

  #[test]
  fn thumbnails_load_small_and_are_freed() {
    let mut cx = TestAppContext::single();
    let dir = tempfile::tempdir().expect("temp dir");
    // Pictures are stored without an extension.
    let path = Arc::<Path>::from(dir.path().join("picture"));
    // A 300 by 150 one-colour SVG needs no encoder.
    std::fs::write(
      &path,
      r#"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="150"><rect width="300" height="150" fill="red"/></svg>"#,
    )
    .expect("picture");
    let thumbnails = cx.update(|app| Thumbnails::new(100., app));
    let get = |cx: &mut TestAppContext| {
      cx.update(|app| {
        thumbnails.update(app, |this, cx| {
          this.side = 100;
          this.get(&path, thumbnails.entity_id(), cx)
        })
      })
    };
    assert!(get(&mut cx).is_none());
    cx.run_until_parked();
    let image = get(&mut cx).expect("loaded").expect("decoded");
    assert_eq!(dimensions(&image, 0), (100, 50));

    let image = Arc::downgrade(&{ image });
    cx.update(|app| thumbnails.update(app, |this, cx| this.clear(None, cx)));
    assert!(image.upgrade().is_none());
  }
}
