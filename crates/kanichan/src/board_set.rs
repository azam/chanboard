use crate::{
  AttrsExt, BoardContext, BoardType, Empty, Error, Fetcher, ImportType, QueryExpr, QueryOrder,
  QueryTable,
};

/// The `board_sets` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardSetTable;

/// A column of `board_sets`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardSetField {
  /// The `id` column.
  Id,
  /// The `position` column.
  Position,
  /// The `board type` column.
  BoardType,
  /// The `server` column.
  Server,
  /// The `title` column.
  Title,
}

impl QueryTable for BoardSetTable {
  type Field = BoardSetField;

  fn table_name() -> &'static str {
    "board_sets"
  }

  fn column(field: Self::Field) -> &'static str {
    match field {
      BoardSetField::Id => "id",
      BoardSetField::Position => "position",
      BoardSetField::BoardType => "board_type",
      BoardSetField::Server => "server",
      BoardSetField::Title => "title",
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
/// A set of boards of one [`BoardType`](crate::BoardType), such as one board list.
pub struct BoardSet<T = Empty>
where
  T: AttrsExt,
{
  id: i64,
  position: u64,
  board_type: BoardType,
  server: Option<String>,
  title: String,
  attrs: Option<T>,
}

impl<T: AttrsExt> BoardSet<T> {
  pub(crate) fn new(
    id: i64,
    position: u64,
    board_type: BoardType,
    server: Option<String>,
    title: String,
    attrs: Option<T>,
  ) -> Self {
    Self {
      id,
      position,
      board_type,
      server,
      title,
      attrs,
    }
  }

  /// Id of the row in the database.
  pub fn id(&self) -> i64 {
    self.id
  }

  /// Position in its list, starting at 0.
  pub fn position(&self) -> u64 {
    self.position
  }

  /// Board software family.
  pub fn board_type(&self) -> BoardType {
    self.board_type
  }

  /// Server that hosts the board, when the board list gives one.
  pub fn server(&self) -> Option<&str> {
    self.server.as_deref()
  }

  /// Title.
  pub fn title(&self) -> &str {
    &self.title
  }

  /// Attributes stored on the row, if any.
  pub fn attrs(&self) -> Option<&T> {
    self.attrs.as_ref()
  }

  /// Inserts the row and returns it with its new id.
  pub fn create<F, C>(
    bcx: &BoardContext<F>,
    position: u64,
    board_type: BoardType,
    server: Option<String>,
    title: String,
    attrs: Option<T>,
  ) -> Result<Self, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::board_set::create(
      bcx.connection(),
      &Self::new(crate::UNSET_ID, position, board_type, server, title, attrs),
    )
  }

  /// Board sets that match `expr`.
  ///
  /// `expr` of `None` matches every board set. `order` lists the sort columns. `None` and an
  /// empty slice leave the row order unspecified.
  pub fn query<F, C>(
    bcx: &BoardContext<F>,
    expr: Option<&QueryExpr<BoardSetTable>>,
    order: Option<&[QueryOrder<BoardSetTable>]>,
  ) -> Result<Vec<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::board_set::query(bcx.connection(), expr, order)
  }

  /// Deletes the row and returns it.
  pub fn delete<F, C>(&self, bcx: &BoardContext<F>) -> Result<Self, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::board_set::delete(bcx.connection(), self.id)
  }

  /// Deletes every board, thread, post, category and category link of this board set. The board
  /// set itself stays.
  pub fn purge<F, C>(&self, bcx: &BoardContext<F>) -> Result<(), Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::board_set::purge(bcx.connection(), self.id)
  }

  /// Changes the title of this board set and returns it renamed.
  pub fn rename<F, C>(&self, bcx: &BoardContext<F>, title: String) -> Result<Self, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::board_set::rename(bcx.connection(), self.id, &title)
  }

  /// Replaces the `attrs` of one board set.
  pub fn set_attrs<F, C>(
    bcx: &BoardContext<F>,
    id: i64,
    attrs: Option<T>,
  ) -> Result<Option<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::board_set::set_attrs(bcx.connection(), id, attrs.as_ref())
  }

  /// The row with this id, or `None`.
  pub fn get<F, C>(bcx: &BoardContext<F>, id: i64) -> Result<Option<Self>, Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    crate::store::board_set::get(bcx.connection(), id)
  }

  /// Imports the boards and categories at `url` into this board set. Boards missing from the list are marked deleted.
  pub async fn import<F, C>(
    &self,
    bcx: &BoardContext<F>,
    import_type: ImportType,
    url: String,
  ) -> Result<(), Error>
  where
    F: Fn(&BoardType) -> C,
    C: Fetcher,
  {
    let imported = match import_type {
      ImportType::BbsMenu => {
        let fetcher = bcx.fetcher(&self.board_type);
        crate::import::fetch_bbsmenu(&fetcher, url, self.clone()).await?
      }
    };
    crate::import::apply(bcx.connection(), self, &imported)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::Blob;
  use crate::test_support::context;

  #[test]
  fn board_set_can_be_created_read_updated_and_deleted() {
    let bcx = context("");
    let created =
      BoardSet::<Blob>::create(&bcx, 0, BoardType::Giko, None, "set".into(), None).unwrap();
    assert!(created.id() > 0);
    assert_eq!(
      BoardSet::<Blob>::get(&bcx, created.id())
        .unwrap()
        .unwrap()
        .title(),
      "set"
    );

    let renamed = created.rename(&bcx, "renamed".into()).unwrap();
    assert_eq!(renamed.title(), "renamed");

    let blob = Blob::new(br#"{"note":1}"#.to_vec());
    let updated = BoardSet::set_attrs(&bcx, renamed.id(), Some(blob.clone()))
      .unwrap()
      .unwrap();
    assert_eq!(updated.attrs(), Some(&blob));

    let listed = BoardSet::<Blob>::query(
      &bcx,
      Some(&QueryExpr::field(BoardSetField::Title).eq("renamed")),
      None,
    )
    .unwrap();
    assert_eq!(listed.len(), 1);

    renamed.purge(&bcx).unwrap();
    let deleted = renamed.delete(&bcx).unwrap();
    assert_eq!(deleted.id(), renamed.id());
    assert!(BoardSet::<Blob>::get(&bcx, renamed.id()).unwrap().is_none());
  }
}
