use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};

use crate::store::{attrs, attrs_to_blob, query_clauses, required_u64};
use crate::{AttrsExt, CategoryBoard, CategoryBoardTable, Error, QueryExpr, QueryOrder};

pub fn create<T: AttrsExt>(
  conn: &Connection,
  value: &CategoryBoard<T>,
) -> Result<CategoryBoard<T>, Error> {
  conn
    .query_one(
      "INSERT INTO category_boards (category_id, board_id, position, attrs)
    VALUES (?1, ?2, ?3, ?4)
    RETURNING (
      SELECT categories.board_set_id
      FROM categories
      WHERE categories.id = category_boards.category_id
    ), (
      SELECT board_sets.board_type
      FROM categories
      JOIN board_sets ON board_sets.id = categories.board_set_id
      WHERE categories.id = category_boards.category_id
    ), category_id, board_id, id, position, attrs",
      params![
        value.category_id(),
        value.board_id(),
        i64::try_from(value.position())?,
        attrs_to_blob(value.attrs())?,
      ],
      |row| {
        Ok(CategoryBoard::new(
          row.get(0)?,
          row.get(1)?,
          row.get(2)?,
          row.get(3)?,
          row.get(4)?,
          required_u64(row, 5)?,
          attrs(row, 6)?,
        ))
      },
    )
    .map_err(Error::from)
}

pub(crate) fn set_position(conn: &Connection, id: i64, position: u64) -> Result<(), Error> {
  conn.execute(
    "UPDATE category_boards SET position = ?2 WHERE id = ?1",
    params![id, i64::try_from(position)?],
  )?;
  Ok(())
}

pub(crate) fn delete_in_category(conn: &Connection, category_id: i64) -> Result<(), Error> {
  conn.execute(
    "DELETE FROM category_boards WHERE category_id = ?1",
    params![category_id],
  )?;
  Ok(())
}

pub fn delete<T: AttrsExt>(conn: &Connection, id: i64) -> Result<CategoryBoard<T>, Error> {
  // TODO: cascade delete
  conn
    .query_one(
      "DELETE FROM category_boards
    WHERE id = ?1
    RETURNING (
      SELECT categories.board_set_id
      FROM categories
      WHERE categories.id = category_boards.category_id
    ), (
      SELECT board_sets.board_type
      FROM categories
      JOIN board_sets ON board_sets.id = categories.board_set_id
      WHERE categories.id = category_boards.category_id
    ), category_id, board_id, id, position, attrs",
      params![id],
      |row| {
        Ok(CategoryBoard::new(
          row.get(0)?,
          row.get(1)?,
          row.get(2)?,
          row.get(3)?,
          row.get(4)?,
          required_u64(row, 5)?,
          attrs(row, 6)?,
        ))
      },
    )
    .map_err(Error::from)
}

pub(crate) fn set_attrs<T: AttrsExt>(
  conn: &Connection,
  id: i64,
  attrs_value: Option<&T>,
) -> Result<Option<CategoryBoard<T>>, Error> {
  let changed = conn.execute(
    "UPDATE category_boards SET attrs = ?2 WHERE id = ?1",
    params![id, attrs_to_blob(attrs_value)?],
  )?;
  if changed == 0 {
    return Ok(None);
  }
  get(conn, id)
}

pub(crate) fn get<T: AttrsExt>(
  conn: &Connection,
  id: i64,
) -> Result<Option<CategoryBoard<T>>, Error> {
  conn
    .query_one(
      "SELECT categories.board_set_id, board_sets.board_type, category_boards.category_id, category_boards.board_id,
        category_boards.id, category_boards.position, category_boards.attrs
      FROM category_boards
      JOIN categories ON categories.id = category_boards.category_id
      JOIN board_sets ON board_sets.id = categories.board_set_id
      WHERE category_boards.id = ?1",
      params![id],
      try_map_row,
    )
    .optional()
    .map_err(Error::from)
}

fn try_map_row<T: AttrsExt>(row: &Row<'_>) -> rusqlite::Result<CategoryBoard<T>> {
  Ok(CategoryBoard::new(
    row.get(0)?,
    row.get(1)?,
    row.get(2)?,
    row.get(3)?,
    row.get(4)?,
    required_u64(row, 5)?,
    attrs(row, 6)?,
  ))
}

