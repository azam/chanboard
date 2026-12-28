use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::tree::{TreeEntry, TreeEvent, TreeItem, TreeState, tree};
use gpui_kit::component::{
  ActiveTheme, Icon, Sizable, StyledExt, WindowExt, h_flex, resizable_panel, v_resizable,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
  App, AppContext, ClickEvent, Context, Entity, IntoElement, ParentElement, Pixels, Render,
  SharedString, Styled, Subscription, WeakEntity, Window, px,
};
use kanichan::{
  AttrsExpr, BoardField, BoardId, BoardSetField, BoardSetTable, BoardTable, CategoryBoardField,
  CategoryField, QueryExpr, QueryOrder,
};
use smallvec::SmallVec;

use crate::app::EMPTY;
use crate::error::Error;
use crate::events::{BoardEvent, BoardSetEvent};
use crate::session::{HasWeakSession, Session};
use crate::types::{
  Board, BoardAttrs, BoardSet, Category, CategoryAttrs, CategoryBoard, board_scheduled,
};
use crate::ui::header::Header;
use crate::ui::import_boards::ImportBoards;
use crate::ui::rename_board_set::RenameBoardSet;
use crate::ui::update_interval::UpdateInterval;

/// What a tree node stands for, keyed by the node's tree item id.
enum TreeNode {
  BoardSet(BoardSet),
  Category(Category),
  Board {
    id: BoardId,
    is_scheduled: bool,
    is_starred: bool,
  },
}

impl TreeNode {
  const PREFIX_BOARD_SET: &'static str = "s:";
  const PREFIX_CATEGORY: &'static str = "c:";
  const PREFIX_BOARD: &'static str = "b:";
  const PREFIX_CATEGORY_BOARD: &'static str = "d:";

  fn key(prefix: &str, id: i64) -> SharedString {
    SharedString::new(format!("{prefix}{id:#08x}"))
  }

  fn board(board: &Board) -> Self {
    TreeNode::Board {
      id: BoardId::from(board),
      is_scheduled: board_scheduled(board),
      is_starred: board_starred(board),
    }
  }
}

pub(crate) struct BoardsTree {
  session: WeakEntity<Session>,
  nodes: HashMap<SharedString, TreeNode>,
  all_state: Entity<TreeState>,
  starred_state: Entity<TreeState>,
  scheduled_state: Entity<TreeState>,
  _board_set_event_listener: Subscription,
  _board_event_listener: Subscription,
  _tree_event_listener: Subscription,
}

impl BoardsTree {
  const ID: &'static str = "boards_tree";
  const SCHEDULED_BOARDS_ID: &'static str = "boards_tree-scheduled";
  const STARRED_BOARDS_ID: &'static str = "boards_tree-starred";
  const ALL_BOARDS_ID: &'static str = "boards_tree-all";
  const IMPORT_ID: &'static str = "boards_tree-import";
  const SCHEDULE_ICON_ID_PREFIX: &'static str = "boards_tree-schedule_icon-";
  const STAR_ICON_ID_PREFIX: &'static str = "boards_tree-star_icon-";

  pub(crate) fn new(session: Entity<Session>, app: &mut App) -> Entity<Self> {
    app.new(|cx| {
      let all_state = cx.new(|cx| TreeState::new(cx).items(Vec::new()));
      let starred_state = cx.new(|cx| TreeState::new(cx).items(Vec::new()));
      let scheduled_state = cx.new(|cx| TreeState::new(cx).items(Vec::new()));
      let _board_set_event_listener =
        cx.subscribe(&session, |this: &mut Self, _, evt: &BoardSetEvent, cx| {
          let res = match evt {
            BoardSetEvent::Updated(_) | BoardSetEvent::Deleted(_) => this.load_boards_data(cx),
          };
          if let Err(err) = res {
            eprintln!("BoardsTree: {err:#}");
          }
        });
      let _board_event_listener =
        cx.subscribe(&session, |this: &mut Self, _, evt: &BoardEvent, cx| {
          let BoardEvent::Updated(board_id) = evt;
          if let Err(err) = this.board_updated(board_id, cx) {
            eprintln!("BoardsTree: {err:#}");
          }
        });
      let _tree_event_listener =
        cx.subscribe(&all_state, |this: &mut Self, _, evt: &TreeEvent, cx| {
          if let Err(err) = this.category_toggled(evt, cx) {
            eprintln!("BoardsTree: {err:#}");
          }
        });
      let mut view = Self {
        session: session.downgrade(),
        nodes: HashMap::new(),
        all_state,
        starred_state,
        scheduled_state,
        _board_set_event_listener,
        _board_event_listener,
        _tree_event_listener,
      };
      if let Err(err) = view.load_boards_data(cx) {
        eprintln!("BoardsTree: {err:#}");
      }
      view
    })
  }

