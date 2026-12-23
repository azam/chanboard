use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::component::{GlobalState, Icon, Sizable, Theme, TitleBar, h_flex};
use gpui_kit::{
  App, AppContext, Context, Entity, InteractiveElement, IntoElement, Menu, MenuItem, OwnedMenu,
  ParentElement, Render, Styled, WeakEntity, Window,
};

use crate::actions;
use crate::assets::AppIconName;
use crate::events::{ConfigEvent, JobsEvent};
use crate::session::{HasWeakSession, Session};

pub(crate) struct MenuBar {
  session: WeakEntity<Session>,
  app_menu_bar: Entity<AppMenuBar>,
}

impl MenuBar {
  const ID: &'static str = "menu_bar";
  const APP_ICON_ID: &'static str = "menu_bar-app_icon";

  pub(crate) fn new(session: Entity<Session>, window: &mut Window, app: &mut App) -> Entity<Self> {
    app.new(|cx| {
      let mut menu_bar = Self {
        session: session.downgrade(),
        app_menu_bar: AppMenuBar::new(cx),
      };
      menu_bar.reload_menus(window, cx);

      // On theme changed
      cx.observe_global_in::<Theme>(window, |this: &mut Self, window, cx| {
        this.reload_menus(window, cx);
        cx.notify();
      })
      .detach();

      // On config changed
      cx.subscribe_in(
        &session,
        window,
        |this: &mut Self, _, ConfigEvent::Updated(_), window, cx| {
          this.reload_menus(window, cx);
          cx.notify();
        },
      )
      .detach();

      // On jobs paused or resumed
      cx.subscribe_in(
        &session,
        window,
        |this: &mut Self, _, _: &JobsEvent, window, cx| {
          this.reload_menus(window, cx);
          cx.notify();
        },
      )
      .detach();

      // On the window maximized or restored
      cx.observe_window_bounds(window, |this: &mut Self, window, cx| {
        this.reload_menus(window, cx);
        cx.notify();
      })
      .detach();

      menu_bar
    })
  }

  fn build_menus(&self, window: &Window, cx: &App) -> Vec<Menu> {
    let (
      app_name_label,
      settings_label,
      pause_label,
      resume_label,
      about_label,
      scheduled_threads_label,
      minimize_label,
      maximize_label,
      restore_label,
      quit_label,
    ) = label!(
      self.session(),
      cx,
      "app_name",
      "menu_bar-settings",
      "menu_bar-pause_jobs",
      "menu_bar-resume_jobs",
      "menu_bar-about",
      "menu_bar-scheduled_threads",
      "menuitem-minimize",
      "menuitem-maximize",
      "menuitem-restore",
      "quit",
    )
    .expect("failed getting labels");
    let jobs_paused = self.read_session(cx, |session, cx| {
      session
        .jobs
        .get()
        .is_some_and(|jobs| jobs.read(cx).is_paused())
    });
    let jobs_label = if jobs_paused {
      resume_label
    } else {
      pause_label
    };
    vec![Menu {
      name: app_name_label,
      items: vec![
        MenuItem::action(settings_label, actions::Settings),
        MenuItem::Separator,
        MenuItem::action(jobs_label, actions::ToggleJobs),
        MenuItem::action(scheduled_threads_label, actions::ScheduledThreads),
        MenuItem::Separator,
        MenuItem::action(minimize_label, actions::Minimize),
        MenuItem::action(
          if window.is_maximized() {
            restore_label
          } else {
            maximize_label
          },
          actions::Maximize,
        ),
        MenuItem::Separator,
        MenuItem::action(about_label, actions::About),
        MenuItem::Separator,
        MenuItem::action(quit_label, actions::Quit),
      ],
      disabled: false,
    }]
  }

  fn reload_menus(&mut self, window: &Window, app: &mut App) {
    let app_menus = self
      .build_menus(window, app)
      .into_iter()
      .map(Menu::owned)
      .collect::<Vec<OwnedMenu>>();
    app.set_menus(self.build_menus(window, app));
    GlobalState::global_mut(app).set_app_menus(app_menus);
    self.app_menu_bar.update(app, |app_menu_bar, cx| {
      app_menu_bar.reload(cx);
    });
  }
}

impl HasWeakSession for MenuBar {
  #[inline(always)]
  fn session(&self) -> &WeakEntity<Session> {
    &self.session
  }
}

impl Render for MenuBar {
  fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
    TitleBar::new().child(
      h_flex()
        .id(Self::ID)
        .size_full()
        .gap_1()
        .child(Icon::new(AppIconName::AppOutline).large())
        .child(self.app_menu_bar.clone()),
    )
  }
}
