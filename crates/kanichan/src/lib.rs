//! kanichan reads 2chan-style boards, such as 5chan, and stores them in SQLite.
//!
//! A [`BoardContext`] owns the database and an HTTP [`Fetcher`] supplied by the caller.
//! [`BoardSet::import`] fills a board set from a board list, [`Board::update_threads`] reads a
//! board's `subject.txt`, and [`Thread::update_posts`] reads a thread's `dat` file. The stored
//! rows are read back with the `query` functions, filtered with [`QueryExpr`] and sorted with
//! [`QueryOrder`].
//!
//! Every stored type takes an attributes type `T` that implements [`AttrsExt`]. The default,
//! [`Empty`], stores nothing. Use [`JsonValue`] or [`Blob`] for raw data, or your own type.
//!
//! # Implementing a fetcher with reqwest
//!
//! kanichan does no HTTP itself. A [`Fetcher`] returns a [`Response`] with the status and the raw body, and follows
//! redirects only when asked, because a thread fetch treats a redirect as a moved thread.
//!
//! A fetcher that sends the request headers and returns the response headers lets
//! [`Board::update_threads`] and [`Thread::update_posts`] skip what has not changed.
//!
//! ```no_run
//! use std::io::Read;
//!
//! use kanichan::{Error, Fetcher, Method, Response};
//!
//! struct ReqwestFetcher {
//!   follow: reqwest::Client,
//!   no_follow: reqwest::Client,
//! }
//!
//! impl ReqwestFetcher {
//!   fn new() -> Self {
//!     let builder = || reqwest::Client::builder().gzip(true);
//!     Self {
//!       follow: builder().build().unwrap(),
//!       no_follow: builder()
//!         .redirect(reqwest::redirect::Policy::none())
//!         .build()
//!         .unwrap(),
//!     }
//!   }
//! }
//!
//! struct ReqwestResponse(reqwest::Response);
//!
//! impl Response for ReqwestResponse {
//!   fn status(&self) -> u16 {
//!     self.0.status().as_u16()
//!   }
//!
//!   fn headers(&self) -> impl Iterator<Item = (&str, &str)> {
//!     self
//!       .0
//!       .headers()
//!       .iter()
//!       .filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?)))
//!   }
//!
//!   async fn chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
//!     let chunk = self.0.chunk().await;
//!     chunk
//!       .map(|chunk| chunk.map(|chunk| chunk.to_vec()))
//!       .map_err(|err| Error::Fetch(err.to_string()))
//!   }
//! }
//!
//! impl Fetcher for ReqwestFetcher {
//!   type Res = ReqwestResponse;
//!
//!   async fn fetch(
//!     &self,
//!     method: Method,
//!     url: &str,
//!     follow_redirects: bool,
//!     headers: Option<impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)> + Send>,
//!     body: Option<impl Read + Send>,
//!   ) -> Result<ReqwestResponse, Error> {
//!     let client = if follow_redirects { &self.follow } else { &self.no_follow };
//!     let mut request = match method {
//!       Method::Get => client.get(url),
//!       Method::Post => client.post(url),
//!     };
//!     for (name, value) in headers.into_iter().flatten() {
//!       request = request.header(name.as_ref(), value.as_ref());
//!     }
//!     if let Some(mut body) = body {
//!       let mut bytes = Vec::new();
//!       body.read_to_end(&mut bytes)?;
//!       request = request.body(bytes);
//!     }
//!     request
//!       .send()
//!       .await
//!       .map(ReqwestResponse)
//!       .map_err(|err| Error::Fetch(err.to_string()))
//!   }
//! }
//! ```
//!
//! # Custom attributes
//!
//! Attributes are stored as bytes in the `attrs` column. A `serde` type stored as JSON can be
//! filtered with [`AttrsExpr`] and sorted with [`QueryOrder::attrs`].
//!
//! ```no_run
//! use kanichan::{
//!   AttrsExpr, AttrsExt, Board, BoardContext, BoardType, Error, QueryExpr, QueryOrder, Thread,
//!   ThreadTable,
//! };
//! # use kanichan::{Fetcher, Method, Response};
//! # struct NoResponse;
//! # impl Response for NoResponse {
//! #   fn status(&self) -> u16 {
//! #     404
//! #   }
//! #   async fn chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
//! #     Ok(None)
//! #   }
//! # }
//! # struct NoFetcher;
//! # impl Fetcher for NoFetcher {
//! #   type Res = NoResponse;
//! #   async fn fetch(
//! #     &self,
//! #     _: Method,
//! #     url: &str,
//! #     _: bool,
//! #     _: Option<impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)> + Send>,
//! #     _: Option<impl std::io::Read + Send>,
//! #   ) -> Result<NoResponse, Error> {
//! #     Err(Error::Fetch(url.to_string()))
//! #   }
//! # }
//!
//! #[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
//! struct BoardAttrs {
//!   is_starred: bool,
//! }
//!
//! impl AttrsExt for BoardAttrs {
//!   fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
//!     serde_json::from_slice(bytes).map_err(|err| Error::Attrs(Box::new(err)))
//!   }
//!
//!   fn to_bytes(&self) -> Result<Option<Vec<u8>>, Error> {
//!     serde_json::to_vec(self)
//!       .map(Some)
//!       .map_err(|err| Error::Attrs(Box::new(err)))
//!   }
//! }
//!
//! # async fn run() -> Result<(), Error> {
//! let bcx = BoardContext::try_new("boards.db", std::time::Duration::from_secs(5), |_| NoFetcher)?;
//!
//! // Star the first board of board set 1.
//! let boards = Board::<BoardAttrs>::query(&bcx, Some(&QueryExpr::field(kanichan::BoardField::BoardSetId).eq(1)), None)?;
//! if let Some(board) = boards.first() {
//!   Board::set_attrs(&bcx, board.board_set_id(), board.id(), Some(BoardAttrs { is_starred: true }))?;
//! }
//!
//! // Starred boards, then threads of board set 1 with the busiest first.
//! let starred = Board::<BoardAttrs>::query(
//!   &bcx,
//!   Some(&QueryExpr::attrs(AttrsExpr::key("is_starred")?.eq(true))),
//!   None,
//! )?;
//! let threads = Thread::<BoardAttrs>::query(
//!   &bcx,
//!   Some(&QueryExpr::field(kanichan::ThreadField::BoardSetId).eq(1)),
//!   Some(&[QueryOrder::field(kanichan::ThreadField::Velocity).desc()]),
//! )?;
//!
//! // Nested attrs: boards whose `meta.rank` is at least 2, highest rank first.
//! let ranked = Board::<BoardAttrs>::query(
//!   &bcx,
//!   Some(&QueryExpr::attrs(AttrsExpr::key("meta")?.key("rank")?.ge(2))),
//!   Some(&[QueryOrder::attrs(AttrsExpr::key("meta")?.key("rank")?).desc()]),
//! )?;
//! # let _ = ranked;
//! # Ok(())
//! # }
//! ```
mod attrs;
mod attrs_expr;
mod board;
mod board_set;
mod category;
mod category_board;
mod fetch;
mod giko;
mod import;
mod post;
mod query;
mod store;
#[cfg(test)]
mod test_support;
mod thread;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

