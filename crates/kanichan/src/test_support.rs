use std::time::Duration;

use crate::{BoardContext, BoardType, BytesResponse, Error, Fetcher};

/// A fetcher for tests that only read the store.
pub(crate) struct NoFetcher;

impl Fetcher for NoFetcher {
  type Res = BytesResponse;

  async fn fetch(&self, url: &str, _follow_redirects: bool) -> Result<BytesResponse, Error> {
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
