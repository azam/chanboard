use std::fmt::Write;

use crate::Error;

/// A WHERE condition on the JSON `attrs` column.
///
/// Comparisons use SQLite's `->>` operator, so the right-hand side is an SQL
/// value. [`AttrsPath::json`] switches a path to `->`, which keeps the JSON
/// text. Paths and values are bound as parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct AttrsExpr {
  kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
  Path(PathCond),
  And(Box<AttrsExpr>, Box<AttrsExpr>),
  Or(Box<AttrsExpr>, Box<AttrsExpr>),
  Not(Box<AttrsExpr>),
  IsNull,
  IsNotNull,
  Valid,
  Type {
    path: Option<String>,
    ty: AttrsJsonType,
  },
  ArrayLength {
    path: Option<String>,
    op: Cmp,
    len: i64,
  },
  Contains {
    path: String,
    value: AttrsValue,
  },
}

#[derive(Debug, Clone, PartialEq)]
struct PathCond {
  path: String,
  extract: Extract,
  pred: Pred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Extract {
  /// `attrs ->> path`
  Sql,
  /// `attrs -> path`
  Json,
}

impl Extract {
  fn op(self) -> &'static str {
    match self {
      Self::Sql => "->>",
      Self::Json => "->",
    }
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cmp {
  Eq,
  Ne,
  Lt,
  Le,
  Gt,
  Ge,
}

impl Cmp {
  pub(crate) fn sql(self) -> &'static str {
    match self {
      Self::Eq => "=",
      Self::Ne => "<>",
      Self::Lt => "<",
      Self::Le => "<=",
      Self::Gt => ">",
      Self::Ge => ">=",
    }
  }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Pred {
  Cmp(Cmp, AttrsValue),
  Like(String),
  Glob(String),
  In(Vec<AttrsValue>),
  NotIn(Vec<AttrsValue>),
  Between(AttrsValue, AttrsValue),
  NotBetween(AttrsValue, AttrsValue),
  IsNull,
  IsNotNull,
}

/// A value compared with an extracted `attrs` field.
#[derive(Debug, Clone, PartialEq)]
pub enum AttrsValue {
  /// `Null`.
  Null,
  /// A whole number. `true` and `false` are stored as `1` and `0`.
  Integer(i64),
  /// A floating-point number.
  Real(f64),
  /// A string.
  Text(String),
}

impl From<bool> for AttrsValue {
  fn from(value: bool) -> Self {
    Self::Integer(i64::from(value))
  }
}

impl From<i64> for AttrsValue {
  fn from(value: i64) -> Self {
    Self::Integer(value)
  }
}

impl From<i32> for AttrsValue {
  fn from(value: i32) -> Self {
    Self::Integer(i64::from(value))
  }
}

impl From<f64> for AttrsValue {
  fn from(value: f64) -> Self {
    Self::Real(value)
  }
}

impl From<&str> for AttrsValue {
  fn from(value: &str) -> Self {
    Self::Text(value.to_string())
  }
}

impl From<String> for AttrsValue {
  fn from(value: String) -> Self {
    Self::Text(value)
  }
}

/// A type name returned by SQLite `json_type()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrsJsonType {
  /// `Null`.
  Null,
  /// `True`.
  True,
  /// `False`.
  False,
  /// `Integer`.
  Integer,
  /// `Real`.
  Real,
  /// `Text`.
  Text,
  /// `Array`.
  Array,
  /// `Object`.
  Object,
}

impl AttrsJsonType {
  fn name(self) -> &'static str {
    match self {
      Self::Null => "null",
      Self::True => "true",
      Self::False => "false",
      Self::Integer => "integer",
      Self::Real => "real",
      Self::Text => "text",
      Self::Array => "array",
      Self::Object => "object",
    }
  }
}

/// A path into `attrs`, before a comparison is chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttrsPath {
  path: String,
  extract: Extract,
}

/// `json_array_length` of `attrs` or of a path, before a comparison is chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttrsArrayLength {
  path: Option<String>,
}

/// One bound parameter of a parsed [`AttrsExpr`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum AttrsBind {
  Text(String),
  Integer(i64),
  Real(f64),
  Null,
}

impl AttrsExpr {
  /// `attrs` is SQL NULL.
  pub fn is_null() -> Self {
    Self { kind: Kind::IsNull }
  }

  /// `attrs` is not SQL NULL.
  pub fn is_not_null() -> Self {
    Self {
      kind: Kind::IsNotNull,
    }
  }

