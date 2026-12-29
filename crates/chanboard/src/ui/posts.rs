use std::collections::HashMap;
use std::ops::{Deref, Range};
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::list::{List, ListDelegate, ListItem, ListState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IndexPath, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
  AnyElement, App, AppContext, ClickEvent, ClipboardItem, Context, Entity, HighlightStyle,
  InteractiveElement, InteractiveText, IntoElement, MouseButton, ObjectFit, ParentElement, Render,
  ScrollStrategy, SharedString, StatefulInteractiveElement, Styled, StyledImage, StyledText,
  Subscription, Task, UnderlineStyle, WeakEntity, Window, div, img, px,
};
use kanichan::{BoardId, BoardType, PostField, QueryExpr, QueryOrder, ThreadId};
use smallvec::SmallVec;
use url::Url;

use crate::app::{EMPTY, EMPTY_STRING};
use crate::config::{LinkDetection, ThumbnailSize};
use crate::events::{ConfigEvent, PostEvent, ThreadEvent};
use crate::html::{
  AnchorHrefs, BodySink, absolute_url, mark_web_links, render_html_text, tokenize,
};
use crate::images::{get_cached_image, is_image_url};
use crate::session::{HasWeakSession, Session};
use crate::types::{Board, BoardAttrs, Post, PostAttrs, Thread, thread_scheduled};
use crate::ui::header::Header;
use crate::ui::image_viewer::ImageViewer;
use crate::ui::thumbnails::Thumbnails;

pub(crate) struct Posts {
  session: WeakEntity<Session>,
  // List
  post_list_state: Entity<ListState<PostListDelegate>>,
  // Listeners
  _config_updated_listener: Subscription,
  _thread_updated_listener: Subscription,
  _thread_posts_updated_listener: Subscription,
}

impl Posts {
  const ID: &'static str = "posts";
  const CONTENT_ID: &'static str = "posts-content";
  const REFRESH_ICON_ID: &'static str = "posts-refresh_icon";
  const COPY_LINK_ID: &'static str = "posts-copy_link";
  const OPEN_LINK_ID: &'static str = "posts-open_link";
  const SCHEDULE_ICON_ID: &'static str = "posts-schedule_icon";

