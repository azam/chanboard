use gpui_kit::component::{StyledExt, h_resizable, resizable_panel, v_flex, v_resizable};
use gpui_kit::{
  Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Styled, Subscription,
  TaskExt, Window, div,
};

use crate::actions;
use crate::events::ConfigEvent;
use crate::session::Session;
use crate::state::WindowType;
use crate::theme::Axis;
use crate::ui::about::About;
use crate::ui::boards::BoardsTree;
use crate::ui::menu::MenuBar;
use crate::ui::posts_tabs;
use crate::ui::scheduled_threads::ScheduledThreads;
use crate::ui::settings::Settings;
use crate::ui::threads::ThreadsTable;

pub(crate) struct Main {
  session: Entity<Session>,
  menu_bar: Entity<MenuBar>,
  boards_tree: Entity<BoardsTree>,
  threads_table: Entity<ThreadsTable>,
  // posts: Entity<Posts>,
  posts_tabs: Entity<posts_tabs::PostsTabs>,
  _window_display_observer: Subscription,
  _window_bounds_observer: Subscription,
  _config_listener: Subscription,
}

impl Main {
  pub(crate) const MIN_WIDTH: f32 = 320.;
  pub(crate) const MIN_HEIGHT: f32 = 240.;

  const ID: &'static str = "main";
  const THREADS_LAYOUT_ID: &'static str = "main-threads_layout";

  pub(crate) fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let menu_bar = MenuBar::new(session.clone(), window, cx);
    let boards_tree = BoardsTree::new(session.clone(), cx);
    let threads_table = ThreadsTable::new(session.clone(), window, cx);
    let posts_tabs = posts_tabs::PostsTabs::new(session.clone(), window, cx);
    let _window_display_observer = cx.observe_window_display(window, move |main, window, cx| {
      let current_display_uuid = window
        .display(cx)
        .and_then(|display| display.uuid().ok().map(|uuid| uuid.to_string()));
      main.session.update(cx, |session, cx_session| {
        session.update_state(cx_session, |state| {
          state.main_display_uuid = current_display_uuid;
        });
      });
    });
    let _window_bounds_observer = cx.observe_window_bounds(window, move |main, window, cx| {
      let bounds = window.window_bounds();
      let current_window_type = WindowType::from(bounds);
      let current = bounds.get_bounds();
      main.session.update(cx, |session, cx_session| {
        session.update_state(cx_session, |state| {
          state.window_type = current_window_type;
          state.main_origin = current.origin;
          state.main_size = current.size;
        });
      });
    });
    let _config_listener = cx.subscribe(&session, |_, _, ConfigEvent::Updated, cx| cx.notify());
    let app_name = label!(session, cx, "app_name");
    window.set_window_title(app_name.as_str());
    Self {
      session,
      menu_bar,
      boards_tree,
      threads_table,
      posts_tabs,
      _window_display_observer,
      _window_bounds_observer,
      _config_listener,
    }
  }
}

impl Render for Main {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let main_threads_size = self.session.read(cx).state().main_threads_size;
    let threads_layout = match self.session.read(cx).config().resolve_threads_layout() {
      Axis::Horizontal => h_resizable(Self::THREADS_LAYOUT_ID),
      Axis::Vertical => v_resizable(Self::THREADS_LAYOUT_ID),
    }
    .child(
      resizable_panel()
        .size(main_threads_size)
        .v_flex()
        .size_full()
        .min_h_0()
        .min_w_40()
        .child(self.threads_table.clone()),
    )
    .child(
      resizable_panel()
        .v_flex()
        .size_full()
        .min_h_0()
        .min_w_40()
        .child(self.posts_tabs.clone()),
    )
    .on_resize({
      let this = cx.entity();
      move |state, _, cx| {
        this.update(cx, |this, cx| {
          let size = *state
            .read(cx)
            .sizes()
            .get(0)
            .expect("failed getting threads panel size");
          this.session.update(cx, |session, cx| {
            session.update_state(cx, |state| {
              state.main_threads_size = size;
            });
          });
        });
      }
    });
    let main_boards_size = self.session.read(cx).state().main_boards_size;
    v_flex()
      .size_full()
      .child(self.menu_bar.clone())
      .child(
        div().flex_1().min_h_0().child(
          h_resizable(Self::ID)
            .child(
              resizable_panel()
                .size(main_boards_size)
                .min_w_40()
                .child(self.boards_tree.clone()),
            )
            .child(threads_layout)
            .on_resize({
              let this = cx.entity();
              move |state, _, cx| {
                this.update(cx, |this, cx| {
                  let size = *state
                    .read(cx)
                    .sizes()
                    .get(0)
                    .expect("failed getting boards panel size");
                  this.session.update(cx, |session, cx| {
                    session.update_state(cx, |state| {
                      state.main_boards_size = size;
                    });
                  });
                });
              }
            }),
        ),
      )
      // .child(
      //   StatusBar::new()
      //     .left(
      //       h_flex()
      //         .items_center()
      //         .gap_1()
      //         .child(Icon::new(IconName::Check).xsmall())
      //         .child("Connected"),
      //     )
      //     .child(
      //       h_flex()
      //         .items_center()
      //         .gap_2()
      //         .child(ProgressCircle::new("syncing").value(45.))
      //         .child("Syncing…"),
      //     )
      //     .right("All changes saved")
      //     .right(
      //       Button::new("notifications")
      //         .ghost()
      //         .xsmall()
      //         .icon(IconName::Bell)
      //         .label("3")
      //         .tooltip("3 notifications")
      //         .on_click(|_, window, cx| {
      //           window.push_notification("3 notifications", cx);
      //         }),
      //     ),
      // )
      .on_action(cx.listener({
        move |this, _: &actions::About, window, cx| {
          About::open(&this.session.clone(), window, cx).detach_and_log_err(cx);
        }
      }))
      .on_action(cx.listener({
        move |this, _: &actions::Settings, window, cx| {
          Settings::open(&this.session.clone(), window, cx).detach_and_log_err(cx);
        }
      }))
      .on_action(cx.listener(|_, _: &actions::Minimize, window, _| {
        window.minimize_window();
      }))
      // Maximizes the window, or restores it when it is already maximized.
      .on_action(cx.listener(|_, _: &actions::Maximize, window, _| {
        window.zoom_window();
      }))
      .on_action(cx.listener({
        move |this, _: &actions::ScheduledThreads, window, cx| {
          ScheduledThreads::open(&this.session.clone(), window, cx).detach_and_log_err(cx);
        }
      }))
      .on_action(cx.listener({
        move |this, _: &actions::ToggleJobs, _, cx| {
          let Some(jobs) = this.session.read(cx).jobs.get().cloned() else {
            return;
          };
          jobs.update(cx, |jobs, cx| {
            if jobs.is_paused() {
              jobs.resume(cx);
            } else {
              jobs.pause(cx);
            }
          });
        }
      }))
  }
}
