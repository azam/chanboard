use std::marker::PhantomData;

use crate::attrs_expr::{AttrsBind, Cmp, Extract, Pred, write_pred};
use crate::{AttrsExpr, AttrsPath, AttrsValue, SortDirection};

/// A table that [`QueryExpr`] can be built for.
pub trait QueryTable: 'static {
  /// Columns of this table that a query may name.
  type Field: Copy + std::fmt::Debug + PartialEq;

  /// SQL table name. Used only as a column qualifier.
  fn table_name() -> &'static str;

  /// SQL column for `field`.
  fn column(field: Self::Field) -> &'static str;

  /// Qualified SQL expression for `field`.
  fn column_sql(field: Self::Field) -> String {
    format!("{}.{}", Self::table_name(), Self::column(field))
  }
}

/// One `ORDER BY` term for a [`QueryTable`].
#[derive(Debug, Clone, PartialEq)]
pub struct QueryOrder<Table: QueryTable> {
  key: OrderKey<Table>,
  direction: SortDirection,
}

#[derive(Debug, Clone, PartialEq)]
enum OrderKey<Table: QueryTable> {
  Field(Table::Field),
  Attrs(AttrsPath),
}

impl<Table: QueryTable> QueryOrder<Table> {
  /// Orders by `field`, smallest first.
  pub fn field(field: Table::Field) -> Self {
    Self {
      key: OrderKey::Field(field),
      direction: SortDirection::Asc,
    }
  }

  /// Orders by the value at `path` in this table's `attrs` column, smallest first. A missing value
  /// is NULL.
  pub fn attrs(path: AttrsPath) -> Self {
    Self {
      key: OrderKey::Attrs(path),
      direction: SortDirection::Asc,
    }
  }

  /// Smallest first.
  pub fn asc(mut self) -> Self {
    self.direction = SortDirection::Asc;
    self
  }

  /// Largest first.
  pub fn desc(mut self) -> Self {
    self.direction = SortDirection::Desc;
    self
  }

  /// The sort direction.
  pub fn direction(&self) -> SortDirection {
    self.direction
  }
}

/// `ORDER BY` clause for `order` and its bound parameters. `None` and an empty slice produce no
/// clause.
pub(crate) fn order_by_sql<Table: QueryTable>(
  order: Option<&[QueryOrder<Table>]>,
) -> (String, Vec<AttrsBind>) {
  let mut binds = Vec::new();
  let Some(order) = order.filter(|order| !order.is_empty()) else {
    return (String::new(), binds);
  };
  let terms = order
    .iter()
    .map(|term| {
      let direction = match term.direction {
        SortDirection::Asc => "ASC",
        SortDirection::Desc => "DESC",
      };
      let key = match &term.key {
        OrderKey::Field(field) => Table::column_sql(*field),
        OrderKey::Attrs(path) => {
          let (sql, bind) = path.value_sql(&format!("{}.attrs", Table::table_name()));
          binds.push(bind);
          sql
        }
      };
      format!("{key} {direction}")
    })
    .collect::<Vec<_>>()
    .join(", ");
  (format!(" ORDER BY {terms}"), binds)
}

