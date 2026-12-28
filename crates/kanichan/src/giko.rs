use std::borrow::Cow;
use std::cell::RefCell;

use encoding_rs::SHIFT_JIS;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{
  BufferQueue, EndTag, StartTag, Tag, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::{Offset, TimeZone};

use super::{
  AttrsExt, Board, Error, Fetcher, Method, NO_BODY, NO_HEADERS, Post, Response, Thread, UNSET_ID,
  Validators, now,
};

/// Fetches the threads and the validators of the list, or `None` when the list still matches
/// `validators`.
pub(crate) async fn fetch_threads<B: AttrsExt, T: AttrsExt>(
  fetcher: &impl Fetcher,
  board: &Board<B>,
  validators: &Validators,
) -> Result<Option<(Vec<Thread<T>>, Validators)>, Error> {
  let url = subject_url(board)?;
  let headers = validators.headers();
  let is_conditional = !headers.is_empty();
  let response = fetcher
    .fetch(Method::Get, &url, false, Some(headers), NO_BODY)
    .await?;
  let status = response.status();
  let fetched_at = now()?;
  if status == 304 && is_conditional {
    return Ok(None);
  }
  if status == 404 {
    return Err(Error::BoardNotFound);
  }
  if status != 200 {
    return Err(Error::Unknown(format!("subject.txt HTTP {status}")));
  }
  let validators = Validators::from_response(&response);
  let threads = threads_from_subject(board, &response.bytes().await?, fetched_at)?;
  Ok(Some((threads, validators)))
}

pub(crate) struct FetchedPosts<P: AttrsExt> {
  pub(crate) posts: Vec<Post<P>>,
  pub(crate) is_archived: bool,
  /// Validators of the live dat. Empty for an archived one.
  pub(crate) validators: Validators,
}

/// Fetches the posts, or `None` when the live dat still matches `validators`.
pub(crate) async fn fetch_posts<B: AttrsExt, T: AttrsExt, P: AttrsExt>(
  fetcher: &impl Fetcher,
  board: &Board<B>,
  thread: &Thread<T>,
  validators: &Validators,
) -> Result<Option<FetchedPosts<P>>, Error> {
  let url = dat_url(board, thread)?;
  println!("giko::fetch_posts url: {url}");
  let headers = validators.headers();
  let is_conditional = !headers.is_empty();
  let response = fetcher
    .fetch(Method::Get, &url, false, Some(headers), NO_BODY)
    .await?;
  let status = response.status();
  let fetched_at = now()?;
  if status == 200 {
    let validators = Validators::from_response(&response);
    return Ok(Some(FetchedPosts {
      posts: posts_from_dat(board, thread, &response.bytes().await?, fetched_at)?,
      is_archived: false,
      validators,
    }));
  }
  if status == 304 && is_conditional {
    return Ok(None);
  }
  if !is_missing(status) {
    return Err(Error::Unknown(format!("dat HTTP {status}")));
  }
  let Some(archive) = oyster_url(board, thread) else {
    return Err(Error::ThreadNotFound);
  };
  println!("giko::fetch_posts archive: {archive}");
  // A fetcher may limit the open responses, so this one must not wait for the next.
  drop(response);
  let (status, body) = get_bytes(fetcher, &archive).await?;
  if status == 200 {
    // DAT落ち: the live dat is gone and the posts come from oyster.
    return Ok(Some(FetchedPosts {
      posts: posts_from_dat(board, thread, &body, fetched_at)?,
      is_archived: true,
      validators: Validators::default(),
    }));
  }
  if is_missing(status) {
    Err(Error::ThreadNotFound)
  } else {
    Err(Error::Unknown(format!("dat HTTP {status}")))
  }
}

fn subject_url<T: AttrsExt>(board: &Board<T>) -> Result<String, Error> {
  Ok(format!("{}/subject.txt", board_root(board)?))
}

fn dat_url<B: AttrsExt, T: AttrsExt>(
  board: &Board<B>,
  thread: &Thread<T>,
) -> Result<String, Error> {
  Ok(format!(
    "{}/dat/{}.dat",
    board_root(board)?,
    segment(thread.key())?
  ))
}

fn oyster_url<B: AttrsExt, T: AttrsExt>(board: &Board<B>, thread: &Thread<T>) -> Option<String> {
  let key = thread.key();
  let prefix = key.get(..4)?;
  if !prefix.bytes().all(|byte| byte.is_ascii_digit()) {
    return None;
  }
  let root = board_root(board).ok()?;
  let key = segment(key).ok()?;
  Some(format!("{root}/oyster/{prefix}/{key}.dat"))
}

pub(crate) fn board_url<T: AttrsExt>(board: &Board<T>) -> Result<String, Error> {
  Ok(format!("{}/", board_root(board)?))
}

pub(crate) fn thread_url<B: AttrsExt, T: AttrsExt>(
  board: &Board<B>,
  thread: &Thread<T>,
) -> Result<String, Error> {
  let server = board
    .server()
    .ok_or_else(|| Error::Unknown("board server is missing".to_string()))?;
  Ok(format!(
    "{}/test/read.cgi/{}/{}/",
    origin(server)?,
    segment(board.key())?,
    segment(thread.key())?
  ))
}

fn board_root<T: AttrsExt>(board: &Board<T>) -> Result<String, Error> {
  let server = board
    .server()
    .ok_or_else(|| Error::Unknown("board server is missing".to_string()))?;
  Ok(format!("{}/{}", origin(server)?, segment(board.key())?))
}

/// A bare host is `https`. An `http://` or `https://` prefix selects that scheme.
fn origin(server: &str) -> Result<String, Error> {
  let server = server.trim();
  let (scheme, host) = if let Some(host) = server.strip_prefix("https://") {
    ("https", host)
  } else if let Some(host) = server.strip_prefix("http://") {
    ("http", host)
  } else {
    ("https", server)
  };
  Ok(format!(
    "{scheme}://{}",
    segment(host.trim_end_matches('/'))?
  ))
}

fn segment(value: &str) -> Result<&str, Error> {
  let value = value.trim();
  if value.is_empty() || value == "." || value == ".." || value.contains(['/', '\\', '\0', ' ']) {
    return Err(Error::Unknown(format!("invalid url segment: {value}")));
  }
  Ok(value)
}

fn is_missing(status: u16) -> bool {
  matches!(status, 301 | 302 | 303 | 307 | 308 | 404)
}

async fn get_bytes(fetcher: &impl Fetcher, url: &str) -> Result<(u16, Vec<u8>), Error> {
  let response = fetcher
    .fetch(Method::Get, url, false, NO_HEADERS, NO_BODY)
    .await?;
  let status = response.status();
  Ok((status, response.bytes().await?))
}

fn threads_from_subject<B: AttrsExt, T: AttrsExt>(
  board: &Board<B>,
  bytes: &[u8],
  fetched_at: i64,
) -> Result<Vec<Thread<T>>, Error> {
  if !looks_like_subject(bytes) {
    return Err(Error::Unknown(
      "response was not a subject.txt file".to_string(),
    ));
  }
  let (text, _, _) = SHIFT_JIS.decode(bytes);
  let mut threads = Vec::new();
  for line in text.split('\n') {
    let line = line.trim_end_matches('\r').trim();
    if line.is_empty() {
      continue;
    }
    if let Some(thread) = thread_from_line(board, line, fetched_at)? {
      threads.push(thread);
    }
  }
  Ok(threads)
}

fn thread_from_line<B: AttrsExt, T: AttrsExt>(
  board: &Board<B>,
  line: &str,
  fetched_at: i64,
) -> Result<Option<Thread<T>>, Error> {
  let Some((file, title)) = line.split_once("<>") else {
    return Ok(None);
  };
  let Some(file) = file.strip_suffix(".dat") else {
    return Ok(None);
  };
  let Ok(key) = segment(file) else {
    return Ok(None);
  };
  let created_at = thread_created_at(key)?;
  let (title, post_count) = split_count(title);
  Ok(Some(Thread::new(
    board.board_set_id(),
    board.board_type(),
    board.id(),
    UNSET_ID,
    key.to_string(),
    text_field(title),
    created_at,
    fetched_at,
    post_count,
    None,
    None,
    0.0,
    false,
    false,
    None,
  )))
}

/// Subject keys are unix seconds. Stored thread time is milliseconds.
fn thread_created_at(key: &str) -> Result<i64, Error> {
  let secs = key
    .parse::<i64>()
    .map_err(|_| Error::Unknown(format!("unparseable thread time: {key}")))?;
  secs
    .checked_mul(1000)
    .ok_or_else(|| Error::Unknown(format!("unparseable thread time: {key}")))
}

fn looks_like_subject(body: &[u8]) -> bool {
  body.is_empty() || body.windows(5).any(|window| window == b".dat<")
}

/// The trailing ` (123)` is the response count. A title without it has no count.
fn split_count(title: &str) -> (String, Option<u64>) {
  let trimmed = title.trim_end();
  if let Some(open) = trimmed.rfind(" (")
    && let Some(number) = trimmed[open + 2..].strip_suffix(')')
    && !number.is_empty()
    && number.bytes().all(|byte| byte.is_ascii_digit())
    && let Ok(count) = number.parse()
  {
    return (trimmed[..open].trim_end().to_string(), Some(count));
  }
  (trimmed.to_string(), None)
}

fn posts_from_dat<B: AttrsExt, T: AttrsExt, P: AttrsExt>(
  board: &Board<B>,
  thread: &Thread<T>,
  bytes: &[u8],
  fetched_at: i64,
) -> Result<Vec<Post<P>>, Error> {
  if !looks_like_dat(bytes) {
    return Err(Error::Unknown("response was not a dat file".to_string()));
  }
  let (decoded, _, _) = SHIFT_JIS.decode(bytes);
  let text = unwrap_cdata(&decoded);
  let mut posts = Vec::new();
  for line in text.split('\n') {
    let line = line.trim_end_matches('\r');
    if line.is_empty() {
      continue;
    }
    if let Some(post) = post_from_line(board, thread, line, posts.len(), fetched_at) {
      posts.push(post);
    }
  }
  if posts.is_empty() {
    Err(Error::Unknown("dat contained no posts".to_string()))
  } else {
    Ok(posts)
  }
}

fn post_from_line<B: AttrsExt, T: AttrsExt, P: AttrsExt>(
  board: &Board<B>,
  thread: &Thread<T>,
  line: &str,
  index: usize,
  fetched_at: i64,
) -> Option<Post<P>> {
  let mut fields = line.splitn(5, "<>");
  let name = plain_field(fields.next()?);
  let mail = plain_field(fields.next()?);
  let date = plain_field(fields.next()?);
  let raw_body = fields.next()?;
  let title = fields.next().unwrap_or("");
  let created_at = post_date_unix_ms(&date);
  let is_deleted = post_is_deleted(&name, &mail, &plain_field(raw_body), created_at);
  let user_id = poster_id(&date);
  Some(Post::new(
    board.board_set_id(),
    board.board_type(),
    board.id(),
    thread.id(),
    UNSET_ID,
    u64::try_from(index + 1).unwrap_or(u64::MAX),
    text_field(title.to_string()),
    text_field(name),
    user_id,
    text_field(raw_body.to_string()),
    created_at,
    fetched_at,
    is_deleted,
    false,
    None,
  ))
}

fn text_field(value: String) -> Option<String> {
  if value.is_empty() { None } else { Some(value) }
}

/// Poster id carried in the dat date field, after `ID:`.
fn poster_id(date: &str) -> Option<String> {
  let token = date
    .split_whitespace()
    .find_map(|token| token.strip_prefix("ID:"))?;
  text_field(token.to_string())
}

fn post_is_deleted(name: &str, mail: &str, body: &str, created_at: Option<i64>) -> bool {
  created_at.is_none()
    && [name, mail, body]
      .iter()
      .all(|field| field.trim().is_empty() || field.trim() == "あぼーん")
    && body.trim() == "あぼーん"
}

fn looks_like_dat(body: &[u8]) -> bool {
  body.windows(2).any(|pair| pair == b"<>") && !response_is_markup(body)
}

fn response_is_markup(body: &[u8]) -> bool {
  let head = &body[..body.len().min(64)];
  let text = String::from_utf8_lossy(head);
  let text = text.trim_start().to_ascii_lowercase();
  text.starts_with("<!doctype") || text.starts_with("<html") || text.starts_with("<?xml")
}

fn plain_field(raw: &str) -> String {
  render_markup(raw)
}

fn unwrap_cdata(text: &str) -> Cow<'_, str> {
  let trimmed = text.trim_start();
  if !trimmed.starts_with("<?xml") && !trimmed.starts_with("<text") {
    return Cow::Borrowed(text);
  }
  if !trimmed.contains("<![CDATA[") {
    return Cow::Borrowed(text);
  }
  Cow::Owned(xml_text(trimmed))
}