  pub(crate) fn new(
    session: &Entity<Session>,
    thread_id: Option<&ThreadId>,
    window: &mut Window,
    cx: &mut App,
  ) -> Entity<Self> {
    cx.new(|cx| {
      // List

      // TODO: scroll handler?
      let post_list_state = cx.new(|cx| {
        let delegate = PostListDelegate::new(session.clone(), thread_id, cx);
        ListState::new(delegate, window, cx)
      });
      post_list_state.update(cx, |state, cx| {
        let delegate = state.delegate_mut();
        delegate.load(thread_id, cx);
      });

      // Listeners

      let _config_updated_listener =
        cx.subscribe(session, |this: &mut Self, _, ConfigEvent::Updated, cx| {
          this.post_list_state.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            let (link_detection, thumbnail_size) = delegate.read_config(cx, |config, _| {
              (
                config.resolve_link_detection(),
                config.resolve_thumbnail_size(),
              )
            });
            let (open_link_label, copy_link_label) =
              label!(&this.session, cx, "posts-open_link", "posts-copy_link");
            if link_detection != delegate.link_detection
              || thumbnail_size != delegate.thumbnail_size
              || open_link_label != delegate.open_link_label
              || copy_link_label != delegate.copy_link_label
            {
              // Only update rendering if relevant config changed
              delegate.link_detection = link_detection;
              delegate.thumbnail_size = thumbnail_size;
              if let Some(data) = &delegate.data {
                data.thumbnails.update(cx, |thumbnails, _| {
                  thumbnails.set_size(thumbnail_size.pixels())
                });
              }
              delegate.load_images(cx);
              cx.notify();
            }
          });
        });
      let _thread_updated_listener =
        cx.subscribe(session, |this, _, ThreadEvent::Updated(thread_id), cx| {
          if !this.is_post_list_same_thread(thread_id, cx) {
            return;
          }
          this.post_list_state.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            delegate.load(Some(thread_id), cx);
          });
          cx.notify();
        });
      let _thread_posts_updated_listener = cx.subscribe(
        session,
        |this, _, PostEvent::Updated(thread_id): &PostEvent, cx| {
          if !this.is_post_list_same_thread(thread_id, cx) {
            return;
          }
          this.post_list_state.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            delegate.load(Some(thread_id), cx);
          });
        },
      );

      Self {
        session: session.downgrade(),
        post_list_state,
        _config_updated_listener,
        _thread_updated_listener,
        _thread_posts_updated_listener,
      }
    })
  }

  pub(crate) fn open(&mut self, thread_id: Option<&ThreadId>, cx: &mut Context<Self>) {
    self.post_list_state.update(cx, |state, cx| {
      state.delegate_mut().load(thread_id, cx);
      cx.notify();
    });
  }

  /// Whether the posts view is showing `thread_id`.
  fn is_post_list_same_thread(&self, thread_id: &ThreadId, cx: &App) -> bool {
    self
      .post_list_state
      .read(cx)
      .delegate()
      .data
      .as_ref()
      .is_some_and(|data| ThreadId::from(&data.thread) == *thread_id)
  }

  fn render_header(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let list_state = self.post_list_state.read(cx);
    let delegate = list_state.delegate();
    let data = delegate.data.as_ref();
    let title = match data {
      Some(data) => data
        .thread
        .title()
        .map(render_html_text)
        .map(SharedString::new)
        .unwrap_or(EMPTY),
      None => label!(self.session, cx, "posts-title"),
    };
    let (open_label, copy_label, refresh_label, schedule_label) = label!(
      self.session,
      cx,
      "posts-open_link",
      "posts-copy_link",
      "refresh",
      "posts-schedule"
    );
    let thread_url = data.map(|data| data.thread_url.to_string());
    let thread_id = data.map(|data| ThreadId::from(&data.thread));
    let scheduled = data.is_some_and(|data| thread_scheduled(&data.thread));
    // An archived thread has no more posts to fetch.
    let archived = data.is_some_and(|data| data.thread.is_archived());
    let list_state = self.post_list_state.clone();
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
          .disabled(data.is_none())
          .on_click(move |_, _, app| {
            list_state.update(app, |state, cx| {
              let thread_id = state
                .delegate()
                .data
                .as_ref()
                .map(|data| ThreadId::from(&data.thread));
              state
                .delegate_mut()
                .update_posts_now(thread_id.as_ref(), cx);
            });
            app.stop_propagation();
          }),
      )
  }

  fn render_posts(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let post_font = self.read_config(cx, |config, _| config.post_font.clone());
    let post_list_state = self.post_list_state.read(cx);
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
      .child(List::new(&self.post_list_state).size_full())
      .horizontal_scrollbar(post_list_state.scroll_handle())
      .vertical_scrollbar(post_list_state.scroll_handle())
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
      .id((Self::ID, cx.entity_id()))
      .size_full()
      .min_h_0()
      .child(self.render_header(window, cx))
      .child(self.render_posts(window, cx))
  }
}

struct PostListDelegateData {
  board: Board,
  thread: Thread,
  board_url: Url,
  thread_url: Url,
  selected_post_id: Option<i64>,
  /// Cached file and resolved URL of each image link. `None` once its download has failed.
  images: HashMap<String, Option<(PathBuf, String)>>,
  image_tasks: Vec<Task<()>>,
  thumbnails: Entity<Thumbnails>,
  posts: SmallVec<[Post; 500]>,
  post_items: SmallVec<[PostItem; 500]>,
}

struct PostListDelegate {
  session: WeakEntity<Session>,
  data: Option<PostListDelegateData>,
  link_detection: LinkDetection,
  thumbnail_size: ThumbnailSize,
  open_link_label: SharedString,
  copy_link_label: SharedString,
}

impl PostListDelegate {
  const ID: &'static str = "posts_list_item";
  const BODY_ID: &'static str = "posts-post_body";
  const POST_COPY_LINK_ID: &'static str = "posts-post_copy_link";
  const POST_OPEN_LINK_ID: &'static str = "posts-post_open_link";
  const POST_IMAGE_ID: &'static str = "posts-image";
  const POST_HEADER_SEPARATOR: &'static str = "  ";

