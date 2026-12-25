use crate::{
  AttrsExt, BoardContext, BoardType, Empty, Error, Fetcher, QueryExpr, QueryOrder, QueryTable,
  UNSET_ID,
};

/// The `categories` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CategoryTable;

/// A column of `categories`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryField {
  /// The `board set id` column.
  BoardSetId,
  /// The `id` column.
  Id,
  /// The `position` column.
  Position,
  /// The `title` column.
  Title,
}

impl QueryTable for CategoryTable {
  type Field = CategoryField;

  fn table_name() -> &'static str {
    "categories"
  }

  fn column(field: Self::Field) -> &'static str {
    match field {
      CategoryField::BoardSetId => "board_set_id",
      CategoryField::Id => "id",
      CategoryField::Position => "position",
      CategoryField::Title => "title",
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
/// A category of boards in a board set.
pub struct Category<T = Empty>
where
  T: AttrsExt,
{
  board_set_id: i64,
  id: i64,
  position: u64,
  title: Option<String>,
  attrs: Option<T>,
}

impl<T: AttrsExt> Category<T> {
  pub(crate) fn new(
    board_set_id: i64,
    id: i64,
    position: u64,
    title: Option<String>,
    attrs: Option<T>,
  ) -> Self {
    Self {
      board_set_id,
      id,
      position,
      title,
      attrs,
    }
  }

  /// Board set the row belongs to.
  pub fn board_set_id(&self) -> i64 {
    self.board_set_id
  }

  /// Id of the row in the database.
  pub fn id(&self) -> i64 {
    self.id
  }

  /// Position in its list, starting at 0.
  pub fn position(&self) -> u64 {
    self.position
  }

  /// Title.
  pub fn title(&self) -> Option<&str> {
    self.title.as_deref()
  }

  /// Attributes stored on the row, if any.
  pub fn attrs(&self) -> Option<&T> {
    self.attrs.as_ref()
  }

  /// Inserts the row and returns it with its new id.
  pub fn create<F, C>(
    bcx: &BoardContext<F>,
    board_set_id: i64,
    position: u64,
    title: Option<String>,
    attrs: Option<T>,
  ) -> Result<Self, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::category::create(
      bcx.connection(),
      &Self::new(board_set_id, UNSET_ID, position, title, attrs),
    )
  }

  /// Categories that match `expr`.
  ///
  /// `expr` of `None` matches every category. `order` lists the sort columns. `None` and an
  /// empty slice leave the row order unspecified.
  pub fn query<F, C>(
    bcx: &BoardContext<F>,
    expr: Option<&QueryExpr<CategoryTable>>,
    order: Option<&[QueryOrder<CategoryTable>]>,
  ) -> Result<Vec<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::category::query(bcx.connection(), expr, order)
  }

  /// Replaces the `attrs` of one category.
  pub fn set_attrs<F, C>(
    bcx: &BoardContext<F>,
    id: i64,
    attrs: Option<T>,
  ) -> Result<Option<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::category::set_attrs(bcx.connection(), id, attrs.as_ref())
  }

  /// The row with this id, or `None`.
  pub fn get<F, C>(bcx: &BoardContext<F>, id: i64) -> Result<Option<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::category::get(bcx.connection(), id)
  }

  /// Deletes the row and returns it.
  pub fn delete<F, C>(&self, bcx: &BoardContext<F>) -> Result<Self, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::category::delete(bcx.connection(), self.id())
  }
}
