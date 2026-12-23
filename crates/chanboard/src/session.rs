use std::fs::{create_dir_all, read_to_string};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{
  AnyWindowHandle, App, AppContext, Context, Entity, EventEmitter, SharedString, WeakEntity,
};
use kanichan::{BoardContext, BoardId, BoardType, Fetcher, SortDirection, ThreadId};

use crate::app::{BOARDS_FILE, Boards, BoxedFetcher, CONFIG_FILE, STATE_FILE};
use crate::config::Config;
use crate::error::Error;
use crate::events::{
  BoardEvent, BoardSetEvent, ConfigEvent, JobsEvent, PostEvent, StateEvent, ThreadEvent,
};
use crate::http::{AppFetcher, BoardFetcher};
use crate::jobs::Jobs;
use crate::labels::{DateTimeFormat, LabelId, Labels};
use crate::state::State;
use crate::types::{Board, BoardSet, Thread};
use crate::ui::main::Main;
use crate::ui::threads::ThreadsColumns;

#[derive(Debug, Clone)]
pub(crate) struct Session {
  // args
  pub(crate) config_dir: PathBuf,
  pub(crate) data_dir: PathBuf,
  // state
  config: Config,
  state: State,
  // entities
  pub(crate) labels: Entity<Labels>,
  pub(crate) boards: Entity<Boards>,
  /// Set once the session exists, since the jobs listen to it.
  pub(crate) jobs: OnceLock<Entity<Jobs>>,
  // main
  pub(crate) main: OnceLock<Entity<Main>>,
  pub(crate) main_handle: OnceLock<AnyWindowHandle>,
}

impl Session {
  pub(crate) fn try_new(
    config_dir: &Path,
    data_dir: &Path,
    cx: &mut Context<Self>,
  ) -> Result<Session, Error> {
    let config = Self::load_config(&config_dir.join(CONFIG_FILE))?;
    let labels = Labels::try_new(config.lang.clone(), config.locale.clone(), cx)?;
    let http = cx.http_client();
    let fetcher: BoxedFetcher =
      Box::new(move |board_type| BoardFetcher::new(AppFetcher::new(http.clone()), *board_type));
    let boards =
      BoardContext::try_new(data_dir.join(BOARDS_FILE), Duration::from_secs(10), fetcher)?;

    let mut state = Self::load_state(&config_dir.join(STATE_FILE))?;
    if clear_missing_selection(&mut state, &boards)? {
      Self::save_state_inner(&state, &config_dir.join(STATE_FILE))?;
    }

    let labels = cx.new(|_| labels);
    let boards = cx.new(|_| Rc::new(boards));

    Ok(Session {
      config_dir: config_dir.to_path_buf(),
      data_dir: data_dir.to_path_buf(),
      config,
      state,
      labels,
      boards,
      jobs: OnceLock::new(),
      main: OnceLock::new(),
      main_handle: OnceLock::new(),
    })
  }

  // Config

  fn load_config(path: &Path) -> Result<Config, Error> {
    if !path.exists() {
      return Self::save_config_inner(&Config::default(), path);
    }
    let text = read_to_string(path)?;
    let value = toml::from_str::<Config>(&text)?;
    Ok(value)
  }

  fn save_config_inner(config: &Config, path: &Path) -> Result<Config, Error> {
    if let Some(dir) = path.parent() {
      create_dir_all(dir)?;
    }
    let text = toml::to_string_pretty(&config)?;
    std::fs::write(path, text)?;
    Ok(config.clone())
  }

  fn save_config(&self) -> Result<Config, Error> {
    Self::save_config_inner(&self.config, &self.config_dir.join(CONFIG_FILE))
  }

  #[inline(always)]
  pub(crate) fn config(&self) -> &Config {
    &self.config
  }

