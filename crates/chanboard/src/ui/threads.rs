use std::fmt::Display;
use std::str::FromStr;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::table::{
  Column, ColumnSort, DataTable, TableDelegate, TableEvent, TableState,
};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
  App, AppContext, ClipboardItem, Context, Entity, InteractiveElement, IntoElement, ParentElement,
  Pixels, Render, SharedString, Styled, Subscription, Task, TextAlign, WeakEntity, Window, div,
};
use kanichan::{
  AttrsExpr, BoardId, QueryExpr, QueryOrder, SortDirection, ThreadField, ThreadTable,
};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::app::EMPTY;
use crate::error::Error;
use crate::events::{BoardEvent, StateEvent, ThreadEvent};
use crate::html::render_html_text;
use crate::labels::DateTimeFormat;
use crate::session::{HasWeakSession, Session};
use crate::types::{Board, BoardSet, Thread, ThreadAttrs, board_scheduled};
use crate::ui::header::Header;

pub(crate) struct ThreadsTable {
  session: WeakEntity<Session>,
  table_state: Entity<TableState<ThreadsDataTable>>,
  board: Option<Board>,
  /// Page of the loaded board.
  board_url: Option<String>,
  update_task: Option<Task<()>>,
  _selected_board_listener: Subscription,
  _table_event_listener: Subscription,
  _thread_event_listener: Subscription,
  _board_event_listener: Subscription,
}

impl ThreadsTable {
  const ID: &'static str = "threads_table";
  const REFRESH_ICON_ID: &'static str = "threads_table-refresh_icon";
  const COPY_LINK_ID: &'static str = "threads_table-copy_link";
  const OPEN_LINK_ID: &'static str = "threads_table-open_link";
  const SCHEDULE_ICON_ID: &'static str = "threads_table-schedule_icon";

  pub(crate) fn new(session: Entity<Session>, window: &mut Window, app: &mut App) -> Entity<Self> {
    app.new(|cx| {
      let table_state = cx.new(|cx| {
        TableState::new(
          ThreadsDataTable::new(session.clone(), window, cx),
          window,
          cx,
        )
        .row_selectable(true)
        .col_selectable(false)
        .cell_selectable(false) // probably we want to change this later
      });
      let _table_event_listener = cx.subscribe(
        &table_state,
        |threads_table: &mut Self, table_state, evt, cx| {
          match evt {
            TableEvent::DoubleClickedRow(row_ix) => {
              let thread = table_state.read_with(cx, move |this, _| {
                this.delegate().threads.get(*row_ix).cloned()
              });
              if let Some(thread) = thread {
                threads_table.update_state(cx, |state| {
                  state.selected_thread = Some(thread.into());
                });
              };
            }
            TableEvent::ColumnWidthsChanged(widths) => {
              threads_table.update_state(cx, |state| {
                for (index, width) in widths.iter().enumerate() {
                  if let Some((_, value)) = state.threads_columns.get_index_mut(index) {
                    *value = width.into();
                  }
                }
              });
            }
            TableEvent::MoveColumn(from_ix, to_ix) => {
              threads_table.update_state(cx, |state| {
                state.threads_columns.move_index(*from_ix, *to_ix);
              });
            }
            _ => {}
          };
        },
      );
      let _selected_board_listener = cx.subscribe(&session, |this, _, evt: &StateEvent, cx| {
        if let StateEvent::SelectedBoard(board_id) = evt
          && *board_id != this.board.as_ref().map(BoardId::from)
        {
          this.load(cx).expect("error loading board");
        }
      });
      let _thread_event_listener = cx.subscribe(&session, move |this, session, evt, cx| {
        if let Err(err) = this.handle_thread_event(session, evt, cx) {
          println!("failed handling event: {err}");
        };
      });
      let _board_event_listener = cx.subscribe(&session, |this, _, evt: &BoardEvent, cx| {
        if let BoardEvent::Updated(board_id) = evt
          && this.board.as_ref().map(BoardId::from).as_ref() == Some(board_id)
        {
          this.load(cx).expect("error loading board");
        }
      });
      let mut view = Self {
        session: session.downgrade(),
        table_state,
        board: None,
        board_url: None,
        update_task: None,
        _selected_board_listener,
        _table_event_listener,
        _thread_event_listener,
        _board_event_listener,
      };
      view.load(cx).expect("error loading board");
      view
    })
  }