  /// Rebuilds the trees when the flags of the board differ from the shown ones. Every run of a job
  /// updates its board, and a rebuild expands the board sets again.
  fn board_updated(&mut self, board_id: &BoardId, cx: &mut App) -> Result<(), Error> {
    let board = self.session.read_with(cx, |session, app| {
      Board::get(
        session.boards.read(app),
        board_id.board_set_id(),
        board_id.id(),
      )
    })??;
    let Some(board) = board else {
      return Ok(());
    };
    // A board without a category has no node until it is starred or scheduled.
    let shown = self
      .nodes
      .values()
      .find_map(|node| match node {
        TreeNode::Board {
          id,
          is_scheduled,
          is_starred,
        } if id == board_id => Some((*is_scheduled, *is_starred)),
        _ => None,
      })
      .unwrap_or_default();
    if shown != (board_scheduled(&board), board_starred(&board)) {
      self.load_boards_data(cx)?;
    }
    Ok(())
  }

  /// Saves whether `evt` opened or closed a category. Board sets are always shown open.
  fn category_toggled(&mut self, evt: &TreeEvent, cx: &mut App) -> Result<(), Error> {
    let (key, is_expanded) = match evt {
      TreeEvent::Expanded(key) => (key, true),
      TreeEvent::Collapsed(key) => (key, false),
    };
    let Some(TreeNode::Category(category)) = self.nodes.get(key) else {
      return Ok(());
    };
    let category_id = category.id();
    let mut attrs = category.attrs().copied().unwrap_or_default();
    if attrs.is_expanded == Some(is_expanded) {
      return Ok(());
    }
    attrs.is_expanded = Some(is_expanded);
    let updated = self.session.read_with(cx, |session, app| {
      Category::set_attrs(session.boards.read(app), category_id, Some(attrs))
    })??;
    // The node keeps the saved attributes, so the next toggle starts from them.
    if let (Some(updated), Some(node)) = (updated, self.nodes.get_mut(key)) {
      *node = TreeNode::Category(updated);
    }
    Ok(())
  }

