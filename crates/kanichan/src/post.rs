use crate::{
  AttrsExt, BoardContext, BoardType, Empty, Error, Fetcher, QueryExpr, QueryOrder, QueryTable,
};

/// The `posts` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostTable;

/// A column of `posts`. `BoardSetId` comes from the board that owns the post.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostField {
  /// The `board set id` column.
  BoardSetId,
  /// The `board id` column.
  BoardId,
  /// The `thread id` column.
  ThreadId,
  /// The `id` column.
  Id,
  /// The `position` column.
  Position,
  /// The `title` column.
  Title,
  /// The `user name` column.
  UserName,
  /// The `user id` column.
  UserId,
  /// The `body` column.
  Body,
  /// The `created at` column.
  CreatedAt,
  /// The `fetched at` column.
  FetchedAt,
  /// The `is deleted` column.
  IsDeleted,
  /// The `is archived` column.
  IsArchived,
}

impl QueryTable for PostTable {
  type Field = PostField;

  fn table_name() -> &'static str {
    "posts"
  }

  fn column(field: Self::Field) -> &'static str {
    match field {
      PostField::BoardSetId => "board_set_id",
      PostField::BoardId => "board_id",
      PostField::ThreadId => "thread_id",
      PostField::Id => "id",
      PostField::Position => "position",
      PostField::Title => "title",
      PostField::UserName => "user_name",
      PostField::UserId => "user_id",
      PostField::Body => "body",
      PostField::CreatedAt => "created_at",
      PostField::FetchedAt => "fetched_at",
      PostField::IsDeleted => "is_deleted",
      PostField::IsArchived => "is_archived",
    }
  }

  fn column_sql(field: Self::Field) -> String {
    match field {
      PostField::BoardSetId => "boards.board_set_id".to_string(),
      other => format!("posts.{}", Self::column(other)),
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
/// One post of a thread.
pub struct Post<T = Empty>
where
  T: AttrsExt,
{
  board_set_id: i64,
  board_type: BoardType,
  board_id: i64,
  thread_id: i64,
  id: i64,
  position: u64,
  title: Option<String>,
  user_name: Option<String>,
  user_id: Option<String>,
  body: Option<String>,
  created_at: Option<i64>,
  fetched_at: i64,
  is_deleted: bool,
  is_archived: bool,
  attrs: Option<T>,
}

impl<T: AttrsExt> Post<T> {
  pub(crate) fn new(
    board_set_id: i64,
    board_type: BoardType,
    board_id: i64,
    thread_id: i64,
    id: i64,
    position: u64,
    title: Option<String>,
    user_name: Option<String>,
    user_id: Option<String>,
    body: Option<String>,
    created_at: Option<i64>,
    fetched_at: i64,
    is_deleted: bool,
    is_archived: bool,
    attrs: Option<T>,
  ) -> Self {
    Self {
      board_set_id,
      board_type,
      board_id,
      thread_id,
      id,
      position,
      title,
      user_name,
      user_id,
      body,
      created_at,
      fetched_at,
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

  /// Thread the post belongs to.
  pub fn thread_id(&self) -> i64 {
    self.thread_id
  }

  /// Id of the row in the database.
  pub fn id(&self) -> i64 {
    self.id
  }

  /// Position in its list, starting at 0.
  pub fn position(&self) -> u64 {
    self.position
  }

  /// Title.
  pub fn title(&self) -> Option<&str> {
    self.title.as_deref()
  }

  /// Name the poster entered.
  pub fn user_name(&self) -> Option<&str> {
    self.user_name.as_deref()
  }

  /// Poster id, such as the value after `ID:`.
  pub fn user_id(&self) -> Option<&str> {
    self.user_id.as_deref()
  }

  /// Body exactly as fetched, in the board type's markup.
  pub fn body(&self) -> Option<&str> {
    self.body.as_deref()
  }

  /// When the thread or post was created, in milliseconds since the Unix epoch.
  pub fn created_at(&self) -> Option<i64> {
    self.created_at
  }

  /// When the row was last fetched, in milliseconds since the Unix epoch.
  pub fn fetched_at(&self) -> i64 {
    self.fetched_at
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

  /// Posts that match `expr`.
  ///
  /// `expr` of `None` matches every post. `order` lists the sort columns. `None` and an empty
  /// slice leave the row order unspecified.
  pub fn query<F, C>(
    bcx: &BoardContext<F>,
    expr: Option<&QueryExpr<PostTable>>,
    order: Option<&[QueryOrder<PostTable>]>,
  ) -> Result<Vec<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::post::query(bcx.connection(), expr, order)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::test_support::{TestContext, context};
  use crate::{AttrsExpr, AttrsPath, QueryField};

  const SEED: &str = r#"
    INSERT INTO board_sets (id, position, board_type, title) VALUES
      (1, 0, 'giko', 'one'), (2, 1, 'giko', 'two');
    INSERT INTO boards (board_set_id, id, key, title) VALUES (1, 1, 'a', 'A'), (2, 2, 'b', 'B');
    INSERT INTO threads (board_id, id, key, created_at, fetched_at) VALUES
      (1, 1, '100', 0, 0), (2, 2, '200', 0, 0);
    INSERT INTO posts (
      board_id, thread_id, id, position, title, user_name, user_id, body, created_at, fetched_at,
      is_deleted, is_archived, attrs
    ) VALUES
      (1, 1, 1, 2, 't', 'bob', 'Y', 'hello', 20, 300, 0, 0, CAST('{"score":2}' AS BLOB)),
      (1, 1, 2, 10, NULL, 'alice', 'Z', 'zzz', NULL, 100, 1, 0, CAST('{"score":10}' AS BLOB)),
      (2, 2, 3, 1, 'a', NULL, 'X', 'a hello', 10, 200, 0, 1, NULL);
  "#;

  fn field(field: PostField) -> QueryField<PostTable> {
    QueryExpr::field(field)
  }

  fn attr(name: &str) -> AttrsPath {
    AttrsExpr::key(name).unwrap()
  }

  /// Ids of the matching rows, in query order.
  fn ids(
    bcx: &TestContext,
    expr: Option<&QueryExpr<PostTable>>,
    order: &[QueryOrder<PostTable>],
  ) -> Vec<i64> {
    Post::<Empty>::query(bcx, expr, Some(order))
      .unwrap()
      .iter()
      .map(Post::id)
      .collect()
  }

  #[test]
  fn query_orders_by_every_field() {
    let bcx = context(SEED);
    // NULL sorts first. Equal values fall back to the id.
    for (field, asc, desc) in [
      (PostField::BoardSetId, [1, 2, 3], [3, 1, 2]),
      (PostField::BoardId, [1, 2, 3], [3, 1, 2]),
      (PostField::ThreadId, [1, 2, 3], [3, 1, 2]),
      (PostField::Id, [1, 2, 3], [3, 2, 1]),
      (PostField::Position, [3, 1, 2], [2, 1, 3]),
      (PostField::Title, [2, 3, 1], [1, 3, 2]),
      (PostField::UserName, [3, 2, 1], [1, 2, 3]),
      (PostField::UserId, [3, 1, 2], [2, 1, 3]),
      (PostField::Body, [3, 1, 2], [2, 1, 3]),
      (PostField::CreatedAt, [2, 3, 1], [1, 3, 2]),
      (PostField::FetchedAt, [2, 3, 1], [1, 3, 2]),
      (PostField::IsDeleted, [1, 3, 2], [2, 1, 3]),
      (PostField::IsArchived, [1, 2, 3], [3, 1, 2]),
    ] {
      let by_id = QueryOrder::field(PostField::Id);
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
      (field(PostField::BoardSetId).eq(2), vec![3]),
      (field(PostField::BoardId).eq(1), vec![1, 2]),
      (field(PostField::ThreadId).eq(1), vec![1, 2]),
      (field(PostField::Id).gt(1), vec![2, 3]),
      (field(PostField::Position).lt(10), vec![1, 3]),
      (field(PostField::Title).is_null(), vec![2]),
      (field(PostField::UserName).eq("bob"), vec![1]),
      (field(PostField::UserId).is_in(["X", "Z"]), vec![2, 3]),
      (field(PostField::Body).like("%hello%"), vec![1, 3]),
      (field(PostField::CreatedAt).not_between(15, 25), vec![3]),
      (field(PostField::FetchedAt).ge(200), vec![1, 3]),
      (field(PostField::IsDeleted).eq(true), vec![2]),
      (field(PostField::IsArchived).eq(true), vec![3]),
    ] {
      assert_eq!(
        ids(&bcx, Some(&expr), &[QueryOrder::field(PostField::Id)]),
        expected,
        "{expr:?}"
      );
    }
  }

  #[test]
  fn query_filters_and_orders_by_attrs() {
    let bcx = context(SEED);
    let scored = QueryExpr::attrs(attr("score").gt(2));
    assert_eq!(ids(&bcx, Some(&scored), &[]), [2]);
    // Numbers compare as numbers, so 10 is above 2. A missing value sorts first.
    assert_eq!(
      ids(&bcx, None, &[QueryOrder::attrs(attr("score"))]),
      [3, 1, 2]
    );
    assert_eq!(
      ids(&bcx, None, &[QueryOrder::attrs(attr("score")).desc()]),
      [2, 1, 3]
    );
  }

  #[test]
  fn query_combines_fields_and_attrs() {
    let bcx = context(SEED);
    let expr = field(PostField::BoardSetId)
      .eq(1)
      .and(QueryExpr::attrs(attr("score").ge(2)))
      .or(field(PostField::Body).like("a %"));
    let order = [
      QueryOrder::field(PostField::IsDeleted),
      QueryOrder::attrs(attr("score")).desc(),
    ];
    assert_eq!(ids(&bcx, Some(&expr), &order), [1, 3, 2]);
  }

  #[test]
  fn query_without_expr_returns_every_post() {
    let bcx = context(SEED);
    assert_eq!(Post::<Empty>::query(&bcx, None, None).unwrap().len(), 3);
    assert_eq!(ids(&bcx, None, &[]).len(), 3);
  }
}
