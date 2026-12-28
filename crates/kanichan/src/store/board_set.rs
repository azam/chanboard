use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};

use crate::store::{attrs, attrs_to_blob, query_clauses, required_u64};
use crate::{AttrsExt, BoardSet, BoardSetTable, BoardType, Error, QueryExpr, QueryOrder};

pub fn create<T: AttrsExt>(conn: &Connection, value: &BoardSet<T>) -> Result<BoardSet<T>, Error> {
  conn
    .query_one(
      "INSERT INTO board_sets (position, board_type, server, title, attrs)
    VALUES (?1, ?2, ?3, ?4, ?5)
    RETURNING id, position, board_type, server, title, attrs",
      params![
        i64::try_from(value.position())?,
        value.board_type().name(),
        value.server(),
        value.title(),
        attrs_to_blob(value.attrs())?,
      ],
      |row| {
        Ok(BoardSet::new(
          row.get(0)?,
          required_u64(row, 1)?,
          row.get(2)?,
          row.get(3)?,
          row.get(4)?,
          attrs(row, 5)?,
        ))
      },
    )
    .map_err(Error::from)
}

pub fn rename<T: AttrsExt>(conn: &Connection, id: i64, title: &str) -> Result<BoardSet<T>, Error> {
  conn
    .query_one(
      "UPDATE board_sets SET title = ?2
    WHERE id = ?1
    RETURNING id, position, board_type, server, title, attrs",
      params![id, title],
      |row| {
        Ok(BoardSet::new(
          row.get(0)?,
          required_u64(row, 1)?,
          row.get(2)?,
          row.get(3)?,
          row.get(4)?,
          attrs(row, 5)?,
        ))
      },
    )
    .map_err(Error::from)
}

pub(crate) fn set_attrs<T: AttrsExt>(
  conn: &Connection,
  id: i64,
  attrs_value: Option<&T>,
) -> Result<Option<BoardSet<T>>, Error> {
  conn
    .query_one(
      "UPDATE board_sets SET attrs = ?2
    WHERE id = ?1
    RETURNING id, position, board_type, server, title, attrs",
      params![id, attrs_to_blob(attrs_value)?],
      try_map_row,
    )
    .optional()
    .map_err(Error::from)
}

/// Deletes the boards, threads, posts, categories and category links of a board set, keeping the
/// board set itself. The schema deletes the rows that belong to a deleted row.
pub fn purge(conn: &Connection, id: i64) -> Result<(), Error> {
  conn.execute("DELETE FROM boards WHERE board_set_id = ?1", params![id])?;
  conn.execute(
    "DELETE FROM categories WHERE board_set_id = ?1",
    params![id],
  )?;
  Ok(())
}

pub fn delete<T: AttrsExt>(conn: &Connection, id: i64) -> Result<BoardSet<T>, Error> {
  // TODO: cascade delete
  conn
    .query_one(
      "DELETE FROM board_sets
    WHERE id = ?1
    RETURNING id, position, board_type, server, title, attrs",
      params![id],
      |row| {
        Ok(BoardSet::new(
          row.get(0)?,
          required_u64(row, 1)?,
          row.get(2)?,
          row.get(3)?,
          row.get(4)?,
          attrs(row, 5)?,
        ))
      },
    )
    .map_err(Error::from)
}