  /// The only way to change the config. When `update` changes it, the config is saved, labels and
  /// theme follow it, and [`ConfigEvent::Updated`] is emitted.
  pub(crate) fn update_config<R>(
    &mut self,
    cx: &mut Context<Self>,
    update: impl FnOnce(&mut Config) -> R,
  ) -> R {
    let mut config = self.config.clone();
    let res = update(&mut config);
    if config != self.config {
      let previous = std::mem::replace(&mut self.config, config);
      self.apply_config(&previous, cx);
      cx.emit(ConfigEvent::Updated(self.config.clone()));
    }
    res
  }

  fn apply_config(&mut self, previous: &Config, cx: &mut Context<Self>) {
    if let Err(err) = self.save_config() {
      eprintln!("Session::apply_config failed saving config: {err:#}");
    }

    if self.config.lang != previous.lang || self.config.locale != previous.locale {
      let (lang, locale) = (self.config.lang.clone(), self.config.locale.clone());
      self.labels.update(cx, |labels, cx| {
        *labels = Labels::try_new(lang, locale, cx).expect("failed loading labels");
        cx.notify();
      });
    }

    let mode = Into::<ThemeMode>::into(self.config.resolve_color_scheme());
    if mode != Theme::global(cx).mode {
      Theme::change(mode, None, cx);
    }

    if let Some(main) = self.main.get() {
      main.update(cx, |_, cx| cx.notify());
    }
  }

  // State

  fn load_state(path: &Path) -> Result<State, Error> {
    if !path.exists() {
      return Self::save_state_inner(&State::default(), path);
    }
    let text = read_to_string(path)?;
    let value = toml::from_str::<State>(&text)?;
    Ok(value)
  }

  fn save_state_inner(state: &State, path: &Path) -> Result<State, Error> {
    if let Some(dir) = path.parent() {
      create_dir_all(dir)?;
    }
    let text = toml::to_string_pretty(&state)?;
    std::fs::write(path, text)?;
    Ok(state.clone())
  }

  fn save_state(&self) -> Result<State, Error> {
    Self::save_state_inner(&self.state, &self.config_dir.join(STATE_FILE))
  }

  #[inline(always)]
  pub(crate) fn state(&self) -> &State {
    &self.state
  }

  /// The only way to change the state. When `update` changes it, the state is saved and
  /// [`StateEvent::Updated`] is emitted.
  pub(crate) fn update_state<R>(
    &mut self,
    cx: &mut Context<Self>,
    update: impl FnOnce(&mut State) -> R,
  ) -> R {
    let mut state = self.state.clone();
    let res = update(&mut state);
    if state != self.state {
      let previous = std::mem::replace(&mut self.state, state);
      if let Err(err) = self.save_state() {
        eprintln!("Session::update_state failed saving state: {err:#}");
      }
      cx.emit(StateEvent::Updated(self.state.clone()));
      if self.state.selected_board != previous.selected_board {
        cx.emit(StateEvent::SelectedBoard(self.state.selected_board.clone()));
      }
      if self.state.selected_thread != previous.selected_thread {
        cx.emit(StateEvent::SelectedThread(
          self.state.selected_thread.clone(),
        ));
      }
    }
    res
  }

  // Board context

  pub(crate) fn fetcher(&self, board: &Board, cx: &App) -> Result<impl Fetcher, Error> {
    self.boards.read_with(cx, |bcx, _| {
      let board_set = BoardSet::get(bcx, board.board_set_id())?
        .ok_or(Error::Board(kanichan::Error::BoardSetNotFound))?;
      let board_type = board_set.board_type();
      Ok(bcx.fetcher(&board_type))
    })
  }

  // Labels

  #[inline]
  pub(crate) fn label(&self, id: impl Into<LabelId>, app: &App) -> SharedString {
    self.labels.read(app).get(id)
  }

  /// The label `id` with its `$name` variable set to `name`.
  #[inline]
  pub(crate) fn label_with_name(&self, id: &'static str, name: &str, app: &App) -> SharedString {
    let mut args = fluent::FluentArgs::new();
    args.set("name", name.to_string());
    self.labels.read(app).get_with(id, &args)
  }

