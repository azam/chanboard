use std::fmt::Display;
use std::rc::Rc;
use std::str::FromStr;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::input::InputState;
use gpui_kit::base::{StepAction, StyledExt, TimePrecision};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::date_picker::{DatePicker, DatePickerEvent, DatePickerState, DateTime};
use gpui_kit::component::input::{Input, InputEvent, NumberInput};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::table::{
  Column, ColumnSort, DataTable, TableDelegate, TableEvent, TableState,
};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, SelectionKey, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
  AnyElement, App, AppContext, AsyncApp, ClipboardItem, Context, Entity, InteractiveElement,
  IntoElement, ParentElement, Pixels, Render, SharedString, Styled, Subscription, Task, TextAlign,
  WeakEntity, Window, div,
};
use jiff::Timestamp;
use kanichan::{
  AttrsExpr, BoardId, QueryExpr, QueryOrder, SortDirection, ThreadField, ThreadTable,
};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::app::{EMPTY, EMPTY_STRING};
use crate::error::Error;
use crate::events::{ConfigEvent, StateEvent};
use crate::html::render_html_text;
use crate::labels::DateTimeFormat;
use crate::session::{HasWeakSession, Session};
use crate::types::{Board, Thread, ThreadAttrs, board_scheduled};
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
  _config_listener: Subscription,
  reload_interval_secs: u64,
  /// `None` when the interval is 0.
  reload_task: Option<Task<()>>,
  // Filter
  title_state: Entity<InputState>,
  velocity_start_state: Entity<InputState>,
  velocity_end_state: Entity<InputState>,
  post_count_start_state: Entity<InputState>,
  post_count_end_state: Entity<InputState>,
  fetched_post_count_start_state: Entity<InputState>,
  fetched_post_count_end_state: Entity<InputState>,
  created_at_start_state: Entity<DatePickerState>,
  created_at_end_state: Entity<DatePickerState>,
  fetched_at_start_state: Entity<DatePickerState>,
  fetched_at_end_state: Entity<DatePickerState>,
  fetched_post_at_start_state: Entity<DatePickerState>,
  fetched_post_at_end_state: Entity<DatePickerState>,
  _title_state_listener: Subscription,
  _velocity_start_state_listener: Subscription,
  _velocity_end_state_listener: Subscription,
  _post_count_start_state_listener: Subscription,
  _post_count_end_state_listener: Subscription,
  _fetched_post_count_start_state_listener: Subscription,
  _fetched_post_count_end_state_listener: Subscription,
  _created_at_start_state_listener: Subscription,
  _created_at_end_state_listener: Subscription,
  _fetched_at_start_state_listener: Subscription,
  _fetched_at_end_state_listener: Subscription,
  _fetched_post_at_start_state_listener: Subscription,
  _fetched_post_at_end_state_listener: Subscription,
}

impl ThreadsTable {
  const ID: &'static str = "threads_table";
  const FILTER_ID: &'static str = "threads_table-filter";
  const REFRESH_ICON_ID: &'static str = "threads_table-refresh_icon";
  const COPY_LINK_ID: &'static str = "threads_table-copy_link";
  const OPEN_LINK_ID: &'static str = "threads_table-open_link";
  const SCHEDULE_ICON_ID: &'static str = "threads_table-schedule_icon";
  const FILTER_ICON_ID: &'static str = "threads_table-filter_icon";
  const COLUMNS_ICON_ID: &'static str = "threads_table-column_icon";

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
      let _config_listener = cx.subscribe(&session, |this, _, ConfigEvent::Updated, cx| {
        this.follow_reload_interval(cx);
      });

      // Filter
      let filter = session.read(cx).state().threads_filter.clone();
      let placeholder_not_set_label = label!(session.clone(), cx, "placeholder-not_set",);

      fn u64_range_state(
        session: &Entity<Session>,
        start_getter: impl Fn(&ThreadsFilter) -> Option<u64> + 'static,
        start_setter: impl Fn(&mut ThreadsFilter, Option<u64>) + 'static,
        end_getter: impl Fn(&ThreadsFilter) -> Option<u64> + 'static,
        end_setter: impl Fn(&mut ThreadsFilter, Option<u64>) + 'static,
        window: &mut Window,
        cx: &mut Context<'_, ThreadsTable>,
      ) -> (
        Entity<InputState>,
        Entity<InputState>,
        Subscription,
        Subscription,
      ) {
        let placeholder = label!(session, cx, "placeholder-not_set");
        let filter = session.read(cx).state().threads_filter.clone();
        let start_default = start_getter(&filter);
        let end_default = end_getter(&filter);
        fn shared_string_to_optional_u64(value: SharedString) -> Option<u64> {
          (!value.is_empty())
            .then(|| value)
            .as_deref()
            .map(str::parse::<u64>)
            .and_then(Result::ok)
        }
        let start_state = cx.new(|cx| {
          InputState::new(window, cx)
            .min(0.)
            .step(1.)
            .step_by(|value, action, _cx| match action {
              StepAction::Increment => {
                if value < 20.0 {
                  1.0
                } else if value < 200.0 {
                  10.0
                } else {
                  100.0
                }
              }
              StepAction::Decrement => {
                if value <= 20.0 {
                  1.0
                } else if value < 200.0 {
                  10.0
                } else {
                  100.0
                }
              }
            })
            .placeholder(placeholder.clone())
            .default_value(
              start_default
                .as_ref()
                .map(u64::to_string)
                .unwrap_or(EMPTY_STRING),
            )
        });
        let end_state = cx.new(|cx| {
          InputState::new(window, cx)
            .min(0.)
            .step(1.)
            .step_by(|value, action, _cx| match action {
              StepAction::Increment => {
                if value < 20.0 {
                  1.0
                } else if value < 200.0 {
                  10.0
                } else {
                  100.0
                }
              }
              StepAction::Decrement => {
                if value <= 20.0 {
                  1.0
                } else if value < 200.0 {
                  10.0
                } else {
                  100.0
                }
              }
            })
            .placeholder(placeholder.clone())
            .default_value(
              end_default
                .as_ref()
                .map(u64::to_string)
                .unwrap_or(EMPTY_STRING),
            )
        });
        let start_listener = cx.subscribe_in(
          &start_state,
          window,
          move |this, input_state, evt, _, cx| {
            let InputEvent::Change = evt else {
              return;
            };
            let value = input_state.read(cx).value();
            let value = shared_string_to_optional_u64(value.clone());
            let filter = &mut this.get_filter(cx);
            if start_getter(filter) != value {
              start_setter(filter, value);
              this.set_filter(filter.clone(), cx);
            }
          },
        );
        let end_listener =
          cx.subscribe_in(&end_state, window, move |this, input_state, evt, _, cx| {
            let InputEvent::Change = evt else {
              return;
            };
            let value = input_state.read(cx).value();
            let value = shared_string_to_optional_u64(value.clone());
            let filter = &mut this.get_filter(cx);
            if end_getter(filter) != value {
              end_setter(filter, value);
              this.set_filter(filter.clone(), cx);
            }
          });
        (start_state, end_state, start_listener, end_listener)
      }