fn xml_text(text: &str) -> String {
  feed(text, TextSink::default()).out.into_inner()
}

fn render_markup(input: &str) -> String {
  if !input.contains(['<', '&']) {
    return input.to_string();
  }
  let sink = feed(input, MarkupSink::default());
  sink.out.into_inner()
}

fn feed<S: TokenSink>(text: &str, sink: S) -> S {
  let input = BufferQueue::default();
  input.push_back(StrTendril::from(text));
  let tokenizer = Tokenizer::new(sink, TokenizerOpts::default());
  let _ = tokenizer.feed(&input);
  tokenizer.end();
  tokenizer.sink
}

#[derive(Default)]
struct TextSink {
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

#[derive(Default)]
struct MarkupSink {
  out: RefCell<String>,
  anchor: RefCell<Option<OpenAnchor>>,
}

struct OpenAnchor {
  href: String,
  start: usize,
  depth: u32,
}

impl MarkupSink {
  fn on_tag(&self, tag: &Tag) {
    if &*tag.name == "a" {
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
    let inner = out[open.start..].to_string();
    append_href(&mut out, &inner, &open.href);
  }
}

impl TokenSink for MarkupSink {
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

/// Unix epoch milliseconds. The clock is Japan time (UTC+9).
/// Empty, あぼーん, and invalid fields are `None`.
/// `YY` at or above 90 is the 1900s; anything lower is the 2000s.
fn post_date_unix_ms(field: &str) -> Option<i64> {
  let field = field.trim();
  if field.is_empty() || field == "あぼーん" {
    return None;
  }
  let (year_text, rest) = field.split_once('/')?;
  let (month_text, rest) = rest.split_once('/')?;
  let year = expand_year(year_text)?;
  let month = fixed_digits(month_text, 1, 12)?;
  let (day, rest) = take_fixed(rest, 1, 31)?;
  let (_weekday, rest) = take_weekday(rest)?;
  if !rest.starts_with(|ch: char| ch.is_whitespace()) {
    return None;
  }
  let (hour, minute, second, millis) = parse_clock(rest.trim_start())?;
  let date = Date::new(i16::try_from(year).ok()?, month as i8, day as i8).ok()?;
  let time = Time::new(
    hour as i8,
    minute as i8,
    second as i8,
    i32::try_from(millis).ok()? * 1_000_000,
  )
  .ok()?;
  let zoned = DateTime::from_parts(date, time)
    .to_zoned_datetime(TimeZone::fixed(Offset::constant(9)))
    .ok()?;
  Some(zoned.timestamp().as_millisecond())
}

fn expand_year(text: &str) -> Option<u16> {
  if !text.bytes().all(|byte| byte.is_ascii_digit()) {
    return None;
  }
  match text.len() {
    4 => text.parse().ok(),
    2 => {
      let year: u16 = text.parse().ok()?;
      Some(if year >= 90 { 1900 + year } else { 2000 + year })
    }
    _ => None,
  }
}

fn fixed_digits(text: &str, min: u8, max: u8) -> Option<u8> {
  if text.len() != 2 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
    return None;
  }
  let value: u8 = text.parse().ok()?;
  (min..=max).contains(&value).then_some(value)
}

fn take_fixed(input: &str, min: u8, max: u8) -> Option<(u8, &str)> {
  let (digits, rest) = input.split_at_checked(2)?;
  Some((fixed_digits(digits, min, max)?, rest))
}

fn take_weekday(input: &str) -> Option<(Option<char>, &str)> {
  let open = input.starts_with(['(', '（']);
  if !open {
    return Some((None, input));
  }
  let after = input.chars().next().map(|ch| ch.len_utf8())?;
  let rest = &input[after..];
  let close = rest.find([')', '）'])?;
  let mut marks = rest[..close].chars();
  let mark = marks.next()?;
  if marks.next().is_some() {
    return None;
  }
  let closer = rest[close..].chars().next()?.len_utf8();
  Some((Some(mark), &rest[close + closer..]))
}

fn parse_clock(input: &str) -> Option<(u8, u8, u8, u32)> {
  let (hour, rest) = take_fixed(input, 0, 23)?;
  let rest = rest.strip_prefix(':')?;
  let (minute, rest) = take_fixed(rest, 0, 59)?;
  if !rest.starts_with(':') {
    return Some((hour, minute, 0, 0));
  }
  let rest = &rest[1..];
  let (second, rest) = take_fixed(rest, 0, 59)?;
  let Some(rest) = rest.strip_prefix('.') else {
    return Some((hour, minute, second, 0));
  };
  let digits = rest.chars().take_while(|ch| ch.is_ascii_digit()).count();
  if digits == 0 {
    return None;
  }
  Some((hour, minute, second, fraction_millis(&rest[..digits])))
}

fn fraction_millis(digits: &str) -> u32 {
  let mut padded = digits.chars().take(3).collect::<String>();
  while padded.len() < 3 {
    padded.push('0');
  }
  padded.parse().unwrap_or(0)
}

#[cfg(test)]
mod tests {
  use std::collections::HashMap;
  use std::sync::Mutex;