  /// The label `id` with its `$count` variable set to `count`.
  #[inline]
  pub(crate) fn label_with_count(&self, id: &'static str, count: usize, app: &App) -> SharedString {
    let mut args = fluent::FluentArgs::new();
    args.set("count", i64::try_from(count).unwrap_or(i64::MAX));
    self.labels.read(app).get_with(id, &args)
  }

  #[inline]
  pub(crate) fn format_epoch_ms(
    &self,
    date_time_format: DateTimeFormat,
    epoch_ms: i64,
    app: &App,
  ) -> SharedString {
    self
      .labels
      .read(app)
      .format_epoch_ms(date_time_format, epoch_ms)
  }

  #[inline]
  pub(crate) fn format_epoch_ms_string(
    &self,
    date_time_format: DateTimeFormat,
    epoch_ms: i64,
    app: &App,
  ) -> String {
    self
      .labels
      .read(app)
      .format_epoch_ms_string(date_time_format, epoch_ms)
  }

  pub(crate) fn updated_board(&mut self, board_id: BoardId, cx: &mut Context<Self>) {
    cx.emit(BoardEvent::Updated(board_id));
  }

  pub(crate) fn updated_thread(&mut self, thread_id: ThreadId, cx: &mut Context<Self>) {
    cx.emit(ThreadEvent::Updated(thread_id));
  }

  pub(crate) fn updated_posts(&mut self, thread_id: ThreadId, cx: &mut Context<Self>) {
    cx.emit(PostEvent::Updated(thread_id));
  }

  // Jobs

  /// Stores the wait between two jobs of the board set; `None` goes back to the default. The jobs
  /// follow the emitted event.
  pub(crate) fn set_update_interval(
    &mut self,
    board_set_id: i64,
    update_interval_ms: Option<i64>,
    cx: &mut Context<Self>,
  ) -> Result<(), Error> {
    let bcx = self.boards.read(cx);
    let board_set = BoardSet::get(bcx, board_set_id)?.ok_or(kanichan::Error::BoardSetNotFound)?;
    let mut attrs = board_set.attrs().copied().unwrap_or_default();
    attrs.update_interval_ms = update_interval_ms;
    BoardSet::set_attrs(bcx, board_set_id, Some(attrs))?;
    self.updated_board_set(board_set_id, cx);
    Ok(())
  }

  /// Stores whether the threads of the board are updated on a schedule. The jobs follow the
  /// emitted event.
  pub(crate) fn set_board_scheduled(
    &mut self,
    board_id: BoardId,
    is_scheduled: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), Error> {
    let bcx = self.boards.read(cx);
    let board = Board::get(bcx, board_id.board_set_id(), board_id.id())?
      .ok_or(kanichan::Error::BoardNotFound)?;
    let mut attrs = board.attrs().copied().unwrap_or_default();
    attrs.is_scheduled = Some(is_scheduled);
    Board::set_attrs(bcx, board_id.board_set_id(), board_id.id(), Some(attrs))?;
    self.updated_board(board_id, cx);
    Ok(())
  }

  /// Stores whether the posts of the thread are updated on a schedule. The jobs follow the
  /// emitted event.
  pub(crate) fn set_thread_scheduled(
    &mut self,
    thread_id: ThreadId,
    is_scheduled: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), Error> {
    let bcx = self.boards.read(cx);
    let (board_set_id, board_id, id) = (
      thread_id.board_set_id(),
      thread_id.board_id(),
      thread_id.id(),
    );
    let thread =
      Thread::get(bcx, board_set_id, board_id, id)?.ok_or(kanichan::Error::ThreadNotFound)?;
    let mut attrs = thread.attrs().copied().unwrap_or_default();
    attrs.is_scheduled = Some(is_scheduled);
    Thread::set_attrs(bcx, board_set_id, board_id, id, Some(attrs))?;
    self.updated_thread(thread_id, cx);
    Ok(())
  }