      fn f64_range_state(
        session: &Entity<Session>,
        start_getter: impl Fn(&ThreadsFilter) -> Option<f64> + 'static,
        start_setter: impl Fn(&mut ThreadsFilter, Option<f64>) + 'static,
        end_getter: impl Fn(&ThreadsFilter) -> Option<f64> + 'static,
        end_setter: impl Fn(&mut ThreadsFilter, Option<f64>) + 'static,
        window: &mut Window,
        cx: &mut Context<'_, ThreadsTable>,
      ) -> (
        Entity<InputState>,
        Entity<InputState>,
        Subscription,
        Subscription,
      ) {
        let placeholder = label!(session, cx, "placeholder-not_set");
        let filter = session.read(cx).state().threads_filter.clone();
        let start_default = start_getter(&filter);
        let end_default = end_getter(&filter);
        fn shared_string_to_optional_f64(value: SharedString) -> Option<f64> {
          (!value.is_empty())
            .then(|| value)
            .as_deref()
            .map(str::parse::<f64>)
            .and_then(Result::ok)
        }
        let start_state = cx.new(|cx| {
          InputState::new(window, cx)
            .min(0.)
            .step(1.)
            .step_by(|value, action, _cx| match action {
              StepAction::Increment => {
                if value < 20.0 {
                  1.0
                } else if value < 200.0 {
                  10.0
                } else {
                  100.0
                }
              }
              StepAction::Decrement => {
                if value <= 20.0 {
                  1.0
                } else if value < 200.0 {
                  10.0
                } else {
                  100.0
                }
              }
            })
            .placeholder(placeholder.clone())
            .default_value(
              start_default
                .as_ref()
                .map(f64::to_string)
                .unwrap_or(EMPTY_STRING),
            )
        });
        let end_state = cx.new(|cx| {
          InputState::new(window, cx)
            .min(0.)
            .step(1.)
            .step_by(|value, action, _cx| match action {
              StepAction::Increment => {
                if value < 20.0 {
                  1.0
                } else if value < 200.0 {
                  10.0
                } else {
                  100.0
                }
              }
              StepAction::Decrement => {
                if value <= 20.0 {
                  1.0
                } else if value < 200.0 {
                  10.0
                } else {
                  100.0
                }
              }
            })
            .placeholder(placeholder.clone())
            .default_value(
              end_default
                .as_ref()
                .map(f64::to_string)
                .unwrap_or(EMPTY_STRING),
            )
        });
        let start_listener = cx.subscribe_in(
          &start_state,
          window,
          move |this, input_state, evt, _, cx| {
            let InputEvent::Change = evt else {
              return;
            };
            let value = input_state.read(cx).value();
            let value = shared_string_to_optional_f64(value.clone());
            let filter = &mut this.get_filter(cx);
            if start_getter(filter) != value {
              start_setter(filter, value);
              this.set_filter(filter.clone(), cx);
            }
          },
        );
        let end_listener =
          cx.subscribe_in(&end_state, window, move |this, input_state, evt, _, cx| {
            let InputEvent::Change = evt else {
              return;
            };
            let value = input_state.read(cx).value();
            let value = shared_string_to_optional_f64(value.clone());
            let filter = &mut this.get_filter(cx);
            if end_getter(filter) != value {
              end_setter(filter, value);
              this.set_filter(filter.clone(), cx);
            }
          });
        (start_state, end_state, start_listener, end_listener)
      }

      fn datetime_range_state(
        session: &Entity<Session>,
        start_getter: impl Fn(&ThreadsFilter) -> Option<i64> + 'static,
        start_setter: impl Fn(&mut ThreadsFilter, Option<i64>) + 'static,
        end_getter: impl Fn(&ThreadsFilter) -> Option<i64> + 'static,
        end_setter: impl Fn(&mut ThreadsFilter, Option<i64>) + 'static,
        window: &mut Window,
        cx: &mut Context<'_, ThreadsTable>,
      ) -> (
        Entity<DatePickerState>,
        Entity<DatePickerState>,
        Subscription,
        Subscription,
      ) {
        let time_zone = session.read(cx).config().resolve_time_zone();
        let filter = session.read(cx).state().threads_filter.clone();
        let gpui_datetime_formatter = Rc::new(
          session
            .read(cx)
            .labels
            .read(cx)
            .date_picker_formatter(&time_zone),
        );
        let start_state = cx.new({
          let time_zone = time_zone.clone();
          |cx| {
            let mut state = DatePickerState::new(window, cx)
              .date_formatter({
                let fmt = gpui_datetime_formatter.clone();
                move |value| fmt(value)
              })
              .time_zone(time_zone.clone())
              .time_precision(TimePrecision::Minute)
              .default_time(jiff::civil::time(0, 0, 0, 0));
            match start_getter(&filter) {
              Some(value) => {
                let Ok(ts) = Timestamp::from_millisecond(value) else {
                  return state;
                };
                let dt = ts.to_zoned_datetime(time_zone).datetime();
                state.set_date_time(dt, window, cx);
                state
              }
              None => state,
            }
          }
        });
        let end_state = cx.new({
          let time_zone = time_zone.clone();
          |cx| {
            let mut state = DatePickerState::new(window, cx)
              .date_formatter({
                let fmt = gpui_datetime_formatter.clone();
                move |value| fmt(value)
              })
              .time_zone(time_zone.clone())
              .time_precision(TimePrecision::Minute)
              .default_time(jiff::civil::time(0, 0, 0, 0));
            match end_getter(&filter) {
              Some(value) => {
                let Ok(ts) = Timestamp::from_millisecond(value) else {
                  return state;
                };
                let dt = ts.to_zoned_datetime(time_zone).datetime();
                state.set_date_time(dt, window, cx);
                state
              }
              None => state,
            }
          }
        });
        let start_listener = cx.subscribe_in(&start_state, window, {
          let time_zone = time_zone.clone();
          move |this, _, DatePickerEvent::Change(value): &DatePickerEvent, _, cx| {
            let DateTime::Single(value) = value else {
              return;
            };
            let filter = &mut this.get_filter(cx);
            let Some(value) = value else {
              start_setter(filter, None);
              this.set_filter(filter.clone(), cx);
              return;
            };
            let value = match time_zone.to_ambiguous_timestamp(*value).compatible() {
              Ok(value) => value,
              Err(err) => {
                eprintln!("failed due to ambiguous timestamp: {err}");
                return;
              }
            };
            start_setter(filter, Some(value.as_millisecond()));
            this.set_filter(filter.clone(), cx);
          }
        });
        let end_listener = cx.subscribe_in(&end_state, window, {
          let time_zone = time_zone.clone();
          move |this, _, DatePickerEvent::Change(value): &DatePickerEvent, _, cx| {
            let DateTime::Single(value) = value else {
              return;
            };
            let filter = &mut this.get_filter(cx);
            let Some(value) = value else {
              end_setter(filter, None);
              this.set_filter(filter.clone(), cx);
              return;
            };
            let value = match time_zone.to_ambiguous_timestamp(*value).compatible() {
              Ok(value) => value,
              Err(err) => {
                eprintln!("failed due to ambiguous timestamp: {err}");
                return;
              }
            };
            end_setter(filter, Some(value.as_millisecond()));
            this.set_filter(filter.clone(), cx);
          }
        });
        (start_state, end_state, start_listener, end_listener)
      }

