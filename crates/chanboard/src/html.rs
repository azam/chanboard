use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::{
  App, ClickEvent, ClipboardItem, ElementId, HighlightStyle, InteractiveElement, InteractiveText,
  IntoElement, MouseButton, ParentElement, Pixels, Point, SharedString, StatefulInteractiveElement,
  Styled, StyledText, TextLayout, Window, div,
};
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{
  BufferQueue, EndTag, StartTag, Tag, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use kanichan::BoardType;
use smallvec::SmallVec;
use url::Url;

use crate::config::LinkDetection;
use crate::images::is_image_url;

pub(crate) fn render_html_text(text: &str) -> String {
  if !text.contains(['<', '&']) {
    return text.to_string();
  }
  tokenize(text, TextSink::default()).out.into_inner()
}

/// How post bodies present their links.
pub(crate) struct PostBodyLinks {
  /// Relative hrefs resolve against it.
  pub(crate) base_url: Option<Url>,
  pub(crate) link_detection: LinkDetection,
  pub(crate) highlight_style: HighlightStyle,
  /// Label of the context menu item that opens a link in the browser.
  pub(crate) open_label: SharedString,
  /// Label of the context menu item that copies a link.
  pub(crate) copy_label: SharedString,
}

impl PostBodyLinks {
  pub(crate) fn new(
    base_url: Option<Url>,
    link_detection: LinkDetection,
    highlight_style: HighlightStyle,
    open_label: SharedString,
    copy_label: SharedString,
  ) -> Self {
    Self {
      base_url,
      link_detection,
      highlight_style,
      open_label,
      copy_label,
    }
  }
}

/// Renders a stored post body, kept exactly as fetched, for display. A left click on a post
/// anchor passes its post position to `on_anchor`, and on a web link opens it in the browser.
/// The context menu of either opens or copies its URL.
pub(crate) fn render_post_body(
  id: impl Into<ElementId>,
  board_type: BoardType,
  raw: &str,
  links: &PostBodyLinks,
  on_anchor: impl Fn(u64, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
  let body = match board_type {
    BoardType::Giko => parse_giko_post_body(raw, links.base_url.as_ref(), links.link_detection),
  };
  let ranges: SmallVec<[Range<usize>; 4]> =
    body.links.iter().map(|link| link.range.clone()).collect();
  let styled = StyledText::new(body.text).with_highlights(
    ranges
      .iter()
      .map(|range| (range.clone(), links.highlight_style)),
  );
  let layout = styled.layout().clone();
  let body_links = Rc::new(body.links);
  let open_label = links.open_label.clone();
  let copy_label = links.copy_label.clone();
  div()
    .id(id)
    .w_full()
    // The click ranges only give links the pointer cursor. A right click reaches them too, so
    // the left click is handled by this div.
    .child(InteractiveText::new("text", styled).on_click(ranges.into_vec(), |_, _, _| {}))
    .on_click({
      let layout = layout.clone();
      let body_links = body_links.clone();
      move |event, window, app| {
        let ClickEvent::Mouse(click) = event else {
          return;
        };
        if click.down.button != MouseButton::Left {
          return;
        }
        match link_at(&layout, &body_links, click.up.position).map(|link| &link.target) {
          Some(LinkTarget::Post { position, .. }) => on_anchor(*position, window, app),
          Some(LinkTarget::Web(url)) => app.open_url(url),
          None => {}
        }
      }
    })
    .context_menu(move |menu, window, _| {
      let Some(url) =
        link_at(&layout, &body_links, window.mouse_position()).and_then(PostLink::url)
      else {
        return menu;
      };
      let copied = url.to_string();
      menu
        .link(open_label.clone(), url)
        .item(
          PopupMenuItem::new(copy_label.clone()).on_click(move |_, _, app| {
            app.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
          }),
        )
    })
}

/// URLs of the links in a stored post body, in the order they appear.
pub(crate) fn post_link_urls(
  board_type: BoardType,
  raw: &str,
  links: &PostBodyLinks,
  url_filter: impl Fn(&str) -> bool,
) -> Option<impl Iterator<Item = String>> {
  let body = match board_type {
    BoardType::Giko => parse_giko_post_body(raw, links.base_url.as_ref(), links.link_detection),
  };
  if body.links.is_empty() {
    return None;
  }
  let mut urls = SmallVec::<[String; 1]>::new();
  for url in body.links.iter().filter_map(PostLink::url) {
    if !urls.iter().any(|seen| seen == url) && url_filter(url) {
      urls.push(url.to_string());
    }
  }
  if urls.is_empty() {
    return None;
  }
  Some(urls.into_iter())
}

fn link_at<'a>(
  layout: &TextLayout,
  links: &'a [PostLink],
  position: Point<Pixels>,
) -> Option<&'a PostLink> {
  let ix = layout.index_for_position(position).ok()?;
  links.iter().find(|link| link.range.contains(&ix))
}