pub(crate) fn query<T: AttrsExt>(
  conn: &Connection,
  expr: Option<&QueryExpr<BoardSetTable>>,
  order: Option<&[QueryOrder<BoardSetTable>]>,
) -> Result<Vec<BoardSet<T>>, Error> {
  let (where_sql, order_sql, params) = query_clauses(expr, order);
  let sql = format!(
    "SELECT id, position, board_type, server, title, attrs
      FROM board_sets{where_sql}{order_sql}"
  );
  conn
    .prepare(&sql)?
    .query_and_then(params_from_iter(params), |row| {
      Ok(BoardSet::new(
        row.get(0)?,
        required_u64(row, 1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        attrs(row, 5)?,
      ))
    })?
    .collect()
}

/// The board type of a board set. Attributes are not read.
pub(crate) fn board_type(conn: &Connection, id: i64) -> Result<Option<BoardType>, Error> {
  conn
    .query_one(
      "SELECT board_type FROM board_sets WHERE id = ?1",
      params![id],
      |row| row.get(0),
    )
    .optional()
    .map_err(Error::from)
}

pub fn get<T: AttrsExt>(conn: &Connection, id: i64) -> Result<Option<BoardSet<T>>, Error> {
  conn
    .query_one(
      "SELECT id, position, board_type, server, title, attrs
      FROM board_sets
      WHERE id = ?1",
      params![id],
      try_map_row,
    )
    .optional()
    .map_err(Error::from)
}

fn try_map_row<T: AttrsExt>(row: &Row<'_>) -> rusqlite::Result<BoardSet<T>> {
  Ok(BoardSet::new(
    row.get(0)?,
    required_u64(row, 1)?,
    row.get(2)?,
    row.get(3)?,
    row.get(4)?,
    attrs(row, 5)?,
  ))
}

#[cfg(test)]
mod tests {
  use std::time::Duration;

  use super::super::init;
  use super::*;
  use crate::Empty;

  fn connection() -> (tempfile::TempDir, Connection) {
    let dir = tempfile::tempdir().expect("temporary directory");
    let conn = init(&dir.path().join("boards.db"), Duration::from_secs(1)).unwrap();
    (dir, conn)
  }

  fn count(conn: &Connection, table: &str) -> i64 {
    conn
      .query_one(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
      })
      .unwrap()
  }

  /// A board set with a board, a thread, a post, a category and a category link.
  fn fill(conn: &Connection) {
    conn
      .execute_batch(
        "INSERT INTO board_sets (id, position, board_type, title) VALUES (1, 0, 'giko', 'set');
         INSERT INTO boards (id, board_set_id, key, title) VALUES (1, 1, 'news', 'News');
         INSERT INTO threads (id, board_id, key, created_at) VALUES (1, 1, '1', 0);
         INSERT INTO posts (board_id, thread_id, position) VALUES (1, 1, 1);
         INSERT INTO categories (id, board_set_id, position, title) VALUES (1, 1, 0, 'News');
         INSERT INTO category_boards (category_id, board_id, position) VALUES (1, 1, 0);",
      )
      .unwrap();
  }

  fn assert_purged(conn: &Connection) {
    for table in [
      "boards",
      "threads",
      "posts",
      "categories",
      "category_boards",
    ] {
      assert_eq!(count(conn, table), 0, "{table}");
    }
    assert_eq!(count(conn, "board_sets"), 1);
  }

  #[test]
  fn purge_deletes_the_contents_and_keeps_the_board_set() {
    let (_dir, conn) = connection();
    fill(&conn);
    purge(&conn, 1).unwrap();
    assert_purged(&conn);
  }

  #[test]
  fn rename_changes_the_title() {
    let (_dir, conn) = connection();
    conn
      .execute(
        "INSERT INTO board_sets (position, board_type, title) VALUES (0, 'giko', 'set')",
        [],
      )
      .unwrap();
    let renamed = rename::<Empty>(&conn, 1, "renamed").unwrap();
    assert_eq!(renamed.title(), "renamed");
    assert_eq!(get(&conn, 1).unwrap().unwrap(), renamed);
  }

  #[test]
  fn set_attrs_replaces_the_attrs() {
    let (_dir, conn) = connection();
    fill(&conn);
    let blob = crate::Blob::new(vec![1, 2]);
    let updated = set_attrs(&conn, 1, Some(&blob)).unwrap().unwrap();
    assert_eq!(updated.attrs(), Some(&blob));
    assert_eq!(get(&conn, 1).unwrap(), Some(updated));
    assert!(set_attrs(&conn, 9, Some(&blob)).unwrap().is_none());
  }

  #[test]
  fn query_filters_and_orders_board_sets() {
    let (_dir, conn) = connection();
    conn
      .execute_batch(
        "INSERT INTO board_sets (position, board_type, title) VALUES
          (0, 'giko', 'beta'),
          (1, 'giko', 'alpha');",
      )
      .unwrap();
    let matched = query::<Empty>(
      &conn,
      Some(&QueryExpr::field(crate::BoardSetField::Title).eq("alpha")),
      None,
    )
    .unwrap();
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].title(), "alpha");

    let ordered = query::<Empty>(
      &conn,
      None,
      Some(&[crate::QueryOrder::field(crate::BoardSetField::Title)]),
    )
    .unwrap();
    assert_eq!(
      ordered.iter().map(BoardSet::title).collect::<Vec<_>>(),
      ["alpha", "beta"]
    );
  }
}