/// A WHERE condition for one table. Fields and `attrs` can be combined with
/// [`QueryExpr::and`], [`QueryExpr::or`], and [`QueryExpr::negate`].
///
/// ```
/// use kanichan::{
///   AttrsExpr, Board, BoardContext, BoardField, BoardType, Empty, Error, QueryExpr, QueryOrder,
/// };
/// # use kanichan::{Fetcher, Method, Response};
/// # struct NoResponse;
/// # impl Response for NoResponse {
/// #   fn status(&self) -> u16 { 404 }
/// #   async fn chunk(&mut self) -> Result<Option<Vec<u8>>, Error> { Ok(None) }
/// # }
/// # struct NoFetcher;
/// # impl Fetcher for NoFetcher {
/// #   type Res = NoResponse;
/// #   async fn fetch(
/// #     &self, _: Method, url: &str, _: bool,
/// #     _: Option<impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)> + Send>,
/// #     _: Option<impl std::io::Read + Send>,
/// #   ) -> Result<NoResponse, Error> {
/// #     Err(Error::Fetch(url.to_string()))
/// #   }
/// # }
/// # fn main() -> Result<(), Error> {
/// let dir = tempfile::tempdir().unwrap();
/// let bcx = BoardContext::try_new(dir.path().join("boards.db"), std::time::Duration::from_secs(1), |_| NoFetcher)?;
/// bcx.connection().execute_batch(
///   "INSERT INTO board_sets (id, position, board_type, title) VALUES (1, 0, 'giko', 'set');
///    INSERT INTO boards (board_set_id, id, key, title, attrs) VALUES
///      (1, 1, 'news', 'News', CAST('{\"is_starred\":true,\"meta\":{\"rank\":2}}' AS BLOB)),
///      (1, 2, 'talk', 'Talk', CAST('{\"is_starred\":false,\"meta\":{\"rank\":9}}' AS BLOB));",
/// ).unwrap();
///
/// // Boards whose key is `news`.
/// let by_key = Board::<Empty>::query(
///   &bcx,
///   Some(&QueryExpr::field(BoardField::Key).eq("news")),
///   None,
/// )?;
/// assert_eq!(by_key[0].id(), 1);
///
/// // Starred boards, busiest nested rank first.
/// let starred = Board::<Empty>::query(
///   &bcx,
///   Some(&QueryExpr::attrs(AttrsExpr::key("is_starred")?.eq(true))),
///   Some(&[QueryOrder::attrs(AttrsExpr::key("meta")?.key("rank")?).desc()]),
/// )?;
/// assert_eq!(starred.iter().map(Board::key).collect::<Vec<_>>(), ["news"]);
///
/// // Nested attrs: `meta.rank` of at least 9.
/// let ranked = Board::<Empty>::query(
///   &bcx,
///   Some(&QueryExpr::attrs(AttrsExpr::key("meta")?.key("rank")?.ge(9))),
///   None,
/// )?;
/// assert_eq!(ranked[0].key(), "talk");
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct QueryExpr<Table: QueryTable> {
  kind: QueryKind<Table>,
}

#[derive(Debug, Clone, PartialEq)]
enum QueryKind<Table: QueryTable> {
  Field { field: Table::Field, pred: Pred },
  Attrs(AttrsExpr),
  And(Box<QueryExpr<Table>>, Box<QueryExpr<Table>>),
  Or(Box<QueryExpr<Table>>, Box<QueryExpr<Table>>),
  Not(Box<QueryExpr<Table>>),
}

/// A column of `Table`, before a comparison is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryField<Table: QueryTable> {
  field: Table::Field,
  table: PhantomData<Table>,
}

impl<Table: QueryTable> QueryExpr<Table> {
  /// Starts a condition on one column of this table.
  pub fn field(field: Table::Field) -> QueryField<Table> {
    QueryField {
      field,
      table: PhantomData,
    }
  }

  /// A condition on this table's `attrs` column.
  pub fn attrs(expr: AttrsExpr) -> Self {
    Self {
      kind: QueryKind::Attrs(expr),
    }
  }

  /// Both conditions match.
  pub fn and(self, other: Self) -> Self {
    Self {
      kind: QueryKind::And(Box::new(self), Box::new(other)),
    }
  }

  /// Either condition matches.
  pub fn or(self, other: Self) -> Self {
    Self {
      kind: QueryKind::Or(Box::new(self), Box::new(other)),
    }
  }

  /// The condition does not match.
  pub fn negate(self) -> Self {
    Self {
      kind: QueryKind::Not(Box::new(self)),
    }
  }

  /// SQL fragment and bound parameters. Columns are qualified with the table name.
  pub(crate) fn to_sql(&self) -> (String, Vec<AttrsBind>) {
    let mut binds = Vec::new();
    let sql = self.write_sql(&mut binds);
    (sql, binds)
  }

  fn write_sql(&self, binds: &mut Vec<AttrsBind>) -> String {
    match &self.kind {
      QueryKind::Field { field, pred } => {
        let column = Table::column_sql(*field);
        let mut sql = String::from("(");
        write_pred(&mut sql, binds, &column, Extract::Sql, pred);
        sql.push(')');
        sql
      }
      QueryKind::Attrs(expr) => {
        let column = format!("{}.attrs", Table::table_name());
        let (sql, attrs_binds) = expr.to_sql_for(&column);
        binds.extend(attrs_binds);
        sql
      }
      QueryKind::And(left, right) => {
        format!("({} AND {})", left.write_sql(binds), right.write_sql(binds))
      }
      QueryKind::Or(left, right) => {
        format!("({} OR {})", left.write_sql(binds), right.write_sql(binds))
      }
      QueryKind::Not(inner) => format!("(NOT {})", inner.write_sql(binds)),
    }
  }
}

