use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::form::{field, h_form};
use gpui_kit::component::input::{InputState, NumberInput};
use gpui_kit::component::{TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
  App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
  SharedString, Styled, TaskExt, WeakEntity, Window, WindowBounds, WindowDecorations, WindowKind,
  div, px, size,
};

use crate::actions;
use crate::error::Error;
use crate::session::Session;
use crate::types::{
  BoardSet, DEFAULT_UPDATE_INTERVAL, MAX_UPDATE_INTERVAL, MIN_UPDATE_INTERVAL, update_interval,
};

/// Dialog that changes the wait between two scheduled jobs of a board set, in seconds. An empty
/// input goes back to the default.
pub(crate) struct UpdateInterval {
  session: WeakEntity<Session>,
  board_set_id: i64,
  seconds_state: Entity<InputState>,
  error: Option<SharedString>,
}

impl UpdateInterval {
  const ID: &'static str = "update_interval";
  const SAVE_ID: &'static str = "update_interval-save";
  const CANCEL_ID: &'static str = "update_interval-cancel";

  pub(crate) fn open(session: WeakEntity<Session>, board_set_id: i64, app: &mut App) {
    // The board set held by the tree can be older than the stored interval.
    let board_set = session.read_with(app, |session, app| {
      Ok::<_, Error>(BoardSet::get(session.boards.read(app), board_set_id)?)
    });
    let board_set = match board_set {
      Ok(Ok(Some(board_set))) => board_set,
      Ok(Ok(None)) | Err(_) => return,
      Ok(Err(err)) => {
        eprintln!("UpdateInterval: failed reading board set: {err:#}");
        return;
      }
    };
    let seconds = board_set
      .attrs()
      .and_then(|attrs| attrs.update_interval_ms)
      .map(|_| update_interval(&board_set).as_secs().to_string())
      .unwrap_or_default();

    let mut opts = TitleBar::window_options();
    opts.window_decorations = Some(WindowDecorations::Client);
    opts.app_id = Some(Self::ID.to_string());
    opts.window_min_size = Some(size(px(320.), px(180.)));
    opts.window_bounds = Some(WindowBounds::centered(None, size(px(360.), px(200.)), app));
    opts.kind = WindowKind::Dialog;
    gpui_kit::open_window(opts, app, move |window, app| {
      app.new(|cx| {
        let seconds_state = cx.new(|cx| {
          InputState::new(window, cx)
            .placeholder(DEFAULT_UPDATE_INTERVAL.as_secs().to_string())
            .validate(|text, _| text.chars().all(|c| c.is_ascii_digit()))
            .step(1.)
            .min(MIN_UPDATE_INTERVAL.as_secs_f64())
            .max(MAX_UPDATE_INTERVAL.as_secs_f64())
            .default_value(seconds)
        });
        Self {
          session,
          board_set_id,
          seconds_state,
          error: None,
        }
      })
    })
    .detach_and_log_err(app);
  }

  fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Ok(update_interval_ms) = parse_seconds(&self.seconds_state.read(cx).value()) else {
      self.error = label!(self.session, cx, "update_interval-invalid").ok();
      cx.notify();
      return;
    };
    let saved = self.session.update(cx, |session, cx| {
      session.set_update_interval(self.board_set_id, update_interval_ms, cx)
    });
    match saved {
      Ok(Ok(())) => window.remove_window(),
      Ok(Err(err)) => {
        self.error = Some(SharedString::from(err.to_string()));
        cx.notify();
      }
      Err(err) => {
        self.error = Some(SharedString::from(err.to_string()));
        cx.notify();
      }
    }
  }
}

/// Milliseconds of an input in seconds. An empty input is `None`; one that is not a number or
/// outside the allowed range is an error.
fn parse_seconds(text: &str) -> Result<Option<i64>, ()> {
  let text = text.trim();
  if text.is_empty() {
    return Ok(None);
  }
  let seconds = text.parse::<u64>().map_err(|_| ())?;
  if !(MIN_UPDATE_INTERVAL.as_secs()..=MAX_UPDATE_INTERVAL.as_secs()).contains(&seconds) {
    return Err(());
  }
  i64::try_from(seconds * 1000).map(Some).map_err(|_| ())
}

impl Render for UpdateInterval {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let (title, seconds_label, save_label, cancel_label) = label!(
      self.session,
      cx,
      "update_interval-title",
      "update_interval-seconds",
      "save",
      "cancel"
    )
    .unwrap_or_default();
    v_flex()
      .id(Self::ID)
      .size_full()
      .child(TitleBar::new().child(title))
      .child(
        h_form()
          .p_2()
          .columns(1)
          .child(
            field()
              .label(seconds_label.clone())
              .child(NumberInput::new(&self.seconds_state).accessibility_label(seconds_label)),
          )
          .footer(
            field().label_indent(false).child(
              h_flex()
                .gap_2()
                .child(
                  Button::new(Self::SAVE_ID)
                    .flex_1()
                    .primary()
                    .child(save_label)
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                )
                .child(
                  Button::new(Self::CANCEL_ID)
                    .flex_1()
                    .ghost()
                    .child(cancel_label)
                    .on_click(|_, window, _| window.remove_window()),
                ),
            ),
          ),
      )
      .when_some(self.error.clone(), |this, error| {
        this.child(div().px_2().child(error))
      })
      .on_action(cx.listener(|_, _: &actions::Close, window, _| window.remove_window()))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn seconds_become_milliseconds() {
    assert_eq!(parse_seconds(""), Ok(None));
    assert_eq!(parse_seconds(" 30 "), Ok(Some(30_000)));
    assert_eq!(parse_seconds("86400"), Ok(Some(86_400_000)));
    for text in ["0", "86401", "-1", "1.5", "abc", "99999999999999999999"] {
      assert_eq!(parse_seconds(text), Err(()), "{text}");
    }
  }
}
