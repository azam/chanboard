use std::cell::RefCell;
use std::collections::HashMap;

use html5ever::LocalName;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{
  BufferQueue, EndTag, StartTag, Tag, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use rusqlite::Connection;

use crate::{
  AttrsExt, Board, BoardSet, BoardsForImport, Category, CategoryBoard, Error, Fetcher, Method,
  NO_BODY, NO_HEADERS, Response, UNSET_ID, store,
};

pub(crate) async fn fetch_bbsmenu<T: AttrsExt>(
  fetcher: &impl Fetcher,
  url: String,
  board_set: BoardSet<T>,
) -> Result<BoardsForImport<T>, Error> {
  let res = fetcher
    .fetch(Method::Get, &url, true, NO_HEADERS, NO_BODY)
    .await?;
  let http_status = res.status();
  if http_status != 200 && http_status != 201 && http_status != 204 {
    return Err(Error::Fetch(
      "import error: invalid http status".to_string(),
    ));
  }
  let body = res.bytes().await?;
  parse_bbsmenu(&body, board_set)
}

/// Brings the boards, categories and category links of `board_set` in line with `imported`.
/// Boards are matched by key: a new key is added, a known key gets the imported title and
/// server and is undeleted, and a board missing from the import is marked deleted. Categories
/// are matched by title; categories and links missing from the import are removed.
pub(crate) fn apply<T: AttrsExt>(
  conn: &Connection,
  board_set: &BoardSet<T>,
  imported: &BoardsForImport<T>,
) -> Result<(), Error> {
  let board_set_id = board_set.id();
  let current_boards = store::board::all_in_board_set::<T>(conn, board_set_id)?;
  // Imported board id to stored board id.
  let mut board_ids = HashMap::new();
  for board in &imported.boards {
    let stored = match current_boards
      .iter()
      .find(|current| current.key() == board.key())
    {
      Some(current) => store::board::update_imported::<T>(
        conn,
        board_set_id,
        current.id(),
        board.title(),
        board.server(),
        false,
      )?,
      None => store::board::create(
        conn,
        &Board::new(
          board_set_id,
          board_set.board_type(),
          UNSET_ID,
          board.key().to_string(),
          board.title().to_string(),
          board.server().map(str::to_string),
          None,
          false,
          None,
        ),
      )?,
    };
    board_ids.insert(board.id(), stored.id());
  }
  for current in &current_boards {
    if !imported
      .boards
      .iter()
      .any(|board| board.key() == current.key())
      && !current.is_deleted()
    {
      store::board::set_deleted(conn, board_set_id, current.id())?;
    }
  }

  let mut current_categories = store::category::all_in_board_set::<T>(conn, board_set_id)?;
  for current in &current_categories {
    if !imported
      .categories
      .iter()
      .any(|category| category.title() == current.title())
    {
      store::category_board::delete_in_category(conn, current.id())?;
      store::category::delete::<T>(conn, current.id())?;
    }
  }
  current_categories.retain(|current| {
    imported
      .categories
      .iter()
      .any(|category| category.title() == current.title())
  });
  // Positions are unique per board set, so kept categories first move past every position in
  // use before they take their imported positions.
  let offset = current_categories
    .iter()
    .map(Category::<T>::position)
    .chain(imported.categories.iter().map(Category::<T>::position))
    .max()
    .map_or(0, |max| max + 1);
  for current in &current_categories {
    store::category::update(
      conn,
      current.id(),
      current.position() + offset,
      current.title(),
    )?;
  }
  // Imported category id to stored category id.
  let mut category_ids = HashMap::new();
  for category in &imported.categories {
    let title = category.title();
    let stored_id = match current_categories
      .iter()
      .find(|current| current.title() == category.title())
    {
      Some(current) => {
        store::category::update(conn, current.id(), category.position(), title)?;
        current.id()
      }
      None => store::category::create(
        conn,
        &Category::<T>::new(
          board_set_id,
          board_set.board_type(),
          UNSET_ID,
          category.position(),
          category.title().map(str::to_string),
          None,
        ),
      )?
      .id(),
    };
    category_ids.insert(category.id(), stored_id);
  }

  let mut current_links = store::category_board::all_in_board_set::<T>(conn, board_set_id)?;
  let imported_links = imported
    .board_categories
    .iter()
    .filter_map(|link| {
      Some((
        *category_ids.get(&link.category_id())?,
        *board_ids.get(&link.board_id())?,
        link.position(),
      ))
    })
    .collect::<Vec<_>>();
  for current in &current_links {
    if !imported_links.iter().any(|(category_id, board_id, _)| {
      *category_id == current.category_id() && *board_id == current.board_id()
    }) {
      store::category_board::delete::<T>(conn, current.id())?;
    }
  }
  current_links.retain(|current| {
    imported_links.iter().any(|(category_id, board_id, _)| {
      *category_id == current.category_id() && *board_id == current.board_id()
    })
  });
  let link_offset = current_links
    .iter()
    .map(CategoryBoard::<T>::position)
    .chain(imported_links.iter().map(|(_, _, position)| *position))
    .max()
    .map_or(0, |max| max + 1);
  for current in &current_links {
    store::category_board::set_position(conn, current.id(), current.position() + link_offset)?;
  }
  for (category_id, board_id, position) in imported_links {
    match current_links
      .iter()
      .find(|current| current.category_id() == category_id && current.board_id() == board_id)
    {
      Some(current) => store::category_board::set_position(conn, current.id(), position)?,
      None => {
        store::category_board::create(
          conn,
          &CategoryBoard::<T>::new(
            board_set_id,
            board_set.board_type(),
            category_id,
            board_id,
            UNSET_ID,
            position,
            None,
          ),
        )?;
      }
    }
  }
  Ok(())
}

fn parse_bbsmenu<T: AttrsExt>(
  bytes: &[u8],
  board_set: BoardSet<T>,
) -> Result<BoardsForImport<T>, Error> {
  let text = decode_menu(bytes);
  let input = BufferQueue::default();
  input.push_back(StrTendril::from(text.as_str()));
  let tokenizer = Tokenizer::new(MenuSink::default(), TokenizerOpts::default());
  let _ = tokenizer.feed(&input);
  tokenizer.end();
  let state = tokenizer.sink.state.into_inner();
  if state.boards.is_empty() {
    return Err(Error::Unknown("bbsmenu contained no boards".to_string()));
  }
  Ok(assemble(board_set, state.categories, state.boards))
}

fn decode_menu(bytes: &[u8]) -> String {
  match std::str::from_utf8(bytes) {
    Ok(text) => text.to_string(),
    Err(_) => encoding_rs::SHIFT_JIS.decode(bytes).0.into_owned(),
  }
}

#[derive(Default)]
struct MenuSink {
  state: RefCell<MenuState>,
}

impl TokenSink for MenuSink {
  type Handle = ();

  fn process_token(&self, token: Token, _line_number: u64) -> TokenSinkResult<()> {
    self.state.borrow_mut().on_token(token);
    TokenSinkResult::Continue
  }
}

#[derive(Default)]
struct MenuState {
  open: Open,
  text: String,
  current: Option<usize>,
  categories: Vec<MenuCategory>,
  boards: Vec<MenuBoard>,
}

struct MenuCategory {
  title: String,
  keys: Vec<String>,
}

struct MenuBoard {
  key: String,
  title: String,
  server: String,
}

#[derive(Default)]
enum Open {
  #[default]
  None,
  Category,
  Board(String),
}

impl MenuState {
  fn on_token(&mut self, token: Token) {
    match token {
      Token::CharacterTokens(text) => {
        if !matches!(self.open, Open::None) {
          self.text.push_str(&text);
        }
      }
      Token::TagToken(tag) => match tag.kind {
        StartTag => self.start_tag(&tag),
        EndTag => self.end_tag(&tag.name),
      },
      _ => {}
    }
  }

  fn start_tag(&mut self, tag: &Tag) {
    let name = &*tag.name;
    if name == "b" {
      self.open = Open::Category;
      self.text.clear();
    } else if name == "a" {
      self.open = href(tag).map(Open::Board).unwrap_or(Open::None);
      self.text.clear();
    }
  }

  fn end_tag(&mut self, name: &LocalName) {
    let name = &**name;
    if name == "b" && matches!(self.open, Open::Category) {
      let title = clean(&self.text);
      self.open = Open::None;
      self.text.clear();
      self.push_category(title);
    } else if name == "a" && matches!(self.open, Open::Board(_)) {
      let Open::Board(href) = std::mem::replace(&mut self.open, Open::None) else {
        return;
      };
      let title = self.text.trim().to_string();
      self.text.clear();
      if let Some(board) = board_from_href(href.trim(), &title) {
        self.push_board(board);
      }
    }
  }

  fn push_category(&mut self, title: String) {
    if title.is_empty() {
      return;
    }
    if let Some(slot) = self
      .categories
      .iter()
      .position(|category| category.title == title)
    {
      self.current = Some(slot);
      return;
    }
    self.categories.push(MenuCategory {
      title,
      keys: Vec::new(),
    });
    self.current = Some(self.categories.len() - 1);
  }

  fn push_board(&mut self, board: MenuBoard) {
    let key = board.key.clone();
    if let Some(slot) = self.current {
      if self.categories[slot]
        .keys
        .iter()
        .any(|existing| existing == &key)
      {
        return;
      }
      self.categories[slot].keys.push(key);
    }
    if self.boards.iter().any(|existing| existing.key == board.key) {
      return;
    }
    self.boards.push(board);
  }
}

fn href(tag: &Tag) -> Option<String> {
  let value = tag
    .attrs
    .iter()
    .find(|attr| &*attr.name.local == "href")?
    .value
    .trim()
    .to_string();
  if value.is_empty() { None } else { Some(value) }
}

fn board_from_href(href: &str, title: &str) -> Option<MenuBoard> {
  let href = href.trim();
  let title = title.trim();
  if href.is_empty() || title.is_empty() {
    return None;
  }
  let url = if let Some(rest) = href.strip_prefix("//") {
    url::Url::parse(&format!("http://{rest}")).ok()?
  } else {
    url::Url::parse(href).ok()?
  };
  if !matches!(url.scheme(), "http" | "https") {
    return None;
  }
  let server = url.host_str()?.to_string();
  let mut segments = url.path().split('/').filter(|segment| !segment.is_empty());
  let key = segments.next()?.to_string();
  if key.is_empty() || key.contains('.') {
    return None;
  }
  if segments.any(|segment| !segment.eq_ignore_ascii_case("index.html")) {
    return None;
  }
  Some(MenuBoard {
    key,
    title: title.to_string(),
    server,
  })
}

fn clean(raw: &str) -> String {
  raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn assemble<T: AttrsExt>(
  board_set: BoardSet<T>,
  menu_categories: Vec<MenuCategory>,
  menu_boards: Vec<MenuBoard>,
) -> BoardsForImport<T> {
  let board_set_id = board_set.id();
  let board_type = board_set.board_type();
  let boards = menu_boards
    .into_iter()
    .enumerate()
    .map(|(index, board)| {
      Board::new(
        board_set_id,
        board_type,
        placeholder_id(index),
        board.key,
        board.title,
        Some(board.server),
        None,
        false,
        None,
      )
    })
    .collect::<Vec<_>>();
  let categories = menu_categories
    .iter()
    .enumerate()
    .map(|(index, category)| {
      Category::new(
        board_set_id,
        board_type,
        placeholder_id(index),
        u64::try_from(index).unwrap_or(u64::MAX),
        Some(category.title.clone()),
        None,
      )
    })
    .collect::<Vec<_>>();
  let mut board_categories = Vec::new();
  for (category_index, category) in menu_categories.iter().enumerate() {
    for (index, key) in category.keys.iter().enumerate() {
      let Some(board_id) = boards
        .iter()
        .find(|board| board.key() == *key)
        .map(|board| board.id())
      else {
        continue;
      };
      board_categories.push(CategoryBoard::new(
        board_set_id,
        board_type,
        placeholder_id(category_index),
        board_id,
        placeholder_id(board_categories.len()),
        u64::try_from(index).unwrap_or(u64::MAX),
        None,
      ));
    }
  }
  BoardsForImport {
    board_set,
    categories,
    board_categories,
    boards,
  }
}

fn placeholder_id(index: usize) -> i64 {
  -i64::try_from(index + 1).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
  use std::time::Duration;

  use super::super::{BoardSet, BoardType, Empty};
  use super::*;

  fn connection() -> (tempfile::TempDir, Connection) {
    let dir = tempfile::tempdir().expect("temporary directory");
    let conn = store::init(&dir.path().join("boards.db"), Duration::from_secs(1)).unwrap();
    (dir, conn)
  }

  fn stored_board_set(conn: &Connection) -> BoardSet {
    store::board_set::create(conn, &board_set()).unwrap()
  }

  fn keys_in(conn: &Connection, board_set: &BoardSet, category: &Category) -> Vec<String> {
    let boards = store::board::all_in_board_set::<Empty>(conn, board_set.id()).unwrap();
    store::category_board::all_in_category::<Empty>(conn, board_set.id(), category.id())
      .unwrap()
      .iter()
      .map(|link| {
        boards
          .iter()
          .find(|board| board.id() == link.board_id())
          .unwrap()
          .key()
          .to_string()
      })
      .collect()
  }

  #[test]
  fn apply_adds_updates_and_retires_boards_and_categories() {
    let (_dir, conn) = connection();
    let board_set = stored_board_set(&conn);
    let first = parse_bbsmenu(
      b"<b>News</b><a href=\"//a.example/news/\">News board</a>\
        <b>Talk</b><a href=\"//a.example/talk/\">Talk board</a><a href=\"//a.example/live/\">Live</a>",
      board_set.clone(),
    )
    .unwrap();
    apply(&conn, &board_set, &first).unwrap();
    let boards = store::board::all_in_board_set::<Empty>(&conn, board_set.id()).unwrap();
    assert_eq!(boards.len(), 3);
    let categories = store::category::all_in_board_set(&conn, board_set.id()).unwrap();
    assert_eq!(
      categories
        .iter()
        .map(|c| c.title().unwrap())
        .collect::<Vec<_>>(),
      ["News", "Talk"]
    );
    assert_eq!(keys_in(&conn, &board_set, &categories[1]), ["talk", "live"]);
    let talk_id = boards.iter().find(|b| b.key() == "talk").unwrap().id();

    // Talk moves ahead of News and is renamed, live leaves, and a new category appears.
    let second = parse_bbsmenu(
      b"<b>Talk</b><a href=\"//b.example/talk/\">Renamed talk</a>\
        <b>News</b><a href=\"//a.example/news/\">News board</a>\
        <b>New</b><a href=\"//a.example/fresh/\">Fresh</a>",
      board_set.clone(),
    )
    .unwrap();
    apply(&conn, &board_set, &second).unwrap();
    let boards = store::board::all_in_board_set::<Empty>(&conn, board_set.id()).unwrap();
    let talk = boards.iter().find(|b| b.key() == "talk").unwrap();
    assert_eq!(talk.id(), talk_id);
    assert_eq!(talk.title(), "Renamed talk");
    assert_eq!(talk.server(), Some("b.example"));
    let live = boards.iter().find(|b| b.key() == "live").unwrap();
    assert!(live.is_deleted());
    assert!(boards.iter().any(|b| b.key() == "fresh" && !b.is_deleted()));
    let categories = store::category::all_in_board_set(&conn, board_set.id()).unwrap();
    assert_eq!(
      categories
        .iter()
        .map(|c| c.title().unwrap())
        .collect::<Vec<_>>(),
      ["Talk", "News", "New"]
    );
    assert_eq!(keys_in(&conn, &board_set, &categories[0]), ["talk"]);
    assert_eq!(keys_in(&conn, &board_set, &categories[2]), ["fresh"]);

    // live comes back and is undeleted, keeping its id.
    let third = parse_bbsmenu(
      b"<b>Talk</b><a href=\"//b.example/talk/\">Renamed talk</a><a href=\"//a.example/live/\">Live</a>",
      board_set.clone(),
    )
    .unwrap();
    apply(&conn, &board_set, &third).unwrap();
    let boards = store::board::all_in_board_set::<Empty>(&conn, board_set.id()).unwrap();
    let live = boards.iter().find(|b| b.key() == "live").unwrap();
    assert!(!live.is_deleted());
    let categories = store::category::all_in_board_set(&conn, board_set.id()).unwrap();
    assert_eq!(categories.len(), 1);
    assert_eq!(keys_in(&conn, &board_set, &categories[0]), ["talk", "live"]);
  }

  fn board_set() -> BoardSet {
    BoardSet::new(7, 1, BoardType::Giko, None, "5ch".to_string(), None)
  }

  fn sjis(text: &str) -> Vec<u8> {
    encoding_rs::SHIFT_JIS.encode(text).0.into_owned()
  }

  #[test]
  fn parse_bbsmenu_reads_categories_and_protocol_relative_urls() {
    let menu = "<html><body>\
<a href=\"https://menu.5ch.net/bbsmenu.html\">menu</a>\
<a href=\"  //extra.example/loose/  \">  Loose &amp; Free  </a>\
<b>News</b>\
<a href=\"  https://news.example/news/  \">  ニュース  </a>\
<a href=\"//news.example/news/index.html\">duplicate</a>\
<b>News</b>\
<a href=\"  //news.example/more/  \">  More  </a>\
<a href=\"  //blank.example/blank/  \">   </a>\
<b>Talk</b>\
<a href=\"  //talk.example/live/  \">  Live  </a>\
<a href=\"mailto:a@b.c\">skip</a>\
<a href=\"//talk.example/live/extra/page\">nested</a>\
</body></html>";
    let parsed = parse_bbsmenu(menu.as_bytes(), board_set()).unwrap();
    assert_eq!(parsed.board_set.id(), 7);
    assert_eq!(parsed.boards.len(), 4);
    assert_eq!(parsed.boards[0].key(), "loose");
    assert_eq!(parsed.boards[0].title(), "Loose & Free");
    assert_eq!(parsed.boards[0].server(), Some("extra.example"));
    assert_eq!(parsed.boards[0].id(), -1);
    assert!(parsed.boards[0].fetched_at().is_none());
    assert!(!parsed.boards[0].is_deleted());
    assert!(
      parsed
        .board_categories
        .iter()
        .all(|link| link.board_id() != parsed.boards[0].id())
    );

    assert_eq!(parsed.categories.len(), 2);
    assert_eq!(parsed.categories[0].title(), Some("News"));
    assert_eq!(parsed.categories[0].id(), -1);
    assert_eq!(parsed.categories[0].position(), 0);
    assert_eq!(parsed.categories[1].title(), Some("Talk"));
    assert_eq!(parsed.categories[1].position(), 1);
    assert_eq!(
      parsed
        .board_categories
        .iter()
        .filter(|link| link.category_id() == parsed.categories[0].id())
        .map(|link| {
          parsed
            .boards
            .iter()
            .find(|board| board.id() == link.board_id())
            .unwrap()
            .key()
        })
        .collect::<Vec<_>>(),
      ["news", "more"]
    );
    assert_eq!(parsed.boards[1].title(), "ニュース");
    assert_eq!(parsed.boards[1].server(), Some("news.example"));
    assert_eq!(parsed.boards[2].key(), "more");
    assert_eq!(parsed.boards[2].server(), Some("news.example"));
    assert_eq!(
      parsed
        .board_categories
        .iter()
        .filter(|link| link.category_id() == parsed.categories[1].id())
        .map(|link| link.board_id())
        .collect::<Vec<_>>(),
      [-4]
    );
    assert_eq!(parsed.boards[3].key(), "live");
    assert_eq!(parsed.boards[3].server(), Some("talk.example"));

    let decoded = parse_bbsmenu(
      &sjis("<b>地震</b><a href=\"  //eq.example/eq/  \">  地震  </a>"),
      board_set(),
    )
    .unwrap();
    assert_eq!(decoded.categories[0].title(), Some("地震"));
    assert_eq!(decoded.boards[0].key(), "eq");
    assert_eq!(decoded.boards[0].title(), "地震");
    assert_eq!(decoded.boards[0].server(), Some("eq.example"));
    assert!(parse_bbsmenu(b"<html></html>", board_set()).is_err());
  }
}
