use crate::{
  AttrsExt, BoardContext, BoardType, Empty, Error, Fetcher, QueryExpr, QueryOrder, QueryTable,
  UNSET_ID,
};

/// The `category_boards` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CategoryBoardTable;

/// A column of `category_boards`. `BoardSetId` comes from the category that owns the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryBoardField {
  /// The `board set id` column.
  BoardSetId,
  /// The `category id` column.
  CategoryId,
  /// The `board id` column.
  BoardId,
  /// The `id` column.
  Id,
  /// The `position` column.
  Position,
}

impl QueryTable for CategoryBoardTable {
  type Field = CategoryBoardField;

  fn table_name() -> &'static str {
    "category_boards"
  }

  fn column(field: Self::Field) -> &'static str {
    match field {
      CategoryBoardField::BoardSetId => "board_set_id",
      CategoryBoardField::CategoryId => "category_id",
      CategoryBoardField::BoardId => "board_id",
      CategoryBoardField::Id => "id",
      CategoryBoardField::Position => "position",
    }
  }

  fn column_sql(field: Self::Field) -> String {
    match field {
      CategoryBoardField::BoardSetId => "categories.board_set_id".to_string(),
      other => format!("category_boards.{}", Self::column(other)),
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
/// A board's membership in a category, with its position.
pub struct CategoryBoard<T = Empty>
where
  T: AttrsExt,
{
  board_set_id: i64,
  board_type: BoardType,
  category_id: i64,
  board_id: i64,
  id: i64,
  position: u64,
  attrs: Option<T>,
}

impl<T: AttrsExt> CategoryBoard<T> {
  pub(crate) fn new(
    board_set_id: i64,
    board_type: BoardType,
    category_id: i64,
    board_id: i64,
    id: i64,
    position: u64,
    attrs: Option<T>,
  ) -> Self {
    Self {
      board_set_id,
      board_type,
      category_id,
      board_id,
      id,
      position,
      attrs,
    }
  }

  /// Board set the row belongs to.
  pub fn board_set_id(&self) -> i64 {
    self.board_set_id
  }

  /// Board software family of the board set.
  pub fn board_type(&self) -> BoardType {
    self.board_type
  }

  /// Category the link belongs to.
  pub fn category_id(&self) -> i64 {
    self.category_id
  }

  /// Board the row belongs to.
  pub fn board_id(&self) -> i64 {
    self.board_id
  }

  /// Id of the row in the database.
  pub fn id(&self) -> i64 {
    self.id
  }

  /// Position in its list, starting at 0.
  pub fn position(&self) -> u64 {
    self.position
  }

  /// Attributes stored on the row, if any.
  pub fn attrs(&self) -> Option<&T> {
    self.attrs.as_ref()
  }

  /// Inserts the row and returns it with its new id.
  pub fn create<F, C>(
    bcx: &BoardContext<F>,
    board_set_id: i64,
    category_id: i64,
    board_id: i64,
    position: u64,
    attrs: Option<T>,
  ) -> Result<Self, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::category_board::create(
      bcx.connection(),
      &Self::new(
        board_set_id,
        crate::store::board_set::board_type(bcx.connection(), board_set_id)?
          .ok_or(Error::BoardSetNotFound)?,
        category_id,
        board_id,
        UNSET_ID,
        position,
        attrs,
      ),
    )
  }

  /// Category links that match `expr`.
  ///
  /// `expr` of `None` matches every link. `order` lists the sort columns. `None` and an empty
  /// slice leave the row order unspecified.
  pub fn query<F, C>(
    bcx: &BoardContext<F>,
    expr: Option<&QueryExpr<CategoryBoardTable>>,
    order: Option<&[QueryOrder<CategoryBoardTable>]>,
  ) -> Result<Vec<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::category_board::query(bcx.connection(), expr, order)
  }

  /// Replaces the `attrs` of one category link.
  pub fn set_attrs<F, C>(
    bcx: &BoardContext<F>,
    id: i64,
    attrs: Option<T>,
  ) -> Result<Option<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::category_board::set_attrs(bcx.connection(), id, attrs.as_ref())
  }

  /// The row with this id, or `None`.
  pub fn get<F, C>(bcx: &BoardContext<F>, id: i64) -> Result<Option<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::category_board::get(bcx.connection(), id)
  }

  /// Deletes the row and returns it.
  pub fn delete<F, C>(&self, bcx: &BoardContext<F>) -> Result<Self, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::category_board::delete(bcx.connection(), self.id())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::Blob;
  use crate::test_support::context;

  #[test]
  fn category_board_can_be_created_read_updated_and_deleted() {
    let bcx = context(
      "INSERT INTO board_sets (id, position, board_type, title) VALUES (1, 0, 'giko', 'set');
       INSERT INTO boards (board_set_id, id, key, title) VALUES (1, 1, 'news', 'News');
       INSERT INTO categories (id, board_set_id, position, title) VALUES (1, 1, 0, 'Cat');",
    );
    let created = CategoryBoard::<Blob>::create(&bcx, 1, 1, 1, 0, None).unwrap();
    assert!(created.id() > 0);
    assert_eq!(created.board_id(), 1);
    assert_eq!(
      CategoryBoard::<Blob>::get(&bcx, created.id())
        .unwrap()
        .unwrap()
        .category_id(),
      1
    );

    let blob = Blob::new(br#"{"pin":true}"#.to_vec());
    let updated = CategoryBoard::set_attrs(&bcx, created.id(), Some(blob.clone()))
      .unwrap()
      .unwrap();
    assert_eq!(updated.attrs(), Some(&blob));
    assert!(
      CategoryBoard::<Blob>::set_attrs(&bcx, 99, None)
        .unwrap()
        .is_none()
    );

    let listed = CategoryBoard::<Blob>::query(
      &bcx,
      Some(&QueryExpr::field(CategoryBoardField::CategoryId).eq(1)),
      Some(&[QueryOrder::field(CategoryBoardField::Position)]),
    )
    .unwrap();
    assert_eq!(listed.len(), 1);

    let deleted = created.delete(&bcx).unwrap();
    assert_eq!(deleted.id(), created.id());
    assert!(
      CategoryBoard::<Blob>::get(&bcx, created.id())
        .unwrap()
        .is_none()
    );
  }
}
