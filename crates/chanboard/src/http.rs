use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::io::Read;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use futures::AsyncReadExt as _;
use futures::channel::oneshot;
use gpui_kit::http_client::{AsyncBody, HttpClient, RedirectPolicy, Request, Response};
use kanichan::{BoardType, Error, Fetcher, Method};

use crate::app::{APP_NAME, APP_VERSION};

/// User agent for requests that are not board requests, unless the config sets another.
pub(crate) const USER_AGENT_DEFAULT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

/// Requests sent at once. Board requests start before other requests that are waiting.
const MAX_IN_FLIGHT: usize = 4;

/// Longest wait for a connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Longest wait for a response, and then for each part of its body.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Longest time for a whole request of the GPUI client, whose responses are read into memory.
const BUFFERED_TIMEOUT: Duration = Duration::from_secs(30);

/// User agent a request is sent with.
#[derive(Clone)]
pub(crate) struct UserAgent(pub(crate) String);

/// The HTTP client installed on the GPUI app. Its requests wait in the shared queue.
#[derive(Clone)]
pub(crate) struct AppFetcher {
  inner: Arc<dyn HttpClient>,
}

impl AppFetcher {
  fn new(inner: Arc<dyn HttpClient>) -> Self {
    Self { inner }
  }

  pub(crate) fn installed() -> Arc<dyn HttpClient> {
    client().clone()
  }
}

fn client() -> &'static Arc<AppFetcher> {
  static CLIENT: OnceLock<Arc<AppFetcher>> = OnceLock::new();
  CLIENT.get_or_init(|| Arc::new(AppFetcher::new(ReqwestHttp::instance().clone())))
}

impl HttpClient for AppFetcher {
  fn user_agent(&self) -> Option<&gpui_kit::http_client::http::HeaderValue> {
    self.inner.user_agent()
  }

  fn proxy(&self) -> Option<&gpui_kit::http_client::Url> {
    self.inner.proxy()
  }

  fn send(
    &self,
    mut req: Request<AsyncBody>,
  ) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = anyhow::Result<Response<AsyncBody>>> + Send>,
  > {
    let user_agent = req
      .extensions()
      .get::<UserAgent>()
      .map(|user_agent| user_agent.0.clone())
      .unwrap_or_else(|| USER_AGENT_DEFAULT.to_string());
    if let Ok(value) = gpui_kit::http_client::http::HeaderValue::from_str(&user_agent) {
      req
        .headers_mut()
        .insert(gpui_kit::http_client::http::header::USER_AGENT, value);
    }
    let inner = self.inner.clone();
    Box::pin(async move {
      let _permit = RequestQueue::acquire(request_queue(), false).await;
      inner.send(req).await
    })
  }
}

/// The queue that [`BoardFetcher`] and [`AppFetcher`] share, so board requests from the board store
/// and image requests from the GPUI client compete for the same places.
fn request_queue() -> &'static Arc<RequestQueue> {
  static QUEUE: OnceLock<Arc<RequestQueue>> = OnceLock::new();
  QUEUE.get_or_init(|| Arc::new(RequestQueue::default()))
}

/// Starts waiting requests, board requests first and then in arrival order, while fewer than
/// [`MAX_IN_FLIGHT`] run.
#[derive(Default)]
struct RequestQueue {
  state: Mutex<QueueState>,
}

#[derive(Default)]
struct QueueState {
  waiting: BinaryHeap<(bool, Reverse<u64>)>,
  senders: HashMap<u64, oneshot::Sender<()>>,
  next: u64,
  in_flight: usize,
}

