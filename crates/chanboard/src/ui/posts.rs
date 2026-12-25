use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
  AnyElement, App, AppContext, ClipboardItem, Context, Entity, HighlightStyle, InteractiveElement,
  IntoElement, ListAlignment, ListOffset, ListState, ObjectFit, ParentElement, Render,
  SharedString, StatefulInteractiveElement, Styled, StyledImage, StyledText, Subscription, Task,
  UnderlineStyle, WeakEntity, Window, div, img, list, px,
};
use kanichan::{BoardType, PostField, QueryExpr, QueryOrder, ThreadId};
use smallvec::SmallVec;
use url::Url;

use crate::app::{EMPTY, EMPTY_STRING};
use crate::config::ThumbnailSize;
use crate::error::Error;
use crate::events::{ConfigEvent, PostEvent, StateEvent, ThreadEvent};
use crate::html::{
  LinkDetection, PostBodyLinks, post_link_urls, render_html_text, render_post_body,
};
use crate::images::{cached_picture, is_picture_url};
use crate::session::{HasWeakSession, Session};
use crate::types::{Board, BoardAttrs, BoardSet, Post, PostAttrs, Thread, thread_scheduled};
use crate::ui::header::Header;
use crate::ui::picture::Picture;
use crate::ui::thumbnails::Thumbnails;

pub(crate) struct Posts {
  session: WeakEntity<Session>,
  thread: Option<Thread>,
  /// Decides how stored post bodies are rendered.
  board_type: Option<BoardType>,
  /// Relative links in post bodies resolve against it.
  board_url: Option<Url>,
  /// Page of the loaded thread.
  thread_url: Option<String>,
  link_detection: LinkDetection,
  thumbnail_size: ThumbnailSize,
  posts: SmallVec<[Post; 500]>,
  /// Post id of the post an anchor last jumped to.
  selected_post: Option<i64>,
  post_list_state: ListState,
  /// Cached file of each picture URL. `None` once its download has failed.
  /// Cached file and resolved URL of each picture link. `None` once its download has failed.
  pictures: HashMap<String, Option<(PathBuf, String)>>,
  picture_tasks: Vec<Task<()>>,
  /// Thumbnails of the shown thread.
  thumbnails: Entity<Thumbnails>,
  update_task: Option<Task<()>>,
  _selected_thread_listener: Subscription,
  _config_listener: Subscription,
  _thread_event_listener: Subscription,
  _post_event_listener: Subscription,
}

impl Posts {
  const ID: &'static str = "posts";
  const CONTENT_ID: &'static str = "posts-content";
  const REFRESH_ICON_ID: &'static str = "posts-refresh_icon";
  const COPY_LINK_ID: &'static str = "posts-copy_link";
  const OPEN_LINK_ID: &'static str = "posts-open_link";
  const POST_COPY_LINK_ID: &'static str = "posts-post_copy_link";
  const POST_OPEN_LINK_ID: &'static str = "posts-post_open_link";
  const POST_BODY_ID: &'static str = "posts-post_body";
  const POST_PICTURE_ID: &'static str = "posts-post_picture";
  const OVERDRAW: f32 = 1024.;
  const POST_HEADER_SEPARATOR: &'static str = "  ";
  const SCHEDULE_ICON_ID: &'static str = "posts-schedule_icon";

