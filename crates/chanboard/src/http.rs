use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use futures::channel::oneshot;
use gpui_kit::http_client::{
  AsyncBody, HttpClient, HttpRequestExt, RedirectPolicy, Request, Response,
};
use kanichan::{BoardType, BytesResponse, Error, Fetcher};

use crate::app::{APP_NAME, APP_VERSION};

/// User agent for requests that are not board requests, unless the config sets another.
pub(crate) const USER_AGENT_DEFAULT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

/// Requests sent at once. Board requests start before other requests that are waiting.
const MAX_IN_FLIGHT: usize = 4;

/// Marks a request made for `kanichan::Fetcher`, with the board type it is for.
#[derive(Clone, Copy)]
struct BoardRequest(BoardType);

/// User agent a request is sent with.
#[derive(Clone)]
pub(crate) struct UserAgent(pub(crate) String);

/// Marks a request that has already waited its turn, so a nested client does not queue it again.
#[derive(Clone, Copy)]
struct Queued;

/// Board HTTP backed by the client installed on the GPUI app.
#[derive(Clone)]
pub(crate) struct AppFetcher {
  inner: Arc<dyn HttpClient>,
}

impl AppFetcher {
  pub(crate) fn new(inner: Arc<dyn HttpClient>) -> Self {
    Self { inner }
  }

  pub(crate) fn installed() -> Arc<dyn HttpClient> {
    client().clone()
  }
}

fn client() -> &'static Arc<AppFetcher> {
  static CLIENT: OnceLock<Arc<AppFetcher>> = OnceLock::new();
  CLIENT.get_or_init(|| Arc::new(AppFetcher::new(ReqwestHttp::instance())))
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
    if req.extensions().get::<Queued>().is_some() {
      return self.inner.send(req);
    }
    let board = req.extensions().get::<BoardRequest>().is_some();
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
    req.extensions_mut().insert(Queued);
    let inner = self.inner.clone();
    Box::pin(async move {
      let _permit = RequestQueue::acquire(request_queue(), board).await;
      inner.send(req).await
    })
  }
}

/// The queue every `AppFetcher` shares, so board requests from the board store and image
/// requests from the GPUI client compete for the same places.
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

/// Board fetcher for boards of one type. Its requests carry that type's user agent and go
/// through the shared [`AppFetcher`].
#[derive(Clone)]
pub(crate) struct BoardFetcher {
  client: AppFetcher,
  board_type: BoardType,
}

impl BoardFetcher {
  pub(crate) fn new(client: AppFetcher, board_type: BoardType) -> Self {
    Self { client, board_type }
  }
}

impl Fetcher for BoardFetcher {
  type Res = BytesResponse;

  async fn fetch(&self, url: &str, follow_redirects: bool) -> Result<BytesResponse, Error> {
    let request = Request::get(url)
      .follow_redirects(if follow_redirects {
        RedirectPolicy::FollowAll
      } else {
        RedirectPolicy::NoFollow
      })
      .body(AsyncBody::empty())
      .map_err(|err| Error::Fetch(err.to_string()))?;
    let mut request = request;
    let board_request = BoardRequest(self.board_type);
    request.extensions_mut().insert(board_request);
    request
      .extensions_mut()
      .insert(UserAgent(board_request.0.user_agent().into_owned()));
    let response = self
      .client
      .send(request)
      .await
      .inspect_err(|err| {
        eprintln!("{:?}", err);
      })
      .map_err(|err| Error::Fetch(err.to_string()))?;
    let status = response.status().as_u16();
    let body = match response.into_body().0 {
      gpui_kit::http_client::Inner::Empty => Vec::new(),
      gpui_kit::http_client::Inner::Bytes(cursor) => cursor.into_inner().to_vec(),
      gpui_kit::http_client::Inner::AsyncReader(_) => {
        return Err(Error::Fetch("response body was not buffered".to_string()));
      }
    };
    Ok(BytesResponse::new(status, body))
  }
}

struct ReqwestHttp {
  stop_redirects: reqwest::Client,
  follow_redirects: reqwest::Client,
  user_agent: gpui_kit::http_client::http::HeaderValue,
}

impl ReqwestHttp {
  fn instance() -> Arc<dyn HttpClient> {
    static CLIENT: OnceLock<Arc<ReqwestHttp>> = OnceLock::new();
    CLIENT
      .get_or_init(|| {
        let runtime = runtime();
        let _guard = runtime.enter();
        Arc::new(ReqwestHttp::new())
      })
      .clone()
  }

  fn new() -> Self {
    let user_agent = gpui_kit::http_client::http::HeaderValue::from_str(&format!(
      "Monazilla/1.00 {APP_NAME}/{APP_VERSION}"
    ))
    .expect("user agent");
    let base = || {
      reqwest::Client::builder()
        .user_agent(user_agent.clone())
        .gzip(true)
        .timeout(std::time::Duration::from_secs(30))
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
    let (parts, _body) = req.into_parts();
    let policy = parts
      .extensions
      .get::<RedirectPolicy>()
      .cloned()
      .unwrap_or(RedirectPolicy::NoFollow);
    let request = self
      .client(&policy)
      .clone()
      .request(parts.method, parts.uri.to_string())
      .headers(parts.headers);
    let handle = runtime();
    Box::pin(async move {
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