pub(crate) fn query<T: AttrsExt>(
  conn: &Connection,
  expr: Option<&QueryExpr<CategoryBoardTable>>,
  order: Option<&[QueryOrder<CategoryBoardTable>]>,
) -> Result<Vec<CategoryBoard<T>>, Error> {
  let (where_sql, order_sql, params) = query_clauses(expr, order);
  let sql = format!(
    "SELECT categories.board_set_id, board_sets.board_type, category_boards.category_id, category_boards.board_id,
      category_boards.id, category_boards.position, category_boards.attrs
    FROM category_boards
    JOIN categories ON categories.id = category_boards.category_id
    JOIN board_sets ON board_sets.id = categories.board_set_id{where_sql}{order_sql}"
  );
  conn
    .prepare(&sql)?
    .query_and_then(params_from_iter(params), |row| {
      Ok(CategoryBoard::new(
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        required_u64(row, 5)?,
        attrs(row, 6)?,
      ))
    })?
    .collect()
}

pub(crate) fn all_in_board_set<T: AttrsExt>(
  conn: &Connection,
  board_set_id: i64,
) -> Result<Vec<CategoryBoard<T>>, Error> {
  conn
    .prepare(
      "SELECT categories.board_set_id, board_sets.board_type, category_boards.category_id, category_boards.board_id,
      category_boards.id, category_boards.position, category_boards.attrs
    FROM category_boards
    JOIN categories ON categories.id = category_boards.category_id
    JOIN board_sets ON board_sets.id = categories.board_set_id
    WHERE categories.board_set_id = ?1
    ORDER BY category_boards.position",
    )?
    .query_and_then(params![board_set_id], |row| {
      Ok(CategoryBoard::new(
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        required_u64(row, 5)?,
        attrs(row, 6)?,
      ))
    })?
    .collect()
}

pub(crate) fn all_in_category<T: AttrsExt>(
  conn: &Connection,
  board_set_id: i64,
  category_id: i64,
) -> Result<Vec<CategoryBoard<T>>, Error> {
  conn
    .prepare(
      "SELECT categories.board_set_id, board_sets.board_type, category_boards.category_id, category_boards.board_id,
      category_boards.id, category_boards.position, category_boards.attrs
    FROM category_boards
    JOIN categories ON categories.id = category_boards.category_id
    JOIN board_sets ON board_sets.id = categories.board_set_id
    WHERE categories.board_set_id = ?1 AND category_boards.category_id = ?2
    ORDER BY category_boards.position",
    )?
    .query_and_then(params![board_set_id, category_id], |row| {
      Ok(CategoryBoard::new(
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        required_u64(row, 5)?,
        attrs(row, 6)?,
      ))
    })?
    .collect()
}

#[cfg(test)]
mod tests {
  use std::time::Duration;

  use super::super::init;
  use super::*;
  use crate::{CategoryBoardField, Empty, QueryOrder};

  #[test]
  fn query_filters_links_by_category() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let conn = init(&dir.path().join("boards.db"), Duration::from_secs(1)).unwrap();
    conn
      .execute_batch(
        "INSERT INTO board_sets (position, board_type, title) VALUES (0, 'giko', 'set');
         INSERT INTO boards (board_set_id, key, title) VALUES (1, 'news', 'News'), (1, 'talk', 'Talk');
         INSERT INTO categories (board_set_id, position, title) VALUES (1, 0, 'Cat');
         INSERT INTO category_boards (category_id, board_id, position) VALUES (1, 2, 1), (1, 1, 0);",
      )
      .unwrap();

    let matched = query::<Empty>(
      &conn,
      Some(&QueryExpr::field(CategoryBoardField::CategoryId).eq(1)),
      Some(&[QueryOrder::field(CategoryBoardField::Position)]),
    )
    .unwrap();
    assert_eq!(
      matched
        .iter()
        .map(CategoryBoard::board_id)
        .collect::<Vec<_>>(),
      [1, 2]
    );
    assert_eq!(matched[0].board_set_id(), 1);
    assert_eq!(matched[0].board_type(), crate::BoardType::Giko);
  }

  #[test]
  fn set_attrs_replaces_the_attrs() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let conn = init(&dir.path().join("boards.db"), Duration::from_secs(1)).unwrap();
    conn
      .execute_batch(
        "INSERT INTO board_sets (position, board_type, title) VALUES (0, 'giko', 'set');
         INSERT INTO boards (board_set_id, key, title) VALUES (1, 'news', 'News');
         INSERT INTO categories (board_set_id, position, title) VALUES (1, 0, 'Cat');
         INSERT INTO category_boards (id, category_id, board_id, position) VALUES (1, 1, 1, 0);",
      )
      .unwrap();

    let blob = crate::Blob::new(vec![1, 2]);
    let updated = set_attrs(&conn, 1, Some(&blob)).unwrap().unwrap();
    assert_eq!(updated.attrs(), Some(&blob));
    assert_eq!(updated.board_set_id(), 1);
    assert_eq!(get(&conn, 1).unwrap(), Some(updated));
    assert!(set_attrs(&conn, 9, Some(&blob)).unwrap().is_none());
    assert!(get::<Empty>(&conn, 9).unwrap().is_none());
  }
}
