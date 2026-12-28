#[derive(Debug, thiserror::Error)]
pub enum Error {
  #[error("IO error: {0}")]
  Io(#[from] std::io::Error),
  #[error("UTF-8 error: {0}")]
  Utf8(#[from] std::str::Utf8Error),
  #[error("")]
  TryFromInt(#[from] std::num::TryFromIntError),
  #[error("Board error: {0}")]
  Board(#[from] kanichan::Error),
  #[error("TOML serialization error: {0}")]
  TomlSerialize(#[from] toml::ser::Error),
  #[error("TOML deserialization error: {0}")]
  TomlDeserialize(#[from] toml::de::Error),
  #[error("Anyhow error: {0}")]
  Anyhow(#[from] anyhow::Error),
  #[error("Invalid column")]
  InvalidColumn,
  #[error("Invalid color scheme")]
  InvalidColorScheme,
  #[error("Invalid window type")]
  InvalidWindowType,
  #[error("Invalid date time format")]
  InvalidDateTimeFormat,
  #[error("Jiff error")]
  Jiff(#[from] jiff::Error),
  #[error("Failed getting system time")]
  SystemTime,
  #[error("Language identifier error {0}")]
  InvalidLanguageId(#[from] unic_langid::LanguageIdentifierError),
}
