use std::str::FromStr;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::form::{field, h_form};
use gpui_kit::component::input::{Input, InputState, NumberInput};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::select::{SearchableVec, Select, SelectState};
use gpui_kit::component::{Icon, IndexPath, Sizable, TitleBar, h_flex, v_flex};
use gpui_kit::{
  AnyWindowHandle, App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
  ParentElement, Render, SharedString, Styled, Task, WeakEntity, Window, WindowBounds,
  WindowDecorations, WindowKind, div, px, size,
};
use icu::locale::Locale;
use jiff::tz::TimeZone;
use unic_langid::LanguageIdentifier;

use crate::actions;
use crate::config::{Config, LinkDetection, ThumbnailSize};
use crate::http::USER_AGENT_DEFAULT;
use crate::labels::{AVAILABLE_LANGS, AVAILABLE_LOCALES, lang_local_name, locale_local_name};
use crate::session::{HasWeakSession, Session};
use crate::theme::ColorScheme;

pub(crate) struct Settings {
  session: WeakEntity<Session>,
  focus: FocusHandle,
  langs: Vec<(LanguageIdentifier, SharedString)>,
  lang_state: Entity<SelectState<Vec<SharedString>>>,
  locales: Vec<(Locale, SharedString)>,
  locale_state: Entity<SelectState<Vec<SharedString>>>,
  time_zones: Vec<(TimeZone, SharedString)>,
  time_zone_state: Entity<SelectState<SearchableVec<SharedString>>>,
  post_font_state: Entity<SelectState<SearchableVec<SharedString>>>,
  color_schemes: Vec<(ColorScheme, SharedString)>,
  color_scheme_state: Entity<SelectState<Vec<SharedString>>>,
  link_detections: Vec<(LinkDetection, SharedString)>,
  link_detection_state: Entity<SelectState<Vec<SharedString>>>,
  thumbnail_sizes: Vec<(ThumbnailSize, SharedString)>,
  thumbnail_size_state: Entity<SelectState<Vec<SharedString>>>,
  image_user_agent_state: Entity<InputState>,
  threads_reload_interval_state: Entity<InputState>,
}

impl Settings {
  const ID: &'static str = "settings";
  const FORM_FIELDS_ID: &'static str = "settings-form_fields";
  const FOOTER_ID: &'static str = "settings-footer";
  const SAVE_ID: &'static str = "settings-save";
  const CANCEL_ID: &'static str = "settings-cancel";
  const FIELD_LABEL_WIDTH: f32 = 200.;
  const PARENT_RATIO: f32 = 0.75;
  const MIN_WIDTH: f32 = 360.;
  const MIN_HEIGHT: f32 = 640.;

