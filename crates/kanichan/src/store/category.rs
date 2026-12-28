use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};

use crate::store::{attrs, attrs_to_blob, query_clauses, required_u64};
use crate::{AttrsExt, Category, CategoryTable, Error, QueryExpr, QueryOrder};

pub fn create<T: AttrsExt>(conn: &Connection, value: &Category<T>) -> Result<Category<T>, Error> {
  conn
    .query_one(
      "INSERT INTO categories (board_set_id, position, title, attrs)
    VALUES (?1, ?2, ?3, ?4)
    RETURNING board_set_id, (
      SELECT board_type FROM board_sets WHERE board_sets.id = categories.board_set_id
    ), id, position, title, attrs",
      params![
        value.board_set_id(),
        i64::try_from(value.position())?,
        value.title(),
        attrs_to_blob(value.attrs())?,
      ],
      |row| {
        Ok(Category::new(
          row.get(0)?,
          row.get(1)?,
          row.get(2)?,
          required_u64(row, 3)?,
          row.get(4)?,
          attrs(row, 5)?,
        ))
      },
    )
    .map_err(Error::from)
}

pub(crate) fn update(
  conn: &Connection,
  id: i64,
  position: u64,
  title: Option<&str>,
) -> Result<(), Error> {
  conn.execute(
    "UPDATE categories SET position = ?2, title = ?3 WHERE id = ?1",
    params![id, i64::try_from(position)?, title],
  )?;
  Ok(())
}

pub fn delete<T: AttrsExt>(conn: &Connection, id: i64) -> Result<Category<T>, Error> {
  // TODO: cascade delete
  conn
    .query_one(
      "DELETE FROM categories
    WHERE id = ?1
    RETURNING board_set_id, (
      SELECT board_type FROM board_sets WHERE board_sets.id = categories.board_set_id
    ), id, position, title, attrs",
      params![id],
      |row| {
        Ok(Category::new(
          row.get(0)?,
          row.get(1)?,
          row.get(2)?,
          required_u64(row, 3)?,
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
) -> Result<Option<Category<T>>, Error> {
  conn
    .query_one(
      "UPDATE categories SET attrs = ?2
      WHERE id = ?1
      RETURNING board_set_id, (
      SELECT board_type FROM board_sets WHERE board_sets.id = categories.board_set_id
    ), id, position, title, attrs",
      params![id, attrs_to_blob(attrs_value)?],
      try_map_row,
    )
    .optional()
    .map_err(Error::from)
}

pub(crate) fn get<T: AttrsExt>(conn: &Connection, id: i64) -> Result<Option<Category<T>>, Error> {
  conn
    .query_one(
      "SELECT categories.board_set_id, board_sets.board_type, categories.id, categories.position,
        categories.title, categories.attrs
      FROM categories
      JOIN board_sets ON board_sets.id = categories.board_set_id
      WHERE categories.id = ?1",
      params![id],
      try_map_row,
    )
    .optional()
    .map_err(Error::from)
}

fn try_map_row<T: AttrsExt>(row: &Row<'_>) -> rusqlite::Result<Category<T>> {
  Ok(Category::new(
    row.get(0)?,
    row.get(1)?,
    row.get(2)?,
    required_u64(row, 3)?,
    row.get(4)?,
    attrs(row, 5)?,
  ))
}

pub(crate) fn query<T: AttrsExt>(
  conn: &Connection,
  expr: Option<&QueryExpr<CategoryTable>>,
  order: Option<&[QueryOrder<CategoryTable>]>,
) -> Result<Vec<Category<T>>, Error> {
  let (where_sql, order_sql, params) = query_clauses(expr, order);
  let sql = format!(
    "SELECT categories.board_set_id, board_sets.board_type, categories.id, categories.position,
      categories.title, categories.attrs
      FROM categories
      JOIN board_sets ON board_sets.id = categories.board_set_id{where_sql}{order_sql}"
  );
  conn
    .prepare(&sql)?
    .query_and_then(params_from_iter(params), |row| {
      Ok(Category::new(
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        required_u64(row, 3)?,
        row.get(4)?,
        attrs(row, 5)?,
      ))
    })?
    .collect()
}

pub(crate) fn all_in_board_set<T: AttrsExt>(
  conn: &Connection,
  board_set_id: i64,
) -> Result<Vec<Category<T>>, Error> {
  conn
    .prepare(
      "SELECT categories.board_set_id, board_sets.board_type, categories.id, categories.position,
        categories.title, categories.attrs
    FROM categories
    JOIN board_sets ON board_sets.id = categories.board_set_id
    WHERE categories.board_set_id = ?1
    ORDER BY categories.position",
    )?
    .query_and_then(params![board_set_id], |row| {
      Ok(Category::new(
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        required_u64(row, 3)?,
        row.get(4)?,
        attrs(row, 5)?,
      ))
    })?
    .collect()
}

#[cfg(test)]
mod tests {
  use std::time::Duration;

  use super::super::init;
  use super::*;
  use crate::{CategoryField, Empty, QueryOrder};

  #[test]
  fn query_filters_and_orders_categories() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let conn = init(&dir.path().join("boards.db"), Duration::from_secs(1)).unwrap();
    conn
      .execute(
        "INSERT INTO board_sets (position, board_type, title) VALUES (0, 'giko', 'set')",
        [],
      )
      .unwrap();
    conn
      .execute_batch(
        "INSERT INTO categories (board_set_id, position, title) VALUES
          (1, 1, 'Talk'),
          (1, 0, 'News');",
      )
      .unwrap();

    let matched = query::<Empty>(
      &conn,
      Some(&QueryExpr::field(CategoryField::Title).eq("News")),
      None,
    )
    .unwrap();
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].title(), Some("News"));
    assert_eq!(matched[0].board_type(), crate::BoardType::Giko);

    let ordered = query::<Empty>(
      &conn,
      None,
      Some(&[QueryOrder::field(CategoryField::Position)]),
    )
    .unwrap();
    assert_eq!(
      ordered
        .iter()
        .map(|category| category.title())
        .collect::<Vec<_>>(),
      [Some("News"), Some("Talk")]
    );
  }

  #[test]
  fn set_attrs_replaces_the_attrs() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let conn = init(&dir.path().join("boards.db"), Duration::from_secs(1)).unwrap();
    conn
      .execute(
        "INSERT INTO board_sets (position, board_type, title) VALUES (0, 'giko', 'set')",
        [],
      )
      .unwrap();
    conn
      .execute(
        "INSERT INTO categories (id, board_set_id, position, title) VALUES (1, 1, 0, 'News')",
        [],
      )
      .unwrap();

    let blob = crate::Blob::new(vec![1, 2]);
    let updated = set_attrs(&conn, 1, Some(&blob)).unwrap().unwrap();
    assert_eq!(updated.attrs(), Some(&blob));
    assert_eq!(get(&conn, 1).unwrap(), Some(updated));
    assert!(set_attrs(&conn, 9, Some(&blob)).unwrap().is_none());
    assert!(get::<Empty>(&conn, 9).unwrap().is_none());
  }
}