  pub(crate) fn pause_jobs(&mut self, cx: &mut Context<Self>) {
    cx.emit(JobsEvent::Pause);
  }

  pub(crate) fn continue_jobs(&mut self, cx: &mut Context<Self>) {
    cx.emit(JobsEvent::Continue);
  }

  pub(crate) fn clear_jobs(&mut self, cx: &mut Context<Self>) {
    cx.emit(JobsEvent::Clear);
  }

  /// A board set was created, imported, or renamed, or its attributes changed.
  pub(crate) fn updated_board_set(&mut self, board_set_id: i64, cx: &mut Context<Self>) {
    cx.emit(BoardSetEvent::Updated(board_set_id));
  }

  /// A board set was deleted.
  pub(crate) fn deleted_board_set(&mut self, board_set_id: i64, cx: &mut Context<Self>) {
    cx.emit(BoardSetEvent::Deleted(board_set_id));
  }
}

fn clear_missing_selection<F, C>(state: &mut State, boards: &BoardContext<F>) -> Result<bool, Error>
where
  F: Fn(&BoardType) -> C,
  C: Fetcher,
{
  let mut changed = false;
  if let Some(board_id) = state.selected_board.as_ref().cloned() {
    match Board::get(boards, board_id.board_set_id(), board_id.id()) {
      Ok(board) => match board {
        Some(_) => {}
        None => {
          state.selected_board = None;
          changed = true;
        }
      },
      Err(_) => {
        state.selected_board = None;
        changed = true;
      }
    }
  }
  if let Some(thread_id) = state.selected_thread.as_ref().cloned() {
    match Thread::get(
      boards,
      thread_id.board_set_id(),
      thread_id.board_id(),
      thread_id.id(),
    ) {
      Ok(board) => match board {
        Some(_) => {}
        None => {
          state.selected_thread = None;
          changed = true;
        }
      },
      Err(_) => {
        state.selected_thread = None;
        changed = true;
      }
    }
  }
  Ok(changed)
}

pub(crate) trait HasWeakSession {
  fn session(&self) -> &WeakEntity<Session>;

  #[inline(always)]
  fn read_session<R>(&self, cx: &impl AppContext, read: impl FnOnce(&Session, &App) -> R) -> R {
    self
      .session()
      .read_with(cx, read)
      .expect("failed reading session")
  }

  #[inline(always)]
  fn update_session<R>(
    &self,
    cx: &mut impl AppContext,
    update: impl FnOnce(&mut Session, &mut Context<Session>) -> R,
  ) -> R {
    self
      .session()
      .update(cx, update)
      .expect("failed updating session")
  }

  #[inline(always)]
  fn read_board_context<R>(
    &self,
    cx: &impl AppContext,
    read: impl FnOnce(&Boards, &App) -> R,
  ) -> R {
    self.read_session(cx, |session, cx| session.boards.read_with(cx, read))
  }

  #[inline(always)]
  fn read_config<R>(&self, cx: &impl AppContext, read: impl FnOnce(&Config, &App) -> R) -> R {
    self.read_session(cx, |session, cx| read(&session.config, cx))
  }

  #[inline(always)]
  fn update_config<R>(&self, cx: &mut impl AppContext, update: impl FnOnce(&mut Config) -> R) -> R {
    self
      .session()
      .update(cx, |session, cx| session.update_config(cx, update))
      .expect("failed updating session")
  }

  #[inline(always)]
  fn read_state<R>(&self, cx: &impl AppContext, read: impl FnOnce(&State, &App) -> R) -> R {
    self.read_session(cx, |session, cx| read(&session.state, cx))
  }

  #[inline(always)]
  fn update_state<R>(&self, cx: &mut impl AppContext, update: impl FnOnce(&mut State) -> R) -> R {
    self
      .session()
      .update(cx, |session, cx| session.update_state(cx, update))
      .expect("failed updating session")
  }