/// Holds a place among the running requests until dropped.
struct Permit(&'static Arc<RequestQueue>);

impl RequestQueue {
  fn state(&self) -> MutexGuard<'_, QueueState> {
    self
      .state
      .lock()
      .unwrap_or_else(|poisoned| poisoned.into_inner())
  }

  async fn acquire(queue: &'static Arc<Self>, board: bool) -> Permit {
    let (ticket, mut receiver) = {
      let mut state = queue.state();
      Self::start_waiting(&mut state);
      if state.in_flight < MAX_IN_FLIGHT && state.waiting.is_empty() {
        state.in_flight += 1;
        return Permit(queue);
      }
      let ticket = state.next;
      state.next += 1;
      let (sender, receiver) = oneshot::channel();
      state.waiting.push((board, Reverse(ticket)));
      state.senders.insert(ticket, sender);
      (ticket, receiver)
    };
    // Dropped while waiting, the request leaves the queue. Dropped after it was started, the
    // started place is released.
    let mut waiting = Waiting {
      queue,
      ticket,
      started: false,
    };
    let _ = (&mut receiver).await;
    waiting.started = true;
    Permit(queue)
  }

  fn release(&self) {
    let mut state = self.state();
    state.in_flight = state.in_flight.saturating_sub(1);
    Self::start_waiting(&mut state);
  }

  fn start_waiting(state: &mut QueueState) {
    while state.in_flight < MAX_IN_FLIGHT
      && let Some((_, Reverse(ticket))) = state.waiting.pop()
    {
      if let Some(sender) = state.senders.remove(&ticket)
        && sender.send(()).is_ok()
      {
        state.in_flight += 1;
      }
    }
  }
}

impl Drop for Permit {
  fn drop(&mut self) {
    self.0.release();
  }
}

struct Waiting {
  queue: &'static Arc<RequestQueue>,
  ticket: u64,
  started: bool,
}

impl Drop for Waiting {
  fn drop(&mut self) {
    if self.started {
      return;
    }
    let mut state = self.queue.state();
    if state.senders.remove(&self.ticket).is_none() {
      // Already started: the place was counted, so give it back.
      drop(state);
      self.queue.release();
    }
  }
}

/// Board fetcher for boards of one type. Its requests carry that type's user agent and wait in the
/// same queue as those of [`AppFetcher`], ahead of them.
#[derive(Clone)]
pub(crate) struct BoardFetcher {
  board_type: BoardType,
}

impl BoardFetcher {
  pub(crate) fn new(board_type: BoardType) -> Self {
    Self { board_type }
  }
}

impl Fetcher for BoardFetcher {
  type Res = BoardResponse;

  async fn fetch(
    &self,
    method: Method,
    url: &str,
    follow_redirects: bool,
    headers: Option<impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)> + Send>,
    body: Option<impl Read + Send>,
  ) -> Result<BoardResponse, Error> {
    let client = ReqwestHttp::instance().client(if follow_redirects {
      &RedirectPolicy::FollowAll
    } else {
      &RedirectPolicy::NoFollow
    });
    let request = match method {
      Method::Get => client.get(url),
      Method::Post => client.post(url),
    }
    .header(
      reqwest::header::USER_AGENT,
      self.board_type.user_agent().as_ref(),
    );
    let mut request = headers
      .into_iter()
      .flatten()
      .fold(request, |request, (name, value)| {
        request.header(name.as_ref(), value.as_ref())
      });
    if let Some(mut body) = body {
      let mut bytes = Vec::new();
      body.read_to_end(&mut bytes)?;
      request = request.body(bytes);
    }
    let permit = RequestQueue::acquire(request_queue(), true).await;
    let response = runtime()
      .spawn(async move { request.send().await })
      .await
      .map_err(|err| Error::Fetch(format!("http task failed: {err}")))?
      .inspect_err(|err| {
        eprintln!("{:?}", err);
      })
      .map_err(|err| Error::Fetch(err.to_string()))?;
    Ok(BoardResponse {
      response,
      _permit: permit,
    })
  }
}

/// Response of a [`BoardFetcher`], read from the network as its chunks are taken. It keeps its
/// place among the running requests until dropped.
pub(crate) struct BoardResponse {
  response: reqwest::Response,
  _permit: Permit,
}

impl kanichan::Response for BoardResponse {
  fn status(&self) -> u16 {
    self.response.status().as_u16()
  }

  fn headers(&self) -> impl Iterator<Item = (&str, &str)> {
    self
      .response
      .headers()
      .iter()
      .filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?)))
  }

  async fn chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
    next_chunk(&mut self.response)
      .await
      .map_err(|err| Error::Fetch(err.to_string()))
  }
}

