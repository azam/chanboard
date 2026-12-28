use crate::{
  AttrsExt, Board, BoardContext, BoardType, Empty, Error, Fetcher, Post, PostField, QueryExpr,
  QueryOrder, QueryTable, Validators,
};

/// The `threads` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadTable;

/// A field of a thread. `BoardSetId` comes from the board that owns the thread. `FetchedPostAt`,
/// `FetchedPostCount` and `Velocity` are not columns; they name inline SQL in the thread query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadField {
  /// The `board set id` column.
  BoardSetId,
  /// The `board id` column.
  BoardId,
  /// The `id` column.
  Id,
  /// The `key` column.
  Key,
  /// The `title` column.
  Title,
  /// The `created at` column.
  CreatedAt,
  /// The `fetched at` column.
  FetchedAt,
  /// The `post count` column.
  PostCount,
  /// When the newest fetched post was fetched. NULL without posts.
  FetchedPostAt,
  /// Highest position of the fetched posts. NULL without posts.
  FetchedPostCount,
  /// Posts per day since `CreatedAt`.
  Velocity,
  /// The `is deleted` column.
  IsDeleted,
  /// The `is archived` column.
  IsArchived,
}

impl QueryTable for ThreadTable {
  type Field = ThreadField;

  fn table_name() -> &'static str {
    "threads"
  }

  fn column(field: Self::Field) -> &'static str {
    match field {
      ThreadField::BoardSetId => "board_set_id",
      ThreadField::BoardId => "board_id",
      ThreadField::Id => "id",
      ThreadField::Key => "key",
      ThreadField::Title => "title",
      ThreadField::CreatedAt => "created_at",
      ThreadField::FetchedAt => "fetched_at",
      ThreadField::PostCount => "post_count",
      ThreadField::FetchedPostAt => "fetched_post_at",
      ThreadField::FetchedPostCount => "fetched_post_count",
      ThreadField::Velocity => "velocity",
      ThreadField::IsDeleted => "is_deleted",
      ThreadField::IsArchived => "is_archived",
    }
  }

  fn column_sql(field: Self::Field) -> String {
    match field {
      ThreadField::BoardSetId => "boards.board_set_id".to_string(),
      // Names given to the inline SQL in `store::thread::query`.
      ThreadField::FetchedPostAt | ThreadField::FetchedPostCount | ThreadField::Velocity => {
        Self::column(field).to_string()
      }
      other => format!("threads.{}", Self::column(other)),
    }
  }
}

#[derive(Debug, Clone, PartialEq)]
/// A thread on a board.
pub struct Thread<T = Empty>
where
  T: AttrsExt,
{
  board_set_id: i64,
  board_type: BoardType,
  board_id: i64,
  id: i64,
  key: String,
  title: Option<String>,
  created_at: i64,
  fetched_at: i64,
  post_count: Option<u64>,
  fetched_post_at: Option<i64>,
  fetched_post_count: Option<u64>,
  /// Posts per day since `created_at`. Computed on read with `unixepoch('subsec')`.
  /// Not a column: SQLite rejects the current time inside a `VIRTUAL` generated column.
  velocity: f64,
  is_deleted: bool,
  is_archived: bool,
  attrs: Option<T>,
}