  pub(crate) fn handle_thread_event(
    &mut self,
    _session: Entity<Session>,
    evt: &ThreadEvent,
    cx: &mut Context<Self>,
  ) -> Result<(), Error> {
    println!("ThreadsTable::handle_thread_event evt: {:?}", evt);
    let Some(board) = &self.board else {
      return Ok(());
    };
    match evt {
      ThreadEvent::Updated(thread_id) => {
        if thread_id.board_set_id() != board.board_set_id() || thread_id.board_id() != board.id() {
          return Ok(());
        }
        self.load(cx)
      }
      _ => Ok(()),
    }
  }

  pub(crate) fn load(&mut self, cx: &mut Context<Self>) -> Result<(), Error> {
    let selected_board_id = self
      .session
      .read_with(cx, |session, _| session.state().selected_board.clone())
      .expect("failed reading session");
    println!("ThreadsTable::load {:?}", selected_board_id);
    let (board, board_url) = match selected_board_id {
      Some(board_id) => self.session.read_with(cx, |session, cx| {
        let bcx = session.boards.read(cx);
        let board = Board::get(bcx, board_id.board_set_id(), board_id.id())?;
        let board_type =
          BoardSet::get(bcx, board_id.board_set_id())?.map(|board_set| board_set.board_type());
        let board_url = board
          .as_ref()
          .zip(board_type)
          .and_then(|(board, board_type)| board.url(board_type).ok());
        Ok::<_, Error>((board, board_url))
      })??,
      None => (None, None),
    };
    self.board = board;
    self.board_url = board_url;
    self
      .table_state
      .update(cx, |state, cx| -> Result<(), Error> {
        state.delegate_mut().load(cx)?;
        state.refresh(cx);
        cx.notify();
        Ok(())
      })?;
    cx.notify();
    Ok(())
  }

  pub(crate) fn start_update(&mut self, cx: &mut Context<Self>) {
    self.cancel_update(cx);
    let Some(board) = self.board.clone() else {
      return;
    };
    let task = cx.spawn(async move |this, cx| {
      println!("ThreadsTable::update: {:?}", board);
      let Ok(Ok(bcx)) = this.read_with(cx, |view, app| {
        view
          .session
          .read_with(app, |session, app| session.boards.read(app).clone())
      }) else {
        return;
      };
      let Ok(_threads) = board.update_threads::<ThreadAttrs, _, _>(&bcx).await else {
        return;
      };
      this
        .update(cx, |view, cx| {
          view.table_state.update(cx, |state, cx| {
            let _ = state.delegate_mut().load(cx);
            state.refresh(cx);
            cx.notify();
          });
        })
        .ok();
    });
    self.update_task = Some(task);
  }

  pub(crate) fn cancel_update(&mut self, cx: &mut Context<Self>) {
    if self.update_task.is_some() {
      self.update_task = None;
      cx.notify();
    }
  }

  pub(crate) fn render_header(
    &self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let title = match &self.board {
      Some(board) => SharedString::new(board.title()),
      None => self
        .session
        .read_with(cx, |session, cx| session.label("threads_table-title", cx))
        .expect("failed reading from session"),
    };
    let (open_label, copy_label, refresh_label, schedule_label) = label!(
      self.session,
      cx,
      "posts-open_link",
      "posts-copy_link",
      "refresh",
      "threads_table-schedule"
    )
    .unwrap_or((EMPTY, EMPTY, EMPTY, EMPTY));
    let board_url = self.board_url.clone();
    let board_id = self.board.as_ref().map(BoardId::from);
    let scheduled = self.board.as_ref().is_some_and(board_scheduled);
    Header::new(title)
      .right(
        Button::new(Self::COPY_LINK_ID)
          .ghost()
          .small()
          .icon(IconName::Copy)
          .tooltip(copy_label)
          .disabled(board_url.is_none())
          .when_some(board_url.clone(), |this, url| {
            this.on_click(move |_, _, app| {
              app.write_to_clipboard(ClipboardItem::new_string(url.clone()));
            })
          }),
      )
      .right(
        Button::new(Self::OPEN_LINK_ID)
          .ghost()
          .small()
          .icon(IconName::ExternalLink)
          .tooltip(open_label)
          .disabled(board_url.is_none())
          .when_some(board_url, |this, url| {
            this.on_click(move |_, _, app| app.open_url(&url))
          }),
      )
      .right(
        Button::new(Self::SCHEDULE_ICON_ID)
          .ghost()
          .small()
          .icon(if scheduled {
            Icon::new(IconName::Timer)
          } else {
            Icon::new(IconName::TimerOff).text_color(cx.theme().muted_foreground)
          })
          .tooltip(schedule_label)
          .disabled(board_id.is_none())
          .when_some(board_id, |this, board_id| {
            this.on_click(window.listener_for(&cx.entity(), move |this, _, _, cx| {
              if let Ok(Err(err)) = this.session.update(cx, |session, cx| {
                session.set_board_scheduled(board_id.clone(), !scheduled, cx)
              }) {
                eprintln!("ThreadsTable: failed scheduling board: {err:#}");
              }
            }))
          }),
      )
      .right(
        Button::new(Self::REFRESH_ICON_ID)
          .ghost()
          .small()
          .icon(IconName::RefreshCw)
          .tooltip(refresh_label)
          .disabled(self.board.is_none())
          .on_click(
            window.listener_for(&cx.entity(), |this, _evt, _window, cx| {
              this.start_update(cx);
              cx.stop_propagation();
            }),
          ),
      )
  }
}