async fn next_chunk(response: &mut reqwest::Response) -> reqwest::Result<Option<Vec<u8>>> {
  let mut chunk = std::pin::pin!(response.chunk());
  // The caller may be on a GPUI executor, and the read timeout needs the tokio runtime.
  std::future::poll_fn(|cx| {
    let _guard = runtime().enter();
    chunk.as_mut().poll(cx)
  })
  .await
  .map(|chunk| chunk.map(|chunk| chunk.to_vec()))
}

struct ReqwestHttp {
  stop_redirects: reqwest::Client,
  follow_redirects: reqwest::Client,
  user_agent: gpui_kit::http_client::http::HeaderValue,
}

impl ReqwestHttp {
  fn instance() -> &'static Arc<ReqwestHttp> {
    static CLIENT: OnceLock<Arc<ReqwestHttp>> = OnceLock::new();
    CLIENT.get_or_init(|| {
      let runtime = runtime();
      let _guard = runtime.enter();
      Arc::new(ReqwestHttp::new(READ_TIMEOUT))
    })
  }

  fn new(read_timeout: Duration) -> Self {
    let user_agent = gpui_kit::http_client::http::HeaderValue::from_str(&format!(
      "Monazilla/1.00 {APP_NAME}/{APP_VERSION}"
    ))
    .expect("user agent");
    let base = || {
      reqwest::Client::builder()
        .user_agent(user_agent.clone())
        .gzip(true)
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(read_timeout)
    };
    let stop_redirects = base()
      .redirect(reqwest::redirect::Policy::custom(|attempt| attempt.stop()))
      .build()
      .expect("http client");
    let follow_redirects = base().build().expect("http client");
    Self {
      stop_redirects,
      follow_redirects,
      user_agent,
    }
  }

  fn client(&self, policy: &RedirectPolicy) -> &reqwest::Client {
    match policy {
      RedirectPolicy::NoFollow => &self.stop_redirects,
      RedirectPolicy::FollowLimit(_) | RedirectPolicy::FollowAll => &self.follow_redirects,
    }
  }
}

fn runtime() -> tokio::runtime::Handle {
  static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
  use crate::APP_NAME;
  let thread_name = format!("{APP_NAME} HTTP Client Thread");
  RUNTIME
    .get_or_init(|| {
      tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .thread_name(thread_name)
        .build()
        .expect("http runtime")
    })
    .handle()
    .clone()
}

impl HttpClient for ReqwestHttp {
  fn user_agent(&self) -> Option<&gpui_kit::http_client::http::HeaderValue> {
    Some(&self.user_agent)
  }

  fn proxy(&self) -> Option<&gpui_kit::http_client::Url> {
    None
  }

  fn send(
    &self,
    req: Request<AsyncBody>,
  ) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = anyhow::Result<Response<AsyncBody>>> + Send>,
  > {
    let (parts, mut body) = req.into_parts();
    let policy = parts
      .extensions
      .get::<RedirectPolicy>()
      .cloned()
      .unwrap_or(RedirectPolicy::NoFollow);
    let request = self
      .client(&policy)
      .clone()
      .request(parts.method, parts.uri.to_string())
      .headers(parts.headers)
      .timeout(BUFFERED_TIMEOUT);
    let handle = runtime();
    Box::pin(async move {
      let mut bytes = Vec::new();
      body.read_to_end(&mut bytes).await?;
      let request = if bytes.is_empty() {
        request
      } else {
        request.body(bytes)
      };
      let (status, headers, bytes) = handle
        .spawn(async move {
          let response = request.send().await?;
          let status = response.status().as_u16();
          let headers = response.headers().clone();
          let bytes = response.bytes().await?;
          Ok::<_, reqwest::Error>((status, headers, bytes))
        })
        .await
        .map_err(|err| anyhow::anyhow!("http task failed: {err}"))?
        .map_err(|err| anyhow::anyhow!(err))?;
      let mut builder = Response::builder().status(status);
      *builder.headers_mut().expect("response headers") = headers;
      builder
        .body(AsyncBody::from(bytes.to_vec()))
        .map_err(|err| anyhow::anyhow!(err))
    })
  }
}

#[cfg(test)]
mod tests {
  use std::io::{BufRead as _, BufReader, Write as _};
  use std::net::TcpListener;