pub(crate) struct PostBody {
  text: String,
  links: SmallVec<[PostLink; 4]>,
}

impl PostBody {
  pub(crate) fn text(&self) -> &str {
    &self.text
  }

  pub(crate) fn links(&self) -> &SmallVec<[PostLink; 4]> {
    &self.links
  }
}

pub(crate) struct PostLink {
  range: Range<usize>,
  target: LinkTarget,
}

impl PostLink {
  pub(crate) fn range(&self) -> &Range<usize> {
    &self.range
  }

  pub(crate) fn target(&self) -> &LinkTarget {
    &self.target
  }
}

pub(crate) enum LinkTarget {
  /// A `>>N`, with the absolute `http` or `https` URL of the `<a>` around it.
  Post { position: u64, href: Option<String> },
  /// An absolute `http` or `https` URL found in the text.
  Web(String),
}

impl PostLink {
  fn url(&self) -> Option<&str> {
    match &self.target {
      LinkTarget::Post { href, .. } => href.as_deref(),
      LinkTarget::Web(url) => Some(url),
    }
  }
}

/// A dat body as text: `<br>` is a newline, character references are decoded, other tags are
/// dropped, an anchor keeps its href unless it is a post anchor, and the one-space line pad is
/// stripped.
pub(crate) fn parse_giko_post_body(
  raw: &str,
  base_url: Option<&Url>,
  detection: LinkDetection,
) -> PostBody {
  let (text, hrefs) = if raw.contains(['<', '&']) {
    let sink = tokenize(raw, BodySink::default());
    (sink.out.into_inner(), sink.links.into_inner())
  } else {
    (raw.to_string(), SmallVec::new())
  };
  let (text, removed) = unpad_dat_lines(&text);
  let shift = |offset: usize| offset - removed.partition_point(|&at| at < offset);
  let hrefs: AnchorHrefs = hrefs
    .into_iter()
    .map(|(range, href)| (shift(range.start)..shift(range.end), href))
    .collect();
  let mut links: SmallVec<[PostLink; 4]> = post_anchors(&text)
    .map(|(range, position)| {
      let href = hrefs
        .iter()
        .find(|(link, _)| link.contains(&range.start))
        .and_then(|(_, href)| absolute_url(href, base_url));
      PostLink {
        range,
        target: LinkTarget::Post { position, href },
      }
    })
    .collect();
  let web_links: SmallVec<[PostLink; 4]> = mark_web_links(&text, detection)
    .filter(|(range, _)| {
      !links
        .iter()
        .any(|link| link.range.start < range.end && range.start < link.range.end)
    })
    .map(|(range, url)| PostLink {
      range,
      target: LinkTarget::Web(url),
    })
    .collect();
  links.extend(web_links);
  links.sort_by_key(|link| link.range.start);
  PostBody { text, links }
}

pub(crate) fn absolute_url(href: &str, base_url: Option<&Url>) -> Option<String> {
  let url = match Url::parse(href) {
    Ok(url) => url,
    Err(_) => base_url?.join(href).ok()?,
  };
  web_url(url)
}

pub(crate) fn web_url(url: Url) -> Option<String> {
  (matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(|host| !host.is_empty()))
    .then(|| url.into())
}

