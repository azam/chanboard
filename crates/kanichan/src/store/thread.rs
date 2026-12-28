use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};

use crate::store::{attrs, attrs_to_blob, optional_u64, optional_u64_to_int, query_clauses};
use crate::{AttrsExt, Error, QueryExpr, QueryOrder, Thread, ThreadTable};

pub fn create<T: AttrsExt>(conn: &Connection, value: &Thread<T>) -> Result<Thread<T>, Error> {
  conn.query_row_and_then(
    "INSERT INTO threads (board_id, key, title, created_at, fetched_at, post_count, is_deleted, attrs)
    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
    RETURNING (
      SELECT b.board_set_id
      FROM boards b
      WHERE b.id = threads.board_id
    ), (
      SELECT bs.board_type
      FROM boards b
      JOIN board_sets bs ON bs.id = b.board_set_id
      WHERE b.id = threads.board_id
    ), board_id, id, key, title, created_at, fetched_at, post_count, (
      SELECT MAX(p.fetched_at)
      FROM posts p
      WHERE p.thread_id = threads.id
    ), (
      SELECT MAX(p.position)
      FROM posts p
      WHERE p.thread_id = threads.id
    ),
    COALESCE(CAST(post_count AS REAL) / NULLIF(CAST(unixepoch('subsec') * 1000 AS INTEGER) - created_at, 0) * 86400000, 0.0),
    is_deleted, is_archived, attrs",
    params![
      value.board_id(),
      value.key(),
      value.title(),
      value.created_at(),
      value.fetched_at(),
      optional_u64_to_int(value.post_count())?,
      value.is_deleted(),
      attrs_to_blob(value.attrs())?,
    ],
    map_row,
  )
}

pub fn delete<T: AttrsExt>(conn: &Connection, id: i64) -> Result<Thread<T>, Error> {
  // TODO: cascade delete
  conn.query_row_and_then(
    "DELETE FROM threads
    WHERE threads.id = ?1
    RETURNING (
      SELECT b.board_set_id
      FROM boards b
      WHERE b.id = threads.board_id
    ), (
      SELECT bs.board_type
      FROM boards b
      JOIN board_sets bs ON bs.id = b.board_set_id
      WHERE b.id = threads.board_id
    ), threads.board_id, threads.id, threads.key, threads.title, threads.created_at,
    threads.fetched_at, threads.post_count, (
      SELECT MAX(p.fetched_at)
      FROM posts p
      WHERE p.thread_id = threads.id
    ), (
      SELECT MAX(p.position)
      FROM posts p
      WHERE p.thread_id = threads.id
    ),
    COALESCE(CAST(threads.post_count AS REAL) / NULLIF(CAST(unixepoch('subsec') * 1000 AS INTEGER) - threads.created_at, 0) * 86400000, 0.0),
    threads.is_deleted, threads.is_archived, threads.attrs",
    params![id],
    map_row,
  )
}

