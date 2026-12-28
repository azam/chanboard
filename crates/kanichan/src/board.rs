use crate::{
  AttrsExt, BoardContext, BoardType, Empty, Error, Fetcher, QueryExpr, QueryOrder, QueryTable,
  Thread, Validators,
};

/// The `boards` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardTable;

/// A column of `boards`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardField {
  /// The `board set id` column.
  BoardSetId,
  /// The `id` column.
  Id,
  /// The `key` column.
  Key,
  /// The `title` column.
  Title,
  /// The `server` column.
  Server,
  /// The `fetched at` column.
  FetchedAt,
  /// The `is deleted` column.
  IsDeleted,
}

impl QueryTable for BoardTable {
  type Field = BoardField;

  fn table_name() -> &'static str {
    "boards"
  }

  fn column(field: Self::Field) -> &'static str {
    match field {
      BoardField::BoardSetId => "board_set_id",
      BoardField::Id => "id",
      BoardField::Key => "key",
      BoardField::Title => "title",
      BoardField::Server => "server",
      BoardField::FetchedAt => "fetched_at",
      BoardField::IsDeleted => "is_deleted",
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
/// A board in a board set.
pub struct Board<T = Empty>
where
  T: AttrsExt,
{
  board_set_id: i64,
  board_type: BoardType,
  id: i64,
  key: String,
  title: String,
  server: Option<String>,
  fetched_at: Option<i64>,
  is_deleted: bool,
  attrs: Option<T>,
}

impl<T: AttrsExt> Board<T> {
  pub(crate) fn new(
    board_set_id: i64,
    board_type: BoardType,
    id: i64,
    key: String,
    title: String,
    server: Option<String>,
    fetched_at: Option<i64>,
    is_deleted: bool,
    attrs: Option<T>,
  ) -> Self {
    Self {
      board_set_id,
      board_type,
      id,
      key,
      title,
      server,
      fetched_at,
      is_deleted,
      attrs,
    }
  }

  /// Board set the row belongs to.
  pub fn board_set_id(&self) -> i64 {
    self.board_set_id
  }

  /// Board software family of the board set.
  pub fn board_type(&self) -> BoardType {
    self.board_type
  }

  /// Id of the row in the database.
  pub fn id(&self) -> i64 {
    self.id
  }

  /// Board or thread key used in URLs.
  pub fn key(&self) -> &str {
    &self.key
  }

  /// Title.
  pub fn title(&self) -> &str {
    &self.title
  }

  /// Server that hosts the board, when the board list gives one.
  pub fn server(&self) -> Option<&str> {
    self.server.as_deref()
  }

  /// When the row was last fetched, in milliseconds since the Unix epoch.
  pub fn fetched_at(&self) -> Option<i64> {
    self.fetched_at
  }

  /// Whether the row was missing from the last fetch.
  pub fn is_deleted(&self) -> bool {
    self.is_deleted
  }

  /// Attributes stored on the row, if any.
  pub fn attrs(&self) -> Option<&T> {
    self.attrs.as_ref()
  }

  /// The board's page. Relative links in its posts resolve against it.
  pub fn url(&self, board_type: BoardType) -> Result<String, Error> {
    match board_type {
      BoardType::Giko => crate::giko::board_url(self),
    }
  }

  /// The page of `thread` on this board.
  pub fn thread_url<U: AttrsExt>(
    &self,
    board_type: BoardType,
    thread: &Thread<U>,
  ) -> Result<String, Error> {
    match board_type {
      BoardType::Giko => crate::giko::thread_url(self, thread),
    }
  }

  /// Boards that match `expr`.
  ///
  /// `expr` of `None` matches every board. `order` lists the sort columns. `None` and an empty
  /// slice leave the row order unspecified.
  pub fn query<F, C>(
    bcx: &BoardContext<F>,
    expr: Option<&QueryExpr<BoardTable>>,
    order: Option<&[QueryOrder<BoardTable>]>,
  ) -> Result<Vec<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::board::query(bcx.connection(), expr, order)
  }

  /// Replaces the `attrs` of one board.
  pub fn set_attrs<F, C>(
    bcx: &BoardContext<F>,
    board_set_id: i64,
    board_id: i64,
    attrs: Option<T>,
  ) -> Result<Option<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::board::set_attrs(bcx.connection(), board_set_id, board_id, attrs.as_ref())
  }

  /// The row with this id, or `None`.
  pub fn get<F, C>(
    bcx: &BoardContext<F>,
    board_set_id: i64,
    board_id: i64,
  ) -> Result<Option<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::board::get(bcx.connection(), board_set_id, board_id)
  }

  /// Fetches the board's thread list without storing it.
  pub async fn fetch_threads<U, F, C>(&self, bcx: &BoardContext<F>) -> Result<Vec<Thread<U>>, Error>
  where
    U: AttrsExt,
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    let board_type = self.board_type();
    let fetcher = bcx.fetcher(&board_type);
    match board_type {
      BoardType::Giko => crate::giko::fetch_threads(&fetcher, self, &Validators::default()).await,
    }
    // Without validators there is nothing to be unchanged from.
    .map(|fetched| fetched.map(|(threads, _)| threads).unwrap_or_default())
  }

  /// Fetches the board's thread list and stores it.
  ///
  /// Returns `None`, and stores nothing, when the server says that the list has not changed since
  /// `bcx` last stored it. That needs a [`Fetcher`] that sends the request headers and returns the
  /// response headers.
  pub async fn update_threads<U, F, C>(
    &self,
    bcx: &BoardContext<F>,
  ) -> Result<Option<Vec<Thread<U>>>, Error>
  where
    U: AttrsExt,
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    // Without stored threads the list is needed whether it changed or not.
    let validators = if self.threads_count(bcx)? > 0 {
      bcx.subject_validators.borrow().get(&self.id()).cloned()
    } else {
      None
    }
    .unwrap_or_default();
    let board_type = self.board_type();
    let fetcher = bcx.fetcher(&board_type);
    let fetched = match board_type {
      BoardType::Giko => crate::giko::fetch_threads(&fetcher, self, &validators).await?,
    };
    let Some((threads, validators)) = fetched else {
      println!("Board::update_threads: not modified");
      return Ok(None);
    };
    println!("Board::update_threads: {}", threads.len());
    let threads = crate::store::thread::upsert(bcx.connection(), threads)?;
    bcx
      .subject_validators
      .borrow_mut()
      .insert(self.id(), validators);
    Ok(Some(threads))
  }

  /// Number of stored threads of this board.
  pub fn threads_count<F, C>(&self, bcx: &BoardContext<F>) -> Result<i64, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::thread::count(bcx.connection(), self.board_set_id(), self.id())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::test_support::{FileServer, TestContext, context, ready};
  use crate::{AttrsExpr, AttrsPath, QueryField};

  const SEED: &str = r#"
    INSERT INTO board_sets (id, position, board_type, title) VALUES
      (1, 0, 'giko', 'one'), (2, 1, 'giko', 'two');
    INSERT INTO boards (board_set_id, id, key, title, server, fetched_at, is_deleted, attrs) VALUES
      (1, 1, 'c', 'B', 's2', 30, 0, CAST('{"is_starred":true,"rank":2}' AS BLOB)),
      (1, 2, 'a', 'C', NULL, 10, 1, CAST('{"is_starred":false,"rank":10}' AS BLOB)),
      (2, 3, 'b', 'A', 's1', NULL, 0, NULL);
  "#;

  fn field(field: BoardField) -> QueryField<BoardTable> {
    QueryExpr::field(field)
  }

  fn attr(name: &str) -> AttrsPath {
    AttrsExpr::key(name).unwrap()
  }

  /// Ids of the matching rows, in query order.
  fn ids(
    bcx: &TestContext,
    expr: Option<&QueryExpr<BoardTable>>,
    order: &[QueryOrder<BoardTable>],
  ) -> Vec<i64> {
    Board::<Empty>::query(bcx, expr, Some(order))
      .unwrap()
      .iter()
      .map(Board::id)
      .collect()
  }

  #[test]
  fn update_threads_skips_an_unchanged_board() {
    let server = FileServer::new(b"1577847600.dat<>title (1)\n");
    let dir = tempfile::tempdir().unwrap();
    let bcx = BoardContext::try_new(
      dir.path().join("boards.db"),
      std::time::Duration::from_secs(1),
      |_: &BoardType| server.clone(),
    )
    .unwrap();
    bcx.connection().execute_batch(SEED).unwrap();
    let board = Board::<Empty>::get(&bcx, 1, 1).unwrap().unwrap();
    // Number of threads returned, or `None` for an unchanged board.
    let update = || {
      ready(board.update_threads::<Empty, _, _>(&bcx))
        .unwrap()
        .map(|threads| threads.len())
    };

    assert_eq!(update(), Some(1));
    assert_eq!(update(), None);
    assert_eq!(board.threads_count(&bcx).unwrap(), 1);
    // `Last-Modified` stays the same, so only the `ETag` tells the change.
    server.set_etag("\"b\"");
    assert_eq!(update(), Some(1));
    assert_eq!(update(), None);
    // The threads are gone, so they are read again.
    bcx.connection().execute("DELETE FROM threads", []).unwrap();
    assert_eq!(update(), Some(1));
    assert_eq!(server.statuses(), [200, 304, 200, 304, 200]);
  }

  #[test]
  fn query_orders_by_every_field() {
    let bcx = context(SEED);
    // NULL sorts first. Equal values fall back to the id.
    for (field, asc, desc) in [
      (BoardField::BoardSetId, [1, 2, 3], [3, 1, 2]),
      (BoardField::Id, [1, 2, 3], [3, 2, 1]),
      (BoardField::Key, [2, 3, 1], [1, 3, 2]),
      (BoardField::Title, [3, 1, 2], [2, 1, 3]),
      (BoardField::Server, [2, 3, 1], [1, 3, 2]),
      (BoardField::FetchedAt, [3, 2, 1], [1, 2, 3]),
      (BoardField::IsDeleted, [1, 3, 2], [2, 1, 3]),
    ] {
      let by_id = QueryOrder::field(BoardField::Id);
      assert_eq!(
        ids(&bcx, None, &[QueryOrder::field(field), by_id.clone()]),
        asc,
        "{field:?} ascending"
      );
      assert_eq!(
        ids(&bcx, None, &[QueryOrder::field(field).desc(), by_id]),
        desc,
        "{field:?} descending"
      );
    }
  }

  #[test]
  fn query_filters_by_every_field() {
    let bcx = context(SEED);
    for (expr, expected) in [
      (field(BoardField::BoardSetId).eq(1), vec![1, 2]),
      (field(BoardField::Id).is_in([1, 3]), vec![1, 3]),
      (field(BoardField::Key).eq("a"), vec![2]),
      (field(BoardField::Title).ne("A"), vec![1, 2]),
      (field(BoardField::Server).is_null(), vec![2]),
      (field(BoardField::Server).like("s%"), vec![1, 3]),
      (field(BoardField::FetchedAt).between(10, 20), vec![2]),
      (field(BoardField::IsDeleted).eq(false), vec![1, 3]),
    ] {
      assert_eq!(
        ids(&bcx, Some(&expr), &[QueryOrder::field(BoardField::Id)]),
        expected,
        "{expr:?}"
      );
    }
  }

  #[test]
  fn query_filters_and_orders_by_attrs() {
    let bcx = context(SEED);
    let starred = QueryExpr::attrs(attr("is_starred").eq(true));
    assert_eq!(ids(&bcx, Some(&starred), &[]), [1]);
    // Numbers compare as numbers, so 10 is above 2. A missing value sorts first.
    assert_eq!(
      ids(&bcx, None, &[QueryOrder::attrs(attr("rank"))]),
      [3, 1, 2]
    );
    assert_eq!(
      ids(&bcx, None, &[QueryOrder::attrs(attr("rank")).desc()]),
      [2, 1, 3]
    );
  }

  #[test]
  fn query_combines_fields_and_attrs() {
    let bcx = context(SEED);
    let expr = field(BoardField::BoardSetId)
      .eq(1)
      .and(QueryExpr::attrs(attr("rank").ge(2)))
      .or(field(BoardField::Title).eq("A"));
    let order = [
      QueryOrder::field(BoardField::IsDeleted),
      QueryOrder::attrs(attr("rank")).desc(),
    ];
    assert_eq!(ids(&bcx, Some(&expr), &order), [1, 3, 2]);
    assert_eq!(ids(&bcx, Some(&expr.negate()), &order), [0i64; 0]);
  }

  #[test]
  fn query_without_expr_returns_every_board() {
    let bcx = context(SEED);
    assert_eq!(Board::<Empty>::query(&bcx, None, None).unwrap().len(), 3);
    assert_eq!(ids(&bcx, None, &[]).len(), 3);
  }

  #[test]
  fn query_filters_and_orders_by_nested_attrs() {
    let bcx = context(
      r#"
      INSERT INTO board_sets (id, position, board_type, title) VALUES (1, 0, 'giko', 'set');
      INSERT INTO boards (board_set_id, id, key, title, attrs) VALUES
        (1, 1, 'news', 'News', CAST('{"meta":{"rank":2,"label":"news"},"tags":["a","b"]}' AS BLOB)),
        (1, 2, 'talk', 'Talk', CAST('{"meta":{"rank":10,"label":"talk"},"tags":["c"]}' AS BLOB)),
        (1, 3, 'live', 'Live', NULL);
      "#,
    );
    let rank = AttrsExpr::key("meta").unwrap().key("rank").unwrap();
    let label = AttrsExpr::path("meta.label").unwrap();
    let first_tag = AttrsExpr::key("tags").unwrap().index(0);
    assert_eq!(
      ids(
        &bcx,
        Some(&QueryExpr::attrs(rank.clone().ge(2))),
        &[QueryOrder::field(BoardField::Id)]
      ),
      [1, 2]
    );
    assert_eq!(
      ids(&bcx, Some(&QueryExpr::attrs(label.eq("talk"))), &[]),
      [2]
    );
    assert_eq!(
      ids(&bcx, Some(&QueryExpr::attrs(first_tag.eq("a"))), &[]),
      [1]
    );
    // A missing nested value sorts first.
    assert_eq!(
      ids(&bcx, None, &[QueryOrder::attrs(rank.clone())]),
      [3, 1, 2]
    );
    assert_eq!(
      ids(&bcx, None, &[QueryOrder::attrs(rank).desc()]),
      [2, 1, 3]
    );
  }

  #[test]
  fn board_attrs_can_be_read_and_replaced() {
    let bcx = context(SEED);
    let board = Board::<crate::Blob>::get(&bcx, 1, 1).unwrap().unwrap();
    assert_eq!(board.key(), "c");
    let blob = crate::Blob::new(br#"{"is_starred":false}"#.to_vec());
    let updated = Board::set_attrs(&bcx, 1, 1, Some(blob.clone()))
      .unwrap()
      .unwrap();
    assert_eq!(updated.attrs(), Some(&blob));
    assert_eq!(
      Board::<crate::Blob>::get(&bcx, 1, 1)
        .unwrap()
        .unwrap()
        .attrs(),
      Some(&blob)
    );
    assert!(
      Board::<crate::Blob>::set_attrs(&bcx, 1, 99, None)
        .unwrap()
        .is_none()
    );
  }
}