  pub(crate) fn new(session: Entity<Session>, app: &mut App) -> Entity<Self> {
    app.new(|cx| {
      let _selected_thread_listener =
        cx.subscribe(&session, |this: &mut Self, _, evt: &StateEvent, cx| {
          if let StateEvent::SelectedThread(thread_id) = evt
            && *thread_id != this.thread.as_ref().map(ThreadId::from)
          {
            this.load(cx).expect("error loading thread")
          }
        });
      let _config_listener = cx.subscribe(
        &session,
        |this: &mut Self, session, ConfigEvent::Updated, cx| {
          let config = session.read(cx).config();
          let link_detection = config.resolve_link_detection();
          let thumbnail_size = config.resolve_thumbnail_size();
          if thumbnail_size != this.thumbnail_size {
            this.thumbnail_size = thumbnail_size;
            this.thumbnails.update(cx, |thumbnails, _| {
              thumbnails.set_size(thumbnail_size.pixels())
            });
            cx.notify();
          }
          if link_detection != this.link_detection {
            this.link_detection = link_detection;
            this.load_pictures(cx);
            cx.notify();
          }
        },
      );
      let _thread_event_listener = cx.subscribe(&session, |this, _, evt: &ThreadEvent, cx| {
        let ThreadEvent::Updated(thread_id) = evt;
        if this.thread.as_ref().map(ThreadId::from).as_ref() == Some(thread_id)
          && let Err(err) = this.reload_thread(cx)
        {
          eprintln!("Posts: failed reloading thread: {err:#}");
        }
      });
      let _post_event_listener = cx.subscribe(&session, |this, _, evt: &PostEvent, cx| {
        let PostEvent::Updated(thread_id) = evt;
        if this.thread.as_ref().map(ThreadId::from).as_ref() == Some(thread_id) {
          this.load(cx).expect("error loading thread");
        }
      });
      let (link_detection, thumbnail_size) = {
        let config = session.read(cx).config();
        (
          config.resolve_link_detection(),
          config.resolve_thumbnail_size(),
        )
      };
      let post_list_state = ListState::new(0, ListAlignment::Top, px(Self::OVERDRAW)).measure_all();
      post_list_state.set_scroll_handler({
        let session = session.downgrade();
        move |event, _, app| {
          app.defer({
            let position = event.visible_range.start;
            let session = session.clone();
            move |app| {
              let _ = session.update(app, |session, cx| {
                session.update_state(cx, |state| state.posts_item_position = position);
              });
            }
          });
        }
      });
      let thumbnails = Thumbnails::new(thumbnail_size.pixels(), cx);
      let mut view = Self {
        session: session.downgrade(),
        posts: SmallVec::new(),
        selected_post: None,
        thread: None,
        board_type: None,
        board_url: None,
        thread_url: None,
        link_detection,
        thumbnail_size,
        post_list_state,
        pictures: HashMap::new(),
        picture_tasks: Vec::new(),
        thumbnails,
        update_task: None,
        _selected_thread_listener,
        _config_listener,
        _thread_event_listener,
        _post_event_listener,
      };
      view.load(cx).expect("error loading thread");
      view
    })
  }