pub use crate::attrs::{AttrsExt, Blob, Empty, JsonAttrsExt, JsonValue};
pub use crate::attrs_expr::{AttrsArrayLength, AttrsExpr, AttrsJsonType, AttrsPath, AttrsValue};
pub use crate::board::{Board, BoardField, BoardTable};
pub use crate::board_set::{BoardSet, BoardSetField, BoardSetTable};
pub use crate::category::{Category, CategoryField, CategoryTable};
pub use crate::category_board::{CategoryBoard, CategoryBoardField, CategoryBoardTable};
pub use crate::fetch::{Fetcher, Method, Response};
pub(crate) use crate::fetch::{NO_BODY, NO_HEADERS, Validators};
pub use crate::post::{Post, PostField, PostTable};
pub use crate::query::{QueryExpr, QueryField, QueryOrder, QueryTable};
pub use crate::thread::{Thread, ThreadField, ThreadTable};

pub(crate) const UNSET_ID: i64 = -1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
/// Board software family. It decides how board lists, threads and posts are read.
pub enum BoardType {
  /// 2ch-like behavior
  Giko = Self::KEY_GIKO,
}

impl BoardType {
  pub(crate) const ALL: [BoardType; 1] = [BoardType::Giko];
  const NAME_GIKO: &'static str = "giko";
  const KEY_GIKO: u8 = 1;

