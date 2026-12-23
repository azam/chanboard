use kanichan::{BoardId, ThreadId};

use crate::config::Config;
use crate::state::State;

#[derive(Clone, Debug)]
pub(crate) enum BoardEvent {
  Selected(BoardId),
  Fetched(BoardId),
  Updated(BoardId),
  Starred(BoardId),
}

#[derive(Clone, Debug)]
pub(crate) enum BoardSetEvent {
  /// A board set was created, imported, or renamed, or its attributes changed. The value is the
  /// board set id.
  Updated(i64),
  /// A board set was deleted. The value is the board set id.
  Deleted(i64),
}

#[derive(Clone, Debug)]
pub(crate) enum ThreadEvent {
  Selected(ThreadId),
  Fetched(ThreadId),
  Updated(ThreadId),
  Starred(ThreadId),
}

#[derive(Clone, Debug)]
pub(crate) enum PostEvent {
  /// The posts of the thread were updated.
  Updated(ThreadId),
}

/// Runtime control of the scheduled jobs.
#[derive(Clone, Debug)]
pub(crate) enum JobsEvent {
  Pause,
  Continue,
  Clear,
}

#[derive(Clone, Debug)]
pub(crate) enum ConfigEvent {
  Updated(Config),
}

#[derive(Clone, Debug)]
pub(crate) enum StateEvent {
  Updated(State),
  SelectedBoard(Option<BoardId>),
  SelectedThread(Option<ThreadId>),
}
