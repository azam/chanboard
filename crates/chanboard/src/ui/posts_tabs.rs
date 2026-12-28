use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Sizable, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
  App, AppContext, ClipboardItem, Context, Entity, InteractiveElement, IntoElement, ParentElement,
  Render, ScrollHandle, SharedString, Styled, Subscription, WeakEntity, Window,
};
use kanichan::{AttrsExpr, BoardId, QueryExpr, QueryOrder, ThreadId};
use smallvec::SmallVec;

use crate::app::{EMPTY, EMPTY_STRING};
use crate::error::Error;
use crate::events::{StateEvent, ThreadEvent};
use crate::session::{HasWeakSession, Session};
use crate::types::{Thread, ThreadAttrs, thread_scheduled};
use crate::ui::posts::Posts;

pub(crate) struct PostsTabs {
  session: WeakEntity<Session>,
  threads: SmallVec<[Thread; 4]>,
  index: Option<usize>,
  tab_scroll_handle: ScrollHandle,
  posts: Entity<Posts>,
  _selected_thread_listener: Subscription,
  _thread_updated_listener: Subscription,
}

impl PostsTabs {
  const ID: &'static str = "posts_tabs";
  const TAB_BAR_ID: &'static str = "posts_tabs-tab_bar";
  const TAB_ID: &'static str = "posts_tabs-tab";
  const CLOSE_TAB_ICON_ID: &'static str = "posts_tabs-close_tab_icon";

  pub(crate) fn new(session: Entity<Session>, window: &mut Window, cx: &mut App) -> Entity<Self> {
    cx.new(|cx| {
      let thread_ids = SmallVec::new();
      let tab_scroll_handle = ScrollHandle::new();
      let index = None;
      let _thread_updated_listener = cx.subscribe(
        &session,
        |this: &mut PostsTabs, _, ThreadEvent::Updated(thread_id): &ThreadEvent, cx| {
          println!("thread updated");
          if let Err(err) = this.reload_thread(thread_id, cx) {
            eprintln!("failed loading posts tabs on thread update: {err}");
          }
        },
      );
      let _selected_thread_listener =
        cx.subscribe(&session, |this: &mut Self, _, evt: &StateEvent, cx| {
          let StateEvent::SelectedThread(Some(thread_id)) = evt else {
            return;
          };
          println!("PostsTabs::_selected_thread_listener {:?}", thread_id);
          this.open(thread_id, cx).expect("failed opening posts tab");
        });
      let posts = Posts::new(&session, None, window, cx);
      let session = session.downgrade();
      let mut this = Self {
        session,
        threads: thread_ids,
        index,
        tab_scroll_handle,
        posts,
        _selected_thread_listener,
        _thread_updated_listener,
      };
      this.init(cx).expect("failed loading post view");
      this
    })
  }

  fn init(&mut self, cx: &mut Context<Self>) -> Result<(), Error> {
    let threads = self.read_board_context(cx, |bcx, _| {
      kanichan::Thread::<ThreadAttrs>::query(
        bcx,
        Some(&QueryExpr::attrs(
          AttrsExpr::key("posts_tab_position")?.is_not_null(),
        )),
        Some(&[QueryOrder::attrs(AttrsExpr::key("posts_tab_position")?)]),
      )
    })?;
    // TODO: check position is incremental and starts from 0.
    // TODO: check index is within range
    self.threads = SmallVec::from_vec(threads);
    self.index = self.threads.len().checked_sub(1).map(|last| {
      self
        .read_state(cx, |state, _| state.posts_tab_position)
        .min(last)
    });
    self.save_index(cx);
    self.open_selected(cx);
    cx.notify();
    Ok(())
  }

  fn save_index(&self, cx: &mut Context<Self>) {
    let position = self.index.unwrap_or(0);
    self.tab_scroll_handle.scroll_to_item(position);
    self.update_state(cx, |state| state.posts_tab_position = position);
  }

  fn open_selected(&self, cx: &mut Context<Self>) {
    let thread_id = self.selected_thread_id(cx);
    self.posts.update(cx, move |posts, cx| {
      posts.open(thread_id.as_ref(), cx);
    });
  }

  fn select(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
    self.index = index;
    self.save_index(cx);
    self.open_selected(cx);
    cx.notify();
  }

  fn selected_thread(&self, _cx: &Context<Self>) -> Option<&Thread> {
    self.index.and_then(|index| self.threads.get(index))
  }

  fn selected_thread_id(&self, _cx: &Context<Self>) -> Option<ThreadId> {
    self
      .index
      .and_then(|index| self.threads.get(index))
      .map(ThreadId::from)
  }