  pub(crate) fn new(
    session: WeakEntity<Session>,
    window: &mut Window,
    cx: &mut App,
  ) -> Entity<Self> {
    let langs = Self::enumerate_langs(&session, cx);
    let lang_idx = session
      .read_with(cx, |session, _| {
        session
          .config()
          .lang
          .as_deref()
          .map(LanguageIdentifier::from_str)
          .and_then(Result::ok)
          .and_then(|value| langs.iter().position(|(id, _)| id == &value))
          .map(IndexPath::new)
      })
      .expect("failed reading session");
    let lang_state = cx.new(|cx| {
      SelectState::new(
        langs
          .iter()
          .map(|(_, l)| l)
          .cloned()
          .collect::<Vec<SharedString>>(),
        lang_idx,
        window,
        cx,
      )
      .searchable(false)
    });
    let locales = Self::enumerate_locales(&session, cx);
    let locale_idx = session
      .read_with(cx, |session, _| {
        session
          .config()
          .locale
          .clone()
          .as_deref()
          .map(Locale::from_str)
          .and_then(Result::ok)
          .and_then(|value| locales.iter().position(|(id, _)| id == &value))
          .map(IndexPath::new)
      })
      .expect("failed reading session");
    let locale_state = cx.new(|cx| {
      SelectState::new(
        locales
          .iter()
          .map(|(_, l)| l)
          .cloned()
          .collect::<Vec<SharedString>>(),
        locale_idx,
        window,
        cx,
      )
      .searchable(false)
    });
    let time_zones = Self::enumerate_time_zones(&session, cx);
    let time_zone_idx = session
      .read_with(cx, |session, _| {
        session
          .config()
          .time_zone
          .clone()
          .and_then(|value| time_zones.iter().position(|(id, _)| id == &value))
          .map(IndexPath::new)
      })
      .expect("failed reading session");
    let time_zone_state = cx.new(|cx| {
      SelectState::new(
        SearchableVec::new(
          time_zones
            .iter()
            .map(|(_, l)| l)
            .cloned()
            .collect::<Vec<SharedString>>(),
        ),
        time_zone_idx,
        window,
        cx,
      )
      .searchable(true)
    });
    let fonts = Self::enumerate_fonts(&session, cx);
    let post_font_idx = session
      .read_with(cx, |session, _| {
        session
          .config()
          .post_font
          .clone()
          .and_then(|value| fonts.iter().position(|font_name| font_name == &value))
          .map(IndexPath::new)
      })
      .expect("failed reading session");
    let post_font_state = cx.new(|cx| {
      SelectState::new(SearchableVec::new(fonts), post_font_idx, window, cx).searchable(true)
    });
    let color_schemes = Self::enumerate_color_schemes(&session, cx);
    let color_scheme_idx = session
      .read_with(cx, |session, _| {
        session
          .config()
          .color_scheme
          .clone()
          .and_then(|value| color_schemes.iter().position(|(id, _)| id == &value))
          .map(IndexPath::new)
      })
      .expect("failed reading session");
    let color_scheme_state = cx.new(|cx| {
      SelectState::new(
        color_schemes
          .iter()
          .map(|(_, l)| l)
          .cloned()
          .collect::<Vec<SharedString>>(),
        color_scheme_idx,
        window,
        cx,
      )
      .searchable(false)
    });
    let link_detections = Self::enumerate_link_detections(&session, cx);
    let link_detection_idx = session
      .read_with(cx, |session, _| {
        session
          .config()
          .link_detection
          .and_then(|value| link_detections.iter().position(|(id, _)| id == &value))
          .map(IndexPath::new)
      })
      .expect("failed reading session");
    let link_detection_state = cx.new(|cx| {
      SelectState::new(
        link_detections
          .iter()
          .map(|(_, l)| l)
          .cloned()
          .collect::<Vec<SharedString>>(),
        link_detection_idx,
        window,
        cx,
      )
      .searchable(false)
    });
    let image_user_agent = session
      .read_with(cx, |session, _| session.config().image_user_agent.clone())
      .ok()
      .flatten();
    let image_user_agent_state = cx.new(|cx| {
      let state = InputState::new(window, cx).placeholder(USER_AGENT_DEFAULT);
      match image_user_agent {
        Some(value) => state.default_value(value),
        None => state,
      }
    });
    let thumbnail_sizes = Self::enumerate_thumbnail_sizes(&session, cx);
    let thumbnail_size_idx = session
      .read_with(cx, |session, _| {
        session
          .config()
          .thumbnail_size
          .and_then(|value| thumbnail_sizes.iter().position(|(id, _)| id == &value))
          .map(IndexPath::new)
      })
      .expect("failed reading session");
    let thumbnail_size_state = cx.new(|cx| {
      SelectState::new(
        thumbnail_sizes
          .iter()
          .map(|(_, l)| l)
          .cloned()
          .collect::<Vec<SharedString>>(),
        thumbnail_size_idx,
        window,
        cx,
      )
      .searchable(false)
    });
    let threads_reload_interval_secs = session
      .read_with(cx, |session, _| {
        session.config().threads_reload_interval_secs
      })
      .ok()
      .flatten();
    let threads_reload_interval_state = cx.new(|cx| {
      let state = InputState::new(window, cx)
        .placeholder(Config::DEFAULT_THREADS_RELOAD_INTERVAL_SECS.to_string())
        .validate(|text, _| {
          let text = text.trim();
          if text.is_empty() {
            return true;
          }
          let Ok(value) = u64::from_str(text) else {
            return false;
          };
          value <= Config::MAX_THREADS_RELOAD_INTERVAL_SECS
        })
        .step(1.)
        .min(0.)
        .max(Config::MAX_THREADS_RELOAD_INTERVAL_SECS as f64);
      match threads_reload_interval_secs {
        Some(value) => state.default_value(value.to_string()),
        None => state,
      }
    });
    let focus = cx.focus_handle();
    focus.focus(window, cx);
    cx.new(|_| Self {
      session,
      focus,
      langs,
      lang_state,
      locales,
      locale_state,
      time_zones,
      time_zone_state,
      post_font_state,
      color_schemes,
      color_scheme_state,
      link_detections,
      link_detection_state,
      thumbnail_sizes,
      thumbnail_size_state,
      image_user_agent_state,
      threads_reload_interval_state,
    })
  }