  /// Reads every board set, category and board, and rebuilds both trees and the node index.
  pub(crate) fn load_boards_data(&mut self, cx: &mut App) -> Result<(), Error> {
    let starred_expr =
      QueryExpr::<BoardTable>::attrs(AttrsExpr::key("is_starred").map_err(Error::Board)?.eq(true));
    let scheduled_expr = QueryExpr::<BoardTable>::attrs(
      AttrsExpr::key("is_scheduled")
        .map_err(Error::Board)?
        .eq(true),
    );
    let (board_sets, categories, boards, category_boards, starred, scheduled) =
      self.session.read_with(cx, |session, app| {
        let bcx = session.boards.read(app);
        (
          BoardSet::query(
            bcx,
            None,
            Some(&[QueryOrder::<BoardSetTable>::field(BoardSetField::Position)]),
          ),
          Category::query(
            bcx,
            None,
            Some(&[
              QueryOrder::field(CategoryField::BoardSetId),
              QueryOrder::field(CategoryField::Position),
            ]),
          ),
          Board::query(
            bcx,
            None,
            Some(&[
              QueryOrder::field(BoardField::BoardSetId),
              QueryOrder::field(BoardField::Title),
            ]),
          ),
          CategoryBoard::query(
            bcx,
            None,
            Some(&[
              QueryOrder::field(CategoryBoardField::BoardSetId),
              QueryOrder::field(CategoryBoardField::Position),
            ]),
          ),
          Board::query(
            bcx,
            Some(&starred_expr),
            Some(&[
              QueryOrder::field(BoardField::FetchedAt),
              QueryOrder::field(BoardField::Id),
            ]),
          ),
          Board::query(
            bcx,
            Some(&scheduled_expr),
            Some(&[
              QueryOrder::field(BoardField::FetchedAt),
              QueryOrder::field(BoardField::Id),
            ]),
          ),
        )
      })?;
    let (board_sets, categories, boards, category_boards, starred, scheduled) = (
      board_sets?,
      categories?,
      boards?,
      category_boards?,
      starred?,
      scheduled?,
    );
    // Stable sorts, so grouping below keeps each group in position order.
    // board_sets.sort_by_key(BoardSet::position);
    // categories.sort_by_key(Category::position);
    // category_boards.sort_by_key(CategoryBoard::position);

    let mut nodes = HashMap::with_capacity(
      board_sets.len() + categories.len() + category_boards.len() + boards.len(),
    );
    let boards = boards
      .into_iter()
      .map(|board| (board.id(), board))
      .collect::<HashMap<i64, Board>>();

    let mut boards_by_category = HashMap::<(i64, i64), SmallVec<[TreeItem; 10]>>::new();
    for category_board in category_boards {
      let Some(board) = boards.get(&category_board.board_id()) else {
        continue;
      };
      let key = TreeNode::key(TreeNode::PREFIX_CATEGORY_BOARD, category_board.id());
      nodes.insert(key.clone(), TreeNode::board(board));
      boards_by_category
        .entry((category_board.board_set_id(), category_board.category_id()))
        .or_default()
        .push(TreeItem::new(key, board.title()));
    }

    let mut categories_by_board_set = HashMap::<i64, SmallVec<[TreeItem; 10]>>::new();
    for category in categories {
      let key = TreeNode::key(TreeNode::PREFIX_CATEGORY, category.id());
      let children = boards_by_category
        .remove(&(category.board_set_id(), category.id()))
        .unwrap_or_default();
      // A category that was never opened or closed is shown closed.
      let is_expanded = category
        .attrs()
        .and_then(|attrs: &CategoryAttrs| attrs.is_expanded)
        .unwrap_or(false);
      categories_by_board_set
        .entry(category.board_set_id())
        .or_default()
        .push(
          TreeItem::new(key.clone(), category.title().unwrap_or(""))
            .folder(true)
            .expanded(is_expanded)
            .children(children),
        );
      nodes.insert(key, TreeNode::Category(category));
    }

    // TODO: Boards without a category.
    let tree_items = board_sets
      .into_iter()
      .map(|board_set| {
        let key = TreeNode::key(TreeNode::PREFIX_BOARD_SET, board_set.id());
        let children = categories_by_board_set
          .remove(&board_set.id())
          .unwrap_or_default();
        let item = TreeItem::new(key.clone(), board_set.title())
          .folder(true)
          .expanded(true)
          .children(children);
        nodes.insert(key, TreeNode::BoardSet(board_set));
        item
      })
      .collect::<Vec<TreeItem>>();

    let starred_items = starred
      .iter()
      .map(|board| {
        let key = TreeNode::key(TreeNode::PREFIX_BOARD, board.id());
        nodes.insert(key.clone(), TreeNode::board(board));
        TreeItem::new(key, board.title())
      })
      .collect::<SmallVec<[TreeItem; 10]>>();

    let scheduled_items = scheduled
      .iter()
      .map(|board| {
        let key = TreeNode::key(TreeNode::PREFIX_BOARD, board.id());
        nodes.insert(key.clone(), TreeNode::board(board));
        TreeItem::new(key, board.title())
      })
      .collect::<SmallVec<[TreeItem; 10]>>();

    self.nodes = nodes;
    self.all_state.update(cx, move |state, cx| {
      state.set_items(tree_items, cx);
    });
    self.starred_state.update(cx, move |state, cx| {
      state.set_items(starred_items.into_vec(), cx);
    });
    self.scheduled_state.update(cx, move |state, cx| {
      state.set_items(scheduled_items.into_vec(), cx);
    });
    Ok(())
  }

  #[cfg(test)]
  pub(crate) fn shows_scheduled(&self, board_id: &BoardId) -> bool {
    self
      .nodes
      .values()
      .any(|node| matches!(node, TreeNode::Board { id, is_scheduled: true, .. } if id == board_id))
  }