  fn reload_thread(&mut self, thread_id: &ThreadId, cx: &mut Context<Self>) -> Result<(), Error> {
    let session = &self.session;
    for thread in &mut self.threads {
      if &ThreadId::from(&*thread) != thread_id {
        continue;
      }
      let updated = session.read_with(cx, |session, cx| session.get_thread(thread_id, cx));
      if let Ok(Ok(Some(updated))) = updated {
        *thread = updated;
        cx.notify();
      }
    }
    Ok(())
  }

  fn set_posts_tab_position(
    &mut self,
    thread: &Thread,
    value: Option<u64>,
    cx: &mut Context<Self>,
  ) -> Option<Thread> {
    let attrs = &mut self
      .get_thread(&ThreadId::from(thread), cx)
      .ok()
      .flatten()
      .expect("failed getting thread")
      .attrs()
      .cloned()
      .unwrap_or_default();
    attrs.posts_tab_position = value;
    self
      .read_board_context(cx, |bcx, _| {
        Thread::set_attrs(
          bcx,
          thread.board_set_id(),
          thread.board_id(),
          thread.id(),
          Some(*attrs),
        )
      })
      .ok()
      .flatten()
  }

  fn open(&mut self, thread_id: &ThreadId, cx: &mut Context<Self>) -> Result<Option<usize>, Error> {
    println!("PostsTabs::open_tab {:?}", thread_id);
    let mut position = self
      .threads
      .iter()
      .position(|thread| &ThreadId::from(thread) == thread_id);
    if position.is_none() {
      let thread = self.get_thread(thread_id, cx)?;
      let Some(thread) = thread else {
        return Ok(None);
      };
      position = Some(self.threads.len());
      if let Some(thread) = self.set_posts_tab_position(
        &thread,
        position.map(u64::try_from).transpose().ok().flatten(),
        cx,
      ) {
        self.threads.push(thread);
        self.index = position;
        self.save_index(cx);
      }
    } else {
      self.index = position;
      self.save_index(cx);
    }
    self.posts.update(cx, move |posts, cx| {
      posts.open(Some(thread_id), cx);
    });
    cx.notify();
    Ok(position)
  }

  fn close(
    &mut self,
    thread_id: &ThreadId,
    cx: &mut Context<Self>,
  ) -> Result<Option<usize>, Error> {
    println!("PostsTabs::close_tab {:?}", thread_id);
    let position = self
      .threads
      .iter()
      .position(|thread| &ThreadId::from(thread) == thread_id);
    if let Some(pos) = position {
      let Some(thread) = self.get_thread(thread_id, cx)? else {
        self.posts.update(cx, move |posts, cx| {
          posts.open(None, cx);
        });
        return Ok(None);
      };
      if self.set_posts_tab_position(&thread, None, cx).is_some() {
        self.threads.remove(pos);
        // move index to the left
        let index = if self.threads.is_empty() {
          None
        } else {
          position.map(|x| x.saturating_sub(1))
        };
        self.select(index, cx);
      }
      Ok(position)
    } else {
      self.posts.update(cx, move |posts, cx| {
        posts.open(None, cx);
      });
      Ok(None)
    }
  }