  /// `attrs` is well-formed JSON. SQL NULL is not valid.
  pub fn valid() -> Self {
    Self { kind: Kind::Valid }
  }

  /// Starts a path at `$.key`. Comparisons on the result use `->>`.
  pub fn key(name: &str) -> Result<AttrsPath, Error> {
    AttrsPath::root().key(name)
  }

  /// Starts a path at `$[index]`. A negative index counts from the end.
  pub fn index(index: i64) -> AttrsPath {
    AttrsPath::root().index(index)
  }

  /// Starts at a JSON path. A path that does not start with `$` is prefixed with `$.`.
  pub fn path(path: &str) -> Result<AttrsPath, Error> {
    AttrsPath::parse(path)
  }

  /// `json_type(attrs)` equals `ty`.
  pub fn json_type(ty: AttrsJsonType) -> Self {
    Self {
      kind: Kind::Type { path: None, ty },
    }
  }

  /// `json_array_length(attrs)`.
  pub fn array_length() -> AttrsArrayLength {
    AttrsArrayLength { path: None }
  }

  /// Both conditions match.
  pub fn and(self, other: Self) -> Self {
    Self {
      kind: Kind::And(Box::new(self), Box::new(other)),
    }
  }

  /// Either condition matches.
  pub fn or(self, other: Self) -> Self {
    Self {
      kind: Kind::Or(Box::new(self), Box::new(other)),
    }
  }

  /// The condition does not match. SQL NULL stays unmatched, as with `NOT`.
  pub fn negate(self) -> Self {
    Self {
      kind: Kind::Not(Box::new(self)),
    }
  }

  /// SQL fragment and bound parameters for this condition. The fragment is
  /// parenthesized and refers only to the `attrs` column.
  pub(crate) fn to_sql(&self) -> (String, Vec<AttrsBind>) {
    self.to_sql_for("attrs")
  }

  /// Same as [`Self::to_sql`], against `column`.
  pub(crate) fn to_sql_for(&self, column: &str) -> (String, Vec<AttrsBind>) {
    let mut binds = Vec::new();
    let sql = self.write_sql(column, &mut binds);
    (sql, binds)
  }

  fn write_sql(&self, column: &str, binds: &mut Vec<AttrsBind>) -> String {
    match &self.kind {
      Kind::Path(cond) => cond.write_sql(column, binds),
      Kind::And(left, right) => format!(
        "({} AND {})",
        left.write_sql(column, binds),
        right.write_sql(column, binds)
      ),
      Kind::Or(left, right) => format!(
        "({} OR {})",
        left.write_sql(column, binds),
        right.write_sql(column, binds)
      ),
      Kind::Not(inner) => format!("(NOT {})", inner.write_sql(column, binds)),
      Kind::IsNull => format!("({column} IS NULL)"),
      Kind::IsNotNull => format!("({column} IS NOT NULL)"),
      Kind::Valid => format!("(json_valid({column}))"),
      Kind::Type { path, ty } => {
        let mut sql = format!("(json_valid({column}) AND json_type({column}");
        if let Some(path) = path {
          sql.push_str(", ?");
          binds.push(AttrsBind::Text(path.clone()));
        }
        sql.push_str(") = ?)");
        binds.push(AttrsBind::Text(ty.name().to_string()));
        sql
      }
      Kind::ArrayLength { path, op, len } => {
        let mut sql = format!("(json_valid({column}) AND json_array_length({column}");
        if let Some(path) = path {
          sql.push_str(", ?");
          binds.push(AttrsBind::Text(path.clone()));
        }
        let _ = write!(sql, ") {} ?)", op.sql());
        binds.push(AttrsBind::Integer(*len));
        sql
      }
      Kind::Contains { path, value } => {
        binds.push(AttrsBind::Text(path.clone()));
        let mut sql =
          format!("(json_valid({column}) AND EXISTS (SELECT 1 FROM json_each({column}, ?) WHERE ");
        match value {
          AttrsValue::Null => sql.push_str("json_each.value IS NULL))"),
          other => {
            sql.push_str("json_each.value = ?))");
            binds.push(other.bind_sql());
          }
        }
        sql
      }
    }
  }
}

impl PathCond {
  fn write_sql(&self, column: &str, binds: &mut Vec<AttrsBind>) -> String {
    let extract = self.extract;
    let op = extract.op();
    binds.push(AttrsBind::Text(self.path.clone()));
    let left = format!("{column} {op} ?");
    let mut sql = format!("(json_valid({column}) AND ");
    write_pred(&mut sql, binds, &left, extract, &self.pred);
    sql.push(')');
    sql
  }
}

