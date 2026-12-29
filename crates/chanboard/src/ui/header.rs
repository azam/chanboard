use gpui_kit::component::{ActiveTheme, StyledExt, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
  AnyElement, App, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
};
use smallvec::SmallVec;

#[derive(IntoElement)]
pub(crate) struct Header {
  title: SharedString,
  left: SmallVec<[AnyElement; 0]>,
  right: SmallVec<[AnyElement; 0]>,
}

impl Header {
  pub(crate) fn new(title: impl Into<SharedString>) -> Self {
    Self {
      title: title.into(),
      left: SmallVec::new(),
      right: SmallVec::new(),
    }
  }

  pub(crate) fn title(mut self, title: impl Into<SharedString>) -> Self {
    self.title = title.into();
    self
  }

  pub(crate) fn left(mut self, child: impl IntoElement) -> Self {
    self.left.push(child.into_any_element());
    self
  }

  pub fn right(mut self, child: impl IntoElement) -> Self {
    self.right.push(child.into_any_element());
    self
  }
}

impl RenderOnce for Header {
  fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
    h_flex()
      .w_full()
      .p_1()
      .gap_2()
      .bg(cx.theme().accent)
      .font_bold()
      .when(!self.left.is_empty(), |this| this.children(self.left))
      .child(
        div()
          .flex_1()
          .min_w_0()
          .truncate()
          .child(self.title.clone()),
      )
      .justify_between()
      .when(!self.right.is_empty(), |this| {
        this.child(h_flex().gap_2().children(self.right))
      })
  }
}
