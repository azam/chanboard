use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};

use crate::store::{attrs, attrs_to_blob, query_clauses};
use crate::{AttrsExt, Board, BoardTable, Error, QueryExpr, QueryOrder};

pub(crate) fn create<T: AttrsExt>(conn: &Connection, value: &Board<T>) -> Result<Board<T>, Error> {
  conn
    .query_one(
      "INSERT INTO boards (board_set_id, key, title, server, fetched_at, is_deleted, attrs)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
        RETURNING board_set_id, (
          SELECT board_type FROM board_sets WHERE board_sets.id = boards.board_set_id
        ), id, key, title, server, fetched_at, is_deleted, attrs",
      params![
        value.board_set_id(),
        value.key(),
        value.title(),
        value.server(),
        value.fetched_at(),
        value.is_deleted(),
        attrs_to_blob(value.attrs())?,
      ],
      try_map_row,
    )
    .map_err(Error::from)
}

/// Sets the title, server and deleted flag of a board.
pub(crate) fn update_imported<T: AttrsExt>(
  conn: &Connection,
  board_set_id: i64,
  board_id: i64,
  title: &str,
  server: Option<&str>,
  is_deleted: bool,
) -> Result<Board<T>, Error> {
  conn
    .query_one(
      "UPDATE boards SET title = ?3, server = ?4, is_deleted = ?5
        WHERE board_set_id = ?1 AND id = ?2
        RETURNING board_set_id, (
          SELECT board_type FROM board_sets WHERE board_sets.id = boards.board_set_id
        ), id, key, title, server, fetched_at, is_deleted, attrs",
      params![board_set_id, board_id, title, server, is_deleted],
      try_map_row,
    )
    .map_err(Error::from)
}

pub(crate) fn set_deleted(
  conn: &Connection,
  board_set_id: i64,
  board_id: i64,
) -> Result<(), Error> {
  conn.execute(
    "UPDATE boards SET is_deleted = 1 WHERE board_set_id = ?1 AND id = ?2",
    params![board_set_id, board_id],
  )?;
  Ok(())
}

pub(crate) fn all_in_board_set<T: AttrsExt>(
  conn: &Connection,
  board_set_id: i64,
) -> Result<Vec<Board<T>>, Error> {
  conn
    .prepare(
      "SELECT boards.board_set_id, board_sets.board_type, boards.id, boards.key, boards.title,
          boards.server, boards.fetched_at, boards.is_deleted, boards.attrs
        FROM boards
        JOIN board_sets ON board_sets.id = boards.board_set_id
        WHERE boards.board_set_id = ?1
        ORDER BY boards.id",
    )?
    .query_and_then(params![board_set_id], map_row)?
    .collect()
}

pub(crate) fn query<T: AttrsExt>(
  conn: &Connection,
  expr: Option<&QueryExpr<BoardTable>>,
  order: Option<&[QueryOrder<BoardTable>]>,
) -> Result<Vec<Board<T>>, Error> {
  let (where_sql, order_sql, params) = query_clauses(expr, order);
  let sql = format!(
    "SELECT boards.board_set_id, board_sets.board_type, boards.id, boards.key, boards.title,
      boards.server, boards.fetched_at, boards.is_deleted, boards.attrs
      FROM boards
      JOIN board_sets ON board_sets.id = boards.board_set_id{where_sql}{order_sql}"
  );
  conn
    .prepare(&sql)?
    .query_and_then(params_from_iter(params), map_row)?
    .collect()
}

pub(crate) fn all_in_category<T: AttrsExt>(
  conn: &Connection,
  board_set_id: i64,
  category_id: i64,
) -> Result<Vec<Board<T>>, Error> {
  conn
    .prepare(
      "SELECT boards.board_set_id, board_sets.board_type, boards.id, boards.key, boards.title,
          boards.server, boards.fetched_at, boards.is_deleted, boards.attrs
        FROM boards
        JOIN board_sets ON board_sets.id = boards.board_set_id
        JOIN category_boards
          ON category_boards.board_id = boards.id
          AND category_boards.category_id = ?2
        WHERE boards.board_set_id = ?1
        ORDER BY category_boards.position",
    )?
    .query_and_then(params![board_set_id, category_id], map_row)?
    .collect()
}

pub(crate) fn all_uncategorized<T: AttrsExt>(
  conn: &Connection,
  board_set_id: i64,
) -> Result<Vec<Board<T>>, Error> {
  conn
    .prepare(
      "SELECT boards.board_set_id, board_sets.board_type, boards.id, boards.key, boards.title,
          boards.server, boards.fetched_at, boards.is_deleted, boards.attrs
        FROM boards
        JOIN board_sets ON board_sets.id = boards.board_set_id
        WHERE boards.board_set_id = ?1
          AND NOT EXISTS (
            SELECT 1 FROM category_boards WHERE category_boards.board_id = boards.id
          )
        ORDER BY boards.title",
    )?
    .query_and_then(params![board_set_id], map_row)?
    .collect()
}

