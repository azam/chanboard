use std::fmt::Display;
use std::future::Future;
use std::io::Read;

use crate::Error;

/// HTTP method of a request made through [`Fetcher::fetch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
  /// Reads a file.
  Get,
  /// Sends a body.
  Post,
}

impl Method {
  #[inline]
  /// Name used in the request, such as `GET`.
  pub const fn name(&self) -> &'static str {
    match self {
      Self::Get => "GET",
      Self::Post => "POST",
    }
  }
}

impl Display for Method {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str(self.name())
  }
}

/// `None` for the headers of [`Fetcher::fetch`], with the type that a bare `None` lacks.
pub(crate) const NO_HEADERS: Option<[(&str, &str); 0]> = None;
/// `None` for the body of [`Fetcher::fetch`], with the type that a bare `None` lacks.
pub(crate) const NO_BODY: Option<std::io::Empty> = None;

/// HTTP used by board fetches. Callers own the client.
pub trait Fetcher: Send + Sync {
  /// Response type returned by [`Fetcher::fetch`].
  type Res: Response;

  /// Sends a request to `url`. Redirects are followed only when `follow_redirects` is true.
  ///
  /// `headers` are names and values to send with the request, and `body` is read to its end. An
  /// implementation should also return the response headers from [`Response::headers`].
  fn fetch(
    &self,
    method: Method,
    url: &str,
    follow_redirects: bool,
    headers: Option<impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)> + Send>,
    body: Option<impl Read + Send>,
  ) -> impl Future<Output = Result<Self::Res, Error>> + Send;
}

impl<T> Fetcher for &T
where
  T: Fetcher + ?Sized,
{
  type Res = T::Res;

  fn fetch(
    &self,
    method: Method,
    url: &str,
    follow_redirects: bool,
    headers: Option<impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)> + Send>,
    body: Option<impl Read + Send>,
  ) -> impl Future<Output = Result<Self::Res, Error>> + Send {
    (*self).fetch(method, url, follow_redirects, headers, body)
  }
}

/// Response returned by [`Fetcher::fetch`].
///
/// A response that is already in memory gives its body as one chunk:
///
/// ```
/// use kanichan::{Error, Response};
///
/// struct BytesResponse {
///   status: u16,
///   headers: Vec<(String, String)>,
///   body: Vec<u8>,
/// }
///
/// impl Response for BytesResponse {
///   fn status(&self) -> u16 {
///     self.status
///   }
///
///   fn headers(&self) -> impl Iterator<Item = (&str, &str)> {
///     self
///       .headers
///       .iter()
///       .map(|(name, value)| (name.as_str(), value.as_str()))
///   }
///
///   async fn chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
///     let body = std::mem::take(&mut self.body);
///     Ok((!body.is_empty()).then_some(body))
///   }
/// }
/// ```
pub trait Response: Send {
  /// HTTP status code.
  fn status(&self) -> u16;
  /// Names and values of the response headers. A name sent more than once is listed each time. The
  /// default has no headers.
  fn headers(&self) -> impl Iterator<Item = (&str, &str)> {
    std::iter::empty()
  }

  /// First value of the response header `name`, in any letter case.
  fn header(&self, name: &str) -> Option<&str> {
    self
      .headers()
      .find(|(header, _)| header.eq_ignore_ascii_case(name))
      .map(|(_, value)| value)
  }

  /// Next part of the raw body, or `None` at its end.
  fn chunk(&mut self) -> impl Future<Output = Result<Option<Vec<u8>>, Error>> + Send;

  /// The rest of the raw body, read into memory. Use [`Response::chunk`] for a large file.
  fn bytes(mut self) -> impl Future<Output = Result<Vec<u8>, Error>> + Send
  where
    Self: Sized,
  {
    async move {
      let mut bytes = Vec::new();
      while let Some(chunk) = self.chunk().await? {
        bytes.extend_from_slice(&chunk);
      }
      Ok(bytes)
    }
  }
}

/// What a server sent to recognize a file it has served before. `Last-Modified` counts whole
/// seconds, so the `ETag` is kept as well.
#[derive(Debug, Clone, Default)]
pub(crate) struct Validators {
  etag: Option<String>,
  last_modified: Option<String>,
}

impl Validators {
  pub(crate) fn from_response(response: &impl Response) -> Self {
    Self {
      etag: response.header("ETag").map(str::to_string),
      last_modified: response.header("Last-Modified").map(str::to_string),
    }
  }

  /// Request headers that ask for the file only when it has changed.
  pub(crate) fn headers(&self) -> Vec<(&str, &str)> {
    [
      ("If-None-Match", self.etag.as_deref()),
      ("If-Modified-Since", self.last_modified.as_deref()),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name, value?)))
    .collect()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::test_support::{BytesResponse, ready};

  /// Gives its chunks in order, then fails when `is_cut` is set.
  struct Chunks {
    chunks: std::vec::IntoIter<&'static [u8]>,
    is_cut: bool,
  }

  impl Response for Chunks {
    fn status(&self) -> u16 {
      200
    }

    async fn chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
      match self.chunks.next() {
        Some(chunk) => Ok(Some(chunk.to_vec())),
        None if self.is_cut => Err(Error::Fetch("connection closed".to_string())),
        None => Ok(None),
      }
    }
  }

  #[test]
  fn bytes_joins_the_chunks() {
    let response = |is_cut| Chunks {
      // An empty chunk is not the end of the body.
      chunks: vec![&b"ab"[..], b"", b"c"].into_iter(),
      is_cut,
    };
    assert_eq!(ready(response(false).bytes()).unwrap(), b"abc");
    assert!(matches!(
      ready(response(true).bytes()),
      Err(Error::Fetch(_))
    ));
  }

  #[test]
  fn headers_lists_every_header() {
    let response = BytesResponse::new(200, Vec::new())
      .with_header("Set-Cookie", "a=1")
      .with_header("ETag", "x")
      .with_header("Set-Cookie", "b=2");
    assert_eq!(
      response.headers().collect::<Vec<_>>(),
      [("Set-Cookie", "a=1"), ("ETag", "x"), ("Set-Cookie", "b=2")]
    );
    assert_eq!(response.header("set-cookie"), Some("a=1"));
    assert_eq!(response.header("etag"), Some("x"));
    assert_eq!(response.header("missing"), None);
  }
}