/// Appends `left` and `pred` to `sql`. `left` is already a complete SQL expression.
pub(crate) fn write_pred(
  sql: &mut String,
  binds: &mut Vec<AttrsBind>,
  left: &str,
  extract: Extract,
  pred: &Pred,
) {
  sql.push_str(left);
  match pred {
    Pred::Cmp(cmp, value) => write_cmp(sql, binds, extract, *cmp, value),
    Pred::Like(pattern) => {
      sql.push_str(" LIKE ?");
      binds.push(AttrsBind::Text(pattern.clone()));
    }
    Pred::Glob(pattern) => {
      sql.push_str(" GLOB ?");
      binds.push(AttrsBind::Text(pattern.clone()));
    }
    Pred::In(values) => write_in(sql, binds, extract, values, false),
    Pred::NotIn(values) => write_in(sql, binds, extract, values, true),
    Pred::Between(low, high) => {
      sql.push_str(" BETWEEN ? AND ?");
      binds.push(low.bind_for(extract));
      binds.push(high.bind_for(extract));
    }
    Pred::NotBetween(low, high) => {
      sql.push_str(" NOT BETWEEN ? AND ?");
      binds.push(low.bind_for(extract));
      binds.push(high.bind_for(extract));
    }
    Pred::IsNull => sql.push_str(" IS NULL"),
    Pred::IsNotNull => sql.push_str(" IS NOT NULL"),
  }
}

fn write_cmp(
  sql: &mut String,
  binds: &mut Vec<AttrsBind>,
  extract: Extract,
  cmp: Cmp,
  value: &AttrsValue,
) {
  match (cmp, value) {
    (Cmp::Eq, AttrsValue::Null) => sql.push_str(" IS NULL"),
    (Cmp::Ne, AttrsValue::Null) => sql.push_str(" IS NOT NULL"),
    (_, AttrsValue::Null) => {
      // Ordering against NULL is unknown in SQL.
      sql.push_str(" IS NULL AND 0");
    }
    _ => {
      let _ = write!(sql, " {} ?", cmp.sql());
      binds.push(value.bind_for(extract));
    }
  }
}

fn write_in(
  sql: &mut String,
  binds: &mut Vec<AttrsBind>,
  extract: Extract,
  values: &[AttrsValue],
  negated: bool,
) {
  if values.is_empty() {
    sql.push_str(if negated { " AND 1" } else { " AND 0" });
    return;
  }
  sql.push_str(if negated { " NOT IN (" } else { " IN (" });
  for (i, value) in values.iter().enumerate() {
    if i > 0 {
      sql.push_str(", ");
    }
    sql.push('?');
    binds.push(value.bind_for(extract));
  }
  sql.push(')');
}

impl AttrsValue {
  pub(crate) fn bind_sql(&self) -> AttrsBind {
    match self {
      Self::Null => AttrsBind::Null,
      Self::Integer(value) => AttrsBind::Integer(*value),
      Self::Real(value) => AttrsBind::Real(*value),
      Self::Text(value) => AttrsBind::Text(value.clone()),
    }
  }

  pub(crate) fn bind_for(&self, extract: Extract) -> AttrsBind {
    match extract {
      Extract::Sql => self.bind_sql(),
      Extract::Json => AttrsBind::Text(self.json_text()),
    }
  }

  fn json_text(&self) -> String {
    match self {
      Self::Null => "null".to_string(),
      Self::Integer(value) => value.to_string(),
      Self::Real(value) => value.to_string(),
      Self::Text(value) => quote_json(value),
    }
  }
}

fn quote_json(value: &str) -> String {
  let mut out = String::from("\"");
  for ch in value.chars() {
    match ch {
      '"' => out.push_str("\\\""),
      '\\' => out.push_str("\\\\"),
      '\u{08}' => out.push_str("\\b"),
      '\u{0c}' => out.push_str("\\f"),
      '\n' => out.push_str("\\n"),
      '\r' => out.push_str("\\r"),
      '\t' => out.push_str("\\t"),
      ch if ch.is_control() => {
        let _ = write!(out, "\\u{:04x}", ch as u32);
      }
      ch => out.push(ch),
    }
  }
  out.push('"');
  out
}

impl AttrsPath {
  fn root() -> Self {
    Self {
      path: "$".to_string(),
      extract: Extract::Sql,
    }
  }

