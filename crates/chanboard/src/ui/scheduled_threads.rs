use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{Sizable, TitleBar, v_flex};
use gpui_kit::{
  App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
  SharedString, Styled, Subscription, Task, WeakEntity, Window, WindowBounds, WindowDecorations,
  WindowKind, div, px, size,
};
use kanichan::{AttrsExpr, QueryExpr, QueryOrder, ThreadField, ThreadId, ThreadTable};

use crate::actions;
use crate::app::EMPTY;
use crate::error::Error;
use crate::events::ThreadEvent;
use crate::html::render_html_text;
use crate::labels::DateTimeFormat;
use crate::session::{HasWeakSession, Session};
use crate::types::{Board, BoardSet, Thread};

/// One scheduled thread, with the names of its board set and board.
struct ScheduledThread {
  id: ThreadId,
  board_set: SharedString,
  board: SharedString,
  created_at: i64,
  title: SharedString,
}

/// A window listing every thread whose posts are updated on a schedule.
pub(crate) struct ScheduledThreads {
  session: WeakEntity<Session>,
  table: Entity<TableState<ScheduledThreadsTable>>,
  _thread_event_listener: Subscription,
}

impl ScheduledThreads {
  const ID: &'static str = "scheduled_threads";

  pub(crate) fn new(session: Entity<Session>, window: &mut Window, cx: &mut App) -> Entity<Self> {
    cx.new(|cx| {
      let table = cx.new(|cx| {
        TableState::new(
          ScheduledThreadsTable::new(session.downgrade(), cx),
          window,
          cx,
        )
        .row_selectable(false)
        .col_selectable(false)
        .cell_selectable(false)
      });
      // Threads scheduled or unscheduled elsewhere change the list.
      let _thread_event_listener = cx.subscribe(&session, {
        let table = table.clone();
        move |_, _, evt: &ThreadEvent, cx| {
          if let ThreadEvent::Updated(_) = evt {
            table.update(cx, |state, cx| {
              state.delegate_mut().load(cx);
              state.refresh(cx);
            });
          }
        }
      });
      Self {
        session: session.downgrade(),
        table,
        _thread_event_listener,
      }
    })
  }

  pub(crate) fn open(
    session: &Entity<Session>,
    _window: &mut Window,
    app: &mut App,
  ) -> Task<Result<(gpui_kit::AnyWindowHandle, Entity<Self>), anyhow::Error>> {
    let mut opts = TitleBar::window_options();
    opts.window_decorations = Some(WindowDecorations::Client);
    opts.app_id = Some(Self::ID.to_string());
    opts.window_min_size = Some(size(px(480.), px(320.)));
    opts.window_bounds = Some(WindowBounds::centered(None, size(px(720.), px(480.)), app));
    opts.kind = WindowKind::Dialog;
    gpui_kit::open_window(opts, app, {
      let session = session.clone();
      move |window, app| Self::new(session, window, app)
    })
  }
}

impl HasWeakSession for ScheduledThreads {
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

impl Render for ScheduledThreads {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let title = label!(self.session, cx, "scheduled_threads-title").unwrap_or(EMPTY);
    v_flex()
      .id(Self::ID)
      .size_full()
      .min_h_0()
      .child(TitleBar::new().child(title))
      .child(
        div()
          .flex_1()
          .min_h_0()
          .w_full()
          .child(DataTable::new(&self.table).stripe(true).bordered(false)),
      )
      .on_action(cx.listener(|_, _: &actions::Close, window, _| window.remove_window()))
  }
}

struct ScheduledThreadsTable {
  session: WeakEntity<Session>,
  rows: Vec<ScheduledThread>,
}

impl ScheduledThreadsTable {
  const COLUMN_COUNT: usize = 5;
  const REMOVE_ID: &'static str = "scheduled_threads-remove";

  fn new(session: WeakEntity<Session>, cx: &mut App) -> Self {
    let mut table = Self {
      session,
      rows: Vec::new(),
    };
    table.load(cx);
    table
  }