  /// Asks before deleting `board_set` with all its boards, threads and posts.
  fn confirm_delete(
    session: WeakEntity<Session>,
    board_set: BoardSet,
    window: &mut Window,
    cx: &mut App,
  ) {
    let (title, confirm, cancel) = label!(
      session,
      cx,
      "boards_tree-delete_title",
      "boards_tree-delete",
      "cancel"
    )
    .unwrap_or((EMPTY, EMPTY, EMPTY));
    let name = board_set.title().to_string();
    let description = session
      .read_with(cx, |session, app| {
        session.label_with_name("boards_tree-delete_confirm", &name, app)
      })
      .unwrap_or(EMPTY);
    window.open_alert_dialog(cx, move |dialog, _, _| {
      let session = session.clone();
      let board_set = board_set.clone();
      dialog
        .confirm()
        .title(title.clone())
        .description(description.clone())
        .ok_text(confirm.clone())
        .ok_variant(ButtonVariant::Danger)
        .cancel_text(cancel.clone())
        .on_ok(move |_, _, app| {
          let deleted = session.update(app, |session, cx| {
            let boards = session.boards.read(cx).clone();
            board_set.delete(&boards)?;
            // A selection inside the deleted board set no longer points at anything.
            let board_set_id = board_set.id();
            session.update_state(cx, |state| {
              if state
                .selected_board
                .as_ref()
                .is_some_and(|board| board.board_set_id() == board_set_id)
              {
                state.selected_board = None;
              }
              if state
                .selected_thread
                .as_ref()
                .is_some_and(|thread| thread.board_set_id() == board_set_id)
              {
                state.selected_thread = None;
              }
            });
            session.deleted_board_set(board_set_id, cx);
            Ok::<(), Error>(())
          });
          match deleted {
            Ok(Ok(())) => {}
            Ok(Err(err)) => eprintln!("BoardsTree::confirm_delete: {err:#}"),
            Err(err) => eprintln!("BoardsTree::confirm_delete: {err:#}"),
          }
          true
        })
    });
  }

  /// One node of either tree. A board node selects its board on double click.
  fn render_node(
    &self,
    entity: Entity<Self>,
    index: usize,
    entry: &TreeEntry,
    padding: Pixels,
    cx: &App,
  ) -> ListItem {
    let (icon_name, is_scheduled, is_starred, board_id) = match self.nodes.get(&entry.item().id) {
      Some(TreeNode::BoardSet(_)) => (IconName::Globe, None, None, None),
      Some(TreeNode::Category(category)) => {
        let icon_name = if category
          .attrs()
          .and_then(|attrs| attrs.is_expanded)
          .unwrap_or(false)
        {
          IconName::FolderOpen
        } else {
          IconName::Folder
        };
        (icon_name, None, None, None)
      }
      Some(TreeNode::Board {
        id,
        is_scheduled,
        is_starred,
      }) => (
        IconName::MessagesSquare,
        Some(*is_scheduled),
        Some(*is_starred),
        Some(id.clone()),
      ),
      None => (IconName::Trash, None, None, None), // We should not reach here
    };
    ListItem::new(index)
      .w_full()
      .py_0()
      .pl(padding)
      .child(
        h_flex()
          .child(
            h_flex()
              .gap_2()
              .overflow_hidden()
              .child(icon_name)
              .child(entry.item().label.clone()),
          )
          .justify_between()
          .when_some(board_id.clone(), {
            let entity = entity.clone();
            move |this, board_id| {
              let is_scheduled = is_scheduled.unwrap();
              let scheduled_btn = Button::new((Self::SCHEDULE_ICON_ID_PREFIX, index))
                .ghost()
                .icon(if is_scheduled {
                  Icon::new(IconName::Timer)
                } else {
                  Icon::new(IconName::TimerOff).text_color(cx.theme().muted_foreground)
                })
                .on_click({
                  let session = self.session.clone();
                  let board_id = board_id.clone();
                  move |_evt, _, cx| {
                    cx.stop_propagation();
                    // The tree and the jobs both follow the emitted update.
                    match session.update(cx, |session, cx| {
                      session.set_board_scheduled(board_id.clone(), !is_scheduled, cx)
                    }) {
                      Ok(Ok(())) => {}
                      Ok(Err(err)) => eprintln!("BoardsTree: failed scheduling board: {err:#}"),
                      Err(err) => eprintln!("BoardsTree: failed scheduling board: {err:#}"),
                    }
                  }
                });
              let is_starred = is_starred.unwrap();
              let starred_btn = Button::new((Self::STAR_ICON_ID_PREFIX, index))
                .ghost()
                .icon(if is_starred {
                  Icon::new(IconName::StarFill)
                } else {
                  Icon::new(IconName::Star).text_color(cx.theme().muted_foreground)
                })
                .on_click({
                  let session = self.session.clone();
                  let entity = entity.clone();
                  let board_id = board_id.clone();
                  move |_evt, _, cx| {
                    cx.stop_propagation();
                    session
                      .read_with(cx, |session, cx| {
                        session.boards.read_with(cx, |bcx, _| {
                          let board = Board::get(bcx, board_id.board_set_id(), board_id.id())
                            .expect("failed reading board")
                            .expect("board missing");
                          let mut attrs = board.attrs().copied().unwrap_or_default();
                          attrs.is_starred = Some(!is_starred);
                          Board::set_attrs(
                            bcx,
                            board_id.board_set_id(),
                            board_id.id(),
                            Some(attrs),
                          )
                          .expect("failed starring board");
                        });
                      })
                      .expect("failed reading session");
                    entity.update(cx, |elem, cx| {
                      elem
                        .load_boards_data(cx)
                        .expect("failed loading boards data");
                    });
                  }
                });
              this.child(h_flex().gap_0().child(scheduled_btn).child(starred_btn))
            }
          }),
      )
      .when_some(board_id.clone(), |item, board_id| {
        let session = self.session.clone();
        item.on_click(move |evt: &ClickEvent, _, app| {
          if evt.click_count() < 2 {
            return;
          }
          let board_id = board_id.clone();
          if let Err(err) = session.update(app, |session, cx| {
            session.update_state(cx, |state| state.selected_board = Some(board_id));
          }) {
            eprintln!("BoardsTree: {err:#}");
          }
          app.stop_propagation();
        })
      })
  }
}