  pub(crate) fn load(&mut self, cx: &mut Context<Self>) -> Result<(), Error> {
    let selected_thread_id = self.selected_thread_id(cx);
    println!("Posts::load {:?}", selected_thread_id);
    let loaded = match selected_thread_id {
      Some(thread_id) => self.read_session(cx, |session, cx| {
        let bcx = session.boards.read(cx);
        let thread = Thread::get(
          bcx,
          thread_id.board_set_id(),
          thread_id.board_id(),
          thread_id.id(),
        )?;
        thread
          .map(|thread| {
            let board_type =
              BoardSet::get(bcx, thread_id.board_set_id())?.map(|board_set| board_set.board_type());
            let board = Board::get(bcx, thread_id.board_set_id(), thread_id.board_id())?;
            let thread_url = board
              .as_ref()
              .zip(board_type)
              .and_then(|(board, board_type)| board.thread_url(board_type, &thread).ok());
            let board_url = board
              .zip(board_type)
              .and_then(|(board, board_type)| board.url(board_type).ok())
              .and_then(|url| Url::parse(&url).ok());
            Ok::<_, Error>((
              thread,
              board_type,
              board_url,
              thread_url,
              Post::query(
                bcx,
                Some(
                  &QueryExpr::field(PostField::BoardId)
                    .eq(thread_id.board_id())
                    .and(QueryExpr::field(PostField::ThreadId).eq(thread_id.id())),
                ),
                Some(&[QueryOrder::asc(PostField::Position)]),
              )?,
            ))
          })
          .transpose()
      })?,
      None => None,
    };
    let Some((thread, board_type, board_url, thread_url, posts)) = loaded else {
      self.thread = None;
      self.board_type = None;
      self.board_url = None;
      self.thread_url = None;
      self.posts.clear();
      self.selected_post = None;
      self.picture_tasks.clear();
      self.clear_thumbnails(cx);
      self.post_list_state.reset(0);
      cx.notify();
      return Ok(());
    };
    let same_thread = self.thread.as_ref().map(ThreadId::from) == Some(ThreadId::from(&thread));
    // A new load has no thread yet. Both keep the saved place in the list.
    let restore_position = same_thread || self.thread.is_none();
    if !same_thread {
      self.selected_post = None;
      self.clear_thumbnails(cx);
    }
    self.thread = Some(thread);
    self.board_type = board_type;
    self.board_url = board_url;
    self.thread_url = thread_url;
    self.posts = posts.into();
    self.post_list_state.reset(self.posts.len());
    let item_position = if restore_position {
      self.read_state(cx, |state, _| state.posts_item_position)
    } else {
      self.update_state(cx, |state| state.posts_item_position = 0);
      0
    };
    if item_position > 0 {
      self.post_list_state.scroll_to(ListOffset {
        item_ix: item_position,
        offset_in_item: px(0.),
      });
    }
    self.load_pictures(cx);
    // A job already refreshes the posts on its own schedule.
    let scheduled = self.thread.as_ref().is_some_and(thread_scheduled);
    if self.posts.is_empty() && !scheduled {
      self.start_update(cx);
    }
    cx.notify();
    Ok(())
  }

  /// Reads the shown thread again and leaves its posts and the list position alone.
  fn reload_thread(&mut self, cx: &mut Context<Self>) -> Result<(), Error> {
    let Some(thread_id) = self.thread.as_ref().map(ThreadId::from) else {
      return Ok(());
    };
    let thread = self.read_board_context(cx, |bcx, _| {
      Thread::get(
        &bcx,
        thread_id.board_set_id(),
        thread_id.board_id(),
        thread_id.id(),
      )
    })?;
    if thread.is_some() {
      self.thread = thread;
      cx.notify();
    }
    Ok(())
  }

  fn clear_thumbnails(&self, cx: &mut Context<Self>) {
    self
      .thumbnails
      .update(cx, |thumbnails, cx| thumbnails.clear(None, cx));
  }

  /// Picture URLs linked from `post`, in order.
  fn picture_urls(
    &self,
    post: &Post,
    links: &PostBodyLinks,
  ) -> Option<impl Iterator<Item = String>> {
    let Some((body, board_type)) = post.body().zip(self.board_type) else {
      return None;
    };
    post_link_urls(board_type, body, links, is_picture_url)
  }

  /// Starts downloading every picture the posts link to that is not cached in memory yet.
  fn load_pictures(&mut self, cx: &mut Context<Self>) {
    self.picture_tasks.clear();
    let Some(board_type) = self.board_type else {
      return;
    };
    let Ok((data_dir, user_agent)) = self.session.read_with(cx, |session, _| {
      (
        session.data_dir.clone(),
        session.config().resolve_image_user_agent(),
      )
    }) else {
      return;
    };
    let links = PostBodyLinks {
      base_url: self.board_url.clone(),
      detection: self.link_detection,
      style: HighlightStyle::default(),
      open_label: EMPTY,
      copy_label: EMPTY,
    };
    let mut urls = SmallVec::<[String; 1]>::new();
    for post in &self.posts {
      let Some(body) = post.body() else {
        continue;
      };
      let Some(links) = post_link_urls(board_type, body, &links, |_| true) else {
        continue;
      };
      for url in links {
        if is_picture_url(&url) && !self.pictures.contains_key(&url) && !urls.contains(&url) {
          urls.push(url);
        }
      }
    }
    let client = cx.http_client();
    for url in urls {
      let data_dir = data_dir.clone();
      let client = client.clone();
      let user_agent = user_agent.clone();
      let task = cx.spawn({
        let url = url.clone();
        async move |this, cx| {
          let fetched = {
            let url = url.clone();
            cx.background_spawn(async move {
              cached_picture(&data_dir, &url, client, &user_agent).await
            })
            .await
          };
          let _ = this.update(cx, |view, cx| {
            if let Err(err) = &fetched {
              eprintln!("Posts::load_pictures {url}: {err:#}");
            }
            view.pictures.insert(url, fetched.ok());
            cx.notify();
          });
        }
      });
      self.picture_tasks.push(task);
    }
  }