  pub(crate) fn new(session: Entity<Session>, _thread_id: Option<&ThreadId>, cx: &mut App) -> Self {
    let (open_link_label, copy_link_label) =
      label!(&session, cx, "posts-open_link", "posts-copy_link");
    let (link_detection, thumbnail_size) = {
      let config = session.read(cx).config();
      (
        config.resolve_link_detection(),
        config.resolve_thumbnail_size(),
      )
    };
    Self {
      session: session.downgrade(),
      data: None,
      link_detection,
      thumbnail_size,
      open_link_label,
      copy_link_label,
    }
  }

  fn load(&mut self, thread_id: Option<&ThreadId>, cx: &mut Context<ListState<Self>>) {
    println!("PostListDelegate::load {:?}", thread_id);
    let Some(thread_id) = thread_id else {
      // thread not set
      self.data = None;
      cx.notify();
      return;
    };
    if self
      .data
      .as_ref()
      .is_some_and(|data| ThreadId::from(&data.thread) == *thread_id)
    {
      // The thread row can change without the posts changing, as when scheduling.
      if let Ok(Some(thread)) = self.get_thread(thread_id, cx)
        && let Some(data) = self.data.as_mut()
      {
        data.thread = thread;
      }
      self.load_posts(cx);
      cx.notify();
      return;
    }

    // Fetch data for new thread
    let Ok(Some(board)) = self.get_board(&BoardId::from(thread_id), cx) else {
      eprintln!("failed getting board");
      return;
    };
    let Ok(Some(thread)) = self.get_thread(thread_id, cx) else {
      eprintln!("failed getting thread");
      return;
    };
    let Ok(Ok(board_url)) = board.url(board.board_type()).as_deref().map(Url::parse) else {
      eprintln!("failed getting board url");
      return;
    };
    let Ok(Ok(thread_url)) = board
      .thread_url(board.board_type(), &thread)
      .as_deref()
      .map(Url::parse)
    else {
      eprintln!("failed getting thread url");
      return;
    };

    let data = PostListDelegateData {
      board,
      thread,
      board_url,
      thread_url,
      selected_post_id: None,
      images: HashMap::new(),
      image_tasks: Vec::new(),
      thumbnails: Thumbnails::new(self.thumbnail_size.pixels(), cx),
      posts: SmallVec::new(),
      post_items: SmallVec::new(),
    };
    self.data = Some(data);
    self.load_posts(cx);
    cx.notify();
  }

  fn load_posts(&mut self, cx: &mut Context<ListState<Self>>) {
    // The query reads `self`, so the thread is copied out before `data` is borrowed again.
    let Some(thread_id) = self.data.as_ref().map(|data| ThreadId::from(&data.thread)) else {
      return;
    };
    let Ok(posts) = self.read_board_context(cx, {
      let thread_id = thread_id.clone();
      move |bcx, _| {
        println!("PostListDelegate::load_posts query {:?}", thread_id);
        kanichan::Post::<PostAttrs>::query(
          bcx,
          Some(
            &QueryExpr::field(PostField::BoardId)
              .eq(thread_id.board_id())
              .and(QueryExpr::field(PostField::ThreadId).eq(thread_id.id())),
          ),
          Some(&[QueryOrder::field(PostField::Position)]),
        )
      }
    }) else {
      eprintln!("failed getting posts");
      return;
    };
    let link_detection = self.link_detection;
    let Some(data) = self.data.as_mut() else {
      return;
    };
    let mut post_items = SmallVec::<[PostItem; 500]>::with_capacity(posts.len());
    for post in posts.iter() {
      let post_item = PostItem::parse(
        &data.board,
        &data.thread,
        &data.board_url,
        post,
        &link_detection,
      );
      post_items.push(post_item);
    }

    data.posts.clear();
    data.posts.extend(posts);
    data.post_items.clear();
    data.post_items.extend(post_items);
    self.load_images(cx);
    // A job already refreshes the posts on its own schedule.
    let scheduled = self
      .data
      .as_ref()
      .is_some_and(|data| thread_scheduled(&data.thread));
    if self.data.as_ref().is_some_and(|data| data.posts.is_empty()) && !scheduled {
      self.update_posts(&thread_id, cx).detach();
    }
  }