  // utils

  #[inline(always)]
  fn datetime_medium(&self, epoch_ms: i64, cx: &impl AppContext) -> SharedString {
    self.read_session(cx, |session, cx| {
      session.format_epoch_ms(DateTimeFormat::DateTimeMedium, epoch_ms, cx)
    })
  }

  #[inline(always)]
  fn datetime_medium_string(&self, epoch_ms: i64, cx: &impl AppContext) -> String {
    self.read_session(cx, |session, cx| {
      session.format_epoch_ms_string(DateTimeFormat::DateTimeMedium, epoch_ms, cx)
    })
  }

  // kanichan

  #[inline(always)]
  fn selected_board_id(&self, cx: &impl AppContext) -> Option<BoardId> {
    self.read_state(cx, |state, _| state.selected_board.clone())
  }

  #[inline(always)]
  fn selected_board(&self, cx: &impl AppContext) -> Option<Board> {
    self.read_session(cx, |session, cx| {
      let bcx = session.boards.read(cx);
      let board_id = session.state().selected_board.as_ref()?;
      Board::get(bcx, board_id.board_set_id(), board_id.id()).expect("boards error")
    })
  }

  #[inline(always)]
  fn selected_thread_id(&self, cx: &impl AppContext) -> Option<ThreadId> {
    self.read_state(cx, |state, _| state.selected_thread.clone())
  }

  // state: threads

  #[inline(always)]
  fn state_threads_columns_count(&self, cx: &impl AppContext) -> usize {
    self.read_state(cx, move |state, _| state.threads_columns.len())
  }

  #[inline(always)]
  fn state_threads_column(&self, ix: usize, cx: &impl AppContext) -> Option<ThreadsColumns> {
    self.read_state(cx, move |state, _| {
      state.threads_columns.get_index(ix).map(|(col, _)| *col)
    })
  }

  #[inline(always)]
  fn state_threads_column_width(&self, ix: usize, cx: &impl AppContext) -> Option<f32> {
    self.read_state(cx, move |state, _| {
      state.threads_columns.get_index(ix).map(|(_, width)| *width)
    })
  }

  #[inline(always)]
  fn state_threads_sort_by(&self, cx: &impl AppContext) -> ThreadsColumns {
    self.read_state(cx, move |state, _| state.threads_sort_by)
  }

  #[inline(always)]
  fn state_threads_sort_direction(&self, cx: &impl AppContext) -> SortDirection {
    self.read_state(cx, move |state, _| state.threads_sort_direction)
  }
}

impl EventEmitter<ConfigEvent> for Session {}
impl EventEmitter<StateEvent> for Session {}
impl EventEmitter<BoardEvent> for Session {}
impl EventEmitter<BoardSetEvent> for Session {}
impl EventEmitter<ThreadEvent> for Session {}
impl EventEmitter<PostEvent> for Session {}
impl EventEmitter<JobsEvent> for Session {}

#[cfg(test)]
mod tests {
  use std::cell::RefCell;

  use gpui_kit::{Subscription, TestAppContext};
  use kanichan::SortDirection;
  use tempfile::TempDir;

  use super::*;
  use crate::theme::Axis;

  struct Fixture {
    cx: TestAppContext,
    dir: TempDir,
    session: Entity<Session>,
    config_events: Rc<RefCell<Vec<Config>>>,
    state_events: Rc<RefCell<Vec<State>>>,
    _subscriptions: [Subscription; 2],
  }