/// Byte ranges of web links in `text`, with the absolute URL each one opens.
pub(crate) fn mark_web_links(
  text: &str,
  detection: LinkDetection,
) -> impl Iterator<Item = (Range<usize>, String)> + '_ {
  let mut links: SmallVec<[(Range<usize>, String); 4]> = match detection {
    LinkDetection::None => SmallVec::new(),
    LinkDetection::Strict => scheme_links(text, false).collect(),
    LinkDetection::Lenient | LinkDetection::Loose => scheme_links(text, true).collect(),
  };
  match detection {
    LinkDetection::None => {}
    // Picture links often drop the scheme, as in `i.imgur.com/ID`, so they are links in every
    // mode but `None`. Protocol-relative picture links are included here too.
    LinkDetection::Strict => {
      let taken: SmallVec<[Range<usize>; 4]> =
        links.iter().map(|(range, _)| range.clone()).collect();
      links.extend(protocol_relative_links(text, &taken).filter(|(_, url)| is_image_url(url)));
      let taken: SmallVec<[Range<usize>; 4]> =
        links.iter().map(|(range, _)| range.clone()).collect();
      links.extend(domain_links(text, &taken).filter(|(_, url)| is_image_url(url)));
      links.sort_by_key(|(range, _)| range.start);
    }
    // Lenient also takes `//host` and `/host`, which open as `https`.
    LinkDetection::Lenient => {
      let taken: SmallVec<[Range<usize>; 4]> =
        links.iter().map(|(range, _)| range.clone()).collect();
      links.extend(protocol_relative_links(text, &taken));
      let taken: SmallVec<[Range<usize>; 4]> =
        links.iter().map(|(range, _)| range.clone()).collect();
      links.extend(slash_links(text, &taken));
      let taken: SmallVec<[Range<usize>; 4]> =
        links.iter().map(|(range, _)| range.clone()).collect();
      links.extend(domain_links(text, &taken).filter(|(_, url)| is_image_url(url)));
      links.sort_by_key(|(range, _)| range.start);
    }
    LinkDetection::Loose => {
      let taken: SmallVec<[Range<usize>; 4]> =
        links.iter().map(|(range, _)| range.clone()).collect();
      links.extend(protocol_relative_links(text, &taken));
      let taken: SmallVec<[Range<usize>; 4]> =
        links.iter().map(|(range, _)| range.clone()).collect();
      links.extend(slash_links(text, &taken));
      let taken: SmallVec<[Range<usize>; 4]> =
        links.iter().map(|(range, _)| range.clone()).collect();
      links.extend(domain_links(text, &taken));
      links.sort_by_key(|(range, _)| range.start);
    }
  }
  links.into_iter()
}

/// Links written with a scheme. `lenient` also takes a scheme missing its leading letters, as in
/// `ttp://`, `tps://`, `s://`, or `://`. A missing scheme opens as `https`.
pub(crate) fn scheme_links(
  text: &str,
  lenient: bool,
) -> impl Iterator<Item = (Range<usize>, String)> + '_ {
  let mut from = 0;
  std::iter::from_fn(move || {
    while let Some(found) = text[from..].find("://") {
      let separator = from + found;
      let start = separator
        - text[..separator]
          .bytes()
          .rev()
          .take_while(u8::is_ascii_alphabetic)
          .count();
      let rest = separator + 3;
      let end = url_end(text, rest);
      from = rest.max(end);
      let Some(scheme) = web_scheme(&text[start..separator], lenient) else {
        continue;
      };
      if let Ok(url) = Url::parse(&format!("{scheme}://{}", &text[rest..end]))
        && let Some(url) = web_url(url)
      {
        return Some((start..end, url));
      }
    }
    None
  })
}

fn web_scheme(written: &str, lenient: bool) -> Option<&'static str> {
  let written = written.to_ascii_lowercase();
  match written.as_str() {
    "http" => Some("http"),
    "https" => Some("https"),
    _ if !lenient => None,
    // `://host` has no scheme letters. `https` is checked first, so that empty prefix opens as
    // `https` rather than `http`.
    _ if "https".ends_with(&written) => Some("https"),
    _ if "http".ends_with(&written) => Some("http"),
    _ => None,
  }
}