  use kanichan::Response as _;

  use super::*;

  #[test]
  fn fetch_sends_the_request_and_streams_the_response() {
    let (sender, receiver) = std::sync::mpsc::channel();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/test/bbs.cgi", listener.local_addr().unwrap());
    // Answers one request, the second half of the body only when told to. Returns the head of the
    // request, in lower case, and its body.
    let server = std::thread::spawn(move || {
      let mut stream = BufReader::new(listener.accept().unwrap().0);
      let mut head = String::new();
      while !head.ends_with("\r\n\r\n") {
        assert_ne!(stream.read_line(&mut head).unwrap(), 0);
      }
      let head = head.to_ascii_lowercase();
      let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .map_or(0, |length| length.parse().unwrap());
      let mut body = vec![0; length];
      stream.read_exact(&mut body).unwrap();
      stream
        .get_mut()
        .write_all(
          b"HTTP/1.1 200 OK\r\nX-Reply: yes\r\nContent-Length: 4\r\nConnection: close\r\n\r\nab",
        )
        .unwrap();
      receiver.recv().unwrap();
      stream.get_mut().write_all(b"cd").unwrap();
      (head, body)
    });

    let fetcher = BoardFetcher::new(BoardType::Giko);
    let mut response = futures::executor::block_on(fetcher.fetch(
      Method::Post,
      &url,
      false,
      Some([("X-Test", "one")]),
      Some(&b"key=value"[..]),
    ))
    .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.header("x-reply"), Some("yes"));
    assert_eq!(
      futures::executor::block_on(response.chunk()).unwrap(),
      Some(b"ab".to_vec())
    );
    assert_eq!(request_queue().state().in_flight, 1);
    sender.send(()).unwrap();
    assert_eq!(
      futures::executor::block_on(response.bytes()).unwrap(),
      b"cd"
    );
    assert_eq!(request_queue().state().in_flight, 0);

    let (head, body) = server.join().unwrap();
    assert!(
      head.starts_with("post /test/bbs.cgi http/1.1\r\n"),
      "{head}"
    );
    assert!(head.contains("\r\nx-test: one\r\n"), "{head}");
    let user_agent = BoardType::Giko.user_agent().to_ascii_lowercase();
    assert_eq!(head.matches("user-agent:").count(), 1, "{head}");
    assert!(
      head.contains(&format!("\r\nuser-agent: {user_agent}\r\n")),
      "{head}"
    );
    assert_eq!(body, b"key=value");
  }

  #[test]
  fn a_slow_body_is_read_and_a_stalled_one_times_out() {
    const READ_TIMEOUT: Duration = Duration::from_millis(500);
    const PARTS: usize = 8;
    let (sender, receiver) = std::sync::mpsc::channel::<()>();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    // Sends all but the last byte, slowly, and then keeps the connection open.
    let server = std::thread::spawn(move || {
      let mut stream = BufReader::new(listener.accept().unwrap().0);
      let mut head = String::new();
      while !head.ends_with("\r\n\r\n") {
        assert_ne!(stream.read_line(&mut head).unwrap(), 0);
      }
      let stream = stream.get_mut();
      write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        PARTS + 1
      )
      .unwrap();
      for _ in 0..PARTS {
        std::thread::sleep(Duration::from_millis(100));
        stream.write_all(b"a").unwrap();
      }
      receiver.recv().unwrap();
    });

    let request = {
      let _guard = runtime().enter();
      ReqwestHttp::new(READ_TIMEOUT).stop_redirects.get(url)
    };
    let started = std::time::Instant::now();
    let mut response =
      futures::executor::block_on(runtime().spawn(async move { request.send().await }))
        .unwrap()
        .unwrap();
    let mut size = 0;
    while size < PARTS {
      let chunk = futures::executor::block_on(next_chunk(&mut response)).unwrap();
      size += chunk.expect("more of the body").len();
    }
    assert!(started.elapsed() > READ_TIMEOUT);
    let err = futures::executor::block_on(next_chunk(&mut response)).unwrap_err();
    assert!(err.is_timeout(), "{err:?}");

    sender.send(()).unwrap();
    server.join().unwrap();
  }
}