  /// Reads every thread with `is_scheduled` set, archived or not.
  fn load(&mut self, cx: &mut App) {
    let loaded = self.read_board_context(cx, |bcx, _| -> Result<Vec<ScheduledThread>, Error> {
      let is_scheduled = QueryExpr::<ThreadTable>::attrs(AttrsExpr::key("is_scheduled")?.eq(true));
      let threads = Thread::query(
        bcx,
        Some(&is_scheduled),
        Some(&[
          QueryOrder::asc(ThreadField::BoardSetId),
          QueryOrder::asc(ThreadField::BoardId),
          QueryOrder::asc(ThreadField::CreatedAt),
        ]),
      )?;
      let mut rows = Vec::with_capacity(threads.len());
      for thread in &threads {
        let board_set = BoardSet::get(bcx, thread.board_set_id())?
          .map(|board_set| SharedString::new(board_set.title()))
          .unwrap_or(EMPTY);
        let board = Board::get(bcx, thread.board_set_id(), thread.board_id())?
          .map(|board| SharedString::new(board.title()))
          .unwrap_or(EMPTY);
        rows.push(ScheduledThread {
          id: thread.into(),
          board_set,
          board,
          created_at: thread.created_at(),
          title: thread
            .title()
            .map(render_html_text)
            .map(SharedString::new)
            .unwrap_or(EMPTY),
        });
      }
      Ok(rows)
    });
    match loaded {
      Ok(rows) => self.rows = rows,
      Err(err) => eprintln!("ScheduledThreads: failed loading threads: {err:#}"),
    }
  }

  /// Removes `is_scheduled` from the thread. The emitted thread event reloads this table.
  fn remove(&mut self, id: ThreadId, cx: &mut App) {
    let result = self.update_session(cx, |session, cx| {
      let bcx = session.boards.read(cx);
      let thread = Thread::get(bcx, id.board_set_id(), id.board_id(), id.id())?
        .ok_or(kanichan::Error::ThreadNotFound)?;
      let mut attrs = thread.attrs().copied().unwrap_or_default();
      attrs.is_scheduled = None;
      Thread::set_attrs(bcx, id.board_set_id(), id.board_id(), id.id(), Some(attrs))?;
      session.updated_thread(id, cx);
      Ok::<_, Error>(())
    });
    if let Err(err) = result {
      eprintln!("ScheduledThreads: failed removing the schedule: {err:#}");
    }
  }
}

impl HasWeakSession for ScheduledThreadsTable {
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

impl TableDelegate for ScheduledThreadsTable {
  fn columns_count(&self, _cx: &App) -> usize {
    Self::COLUMN_COUNT
  }

  fn rows_count(&self, _cx: &App) -> usize {
    self.rows.len()
  }

  fn column(&self, col_ix: usize, cx: &App) -> Column {
    let (key, label, width) = match col_ix {
      0 => ("board_set", "scheduled_threads-board_set", 140.),
      1 => ("board", "scheduled_threads-board", 140.),
      2 => ("created_at", "scheduled_threads-created_at", 150.),
      3 => ("title", "scheduled_threads-thread", 240.),
      4 => ("remove", "scheduled_threads-remove", 24.),
      _ => panic!("invalid index"),
    };
    let name = label!(self.session, cx, label).unwrap_or(EMPTY);
    Column {
      key: SharedString::new_static(key),
      name,
      width: px(width),
      resizable: col_ix < Self::COLUMN_COUNT - 1,
      ..Default::default()
    }
  }

  fn render_td(
    &mut self,
    row_ix: usize,
    col_ix: usize,
    _window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) -> impl IntoElement {
    let Some(row) = self.rows.get(row_ix) else {
      return div().into_any_element();
    };
    match col_ix {
      0 => div().child(row.board_set.clone()).into_any_element(),
      1 => div().child(row.board.clone()).into_any_element(),
      2 => {
        let created_at = self
          .session
          .read_with(cx, |session, cx| {
            session.format_epoch_ms(DateTimeFormat::DateTimeMedium, row.created_at, cx)
          })
          .unwrap_or(EMPTY);
        div().child(created_at).into_any_element()
      }
      3 => div().child(row.title.clone()).into_any_element(),
      _ => {
        let id = row.id.clone();
        let tooltip = label!(self.session, cx, "scheduled_threads-remove").unwrap_or(EMPTY);
        Button::new((Self::REMOVE_ID, row_ix))
          .ghost()
          .xsmall()
          .icon(IconName::Trash)
          .tooltip(tooltip)
          .on_click(cx.listener(move |state, _, _, cx| {
            state.delegate_mut().remove(id.clone(), cx);
          }))
          .into_any_element()
      }
    }
  }
}