impl HasWeakSession for ThreadsTable {
  #[inline(always)]
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

impl Render for ThreadsTable {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    v_flex()
      .id(Self::ID)
      .size_full()
      .min_h_0()
      .child(self.render_header(window, cx))
      .child(
        div().flex_1().min_h_0().w_full().child(
          DataTable::new(&self.table_state)
            .stripe(true)
            .bordered(false),
        ),
      )
  }
}

struct ThreadsDataTable {
  session: WeakEntity<Session>,
  threads: SmallVec<[Thread; 1000]>,
}

impl ThreadsDataTable {
  pub(crate) fn new(session: Entity<Session>, _window: &mut Window, _app: &mut App) -> Self {
    println!("ThreadsDataTable::new");
    Self {
      session: session.downgrade(),
      threads: SmallVec::new(),
    }
  }

  pub(crate) fn load(&mut self, cx: &mut Context<TableState<Self>>) -> Result<(), Error> {
    let Some(board) = self.selected_board(cx) else {
      println!("ThreadsDataTable::load no board");
      self.threads = SmallVec::new();
      cx.notify();
      return Ok(());
    };
    println!("ThreadsDataTable::load {:?}", board);
    let order = self
      .state_threads_sort_by(cx)
      .query_order(self.state_threads_sort_direction(cx))?;
    let expr = QueryExpr::field(ThreadField::BoardSetId)
      .eq(board.board_set_id())
      .and(QueryExpr::field(ThreadField::BoardId).eq(board.id()));
    let threads =
      self.read_board_context(cx, |bcx, _| Thread::query(bcx, Some(&expr), Some(&[order])))?;
    println!("ThreadsDataTable::load threads {}", threads.len());
    self.threads = threads.into();
    cx.notify();
    Ok(())
  }

  #[inline]
  fn datetime_medium(&self, epoch_ms: i64, cx: &App) -> SharedString {
    self
      .session
      .read_with(cx, |session, cx| {
        session.format_epoch_ms(DateTimeFormat::DateTimeMedium, epoch_ms, cx)
      })
      .unwrap_or(EMPTY)
  }

  #[inline]
  fn datetime_medium_optional(&self, epoch_ms: Option<i64>, cx: &App) -> SharedString {
    epoch_ms
      .map(|epoch_ms| self.datetime_medium(epoch_ms, cx))
      .unwrap_or(EMPTY)
  }
}

impl HasWeakSession for ThreadsDataTable {
  #[inline(always)]
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

impl TableDelegate for ThreadsDataTable {
  fn perform_sort(
    &mut self,
    col_ix: usize,
    sort: ColumnSort,
    _window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) {
    println!(
      "ThreadsDataTable::perform_sort col_ix: {} sort: {:?}",
      col_ix, sort
    );
    let sort_by = self
      .state_threads_column(col_ix, cx)
      .expect("index out of bound");
    let sort_direction = match sort {
      ColumnSort::Ascending => SortDirection::Asc,
      ColumnSort::Default | ColumnSort::Descending => SortDirection::Desc,
    };
    self.update_state(cx, |state| {
      state.threads_sort_by = sort_by;
      state.threads_sort_direction = sort_direction;
    });
    self.load(cx).expect("failed loading board")
  }

  fn columns_count(&self, cx: &App) -> usize {
    self.state_threads_columns_count(cx)
  }

  fn rows_count(&self, _cx: &App) -> usize {
    self.threads.len()
  }