  fn enumerate_thumbnail_sizes(
    session: &WeakEntity<Session>,
    cx: &mut App,
  ) -> Vec<(ThumbnailSize, SharedString)> {
    let (small_title, medium_title, large_title) = label!(
      session,
      cx,
      "thumbnail_size-small",
      "thumbnail_size-medium",
      "thumbnail_size-large"
    );
    vec![
      (ThumbnailSize::Small, small_title),
      (ThumbnailSize::Medium, medium_title),
      (ThumbnailSize::Large, large_title),
    ]
  }

  fn enumerate_link_detections(
    session: &WeakEntity<Session>,
    cx: &mut App,
  ) -> Vec<(LinkDetection, SharedString)> {
    let (strict_title, lenient_title, loose_title, none_title) = label!(
      session,
      cx,
      "link_detection-strict",
      "link_detection-lenient",
      "link_detection-loose",
      "link_detection-none"
    );
    vec![
      (LinkDetection::Strict, strict_title),
      (LinkDetection::Lenient, lenient_title),
      (LinkDetection::Loose, loose_title),
      (LinkDetection::None, none_title),
    ]
  }

  fn enumerate_color_schemes(
    session: &WeakEntity<Session>,
    cx: &mut App,
  ) -> Vec<(ColorScheme, SharedString)> {
    let (light_title, dark_title) = label!(session, cx, "color_scheme-light", "color_scheme-dark");
    vec![
      (ColorScheme::Light, light_title),
      (ColorScheme::Dark, dark_title),
    ]
  }

  fn enumerate_langs(
    _session: &WeakEntity<Session>,
    _cx: &mut App,
  ) -> Vec<(LanguageIdentifier, SharedString)> {
    AVAILABLE_LANGS
      .iter()
      .map(|lang| (lang.clone(), lang_local_name(lang)))
      .collect()
  }

  fn enumerate_locales(
    _session: &WeakEntity<Session>,
    _cx: &mut App,
  ) -> Vec<(Locale, SharedString)> {
    AVAILABLE_LOCALES
      .iter()
      .map(|locale| (locale.clone(), locale_local_name(locale)))
      .collect()
  }

  fn enumerate_time_zones(
    _session: &WeakEntity<Session>,
    _cx: &mut App,
  ) -> Vec<(TimeZone, SharedString)> {
    jiff::tz::db()
      .available()
      .filter_map(|tzid| {
        TimeZone::get(tzid.as_str()).ok().and_then(|tz| {
          let tz_clone = tz.clone();
          if let Some(iana_name) = tz_clone
            .primary_iana_name()
            .or_else(|| tz_clone.iana_name())
          {
            Some((tz, SharedString::from(iana_name)))
          } else {
            None
          }
        })
      })
      .collect()
  }

