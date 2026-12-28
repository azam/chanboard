use std::fmt::Debug;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Error;

/// Caller-defined data stored in the `attrs` column of a row.
pub trait AttrsExt: Sized + Debug + Clone + PartialEq {
  /// Reads the attributes from a stored, non-NULL `attrs` column.
  fn from_bytes(bytes: &[u8]) -> Result<Self, Error>;

  /// The bytes to store in the `attrs` column. `None` stores NULL.
  fn to_bytes(&self) -> Result<Option<Vec<u8>>, Error>;
}

/// A `serde` type stored as JSON in the `attrs` column.
///
/// Implementing this trait also implements [`AttrsExt`].
pub trait JsonAttrsExt: Debug + Clone + PartialEq + Serialize + DeserializeOwned {}

impl<A: JsonAttrsExt> AttrsExt for A {
  fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
    serde_json::from_slice(bytes).map_err(|err| Error::Attrs(Box::new(err)))
  }

  fn to_bytes(&self) -> Result<Option<Vec<u8>>, Error> {
    serde_json::to_vec(self)
      .map(Some)
      .map_err(|err| Error::Attrs(Box::new(err)))
  }
}

/// Attributes that read and write nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Empty;

impl AttrsExt for Empty {
  /// Reads the attributes from a stored, non-NULL `attrs` column.
  fn from_bytes(_bytes: &[u8]) -> Result<Self, Error> {
    Ok(Self)
  }

  /// The bytes to store in the `attrs` column. `None` stores NULL.
  fn to_bytes(&self) -> Result<Option<Vec<u8>>, Error> {
    Ok(None)
  }
}

/// The `attrs` column as stored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Blob(Vec<u8>);

impl Blob {
  /// Wraps `bytes`.
  pub fn new(bytes: Vec<u8>) -> Self {
    Self(bytes)
  }

  /// The stored bytes.
  pub fn as_bytes(&self) -> &[u8] {
    &self.0
  }

  /// The stored bytes.
  pub fn into_bytes(self) -> Vec<u8> {
    self.0
  }
}

impl From<Vec<u8>> for Blob {
  fn from(bytes: Vec<u8>) -> Self {
    Self(bytes)
  }
}

impl AttrsExt for Blob {
  /// Reads the attributes from a stored, non-NULL `attrs` column.
  fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
    Ok(Self(bytes.to_vec()))
  }

  /// The bytes to store in the `attrs` column. `None` stores NULL.
  fn to_bytes(&self) -> Result<Option<Vec<u8>>, Error> {
    Ok(Some(self.0.clone()))
  }
}

/// The `attrs` column as a JSON document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JsonValue(serde_json::Value);

impl JsonValue {
  /// Wraps `value`.
  pub fn new(value: serde_json::Value) -> Self {
    Self(value)
  }

  /// The JSON document.
  pub fn value(&self) -> &serde_json::Value {
    &self.0
  }

  /// The JSON document.
  pub fn into_value(self) -> serde_json::Value {
    self.0
  }
}

impl From<serde_json::Value> for JsonValue {
  fn from(value: serde_json::Value) -> Self {
    Self(value)
  }
}

impl AttrsExt for JsonValue {
  fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
    serde_json::from_slice(bytes)
      .map(Self)
      .map_err(|err| Error::Attrs(Box::new(err)))
  }

  fn to_bytes(&self) -> Result<Option<Vec<u8>>, Error> {
    serde_json::to_vec(&self.0)
      .map(Some)
      .map_err(|err| Error::Attrs(Box::new(err)))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn json_round_trips_and_rejects_invalid_bytes() {
    let json = JsonValue::new(serde_json::json!({ "is_scheduled": true }));
    let bytes = json.to_bytes().unwrap().unwrap();
    assert_eq!(JsonValue::from_bytes(&bytes).unwrap(), json);
    assert!(JsonValue::from_bytes(b"not json").is_err());
  }
}