  fn column(&self, col_ix: usize, cx: &App) -> Column {
    let col = self
      .state_threads_column(col_ix, cx)
      .expect("column not found");
    let width = self
      .state_threads_column_width(col_ix, cx)
      .map(Pixels::from)
      .expect("column not found");
    let title = label!(self.session, cx, format!("threads_column-{}", col.name()))
      .expect("failed loading label");
    let sort = if col == self.state_threads_sort_by(cx) {
      match self.state_threads_sort_direction(cx) {
        SortDirection::Asc => Some(ColumnSort::Ascending),
        SortDirection::Desc => Some(ColumnSort::Descending),
      }
    } else {
      Some(ColumnSort::Default)
    };
    Column {
      key: SharedString::new_static(col.name()),
      name: title,
      align: if col.right_aligned() {
        TextAlign::Right
      } else {
        TextAlign::Left
      },
      width,
      resizable: true,
      sort,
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
    let Some(thread) = self.threads.get(row_ix) else {
      return SharedString::new(format!("{row_ix}-{col_ix}")).into_any_element();
    };
    let col = self
      .state_threads_column(col_ix, cx)
      .expect("column not found");
    let content = match col {
      ThreadsColumns::Key => SharedString::new(thread.key()),
      ThreadsColumns::Title => thread
        .title()
        .map(render_html_text)
        .map(SharedString::new)
        .unwrap_or(EMPTY),
      ThreadsColumns::CreatedAt => self.datetime_medium(thread.created_at(), cx),
      ThreadsColumns::FetchedAt => self.datetime_medium(thread.fetched_at(), cx),
      ThreadsColumns::PostCount => thread
        .post_count()
        .as_ref()
        .map(ToString::to_string)
        .map(SharedString::new)
        .unwrap_or(EMPTY),
      ThreadsColumns::FetchedPostAt => self.datetime_medium_optional(thread.fetched_post_at(), cx),
      ThreadsColumns::FetchedPostCount => thread
        .fetched_post_count()
        .as_ref()
        .map(ToString::to_string)
        .map(SharedString::new)
        .unwrap_or(EMPTY),
      ThreadsColumns::Velocity => SharedString::new(format!("{:.2}", thread.velocity())),
      ThreadsColumns::IsDeleted => {
        SharedString::new_static(if thread.is_deleted() { "true" } else { "false" })
      }
      ThreadsColumns::IsStarred => {
        let starred = thread
          .attrs()
          .and_then(|attrs| attrs.is_starred)
          .unwrap_or(false);
        SharedString::new_static(if starred { "true" } else { "false" })
      }
      ThreadsColumns::IsScheduled => {
        let scheduled = thread
          .attrs()
          .and_then(|attrs| attrs.is_scheduled)
          .unwrap_or(false);
        SharedString::new_static(if scheduled { "true" } else { "false" })
      }
    };
    h_flex()
      .items_stretch()
      .when(col.right_aligned(), |this| this.justify_end())
      .child(content)
      .into_any_element()
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub(crate) enum ThreadsColumns {
  Key = 1,
  Title = 2,
  CreatedAt = 3,
  FetchedAt = 4,
  PostCount = 5,
  FetchedPostAt = 6,
  FetchedPostCount = 7,
  Velocity = 8,
  IsDeleted = 9,
  IsStarred = 10,
  IsScheduled = 11,
}

impl ThreadsColumns {
  const NAME_KEY: &'static str = "key";
  const NAME_TITLE: &'static str = "title";
  const NAME_CREATED_AT: &'static str = "created_at";
  const NAME_FETCHED_AT: &'static str = "fetched_at";
  const NAME_POST_COUNT: &'static str = "post_count";
  const NAME_FETCHED_POST_AT: &'static str = "fetched_post_at";
  const NAME_FETCHED_POST_COUNT: &'static str = "fetched_post_count";
  const NAME_VELOCITY: &'static str = "velocity";
  const NAME_IS_DELETED: &'static str = "is_deleted";
  const NAME_IS_STARRED: &'static str = "is_starred";
  const NAME_IS_SCHEDULED: &'static str = "is_scheduled";

  #[inline]
  pub(crate) const fn name(&self) -> &'static str {
    match self {
      Self::Key => Self::NAME_KEY,
      Self::Title => Self::NAME_TITLE,
      Self::CreatedAt => Self::NAME_CREATED_AT,
      Self::FetchedAt => Self::NAME_FETCHED_AT,
      Self::PostCount => Self::NAME_POST_COUNT,
      Self::FetchedPostAt => Self::NAME_FETCHED_POST_AT,
      Self::FetchedPostCount => Self::NAME_FETCHED_POST_COUNT,
      Self::Velocity => Self::NAME_VELOCITY,
      Self::IsDeleted => Self::NAME_IS_DELETED,
      Self::IsStarred => Self::NAME_IS_STARRED,
      Self::IsScheduled => Self::NAME_IS_SCHEDULED,
    }
  }

  #[inline]
  pub(crate) const fn key(&self) -> u8 {
    *self as u8
  }

  /// Whether the value is stored in the thread's attributes, under [`Self::name`].
  #[inline]
  pub(crate) const fn is_attrs(&self) -> bool {
    matches!(self, Self::IsStarred | Self::IsScheduled)
  }

  /// Orders threads by this column.
  pub(crate) fn query_order(
    self,
    direction: SortDirection,
  ) -> Result<QueryOrder<ThreadTable>, Error> {
    if self.is_attrs() {
      Ok(QueryOrder::attrs(AttrsExpr::key(self.name())?, direction))
    } else {
      Ok(QueryOrder::new(self.try_into()?, direction))
    }
  }

  #[inline]
  pub(crate) const fn right_aligned(&self) -> bool {
    !matches!(self, Self::Title)
  }
}

impl Display for ThreadsColumns {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str(self.name())
  }
}

impl FromStr for ThreadsColumns {
  type Err = Error;