  fn parse(path: &str) -> Result<Self, Error> {
    if path.is_empty() || path.contains('\0') {
      return Err(Error::InvalidAttrsPath);
    }
    let path = if path.starts_with('$') {
      path.to_string()
    } else if path.starts_with('.') || path.starts_with('[') {
      format!("${path}")
    } else {
      format!("$.{path}")
    };
    Ok(Self {
      path,
      extract: Extract::Sql,
    })
  }

  /// Appends `.key`.
  pub fn key(mut self, name: &str) -> Result<Self, Error> {
    append_key(&mut self.path, name)?;
    Ok(self)
  }

  /// Appends `[index]`. A negative index counts from the end.
  pub fn index(mut self, index: i64) -> Self {
    if index >= 0 {
      let _ = write!(self.path, "[{index}]");
    } else {
      let _ = write!(self.path, "[#{index}]");
    }
    self
  }

  /// The value at this path in `column`, for `ORDER BY`. NULL when `column` is not valid JSON.
  pub(crate) fn value_sql(&self, column: &str) -> (String, AttrsBind) {
    let op = self.extract.op();
    (
      format!("CASE WHEN json_valid({column}) THEN {column} {op} ? END"),
      AttrsBind::Text(self.path.clone()),
    )
  }

  /// Extracts with `->>`, returning an SQL value. This is the default.
  pub fn sql(mut self) -> Self {
    self.extract = Extract::Sql;
    self
  }

  /// Extracts with `->`, returning JSON text.
  pub fn json(mut self) -> Self {
    self.extract = Extract::Json;
    self
  }

  /// The value equals `value`.
  pub fn eq(self, value: impl Into<AttrsValue>) -> AttrsExpr {
    self.cmp(Cmp::Eq, value)
  }

  /// The value differs from `value`.
  pub fn ne(self, value: impl Into<AttrsValue>) -> AttrsExpr {
    self.cmp(Cmp::Ne, value)
  }

  /// The value is less than `value`.
  pub fn lt(self, value: impl Into<AttrsValue>) -> AttrsExpr {
    self.cmp(Cmp::Lt, value)
  }

  /// The value is at most `value`.
  pub fn le(self, value: impl Into<AttrsValue>) -> AttrsExpr {
    self.cmp(Cmp::Le, value)
  }

  /// The value is greater than `value`.
  pub fn gt(self, value: impl Into<AttrsValue>) -> AttrsExpr {
    self.cmp(Cmp::Gt, value)
  }

  /// The value is at least `value`.
  pub fn ge(self, value: impl Into<AttrsValue>) -> AttrsExpr {
    self.cmp(Cmp::Ge, value)
  }

  /// `LIKE` pattern. Use `->>`; `->` keeps JSON quotes around strings.
  pub fn like(self, pattern: impl Into<String>) -> AttrsExpr {
    self.pred(Pred::Like(pattern.into()))
  }

  /// `GLOB` pattern.
  pub fn glob(self, pattern: impl Into<String>) -> AttrsExpr {
    self.pred(Pred::Glob(pattern.into()))
  }

  /// The value equals one of `values`.
  pub fn is_in(self, values: impl IntoIterator<Item = impl Into<AttrsValue>>) -> AttrsExpr {
    self.pred(Pred::In(values.into_iter().map(Into::into).collect()))
  }

  /// The value equals none of `values`.
  pub fn not_in(self, values: impl IntoIterator<Item = impl Into<AttrsValue>>) -> AttrsExpr {
    self.pred(Pred::NotIn(values.into_iter().map(Into::into).collect()))
  }

  /// The value is between `low` and `high`, inclusive.
  pub fn between(self, low: impl Into<AttrsValue>, high: impl Into<AttrsValue>) -> AttrsExpr {
    self.pred(Pred::Between(low.into(), high.into()))
  }

  /// The value is outside `low` to `high`.
  pub fn not_between(self, low: impl Into<AttrsValue>, high: impl Into<AttrsValue>) -> AttrsExpr {
    self.pred(Pred::NotBetween(low.into(), high.into()))
  }

  /// The path is missing or JSON null. With `->`, JSON null is the text `null`.
  pub fn is_null(self) -> AttrsExpr {
    self.pred(Pred::IsNull)
  }

  /// The value exists and is not JSON null.
  pub fn is_not_null(self) -> AttrsExpr {
    self.pred(Pred::IsNotNull)
  }

  /// `json_type(attrs, path)` equals `ty`.
  pub fn json_type(self, ty: AttrsJsonType) -> AttrsExpr {
    AttrsExpr {
      kind: Kind::Type {
        path: Some(self.path),
        ty,
      },
    }
  }

