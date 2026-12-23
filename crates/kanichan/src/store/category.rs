use rusqlite::{Connection, params, params_from_iter};

use crate::store::{attrs, attrs_to_blob, query_clauses, required_u64};
use crate::{AttrsExt, Category, CategoryTable, Error, QueryExpr, QueryOrder};

pub fn create<T: AttrsExt>(conn: &Connection, value: &Category<T>) -> Result<Category<T>, Error> {
  conn
    .query_one(
      "INSERT INTO categories (board_set_id, position, title, attrs)
    VALUES (?1, ?2, ?3, ?4)
    RETURNING board_set_id, id, position, title, attrs",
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
          required_u64(row, 2)?,
          row.get(3)?,
          attrs(row, 4)?,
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
    RETURNING board_set_id, id, position, title, attrs",
      params![id],
      |row| {
        Ok(Category::new(
          row.get(0)?,
          row.get(1)?,
          required_u64(row, 2)?,
          row.get(3)?,
          attrs(row, 4)?,
        ))
      },
    )
    .map_err(Error::from)
}

pub(crate) fn query<T: AttrsExt>(
  conn: &Connection,
  expr: Option<&QueryExpr<CategoryTable>>,
  order: Option<&[QueryOrder<CategoryTable>]>,
) -> Result<Vec<Category<T>>, Error> {
  let (where_sql, order_sql, params) = query_clauses(expr, order);
  let sql = format!(
    "SELECT board_set_id, id, position, title, attrs
      FROM categories{where_sql}{order_sql}"
  );
  conn
    .prepare(&sql)?
    .query_and_then(params_from_iter(params), |row| {
      Ok(Category::new(
        row.get(0)?,
        row.get(1)?,
        required_u64(row, 2)?,
        row.get(3)?,
        attrs(row, 4)?,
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
      "SELECT board_set_id, id, position, title, attrs
    FROM categories
    WHERE board_set_id = ?1
    ORDER BY position",
    )?
    .query_and_then(params![board_set_id], |row| {
      Ok(Category::new(
        row.get(0)?,
        row.get(1)?,
        required_u64(row, 2)?,
        row.get(3)?,
        attrs(row, 4)?,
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

    let ordered = query::<Empty>(
      &conn,
      None,
      Some(&[QueryOrder::asc(CategoryField::Position)]),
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
}
