use kanichan::{BoardId, ThreadId};

#[derive(Clone, Debug)]
pub(crate) enum BoardEvent {
  /// The board, its attributes, or its threads were updated.
  Updated(BoardId),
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
  /// The thread or its attributes were updated.
  Updated(ThreadId),
}

#[derive(Clone, Debug)]
pub(crate) enum PostEvent {
  /// The posts of the thread were updated.
  Updated(ThreadId),
}

/// Emitted by the jobs.
#[derive(Clone, Debug)]
pub(crate) enum JobsEvent {
  /// The jobs were paused or resumed. Read the new status from the jobs.
  StatusChanged,
}

#[derive(Clone, Debug)]
pub(crate) enum ConfigEvent {
  /// The config changed. Read the new one from the session.
  Updated,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum StateEvent {
  SelectedBoard(Option<BoardId>),
  SelectedThread(Option<ThreadId>),
}