      let title_state = cx.new(|cx| {
        InputState::new(window, cx)
          .placeholder(placeholder_not_set_label)
          .default_value(filter.title.unwrap_or(EMPTY_STRING))
      });
      let _title_state_listener = cx.subscribe_in(
        &title_state,
        window,
        |this, input_state, evt: &InputEvent, _, cx| match evt {
          InputEvent::Change => {
            let value = input_state.read(cx).value().to_string();
            let value = (!value.is_empty()).then(|| value);
            let filter = &mut this.get_filter(cx);
            if filter.title != value {
              filter.title = value;
              this.set_filter(filter.clone(), cx);
            }
          }
          _ => {}
        },
      );
      let (
        velocity_start_state,
        velocity_end_state,
        _velocity_start_state_listener,
        _velocity_end_state_listener,
      ) = f64_range_state(
        &session,
        ThreadsFilter::velocity_start,
        ThreadsFilter::set_velocity_start,
        ThreadsFilter::velocity_end,
        ThreadsFilter::set_velocity_end,
        window,
        cx,
      );
      let (
        post_count_start_state,
        post_count_end_state,
        _post_count_start_state_listener,
        _post_count_end_state_listener,
      ) = u64_range_state(
        &session,
        ThreadsFilter::post_count_start,
        ThreadsFilter::set_post_count_start,
        ThreadsFilter::post_count_end,
        ThreadsFilter::set_post_count_end,
        window,
        cx,
      );
      let (
        fetched_post_count_start_state,
        fetched_post_count_end_state,
        _fetched_post_count_start_state_listener,
        _fetched_post_count_end_state_listener,
      ) = u64_range_state(
        &session,
        ThreadsFilter::fetched_post_count_start,
        ThreadsFilter::set_fetched_post_count_start,
        ThreadsFilter::fetched_post_count_end,
        ThreadsFilter::set_fetched_post_count_end,
        window,
        cx,
      );
      let (
        created_at_start_state,
        created_at_end_state,
        _created_at_start_state_listener,
        _created_at_end_state_listener,
      ) = datetime_range_state(
        &session,
        ThreadsFilter::created_at_start,
        ThreadsFilter::set_created_at_start,
        ThreadsFilter::created_at_end,
        ThreadsFilter::set_created_at_end,
        window,
        cx,
      );
      let (
        fetched_at_start_state,
        fetched_at_end_state,
        _fetched_at_start_state_listener,
        _fetched_at_end_state_listener,
      ) = datetime_range_state(
        &session,
        ThreadsFilter::fetched_at_start,
        ThreadsFilter::set_fetched_at_start,
        ThreadsFilter::fetched_at_end,
        ThreadsFilter::set_fetched_at_end,
        window,
        cx,
      );
      let (
        fetched_post_at_start_state,
        fetched_post_at_end_state,
        _fetched_post_at_start_state_listener,
        _fetched_post_at_end_state_listener,
      ) = datetime_range_state(
        &session,
        ThreadsFilter::fetched_post_at_start,
        ThreadsFilter::set_fetched_post_at_start,
        ThreadsFilter::fetched_post_at_end,
        ThreadsFilter::set_fetched_post_at_end,
        window,
        cx,
      );