impl<T: AttrsExt> Thread<T> {
  pub(crate) fn new(
    board_set_id: i64,
    board_type: BoardType,
    board_id: i64,
    id: i64,
    key: String,
    title: Option<String>,
    created_at: i64,
    fetched_at: i64,
    post_count: Option<u64>,
    fetched_post_at: Option<i64>,
    fetched_post_count: Option<u64>,
    velocity: f64,
    is_deleted: bool,
    is_archived: bool,
    attrs: Option<T>,
  ) -> Self {
    Self {
      board_set_id,
      board_type,
      board_id,
      id,
      key,
      title,
      created_at,
      fetched_at,
      post_count,
      fetched_post_at,
      fetched_post_count,
      velocity,
      is_deleted,
      is_archived,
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

  /// Board the row belongs to.
  pub fn board_id(&self) -> i64 {
    self.board_id
  }

  /// Id of the row in the database.
  pub fn id(&self) -> i64 {
    self.id
  }

  /// Board or thread key used in URLs.
  pub fn key(&self) -> &str {
    &self.key
  }

  /// HTML escaped title
  pub fn title(&self) -> Option<&str> {
    self.title.as_deref()
  }

  /// for 2ch, this is the thread key in epoch milliseconds
  pub fn created_at(&self) -> i64 {
    self.created_at
  }

  /// thread fetch timestamp, not post fetch timestamp
  pub fn fetched_at(&self) -> i64 {
    self.fetched_at
  }

  /// last known post count, value is from thread fetch, not post fetch
  pub fn post_count(&self) -> Option<u64> {
    self.post_count
  }

  /// post fetch timestamp
  pub fn fetched_post_at(&self) -> Option<i64> {
    self.fetched_post_at
  }

  /// fetched post count
  pub fn fetched_post_count(&self) -> Option<u64> {
    self.fetched_post_count
  }

  /// Posts per day since `created_at`. `0` until the thread is read back from the store.
  pub fn velocity(&self) -> f64 {
    self.velocity
  }

  /// Whether the row was missing from the last fetch.
  pub fn is_deleted(&self) -> bool {
    self.is_deleted
  }

  /// Whether the thread no longer accepts posts.
  pub fn is_archived(&self) -> bool {
    self.is_archived
  }

  /// Attributes stored on the row, if any.
  pub fn attrs(&self) -> Option<&T> {
    self.attrs.as_ref()
  }

  /// Inserts the row and returns it with its new id.
  pub fn create<F, C>(bcx: &BoardContext<F>, value: &Self) -> Result<Self, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::thread::create(bcx.connection(), value)
  }

  /// The row with this id, or `None`.
  pub fn get<F, C>(
    bcx: &BoardContext<F>,
    board_set_id: i64,
    board_id: i64,
    id: i64,
  ) -> Result<Option<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::thread::get(bcx.connection(), board_set_id, board_id, id)
  }

