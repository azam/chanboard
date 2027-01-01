use std::rc::Rc;
use std::time::Duration;

use kanichan::{BoardContext, BoardType, Empty, JsonAttrsExt};

use crate::http::BoardFetcher;

/// Wait between two jobs of a board set without an interval of its own.
pub(crate) const DEFAULT_UPDATE_INTERVAL: Duration = Duration::from_secs(15);
pub(crate) const MIN_UPDATE_INTERVAL: Duration = Duration::from_secs(1);
pub(crate) const MAX_UPDATE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

pub(crate) type BoxedFetcher = Box<dyn Fn(&BoardType) -> BoardFetcher + Send + Sync>;
pub(crate) type Boards = Rc<BoardContext<BoxedFetcher>>;

// TODO: replace with type alias impl trait when stable
// https://github.com/rust-lang/rust/issues/63063
// https://doc.rust-lang.org/beta/unstable-book/language-features/type-alias-impl-trait.html

pub(crate) type Board = kanichan::Board<BoardAttrs>;
pub(crate) type BoardSet = kanichan::BoardSet<BoardSetAttrs>;
pub(crate) type Category = kanichan::Category<CategoryAttrs>;
pub(crate) type CategoryBoard = kanichan::CategoryBoard<Empty>;
pub(crate) type Post = kanichan::Post<PostAttrs>;
pub(crate) type Thread = kanichan::Thread<ThreadAttrs>;

/// Attributes stored on a board set.
#[derive(
  Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(default)]
pub(crate) struct BoardSetAttrs {
  /// Wait between two scheduled jobs of the board set.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) update_interval_ms: Option<i64>,
}

/// Attributes stored on a board.
#[derive(
  Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(default)]
pub(crate) struct BoardAttrs {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) is_starred: Option<bool>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) is_scheduled: Option<bool>,
}

/// Attributes stored on a thread.
#[derive(
  Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(default)]
pub(crate) struct ThreadAttrs {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) is_starred: Option<bool>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) is_scheduled: Option<bool>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) posts_tab_position: Option<u64>,
}

/// Attributes stored on a post.
#[derive(
  Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(default)]
pub(crate) struct PostAttrs {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) is_starred: Option<bool>,
}

/// Attributes stored on a category.
#[derive(
  Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(default)]
pub(crate) struct CategoryAttrs {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) is_expanded: Option<bool>,
}

impl JsonAttrsExt for BoardSetAttrs {}
impl JsonAttrsExt for BoardAttrs {}
impl JsonAttrsExt for ThreadAttrs {}
impl JsonAttrsExt for PostAttrs {}
impl JsonAttrsExt for CategoryAttrs {}

/// The tab position of the thread.
pub(crate) fn thread_posts_tab_position(thread: &Thread) -> Option<u64> {
  thread.attrs().and_then(|attrs| attrs.posts_tab_position)
}

/// Wait between two jobs of `board_set`, kept within the allowed range.
pub(crate) fn update_interval(board_set: &BoardSet) -> Duration {
  board_set
    .attrs()
    .and_then(|attrs| attrs.update_interval_ms)
    .map_or(DEFAULT_UPDATE_INTERVAL, |ms| {
      Duration::from_millis(u64::try_from(ms).unwrap_or(0))
        .clamp(MIN_UPDATE_INTERVAL, MAX_UPDATE_INTERVAL)
    })
}

/// Whether the threads of `board` are updated on a schedule.
pub(crate) fn board_scheduled(board: &Board) -> bool {
  board
    .attrs()
    .and_then(|attrs| attrs.is_scheduled)
    .unwrap_or(false)
}

/// Whether the posts of `thread` are updated on a schedule. An archived thread never is.
pub(crate) fn thread_scheduled(thread: &Thread) -> bool {
  !thread.is_archived()
    && thread
      .attrs()
      .and_then(|attrs| attrs.is_scheduled)
      .unwrap_or(false)
}

#[cfg(test)]
mod tests {
  use kanichan::AttrsExt;

  use super::*;

  #[test]
  fn board_attrs_round_trip() {
    let attrs = BoardAttrs {
      is_starred: Some(true),
      is_scheduled: None,
    };
    let bytes = attrs.to_bytes().unwrap().unwrap();
    assert_eq!(BoardAttrs::from_bytes(&bytes).unwrap(), attrs);
    assert_eq!(
      BoardAttrs::from_bytes(b"{}").unwrap(),
      BoardAttrs::default()
    );
    assert!(BoardAttrs::from_bytes(b"not json").is_err());
  }

  #[test]
  fn thread_and_post_attrs_round_trip() {
    let thread = ThreadAttrs {
      is_starred: None,
      is_scheduled: Some(true),
      posts_tab_position: None,
    };
    let thread_bytes = thread.to_bytes().unwrap().unwrap();
    assert_eq!(ThreadAttrs::from_bytes(&thread_bytes).unwrap(), thread);

    let post = PostAttrs {
      is_starred: Some(false),
    };
    let post_bytes = post.to_bytes().unwrap().unwrap();
    assert_eq!(PostAttrs::from_bytes(&post_bytes).unwrap(), post);
    assert_eq!(PostAttrs::default().to_bytes().unwrap().unwrap(), b"{}");

    let category = CategoryAttrs {
      is_expanded: Some(false),
    };
    let category_bytes = category.to_bytes().unwrap().unwrap();
    assert_eq!(
      CategoryAttrs::from_bytes(&category_bytes).unwrap(),
      category
    );
  }
}