impl HasWeakSession for BoardsTree {
  #[inline(always)]
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

impl Render for BoardsTree {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let (
      starred_title,
      scheduled_title,
      all_title,
      import_label,
      update_label,
      rename_label,
      interval_label,
      delete_label,
    ) = label!(
      self.session,
      cx,
      Self::STARRED_BOARDS_ID,
      Self::SCHEDULED_BOARDS_ID,
      Self::ALL_BOARDS_ID,
      "boards_tree-import",
      "boards_tree-update",
      "boards_tree-rename",
      "boards_tree-update_interval",
      "boards_tree-delete"
    )
    .expect("failed getting labels");
    let entity = cx.entity();
    let starred_board_size = self
      .session
      .read_with(cx, |this, _| this.state().boards_starred_size)
      .expect("failed reading session");
    let scheduled_board_size = self
      .session
      .read_with(cx, |this, _| this.state().boards_scheduled_size)
      .expect("failed reading session");
    v_resizable(Self::ID)
      .child(
        resizable_panel()
          .size(starred_board_size)
          .min_w_40()
          .v_flex()
          .child(Header::new(starred_title))
          .child(tree(&self.starred_state, {
            let entity = entity.clone();
            move |index, entry, _, _, app| {
              entity
                .read(app)
                .render_node(entity.clone(), index, entry, px(0.), app)
            }
          })),
      )
      .child(
        resizable_panel()
          .size(scheduled_board_size)
          .min_w_40()
          .v_flex()
          .child(Header::new(scheduled_title))
          .child(tree(&self.scheduled_state, {
            let entity = entity.clone();
            move |index, entry, _, _, app| {
              entity
                .read(app)
                .render_node(entity.clone(), index, entry, px(0.), app)
            }
          })),
      )
      .child(
        resizable_panel()
          .min_w_40()
          .v_flex()
          .child(
            Header::new(all_title).right(
              Button::new(Self::IMPORT_ID)
                .ghost()
                .small()
                .icon(IconName::Plus)
                .tooltip(import_label)
                .on_click({
                  let session = self.session.clone();
                  move |_, _, app| {
                    ImportBoards::open(session.clone(), None, app);
                  }
                }),
            ),
          )
          .child(
            tree(&self.all_state, {
              let entity = entity.clone();
              move |index, entry, _, _, app| {
                entity.read(app).render_node(
                  entity.clone(),
                  index,
                  entry,
                  px(12.) * entry.depth() + px(4.),
                  app,
                )
              }
            })
            .context_menu(move |_, entry, menu, _, cx| {
              // Only board sets can be updated.
              let boards_tree = entity.read(cx);
              let Some(TreeNode::BoardSet(board_set)) = boards_tree.nodes.get(&entry.item().id)
              else {
                return menu;
              };
              let board_set = board_set.clone();
              let session = boards_tree.session.clone();
              menu
                .item({
                  let board_set = board_set.clone();
                  let session = session.clone();
                  PopupMenuItem::new(update_label.clone()).on_click(move |_, _, app| {
                    ImportBoards::open(session.clone(), Some(board_set.clone()), app);
                  })
                })
                .item({
                  let board_set = board_set.clone();
                  let session = session.clone();
                  PopupMenuItem::new(rename_label.clone()).on_click(move |_, _, app| {
                    RenameBoardSet::open(session.clone(), board_set.clone(), app);
                  })
                })
                .item({
                  let board_set_id = board_set.id();
                  let session = session.clone();
                  PopupMenuItem::new(interval_label.clone()).on_click(move |_, _, app| {
                    UpdateInterval::open(session.clone(), board_set_id, app);
                  })
                })
                .separator()
                .item(PopupMenuItem::new(delete_label.clone()).danger().on_click(
                  move |_, window, app| {
                    Self::confirm_delete(session.clone(), board_set.clone(), window, app);
                  },
                ))
            }),
          ),
      )
      .on_resize({
        let session = self.session.clone();
        move |state, _, cx| {
          let Some(starred_size) = state.read(cx).sizes().get(0).copied() else {
            return;
          };
          let Some(scheduled_size) = state.read(cx).sizes().get(1).copied() else {
            return;
          };
          if let Err(err) = session.update(cx, |session, cx| {
            session.update_state(cx, |state| {
              state.boards_starred_size = starred_size;
              state.boards_scheduled_size = scheduled_size;
            });
          }) {
            eprintln!("BoardsTree: {err:#}");
          }
        }
      })
  }
}