  fn from_str(s: &str) -> Result<Self, Self::Err> {
    match s {
      Self::NAME_KEY => Ok(Self::Key),
      Self::NAME_TITLE => Ok(Self::Title),
      Self::NAME_CREATED_AT => Ok(Self::CreatedAt),
      Self::NAME_FETCHED_AT => Ok(Self::FetchedAt),
      Self::NAME_POST_COUNT => Ok(Self::PostCount),
      Self::NAME_FETCHED_POST_AT => Ok(Self::FetchedPostAt),
      Self::NAME_FETCHED_POST_COUNT => Ok(Self::FetchedPostCount),
      Self::NAME_VELOCITY => Ok(Self::Velocity),
      Self::NAME_IS_DELETED => Ok(Self::IsDeleted),
      Self::NAME_IS_STARRED => Ok(Self::IsStarred),
      Self::NAME_IS_SCHEDULED => Ok(Self::IsScheduled),
      _ => Err(Error::InvalidColumn),
    }
  }
}

impl TryFrom<ThreadsColumns> for ThreadField {
  type Error = Error;

  /// Columns stored in the thread's attributes have no field.
  fn try_from(value: ThreadsColumns) -> Result<Self, Self::Error> {
    match value {
      ThreadsColumns::Key => Ok(Self::Key),
      ThreadsColumns::Title => Ok(Self::Title),
      ThreadsColumns::CreatedAt => Ok(Self::CreatedAt),
      ThreadsColumns::FetchedAt => Ok(Self::FetchedAt),
      ThreadsColumns::PostCount => Ok(Self::PostCount),
      ThreadsColumns::FetchedPostAt => Ok(Self::FetchedPostAt),
      ThreadsColumns::FetchedPostCount => Ok(Self::FetchedPostCount),
      ThreadsColumns::Velocity => Ok(Self::Velocity),
      ThreadsColumns::IsDeleted => Ok(Self::IsDeleted),
      ThreadsColumns::IsStarred | ThreadsColumns::IsScheduled => Err(Error::InvalidColumn),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn columns_order_by_their_field_or_attribute() {
    let direction = SortDirection::Desc;
    for (column, field) in [
      (ThreadsColumns::Key, ThreadField::Key),
      (ThreadsColumns::Title, ThreadField::Title),
      (ThreadsColumns::CreatedAt, ThreadField::CreatedAt),
      (ThreadsColumns::FetchedAt, ThreadField::FetchedAt),
      (ThreadsColumns::PostCount, ThreadField::PostCount),
      (ThreadsColumns::FetchedPostAt, ThreadField::FetchedPostAt),
      (
        ThreadsColumns::FetchedPostCount,
        ThreadField::FetchedPostCount,
      ),
      (ThreadsColumns::Velocity, ThreadField::Velocity),
      (ThreadsColumns::IsDeleted, ThreadField::IsDeleted),
    ] {
      assert!(!column.is_attrs());
      assert_eq!(
        column.query_order(direction).unwrap(),
        QueryOrder::new(field, direction)
      );
    }
    for (column, key) in [
      (ThreadsColumns::IsStarred, "is_starred"),
      (ThreadsColumns::IsScheduled, "is_scheduled"),
    ] {
      assert!(column.is_attrs());
      assert_eq!(
        column.query_order(direction).unwrap(),
        QueryOrder::attrs(AttrsExpr::key(key).unwrap(), direction)
      );
      assert_eq!(key.parse::<ThreadsColumns>().unwrap(), column);
    }
  }
}