  /// `json_array_length(attrs, path)`.
  pub fn array_length(self) -> AttrsArrayLength {
    AttrsArrayLength {
      path: Some(self.path),
    }
  }

  /// Some element of the array at this path equals `value`, via `json_each`.
  pub fn contains(self, value: impl Into<AttrsValue>) -> AttrsExpr {
    AttrsExpr {
      kind: Kind::Contains {
        path: self.path,
        value: value.into(),
      },
    }
  }

  fn cmp(self, cmp: Cmp, value: impl Into<AttrsValue>) -> AttrsExpr {
    self.pred(Pred::Cmp(cmp, value.into()))
  }

  fn pred(self, pred: Pred) -> AttrsExpr {
    AttrsExpr {
      kind: Kind::Path(PathCond {
        path: self.path,
        extract: self.extract,
        pred,
      }),
    }
  }
}

impl AttrsArrayLength {
  /// The array length equals `len`.
  pub fn eq(self, len: i64) -> AttrsExpr {
    self.cmp(Cmp::Eq, len)
  }

  /// The array length differs from `len`.
  pub fn ne(self, len: i64) -> AttrsExpr {
    self.cmp(Cmp::Ne, len)
  }

  /// The array length is less than `len`.
  pub fn lt(self, len: i64) -> AttrsExpr {
    self.cmp(Cmp::Lt, len)
  }

  /// The array length is at most `len`.
  pub fn le(self, len: i64) -> AttrsExpr {
    self.cmp(Cmp::Le, len)
  }

  /// The array length is greater than `len`.
  pub fn gt(self, len: i64) -> AttrsExpr {
    self.cmp(Cmp::Gt, len)
  }

  /// The array length is at least `len`.
  pub fn ge(self, len: i64) -> AttrsExpr {
    self.cmp(Cmp::Ge, len)
  }

  fn cmp(self, op: Cmp, len: i64) -> AttrsExpr {
    AttrsExpr {
      kind: Kind::ArrayLength {
        path: self.path,
        op,
        len,
      },
    }
  }
}

fn append_key(path: &mut String, name: &str) -> Result<(), Error> {
  if name.is_empty() || name.contains('\0') {
    return Err(Error::InvalidAttrsPath);
  }
  let plain = name
    .bytes()
    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    && !name.as_bytes()[0].is_ascii_digit();
  if plain {
    path.push('.');
    path.push_str(name);
  } else {
    path.push_str(".\"");
    for ch in name.chars() {
      if ch == '"' {
        path.push('"');
      }
      path.push(ch);
    }
    path.push('"');
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn key_eq_uses_sql_extract() {
    let expr = AttrsExpr::key("is_starred").unwrap().eq(true);
    let (sql, binds) = expr.to_sql();
    assert_eq!(sql, "(json_valid(attrs) AND attrs ->> ? = ?)");
    assert_eq!(
      binds,
      [
        AttrsBind::Text("$.is_starred".to_string()),
        AttrsBind::Integer(1)
      ]
    );
  }

  #[test]
  fn json_extract_compares_json_text() {
    let expr = AttrsExpr::key("name").unwrap().json().eq("news");
    let (sql, binds) = expr.to_sql();
    assert_eq!(sql, "(json_valid(attrs) AND attrs -> ? = ?)");
    assert_eq!(
      binds,
      [
        AttrsBind::Text("$.name".to_string()),
        AttrsBind::Text("\"news\"".to_string())
      ]
    );
  }

  #[test]
  fn and_or_not_nest() {
    let expr = AttrsExpr::key("a")
      .unwrap()
      .eq(1)
      .and(AttrsExpr::key("b").unwrap().like("x%"))
      .or(AttrsExpr::is_null())
      .negate();
    let (sql, _) = expr.to_sql();
    assert!(sql.starts_with("(NOT ("));
    assert!(sql.contains(" AND "));
    assert!(sql.contains(" OR "));
    assert!(sql.contains("LIKE"));
  }

  #[test]
  fn empty_key_is_rejected() {
    assert!(matches!(AttrsExpr::key(""), Err(Error::InvalidAttrsPath)));
  }

  #[test]
  fn quoted_key_and_index() {
    let path = AttrsExpr::key("a b").unwrap().index(-1);
    let expr = path.eq(3);
    let (_, binds) = expr.to_sql();
    assert_eq!(binds[0], AttrsBind::Text("$.\"a b\"[#-1]".to_string()));
  }
}