  #[inline]
  /// Name used in the database and in text, such as `giko`.
  pub const fn name(&self) -> &'static str {
    match self {
      Self::Giko => Self::NAME_GIKO,
    }
  }

  #[inline]
  /// Number stored in the database.
  pub const fn key(&self) -> u8 {
    match self {
      Self::Giko => Self::KEY_GIKO,
    }
  }

  /// User agent sent when fetching from this board type.
  pub fn user_agent(&self) -> Cow<'static, str> {
    match self {
      // 5ch-style boards only answer clients that identify as Monazilla.
      BoardType::Giko => Cow::Owned(format!(
        "Monazilla/1.0 {}/{}",
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION")
      )),
    }
  }
}

impl FromStr for BoardType {
  type Err = Error;

  fn from_str(s: &str) -> Result<Self, Self::Err> {
    match s {
      Self::NAME_GIKO => Ok(Self::Giko),
      _ => Err(Error::InvalidBoardType),
    }
  }
}

impl TryFrom<u8> for BoardType {
  type Error = Error;

  fn try_from(value: u8) -> Result<Self, Self::Error> {
    match value {
      Self::KEY_GIKO => Ok(Self::Giko),
      _ => Err(Error::InvalidBoardType),
    }
  }
}

impl Display for BoardType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str(self.name())
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
/// One page of results and the cursor for the next page.
pub struct Page<T> {
  items: Vec<T>,
  next: Option<i64>,
}

#[derive(
  Debug, Clone, PartialOrd, Ord, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
/// Identifies a board by its board set and its id.
pub struct BoardId {
  board_set_id: i64,
  id: i64,
}

impl BoardId {
  /// Board set the item belongs to.
  pub fn board_set_id(&self) -> i64 {
    self.board_set_id
  }

  /// Id of the item in the database.
  pub fn id(&self) -> i64 {
    self.id
  }
}

impl From<(i64, i64)> for BoardId {
  fn from(value: (i64, i64)) -> Self {
    Self {
      board_set_id: value.0,
      id: value.1,
    }
  }
}

impl<T: AttrsExt> From<Board<T>> for BoardId {
  fn from(value: Board<T>) -> Self {
    Self {
      board_set_id: value.board_set_id(),
      id: value.id(),
    }
  }
}

impl<T: AttrsExt> From<&Board<T>> for BoardId {
  fn from(value: &Board<T>) -> Self {
    Self {
      board_set_id: value.board_set_id(),
      id: value.id(),
    }
  }
}

impl<T: AttrsExt> From<Thread<T>> for BoardId {
  fn from(value: Thread<T>) -> Self {
    Self {
      board_set_id: value.board_set_id(),
      id: value.board_id(),
    }
  }
}

impl<T: AttrsExt> From<&Thread<T>> for BoardId {
  fn from(value: &Thread<T>) -> Self {
    Self {
      board_set_id: value.board_set_id(),
      id: value.board_id(),
    }
  }
}

impl From<ThreadId> for BoardId {
  fn from(value: ThreadId) -> Self {
    Self {
      board_set_id: value.board_set_id(),
      id: value.board_id(),
    }
  }
}

impl From<&ThreadId> for BoardId {
  fn from(value: &ThreadId) -> Self {
    Self {
      board_set_id: value.board_set_id(),
      id: value.board_id(),
    }
  }
}

impl Display for BoardId {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_fmt(format_args!("{}:{}", self.board_set_id(), self.id()))
  }
}

#[derive(
  Debug, Clone, PartialOrd, Ord, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
/// Identifies a thread by its board set, board and id.
pub struct ThreadId {
  board_set_id: i64,
  board_id: i64,
  id: i64,
}

impl ThreadId {
  /// Board set the item belongs to.
  pub fn board_set_id(&self) -> i64 {
    self.board_set_id
  }

  /// Board the thread belongs to.
  pub fn board_id(&self) -> i64 {
    self.board_id
  }

  /// Id of the item in the database.
  pub fn id(&self) -> i64 {
    self.id
  }
}

impl From<(i64, i64, i64)> for ThreadId {
  fn from(value: (i64, i64, i64)) -> Self {
    Self {
      board_set_id: value.0,
      board_id: value.1,
      id: value.2,
    }
  }
}

impl<T: AttrsExt> From<Thread<T>> for ThreadId {
  fn from(value: Thread<T>) -> Self {
    Self {
      board_set_id: value.board_set_id(),
      board_id: value.board_id(),
      id: value.id(),
    }
  }
}