  /// Selects the post at `position` and scrolls it into view.
  pub(crate) fn select_post_at(&mut self, position: u64, cx: &mut Context<Self>) {
    let Ok(ix) = self.posts.binary_search_by_key(&position, Post::position) else {
      return;
    };
    self.selected_post = Some(self.posts[ix].id());
    self.post_list_state.scroll_to_reveal_item(ix);
    cx.notify();
  }

  pub(crate) fn start_update(&mut self, cx: &mut Context<Self>) {
    self.cancel_update(cx);
    let Some(thread) = self.thread.clone() else {
      return;
    };
    let task = cx.spawn(async move |this, cx| {
      println!("Posts::update: {:?}", thread);
      let Ok(bcx) = this.read_with(cx, |view, _| {
        view.read_board_context(cx, |bcx, _| bcx.clone())
      }) else {
        return;
      };
      // Nothing to reload when the thread has not changed.
      let Ok(Some(_posts)) = thread
        .update_posts::<BoardAttrs, PostAttrs, _, _>(&bcx)
        .await
      else {
        return;
      };
      let thread_id = ThreadId::from(thread);
      let _ = this.update(cx, |view, cx| {
        // The listeners of these events reload this view.
        view.update_session(cx, |session, cx| {
          session.updated_thread(thread_id.clone(), cx);
          session.updated_posts(thread_id, cx);
        });
      });
    });
    self.update_task = Some(task);
  }

  pub(crate) fn cancel_update(&mut self, cx: &mut Context<Self>) {
    if self.update_task.is_some() {
      self.update_task = None;
      cx.notify();
    }
  }

  pub(crate) fn render_header(
    &self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let title = match &self.thread {
      Some(thread) => thread
        .title()
        .map(render_html_text)
        .map(SharedString::new)
        .unwrap_or(EMPTY),
      None => label!(self.session, cx, "posts-title").unwrap_or(EMPTY),
    };
    let (open_label, copy_label, refresh_label, schedule_label) = label!(
      self.session,
      cx,
      "posts-open_link",
      "posts-copy_link",
      "refresh",
      "posts-schedule"
    )
    .unwrap_or((EMPTY, EMPTY, EMPTY, EMPTY));
    let thread_url = self.thread_url.clone();
    let thread_id = self.thread.as_ref().map(ThreadId::from);
    let scheduled = self.thread.as_ref().is_some_and(thread_scheduled);
    // An archived thread has no more posts to fetch.
    let archived = self.thread.as_ref().is_some_and(Thread::is_archived);
    Header::new(title)
      .right(
        Button::new(Self::COPY_LINK_ID)
          .ghost()
          .small()
          .icon(IconName::Copy)
          .tooltip(copy_label)
          .disabled(thread_url.is_none())
          .when_some(thread_url.clone(), |this, url| {
            this.on_click(move |_, _, app| {
              app.write_to_clipboard(ClipboardItem::new_string(url.clone()));
            })
          }),
      )
      .right(
        Button::new(Self::OPEN_LINK_ID)
          .ghost()
          .small()
          .icon(IconName::ExternalLink)
          .tooltip(open_label)
          .disabled(thread_url.is_none())
          .when_some(thread_url, |this, url| {
            this.on_click(move |_, _, app| app.open_url(&url))
          }),
      )
      .right(
        Button::new(Self::SCHEDULE_ICON_ID)
          .ghost()
          .small()
          .icon(if scheduled {
            Icon::new(IconName::Timer)
          } else {
            Icon::new(IconName::TimerOff).text_color(cx.theme().muted_foreground)
          })
          .tooltip(schedule_label)
          .disabled(thread_id.is_none() || archived)
          .when_some(thread_id, |this, thread_id| {
            this.on_click(window.listener_for(&cx.entity(), move |this, _, _, cx| {
              if let Ok(Err(err)) = this.session.update(cx, |session, cx| {
                session.set_thread_scheduled(thread_id.clone(), !scheduled, cx)
              }) {
                eprintln!("Posts: failed scheduling thread: {err:#}");
              }
            }))
          }),
      )
      .right(
        Button::new(Self::REFRESH_ICON_ID)
          .ghost()
          .small()
          .icon(IconName::RefreshCw)
          .tooltip(refresh_label)
          .disabled(self.thread.is_none())
          .on_click(
            window.listener_for(&cx.entity(), |this, _evt, _window, cx| {
              this.start_update(cx);
              cx.stop_propagation();
            }),
          ),
      )
  }