  /// Threads that match `expr`.
  ///
  /// `expr` of `None` matches every thread. `order` lists the sort columns. `None` and an empty
  /// slice leave the row order unspecified.
  pub fn query<F, C>(
    bcx: &BoardContext<F>,
    expr: Option<&QueryExpr<ThreadTable>>,
    order: Option<&[QueryOrder<ThreadTable>]>,
  ) -> Result<Vec<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::thread::query(bcx.connection(), expr, order)
  }

  /// Replaces the `attrs` of one thread.
  pub fn set_attrs<F, C>(
    bcx: &BoardContext<F>,
    board_set_id: i64,
    board_id: i64,
    id: i64,
    attrs: Option<T>,
  ) -> Result<Option<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::thread::set_attrs(bcx.connection(), board_set_id, board_id, id, attrs.as_ref())
  }

  /// Deletes the row and returns it.
  pub fn delete<F, C>(&self, bcx: &BoardContext<F>) -> Result<Self, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::thread::delete(bcx.connection(), self.id)
  }

  /// Number of stored threads of the board.
  pub fn count<F, C>(bcx: &BoardContext<F>, board_set_id: i64, board_id: i64) -> Result<i64, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::thread::count(bcx.connection(), board_set_id, board_id)
  }

  /// Fetches the thread's posts without storing them.
  pub async fn fetch_posts<B, P, F, C>(&self, bcx: &BoardContext<F>) -> Result<Vec<Post<P>>, Error>
  where
    B: AttrsExt,
    P: AttrsExt,
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    let board_type = self.board_type();
    let board =
      Board::<B>::get(bcx, self.board_set_id(), self.board_id())?.ok_or(Error::BoardNotFound)?;
    let fetcher = bcx.fetcher(&board_type);
    match board_type {
      BoardType::Giko => {
        crate::giko::fetch_posts(&fetcher, &board, self, &Validators::default()).await
      }
    }
    // Without validators there is nothing to be unchanged from.
    .map(|fetched| fetched.map(|fetched| fetched.posts).unwrap_or_default())
  }

  /// Fetches the thread's posts, stores them, and updates the thread's post count.
  ///
  /// Returns `None`, and stores nothing, when the server says that the thread has not changed since
  /// `bcx` last stored it. That needs a [`Fetcher`] that sends the request headers and
  /// returns the response headers.
  pub async fn update_posts<B, P, F, C>(
    &self,
    bcx: &BoardContext<F>,
  ) -> Result<Option<Vec<Post<P>>>, Error>
  where
    B: AttrsExt,
    P: AttrsExt,
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    let stored = Self::get(bcx, self.board_set_id(), self.board_id(), self.id())?;
    if stored.as_ref().is_some_and(Self::is_archived) {
      return crate::store::post::query::<P>(
        bcx.connection(),
        Some(
          &QueryExpr::field(PostField::BoardId)
            .eq(self.board_id())
            .and(QueryExpr::field(PostField::ThreadId).eq(self.id())),
        ),
        Some(&[QueryOrder::field(PostField::Position)]),
      )
      .map(Some);
    }
    // Without stored posts the dat is needed whether it changed or not.
    let validators = stored
      .and_then(|stored| stored.fetched_post_count())
      .and_then(|_| bcx.dat_validators.borrow().get(&self.id()).cloned())
      .unwrap_or_default();
    let board_type = self.board_type();
    let board =
      Board::<B>::get(bcx, self.board_set_id(), self.board_id())?.ok_or(Error::BoardNotFound)?;
    let fetcher = bcx.fetcher(&board_type);
    let fetched = match board_type {
      BoardType::Giko => crate::giko::fetch_posts(&fetcher, &board, self, &validators).await?,
    };
    let Some(fetched) = fetched else {
      println!("Thread::update_posts not modified");
      return Ok(None);
    };
    println!("Thread::update_posts post count {}", fetched.posts.len());
    let posts = crate::store::post::upsert(bcx.connection(), fetched.posts)?;
    crate::store::thread::update_from_posts::<T>(bcx.connection(), self.board_id(), self.id())?;
    if fetched.is_archived {
      crate::store::thread::set_archived(bcx.connection(), self.board_id(), self.id())?;
    }
    bcx
      .dat_validators
      .borrow_mut()
      .insert(self.id(), fetched.validators);
    Ok(Some(posts))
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
    INSERT INTO boards (board_set_id, id, key, title) VALUES (1, 1, 'a', 'A'), (2, 2, 'b', 'B');
    -- Created 1, 10 and 2 days ago: 100, 50 and 0 posts per day.
    INSERT INTO threads (
      board_id, id, key, title, created_at, fetched_at, post_count, is_deleted, is_archived, attrs
    ) VALUES
      (1, 1, '300', 'b', CAST(unixepoch('subsec') * 1000 AS INTEGER) - 86400000, 20, 100, 0, 0,
        CAST('{"is_starred":false,"is_scheduled":true}' AS BLOB)),
      (1, 2, '100', 'c', CAST(unixepoch('subsec') * 1000 AS INTEGER) - 864000000, 30, 500, 0, 1,
        CAST('{"is_starred":true,"is_scheduled":true}' AS BLOB)),
      (2, 3, '200', NULL, CAST(unixepoch('subsec') * 1000 AS INTEGER) - 172800000, 10, NULL, 1, 0,
        NULL);
    -- Thread 3 has no posts.
    INSERT INTO posts (board_id, thread_id, position, fetched_at) VALUES
      (1, 1, 1, 30), (1, 1, 2, 10), (1, 2, 7, 20);
  "#;

  fn field(field: ThreadField) -> QueryField<ThreadTable> {
    QueryExpr::field(field)
  }

  fn attr(name: &str) -> AttrsPath {
    AttrsExpr::key(name).unwrap()
  }

  /// Ids of the matching rows, in query order.
  fn ids(
    bcx: &TestContext,
    expr: Option<&QueryExpr<ThreadTable>>,
    order: &[QueryOrder<ThreadTable>],
  ) -> Vec<i64> {
    Thread::<Empty>::query(bcx, expr, Some(order))
      .unwrap()
      .iter()
      .map(Thread::id)
      .collect()
  }

  #[test]
  fn update_posts_skips_an_unchanged_thread() {
    let server = FileServer::new(b"n<>m<>2020/01/01 12:00:00<>body<>title\n");
    let dir = tempfile::tempdir().unwrap();
    let bcx = BoardContext::try_new(
      dir.path().join("boards.db"),
      std::time::Duration::from_secs(1),
      |_: &BoardType| server.clone(),
    )
    .unwrap();
    bcx
      .connection()
      .execute_batch(
        "INSERT INTO board_sets (id, position, board_type, title) VALUES (1, 0, 'giko', 'set');
        INSERT INTO boards (id, board_set_id, key, title, server)
          VALUES (1, 1, 'news', 'News', 'example.com');
        INSERT INTO threads (id, board_id, key, created_at, fetched_at)
          VALUES (1, 1, '1577847600', 0, 0);",
      )
      .unwrap();
    let thread = Thread::<Empty>::get(&bcx, 1, 1, 1).unwrap().unwrap();
    // Number of posts returned, or `None` for an unchanged thread.
    let update = || {
      ready(thread.update_posts::<Empty, Empty, _, _>(&bcx))
        .unwrap()
        .map(|posts| posts.len())
    };

    assert_eq!(update(), Some(1));
    assert_eq!(update(), None);
    // `Last-Modified` stays the same, so only the `ETag` tells the change.
    server.set_etag("\"b\"");
    assert_eq!(update(), Some(1));
    assert_eq!(update(), None);
    // The posts are gone, so they are read again.
    bcx.connection().execute("DELETE FROM posts", []).unwrap();
    assert_eq!(update(), Some(1));
    assert_eq!(server.statuses(), [200, 304, 200, 304, 200]);
  }

  #[test]
  fn query_orders_by_every_field() {
    let bcx = context(SEED);
    // NULL sorts first. Equal values fall back to the id.
    for (field, asc, desc) in [
      (ThreadField::BoardSetId, [1, 2, 3], [3, 1, 2]),
      (ThreadField::BoardId, [1, 2, 3], [3, 1, 2]),
      (ThreadField::Id, [1, 2, 3], [3, 2, 1]),
      (ThreadField::Key, [2, 3, 1], [1, 3, 2]),
      (ThreadField::Title, [3, 1, 2], [2, 1, 3]),
      (ThreadField::CreatedAt, [2, 3, 1], [1, 3, 2]),
      (ThreadField::FetchedAt, [3, 1, 2], [2, 1, 3]),
      (ThreadField::PostCount, [3, 1, 2], [2, 1, 3]),
      (ThreadField::FetchedPostAt, [3, 2, 1], [1, 2, 3]),
      (ThreadField::FetchedPostCount, [3, 1, 2], [2, 1, 3]),
      (ThreadField::Velocity, [3, 2, 1], [1, 2, 3]),
      (ThreadField::IsDeleted, [1, 2, 3], [3, 1, 2]),
      (ThreadField::IsArchived, [1, 3, 2], [2, 1, 3]),
    ] {
      let by_id = QueryOrder::field(ThreadField::Id);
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
      (field(ThreadField::BoardSetId).eq(2), vec![3]),
      (field(ThreadField::BoardId).eq(1), vec![1, 2]),
      (field(ThreadField::Id).not_in([2]), vec![1, 3]),
      (field(ThreadField::Key).eq("200"), vec![3]),
      (field(ThreadField::Title).is_not_null(), vec![1, 2]),
      (field(ThreadField::CreatedAt).gt(0), vec![1, 2, 3]),
      (field(ThreadField::FetchedAt).le(20), vec![1, 3]),
      (field(ThreadField::PostCount).ge(500), vec![2]),
      (field(ThreadField::FetchedPostAt).eq(30), vec![1]),
      (field(ThreadField::FetchedPostAt).is_null(), vec![3]),
      (field(ThreadField::FetchedPostCount).gt(2), vec![2]),
      (
        field(ThreadField::FetchedPostCount).is_in([2, 7]),
        vec![1, 2],
      ),
      (field(ThreadField::Velocity).gt(75.0), vec![1]),
      (field(ThreadField::Velocity).between(40.0, 60.0), vec![2]),
      (field(ThreadField::Velocity).eq(0.0), vec![3]),
      (field(ThreadField::IsDeleted).eq(true), vec![3]),
      (field(ThreadField::IsArchived).eq(false), vec![1, 3]),
    ] {
      assert_eq!(
        ids(&bcx, Some(&expr), &[QueryOrder::field(ThreadField::Id)]),
        expected,
        "{expr:?}"
      );
    }
  }

  #[test]
  fn query_returns_the_computed_values() {
    let bcx = context(SEED);
    let threads =
      Thread::<Empty>::query(&bcx, None, Some(&[QueryOrder::field(ThreadField::Id)])).unwrap();
    assert_eq!(
      threads
        .iter()
        .map(|thread| (thread.fetched_post_at(), thread.fetched_post_count()))
        .collect::<Vec<_>>(),
      [(Some(30), Some(2)), (Some(20), Some(7)), (None, None)]
    );
    // The clock moves between the seed and the query.
    for (thread, velocity) in threads.iter().zip([100.0, 50.0, 0.0]) {
      assert!(
        (thread.velocity() - velocity).abs() < 1.0,
        "{} is not near {velocity}",
        thread.velocity()
      );
    }
  }

  #[test]
  fn query_combines_columns_computed_fields_and_attrs() {
    let bcx = context(SEED);
    let expr = field(ThreadField::BoardSetId)
      .eq(1)
      .and(field(ThreadField::Velocity).gt(10.0))
      .and(QueryExpr::attrs(attr("is_scheduled").eq(true)))
      .and(field(ThreadField::FetchedPostCount).ge(2));
    let velocity = || QueryOrder::field(ThreadField::Velocity).desc();
    let starred = QueryOrder::attrs(attr("is_starred")).desc();
    assert_eq!(ids(&bcx, Some(&expr), &[velocity()]), [1, 2]);
    assert_eq!(ids(&bcx, Some(&expr), &[starred, velocity()]), [2, 1]);
    assert_eq!(
      ids(
        &bcx,
        Some(&field(ThreadField::Velocity).gt(75.0).negate()),
        &[velocity()]
      ),
      [2, 3]
    );
  }

  #[test]
  fn query_without_expr_returns_every_thread() {
    let bcx = context(SEED);
    assert_eq!(Thread::<Empty>::query(&bcx, None, None).unwrap().len(), 3);
    assert_eq!(ids(&bcx, None, &[]).len(), 3);
  }

  #[test]
  fn query_filters_and_orders_by_nested_attrs() {
    let bcx = context(
      r#"
      INSERT INTO board_sets (id, position, board_type, title) VALUES (1, 0, 'giko', 'set');
      INSERT INTO boards (board_set_id, id, key, title) VALUES (1, 1, 'a', 'A');
      INSERT INTO threads (board_id, id, key, title, created_at, fetched_at, attrs) VALUES
        (1, 1, '100', 'one', 1, 1, CAST('{"meta":{"score":2},"tags":["x"]}' AS BLOB)),
        (1, 2, '200', 'two', 1, 1, CAST('{"meta":{"score":8},"tags":["y","z"]}' AS BLOB)),
        (1, 3, '300', 'three', 1, 1, NULL);
      "#,
    );
    let score = AttrsExpr::key("meta").unwrap().key("score").unwrap();
    assert_eq!(
      ids(
        &bcx,
        Some(&QueryExpr::attrs(score.clone().gt(2))),
        &[QueryOrder::field(ThreadField::Id)]
      ),
      [2]
    );
    assert_eq!(
      ids(
        &bcx,
        Some(&QueryExpr::attrs(
          AttrsExpr::key("tags").unwrap().index(-1).eq("z")
        )),
        &[]
      ),
      [2]
    );
    assert_eq!(
      ids(&bcx, None, &[QueryOrder::attrs(score.clone())]),
      [3, 1, 2]
    );
    assert_eq!(
      ids(&bcx, None, &[QueryOrder::attrs(score).desc()]),
      [2, 1, 3]
    );
  }

  #[test]
  fn thread_can_be_created_read_updated_and_deleted() {
    let bcx = context(
      "INSERT INTO board_sets (id, position, board_type, title) VALUES (1, 0, 'giko', 'set');
       INSERT INTO boards (board_set_id, id, key, title) VALUES (1, 1, 'a', 'A');",
    );
    let created = Thread::<crate::Blob>::create(
      &bcx,
      &Thread::new(
        1,
        BoardType::Giko,
        1,
        -1,
        "100".into(),
        Some("title".into()),
        1_500,
        9,
        Some(3),
        None,
        None,
        0.0,
        false,
        false,
        None,
      ),
    )
    .unwrap();
    assert!(created.id() > 0);
    assert_eq!(created.key(), "100");
    assert_eq!(
      Thread::<crate::Blob>::get(&bcx, 1, 1, created.id())
        .unwrap()
        .unwrap()
        .title(),
      Some("title")
    );

    let blob = crate::Blob::new(br#"{"is_starred":true}"#.to_vec());
    let updated = Thread::set_attrs(&bcx, 1, 1, created.id(), Some(blob.clone()))
      .unwrap()
      .unwrap();
    assert_eq!(updated.attrs(), Some(&blob));
    assert!(
      Thread::<crate::Blob>::set_attrs(&bcx, 1, 1, 99, None)
        .unwrap()
        .is_none()
    );

    let deleted = created.delete(&bcx).unwrap();
    assert_eq!(deleted.id(), created.id());
    assert!(
      Thread::<crate::Blob>::get(&bcx, 1, 1, created.id())
        .unwrap()
        .is_none()
    );
  }
}
