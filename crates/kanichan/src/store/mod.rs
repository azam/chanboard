pub(crate) mod board;
pub(crate) mod board_set;
pub(crate) mod category;
pub(crate) mod category_board;
pub(crate) mod post;
pub(crate) mod thread;

use std::fs::create_dir_all;
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, Type, Value, ValueRef};
use rusqlite::{Connection, Row};

use super::{AttrsExt, BoardType, Error};
use crate::attrs_expr::AttrsBind;
use crate::query::order_by_sql;
use crate::{QueryExpr, QueryOrder, QueryTable};

pub(crate) fn init(path: &Path, busy_timeout: Duration) -> Result<Connection, Error> {
  if let Some(parent) = path.parent()
    && !parent.as_os_str().is_empty()
  {
    create_dir_all(parent)?;
  }
  let conn = raw_connection(path, busy_timeout)?;
  conn.execute_batch(SCHEMA_0001)?;
  Ok(conn)
}

fn raw_connection(path: &Path, busy_timeout: Duration) -> Result<Connection, Error> {
  let conn = Connection::open(path)?;
  conn.pragma_update(None, "journal_mode", "WAL")?;
  conn.pragma_update(None, "foreign_keys", "ON")?;
  conn.busy_timeout(busy_timeout)?;
  Ok(conn)
}

#[inline]
fn optional_u64(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<u64>> {
  row
    .get::<usize, Option<i64>>(idx)?
    .map(u64::try_from)
    .transpose()
    .map_err(|err| rusqlite::Error::FromSqlConversionFailure(idx, Type::Integer, Box::new(err)))
}

#[inline]
fn required_u64(row: &Row<'_>, idx: usize) -> rusqlite::Result<u64> {
  row
    .get::<usize, i64>(idx)
    .map(u64::try_from)?
    .map_err(|err| rusqlite::Error::FromSqlConversionFailure(idx, Type::Integer, Box::new(err)))
}

/// Reads the `attrs` column. NULL reads as `None`.
#[inline]
fn attrs<T: AttrsExt>(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<T>> {
  match row.get_ref(idx)? {
    ValueRef::Null => Ok(None),
    ValueRef::Blob(bytes) => T::from_bytes(bytes)
      .map(Some)
      .map_err(|err| rusqlite::Error::FromSqlConversionFailure(idx, Type::Blob, Box::new(err))),
    value => Err(rusqlite::Error::InvalidColumnType(
      idx,
      "attrs".to_string(),
      value.data_type(),
    )),
  }
}

#[inline]
fn attrs_to_blob<T: AttrsExt>(attrs: Option<&T>) -> Result<Option<Vec<u8>>, Error> {
  Ok(attrs.map(T::to_bytes).transpose()?.flatten())
}

#[inline]
fn u64_to_int(value: u64) -> rusqlite::Result<i64> {
  i64::try_from(value).map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))
}

#[inline]
fn optional_u64_to_int(value: Option<u64>) -> rusqlite::Result<Option<i64>> {
  value.map(u64_to_int).transpose()
}

impl FromSql for BoardType {
  #[inline]
  fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
    match value.data_type() {
      Type::Null => Err(FromSqlError::InvalidType),
      Type::Integer => {
        let value = value.as_i64()?;
        let key = u8::try_from(value).map_err(|_| FromSqlError::OutOfRange(value))?;
        BoardType::try_from(key).map_err(|err| FromSqlError::Other(err.into()))
      }
      Type::Real => Err(FromSqlError::InvalidType),
      Type::Text => {
        BoardType::from_str(value.as_str()?).map_err(|err| FromSqlError::Other(err.into()))
      }
      Type::Blob => Err(FromSqlError::InvalidType),
    }
  }
}

pub(crate) fn bind_value(bind: AttrsBind) -> Value {
  match bind {
    AttrsBind::Text(value) => Value::Text(value),
    AttrsBind::Integer(value) => Value::Integer(value),
    AttrsBind::Real(value) => Value::Real(value),
    AttrsBind::Null => Value::Null,
  }
}

/// `WHERE` and `ORDER BY` fragments for a query. A missing expression matches every row.
pub(crate) fn query_clauses<Table: QueryTable>(
  expr: Option<&QueryExpr<Table>>,
  order: Option<&[QueryOrder<Table>]>,
) -> (String, String, Vec<Value>) {
  let (where_sql, mut binds) = match expr {
    Some(expr) => {
      let (sql, binds) = expr.to_sql();
      (format!(" WHERE {sql}"), binds)
    }
    None => (String::new(), Vec::new()),
  };
  let (order_sql, order_binds) = order_by_sql(order);
  binds.extend(order_binds);
  (
    where_sql,
    order_sql,
    binds.into_iter().map(bind_value).collect(),
  )
}

const SCHEMA_0001: &str = include_str!("schema/schema_0001.sql");