impl<T: AttrsExt> From<&Thread<T>> for ThreadId {
  fn from(value: &Thread<T>) -> Self {
    Self {
      board_set_id: value.board_set_id(),
      board_id: value.board_id(),
      id: value.id(),
    }
  }
}

impl Display for ThreadId {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_fmt(format_args!(
      "{}:{}:{}",
      self.board_set_id(),
      self.board_id(),
      self.id()
    ))
  }
}

#[derive(
  Debug, Clone, PartialOrd, Ord, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
/// Identifies a thread by its board set, board and id.
pub struct PostId {
  board_set_id: i64,
  board_id: i64,
  thread_id: i64,
  id: i64,
}

impl PostId {
  /// Board set database ID of the item belongs to.
  pub fn board_set_id(&self) -> i64 {
    self.board_set_id
  }

  /// Board database ID of the item belongs to.
  pub fn board_id(&self) -> i64 {
    self.board_id
  }

  /// Thread database ID of the item belongs to.
  pub fn thread_id(&self) -> i64 {
    self.thread_id
  }

  /// Database ID of the item.
  pub fn id(&self) -> i64 {
    self.id
  }
}

impl From<(i64, i64, i64, i64)> for PostId {
  fn from(value: (i64, i64, i64, i64)) -> Self {
    Self {
      board_set_id: value.0,
      board_id: value.1,
      thread_id: value.2,
      id: value.3,
    }
  }
}

impl<T: AttrsExt> From<Post<T>> for PostId {
  fn from(value: Post<T>) -> Self {
    Self {
      board_set_id: value.board_set_id(),
      board_id: value.board_id(),
      thread_id: value.thread_id(),
      id: value.id(),
    }
  }
}

impl<T: AttrsExt> From<&Post<T>> for PostId {
  fn from(value: &Post<T>) -> Self {
    Self {
      board_set_id: value.board_set_id(),
      board_id: value.board_id(),
      thread_id: value.thread_id(),
      id: value.id(),
    }
  }
}

impl Display for PostId {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_fmt(format_args!(
      "{}:{}:{}:{}",
      self.board_set_id(),
      self.board_id(),
      self.thread_id(),
      self.id()
    ))
  }
}

// Common types