  fn render_tabs(
    &mut self,
    _window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoIterator<Item = impl Into<Tab>> {
    self.threads.iter().enumerate().map(|(index, thread)| {
      Tab::new()
        .label(thread.title().map_or(EMPTY, SharedString::from))
        .on_click(cx.listener(move |this, _, _, cx| {
          if let Some(thread_id) = this.threads.get(index).map(ThreadId::from)
            && let Err(err) = this.open(&thread_id, cx)
          {
            eprintln!("failed opening posts tab: {err}");
          }
        }))
        .suffix(
          Button::new((Self::CLOSE_TAB_ICON_ID, index))
            .icon(IconName::Close)
            .ghost()
            .xsmall()
            .on_click(cx.listener({
              let thread_id = ThreadId::from(thread);
              move |this, _, _, cx| {
                cx.stop_propagation();
                if let Err(err) = this.close(&thread_id, cx) {
                  eprintln!("failed closing posts tab: {err}");
                }
              }
            })),
        )
    })
  }

  fn thread_url(session: &WeakEntity<Session>, thread: &Thread, cx: &App) -> Option<String> {
    let thread_id = ThreadId::from(thread);
    let board = session
      .read_with(cx, |session, cx| {
        session.get_board(&BoardId::from(&thread_id), cx)
      })
      .ok()?
      .ok()
      .flatten()?;
    board.thread_url(board.board_type(), thread).ok()
  }

  fn render_tab_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> TabBar {
    let session = self.session.clone();
    let threads = self.threads.clone();
    let view = cx.entity().downgrade();
    TabBar::new(Self::TAB_BAR_ID)
      .track_scroll(&self.tab_scroll_handle)
      .when_some(self.index, |this, position| this.selected_index(position))
      .menu(true)
      .w_full()
      .h_10()
      // .max_width(px(256.))
      .folder()
      .children(self.render_tabs(window, cx))
      .on_click(cx.listener(|this, index, _, cx| {
        this.select(Some(*index), cx);
      }))
      .context_menu(move |ix, menu, _, cx| {
        let Some(cached) = threads.get(ix) else {
          return menu;
        };
        let thread_id = ThreadId::from(cached);
        // The menu is built when it opens, so read the thread again for its schedule state.
        let thread = session
          .read_with(cx, |session, cx| session.get_thread(&thread_id, cx))
          .ok()
          .and_then(Result::ok)
          .flatten()
          .unwrap_or_else(|| cached.clone());
        let thread_url = Self::thread_url(&session, &thread, cx);
        let thread_title = thread.title().map(str::to_string).unwrap_or(EMPTY_STRING);
        let scheduled = thread_scheduled(&thread);
        let archived = thread.is_archived();
        let (open_label, copy_label, copy_title_label, schedule_label, refresh_label, close_label) =
          label!(
            session,
            cx,
            "posts-open_link",
            "posts-copy_link",
            "posts-copy_title",
            "posts-schedule",
            "refresh",
            "close",
          )
          .unwrap_or((EMPTY, EMPTY, EMPTY, EMPTY, EMPTY, EMPTY));
        let copy_thread_link_item = {
          let item = PopupMenuItem::new(copy_label)
            .icon(IconName::Copy)
            .disabled(thread_url.is_none());
          match thread_url.clone() {
            Some(url) => item.on_click(move |_, _, app| {
              app.write_to_clipboard(ClipboardItem::new_string(url.clone()));
            }),
            None => item,
          }
        };
        let copy_thread_title_item = {
          PopupMenuItem::new(copy_title_label)
            .icon(IconName::Copy)
            .on_click(move |_, _, app| {
              app.write_to_clipboard(ClipboardItem::new_string(thread_title.clone()));
            })
        };
        let open_thread_link_item = {
          let item = PopupMenuItem::new(open_label)
            .icon(IconName::ExternalLink)
            .disabled(thread_url.is_none());
          match thread_url {
            Some(url) => item.on_click(move |_, _, app| app.open_url(&url)),
            None => item,
          }
        };
        let schedule_thread_item = {
          let session = session.clone();
          let thread_id = thread_id.clone();
          PopupMenuItem::new(schedule_label)
            .icon(if scheduled {
              IconName::Timer
            } else {
              IconName::TimerOff
            })
            .checked(scheduled)
            .disabled(archived)
            .on_click(move |_, _, app| {
              let scheduled = session
                .read_with(app, |session, cx| session.get_thread(&thread_id, cx))
                .ok()
                .and_then(Result::ok)
                .flatten()
                .is_some_and(|thread| thread_scheduled(&thread));
              if let Ok(Err(err)) = session.update(app, |session, cx| {
                session.set_thread_scheduled(thread_id.clone(), !scheduled, cx)
              }) {
                eprintln!("PostsTabs: failed scheduling thread: {err:#}");
              }
            })
        };
        let close_tab_item = {
          let view = view.clone();
          let thread_id = thread_id.clone();
          PopupMenuItem::new(close_label)
            .icon(IconName::Close)
            .on_click(move |_, _, app| {
              if let Ok(Err(err)) = view.update(app, |this, cx| this.close(&thread_id, cx)) {
                eprintln!("failed closing posts tab: {err}");
              }
            })
        };
        let refresh_thread_item = {
          let session = session.clone();
          PopupMenuItem::new(refresh_label)
            .icon(IconName::RefreshCw)
            .on_click(move |_, _, app| {
              let _ = session.update(app, |session, cx| {
                session.update_posts(&thread_id, cx).detach();
              });
            })
        };
        menu
          .item(copy_thread_title_item)
          .item(copy_thread_link_item)
          .item(open_thread_link_item)
          .separator()
          .item(schedule_thread_item)
          .item(refresh_thread_item)
          .separator()
          .item(close_tab_item)
      })
  }
}

impl HasWeakSession for PostsTabs {
  #[inline(always)]
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

impl Render for PostsTabs {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    v_flex()
      .id((Self::ID, cx.entity_id()))
      .size_full()
      .min_h_0()
      .child(self.render_tab_bar(window, cx))
      .child(self.posts.clone())
  }
}