  use super::*;
  use crate::test_support::{BytesResponse, ready};
  use crate::{BoardType, Empty};

  fn sjis(text: &str) -> Vec<u8> {
    SHIFT_JIS.encode(text).0.into_owned()
  }

  fn board(server: Option<&str>, key: &str) -> Board {
    Board::new(
      7,
      BoardType::Giko,
      8,
      key.into(),
      "board".to_string(),
      server.map(str::to_string),
      None,
      false,
      None,
    )
  }

  fn sample(key: &str) -> Thread {
    Thread::new(
      7,
      BoardType::Giko,
      8,
      9,
      key.into(),
      None,
      0,
      0,
      None,
      None,
      None,
      0.0,
      false,
      false,
      None,
    )
  }

  struct Routes {
    calls: Mutex<Vec<(bool, String)>>,
    map: HashMap<String, (u16, Vec<u8>)>,
  }

  impl Routes {
    fn new(routes: &[(&str, u16, Vec<u8>)]) -> Self {
      Self {
        calls: Mutex::new(Vec::new()),
        map: routes
          .iter()
          .map(|(url, status, body)| ((*url).to_string(), (*status, body.clone())))
          .collect(),
      }
    }

    fn calls(&self) -> Vec<(bool, String)> {
      self.calls.lock().expect("calls").clone()
    }
  }

