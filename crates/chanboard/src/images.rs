use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::http_client::{AsyncBody, HttpClient, HttpRequestExt, RedirectPolicy, Request};
use sha2::{Digest, Sha256};
use url::Url;

use crate::error::Error;
use crate::http::UserAgent;

const PICTURES_DIR: &str = "pictures";
const PICTURE_EXTENSIONS: [&str; 8] = ["jpg", "jpeg", "png", "gif", "webp", "bmp", "avif", "svg"];
/// Largest picture downloaded, in bytes.
const MAX_PICTURE_BYTES: usize = 32 * 1024 * 1024;
/// Largest page read while looking for a picture URL, in bytes.
const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;

/// Whether `url` points at a picture: its path ends in a picture extension, or its host is a
/// picture site whose links carry no extension.
pub(crate) fn is_picture_url(url: &str) -> bool {
  let Ok(url) = Url::parse(url) else {
    return false;
  };
  if !matches!(url.scheme(), "http" | "https") {
    return false;
  }
  has_picture_extension(&url) || picture_site(&url).is_some()
}

/// Whether the URL's path ends in a picture extension.
fn has_picture_extension(url: &Url) -> bool {
  url
    .path()
    .rsplit('/')
    .next()
    .and_then(|name| name.rsplit_once('.'))
    .map(|(_, extension)| extension.to_ascii_lowercase())
    .is_some_and(|extension| PICTURE_EXTENSIONS.contains(&extension.as_str()))
}

/// Where the picture at `url` is cached: the data directory's `pictures`, named by the SHA-256 of
/// the URL.
pub(crate) fn cache_path(data_dir: &Path, url: &str) -> PathBuf {
  let digest = Sha256::digest(url.as_bytes());
  let name: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
  data_dir.join(PICTURES_DIR).join(name)
}

/// The cached picture for the link `url` and the resolved URL it was downloaded from,
/// downloading it first when it is not cached yet.
pub(crate) async fn cached_picture(
  data_dir: &Path,
  url: &str,
  client: Arc<dyn HttpClient>,
  user_agent: &str,
) -> Result<(PathBuf, String), Error> {
  let path = cache_path(data_dir, url);
  let url_path = path.with_extension("url");
  if path.is_file()
    && let Ok(picture_url) = std::fs::read_to_string(&url_path)
  {
    return Ok((path, picture_url));
  }
  let picture_url = picture_url(client.as_ref(), url, user_agent).await?;
  if !path.is_file() {
    let bytes = fetch(client.as_ref(), &picture_url, MAX_PICTURE_BYTES, user_agent).await?;
    if !looks_like_picture(&bytes) {
      return Err(Error::Anyhow(anyhow::anyhow!(
        "{picture_url} is not a picture"
      )));
    }
    if let Some(dir) = path.parent() {
      std::fs::create_dir_all(dir)?;
    }
    // Written beside the cache file and renamed, so a half-written file is never read as cached.
    let partial = path.with_extension("part");
    std::fs::write(&partial, &bytes)?;
    std::fs::rename(&partial, &path)?;
  }
  // The resolved URL is kept beside the picture, so a cached picture still knows it.
  std::fs::write(&url_path, &picture_url)?;
  Ok((path, picture_url))
}