  fn enumerate_fonts(_session: &WeakEntity<Session>, cx: &mut App) -> Vec<SharedString> {
    cx.text_system()
      .all_font_names()
      .iter()
      .map(SharedString::new)
      .collect()
  }

  pub(crate) fn open(
    session: &Entity<Session>,
    window: &mut Window,
    app: &mut App,
  ) -> Task<Result<(AnyWindowHandle, Entity<Settings>), anyhow::Error>> {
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
    gpui_kit::open_window(opts, app, {
      let session = session.downgrade();
      move |window, app| Self::new(session, window, app)
    })
  }

  fn render_form_fields(
    &mut self,
    _window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let threads_reload_interval_secs =
      parse_interval_secs(&self.threads_reload_interval_state.read(cx).value());
    let threads_reload_interval_label = if threads_reload_interval_secs == Some(0) {
      "threads_reload_interval-disabled"
    } else {
      "threads_reload_interval"
    };
    let (
      default_label,
      _select_label,
      display_label,
      lang_label,
      locale_label,
      time_zone_label,
      post_font_label,
      color_scheme_label,
      link_detection_label,
      thumbnail_size_label,
      image_user_agent_label,
      threads_reload_interval_label,
    ) = label!(
      self.session,
      cx,
      "default",
      "placeholder-select",
      "settings-display-title",
      "language",
      "locale",
      "time_zone",
      "post_font",
      "color_scheme",
      "link_detection",
      "thumbnail_size",
      "image_user_agent",
      threads_reload_interval_label
    );
    h_form()
      .p_2()
      .columns(1)
      .label_width(px(Self::FIELD_LABEL_WIDTH))
      .child(field().label(display_label))
      .child(
        field().label(color_scheme_label).child(
          Select::new(&self.color_scheme_state)
            .cleanable(true)
            .placeholder(default_label.clone()),
        ),
      )
      .child(
        field().label(link_detection_label).child(
          Select::new(&self.link_detection_state)
            .cleanable(true)
            .placeholder(default_label.clone()),
        ),
      )
      .child(
        field().label(thumbnail_size_label).child(
          Select::new(&self.thumbnail_size_state)
            .cleanable(true)
            .placeholder(default_label.clone()),
        ),
      )
      .child(
        field()
          .label(image_user_agent_label)
          .child(Input::new(&self.image_user_agent_state).cleanable(true)),
      )
      .child(
        field().label(threads_reload_interval_label.clone()).child(
          NumberInput::new(&self.threads_reload_interval_state)
            .accessibility_label(threads_reload_interval_label)
            .suffix(
              // NOTE: NumberInput do have cleanable. This is copied over from clear_button.rs and Input
              Button::new("clean")
                .icon(Icon::new(IconName::Close))
                .ghost()
                .xsmall()
                .text()
                .tab_stop(false)
                .on_click({
                  let input_state = self.threads_reload_interval_state.clone();
                  move |_, window, cx| {
                    input_state.update(cx, |input_state, cx| {
                      input_state.clean(window, cx);
                    });
                  }
                })
                .accessibility_label(default_label.clone()),
            ),
        ),
      )
      .child(
        field().label(lang_label).child(
          Select::new(&self.lang_state)
            .cleanable(true)
            .placeholder(default_label.clone()),
        ),
      )
      .child(
        field().label(locale_label).child(
          Select::new(&self.locale_state)
            .cleanable(true)
            .placeholder(default_label.clone()),
        ),
      )
      .child(
        field().label(time_zone_label).child(
          Select::new(&self.time_zone_state)
            .cleanable(true)
            .placeholder(default_label.clone())
            .highlight_matches(true),
        ),
      )
      .child(
        field().label(post_font_label).child(
          Select::new(&self.post_font_state)
            .cleanable(true)
            .placeholder(default_label.clone())
            .highlight_matches(true),
        ),
      )
  }

