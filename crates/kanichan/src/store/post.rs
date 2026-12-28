use rusqlite::{Connection, Row, params, params_from_iter};

use crate::store::{attrs, attrs_to_blob, query_clauses, required_u64, u64_to_int};
use crate::{AttrsExt, Error, Post, PostTable, QueryExpr, QueryOrder};

pub fn upsert<T: AttrsExt>(conn: &Connection, posts: Vec<Post<T>>) -> Result<Vec<Post<T>>, Error> {
  let tx = conn.unchecked_transaction()?;
  let mut stored = Vec::with_capacity(posts.len());
  {
    let mut stmt = tx.prepare(
      "INSERT INTO posts (
        board_id, thread_id, position, title, user_name, user_id, body, created_at, fetched_at, is_deleted, attrs
      )
      VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
      ON CONFLICT (board_id, thread_id, position) DO UPDATE SET
        is_deleted = excluded.is_deleted,
        title = CASE
          WHEN excluded.is_deleted THEN posts.title
          ELSE excluded.title
        END,
        user_name = CASE
          WHEN excluded.is_deleted THEN posts.user_name
          ELSE excluded.user_name
        END,
        user_id = CASE
          WHEN excluded.is_deleted THEN posts.user_id
          ELSE excluded.user_id
        END,
        body = CASE
          WHEN excluded.is_deleted THEN posts.body
          ELSE excluded.body
        END,
        created_at = CASE
          WHEN excluded.is_deleted THEN posts.created_at
          ELSE excluded.created_at
        END,
        fetched_at = excluded.fetched_at,
        attrs = COALESCE(excluded.attrs, posts.attrs)
      RETURNING (
        SELECT b.board_set_id
        FROM boards b
        WHERE b.id = posts.board_id
      ), (
        SELECT bs.board_type
        FROM boards b
        JOIN board_sets bs ON bs.id = b.board_set_id
        WHERE b.id = posts.board_id
      ), posts.board_id, posts.thread_id, posts.id, posts.position, posts.title, posts.user_name, posts.user_id,
      posts.body, posts.created_at, posts.fetched_at, posts.is_deleted, posts.is_archived, posts.attrs",
    )?;
    for post in &posts {
      let rows = stmt.query_and_then(
        params![
          post.board_id(),
          post.thread_id(),
          u64_to_int(post.position())?,
          post.title(),
          post.user_name(),
          post.user_id(),
          post.body(),
          post.created_at(),
          post.fetched_at(),
          post.is_deleted(),
          attrs_to_blob(post.attrs())?,
        ],
        map_row,
      )?;
      for row in rows {
        stored.push(row?);
      }
    }
  }
  tx.commit()?;
  Ok(stored)
}

pub(crate) fn query<T: AttrsExt>(
  conn: &Connection,
  expr: Option<&QueryExpr<PostTable>>,
  order: Option<&[QueryOrder<PostTable>]>,
) -> Result<Vec<Post<T>>, Error> {
  let (where_sql, order_sql, params) = query_clauses(expr, order);
  let sql = format!(
    "SELECT boards.board_set_id, board_sets.board_type, posts.board_id, posts.thread_id, posts.id, posts.position,
      posts.title, posts.user_name, posts.user_id, posts.body, posts.created_at, posts.fetched_at,
      posts.is_deleted, posts.is_archived, posts.attrs
      FROM posts
      JOIN boards ON boards.id = posts.board_id
      JOIN board_sets ON board_sets.id = boards.board_set_id{where_sql}{order_sql}"
  );
  conn
    .prepare(&sql)?
    .query_and_then(params_from_iter(params), map_row)?
    .collect()
}

#[inline]
fn map_row<T: AttrsExt>(row: &Row<'_>) -> Result<Post<T>, Error> {
  Ok(Post::new(
    row.get(0)?,
    row.get(1)?,
    row.get(2)?,
    row.get(3)?,
    row.get(4)?,
    required_u64(row, 5)?,
    row.get(6)?,
    row.get(7)?,
    row.get(8)?,
    row.get(9)?,
    row.get(10)?,
    row.get(11)?,
    row.get(12)?,
    row.get(13)?,
    attrs(row, 14)?,
  ))
}

#[cfg(test)]
mod tests {
  use std::time::Duration;

  use super::super::init;
  use super::*;
  use crate::{Empty, PostField};

  fn connection() -> Connection {
    let dir = tempfile::tempdir().expect("Failed creating temporary directory");
    let conn = init(&dir.path().join("boards.db"), Duration::from_secs(1)).unwrap();
    conn
      .execute(
        "INSERT INTO board_sets (position, board_type, title) VALUES (0, 'giko', 'set')",
        [],
      )
      .unwrap();
    conn
      .execute(
        "INSERT INTO boards (board_set_id, key, title) VALUES (1, 'news', 'News')",
        [],
      )
      .unwrap();
    conn
      .execute(
        "INSERT INTO threads (board_id, key, title, created_at, fetched_at) VALUES (1, '100', 'thread', 1500, 9)",
        [],
      )
      .unwrap();
    conn
  }