/// The URL of the picture itself. Picture sites that serve a page for a link are asked for the
/// picture the page shows.
async fn picture_url(
  client: &dyn HttpClient,
  url: &str,
  user_agent: &str,
) -> Result<String, Error> {
  let parsed = Url::parse(url).map_err(|err| Error::Anyhow(err.into()))?;
  let Some(site) = picture_site(&parsed) else {
    return Ok(url.to_string());
  };
  // `imgur.com/ID.png` redirects to the image file itself, not to a page.
  if has_picture_extension(&parsed) {
    return Ok(url.to_string());
  }
  // `i.imgur.com/ID` without an extension serves the imgur page, not the image.
  if site == PictureSite::Imgur
    && parsed.host_str() == Some("i.imgur.com")
    && has_picture_extension(&parsed)
  {
    return Ok(url.to_string());
  }
  if site == PictureSite::Twimg {
    return Ok(twimg_original(&parsed));
  }
  let page = fetch(client, url, MAX_PAGE_BYTES, user_agent).await?;
  let page = String::from_utf8_lossy(&page);
  meta_image(&page)
    .and_then(|image| parsed.join(&image).ok())
    .filter(|image| matches!(image.scheme(), "http" | "https"))
    .map(String::from)
    .ok_or_else(|| Error::Anyhow(anyhow::anyhow!("{url} shows no picture")))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PictureSite {
  Imgur,
  Twimg,
}

/// Picture sites whose links point at a page rather than the picture file.
fn picture_site(url: &Url) -> Option<PictureSite> {
  match url.host_str()? {
    "imgur.com" | "www.imgur.com" | "m.imgur.com" | "i.imgur.com" => {
      let path = url.path().trim_matches('/');
      (!path.is_empty()).then_some(PictureSite::Imgur)
    }
    "pbs.twimg.com" => {
      let path = url.path().trim_matches('/');
      (!path.is_empty()).then_some(PictureSite::Twimg)
    }
    _ => None,
  }
}

/// A `pbs.twimg.com` media link as the original image:
/// `…/media/ID.jpg:orig#.jpg` or `…/media/ID?format=jpg&name=small` become `…/media/ID.jpg?name=orig`.
/// Other `pbs.twimg.com` links are kept, without the fragment boards append.
fn twimg_original(url: &Url) -> String {
  let mut original = url.clone();
  original.set_fragment(None);
  let Some(name) = url.path().strip_prefix("/media/") else {
    return original.into();
  };
  // Boards append `#.jpg`; the size follows a `:`, or `name=` in the newer form.
  let name = name.split(':').next().unwrap_or(name);
  let format = url
    .query_pairs()
    .find(|(key, _)| key == "format")
    .map(|(_, value)| value.into_owned());
  let file = match (name.contains('.'), format) {
    (true, _) => name.to_string(),
    (false, Some(format)) => format!("{name}.{format}"),
    (false, None) => name.to_string(),
  };
  original.set_path(&format!("/media/{file}"));
  original.set_query(Some("name=orig"));
  original.into()
}

/// The `og:image` or `twitter:image` URL of an HTML page.
fn meta_image(page: &str) -> Option<String> {
  let lower = page.to_ascii_lowercase();
  for key in ["og:image", "twitter:image"] {
    let mut from = 0;
    while let Some(found) = lower[from..].find(key) {
      let at = from + found;
      from = at + key.len();
      // The whole name must match: `og:image` is not `og:image:width`.
      let before_ok = at == 0 || matches!(lower.as_bytes()[at - 1], b'"' | b'\'' | b' ' | b'=');
      let after_ok = lower
        .as_bytes()
        .get(at + key.len())
        .is_none_or(|byte| matches!(byte, b'"' | b'\'' | b' ' | b'/' | b'>'));
      if !before_ok || !after_ok {
        continue;
      }
      let Some(tag_start) = lower[..at].rfind('<') else {
        continue;
      };
      let tag_end = lower[at..]
        .find('>')
        .map(|end| at + end)
        .unwrap_or(lower.len());
      if !lower[tag_start..at]
        .trim_start_matches('<')
        .starts_with("meta")
      {
        continue;
      }
      if let Some(content) = attribute(&page[tag_start..tag_end], "content") {
        return Some(content.replace("&amp;", "&"));
      }
    }
  }
  None
}

fn attribute(tag: &str, name: &str) -> Option<String> {
  let lower = tag.to_ascii_lowercase();
  let mut from = 0;
  while let Some(found) = lower[from..].find(name) {
    let at = from + found;
    from = at + name.len();
    let before_ok = at == 0 || !lower.as_bytes()[at - 1].is_ascii_alphanumeric();
    let rest = tag[from..].trim_start();
    if !before_ok || !rest.starts_with('=') {
      continue;
    }
    let value = rest[1..].trim_start();
    let value = match value.chars().next() {
      Some(quote @ ('"' | '\'')) => value[1..].split(quote).next()?,
      _ => value.split_whitespace().next()?,
    };
    return Some(value.to_string());
  }
  None
}

async fn fetch(
  client: &dyn HttpClient,
  url: &str,
  limit: usize,
  user_agent: &str,
) -> Result<Vec<u8>, Error> {
  let mut request = Request::get(url)
    .follow_redirects(RedirectPolicy::FollowAll)
    .body(AsyncBody::empty())
    .map_err(|err| Error::Anyhow(err.into()))?;
  request
    .extensions_mut()
    .insert(UserAgent(user_agent.to_string()));
  let response = client.send(request).await.map_err(Error::Anyhow)?;
  if !response.status().is_success() {
    return Err(Error::Anyhow(anyhow::anyhow!(
      "{url} responded {}",
      response.status().as_u16()
    )));
  }
  let bytes = match response.into_body().0 {
    gpui_kit::http_client::Inner::Empty => Vec::new(),
    gpui_kit::http_client::Inner::Bytes(cursor) => cursor.into_inner().to_vec(),
    gpui_kit::http_client::Inner::AsyncReader(_) => {
      return Err(Error::Anyhow(anyhow::anyhow!(
        "response body was not buffered"
      )));
    }
  };
  if bytes.len() > limit {
    return Err(Error::Anyhow(anyhow::anyhow!(
      "{url} is larger than {limit} bytes"
    )));
  }
  Ok(bytes)
}

fn looks_like_picture(bytes: &[u8]) -> bool {
  bytes.starts_with(&[0xFF, 0xD8, 0xFF])
    || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
    || bytes.starts_with(b"GIF87a")
    || bytes.starts_with(b"GIF89a")
    || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
    || bytes.starts_with(b"BM")
    || bytes.get(4..12) == Some(b"ftypavif")
    || std::str::from_utf8(bytes.get(..bytes.len().min(256)).unwrap_or(bytes))
      .is_ok_and(|head| head.trim_start().starts_with("<svg") || head.contains("<svg"))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn pictures_are_known_by_extension_or_site() {
    assert!(is_picture_url("https://example.com/a/b.JPG?x=1"));
    assert!(is_picture_url("http://example.com/a.png"));
    assert!(is_picture_url("https://imgur.com/abc123"));
    assert!(is_picture_url("https://i.imgur.com/abc123"));
    assert!(is_picture_url("http://i.imgur.com/PltrtVI"));
    assert!(!has_picture_extension(
      &Url::parse("http://i.imgur.com/PltrtVI").unwrap()
    ));
    assert!(has_picture_extension(
      &Url::parse("https://i.imgur.com/PltrtVI.jpg").unwrap()
    ));
    // imgur serves `imgur.com/ID.png` as the image file, so it is downloaded as is.
    assert!(has_picture_extension(
      &Url::parse("https://imgur.com/QbAJAQx.png").unwrap()
    ));
    assert!(!is_picture_url("https://imgur.com/"));
    assert!(!is_picture_url("https://example.com/page"));
    assert!(!is_picture_url("https://example.com/a.jpg.html"));
    assert!(is_picture_url(
      "https://pbs.twimg.com/media/HZyk082boAA3bxb.jpg:orig#.jpg"
    ));
  }

  #[test]
  fn twimg_links_become_the_original_image() {
    let original = |url: &str| twimg_original(&Url::parse(url).unwrap());
    assert_eq!(
      original("https://pbs.twimg.com/media/HZyk082boAA3bxb.jpg:orig#.jpg"),
      "https://pbs.twimg.com/media/HZyk082boAA3bxb.jpg?name=orig"
    );
    assert_eq!(
      original("https://pbs.twimg.com/media/HZyk082boAA3bxb?format=png&name=small"),
      "https://pbs.twimg.com/media/HZyk082boAA3bxb.png?name=orig"
    );
    assert_eq!(
      original("https://pbs.twimg.com/profile_images/1/a_normal.jpg"),
      "https://pbs.twimg.com/profile_images/1/a_normal.jpg"
    );
  }

  #[test]
  fn cache_names_are_the_sha256_of_the_url() {
    let path = cache_path(Path::new("/data"), "https://example.com/a.png");
    assert_eq!(path.parent(), Some(Path::new("/data/pictures")));
    let name = path
      .file_name()
      .and_then(|name| name.to_str())
      .unwrap_or("");
    assert_eq!(name.len(), 64);
    assert!(name.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_ne!(
      cache_path(Path::new("/data"), "https://example.com/b.png"),
      path
    );
  }

  #[test]
  fn meta_image_reads_the_page_picture() {
    let page = r#"<html><head><meta property="og:image" content="https://i.imgur.com/abc.jpg?a=1&amp;b=2"></head></html>"#;
    assert_eq!(
      meta_image(page).as_deref(),
      Some("https://i.imgur.com/abc.jpg?a=1&b=2")
    );
    let twitter = r#"<meta name="twitter:image" content='https://i.imgur.com/x.png'>"#;
    assert_eq!(
      meta_image(twitter).as_deref(),
      Some("https://i.imgur.com/x.png")
    );
    assert_eq!(meta_image("<p>og:image</p>"), None);
    // imgur puts `og:image:width` before `og:image`.
    let imgur = r#"<meta name="twitter:image" content="https://i.imgur.com/PltrtVIh.jpg"><meta property="og:image:width" content="600"><meta property="og:image:height" content="315"><meta property="og:image" content="https://i.imgur.com/PltrtVI.jpeg?fb">"#;
    assert_eq!(
      meta_image(imgur).as_deref(),
      Some("https://i.imgur.com/PltrtVI.jpeg?fb")
    );
  }
}