  fn fixture() -> Fixture {
    let cx = TestAppContext::single();
    let dir = tempfile::tempdir().expect("temp dir");
    let config_dir = dir.path().join("config");
    let data_dir = dir.path().join("data");
    let config_events = Rc::new(RefCell::new(Vec::new()));
    let state_events = Rc::new(RefCell::new(Vec::new()));
    let (session, subscriptions) = cx.update(|app| {
      gpui_kit::init(app);
      let session = app.new(|cx| Session::try_new(&config_dir, &data_dir, cx).expect("session"));
      let config_subscription = app.subscribe(&session, {
        let events = config_events.clone();
        move |_, ConfigEvent::Updated(config), _| events.borrow_mut().push(config.clone())
      });
      let state_subscription = app.subscribe(&session, {
        let events = state_events.clone();
        move |_, event, _| {
          if let StateEvent::Updated(state) = event {
            events.borrow_mut().push(state.clone());
          }
        }
      });
      (session, [config_subscription, state_subscription])
    });
    Fixture {
      cx,
      dir,
      session,
      config_events,
      state_events,
      _subscriptions: subscriptions,
    }
  }

  fn saved_config(dir: &TempDir) -> Config {
    let text = read_to_string(dir.path().join("config").join(CONFIG_FILE)).expect("config file");
    toml::from_str(&text).expect("config toml")
  }

  fn saved_state(dir: &TempDir) -> State {
    let text = read_to_string(dir.path().join("config").join(STATE_FILE)).expect("state file");
    toml::from_str(&text).expect("state toml")
  }

  #[test]
  fn update_config_applies_a_change_emits_it_and_saves_it() {
    let f = fixture();
    let res = f.cx.update(|app| {
      f.session.update(app, |session, cx| {
        session.update_config(cx, |config| {
          config.threads_layout = Some(Axis::Horizontal);
          "result"
        })
      })
    });
    f.cx.run_until_parked();

    assert_eq!(res, "result");
    let expected = Config {
      threads_layout: Some(Axis::Horizontal),
      ..Config::default()
    };
    let current = f.cx.read(|app| f.session.read(app).config().clone());
    assert_eq!(current, expected);
    assert_eq!(*f.config_events.borrow(), [expected.clone()]);
    assert!(f.state_events.borrow().is_empty());
    assert_eq!(saved_config(&f.dir), expected);
  }

  #[test]
  fn update_config_without_a_change_emits_nothing() {
    let f = fixture();
    let res = f.cx.update(|app| {
      f.session.update(app, |session, cx| {
        session.update_config(cx, |config| config.threads_layout.clone())
      })
    });
    f.cx.run_until_parked();

    assert_eq!(res, None);
    let current = f.cx.read(|app| f.session.read(app).config().clone());
    assert_eq!(current, Config::default());
    assert!(f.config_events.borrow().is_empty());
    assert_eq!(saved_config(&f.dir), Config::default());
  }

  #[test]
  fn update_state_applies_a_change_emits_it_and_saves_it() {
    let f = fixture();
    let res = f.cx.update(|app| {
      f.session.update(app, |session, cx| {
        session.update_state(cx, |state| {
          state.threads_sort_direction = SortDirection::Asc;
          "result"
        })
      })
    });
    f.cx.run_until_parked();

    assert_eq!(res, "result");
    let mut expected = State::default();
    expected.threads_sort_direction = SortDirection::Asc;
    let current = f.cx.read(|app| f.session.read(app).state().clone());
    assert_eq!(current, expected);
    assert_eq!(*f.state_events.borrow(), [expected.clone()]);
    assert!(f.config_events.borrow().is_empty());
    assert_eq!(saved_state(&f.dir), expected);
  }

  #[test]
  fn update_state_without_a_change_emits_nothing() {
    let f = fixture();
    let res = f.cx.update(|app| {
      f.session.update(app, |session, cx| {
        session.update_state(cx, |state| state.threads_sort_direction)
      })
    });
    f.cx.run_until_parked();

    assert_eq!(res, SortDirection::Desc);
    let current = f.cx.read(|app| f.session.read(app).state().clone());
    assert_eq!(current, State::default());
    assert!(f.state_events.borrow().is_empty());
    assert_eq!(saved_state(&f.dir), State::default());
  }
}