  /// The refresh button fetches the posts even when some are already shown.
  fn update_posts_now(&self, thread_id: Option<&ThreadId>, cx: &mut Context<ListState<Self>>) {
    if let Some(thread_id) = thread_id {
      self.update_posts(thread_id, cx).detach();
    }
  }

  /// Selects the post at `position` and scrolls it into view.
  fn select_post_at(&mut self, position: u64, cx: &mut Context<ListState<Self>>) {
    let Some(ix) = self.post_index(position) else {
      return;
    };
    if let Some(data) = self.data.as_mut()
      && let Some(post_id) = data.posts.get(ix).map(Post::id)
    {
      data.selected_post_id = Some(post_id);
    }
    cx.notify();
  }

  /// Row of the post at `position`.
  fn post_index(&self, position: u64) -> Option<usize> {
    self
      .data
      .as_ref()?
      .posts
      .binary_search_by_key(&position, Post::position)
      .ok()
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

  /// A downloaded image, as wide and tall as the thumbnail size.
  /// Left click opens it in its own window.
  fn render_image(&self, post: &Post, image_index: usize, url: &str) -> Option<AnyElement> {
    let data = self.data.as_ref()?;
    // The thumbnail and its menu use the resolved image URL; the body keeps the link as posted.
    let (path, image_url) = data.images.get(url)?.clone()?;
    let open_label = self.open_link_label.clone();
    let copy_label = self.copy_link_label.clone();
    let menu_url = image_url.clone();
    let click_url = image_url;
    let click_path = path.clone();
    let session = self.session.clone();
    let size = px(self.thumbnail_size.pixels());
    Some(
      div()
        .id((
          SharedString::from(format!("{}-{}", Self::POST_IMAGE_ID, post.position())),
          image_index,
        ))
        .max_w(size)
        .min_h(size)
        .max_h(size)
        .cursor_pointer()
        .on_click(move |_, window, app| {
          ImageViewer::open(
            session.clone(),
            click_url.clone(),
            click_path.clone(),
            window,
            app,
          );
        })
        .child(
          img(path)
            .image_cache(&data.thumbnails)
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

  /// Starts downloading every iamge the posts link to that is not cached in memory yet.
  fn load_images(&mut self, cx: &mut Context<ListState<Self>>) {
    let Some(data) = self.data.as_mut() else {
      return;
    };
    data.image_tasks.clear();
    let Ok((data_dir, user_agent)) = self.session.read_with(cx, |session, _| {
      (
        session.data_dir.clone(),
        session.config().resolve_image_user_agent(),
      )
    }) else {
      return;
    };
    let Some(data) = self.data.as_mut() else {
      return;
    };
    let mut urls = SmallVec::<[String; 1]>::new();
    for item in &data.post_items {
      for url in item.links.iter().filter_map(TextRangeLink::url) {
        if is_image_url(url)
          && !data.images.contains_key(url)
          && !urls.iter().any(|seen| seen == url)
        {
          urls.push(url.to_string());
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
              get_cached_image(&data_dir, &url, client, &user_agent).await
            })
            .await
          };
          let _ = this.update(cx, |state, cx| {
            if let Err(err) = &fetched {
              eprintln!("Posts::load_images {url}: {err:#}");
            }
            if let Some(data) = state.delegate_mut().data.as_mut() {
              data.images.insert(url, fetched.ok());
            }
            cx.notify();
          });
        }
      });
      data.image_tasks.push(task);
    }
  }