fn board_starred(board: &Board) -> bool {
  board
    .attrs()
    .and_then(|attrs: &BoardAttrs| attrs.is_starred)
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
  use gpui_kit::TestAppContext;

  use super::*;

  #[test]
  fn a_category_keeps_its_expanded_state() {
    let cx = TestAppContext::single();
    let dir = tempfile::tempdir().expect("temp dir");
    let session = cx.update(|app| {
      gpui_kit::init(app);
      let session = app.new(|cx| Session::try_new(dir.path(), dir.path(), cx).expect("session"));
      session
        .read(app)
        .boards
        .read(app)
        .connection()
        .execute_batch(
          "INSERT INTO board_sets (id, position, board_type, title) VALUES (1, 0, 'giko', 'set');
        INSERT INTO boards (id, board_set_id, key, title) VALUES (1, 1, 'news', 'News');
        INSERT INTO categories (id, board_set_id, position, title) VALUES (1, 1, 0, 'News');
        INSERT INTO category_boards (id, category_id, board_id, position) VALUES (1, 1, 1, 0);",
        )
        .expect("sql");
      session
    });
    let view = cx.update(|app| BoardsTree::new(session.clone(), app));
    let category_key = TreeNode::key(TreeNode::PREFIX_CATEGORY, 1);
    let board_key = TreeNode::key(TreeNode::PREFIX_CATEGORY_BOARD, 1);
    // Whether the category is open, and whether its board is shown.
    let shown = |cx: &TestAppContext| {
      cx.read(|app| {
        let state = view.read(app).all_state.read(app);
        let category = state.index_of(&category_key).expect("category");
        (
          state.entry(category).expect("category").is_expanded(),
          state.index_of(&board_key).is_some(),
        )
      })
    };
    let toggle = |cx: &TestAppContext, evt: TreeEvent| {
      cx.update(|app| {
        view.update(app, |view, cx| {
          view.category_toggled(&evt, cx).expect("toggle")
        })
      });
    };
    let saved = |cx: &TestAppContext| {
      cx.read(|app| {
        Category::get(session.read(app).boards.read(app), 1)
          .expect("category")
          .expect("category")
          .attrs()
          .and_then(|attrs| attrs.is_expanded)
      })
    };

    // A category without the attribute is closed.
    assert_eq!(shown(&cx), (false, false));
    assert_eq!(saved(&cx), None);

    toggle(&cx, TreeEvent::Expanded(category_key.clone()));
    assert_eq!(saved(&cx), Some(true));
    // A rebuild, as after an import, keeps the category open.
    cx.update(|app| view.update(app, |view, cx| view.load_boards_data(cx).expect("load")));
    assert_eq!(shown(&cx), (true, true));

    toggle(&cx, TreeEvent::Collapsed(category_key.clone()));
    assert_eq!(saved(&cx), Some(false));
    cx.update(|app| view.update(app, |view, cx| view.load_boards_data(cx).expect("load")));
    assert_eq!(shown(&cx), (false, false));

    // Closing a board set saves nothing.
    let board_set_key = TreeNode::key(TreeNode::PREFIX_BOARD_SET, 1);
    toggle(&cx, TreeEvent::Collapsed(board_set_key));
    assert_eq!(saved(&cx), Some(false));
  }
}