pub(crate) fn set_attrs<T: AttrsExt>(
  conn: &Connection,
  board_set_id: i64,
  board_id: i64,
  attrs_value: Option<&T>,
) -> Result<Option<Board<T>>, Error> {
  conn
    .prepare(
      "UPDATE boards SET attrs = ?3
        WHERE board_set_id = ?1 AND id = ?2
        RETURNING board_set_id, (
          SELECT board_type FROM board_sets WHERE board_sets.id = boards.board_set_id
        ), id, key, title, server, fetched_at, is_deleted, attrs",
    )?
    .query_one(
      params![board_set_id, board_id, attrs_to_blob(attrs_value)?],
      try_map_row,
    )
    .optional()
    .map_err(Error::from)
}

pub(crate) fn get<T: AttrsExt>(
  conn: &Connection,
  board_set_id: i64,
  board_id: i64,
) -> Result<Option<Board<T>>, Error> {
  conn
    .prepare(
      "SELECT boards.board_set_id, board_sets.board_type, boards.id, boards.key, boards.title,
          boards.server, boards.fetched_at, boards.is_deleted, boards.attrs
        FROM boards
        JOIN board_sets ON board_sets.id = boards.board_set_id
        WHERE boards.board_set_id = ?1 AND boards.id = ?2",
    )?
    .query_one(params![board_set_id, board_id], try_map_row)
    .optional()
    .map_err(Error::from)
}

fn try_map_row<T: AttrsExt>(row: &Row<'_>) -> rusqlite::Result<Board<T>> {
  Ok(Board::new(
    row.get(0)?,
    row.get(1)?,
    row.get(2)?,
    row.get(3)?,
    row.get(4)?,
    row.get(5)?,
    row.get(6)?,
    row.get(7)?,
    attrs(row, 8)?,
  ))
}

fn map_row<T: AttrsExt>(row: &Row<'_>) -> Result<Board<T>, Error> {
  Ok(Board::new(
    row.get(0)?,
    row.get(1)?,
    row.get(2)?,
    row.get(3)?,
    row.get(4)?,
    row.get(5)?,
    row.get(6)?,
    row.get(7)?,
    attrs(row, 8)?,
  ))
}

#[cfg(test)]
mod tests {
  use std::time::Duration;

  use super::super::init;
  use super::*;
  use crate::{AttrsExpr, BoardField, BoardTable, Empty, QueryExpr, QueryOrder};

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
        "INSERT INTO boards (board_set_id, key, title, is_deleted) VALUES (1, 'news', 'News', 1)",
        [],
      )
      .unwrap();
    conn
  }

  #[test]
  fn all_uncategorized_maps_flags_to_their_fields() {
    let conn = connection();
    let boards = all_uncategorized::<Empty>(&conn, 1).unwrap();
    assert_eq!(boards.len(), 1);
    assert!(boards[0].is_deleted());
    assert_eq!(boards[0].board_type(), crate::BoardType::Giko);
  }

  #[test]
  fn query_matches_attrs_json() {
    let conn = connection();
    conn
      .execute(
        "INSERT INTO boards (board_set_id, key, title, attrs) VALUES
          (1, 'star', 'Star', CAST('{\"is_starred\":true,\"n\":3,\"tags\":[\"a\",\"b\"]}' AS BLOB)),
          (1, 'plain', 'Plain', CAST('{\"is_starred\":false,\"n\":1,\"tags\":[\"c\"]}' AS BLOB)),
          (1, 'empty', 'Empty', NULL)",
        [],
      )
      .unwrap();

    let starred = query::<Empty>(
      &conn,
      Some(&QueryExpr::<BoardTable>::attrs(
        AttrsExpr::key("is_starred").unwrap().eq(true),
      )),
      None,
    )
    .unwrap();
    assert_eq!(
      starred.iter().map(|board| board.key()).collect::<Vec<_>>(),
      ["star"]
    );

    let ranged = query::<Empty>(
      &conn,
      Some(&QueryExpr::attrs(
        AttrsExpr::key("n")
          .unwrap()
          .ge(2)
          .and(AttrsExpr::key("tags").unwrap().contains("a")),
      )),
      Some(&[]),
    )
    .unwrap();
    assert_eq!(ranged.len(), 1);
    assert_eq!(ranged[0].key(), "star");

    let missing =
      query::<Empty>(&conn, Some(&QueryExpr::attrs(AttrsExpr::is_null())), None).unwrap();
    assert!(missing.iter().any(|board| board.key() == "empty"));
    assert!(missing.iter().any(|board| board.key() == "news"));

    let titled = query::<Empty>(
      &conn,
      Some(
        &QueryExpr::field(BoardField::Title)
          .eq("Star")
          .and(QueryExpr::field(BoardField::Key).eq("star")),
      ),
      None,
    )
    .unwrap();
    assert_eq!(titled.len(), 1);
    assert_eq!(titled[0].key(), "star");

    let ordered = query::<Empty>(
      &conn,
      Some(&QueryExpr::field(BoardField::BoardSetId).eq(1)),
      Some(&[
        QueryOrder::field(BoardField::Title).desc(),
        QueryOrder::field(BoardField::Key),
      ]),
    )
    .unwrap();
    assert_eq!(
      ordered.iter().map(|board| board.key()).collect::<Vec<_>>(),
      ["star", "plain", "news", "empty"]
    );

    let all = query::<Empty>(&conn, None, None).unwrap();
    assert_eq!(all.len(), 4);
  }
}
