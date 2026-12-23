use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::form::{field, h_form};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
  App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
  SharedString, Styled, TaskExt, WeakEntity, Window, WindowBounds, WindowDecorations, WindowKind,
  div, px, size,
};

use crate::actions;
use crate::session::{HasWeakSession, Session};
use crate::types::BoardSet;

/// Dialog that renames a board set.
pub(crate) struct RenameBoardSet {
  session: WeakEntity<Session>,
  board_set: BoardSet,
  name_state: Entity<InputState>,
  error: Option<SharedString>,
}

impl RenameBoardSet {
  const ID: &'static str = "rename_board_set";
  const RENAME_ID: &'static str = "rename_board_set-rename";
  const CANCEL_ID: &'static str = "rename_board_set-cancel";

  pub(crate) fn open(session: WeakEntity<Session>, board_set: BoardSet, app: &mut App) {
    let mut opts = TitleBar::window_options();
    opts.window_decorations = Some(WindowDecorations::Client);
    opts.app_id = Some(Self::ID.to_string());
    opts.window_min_size = Some(size(px(320.), px(180.)));
    opts.window_bounds = Some(WindowBounds::centered(None, size(px(360.), px(200.)), app));
    opts.kind = WindowKind::Dialog;
    gpui_kit::open_window(opts, app, move |window, app| {
      app.new(|cx| {
        let name_state =
          cx.new(|cx| InputState::new(window, cx).default_value(board_set.title().to_string()));
        Self {
          session,
          board_set,
          name_state,
          error: None,
        }
      })
    })
    .detach_and_log_err(app);
  }

  fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let name = self.name_state.read(cx).value().trim().to_string();
    if name.is_empty() {
      self.error = label!(self.session, cx, "rename_board_set-empty").ok();
      cx.notify();
      return;
    }
    let renamed = self.session.update(cx, |session, cx| {
      let boards = session.boards.read(cx).clone();
      self.board_set.rename(&boards, name)
    });
    match renamed {
      Ok(Ok(board_set)) => {
        let board_set_id = board_set.id();
        self.board_set = board_set;
        self.update_session(cx, |session, cx| {
          session.updated_board_set(board_set_id, cx);
        });
        window.remove_window();
      }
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

impl HasWeakSession for RenameBoardSet {
  #[inline(always)]
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

impl Render for RenameBoardSet {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let (title, name_label, rename_label, cancel_label) = label!(
      self.session,
      cx,
      "rename_board_set-title",
      "import_boards-name",
      "boards_tree-rename",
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
              .label(name_label)
              .child(Input::new(&self.name_state)),
          )
          .footer(
            field().label_indent(false).child(
              h_flex()
                .gap_2()
                .child(
                  Button::new(Self::RENAME_ID)
                    .flex_1()
                    .primary()
                    .child(rename_label)
                    .on_click(cx.listener(|this, _, window, cx| this.rename(window, cx))),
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