  fn render_footer(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let (save_label, cancel_label) = label!(self.session, cx, "save", "cancel");
    h_flex()
      .p_2()
      .gap_2()
      .child(
        Button::new(Self::SAVE_ID)
          .flex_1()
          .primary()
          .child(save_label)
          .on_click(cx.listener(|this, _, window, cx| {
            let lang = this
              .lang_state
              .read(cx)
              .selected_index(cx)
              .and_then(|idx| this.langs.get(idx.row))
              .map(|(id, _)| id.to_string());
            let locale = this
              .locale_state
              .read(cx)
              .selected_index(cx)
              .and_then(|idx| this.locales.get(idx.row))
              .map(|(id, _)| id.to_string());
            let time_zone = this
              .time_zone_state
              .read(cx)
              .selected_index(cx)
              .and_then(|idx| this.time_zones.get(idx.row))
              .map(|(id, _)| id)
              .cloned();
            let post_font = this
              .post_font_state
              .read(cx)
              .selected_value()
              .map(SharedString::to_string);
            let color_scheme = this
              .color_scheme_state
              .read(cx)
              .selected_index(cx)
              .and_then(|idx| this.color_schemes.get(idx.row))
              .map(|(id, _)| id.clone());
            let link_detection = this
              .link_detection_state
              .read(cx)
              .selected_index(cx)
              .and_then(|idx| this.link_detections.get(idx.row))
              .map(|(id, _)| *id);
            let thumbnail_size = this
              .thumbnail_size_state
              .read(cx)
              .selected_index(cx)
              .and_then(|idx| this.thumbnail_sizes.get(idx.row))
              .map(|(id, _)| *id);
            let image_user_agent = this.image_user_agent_state.read(cx).value();
            let image_user_agent =
              Some(image_user_agent.trim().to_string()).filter(|value| !value.is_empty());
            let threads_reload_interval_secs =
              parse_interval_secs(&this.threads_reload_interval_state.read(cx).value());
            this.update_config(cx, |config| {
              config.lang = lang;
              config.locale = locale;
              config.time_zone = time_zone;
              config.post_font = post_font;
              config.color_scheme = color_scheme;
              config.link_detection = link_detection;
              config.thumbnail_size = thumbnail_size;
              config.image_user_agent = image_user_agent;
              config.threads_reload_interval_secs = threads_reload_interval_secs;
            });
            window.remove_window();
          })),
      )
      .child(
        Button::new(Self::CANCEL_ID)
          .flex_1()
          .ghost()
          .child(cancel_label)
          .on_click(cx.listener(|_, _, window, _| {
            window.remove_window();
          })),
      )
  }
}

impl HasWeakSession for Settings {
  #[inline(always)]
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

impl Render for Settings {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let title = label!(self.session, cx, "settings-title");
    v_flex()
      .id(Self::ID)
      .track_focus(&self.focus)
      .key_context(Self::ID)
      .size_full()
      .child(TitleBar::new().child(title))
      .child(
        v_flex()
          .flex_1()
          .min_h_0()
          .child(
            div()
              .id(Self::FORM_FIELDS_ID)
              .flex_1()
              .min_h_0()
              .overflow_y_scrollbar()
              .child(self.render_form_fields(window, cx)),
          )
          .child(self.render_footer(window, cx)),
      )
      .on_action(cx.listener(|_, _: &actions::Close, window, _| window.remove_window()))
  }
}

/// Seconds of an input. An empty input is `None`, which stands for the default.
fn parse_interval_secs(text: &str) -> Option<u64> {
  let interval_secs = text.trim().parse::<u64>().ok()?;
  Some(interval_secs.min(Config::MAX_THREADS_RELOAD_INTERVAL_SECS))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_interval_is_read_from_the_input() {
    for (text, expected) in [
      ("", None),
      ("0", Some(0)),
      ("00", Some(0)),
      (" 25 ", Some(25)),
      ("99999", Some(Config::MAX_THREADS_RELOAD_INTERVAL_SECS)),
    ] {
      assert_eq!(parse_interval_secs(text), expected, "{text}");
    }
  }
}