  /// Fetches the posts of `thread_id`. The posts event it emits reloads the list.
  fn update_posts(&self, thread_id: &ThreadId, cx: &mut Context<ListState<Self>>) -> Task<()> {
    let Some(thread) = self.data.as_ref().map(|data| data.thread.clone()) else {
      return Task::ready(());
    };
    let thread_id = thread_id.clone();
    cx.spawn(async move |this, cx| {
      let Ok(bcx) = this.read_with(cx, |state, cx| {
        state
          .delegate()
          .read_board_context(cx, |bcx, _| bcx.clone())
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
      let _ = this.update(cx, |state, cx| {
        state.delegate().update_session(cx, |session, cx| {
          session.updated_thread(thread_id.clone(), cx);
          session.updated_posts(thread_id, cx);
        });
      });
    })
  }

  fn render_post_header(&self, index: usize, cx: &Context<ListState<Self>>) -> impl IntoElement {
    let data = self
      .data
      .as_ref()
      .expect("caller must check that data is available");
    let post = data
      .posts
      .get(index)
      .expect("caller must check that data is available");
    let created_at = match post.created_at() {
      Some(at) => self.datetime_medium_string(at, cx),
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

  fn render_post_body(&self, index: usize, cx: &Context<ListState<Self>>) -> impl IntoElement {
    let data = self
      .data
      .as_ref()
      .expect("caller must check that data is available");
    let post = data
      .posts
      .get(index)
      .expect("caller must check that data is available");
    let post_item = data
      .post_items
      .get(index)
      .expect("caller must check that data is available");
    let ranges: SmallVec<[Range<usize>; 4]> = post_item
      .links
      .iter()
      .map(|link| link.range.clone())
      .collect();
    let link_color = cx.theme().link;
    let highlight_style = HighlightStyle {
      color: Some(link_color),
      underline: Some(UnderlineStyle {
        thickness: px(1.),
        color: Some(link_color),
        wavy: false,
      }),
      ..HighlightStyle::default()
    };
    let styled = StyledText::new(post_item.body_text.clone())
      .with_highlights(ranges.iter().map(|range| (range.clone(), highlight_style)));
    let layout = styled.layout().clone();
    let body_links = Rc::new(post_item.links.clone());
    // The menu builder outlives this call, so it gets its own copies of the labels.
    let open_link_label = self.open_link_label.clone();
    let copy_link_label = self.copy_link_label.clone();
    let list_state = cx.entity();
    let position = post.position();

    div()
      .id((Self::BODY_ID, position))
      .w_full()
      // The click ranges only give links the pointer cursor.
      // A right click reaches them too, so the left click is handled by this div.
      .child(InteractiveText::new("text", styled).on_click(ranges.into_vec(), |_, _, _| {}))
      .on_click({
        let layout = layout.clone();
        let body_links = body_links.clone();
        let list_state = list_state.clone();
        move |event, window, app| {
          let ClickEvent::Mouse(click) = event else {
            return;
          };
          if click.down.button != MouseButton::Left {
            return;
          }
          let Some(index_for_position) = layout.index_for_position(click.up.position).ok() else {
            return;
          };
          let Some(post_link) = body_links
            .iter()
            .find(|link| link.range.contains(&index_for_position))
          else {
            return;
          };
          match &post_link.target {
            LinkTarget::Post { position, .. } => {
              let position = *position;
              list_state.update(app, |state, cx| {
                state.delegate_mut().select_post_at(position, cx);
                if let Some(ix) = state.delegate().post_index(position) {
                  state.scroll_to_item(IndexPath::new(ix), ScrollStrategy::Top, window, cx);
                }
              });
            }
            LinkTarget::Web { url, .. } => app.open_url(url),
          }
        }
      })
      .context_menu(move |menu, window, _| {
        let Some(index_for_position) = layout.index_for_position(window.mouse_position()).ok()
        else {
          return menu;
        };
        let Some(post_link_url) = body_links
          .iter()
          .find(|link| link.range.contains(&index_for_position))
          .and_then(TextRangeLink::url)
        else {
          return menu;
        };
        let post_link_url_string = post_link_url.to_string();
        menu.link(open_link_label.clone(), post_link_url).item(
          PopupMenuItem::new(copy_link_label.clone()).on_click(move |_, _, app| {
            app.write_to_clipboard(ClipboardItem::new_string(post_link_url_string.clone()));
          }),
        )
      })
  }
}

impl ListDelegate for PostListDelegate {
  type Item = ListItem;

  fn items_count(&self, _section: usize, _cx: &App) -> usize {
    match &self.data {
      Some(data) => data.posts.len(),
      None => 0,
    }
  }

  fn render_item(
    &mut self,
    ix: IndexPath,
    _window: &mut Window,
    cx: &mut Context<ListState<Self>>,
  ) -> Option<Self::Item> {
    let data = self.data.as_ref()?;
    let post = data.posts.get(ix.row)?;
    let post_item = data.post_items.get(ix.row)?;
    let is_selected_post = data.selected_post_id == Some(post.id());
    let has_body = post.body().is_some();
    let post_url = format!("{}{}", data.thread_url, post.position());
    let position = post.position();
    // The header, the body and the images read `self`, so `data` is no longer borrowed here.
    let images = post_item
      .links
      .iter()
      .filter(|link| link.hints().is_image())
      .filter_map(TextRangeLink::url)
      .enumerate()
      .filter_map(|(image_index, url)| self.render_image(post, image_index, url))
      .collect::<SmallVec<[AnyElement; 1]>>();
    let copy_label = self.copy_link_label.clone();
    let open_label = self.open_link_label.clone();
    let item = ListItem::new((Self::ID, ix.row))
      .selected(is_selected_post)
      .w_full()
      .border_b_1()
      .border_color(cx.theme().border)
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
                  .text_color(cx.theme().muted_foreground)
                  .child(self.render_post_header(ix.row, cx)),
              )
              .child(Self::post_link_button(
                (Self::POST_COPY_LINK_ID, position),
                IconName::Copy,
                copy_label,
                {
                  let url = post_url.clone();
                  move |app| {
                    app.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                  }
                },
              ))
              .child(Self::post_link_button(
                (Self::POST_OPEN_LINK_ID, position),
                IconName::ExternalLink,
                open_label,
                move |app| app.open_url(&post_url),
              )),
          )
          .when(has_body, |this| {
            this.child(self.render_post_body(ix.row, cx))
          })
          .when(!images.is_empty(), |this| {
            this.child(
              h_flex()
                .gap_2()
                .w_full()
                .overflow_hidden()
                .children(images)
                .overflow_scrollbar(),
            )
          }),
      );
    Some(item)
  }

  fn set_selected_index(
    &mut self,
    ix: Option<IndexPath>,
    _window: &mut Window,
    _cx: &mut Context<ListState<Self>>,
  ) {
    if let Some(data) = &mut self.data {
      if let Some(Ok(post_id)) = ix.map(|ix| ix.row).map(i64::try_from) {
        data.selected_post_id = Some(post_id);
      } else {
        data.selected_post_id = None;
      }
    }
  }

  fn variable_item_height(&self, _cx: &App) -> bool {
    true
  }
}

impl HasWeakSession for PostListDelegate {
  #[inline(always)]
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

struct PostItem {
  body_text: String,
  links: SmallVec<[TextRangeLink; 4]>,
}

impl PostItem {
  fn parse(
    board: &Board,
    _thread: &Thread,
    board_url: &Url,
    post: &Post,
    link_detection: &LinkDetection,
  ) -> Self {
    let Some(post_body) = post.body() else {
      return Self {
        body_text: EMPTY_STRING,
        links: SmallVec::new(),
      };
    };
    let (body_text, hrefs) = if post_body.contains(['<', '&']) {
      let sink = tokenize(post_body, BodySink::default());
      (sink.out(), sink.links())
    } else {
      (post_body.to_string(), SmallVec::new())
    };
    let (text, removed) = match board.board_type() {
      BoardType::Giko => Self::giko_unpad_dat_lines(&body_text),
    };
    let shift = |offset: usize| offset - removed.partition_point(|&at| at < offset);
    let hrefs: AnchorHrefs = hrefs
      .into_iter()
      .map(|(range, href)| (shift(range.start)..shift(range.end), href))
      .collect();
    let mut post_links: SmallVec<[TextRangeLink; 4]> = Self::giko_post_anchors(&text)
      .map(|(range, position)| {
        let url = hrefs
          .iter()
          .find(|(link, _)| link.contains(&range.start))
          .and_then(|(_, href)| absolute_url(href, Some(board_url)));
        let hints = LinkHint::NONE;
        TextRangeLink {
          range,
          target: LinkTarget::Post {
            position,
            url,
            hints,
          },
        }
      })
      .collect();
    let web_links: SmallVec<[TextRangeLink; 4]> = mark_web_links(&text, *link_detection)
      .filter(|(range, _)| {
        !post_links
          .iter()
          .any(|link| link.range.start < range.end && range.start < link.range.end)
      })
      .map(|(range, url)| {
        let hints = if is_image_url(&url) {
          LinkHint::IMAGE
        } else {
          LinkHint::NONE
        };
        TextRangeLink {
          range,
          target: LinkTarget::Web { url, hints },
        }
      })
      .collect();
    post_links.extend(web_links);
    post_links.sort_by_key(|link| link.range.start);
    Self {
      // The link ranges were found in the unpadded text.
      body_text: text,
      links: post_links,
    }
  }

