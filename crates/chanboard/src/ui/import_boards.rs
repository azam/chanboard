use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::form::{field, h_form};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{IndexPath, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
  App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
  SharedString, Styled, Subscription, TaskExt, WeakEntity, Window, WindowBounds, WindowDecorations,
  WindowKind, div, px, size,
};
use kanichan::{BoardType, ImportType};

use crate::actions;
use crate::session::{HasWeakSession, Session};
use crate::types::BoardSet;

/// Default menu URL for each import type.
fn default_url(import_type: ImportType) -> &'static str {
  match import_type {
    ImportType::BbsMenu => "https://menu.5ch.io/bbsmenu.html",
  }
}

/// Board type a board set gets from its import type.
fn board_type(import_type: ImportType) -> BoardType {
  match import_type {
    ImportType::BbsMenu => BoardType::Giko,
  }
}

/// Dialog that imports boards into a new board set, or again into an existing one.
pub(crate) struct ImportBoards {
  session: WeakEntity<Session>,
  /// Board set being updated; `None` creates a new one.
  board_set: Option<BoardSet>,
  name_state: Entity<InputState>,
  import_types: Vec<(ImportType, SharedString)>,
  import_type_state: Entity<SelectState<Vec<SharedString>>>,
  url_state: Entity<InputState>,
  importing: bool,
  error: Option<SharedString>,
  _import_type_listener: Subscription,
}

impl ImportBoards {
  const ID: &'static str = "import_boards";
  const IMPORT_ID: &'static str = "import_boards-import";
  const CANCEL_ID: &'static str = "import_boards-cancel";

  pub(crate) fn open(session: WeakEntity<Session>, board_set: Option<BoardSet>, app: &mut App) {
    let mut opts = TitleBar::window_options();
    opts.window_decorations = Some(WindowDecorations::Client);
    opts.app_id = Some(Self::ID.to_string());
    opts.window_min_size = Some(size(px(360.), px(320.)));
    opts.window_bounds = Some(WindowBounds::centered(None, size(px(420.), px(360.)), app));
    opts.kind = WindowKind::Dialog;
    gpui_kit::open_window(opts, app, move |window, app| {
      app.new(|cx| Self::new(session, board_set, window, cx))
    })
    .detach_and_log_err(app);
  }

  fn new(
    session: WeakEntity<Session>,
    board_set: Option<BoardSet>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let name_state = cx.new(|cx| {
      let state = InputState::new(window, cx);
      match &board_set {
        Some(board_set) => state.default_value(board_set.title().to_string()),
        None => state,
      }
    });
    let bbsmenu = label!(session, cx, "import_type-bbsmenu").unwrap_or_default();
    let import_types = vec![(ImportType::BbsMenu, bbsmenu)];
    let import_type_state = cx.new(|cx| {
      SelectState::new(
        import_types
          .iter()
          .map(|(_, label)| label.clone())
          .collect(),
        Some(IndexPath::new(0)),
        window,
        cx,
      )
      .searchable(false)
    });
    let url_state =
      cx.new(|cx| InputState::new(window, cx).default_value(default_url(ImportType::BbsMenu)));
    // A different import type brings its own default URL.
    let _import_type_listener = cx.subscribe_in(
      &import_type_state,
      window,
      |this, _, _: &SelectEvent<Vec<SharedString>>, window, cx| {
        if let Some(import_type) = this.selected_import_type(cx) {
          let url = default_url(import_type);
          this
            .url_state
            .update(cx, |state, cx| state.set_value(url, window, cx));
        }
      },
    );
    Self {
      session,
      board_set,
      name_state,
      import_types,
      import_type_state,
      url_state,
      importing: false,
      error: None,
      _import_type_listener,
    }
  }

  fn selected_import_type(&self, cx: &App) -> Option<ImportType> {
    self
      .import_type_state
      .read(cx)
      .selected_index(cx)
      .and_then(|index| self.import_types.get(index.row))
      .map(|(import_type, _)| *import_type)
  }

  fn start_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let name = self.name_state.read(cx).value().trim().to_string();
    let url = self.url_state.read(cx).value().trim().to_string();
    let Some(import_type) = self.selected_import_type(cx) else {
      return;
    };
    if (self.board_set.is_none() && name.is_empty()) || url.is_empty() {
      return;
    }
    let boards = self
      .session
      .read_with(cx, |session, cx| session.boards.read(cx).clone());
    let Ok(boards) = boards else {
      return;
    };
    let existing = self.board_set.clone();
    self.importing = true;
    self.error = None;
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
      let result = async {
        let board_set = match existing {
          Some(board_set) => board_set,
          None => {
            let position = BoardSet::query(&boards, None, None)?
              .iter()
              .map(BoardSet::position)
              .max()
              .map_or(0, |max| max + 1);
            BoardSet::create(&boards, position, board_type(import_type), None, name, None)?
          }
        };
        let board_set_id = board_set.id();
        board_set.import(&boards, import_type, url).await?;
        Ok::<_, kanichan::Error>(board_set_id)
      }
      .await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.importing = false;
        match result {
          Ok(board_set_id) => {
            this.update_session(cx, |session, cx| {
              session.updated_board_set(board_set_id, cx);
            });
            window.remove_window();
          }
          Err(err) => {
            this.error = Some(SharedString::from(err.to_string()));
            cx.notify();
          }
        }
      });
    })
    .detach();
  }

  fn render_form(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
    let (name_label, import_type_label, url_label, import_label, cancel_label, title) = label!(
      self.session,
      cx,
      "import_boards-name",
      "import_boards-import_type",
      "import_boards-url",
      "import_boards-import",
      "cancel",
      "import_boards-title"
    )
    .unwrap_or_default();
    let _ = title;
    let updating = self.board_set.is_some();
    h_form()
      .p_2()
      .columns(1)
      .child(
        field()
          .label(name_label)
          .child(Input::new(&self.name_state).disabled(updating)),
      )
      .child(
        field()
          .label(import_type_label)
          .child(Select::new(&self.import_type_state)),
      )
      .child(field().label(url_label).child(Input::new(&self.url_state)))
      .footer(
        field().label_indent(false).child(
          h_flex()
            .gap_2()
            .child(
              Button::new(Self::IMPORT_ID)
                .flex_1()
                .primary()
                .loading(self.importing)
                .child(import_label)
                .on_click(cx.listener(|this, _, window, cx| this.start_import(window, cx))),
            )
            .child(
              Button::new(Self::CANCEL_ID)
                .flex_1()
                .ghost()
                .child(cancel_label)
                .on_click(|_, window, _| window.remove_window()),
            ),
        ),
      )
  }
}

impl HasWeakSession for ImportBoards {
  #[inline(always)]
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

impl Render for ImportBoards {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let title = label!(self.session, cx, "import_boards-title").unwrap_or_default();
    v_flex()
      .id(Self::ID)
      .size_full()
      .child(TitleBar::new().child(title))
      .child(self.render_form(cx))
      .when_some(self.error.clone(), |this, error| {
        this.child(div().px_2().child(error))
      })
      .on_action(cx.listener(|_, _: &actions::Close, window, _| window.remove_window()))
  }
}