  pub(crate) fn render_posts(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let view = cx.entity();
    let link_color = cx.theme().link;
    let (open_label, copy_label) =
      label!(self.session, cx, "posts-open_link", "posts-copy_link").unwrap_or((EMPTY, EMPTY));
    let links = Rc::new(PostBodyLinks {
      base_url: self.board_url.clone(),
      detection: self.link_detection,
      style: HighlightStyle {
        color: Some(link_color),
        underline: Some(UnderlineStyle {
          thickness: px(1.),
          color: Some(link_color),
          wavy: false,
        }),
        ..HighlightStyle::default()
      },
      open_label,
      copy_label,
    });
    let post_font = self.read_config(cx, |config, _| config.post_font.clone());
    div()
      .id(Self::CONTENT_ID)
      .when_some(post_font.clone(), |this, post_font| {
        // TODO: PopupMenu also inherits this font. It should be resetted there for UI cohesion.
        this.font_family(post_font)
      })
      .relative()
      .w_full()
      .flex_1()
      .min_h_0()
      .child(
        list(self.post_list_state.clone(), {
          move |ix, _window, app| {
            let weak = view.downgrade();
            view
              .read(app)
              .render_post(ix, &links, weak, app)
              .unwrap_or_else(|| div().into_any_element())
          }
        })
        .size_full(),
      )
      .horizontal_scrollbar(&self.post_list_state)
      .vertical_scrollbar(&self.post_list_state)
  }

  /// StyledText makes the text share a text baseline
  fn render_post_header(&self, post: &Post, app: &App) -> StyledText {
    let created_at = match post.created_at() {
      Some(at) => self.datetime_medium_string(at, app),
      None => EMPTY_STRING,
    };
    let position = format!(">{}", post.position());
    let user_name = post.user_name().map_or(EMPTY_STRING, str::to_string);
    let parts = [
      (position, HighlightStyle::default()),
      (user_name, HighlightStyle::default()),
      (created_at, HighlightStyle::default()),
    ];
    let mut text = String::new();
    let mut highlights = SmallVec::<[(Range<usize>, HighlightStyle); 3]>::with_capacity(3);
    for (part, style) in parts.into_iter().filter(|(part, _)| !part.is_empty()) {
      if !text.is_empty() {
        text.push_str(Self::POST_HEADER_SEPARATOR);
      }
      let start = text.len();
      text.push_str(&part);
      highlights.push((start..text.len(), style));
    }
    StyledText::new(text).with_highlights(highlights)
  }

  /// Link to `post` on the thread's page.
  fn post_url(&self, post: &Post) -> Option<String> {
    self
      .thread_url
      .as_ref()
      .map(|thread_url| format!("{thread_url}{}", post.position()))
  }