  /// Dat bodies pad each line with one ASCII space so `<` and `>` stay off the line ends. Also
  /// returns the ascending byte offsets in `text` of the removed spaces.
  fn giko_unpad_dat_lines(text: &str) -> (String, SmallVec<[usize; 16]>) {
    let mut out = String::with_capacity(text.len());
    let mut removed = SmallVec::new();
    let mut line_start = 0;
    for (ix, line) in text.split('\n').enumerate() {
      if ix > 0 {
        out.push('\n');
      }
      if line.len() >= 2 && line.starts_with(' ') && line.ends_with(' ') {
        removed.push(line_start);
        removed.push(line_start + line.len() - 1);
        out.push_str(&line[1..line.len() - 1]);
      } else {
        out.push_str(line);
      }
      line_start += line.len() + 1;
    }
    (out, removed)
  }

  /// Byte ranges of `>>N` in `text` with the post position `N` each one points at.
  fn giko_post_anchors(text: &str) -> impl Iterator<Item = (Range<usize>, u64)> + '_ {
    let mut from = 0;
    std::iter::from_fn(move || {
      while let Some(found) = text[from..].find(">>") {
        let start = from + found;
        let digits = start + 2;
        let end = digits
          + text[digits..]
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
        match text[digits..end].parse() {
          Ok(position) => {
            from = end;
            return Some((start..end, position));
          }
          Err(_) => from = start + 1,
        }
      }
      None
    })
  }
}

/// Link media type hint
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LinkHint(u16);

impl LinkHint {
  /// None
  const NONE: Self = Self(0);
  /// Other/unknown
  const OTHER: Self = Self(1 << 0);
  /// Image-like
  const IMAGE: Self = Self(1 << 1);
  /// Video-like
  const VIDEO: Self = Self(1 << 2);
  /// Audio-like
  const AUDIO: Self = Self(1 << 3);
  /// Embedded link
  const EMBED: Self = Self(1 << 4);