      let mut this = Self {
        session: session.downgrade(),
        table_state,
        board: None,
        board_url: None,
        update_task: None,
        _selected_board_listener,
        _table_event_listener,
        _config_listener,
        reload_interval_secs: 0,
        reload_task: None,
        // Filter
        title_state,
        velocity_start_state,
        velocity_end_state,
        post_count_start_state,
        post_count_end_state,
        fetched_post_count_start_state,
        fetched_post_count_end_state,
        created_at_start_state,
        created_at_end_state,
        fetched_at_start_state,
        fetched_at_end_state,
        fetched_post_at_start_state,
        fetched_post_at_end_state,
        _title_state_listener,
        _velocity_start_state_listener,
        _velocity_end_state_listener,
        _post_count_start_state_listener,
        _post_count_end_state_listener,
        _fetched_post_count_start_state_listener,
        _fetched_post_count_end_state_listener,
        _created_at_start_state_listener,
        _created_at_end_state_listener,
        _fetched_at_start_state_listener,
        _fetched_at_end_state_listener,
        _fetched_post_at_start_state_listener,
        _fetched_post_at_end_state_listener,
      };
      this.load(cx).expect("error loading board");
      this.follow_reload_interval(cx);
      this
    })
  }

  /// Starts the reload loop again when the interval of the config changed. An interval of 0 only
  /// stops it.
  fn follow_reload_interval(&mut self, cx: &mut Context<Self>) {
    let interval_secs = self.read_config(cx, |config, _| {
      config.resolve_threads_reload_interval_secs()
    });
    if interval_secs == self.reload_interval_secs {
      return;
    }
    self.reload_interval_secs = interval_secs;
    self.reload_task = (interval_secs > 0).then(|| {
      let interval = Duration::from_secs(interval_secs);
      cx.spawn(async move |this, cx| Self::run_reload_loop(this, interval, cx).await)
    });
  }

  /// Reloads the view at every `interval`, whatever is updated in between.
  async fn run_reload_loop(this: WeakEntity<Self>, interval: Duration, cx: &mut AsyncApp) {
    loop {
      cx.background_executor().timer(interval).await;
      let refreshed = this.update(cx, |view, cx| {
        // A reload rebuilds the columns, which would undo a resize that has not ended.
        if cx.has_active_drag() {
          return;
        }
        if let Err(err) = view.load(cx) {
          eprintln!("ThreadsTable: failed refreshing: {err:#}");
        }
      });
      if refreshed.is_err() {
        return;
      }
    }
  }

  /// Reads the selected board and its threads from the store.
  pub(crate) fn load(&mut self, cx: &mut Context<Self>) -> Result<(), Error> {
    self.load_board(cx)?;
    self
      .table_state
      .update(cx, |state, cx| -> Result<(), Error> {
        state.delegate_mut().load(cx)?;
        state.refresh(cx);
        cx.notify();
        Ok(())
      })
  }

  /// Reads the selected board, which the header shows, from the store.
  fn load_board(&mut self, cx: &mut Context<Self>) -> Result<(), Error> {
    let selected_board_id = self
      .session
      .read_with(cx, |session, _| session.state().selected_board.clone())
      .expect("failed reading session");
    let (board, board_url) = match selected_board_id {
      Some(board_id) => self.session.read_with(cx, |session, cx| {
        let bcx = session.boards.read(cx);
        let board = Board::get(bcx, board_id.board_set_id(), board_id.id())?;
        let board_url = board
          .as_ref()
          .and_then(|board| board.url(board.board_type()).ok());
        Ok::<_, Error>((board, board_url))
      })??,
      None => (None, None),
    };
    self.board = board;
    self.board_url = board_url;
    cx.notify();
    Ok(())
  }

  pub(crate) fn start_update(&mut self, cx: &mut Context<Self>) {
    self.cancel_update(cx);
    let Some(board) = self.board.clone() else {
      return;
    };
    let task = cx.spawn(async move |this, cx| {
      println!("ThreadsTable::start_update task: {:?}", board);
      let Ok(Ok(bcx)) = this.read_with(cx, |view, app| {
        view
          .session
          .read_with(app, |session, app| session.boards.read(app).clone())
      }) else {
        return;
      };
      let Ok(threads) = board.update_threads::<ThreadAttrs, _, _>(&bcx).await else {
        return;
      };
      let board_id = BoardId::from(&board);
      this
        .update(cx, |view, cx| {
          if threads.is_some() {
            view.update_session(cx, |session, cx| session.updated_board(board_id, cx));
          }
          // The reload loop shows the threads. Without it nothing else would.
          if view.reload_task.is_none()
            && let Err(err) = view.load(cx)
          {
            eprintln!("ThreadsTable: failed refreshing: {err:#}");
          }
        })
        .ok();
    });
    self.update_task = Some(task);
  }

  /// Stores the schedule of the board, and shows it without waiting for the next reload.
  fn set_scheduled(
    &mut self,
    board_id: BoardId,
    is_scheduled: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), Error> {
    self.update_session(cx, |session, cx| {
      session.set_board_scheduled(board_id, is_scheduled, cx)
    })?;
    self.load_board(cx)
  }

  pub(crate) fn cancel_update(&mut self, cx: &mut Context<Self>) {
    if self.update_task.is_some() {
      self.update_task = None;
      cx.notify();
    }
  }

  fn filter_opened(&self, cx: &impl AppContext) -> bool {
    self.read_state(cx, |state, _| state.threads_filter_opened)
  }

  fn set_filter_opened(&mut self, value: bool, cx: &mut impl AppContext) {
    self.update_state(cx, |state| {
      state.threads_filter_opened = value;
    });
  }

  fn get_filter(&self, cx: &Context<Self>) -> ThreadsFilter {
    self.read_state(cx, |state, _| state.threads_filter.clone())
  }

  fn set_filter(&mut self, threads_filter: ThreadsFilter, cx: &mut Context<Self>) {
    self.update_state(cx, |state| {
      state.threads_filter = threads_filter;
    });
    if let Err(err) = self.filter_changed(cx) {
      eprintln!("failed signalling filter change: {err}");
    }
  }

  fn filter_changed(&mut self, cx: &mut Context<Self>) -> Result<(), Error> {
    // TODO: Use ThrottledExecutor
    self
      .table_state
      .update(cx, |state, cx| -> Result<(), Error> {
        state.delegate_mut().load(cx)?;
        state.refresh(cx);
        cx.notify();
        Ok(())
      })
  }

  fn render_filter(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let (
      placeholder_label,
      title_label,
      velocity_label,
      post_count_label,
      fetched_post_count_label,
      created_at_label,
      fetched_at_label,
      fetched_post_at_label,
    ) = label!(
      self.session,
      cx,
      "placeholder-not_set",
      "threads_column-title",
      "threads_column-velocity",
      "threads_column-post_count",
      "threads_column-fetched_post_count",
      "threads_filter-created_at_range",
      "threads_filter-fetched_at_range",
      "threads_filter-fetched_post_at_range"
    );

    // NOTE: Manually creating layout instead of using gpui Form, because number input don't have cleanable

    fn label_text(label: SharedString) -> impl IntoElement {
      div()
        .text_sm()
        .font_medium()
        .overflow_x_hidden()
        .child(label)
    }

    fn text_field(label: SharedString, state: &Entity<InputState>) -> impl IntoElement {
      let elem = Input::new(state)
        .cleanable(true)
        .prefix(Icon::new(IconName::Search).xsmall());
      v_flex().w_full().child(label_text(label)).child(elem)
    }

    fn number_range_field(
      label: SharedString,
      start_state: &Entity<InputState>,
      end_state: &Entity<InputState>,
    ) -> impl IntoElement {
      let start = NumberInput::new(start_state).accessibility_label(label.clone());
      let end = NumberInput::new(end_state).accessibility_label(label.clone());
      v_flex()
        .w_full()
        .child(
          h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .child(label_text(label.clone()))
            // TODO: rethink the id
            .child(
              Button::new(label.clone())
                .icon(Icon::new(IconName::Close))
                .ghost()
                .xsmall()
                .on_click({
                  let start_state = start_state.clone();
                  let end_state = end_state.clone();
                  move |_, window, cx| {
                    start_state.update(cx, |state, cx| {
                      state.clean(window, cx);
                    });
                    end_state.update(cx, |state, cx| {
                      state.clean(window, cx);
                    });
                  }
                }),
            ),
        )
        .child(
          div()
            .flex()
            .flex_row()
            .w_full()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(start))
            .child(div().flex_none().child(IconName::ChevronsLeftRightEllipsis))
            .child(div().flex_1().min_w_0().child(end)),
        )
    }

    fn datetime_range_field(
      label: SharedString,
      placeholder: SharedString,
      start_state: &Entity<DatePickerState>,
      end_state: &Entity<DatePickerState>,
    ) -> impl IntoElement {
      let start = DatePicker::new(start_state)
        .appearance(true)
        .cleanable(true)
        .placeholder(placeholder.clone())
        .accessibility_label(label.clone());
      let end = DatePicker::new(end_state)
        .appearance(true)
        .cleanable(true)
        .placeholder(placeholder.clone())
        .accessibility_label(label.clone());
      v_flex().w_full().child(label_text(label.clone())).child(
        div()
          .flex()
          .flex_row()
          .w_full()
          .items_center()
          .gap_2() // optional spacing around the icon
          .child(div().flex_1().min_w_0().child(start))
          .child(div().flex_none().child(IconName::ChevronsLeftRightEllipsis))
          .child(div().flex_1().min_w_0().child(end)),
      )
    }

    fn field_row(left: impl IntoElement, right: impl IntoElement) -> impl IntoElement {
      h_flex()
        .w_full()
        .items_center()
        .gap_2()
        .child(left)
        .child(right)
    }

    fn empty_field() -> impl IntoElement {
      h_flex().w_full()
    }
    v_flex()
      .w_full()
      .p_2()
      .gap_2()
      .child(field_row(
        text_field(title_label, &self.title_state),
        datetime_range_field(
          created_at_label,
          placeholder_label.clone(),
          &self.created_at_start_state,
          &self.created_at_end_state,
        ),
      ))
      .child(field_row(
        number_range_field(
          post_count_label,
          &self.post_count_start_state,
          &self.post_count_end_state,
        ),
        datetime_range_field(
          fetched_at_label,
          placeholder_label.clone(),
          &self.fetched_at_start_state,
          &self.fetched_at_end_state,
        ),
      ))
      .child(field_row(
        number_range_field(
          fetched_post_count_label,
          &self.fetched_post_count_start_state,
          &self.fetched_post_count_end_state,
        ),
        datetime_range_field(
          fetched_post_at_label,
          placeholder_label.clone(),
          &self.fetched_post_at_start_state,
          &self.fetched_post_at_end_state,
        ),
      ))
      .child(field_row(
        number_range_field(
          velocity_label,
          &self.velocity_start_state,
          &self.velocity_end_state,
        ),
        empty_field(),
      ))
  }

  fn render_header(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let title = match &self.board {
      Some(board) => SharedString::new(board.title()),
      None => self
        .session
        .read_with(cx, |session, cx| session.label("threads_table-title", cx))
        .expect("failed reading from session"),
    };
    let (open_label, copy_label, refresh_label, schedule_label, filter_label, columns_label) = label!(
      self.session(),
      cx,
      "posts-open_link",
      "posts-copy_link",
      "refresh",
      "threads_table-schedule",
      "threads_table-filter",
      "threads_table-columns",
    );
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
        Button::new(Self::COLUMNS_ICON_ID)
          .ghost()
          .small()
          .icon(Icon::new(IconName::BetweenVerticalStart))
          .tooltip(columns_label)
          .dropdown_menu({
            let session = self.session().clone();
            let threads_elem = cx.entity();
            move |this, _, cx| {
              let cols = ThreadsColumns::ALL
                .iter()
                .map(|col| {
                  let label = label!(session, cx, format!("threads_column-{}", col.name()));
                  let Ok(selected) =
                    session.read_with(cx, |this, _| this.state().threads_columns.contains_key(col))
                  else {
                    panic!("failed reading state");
                  };
                  (col.clone(), label, selected)
                })
                .collect::<SmallVec<[(ThreadsColumns, SharedString, bool); 12]>>();
              let mut menu = this;
              for (col, label, selected) in cols.iter() {
                // NOTE: using cx.listener causes panic due too double lease on entiity
                menu = menu.item(PopupMenuItem::new(label).checked(*selected).on_click({
                  let session = session.clone();
                  let threads_elem = threads_elem.clone();
                  let col = col.clone();
                  move |_, _, cx| {
                    if let Err(err) = session.update(cx, {
                      let col = col.clone();
                      move |this, cx| {
                        this.update_state(cx, |state| {
                          if state.threads_columns.contains_key(&col) {
                            state.threads_columns.remove(&col);
                          } else {
                            state.threads_columns.insert(col, col.default_width());
                          }
                        });
                      }
                    }) {
                      eprintln!("failed updating state: {err}");
                    } else {
                      threads_elem.update(cx, |this, cx| {
                        if let Err(err) = this.load(cx) {
                          eprintln!("failed loading threads table: {err}");
                        }
                      });
                    };
                  }
                }));
              }
              menu
            }
          }),
      )
      .right(
        Button::new(Self::FILTER_ICON_ID)
          .ghost()
          .small()
          .icon(
            Icon::new(IconName::Funnel).text_color(if self.filter_opened(cx) {
              cx.theme().foreground
            } else {
              cx.theme().muted_foreground
            }),
          )
          .tooltip(filter_label)
          .on_click(cx.listener(|this, _, _, cx| {
            this.set_filter_opened(!this.filter_opened(cx), cx);
            cx.notify();
          })),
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
              if let Err(err) = this.set_scheduled(board_id.clone(), !scheduled, cx) {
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
      .when(self.filter_opened(cx), |this| {
        this.child(self.render_filter(window, cx))
      })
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
    Self {
      session: session.downgrade(),
      threads: SmallVec::new(),
    }
  }

  pub(crate) fn load(&mut self, cx: &mut Context<TableState<Self>>) -> Result<(), Error> {
    let Some(board) = self.selected_board(cx) else {
      self.threads = SmallVec::new();
      cx.notify();
      return Ok(());
    };
    let filter = self.get_filter(cx);
    let order = self
      .state_threads_sort_by(cx)
      .query_order(self.state_threads_sort_direction(cx))?;
    let mut expr = QueryExpr::field(ThreadField::BoardSetId)
      .eq(board.board_set_id())
      .and(QueryExpr::field(ThreadField::BoardId).eq(board.id()));
    if let Some(value) = filter.title {
      expr = expr
        .and(QueryExpr::field(ThreadField::Title).is_not_null())
        .and(QueryExpr::field(ThreadField::Title).glob(value));
    }
    if let Some(value) = filter.velocity_start {
      expr = expr
        .and(QueryExpr::field(ThreadField::Velocity).is_not_null())
        .and(QueryExpr::field(ThreadField::Velocity).ge(f64::try_from(value).unwrap_or(f64::MIN)));
    }
    if let Some(value) = filter.velocity_end {
      expr = expr
        .and(QueryExpr::field(ThreadField::Velocity).is_not_null())
        .and(QueryExpr::field(ThreadField::Velocity).le(f64::try_from(value).unwrap_or(f64::MAX)));
    }
    if let Some(value) = filter.post_count_start {
      expr = expr
        .and(QueryExpr::field(ThreadField::PostCount).is_not_null())
        .and(QueryExpr::field(ThreadField::PostCount).ge(i64::try_from(value).unwrap_or(i64::MAX)));
    }
    if let Some(value) = filter.post_count_end {
      expr = expr
        .and(QueryExpr::field(ThreadField::PostCount).is_not_null())
        .and(QueryExpr::field(ThreadField::PostCount).le(i64::try_from(value).unwrap_or(i64::MAX)));
    }
    if let Some(value) = filter.fetched_post_count_start {
      expr = expr
        .and(QueryExpr::field(ThreadField::FetchedPostCount).is_not_null())
        .and(
          QueryExpr::field(ThreadField::FetchedPostCount)
            .ge(i64::try_from(value).unwrap_or(i64::MAX)),
        );
    }
    if let Some(value) = filter.fetched_post_count_end {
      expr = expr
        .and(QueryExpr::field(ThreadField::FetchedPostCount).is_not_null())
        .and(
          QueryExpr::field(ThreadField::FetchedPostCount)
            .le(i64::try_from(value).unwrap_or(i64::MAX)),
        );
    }
    if let Some(value) = filter.created_at_start {
      expr = expr
        .and(QueryExpr::field(ThreadField::CreatedAt).is_not_null())
        .and(QueryExpr::field(ThreadField::CreatedAt).ge(value));
    }
    if let Some(value) = filter.created_at_end {
      expr = expr
        .and(QueryExpr::field(ThreadField::CreatedAt).is_not_null())
        .and(QueryExpr::field(ThreadField::CreatedAt).le(value));
    }
    if let Some(value) = filter.fetched_at_start {
      expr = expr
        .and(QueryExpr::field(ThreadField::FetchedAt).is_not_null())
        .and(QueryExpr::field(ThreadField::FetchedAt).ge(value));
    }
    if let Some(value) = filter.fetched_at_end {
      expr = expr
        .and(QueryExpr::field(ThreadField::FetchedAt).is_not_null())
        .and(QueryExpr::field(ThreadField::FetchedAt).le(value));
    }
    if let Some(value) = filter.fetched_post_at_start {
      expr = expr
        .and(QueryExpr::field(ThreadField::FetchedPostAt).is_not_null())
        .and(QueryExpr::field(ThreadField::FetchedPostAt).ge(value));
    }
    if let Some(value) = filter.fetched_post_at_end {
      expr = expr
        .and(QueryExpr::field(ThreadField::FetchedPostAt).is_not_null())
        .and(QueryExpr::field(ThreadField::FetchedPostAt).le(value));
    }
    let threads =
      self.read_board_context(cx, |bcx, _| Thread::query(bcx, Some(&expr), Some(&[order])))?;
    self.threads = threads.into();
    cx.notify();
    Ok(())
  }

  fn get_filter(&self, cx: &impl AppContext) -> ThreadsFilter {
    self.read_state(cx, |state, _| state.threads_filter.clone())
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

  fn render_td_content(
    &self,
    thread: &Thread,
    column: &ThreadsColumns,
    _window: &Window,
    cx: &Context<TableState<Self>>,
  ) -> AnyElement {
    match column {
      ThreadsColumns::Key => SharedString::new(thread.key()).into_any_element(),
      ThreadsColumns::Title => thread
        .title()
        .map(render_html_text)
        .map(SharedString::new)
        .unwrap_or(EMPTY)
        .into_any_element(),
      ThreadsColumns::CreatedAt => self
        .datetime_medium(thread.created_at(), cx)
        .into_any_element(),
      ThreadsColumns::FetchedAt => self
        .datetime_medium(thread.fetched_at(), cx)
        .into_any_element(),
      ThreadsColumns::PostCount => thread
        .post_count()
        .as_ref()
        .map(ToString::to_string)
        .map(SharedString::new)
        .unwrap_or(EMPTY)
        .into_any_element(),
      ThreadsColumns::FetchedPostAt => self
        .datetime_medium_optional(thread.fetched_post_at(), cx)
        .into_any_element(),
      ThreadsColumns::FetchedPostCount => thread
        .fetched_post_count()
        .as_ref()
        .map(ToString::to_string)
        .map(SharedString::new)
        .unwrap_or(EMPTY)
        .into_any_element(),
      ThreadsColumns::Velocity => {
        SharedString::new(format!("{:.2}", thread.velocity())).into_any_element()
      }
      ThreadsColumns::IsDeleted => Icon::new(if thread.is_deleted() {
        IconName::SquareCheck
      } else {
        IconName::Square
      })
      .into_any_element(),
      ThreadsColumns::IsArchived => Icon::new(if thread.is_archived() {
        IconName::SquareCheck
      } else {
        IconName::Square
      })
      .into_any_element(),
      ThreadsColumns::IsStarred => {
        let flag = thread
          .attrs()
          .and_then(|attrs| attrs.is_starred)
          .unwrap_or(false);
        Icon::new(if flag {
          IconName::SquareCheck
        } else {
          IconName::Square
        })
        .into_any_element()
      }
      ThreadsColumns::IsScheduled => {
        let flag = thread
          .attrs()
          .and_then(|attrs| attrs.is_scheduled)
          .unwrap_or(false);
        Icon::new(if flag {
          IconName::SquareCheck
        } else {
          IconName::Square
        })
        .into_any_element()
      }
    }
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

  /// The selection stays on its thread when the rows are reloaded in another order.
  fn row_key(&self, row_ix: usize, _cx: &App) -> Option<SelectionKey> {
    let id = self.threads.get(row_ix)?.id();
    u64::try_from(id).ok().map(SelectionKey::from)
  }

  fn column(&self, col_ix: usize, cx: &App) -> Column {
    let col = self
      .state_threads_column(col_ix, cx)
      .expect("column not found");
    let width = self
      .state_threads_column_width(col_ix, cx)
      .map(Pixels::from)
      .expect("column not found");
    let title = label!(self.session, cx, format!("threads_column-{}", col.name()));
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
    window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) -> impl IntoElement {
    let Some(thread) = self.threads.get(row_ix) else {
      return SharedString::new(format!("{row_ix}-{col_ix}")).into_any_element();
    };
    let col = self
      .state_threads_column(col_ix, cx)
      .expect("column not found");
    let content = self.render_td_content(thread, &col, window, cx);
    h_flex()
      .items_baseline()
      .when(col.right_aligned(), |this| this.justify_end())
      .child(content)
      .into_any_element()
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ThreadsColumns {
  Key,
  Title,
  CreatedAt,
  FetchedAt,
  PostCount,
  FetchedPostAt,
  FetchedPostCount,
  Velocity,
  IsDeleted,
  IsArchived,
  // attrs
  IsStarred,
  IsScheduled,
}

impl ThreadsColumns {
  pub(crate) const ALL: [Self; 12] = [
    Self::Key,
    Self::Title,
    Self::CreatedAt,
    Self::FetchedAt,
    Self::PostCount,
    Self::FetchedPostAt,
    Self::FetchedPostCount,
    Self::Velocity,
    Self::IsDeleted,
    Self::IsArchived,
    Self::IsStarred,
    Self::IsScheduled,
  ];
  const NAME_KEY: &'static str = "key";
  const NAME_TITLE: &'static str = "title";
  const NAME_CREATED_AT: &'static str = "created_at";
  const NAME_FETCHED_AT: &'static str = "fetched_at";
  const NAME_POST_COUNT: &'static str = "post_count";
  const NAME_FETCHED_POST_AT: &'static str = "fetched_post_at";
  const NAME_FETCHED_POST_COUNT: &'static str = "fetched_post_count";
  const NAME_VELOCITY: &'static str = "velocity";
  const NAME_IS_DELETED: &'static str = "is_deleted";
  const NAME_IS_ARCHIVED: &'static str = "is_archived";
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
      Self::IsArchived => Self::NAME_IS_ARCHIVED,
      // attrs
      Self::IsStarred => Self::NAME_IS_STARRED,
      Self::IsScheduled => Self::NAME_IS_SCHEDULED,
    }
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
    let order = if self.is_attrs() {
      QueryOrder::attrs(AttrsExpr::key(self.name())?)
    } else {
      QueryOrder::field(self.try_into()?)
    };
    Ok(match direction {
      SortDirection::Asc => order.asc(),
      SortDirection::Desc => order.desc(),
    })
  }

  #[inline]
  pub(crate) const fn right_aligned(&self) -> bool {
    !matches!(self, Self::Title)
  }

  pub(crate) const fn default_width(&self) -> f32 {
    match self {
      Self::Key => 60.,
      Self::Title => 240.,
      Self::CreatedAt => 180.,
      Self::FetchedAt => 180.,
      Self::PostCount => 40.,
      Self::FetchedPostAt => 180.,
      Self::FetchedPostCount => 40.,
      Self::Velocity => 60.,
      Self::IsDeleted => 40.,
      Self::IsArchived => 40.,
      Self::IsStarred => 40.,
      Self::IsScheduled => 40.,
    }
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
      Self::NAME_IS_ARCHIVED => Ok(Self::IsArchived),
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
      ThreadsColumns::IsArchived => Ok(Self::IsArchived),
      ThreadsColumns::IsStarred | ThreadsColumns::IsScheduled => Err(Error::InvalidColumn),
    }
  }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ThreadsFilter {
  #[serde(skip_serializing_if = "Option::is_none")]
  title: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  velocity_start: Option<f64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  velocity_end: Option<f64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  post_count_start: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  post_count_end: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  fetched_post_count_start: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  fetched_post_count_end: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  created_at_start: Option<i64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  created_at_end: Option<i64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  fetched_at_start: Option<i64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  fetched_at_end: Option<i64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  fetched_post_at_start: Option<i64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  fetched_post_at_end: Option<i64>,
  // attrs
  #[serde(skip_serializing_if = "Option::is_none")]
  is_starred: Option<bool>,
  #[serde(skip_serializing_if = "Option::is_none")]
  is_scheduled: Option<bool>,
}

impl ThreadsFilter {
  pub(crate) fn is_empty(&self) -> bool {
    self.title.is_none()
      && self.velocity_start.is_none()
      && self.velocity_end.is_none()
      && self.post_count_start.is_none()
      && self.post_count_end.is_none()
      && self.fetched_post_count_start.is_none()
      && self.fetched_post_count_end.is_none()
      && self.created_at_start.is_none()
      && self.created_at_end.is_none()
      && self.fetched_at_start.is_none()
      && self.fetched_at_end.is_none()
      && self.fetched_post_at_start.is_none()
      && self.fetched_post_at_end.is_none()
      // attrs
      && self.is_starred.is_none()
      && self.is_scheduled.is_none()
  }

  fn title(&self) -> Option<&String> {
    self.title.as_ref()
  }

  fn set_title(&mut self, title: Option<String>) {
    self.title = title;
  }

  pub(crate) fn velocity_start(&self) -> Option<f64> {
    self.velocity_start
  }

  pub(crate) fn set_velocity_start(&mut self, velocity_start: Option<f64>) {
    self.velocity_start = velocity_start;
  }

  pub(crate) fn velocity_end(&self) -> Option<f64> {
    self.velocity_end
  }

  pub(crate) fn set_velocity_end(&mut self, velocity_end: Option<f64>) {
    self.velocity_end = velocity_end;
  }

  pub(crate) fn post_count_start(&self) -> Option<u64> {
    self.post_count_start
  }

  pub(crate) fn set_post_count_start(&mut self, post_count_start: Option<u64>) {
    self.post_count_start = post_count_start;
  }

  pub(crate) fn post_count_end(&self) -> Option<u64> {
    self.post_count_end
  }

  pub(crate) fn set_post_count_end(&mut self, post_count_end: Option<u64>) {
    self.post_count_end = post_count_end;
  }

  pub(crate) fn fetched_post_count_start(&self) -> Option<u64> {
    self.fetched_post_count_start
  }

  pub(crate) fn set_fetched_post_count_start(&mut self, fetched_post_count_start: Option<u64>) {
    self.fetched_post_count_start = fetched_post_count_start;
  }

  pub(crate) fn fetched_post_count_end(&self) -> Option<u64> {
    self.fetched_post_count_end
  }

  pub(crate) fn set_fetched_post_count_end(&mut self, fetched_post_count_end: Option<u64>) {
    self.fetched_post_count_end = fetched_post_count_end;
  }

  pub(crate) fn created_at_start(&self) -> Option<i64> {
    self.created_at_start
  }

  pub(crate) fn set_created_at_start(&mut self, created_at_start: Option<i64>) {
    self.created_at_start = created_at_start;
  }

  pub(crate) fn created_at_end(&self) -> Option<i64> {
    self.created_at_end
  }

  pub(crate) fn set_created_at_end(&mut self, created_at_end: Option<i64>) {
    self.created_at_end = created_at_end;
  }

  pub(crate) fn fetched_post_at_start(&self) -> Option<i64> {
    self.fetched_post_at_start
  }

  pub(crate) fn set_fetched_post_at_start(&mut self, fetched_post_at_start: Option<i64>) {
    self.fetched_post_at_start = fetched_post_at_start;
  }

  pub(crate) fn fetched_post_at_end(&self) -> Option<i64> {
    self.fetched_post_at_end
  }

  pub(crate) fn set_fetched_post_at_end(&mut self, fetched_post_at_end: Option<i64>) {
    self.fetched_post_at_end = fetched_post_at_end;
  }

  pub(crate) fn fetched_at_start(&self) -> Option<i64> {
    self.fetched_at_start
  }

  pub(crate) fn set_fetched_at_start(&mut self, fetched_at_start: Option<i64>) {
    self.fetched_at_start = fetched_at_start;
  }

  pub(crate) fn fetched_at_end(&self) -> Option<i64> {
    self.fetched_at_end
  }

  pub(crate) fn set_fetched_at_end(&mut self, fetched_at_end: Option<i64>) {
    self.fetched_at_end = fetched_at_end;
  }
}

#[cfg(test)]
mod tests {
  use std::time::Duration;

  use gpui_kit::{Empty, TestAppContext};

  use super::*;
  use crate::events::{BoardEvent, ThreadEvent};

  #[test]
  fn the_table_reloads_at_the_interval_and_not_on_updates() {
    let mut cx = TestAppContext::single();
    let dir = tempfile::tempdir().expect("temp dir");
    let board_id = BoardId::from((1, 1));
    let session = cx.update(|app| {
      gpui_kit::init(app);
      let session = app.new(|cx| Session::try_new(dir.path(), dir.path(), cx).expect("session"));
      session.update(app, |session, cx| {
        session.update_state(cx, |state| {
          state.selected_board = Some(board_id.clone());
          state.threads_sort_by = ThreadsColumns::PostCount;
          state.threads_sort_direction = SortDirection::Desc;
        });
        session.update_config(cx, |config| {
          config.threads_reload_interval_secs = Some(7);
        });
      });
      session
    });
    let execute = |cx: &TestAppContext, sql: &str| {
      cx.read(|app| {
        let bcx = session.read(app).boards.read(app);
        bcx.connection().execute_batch(sql).expect("sql");
      });
    };
    execute(
      &cx,
      "INSERT OR IGNORE INTO board_sets (id, position, board_type, title)
        VALUES (1, 0, 'giko', 'set');
      INSERT OR IGNORE INTO boards (id, board_set_id, key, title) VALUES (1, 1, 'news', 'News');
      INSERT INTO threads (id, board_id, key, created_at, fetched_at, post_count)
        VALUES (1, 1, '100', 0, 0, 20), (2, 1, '200', 0, 0, 10);",
    );
    let window = cx.add_window(|_, _| Empty);
    let view = window
      .update(&mut cx, |_, window, cx| {
        ThreadsTable::new(session.clone(), window, cx)
      })
      .expect("window");
    cx.run_until_parked();
    let rows = |cx: &TestAppContext| {
      cx.read(|app| {
        let state = view.read(app).table_state.read(app);
        let ids = state.delegate().threads.iter().map(Thread::id);
        (ids.collect::<Vec<_>>(), state.selected_row())
      })
    };
    cx.update(|app| {
      let table_state = view.read(app).table_state.clone();
      table_state.update(app, |state, cx| state.set_selected_row(0, cx));
    });
    assert_eq!(rows(&cx), (vec![1, 2], Some(0)));

    execute(&cx, "UPDATE threads SET post_count = 30 WHERE id = 2");
    cx.update(|app| {
      session.update(app, |_, cx| {
        cx.emit(BoardEvent::Updated(board_id.clone()));
        cx.emit(ThreadEvent::Updated((1, 1, 2).into()));
      });
    });
    cx.executor().advance_clock(Duration::from_secs(6));
    cx.run_until_parked();
    assert_eq!(rows(&cx), (vec![1, 2], Some(0)));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    // The selection moved with its thread.
    assert_eq!(rows(&cx), (vec![2, 1], Some(1)));

    // The next reload comes without any update.
    execute(&cx, "DELETE FROM threads WHERE id = 2");
    cx.executor().advance_clock(Duration::from_secs(7));
    cx.run_until_parked();
    assert_eq!(rows(&cx), (vec![1], Some(0)));

    // An interval of 0 stops the reloads, and another one starts them again.
    let set_interval = |cx: &mut TestAppContext, interval_secs: u64| {
      cx.update(|app| {
        session.update(app, |session, cx| {
          session.update_config(cx, |config| {
            config.threads_reload_interval_secs = Some(interval_secs);
          });
        });
      });
      cx.run_until_parked();
    };
    set_interval(&mut cx, 0);
    cx.read(|app| assert!(view.read(app).reload_task.is_none()));
    execute(
      &cx,
      "INSERT INTO threads (id, board_id, key, created_at, fetched_at, post_count)
        VALUES (3, 1, '300', 0, 0, 5);",
    );
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(rows(&cx), (vec![1], Some(0)));
    set_interval(&mut cx, 2);
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(rows(&cx), (vec![1, 3], Some(0)));

    // The header does not wait, or a second click would store the same value again.
    for scheduled in [true, false] {
      cx.update(|app| {
        view.update(app, |view, cx| {
          view
            .set_scheduled(board_id.clone(), scheduled, cx)
            .expect("scheduled");
        });
      });
      let shown = cx.read(|app| view.read(app).board.as_ref().is_some_and(board_scheduled));
      assert_eq!(shown, scheduled);
    }
  }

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
        QueryOrder::field(field).desc()
      );
    }
    for (column, key) in [
      (ThreadsColumns::IsStarred, "is_starred"),
      (ThreadsColumns::IsScheduled, "is_scheduled"),
    ] {
      assert!(column.is_attrs());
      assert_eq!(
        column.query_order(direction).unwrap(),
        QueryOrder::attrs(AttrsExpr::key(key).unwrap()).desc()
      );
      assert_eq!(key.parse::<ThreadsColumns>().unwrap(), column);
    }
  }
}