/// Protocol-relative links, such as `//i.imgur.com/abc.jpg`, outside `taken`. They open as
/// `https`.
fn protocol_relative_links<'a>(
  text: &'a str,
  taken: &'a [Range<usize>],
) -> impl Iterator<Item = (Range<usize>, String)> + 'a {
  let mut from = 0;
  std::iter::from_fn(move || {
    while let Some(found) = text[from..].find("//") {
      let start = from + found;
      let rest = start + 2;
      let end = url_end(text, rest);
      from = rest.max(end);
      // `://` belongs to a scheme, and `///` has no host.
      let before_ok = start == 0 || !matches!(text.as_bytes()[start - 1], b':' | b'/');
      let host = text[rest..end].split(['/', '?', '#']).next().unwrap_or("");
      if !before_ok || !host.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        continue;
      }
      if taken
        .iter()
        .any(|range| range.start < end && start < range.end)
      {
        continue;
      }
      if let Ok(url) = Url::parse(&format!("https:{}", &text[start..end]))
        && let Some(url) = web_url(url)
      {
        return Some((start..end, url));
      }
    }
    None
  })
}

/// Links written as `/host`, such as `/example.com`, outside `taken`. They open as `https`.
fn slash_links<'a>(
  text: &'a str,
  taken: &'a [Range<usize>],
) -> impl Iterator<Item = (Range<usize>, String)> + 'a {
  let mut from = 0;
  std::iter::from_fn(move || {
    while let Some(found) = text[from..].find('/') {
      let start = from + found;
      let rest = start + 1;
      from = rest;
      // `://` and `//` are handled elsewhere, and a slash inside a URL is not a new link.
      if rest < text.len() && text.as_bytes()[rest] == b'/' {
        continue;
      }
      if start > 0 && text[..start].chars().next_back().is_some_and(is_url_char) {
        continue;
      }
      let end = url_end(text, rest);
      from = rest.max(end);
      if end <= rest || !is_domain_like(&text[rest..end]) {
        continue;
      }
      if taken
        .iter()
        .any(|range| range.start < end && start < range.end)
      {
        continue;
      }
      if let Ok(url) = Url::parse(&format!("https://{}", &text[rest..end]))
        && let Some(url) = web_url(url)
      {
        return Some((start..end, url));
      }
    }
    None
  })
}

/// Domain-like text without a scheme, such as `example.com/xyz`, outside `taken`.
fn domain_links<'a>(
  text: &'a str,
  taken: &'a [Range<usize>],
) -> impl Iterator<Item = (Range<usize>, String)> + 'a {
  let mut from = 0;
  std::iter::from_fn(move || {
    while let Some(found) = text[from..].find(is_url_char) {
      let run_start = from + found;
      let run_end = run_start
        + text[run_start..]
          .find(|c: char| !is_url_char(c))
          .unwrap_or(text.len() - run_start);
      from = run_end;
      if taken
        .iter()
        .any(|range| range.start < run_end && run_start < range.end)
      {
        continue;
      }
      let Some(lead) = text[run_start..run_end].find(|c: char| c.is_ascii_alphanumeric()) else {
        continue;
      };
      let start = run_start + lead;
      let end = trim_url_end(text, start, run_end);
      let candidate = &text[start..end];
      if is_domain_like(candidate)
        && let Ok(url) = Url::parse(&format!("http://{candidate}"))
        && let Some(url) = web_url(url)
      {
        return Some((start..end, url));
      }
    }
    None
  })
}