  fn post_link_button(
    id: (&'static str, u64),
    icon: IconName,
    tooltip: SharedString,
    on_click: impl Fn(&mut App) + 'static,
  ) -> Button {
    Button::new(id)
      .ghost()
      .xsmall()
      .icon(icon)
      .tooltip(tooltip)
      .on_click(move |_, _, app| on_click(app))
  }

  fn render_post(
    &self,
    ix: usize,
    links: &PostBodyLinks,
    view: WeakEntity<Self>,
    app: &App,
  ) -> Option<AnyElement> {
    let post = self.posts.get(ix)?;
    let body = post.body().zip(self.board_type).map(|(body, board_type)| {
      render_post_body(
        (Self::POST_BODY_ID, post.position()),
        board_type,
        body,
        links,
        move |position, _window, app| {
          let _ = view.update(app, |view, cx| view.select_post_at(position, cx));
        },
      )
    });
    let pictures = self.picture_urls(post, links).map(|iter| {
      iter
        .enumerate()
        .filter_map(|(picture_ix, url)| self.render_picture(post, picture_ix, url, links))
    });
    let item = ListItem::new(ix)
      .selected(self.selected_post == Some(post.id()))
      .w_full()
      .border_b_1()
      .border_color(app.theme().border)
      .child(
        v_flex()
          .w_full()
          .gap_1()
          .child(
            h_flex()
              .w_full()
              .gap_1()
              .child(
                div()
                  .flex_1()
                  .min_w_0()
                  .text_sm()
                  .text_color(app.theme().muted_foreground)
                  .child(self.render_post_header(post, app)),
              )
              .when_some(self.post_url(post), |this, url| {
                this
                  .child(Self::post_link_button(
                    (Self::POST_COPY_LINK_ID, post.position()),
                    IconName::Copy,
                    links.copy_label.clone(),
                    {
                      let url = url.clone();
                      move |app| {
                        app.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                      }
                    },
                  ))
                  .child(Self::post_link_button(
                    (Self::POST_OPEN_LINK_ID, post.position()),
                    IconName::ExternalLink,
                    links.open_label.clone(),
                    move |app| app.open_url(&url),
                  ))
              }),
          )
          .when_some(body, |this, body| this.child(body))
          .when_some(pictures, |this, elems| {
            this.child(h_flex().gap_2().children(elems))
          }),
      );
    Some(item.into_any_element())
  }

  /// A downloaded picture, 400 by 300. Left click opens it in its own window.
  fn render_picture(
    &self,
    post: &Post,
    picture_ix: usize,
    url: String,
    links: &PostBodyLinks,
  ) -> Option<AnyElement> {
    // The thumbnail and its menu use the resolved image URL; the body keeps the link as posted.
    let (path, picture_url) = self.pictures.get(&url)?.clone()?;
    let open_label = links.open_label.clone();
    let copy_label = links.copy_label.clone();
    let menu_url = picture_url.clone();
    let click_url = picture_url;
    let click_path = path.clone();
    Some(
      div()
        .id((
          Self::POST_PICTURE_ID,
          post.position() * 1000 + picture_ix as u64,
        ))
        .max_w(px(self.thumbnail_size.pixels()))
        .min_h(px(self.thumbnail_size.pixels()))
        .max_h(px(self.thumbnail_size.pixels()))
        .cursor_pointer()
        .on_click(move |_, _, app| {
          Picture::open(click_url.clone(), click_path.clone(), app);
        })
        .child(
          img(path)
            .image_cache(&self.thumbnails)
            .size_full()
            .object_fit(ObjectFit::Contain)
            .rounded_md(),
        )
        .context_menu(move |menu, _, _| {
          let copied = menu_url.clone();
          menu.link(open_label.clone(), menu_url.clone()).item(
            PopupMenuItem::new(copy_label.clone()).on_click(move |_, _, app| {
              app.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            }),
          )
        })
        .into_any_element(),
    )
  }
}

impl HasWeakSession for Posts {
  #[inline(always)]
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

impl Render for Posts {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    v_flex()
      .id(Self::ID)
      .size_full()
      .min_h_0()
      .child(self.render_header(window, cx))
      .child(self.render_posts(cx))
  }
}