  impl Fetcher for Routes {
    type Res = BytesResponse;

    async fn fetch(
      &self,
      _method: Method,
      url: &str,
      follow_redirects: bool,
      _headers: Option<impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)> + Send>,
      _body: Option<impl std::io::Read + Send>,
    ) -> Result<BytesResponse, Error> {
      self
        .calls
        .lock()
        .expect("calls")
        .push((follow_redirects, url.to_string()));
      self
        .map
        .get(url)
        .map(|(status, body)| BytesResponse::new(*status, body.clone()))
        .ok_or_else(|| Error::Fetch(format!("unexpected {url}")))
    }
  }

  /// Fetches without validators, which always gives threads or an error.
  fn threads_of(routes: &Routes, board: &Board) -> Result<Vec<Thread>, Error> {
    ready(fetch_threads(routes, board, &Validators::default()))
      .map(|fetched| fetched.expect("threads").0)
  }

  /// Fetches without validators, which always gives posts or an error.
  fn posts_of(routes: &Routes, board: &Board, thread: &Thread) -> Result<(Vec<Post>, bool), Error> {
    ready(fetch_posts(routes, board, thread, &Validators::default())).map(|fetched| {
      let fetched = fetched.expect("posts");
      (fetched.posts, fetched.is_archived)
    })
  }