impl<Table: QueryTable> QueryField<Table> {
  /// The column equals `value`.
  pub fn eq(self, value: impl Into<AttrsValue>) -> QueryExpr<Table> {
    self.cmp(Cmp::Eq, value)
  }

  /// The column differs from `value`.
  pub fn ne(self, value: impl Into<AttrsValue>) -> QueryExpr<Table> {
    self.cmp(Cmp::Ne, value)
  }

  /// The column is less than `value`.
  pub fn lt(self, value: impl Into<AttrsValue>) -> QueryExpr<Table> {
    self.cmp(Cmp::Lt, value)
  }

  /// The column is at most `value`.
  pub fn le(self, value: impl Into<AttrsValue>) -> QueryExpr<Table> {
    self.cmp(Cmp::Le, value)
  }

  /// The column is greater than `value`.
  pub fn gt(self, value: impl Into<AttrsValue>) -> QueryExpr<Table> {
    self.cmp(Cmp::Gt, value)
  }

  /// The column is at least `value`.
  pub fn ge(self, value: impl Into<AttrsValue>) -> QueryExpr<Table> {
    self.cmp(Cmp::Ge, value)
  }

  /// The column matches the SQL `LIKE` pattern.
  pub fn like(self, pattern: impl Into<String>) -> QueryExpr<Table> {
    self.pred(Pred::Like(pattern.into()))
  }

  /// The column matches the SQL `GLOB` pattern.
  pub fn glob(self, pattern: impl Into<String>) -> QueryExpr<Table> {
    self.pred(Pred::Glob(pattern.into()))
  }

  /// The column equals one of `values`.
  pub fn is_in(self, values: impl IntoIterator<Item = impl Into<AttrsValue>>) -> QueryExpr<Table> {
    self.pred(Pred::In(values.into_iter().map(Into::into).collect()))
  }

  /// The column equals none of `values`.
  pub fn not_in(self, values: impl IntoIterator<Item = impl Into<AttrsValue>>) -> QueryExpr<Table> {
    self.pred(Pred::NotIn(values.into_iter().map(Into::into).collect()))
  }

  /// The column is between `low` and `high`, inclusive.
  pub fn between(
    self,
    low: impl Into<AttrsValue>,
    high: impl Into<AttrsValue>,
  ) -> QueryExpr<Table> {
    self.pred(Pred::Between(low.into(), high.into()))
  }

  /// The column is outside `low` to `high`.
  pub fn not_between(
    self,
    low: impl Into<AttrsValue>,
    high: impl Into<AttrsValue>,
  ) -> QueryExpr<Table> {
    self.pred(Pred::NotBetween(low.into(), high.into()))
  }

  /// The column is NULL.
  pub fn is_null(self) -> QueryExpr<Table> {
    self.pred(Pred::IsNull)
  }

  /// The column is not NULL.
  pub fn is_not_null(self) -> QueryExpr<Table> {
    self.pred(Pred::IsNotNull)
  }

  fn cmp(self, cmp: Cmp, value: impl Into<AttrsValue>) -> QueryExpr<Table> {
    self.pred(Pred::Cmp(cmp, value.into()))
  }

  fn pred(self, pred: Pred) -> QueryExpr<Table> {
    QueryExpr {
      kind: QueryKind::Field {
        field: self.field,
        pred,
      },
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{BoardField, BoardTable};

  #[test]
  fn board_field_and_attrs_share_one_where() {
    let expr = QueryExpr::<BoardTable>::field(BoardField::IsDeleted)
      .eq(false)
      .and(QueryExpr::attrs(
        AttrsExpr::key("is_starred").unwrap().eq(true),
      ));
    let (sql, binds) = expr.to_sql();
    assert_eq!(
      sql,
      "((boards.is_deleted = ?) AND (json_valid(boards.attrs) AND boards.attrs ->> ? = ?))"
    );
    assert_eq!(
      binds,
      [
        AttrsBind::Integer(0),
        AttrsBind::Text("$.is_starred".to_string()),
        AttrsBind::Integer(1),
      ]
    );
  }
}