  /// Returns whether the bits set in `other` is set
  const fn is(self, other: Self) -> bool {
    (self.0 & other.0) == other.0
  }

  /// Returns whether the bits set in `LinkHit::IMAGE` is set
  const fn is_image(self) -> bool {
    (self.0 & Self::IMAGE.0) == Self::IMAGE.0
  }

  /// Adds the bits set in `other`
  const fn insert(&mut self, other: Self) {
    self.0 |= other.0;
  }

  /// Returns a copy with the bits set in `other` set
  const fn union(self, other: Self) -> Self {
    Self(self.0 | other.0)
  }

  /// Clears the bits set in `other`
  const fn remove(&mut self, other: Self) {
    self.0 &= !other.0;
  }

  /// Returns a copy with the bits set in `other` cleared
  const fn without(self, other: Self) -> Self {
    Self(self.0 & !other.0)
  }
}

/// Link target
#[derive(Clone)]
enum LinkTarget {
  /// Targets another post in same thread
  Post {
    /// Post position
    position: u64,
    /// Post url
    url: Option<String>,
    /// Hints
    hints: LinkHint,
  },
  /// Targets an External link
  Web {
    /// Web url
    url: String,
    /// Hints
    hints: LinkHint,
  },
}

/// Marker for a text range that is a link
#[derive(Clone)]
struct TextRangeLink {
  range: Range<usize>,
  target: LinkTarget,
}

impl TextRangeLink {
  /// URL for the link
  fn url(&self) -> Option<&str> {
    match &self.target {
      LinkTarget::Post { url, .. } => url.as_deref(),
      LinkTarget::Web { url, .. } => Some(url.deref()),
    }
  }

  /// Hints for the link
  fn hints(&self) -> LinkHint {
    match &self.target {
      LinkTarget::Post { hints, .. } => *hints,
      LinkTarget::Web { hints, .. } => *hints,
    }
  }
}