  fn message(err: Error) -> String {
    match err {
      Error::Unknown(message) => message,
      other => panic!("expected an unknown error, got {other}"),
    }
  }

  /// Has no live dats, and refuses a request while an earlier response is open.
  struct OneAtATime(std::sync::Arc<()>);

  struct OpenResponse {
    response: BytesResponse,
    _open: std::sync::Arc<()>,
  }

  impl Response for OpenResponse {
    fn status(&self) -> u16 {
      self.response.status()
    }

    async fn chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
      self.response.chunk().await
    }
  }

  impl Fetcher for OneAtATime {
    type Res = OpenResponse;

    async fn fetch(
      &self,
      _method: Method,
      url: &str,
      _follow_redirects: bool,
      _headers: Option<impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)> + Send>,
      _body: Option<impl std::io::Read + Send>,
    ) -> Result<OpenResponse, Error> {
      assert_eq!(std::sync::Arc::strong_count(&self.0), 1, "{url}");
      let response = if url.contains("/oyster/") {
        BytesResponse::new(200, b"n<>m<>2020/01/01 12:00:00<>body<>title\n".to_vec())
      } else {
        BytesResponse::new(404, Vec::new())
      };
      Ok(OpenResponse {
        response,
        _open: self.0.clone(),
      })
    }
  }

  #[test]
  fn the_live_response_is_closed_before_the_archive_is_fetched() {
    let fetched = ready(fetch_posts::<_, _, Empty>(
      &OneAtATime(std::sync::Arc::new(())),
      &board(Some("example.com"), "news"),
      &sample("1577847600"),
      &Validators::default(),
    ));
    assert!(fetched.unwrap().unwrap().is_archived);
  }

  #[test]
  fn subject_bytes_become_threads() {
    let hosted = board(Some("kizuna.5ch.io"), "news");
    let bytes = sjis(
      "123.dat<>タイトル (bar) (42)\n999.dat<>plain\n../x.dat<>skip (1)\nskip this\n555.dat<>A &amp; <b>B</b> (3)\n",
    );
    let threads = threads_from_subject::<_, Empty>(&hosted, &bytes, 0).unwrap();
    assert_eq!(threads.len(), 3);
    assert_eq!(threads[0].board_set_id(), 7);
    assert_eq!(threads[0].board_id(), 8);
    assert_eq!(threads[0].id(), UNSET_ID);
    assert_eq!(threads[0].key(), "123");
    assert_eq!(threads[0].title(), Some("タイトル (bar)"));
    assert_eq!(threads[0].post_count(), Some(42));
    assert_eq!(threads[0].created_at(), 123_000);
    assert!(!threads[0].is_deleted());
    assert_eq!(threads[0].fetched_at(), 0);
    assert_eq!(threads[0].fetched_post_at(), None);
    assert_eq!(threads[0].fetched_post_count(), None);
    assert_eq!(threads[1].key(), "999");
    assert_eq!(threads[1].title(), Some("plain"));
    assert_eq!(threads[1].post_count(), None);
    assert_eq!(threads[1].created_at(), 999_000);
    assert_eq!(threads[2].title(), Some("A &amp; <b>B</b>"));
    assert_eq!(threads[2].post_count(), Some(3));
    assert!(
      threads_from_subject::<_, Empty>(&hosted, b"", 0)
        .unwrap()
        .is_empty()
    );
    let err = threads_from_subject::<_, Empty>(&hosted, &sjis("abc.dat<>named\n"), 0).unwrap_err();
    assert!(matches!(err, Error::Unknown(_)));
    let err = threads_from_subject::<_, Empty>(&hosted, b"<html>no threads</html>", 0).unwrap_err();
    assert!(matches!(err, Error::Unknown(_)));
  }

  #[test]
  fn urls_use_the_board_server_and_thread_key() {
    let hosted = board(Some("kizuna.5ch.io"), "news");
    let thread = sample("12345");
    assert_eq!(
      subject_url(&hosted).unwrap(),
      "https://kizuna.5ch.io/news/subject.txt"
    );
    assert_eq!(
      subject_url(&board(Some("http://127.0.0.1:9"), "news")).unwrap(),
      "http://127.0.0.1:9/news/subject.txt"
    );
    assert_eq!(
      dat_url(&hosted, &thread).unwrap(),
      "https://kizuna.5ch.io/news/dat/12345.dat"
    );
    assert_eq!(
      oyster_url(&hosted, &thread).as_deref(),
      Some("https://kizuna.5ch.io/news/oyster/1234/12345.dat")
    );
    assert!(oyster_url(&hosted, &sample("abc")).is_none());
    assert_eq!(board_url(&hosted).unwrap(), "https://kizuna.5ch.io/news/");
    assert_eq!(
      thread_url(&hosted, &thread).unwrap(),
      "https://kizuna.5ch.io/test/read.cgi/news/12345/"
    );
    assert!(subject_url(&board(Some("kizuna.5ch.io"), "../news")).is_err());
    assert!(dat_url(&hosted, &sample("../x")).is_err());
    assert!(subject_url(&board(None, "news")).is_err());
  }

  #[test]
  fn dat_bytes_become_posts() {
    let hosted = board(Some("kizuna.5ch.io"), "news");
    let thread = sample("1577847600");
    let bytes = sjis(
      "名前<>sage<>2020/01/01(水) 12:00:00.00 ID:abc BE:1<>hello<br>world<>タイトル\nあぼーん<>あぼーん<>あぼーん<>あぼーん<>\n",
    );
    let posts = posts_from_dat::<_, _, Empty>(&hosted, &thread, &bytes, 0).unwrap();
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[0].board_set_id(), 7);
    assert_eq!(posts[0].board_id(), 8);
    assert_eq!(posts[0].thread_id(), 9);
    assert_eq!(posts[0].id(), UNSET_ID);
    assert_eq!(posts[0].position(), 1);
    assert_eq!(posts[0].user_name(), Some("名前"));
    assert_eq!(posts[0].user_id(), Some("abc"));
    assert_eq!(posts[0].created_at(), Some(1_577_847_600_000));
    assert_eq!(posts[0].body(), Some("hello<br>world"));
    assert_eq!(posts[0].title(), Some("タイトル"));
    assert!(!posts[0].is_deleted());
    assert_eq!(posts[0].fetched_at(), 0);
    assert_eq!(posts[1].position(), 2);
    assert!(posts[1].is_deleted());
    assert_eq!(posts[1].created_at(), None);
    assert_eq!(posts[1].user_id(), None);
    assert_eq!(posts[1].title(), None);

    let padded = sjis("n<>m<>2020/01/01(水) 12:00<> &lt;tag&gt; <br> next <>\n");
    let posts = posts_from_dat::<_, _, Empty>(&hosted, &thread, &padded, 0).unwrap();
    assert_eq!(posts[0].body(), Some(" &lt;tag&gt; <br> next "));
    assert_eq!(posts[0].title(), None);

    let titled = sjis("n<>m<>2020/01/01(水) 12:00<>body<>A &amp; <b>B</b>\n");
    let posts = posts_from_dat::<_, _, Empty>(&hosted, &thread, &titled, 0).unwrap();
    assert_eq!(posts[0].title(), Some("A &amp; <b>B</b>"));

    let linked =
      sjis("n<>m<>2020/01/01(水) 12:00<>see <a href=\"https://example.com/a&amp;b\">here</a><>\n");
    let posts = posts_from_dat::<_, _, Empty>(&hosted, &thread, &linked, 0).unwrap();
    assert_eq!(
      posts[0].body(),
      Some("see <a href=\"https://example.com/a&amp;b\">here</a>")
    );

    let wrapped = sjis("<text><![CDATA[n<>m<>2020/01/01(水) 12:00:00<>inside<>]]></text>");
    let posts = posts_from_dat::<_, _, Empty>(&hosted, &thread, &wrapped, 0).unwrap();
    assert_eq!(posts[0].body(), Some("inside"));

    assert!(matches!(
      posts_from_dat::<_, _, Empty>(&hosted, &thread, b"<html><>nope</html>", 0).unwrap_err(),
      Error::Unknown(_)
    ));
    assert!(matches!(
      posts_from_dat::<_, _, Empty>(&hosted, &thread, b"\n", 0).unwrap_err(),
      Error::Unknown(_)
    ));
  }

  #[test]
  fn fetch_threads_reads_the_subject_and_stops_on_errors() {
    let hosted = board(Some("kizuna.5ch.io"), "news");
    let subject = "https://kizuna.5ch.io/news/subject.txt";
    let routes = Routes::new(&[(subject, 200, sjis("1577847600.dat<>タイトル (2)\n"))]);
    let threads = threads_of(&routes, &hosted).unwrap();
    assert_eq!(routes.calls(), vec![(false, subject.to_string())]);
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].key(), "1577847600");
    assert_eq!(threads[0].title(), Some("タイトル"));
    assert_eq!(threads[0].post_count(), Some(2));
    assert_eq!(threads[0].created_at(), 1_577_847_600_000);

    let routes = Routes::new(&[(subject, 200, Vec::new())]);
    assert!(threads_of(&routes, &hosted).unwrap().is_empty());

    let routes = Routes::new(&[(subject, 200, b"<html>no threads</html>".to_vec())]);
    assert_eq!(
      message(threads_of(&routes, &hosted).unwrap_err()),
      "response was not a subject.txt file"
    );

    let routes = Routes::new(&[(subject, 404, Vec::new())]);
    assert!(matches!(
      threads_of(&routes, &hosted).unwrap_err(),
      Error::BoardNotFound
    ));

    let routes = Routes::new(&[(subject, 500, Vec::new())]);
    assert_eq!(
      message(threads_of(&routes, &hosted).unwrap_err()),
      "subject.txt HTTP 500"
    );

    let stolen = "https://kizuna.5ch.io/stolen";
    let routes = Routes::new(&[
      (subject, 302, Vec::new()),
      (stolen, 200, sjis("1.dat<>followed (1)\n")),
    ]);
    assert_eq!(
      message(threads_of(&routes, &hosted).unwrap_err()),
      "subject.txt HTTP 302"
    );
    assert_eq!(routes.calls(), vec![(false, subject.to_string())]);

    let routes = Routes::new(&[]);
    assert!(matches!(
      threads_of(&routes, &board(None, "news")).unwrap_err(),
      Error::Unknown(_)
    ));
    assert!(routes.calls().is_empty());
    assert!(matches!(
      threads_of(&routes, &board(Some("bad/server"), "news")).unwrap_err(),
      Error::Unknown(_)
    ));
    assert!(routes.calls().is_empty());
  }

  #[test]
  fn fetch_posts_reads_the_dat_and_falls_back_to_oyster() {
    let origin = "https://kizuna.5ch.io";
    let hosted = board(Some("kizuna.5ch.io"), "news");
    let thread = sample("1577847600");
    let dat = format!("{origin}/news/dat/1577847600.dat");
    let oyster = format!("{origin}/news/oyster/1577/1577847600.dat");
    let body = sjis(
      "名前<>sage<>2020/01/01 12:00:00.00 ID:abc<>hello<br>world<>タイトル\nあぼーん<>あぼーん<>あぼーん<>あぼーん<>\n",
    );
    let routes = Routes::new(&[(&dat, 200, body)]);
    let (posts, archived) = posts_of(&routes, &hosted, &thread).unwrap();
    assert!(!archived);
    assert_eq!(routes.calls(), vec![(false, dat.clone())]);
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[0].user_name(), Some("名前"));
    assert_eq!(posts[0].user_id(), Some("abc"));
    assert_eq!(posts[0].created_at(), Some(1_577_847_600_000));
    assert_eq!(posts[0].body(), Some("hello<br>world"));
    assert_eq!(posts[0].title(), Some("タイトル"));
    assert!(posts[1].is_deleted());

    for status in [301_u16, 302, 303, 307, 308, 404] {
      let routes = Routes::new(&[
        (&dat, status, Vec::new()),
        (
          &oyster,
          200,
          b"name<>sage<>2020/01/01 12:00:00.00<>from archive<>title\n".to_vec(),
        ),
      ]);
      let (posts, archived) = posts_of(&routes, &hosted, &thread).unwrap();
      assert!(archived);
      assert_eq!(
        routes.calls(),
        vec![(false, dat.clone()), (false, oyster.clone())],
        "status {status}"
      );
      assert_eq!(posts[0].body(), Some("from archive"));
      assert_eq!(posts[0].title(), Some("title"));
    }

    let routes = Routes::new(&[
      (&dat, 500, Vec::new()),
      (
        &oyster,
        200,
        b"name<>m<>2020/01/01 12:00:00<>archive<>\n".to_vec(),
      ),
    ]);
    assert_eq!(
      message(posts_of(&routes, &hosted, &thread).unwrap_err()),
      "dat HTTP 500"
    );
    assert_eq!(routes.calls(), vec![(false, dat.clone())]);

    let plain = board(Some("kizuna.5ch.io"), "plain");
    let plain_dat = format!("{origin}/plain/dat/abc.dat");
    let routes = Routes::new(&[(&plain_dat, 404, Vec::new())]);
    assert!(matches!(
      posts_of(&routes, &plain, &sample("abc")).unwrap_err(),
      Error::ThreadNotFound
    ));
    assert_eq!(routes.calls(), vec![(false, plain_dat)]);

    let archived = board(Some("kizuna.5ch.io"), "archived");
    let archived_dat = format!("{origin}/archived/dat/1577847600.dat");
    let archived_oyster = format!("{origin}/archived/oyster/1577/1577847600.dat");
    let routes = Routes::new(&[
      (&archived_dat, 404, Vec::new()),
      (&archived_oyster, 404, Vec::new()),
    ]);
    assert!(matches!(
      posts_of(&routes, &archived, &thread).unwrap_err(),
      Error::ThreadNotFound
    ));

    let gone = board(Some("kizuna.5ch.io"), "gone");
    let gone_dat = format!("{origin}/gone/dat/1577847600.dat");
    let gone_oyster = format!("{origin}/gone/oyster/1577/1577847600.dat");
    let routes = Routes::new(&[
      (&gone_dat, 404, Vec::new()),
      (&gone_oyster, 503, Vec::new()),
    ]);
    assert_eq!(
      message(posts_of(&routes, &gone, &thread).unwrap_err()),
      "dat HTTP 503"
    );

    let html = board(Some("kizuna.5ch.io"), "html");
    let html_dat = format!("{origin}/html/dat/1577847600.dat");
    let html_oyster = format!("{origin}/html/oyster/1577/1577847600.dat");
    let routes = Routes::new(&[
      (&html_dat, 404, Vec::new()),
      (&html_oyster, 200, b"<html><>not a dat</html>".to_vec()),
    ]);
    assert_eq!(
      message(posts_of(&routes, &html, &thread).unwrap_err()),
      "response was not a dat file"
    );

    let direct = board(Some("kizuna.5ch.io"), "direct");
    let direct_dat = format!("{origin}/direct/dat/1577847600.dat");
    let routes = Routes::new(&[(&direct_dat, 200, b"<!doctype html>".to_vec())]);
    assert_eq!(
      message(posts_of(&routes, &direct, &thread).unwrap_err()),
      "response was not a dat file"
    );

    let routes = Routes::new(&[]);
    assert!(matches!(
      posts_of(&routes, &hosted, &sample("../x")).unwrap_err(),
      Error::Unknown(_)
    ));
    assert!(matches!(
      posts_of(&routes, &board(None, "news"), &thread).unwrap_err(),
      Error::Unknown(_)
    ));
    assert!(routes.calls().is_empty());
  }
}