/// A host of two or more dot-separated labels ending in an alphabetic top-level domain.
fn is_domain_like(candidate: &str) -> bool {
  let host = candidate
    .split(['/', '?', '#', ':'])
    .next()
    .unwrap_or_default();
  host.contains('.')
    && host.split('.').all(|label| {
      !label.is_empty()
        && label
          .bytes()
          .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
    && host
      .rsplit('.')
      .next()
      .is_some_and(|tld| tld.len() >= 2 && tld.bytes().all(|byte| byte.is_ascii_alphabetic()))
}

fn is_url_char(c: char) -> bool {
  c.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(c)
}

/// End of the URL characters from `start`, without trailing punctuation.
fn url_end(text: &str, start: usize) -> usize {
  let end = start
    + text[start..]
      .find(|c: char| !is_url_char(c))
      .unwrap_or(text.len() - start);
  trim_url_end(text, start, end)
}

/// Drops trailing punctuation that ends a sentence rather than the URL, and a `)` that closes a
/// parenthesis opened before the URL.
fn trim_url_end(text: &str, start: usize, mut end: usize) -> usize {
  while end > start {
    let url = &text[start..end];
    let trim = match url.as_bytes()[url.len() - 1] {
      b'.' | b',' | b':' | b';' | b'!' | b'?' | b'\'' => true,
      b')' => url.matches('(').count() < url.matches(')').count(),
      _ => false,
    };
    if !trim {
      break;
    }
    end -= 1;
  }
  end
}

fn is_post_anchor(text: &str) -> bool {
  text
    .trim()
    .strip_prefix(">>")
    .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

/// Byte ranges of `>>N` in `text` with the post position `N` each one points at.
fn post_anchors(text: &str) -> impl Iterator<Item = (Range<usize>, u64)> + '_ {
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

/// Dat bodies pad each line with one ASCII space so `<` and `>` stay off the line ends. Also
/// returns the ascending byte offsets in `text` of the removed spaces.
fn unpad_dat_lines(text: &str) -> (String, SmallVec<[usize; 16]>) {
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

pub(crate) fn tokenize<S: TokenSink>(text: &str, sink: S) -> S {
  let input = BufferQueue::default();
  input.push_back(StrTendril::from(text));
  let tokenizer = Tokenizer::new(sink, TokenizerOpts::default());
  let _ = tokenizer.feed(&input);
  tokenizer.end();
  tokenizer.sink
}

#[derive(Default)]
pub(crate) struct TextSink {
  out: RefCell<String>,
}

impl TokenSink for TextSink {
  type Handle = ();

  fn process_token(&self, token: Token, _line_number: u64) -> TokenSinkResult<()> {
    if let Token::CharacterTokens(text) = token {
      self.out.borrow_mut().push_str(&text);
    }
    TokenSinkResult::Continue
  }

  fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
    true
  }
}

/// Hrefs of post anchors, with the byte range of their text in the rendered body.
pub(crate) type AnchorHrefs = SmallVec<[(Range<usize>, String); 2]>;

#[derive(Default)]
pub(crate) struct BodySink {
  out: RefCell<String>,
  anchor: RefCell<Option<OpenAnchor>>,
  links: RefCell<AnchorHrefs>,
}

impl BodySink {
  pub(crate) fn out(&self) -> String {
    self.out.borrow().clone()
  }

  pub(crate) fn anchor(&self) -> Option<OpenAnchor> {
    self.anchor.borrow().clone()
  }

  pub(crate) fn links(&self) -> AnchorHrefs {
    self.links.borrow().clone()
  }
}

#[derive(Debug, Clone)]
pub(crate) struct OpenAnchor {
  href: String,
  start: usize,
  depth: u32,
}

impl BodySink {
  fn on_tag(&self, tag: &Tag) {
    let name = &*tag.name;
    if tag.kind == StartTag && name == "br" {
      self.out.borrow_mut().push('\n');
    } else if name == "a" {
      self.on_anchor(tag);
    }
  }

  fn on_anchor(&self, tag: &Tag) {
    match tag.kind {
      StartTag => {
        let mut anchor = self.anchor.borrow_mut();
        if let Some(open) = anchor.as_mut() {
          open.depth += 1;
          return;
        }
        let Some(href) = href_of(tag) else {
          return;
        };
        if tag.self_closing {
          drop(anchor);
          append_href(&mut self.out.borrow_mut(), "", &href);
          return;
        }
        let start = self.out.borrow().len();
        *anchor = Some(OpenAnchor {
          href,
          start,
          depth: 1,
        });
      }
      EndTag => self.close_anchor(),
    }
  }

  fn close_anchor(&self) {
    let mut anchor = self.anchor.borrow_mut();
    let Some(open) = anchor.as_mut() else {
      return;
    };
    if open.depth > 1 {
      open.depth -= 1;
      return;
    }
    let Some(open) = anchor.take() else {
      return;
    };
    drop(anchor);
    let mut out = self.out.borrow_mut();
    if is_post_anchor(&out[open.start..]) {
      self
        .links
        .borrow_mut()
        .push((open.start..out.len(), open.href));
      return;
    }
    let inner = out[open.start..].to_string();
    append_href(&mut out, &inner, &open.href);
  }
}

impl TokenSink for BodySink {
  type Handle = ();

  fn process_token(&self, token: Token, _line_number: u64) -> TokenSinkResult<()> {
    match token {
      Token::CharacterTokens(text) => self.out.borrow_mut().push_str(&text),
      Token::NullCharacterToken => self.out.borrow_mut().push('\0'),
      Token::TagToken(tag) => self.on_tag(&tag),
      _ => {}
    }
    TokenSinkResult::Continue
  }

  fn end(&self) {
    self.close_anchor();
  }
}

fn href_of(tag: &Tag) -> Option<String> {
  let value = tag
    .attrs
    .iter()
    .find(|attr| &*attr.name.local == "href")?
    .value
    .trim();
  if value.is_empty() {
    None
  } else {
    Some(value.to_string())
  }
}

fn append_href(out: &mut String, inner: &str, href: &str) {
  if href.is_empty() || inner.contains(href) {
    return;
  }
  if !out.ends_with(' ') && !out.is_empty() {
    out.push(' ');
  }
  out.push_str(href);
}

#[cfg(test)]
mod tests {
  use super::*;

  fn giko_body_text(raw: &str) -> String {
    parse_giko_post_body(raw, None, LinkDetection::None).text
  }

  fn links_of(body: &PostBody) -> Vec<(&str, Option<u64>, Option<&str>)> {
    body
      .links
      .iter()
      .map(|link| {
        let position = match link.target {
          LinkTarget::Post { position, .. } => Some(position),
          LinkTarget::Web(_) => None,
        };
        (&body.text[link.range.clone()], position, link.url())
      })
      .collect()
  }

  fn web_texts(text: &str, detection: LinkDetection) -> Vec<(&str, String)> {
    mark_web_links(text, detection)
      .map(|(range, url)| (&text[range], url))
      .collect()
  }

  #[test]
  fn post_anchors_hide_and_keep_their_href() {
    let base = Url::parse("https://kizuna.5ch.io/news/").unwrap();
    let raw = " <a href=\"../test/read.cgi/news/123/12\" target=\"_blank\">&gt;&gt;12</a> <br> \
               <a href=\"javascript:alert(1)\">&gt;&gt;3</a> &gt;&gt;4 ";
    let body = parse_giko_post_body(raw, Some(&base), LinkDetection::Strict);
    assert_eq!(body.text, ">>12\n>>3 >>4");
    assert_eq!(
      links_of(&body),
      [
        (
          ">>12",
          Some(12),
          Some("https://kizuna.5ch.io/test/read.cgi/news/123/12")
        ),
        (">>3", Some(3), None),
        (">>4", Some(4), None),
      ]
    );
    let absolute = parse_giko_post_body(
      "<a href=\"https://a.example/x\">&gt;&gt;7</a>",
      None,
      LinkDetection::Strict,
    );
    assert_eq!(absolute.text, ">>7");
    assert_eq!(
      links_of(&absolute),
      [(">>7", Some(7), Some("https://a.example/x"))]
    );
    let unresolved =
      parse_giko_post_body("<a href=\"x/1\">&gt;&gt;1</a>", None, LinkDetection::Strict);
    assert_eq!(links_of(&unresolved), [(">>1", Some(1), None)]);
  }

  #[test]
  fn web_links_follow_the_detection_mode() {
    let text = "見てhttp://a.example/x?y=1&z, (https://b.example/p) ttp://c.example \
                tps://d.example/ xhttp://e.example www.f.example/g. h.example 1.5 e.g. a@b.com \
                //i.imgurl/asdfasdf ///none";
    assert!(web_texts(text, LinkDetection::None).is_empty());
    let strict = [
      (
        "http://a.example/x?y=1&z",
        "http://a.example/x?y=1&z".to_string(),
      ),
      ("https://b.example/p", "https://b.example/p".to_string()),
    ];
    assert_eq!(web_texts(text, LinkDetection::Strict), strict);
    let lenient = [
      strict[0].clone(),
      strict[1].clone(),
      ("ttp://c.example", "http://c.example/".to_string()),
      ("tps://d.example/", "https://d.example/".to_string()),
      (
        "//i.imgurl/asdfasdf",
        "https://i.imgurl/asdfasdf".to_string(),
      ),
    ];
    assert_eq!(web_texts(text, LinkDetection::Lenient), lenient);
    let loose = [
      strict[0].clone(),
      strict[1].clone(),
      ("ttp://c.example", "http://c.example/".to_string()),
      ("tps://d.example/", "https://d.example/".to_string()),
      ("www.f.example/g", "http://www.f.example/g".to_string()),
      ("h.example", "http://h.example/".to_string()),
      (
        "//i.imgurl/asdfasdf",
        "https://i.imgurl/asdfasdf".to_string(),
      ),
    ];
    assert_eq!(web_texts(text, LinkDetection::Loose), loose);
  }

  #[test]
  fn lenient_links_fill_in_https_for_a_truncated_prefix() {
    let text =
      "s://i.imgur.com/NbApqju.jpeg ://a.example/x //b.example/y /c.example/z p://d.example";
    assert!(web_texts(text, LinkDetection::None).is_empty());
    assert!(web_texts(text, LinkDetection::Strict).is_empty());
    let lenient = [
      (
        "s://i.imgur.com/NbApqju.jpeg",
        "https://i.imgur.com/NbApqju.jpeg".to_string(),
      ),
      ("://a.example/x", "https://a.example/x".to_string()),
      ("//b.example/y", "https://b.example/y".to_string()),
      ("/c.example/z", "https://c.example/z".to_string()),
      ("p://d.example", "http://d.example/".to_string()),
    ];
    assert_eq!(web_texts(text, LinkDetection::Lenient), lenient);
    assert_eq!(web_texts(text, LinkDetection::Loose), lenient);
    assert_eq!(
      web_texts("/example.com", LinkDetection::Lenient),
      [("/example.com", "https://example.com/".to_string())]
    );
  }

  #[test]
  fn picture_links_without_a_scheme_are_links_in_every_mode_but_none() {
    let text = "i.imgur.com/PltrtVI and example.com/page";
    let picture = [(
      "i.imgur.com/PltrtVI",
      "http://i.imgur.com/PltrtVI".to_string(),
    )];
    assert!(web_texts(text, LinkDetection::None).is_empty());
    assert_eq!(web_texts(text, LinkDetection::Strict), picture);
    assert_eq!(web_texts(text, LinkDetection::Lenient), picture);
    let loose = [
      picture[0].clone(),
      ("example.com/page", "http://example.com/page".to_string()),
    ];
    assert_eq!(web_texts(text, LinkDetection::Loose), loose);
  }

  #[test]
  fn web_links_sit_beside_post_anchors() {
    let body = parse_giko_post_body(
      " &gt;&gt;2 http://a.example/x <br> <a href=\"https://b.example\">here</a> ",
      None,
      LinkDetection::Strict,
    );
    assert_eq!(body.text, ">>2 http://a.example/x\nhere https://b.example");
    assert_eq!(
      links_of(&body),
      [
        (">>2", Some(2), None),
        ("http://a.example/x", None, Some("http://a.example/x")),
        ("https://b.example", None, Some("https://b.example/")),
      ]
    );
  }

  #[test]
  fn post_anchors_point_at_positions() {
    let text = giko_body_text(" &gt;&gt;12 <br> see >>3, >>>4 and >> 5 or >> ");
    assert_eq!(text, ">>12\nsee >>3, >>>4 and >> 5 or >>");
    let anchors: Vec<(Range<usize>, u64)> = post_anchors(&text).collect();
    assert_eq!(
      anchors
        .iter()
        .map(|(range, position)| (&text[range.clone()], *position))
        .collect::<Vec<(&str, u64)>>(),
      [(">>12", 12), (">>3", 3), (">>4", 4)]
    );
    assert!(post_anchors(">>99999999999999999999999").next().is_none());
  }

  #[test]
  fn giko_bodies_render_as_text() {
    let render = giko_body_text;
    assert_eq!(render("hello<br>world"), "hello\nworld");
    assert_eq!(render(" &lt;tag&gt; <br> next "), "<tag>\nnext");
    assert_eq!(render(" plain <br> lines "), "plain\nlines");
    assert_eq!(
      render("see <a href=\"https://example.com/a&amp;b\">here</a>"),
      "see here https://example.com/a&b"
    );
    assert_eq!(
      render("<a href=\"https://example.com\">https://example.com</a>"),
      "https://example.com"
    );
  }
}