#[derive(Debug, thiserror::Error)]
/// Errors returned by kanichan.
pub enum Error {
  /// The fetcher could not complete the request.
  #[error("Fetch error: {0}")]
  Fetch(String),
  /// SQLite rejected a statement or could not open the database.
  #[error("Store error: {0}")]
  Store(#[from] rusqlite::Error),
  /// A stored value could not be read as the expected type.
  #[error("Store conversion error: {0}")]
  StoreFromSql(#[from] rusqlite::types::FromSqlError),
  #[error("board not found")]
  /// `BoardNotFound`.
  BoardNotFound,
  #[error("thread not found")]
  /// `ThreadNotFound`.
  ThreadNotFound,
  #[error("board set already exists")]
  /// `BoardSetExists`.
  BoardSetExists,
  #[error("board set not found")]
  /// `BoardSetNotFound`.
  BoardSetNotFound,
  #[error("Invalid board type")]
  /// `InvalidBoardType`.
  InvalidBoardType,
  #[error("Invalid import type")]
  /// `InvalidImportType`.
  InvalidImportType,
  #[error("Invalid sort direction")]
  /// `InvalidSortDirection`.
  InvalidSortDirection,
  #[error("Invalid url")]
  /// `InvalidUrl`.
  InvalidUrl,
  /// A URL could not be parsed.
  #[error("URL parse error")]
  UrlParse(#[from] url::ParseError),
  /// A file or the request body could not be read or written.
  #[error("IO error: {0}")]
  Io(#[from] std::io::Error),
  /// An integer did not fit the type it was converted to.
  #[error("Integer conversion error: {0}")]
  TryFromInt(#[from] std::num::TryFromIntError),
  /// The system clock is before the Unix epoch.
  #[error("System time error")]
  SystemTime(#[from] std::time::SystemTimeError),
  /// Attributes could not be read from or written to the `attrs` column.
  #[error("Attributes error: {0}")]
  Attrs(Box<dyn std::error::Error + Send + Sync>),
  #[error("Invalid attrs path")]
  /// `InvalidAttrsPath`.
  InvalidAttrsPath,
  /// An error that has no more specific variant.
  #[error("Unknown error {0}")]
  Unknown(String),
}

#[derive(Debug)]
/// The boards database and the fetchers used to read boards.
///
/// `F` supplies a [`Fetcher`] for each [`BoardType`].
pub struct BoardContext<F> {
  boards_file: PathBuf,
  busy_timeout: Duration,
  connection: Connection,
  fetcher_supplier: F,
  /// Validators of the last stored `subject.txt` of each board, by board id.
  subject_validators: RefCell<HashMap<i64, Validators>>,
  /// Validators of the last stored dat of each thread, by thread id.
  dat_validators: RefCell<HashMap<i64, Validators>>,
}

impl<F, C> BoardContext<F>
where
  F: Fn(&BoardType) -> C,
  C: Fetcher,
{
  /// Opens or creates the database at `boards_file` and applies the schema.
  pub fn try_new(
    boards_file: impl AsRef<Path>,
    busy_timeout: Duration,
    fetcher_supplier: F,
  ) -> Result<Self, Error> {
    Ok(Self {
      boards_file: boards_file.as_ref().to_path_buf(),
      busy_timeout,
      connection: store::init(boards_file.as_ref(), busy_timeout)?,
      fetcher_supplier,
      subject_validators: RefCell::default(),
      dat_validators: RefCell::default(),
    })
  }

  /// The underlying SQLite connection.
  pub fn connection(&self) -> &Connection {
    &self.connection
  }

  /// The fetcher for `board_type`.
  pub fn fetcher(&self, board_type: &BoardType) -> C {
    (self.fetcher_supplier)(board_type)
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
/// Direction of a sort column.
pub enum SortDirection {
  /// Smallest first.
  Asc = 1,
  /// Largest first.
  Desc = 2,
}

impl SortDirection {
  const NAME_ASC: &'static str = "asc";
  const NAME_DESC: &'static str = "desc";

  #[inline]
  pub(crate) fn name(&self) -> &'static str {
    match self {
      Self::Asc => Self::NAME_ASC,
      Self::Desc => Self::NAME_DESC,
    }
  }

  #[inline]
  pub(crate) fn key(&self) -> u8 {
    *self as u8
  }
}

impl Display for SortDirection {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str(self.name())
  }
}

impl FromStr for SortDirection {
  type Err = Error;

  fn from_str(s: &str) -> Result<Self, Self::Err> {
    match s {
      Self::NAME_ASC => Ok(Self::Asc),
      Self::NAME_DESC => Ok(Self::Desc),
      _ => Err(Error::InvalidSortDirection),
    }
  }
}

#[derive(Debug, Clone)]
struct BoardsForImport<T: AttrsExt = Empty> {
  board_set: BoardSet<T>,
  categories: Vec<Category<T>>,
  board_categories: Vec<CategoryBoard<T>>,
  boards: Vec<Board<T>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
/// Format of a board list passed to [`BoardSet::import`].
pub enum ImportType {
  /// A `bbsmenu.html` file.
  BbsMenu = Self::KEY_BBSMENU,
}

impl ImportType {
  const NAME_BBSMENU: &'static str = "bbsmenu";
  const KEY_BBSMENU: u8 = 1;

  #[inline]
  /// Name used in the database and in text, such as `giko`.
  pub const fn name(&self) -> &'static str {
    match self {
      Self::BbsMenu => Self::NAME_BBSMENU,
    }
  }

  #[inline]
  /// Number stored in the database.
  pub const fn key(&self) -> u8 {
    match self {
      Self::BbsMenu => Self::KEY_BBSMENU,
    }
  }
}

impl Display for ImportType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str(self.name())
  }
}

impl FromStr for ImportType {
  type Err = Error;

  fn from_str(s: &str) -> Result<Self, Self::Err> {
    match s {
      Self::NAME_BBSMENU => Ok(Self::BbsMenu),
      _ => Err(Error::InvalidImportType),
    }
  }
}

impl TryFrom<u8> for ImportType {
  type Error = Error;

  fn try_from(value: u8) -> Result<Self, Self::Error> {
    match value {
      Self::KEY_BBSMENU => Ok(Self::BbsMenu),
      _ => Err(Error::InvalidImportType),
    }
  }
}

// Utilities

#[inline]
fn now() -> Result<i64, Error> {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)?
    .as_millis()
    .try_into()
    .map_err(Error::from)
}