pub fn upsert<T: AttrsExt>(
  conn: &Connection,
  threads: Vec<Thread<T>>,
) -> Result<Vec<Thread<T>>, Error> {
  let tx = conn.unchecked_transaction()?;
  let mut stored = Vec::with_capacity(threads.len());
  {
    let mut stmt = tx.prepare(
      "INSERT INTO threads (
        board_id, key, title, created_at, fetched_at, post_count, is_deleted, attrs
      )
      VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
      ON CONFLICT (board_id, key) DO UPDATE SET
        is_deleted = excluded.is_deleted,
        title = CASE
          WHEN excluded.is_deleted THEN threads.title
          ELSE excluded.title
        END,
        created_at = CASE
          WHEN excluded.is_deleted THEN threads.created_at
          ELSE excluded.created_at
        END,
        fetched_at = excluded.fetched_at,
        post_count = CASE
          WHEN excluded.is_deleted THEN threads.post_count
          ELSE excluded.post_count
        END,
        attrs = COALESCE(excluded.attrs, threads.attrs)
      RETURNING (
        SELECT b.board_set_id
        FROM boards b
        WHERE b.id = threads.board_id
      ), (
        SELECT bs.board_type
        FROM boards b
        JOIN board_sets bs ON bs.id = b.board_set_id
        WHERE b.id = threads.board_id
      ), threads.board_id, threads.id, threads.key, threads.title, threads.created_at,
      threads.fetched_at, threads.post_count, (
        SELECT MAX(p.fetched_at)
        FROM posts p
        WHERE p.thread_id = threads.id
      ), (
        SELECT MAX(p.position)
        FROM posts p
        WHERE p.thread_id = threads.id
      ),
      COALESCE(CAST(threads.post_count AS REAL) / NULLIF(CAST(unixepoch('subsec') * 1000 AS INTEGER) - threads.created_at, 0) * 86400000, 0.0),
      threads.is_deleted, threads.is_archived, threads.attrs",
    )?;
    for thread in &threads {
      let rows = stmt.query_and_then(
        params![
          thread.board_id(),
          thread.key(),
          thread.title(),
          thread.created_at(),
          thread.fetched_at(),
          optional_u64_to_int(thread.post_count())?,
          thread.is_deleted(),
          attrs_to_blob(thread.attrs())?,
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

pub fn update_from_posts<T: AttrsExt>(
  conn: &Connection,
  board_id: i64,
  id: i64,
) -> Result<Thread<T>, Error> {
  // `fetched_at` is required on the thread. Keep the stored value when the thread has no posts.
  conn.query_row_and_then(
    "UPDATE threads
    SET
      fetched_at = COALESCE((
        SELECT MAX(p.fetched_at)
        FROM posts p
        WHERE p.board_id = threads.board_id AND p.thread_id = threads.id
      ), threads.fetched_at),
      post_count = (
        SELECT MAX(p.position)
        FROM posts p
        WHERE p.board_id = threads.board_id AND p.thread_id = threads.id
      )
    WHERE threads.board_id = ?1 AND threads.id = ?2
    RETURNING (
      SELECT b.board_set_id
      FROM boards b
      WHERE b.id = threads.board_id
    ), (
      SELECT bs.board_type
      FROM boards b
      JOIN board_sets bs ON bs.id = b.board_set_id
      WHERE b.id = threads.board_id
    ), threads.board_id, threads.id, threads.key, threads.title, threads.created_at,
    threads.fetched_at, threads.post_count, (
      SELECT MAX(p.fetched_at)
      FROM posts p
      WHERE p.thread_id = threads.id
    ), (
      SELECT MAX(p.position)
      FROM posts p
      WHERE p.thread_id = threads.id
    ),
    COALESCE(CAST(threads.post_count AS REAL) / NULLIF(CAST(unixepoch('subsec') * 1000 AS INTEGER) - threads.created_at, 0) * 86400000, 0.0),
    threads.is_deleted, threads.is_archived, threads.attrs",
    params![board_id, id],
    map_row,
  )
}

pub(crate) fn query<T: AttrsExt>(
  conn: &Connection,
  expr: Option<&QueryExpr<ThreadTable>>,
  order: Option<&[QueryOrder<ThreadTable>]>,
) -> Result<Vec<Thread<T>>, Error> {
  let (where_sql, order_sql, params) = query_clauses(expr, order);
  let sql = format!(
    "SELECT boards.board_set_id, board_sets.board_type, threads.board_id, threads.id, threads.key, threads.title,
      threads.created_at, threads.fetched_at, threads.post_count, (
        SELECT MAX(p.fetched_at)
        FROM posts p
        WHERE p.thread_id = threads.id
      ) AS fetched_post_at, (
        SELECT MAX(p.position)
        FROM posts p
        WHERE p.thread_id = threads.id
      ) AS fetched_post_count,
      COALESCE(CAST(threads.post_count AS REAL) / NULLIF(CAST(unixepoch('subsec') * 1000 AS INTEGER) - threads.created_at, 0) * 86400000, 0.0) AS velocity,
      threads.is_deleted, threads.is_archived, threads.attrs
    FROM threads
    JOIN boards ON boards.id = threads.board_id
    JOIN board_sets ON board_sets.id = boards.board_set_id{where_sql}{order_sql}"
  );
  conn
    .prepare(&sql)?
    .query_and_then(params_from_iter(params), map_row)?
    .collect()
}

pub(crate) fn get<T: AttrsExt>(
  conn: &Connection,
  board_set_id: i64,
  board_id: i64,
  id: i64,
) -> Result<Option<Thread<T>>, Error> {
  conn
    .prepare(
      "SELECT b.board_set_id, bs.board_type, t.board_id, t.id, t.key, t.title, t.created_at, t.fetched_at, t.post_count, (
      SELECT MAX(p.fetched_at)
      FROM posts p
      WHERE p.thread_id = t.id
    ), (
      SELECT MAX(p.position)
      FROM posts p
      WHERE p.thread_id = t.id
    ),
    COALESCE(CAST(t.post_count AS REAL) / NULLIF(CAST(unixepoch('subsec') * 1000 AS INTEGER) - t.created_at, 0) * 86400000, 0.0) AS velocity,
    t.is_deleted, t.is_archived, t.attrs
    FROM threads t
    JOIN boards b ON b.id = t.board_id AND b.board_set_id = ?1
    JOIN board_sets bs ON bs.id = b.board_set_id
    WHERE t.board_id = ?2 AND t.id = ?3",
    )?
    .query_one(params![board_set_id, board_id, id], try_map_row)
    .optional()
    .map_err(Error::from)
}

pub(crate) fn set_attrs<T: AttrsExt>(
  conn: &Connection,
  board_set_id: i64,
  board_id: i64,
  id: i64,
  attrs_value: Option<&T>,
) -> Result<Option<Thread<T>>, Error> {
  conn.execute(
    "UPDATE threads SET attrs = ?4
    WHERE board_id = ?2 AND id = ?3
      AND EXISTS (SELECT 1 FROM boards b WHERE b.id = ?2 AND b.board_set_id = ?1)",
    params![board_set_id, board_id, id, attrs_to_blob(attrs_value)?],
  )?;
  get(conn, board_set_id, board_id, id)
}

pub(crate) fn set_archived(conn: &Connection, board_id: i64, id: i64) -> Result<(), Error> {
  conn.execute(
    "UPDATE threads SET is_archived = 1 WHERE board_id = ?1 AND id = ?2",
    params![board_id, id],
  )?;
  Ok(())
}

pub(crate) fn count(conn: &Connection, board_set_id: i64, board_id: i64) -> Result<i64, Error> {
  let count = conn
    .prepare(
      "SELECT COUNT(*)
    FROM threads t
    JOIN boards b ON b.id = t.board_id AND b.board_set_id = ?1
    WHERE t.board_id = ?2",
    )?
    .query_one(params![board_set_id, board_id], |row| {
      row.get::<usize, i64>(0)
    })?;
  Ok(count)
}

#[inline]
fn try_map_row<T: AttrsExt>(row: &Row<'_>) -> rusqlite::Result<Thread<T>> {
  Ok(Thread::new(
    row.get(0)?,
    row.get(1)?,
    row.get(2)?,
    row.get(3)?,
    row.get(4)?,
    row.get(5)?,
    row.get(6)?,
    row.get(7)?,
    optional_u64(row, 8)?,
    row.get(9)?,
    optional_u64(row, 10)?,
    row.get(11)?,
    row.get(12)?,
    row.get(13)?,
    attrs(row, 14)?,
  ))
}

#[inline]
fn map_row<T: AttrsExt>(row: &Row<'_>) -> Result<Thread<T>, Error> {
  Ok(Thread::new(
    row.get(0)?,
    row.get(1)?,
    row.get(2)?,
    row.get(3)?,
    row.get(4)?,
    row.get(5)?,
    row.get(6)?,
    row.get(7)?,
    optional_u64(row, 8)?,
    row.get(9)?,
    optional_u64(row, 10)?,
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
  use crate::{Blob, Empty, ThreadField};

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
  }

  fn thread(key: &str, title: &str, post_count: u64) -> Thread {
    thread_with(key, title, post_count, None)
  }

  fn thread_with<T: AttrsExt>(
    key: &str,
    title: &str,
    post_count: u64,
    attrs: Option<T>,
  ) -> Thread<T> {
    Thread::new(
      0,
      crate::BoardType::Giko,
      1,
      -1,
      key.into(),
      Some(title.into()),
      1_500,
      9,
      Some(post_count),
      Some(4),
      Some(1),
      0.0,
      false,
      false,
      attrs,
    )
  }

  #[test]
  fn upsert_inserts_and_keeps_star() {
    let conn = connection();
    assert!(upsert::<Empty>(&conn, Vec::new()).unwrap().is_empty());

    let inserted = upsert(&conn, vec![thread("100", "first", 3)]).unwrap();
    assert_eq!(inserted.len(), 1);
    assert_eq!(inserted[0].board_set_id(), 1);
    assert_eq!(inserted[0].board_type(), crate::BoardType::Giko);
    assert!(inserted[0].id() > 0);
    assert_eq!(inserted[0].title(), Some("first"));
    assert_eq!(inserted[0].post_count(), Some(3));

    let edited = thread("100", "edited", 12);
    let updated = upsert(&conn, vec![edited]).unwrap();
    assert_eq!(updated[0].id(), inserted[0].id());
    assert_eq!(updated[0].title(), Some("edited"));
    assert_eq!(updated[0].post_count(), Some(12));
    assert_eq!(updated[0].fetched_at(), 9);

    let deleted = Thread::<Empty>::new(
      0,
      crate::BoardType::Giko,
      1,
      -1,
      "100".into(),
      Some("gone".into()),
      1_500,
      9,
      Some(0),
      Some(4),
      Some(1),
      0.0,
      true,
      false,
      None,
    );
    let kept = upsert(&conn, vec![deleted]).unwrap();
    assert!(kept[0].is_deleted());
    assert_eq!(kept[0].title(), Some("edited"));
    assert_eq!(kept[0].post_count(), Some(12));
  }

  #[test]
  fn fetched_post_fields_come_from_posts() {
    let conn = connection();
    let inserted = upsert(&conn, vec![thread("100", "first", 3)]).unwrap();
    assert_eq!(inserted[0].fetched_post_at(), None);
    assert_eq!(inserted[0].fetched_post_count(), None);

    let thread_id = inserted[0].id();
    for (position, fetched_at) in [(1, 30), (5, 20), (3, 10)] {
      conn
        .execute(
          "INSERT INTO posts (board_id, thread_id, position, created_at, fetched_at) VALUES (1, ?1, ?2, 0, ?3)",
          params![thread_id, position, fetched_at],
        )
        .unwrap();
    }

    let updated = upsert(&conn, vec![thread("100", "first", 3)]).unwrap();
    assert_eq!(updated[0].fetched_post_at(), Some(30));
    assert_eq!(updated[0].fetched_post_count(), Some(5));
    assert!(updated[0].velocity() > 0.0);

    let listed = query::<Empty>(
      &conn,
      None,
      Some(&[QueryOrder::field(ThreadField::Velocity).desc()]),
    )
    .unwrap();
    assert_eq!(listed[0].id(), updated[0].id());
    assert_eq!(listed[0].fetched_post_at(), updated[0].fetched_post_at());
    assert_eq!(
      listed[0].fetched_post_count(),
      updated[0].fetched_post_count()
    );
  }

  #[test]
  fn upsert_stores_attrs_and_keeps_them_when_none() {
    let conn = connection();
    let blob = Blob::new(vec![1, 2, 3]);
    let inserted = upsert(
      &conn,
      vec![thread_with("100", "first", 3, Some(blob.clone()))],
    )
    .unwrap();
    assert_eq!(inserted[0].attrs(), Some(&blob));

    let kept = upsert(&conn, vec![thread_with::<Blob>("100", "edited", 4, None)]).unwrap();
    assert_eq!(kept[0].title(), Some("edited"));
    assert_eq!(kept[0].attrs(), Some(&blob));

    let listed = query::<Empty>(&conn, None, Some(&[QueryOrder::field(ThreadField::Key)])).unwrap();
    assert_eq!(listed[0].attrs(), Some(&Empty));
    let fresh = upsert(&conn, vec![thread("200", "second", 1)]).unwrap();
    assert_eq!(fresh[0].attrs(), None);
  }

  #[test]
  fn query_orders_by_the_order_argument() {
    let conn = connection();
    upsert(&conn, vec![thread("200", "b", 1), thread("100", "a", 9)]).unwrap();

    let by_key = query::<Empty>(&conn, None, Some(&[QueryOrder::field(ThreadField::Key)])).unwrap();
    assert_eq!(
      by_key.iter().map(|thread| thread.key()).collect::<Vec<_>>(),
      ["100", "200"]
    );

    let by_count = query::<Empty>(
      &conn,
      None,
      Some(&[QueryOrder::field(ThreadField::PostCount).desc()]),
    )
    .unwrap();
    assert_eq!(
      by_count
        .iter()
        .map(|thread| thread.post_count())
        .collect::<Vec<_>>(),
      [Some(9), Some(1)]
    );

    let by_velocity = query::<Empty>(
      &conn,
      None,
      Some(&[QueryOrder::field(ThreadField::Velocity).desc()]),
    )
    .unwrap();
    assert_eq!(
      by_velocity
        .iter()
        .map(|thread| thread.key())
        .collect::<Vec<_>>(),
      ["100", "200"]
    );
  }

  #[test]
  fn update_from_posts_copies_max_fetched_at_and_position() {
    let conn = connection();
    let inserted = upsert(&conn, vec![thread("100", "first", 3)]).unwrap();
    let thread_id = inserted[0].id();
    let empty = update_from_posts::<Empty>(&conn, 1, thread_id).unwrap();
    assert_eq!(empty.fetched_at(), 9);
    assert_eq!(empty.post_count(), None);
    assert_eq!(empty.velocity(), 0.0);
    assert_eq!(empty.title(), Some("first"));

    for (position, fetched_at) in [(1, 30), (5, 20), (3, 10)] {
      conn
        .execute(
          "INSERT INTO posts (board_id, thread_id, position, created_at, fetched_at) VALUES (1, ?1, ?2, 0, ?3)",
          params![thread_id, position, fetched_at],
        )
        .unwrap();
    }

    // Read the clock the velocity query uses, so the bounds hold on any platform.
    let sqlite_now_ms = || -> i64 {
      conn
        .query_row(
          "SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER)",
          [],
          |row| row.get(0),
        )
        .unwrap()
    };
    let before = sqlite_now_ms();
    std::thread::sleep(Duration::from_secs(2));
    let updated = update_from_posts::<Empty>(&conn, 1, thread_id).unwrap();
    let after = sqlite_now_ms();
    let low = 5.0 / (after - updated.created_at()) as f64 * 86_400_000.0;
    let high = 5.0 / (before - updated.created_at()) as f64 * 86_400_000.0;
    assert!(updated.velocity() >= low && updated.velocity() <= high);
    assert_eq!(updated.fetched_at(), 30);
    assert_eq!(updated.post_count(), Some(5));
    assert_eq!(updated.title(), Some("first"));
    assert_eq!(updated.created_at(), 1_500);
    assert!(!updated.is_deleted());
    assert!(update_from_posts::<Empty>(&conn, 99, thread_id).is_err());
  }

  #[test]
  fn create_and_delete_return_post_fields() {
    let conn = connection();
    let created = create(&conn, &thread("200", "made", 2)).unwrap();
    assert_eq!(created.board_set_id(), 1);
    assert_eq!(created.fetched_post_at(), None);
    assert_eq!(created.fetched_post_count(), None);

    let deleted = delete::<Empty>(&conn, created.id()).unwrap();
    assert_eq!(deleted.id(), created.id());
    assert_eq!(deleted.title(), created.title());
    assert_eq!(deleted.is_deleted(), created.is_deleted());
    assert_eq!(deleted.post_count(), created.post_count());
    assert_eq!(deleted.fetched_post_at(), created.fetched_post_at());
    assert_eq!(deleted.fetched_post_count(), created.fetched_post_count());
  }

  #[test]
  fn set_attrs_replaces_the_attrs_of_one_thread() {
    let conn = connection();
    let stored = upsert(&conn, vec![thread("100", "a", 1), thread("200", "b", 1)]).unwrap();
    let blob = Blob::new(vec![1, 2]);
    let updated = set_attrs(&conn, 1, 1, stored[0].id(), Some(&blob))
      .unwrap()
      .unwrap();
    assert_eq!(updated.attrs(), Some(&blob));
    let other = get::<Blob>(&conn, 1, 1, stored[1].id()).unwrap().unwrap();
    assert_eq!(other.attrs(), None);

    // The board is not in board set 9.
    assert!(
      set_attrs::<Blob>(&conn, 9, 1, stored[0].id(), None)
        .unwrap()
        .is_none()
    );
    let kept = get::<Blob>(&conn, 1, 1, stored[0].id()).unwrap().unwrap();
    assert_eq!(kept.attrs(), Some(&blob));
  }

  #[test]
  fn query_filters_threads_by_board_set_and_key() {
    let conn = connection();
    upsert(&conn, vec![thread("200", "b", 1), thread("100", "a", 2)]).unwrap();
    let matched = query::<Empty>(
      &conn,
      Some(
        &QueryExpr::field(crate::ThreadField::BoardSetId)
          .eq(1)
          .and(QueryExpr::field(crate::ThreadField::Key).eq("100")),
      ),
      Some(&[crate::QueryOrder::field(crate::ThreadField::Key)]),
    )
    .unwrap();
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].key(), "100");
    assert_eq!(matched[0].board_set_id(), 1);
  }

  #[test]
  fn query_filters_and_orders_by_generated_fields() {
    let conn = connection();
    // Created at the same time, so the post count alone decides the velocity.
    let stored = upsert(
      &conn,
      vec![
        thread("100", "a", 5),
        thread("200", "b", 1),
        thread("300", "c", 9),
      ],
    )
    .unwrap();
    // "300" has no fetched posts.
    for (thread_id, position, fetched_at) in [
      (stored[0].id(), 1, 30),
      (stored[0].id(), 2, 10),
      (stored[1].id(), 7, 20),
    ] {
      conn
        .execute(
          "INSERT INTO posts (board_id, thread_id, position, created_at, fetched_at) VALUES (1, ?1, ?2, 0, ?3)",
          params![thread_id, position, fetched_at],
        )
        .unwrap();
    }
    let keys = |expr: Option<QueryExpr<ThreadTable>>, order: QueryOrder<ThreadTable>| {
      query::<Empty>(&conn, expr.as_ref(), Some(&[order]))
        .unwrap()
        .iter()
        .map(|thread| thread.key().to_string())
        .collect::<Vec<_>>()
    };

    // NULL sorts first in SQLite.
    assert_eq!(
      keys(None, QueryOrder::field(ThreadField::FetchedPostAt)),
      ["300", "200", "100"]
    );
    assert_eq!(
      keys(
        None,
        QueryOrder::field(ThreadField::FetchedPostCount).desc()
      ),
      ["200", "100", "300"]
    );
    assert_eq!(
      keys(None, QueryOrder::field(ThreadField::Velocity).desc()),
      ["300", "100", "200"]
    );

    let by_key = || QueryOrder::field(ThreadField::Key);
    assert_eq!(
      keys(
        Some(QueryExpr::field(ThreadField::FetchedPostAt).eq(30)),
        by_key()
      ),
      ["100"]
    );
    assert_eq!(
      keys(
        Some(QueryExpr::field(ThreadField::FetchedPostCount).is_null()),
        by_key()
      ),
      ["300"]
    );
    assert_eq!(
      keys(
        Some(QueryExpr::field(ThreadField::Velocity).gt(0.0)),
        by_key()
      ),
      ["100", "200", "300"]
    );
  }

  #[test]
  fn query_orders_by_attrs() {
    let conn = connection();
    let json = |text: &str| Some(Blob::new(text.as_bytes().to_vec()));
    upsert(
      &conn,
      vec![
        thread_with("100", "a", 1, json(r#"{"is_starred":false}"#)),
        thread_with("200", "b", 1, json(r#"{"is_starred":true}"#)),
        thread_with("300", "c", 1, None),
        // Attributes that are not JSON sort like missing ones.
        thread_with("400", "d", 1, json("not json")),
      ],
    )
    .unwrap();
    let starred = crate::AttrsExpr::key("is_starred").unwrap();
    let listed = query::<Blob>(
      &conn,
      // Parameters of the condition come before those of the order.
      Some(&QueryExpr::field(ThreadField::BoardId).eq(1)),
      Some(&[
        QueryOrder::attrs(starred).desc(),
        QueryOrder::field(ThreadField::Key),
      ]),
    )
    .unwrap();
    assert_eq!(
      listed.iter().map(Thread::key).collect::<Vec<_>>(),
      ["200", "100", "300", "400"]
    );
  }
}