  fn post(body: &str) -> Post {
    Post::new(
      0,
      crate::BoardType::Giko,
      1,
      1,
      -1,
      1,
      Some("title".into()),
      Some("name".into()),
      Some("abc".into()),
      Some(body.into()),
      Some(1_500_000),
      9,
      false,
      false,
      None,
    )
  }

  #[test]
  fn upsert_inserts_and_keeps_star() {
    let conn = connection();
    assert!(upsert::<Empty>(&conn, Vec::new()).unwrap().is_empty());

    let inserted = upsert(&conn, vec![post("hello")]).unwrap();
    assert_eq!(inserted.len(), 1);
    assert_eq!(inserted[0].board_set_id(), 1);
    assert_eq!(inserted[0].board_type(), crate::BoardType::Giko);
    assert_eq!(inserted[0].board_id(), 1);
    assert_eq!(inserted[0].thread_id(), 1);
    assert!(inserted[0].id() > 0);
    assert_eq!(inserted[0].position(), 1);
    assert_eq!(inserted[0].body(), Some("hello"));
    assert_eq!(inserted[0].created_at(), Some(1_500_000));
    let edited = Post::<Empty>::new(
      0,
      crate::BoardType::Giko,
      1,
      1,
      -1,
      1,
      Some("title".into()),
      Some("name".into()),
      Some("abc".into()),
      Some("edited".into()),
      Some(1_500_000),
      20,
      false,
      false,
      None,
    );
    let updated = upsert(&conn, vec![edited]).unwrap();
    assert_eq!(updated[0].id(), inserted[0].id());
    assert_eq!(updated[0].body(), Some("edited"));
    assert_eq!(updated[0].fetched_at(), 20);

    let deleted = Post::<Empty>::new(
      0,
      crate::BoardType::Giko,
      1,
      1,
      -1,
      1,
      Some("title".into()),
      Some("name".into()),
      Some("abc".into()),
      Some("gone".into()),
      None,
      30,
      true,
      false,
      None,
    );
    let kept = upsert(&conn, vec![deleted]).unwrap();
    assert!(kept[0].is_deleted());
    assert_eq!(kept[0].body(), Some("edited"));
    assert_eq!(kept[0].title(), Some("title"));
    assert_eq!(kept[0].user_name(), Some("name"));
    assert_eq!(kept[0].user_id(), Some("abc"));
    assert_eq!(kept[0].created_at(), Some(1_500_000));
    assert_eq!(kept[0].fetched_at(), 30);
  }

  #[test]
  fn query_returns_one_thread_in_position_order() {
    let conn = connection();
    conn
      .execute(
        "INSERT INTO threads (board_id, key, title, created_at, fetched_at) VALUES (1, '200', 'other', 1500, 9)",
        [],
      )
      .unwrap();

    let third = Post::<Empty>::new(
      0,
      crate::BoardType::Giko,
      1,
      1,
      -1,
      3,
      Some("title".into()),
      Some("name".into()),
      Some("abc".into()),
      Some("third".into()),
      Some(1_500_000),
      9,
      false,
      false,
      None,
    );
    let first = Post::new(
      0,
      crate::BoardType::Giko,
      1,
      1,
      -1,
      1,
      Some("title".into()),
      Some("name".into()),
      Some("abc".into()),
      Some("first".into()),
      Some(1_500_000),
      9,
      false,
      false,
      None,
    );
    let second = Post::new(
      0,
      crate::BoardType::Giko,
      1,
      1,
      -1,
      2,
      Some("title".into()),
      Some("name".into()),
      Some("abc".into()),
      Some("second".into()),
      Some(1_500_000),
      9,
      false,
      false,
      None,
    );
    let other = Post::new(
      0,
      crate::BoardType::Giko,
      1,
      2,
      -1,
      1,
      Some("title".into()),
      Some("name".into()),
      Some("abc".into()),
      Some("other".into()),
      Some(1_500_000),
      9,
      false,
      false,
      None,
    );
    upsert(&conn, vec![third, first, second, other]).unwrap();

    let posts_of = |thread_id: i64| {
      query::<Empty>(
        &conn,
        Some(
          &QueryExpr::field(PostField::BoardId)
            .eq(1)
            .and(QueryExpr::field(PostField::ThreadId).eq(thread_id)),
        ),
        Some(&[QueryOrder::field(PostField::Position)]),
      )
      .unwrap()
    };
    let listed = posts_of(1);
    assert_eq!(
      listed
        .iter()
        .map(|post| post.position())
        .collect::<Vec<_>>(),
      vec![1, 2, 3]
    );
    assert_eq!(
      listed.iter().map(|post| post.body()).collect::<Vec<_>>(),
      vec![Some("first"), Some("second"), Some("third")]
    );
    assert!(listed.iter().all(|post| post.thread_id() == 1));
    assert!(posts_of(99).is_empty());
  }

  #[test]
  fn query_filters_posts_by_thread() {
    let conn = connection();
    upsert(&conn, vec![post("hello")]).unwrap();
    let matched = query::<Empty>(
      &conn,
      Some(&QueryExpr::field(crate::PostField::ThreadId).eq(1)),
      Some(&[crate::QueryOrder::field(crate::PostField::Position)]),
    )
    .unwrap();
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].body(), Some("hello"));
    assert_eq!(matched[0].board_set_id(), 1);
  }
}
