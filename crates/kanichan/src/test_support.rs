use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use crate::{BoardContext, BoardType, Error, Fetcher, Method, Response};

/// A [`Response`] made of a status code, a body and optional headers. The body is one chunk.
pub(crate) struct BytesResponse {
  status: u16,
  body: Vec<u8>,
  headers: Vec<(String, String)>,
}

impl BytesResponse {
  /// A response with `status` and `body`.
  pub(crate) fn new(status: u16, body: Vec<u8>) -> Self {
    Self {
      status,
      body,
      headers: Vec::new(),
    }
  }

  /// Adds a response header.
  pub(crate) fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
    self.headers.push((name.into(), value.into()));
    self
  }
}

impl Response for BytesResponse {
  fn status(&self) -> u16 {
    self.status
  }

  fn headers(&self) -> impl Iterator<Item = (&str, &str)> {
    self
      .headers
      .iter()
      .map(|(name, value)| (name.as_str(), value.as_str()))
  }

  async fn chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
    let body = std::mem::take(&mut self.body);
    Ok((!body.is_empty()).then_some(body))
  }
}

/// A fetcher for tests that only read the store.
pub(crate) struct NoFetcher;

impl Fetcher for NoFetcher {
  type Res = BytesResponse;

  async fn fetch(
    &self,
    _method: Method,
    url: &str,
    _follow_redirects: bool,
    _headers: Option<impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)> + Send>,
    _body: Option<impl std::io::Read + Send>,
  ) -> Result<BytesResponse, Error> {
    Err(Error::Fetch(format!("unexpected {url}")))
  }
}

pub(crate) type TestContext = BoardContext<fn(&BoardType) -> NoFetcher>;

/// A new store filled by `seed`.
pub(crate) fn context(seed: &str) -> TestContext {
  let dir = tempfile::tempdir().expect("Failed creating temporary directory");
  let supplier: fn(&BoardType) -> NoFetcher = |_| NoFetcher;
  let bcx = BoardContext::try_new(
    dir.path().join("boards.db"),
    Duration::from_secs(1),
    supplier,
  )
  .unwrap();
  bcx.connection().execute_batch(seed).unwrap();
  bcx
}

/// Result of a future that never waits.
pub(crate) fn ready<T>(future: impl Future<Output = T>) -> T {
  match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
    Poll::Ready(value) => value,
    Poll::Pending => panic!("future waited"),
  }
}

/// Serves one file at every URL, and answers 304 to a request that carries its validators.
pub(crate) struct FileServer {
  body: &'static [u8],
  etag: Mutex<&'static str>,
  statuses: Mutex<Vec<u16>>,
}

impl FileServer {
  pub(crate) fn new(body: &'static [u8]) -> Arc<Self> {
    Arc::new(Self {
      body,
      etag: Mutex::new("\"a\""),
      statuses: Mutex::default(),
    })
  }

  pub(crate) fn set_etag(&self, etag: &'static str) {
    *self.etag.lock().unwrap() = etag;
  }

  /// Status of each answer so far.
  pub(crate) fn statuses(&self) -> Vec<u16> {
    self.statuses.lock().unwrap().clone()
  }
}

impl Fetcher for Arc<FileServer> {
  type Res = BytesResponse;

  async fn fetch(
    &self,
    method: Method,
    _url: &str,
    _follow_redirects: bool,
    headers: Option<impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)> + Send>,
    _body: Option<impl std::io::Read + Send>,
  ) -> Result<BytesResponse, Error> {
    const MODIFIED: &str = "Thu, 24 Dec 2026 18:16:50 GMT";
    assert_eq!(method, Method::Get);
    let etag = *self.etag.lock().unwrap();
    let known = [("If-None-Match", etag), ("If-Modified-Since", MODIFIED)];
    let is_known = headers.is_some_and(|headers| {
      let headers: Vec<_> = headers.into_iter().collect();
      headers
        .iter()
        .map(|(name, value)| (name.as_ref(), value.as_ref()))
        .eq(known)
    });
    let (status, body) = if is_known {
      (304, Vec::new())
    } else {
      (200, self.body.to_vec())
    };
    self.statuses.lock().unwrap().push(status);
    Ok(
      BytesResponse::new(status, body)
        .with_header("etag", etag)
        .with_header("last-modified", MODIFIED),
    )
  }
}
