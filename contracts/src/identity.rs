use crate::ErrorCode;
use serde::{Deserialize, Serialize};

/// Canonical wire identity. The digest used for file verification stays bare.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DocId(#[cfg_attr(test, ts(type = "`sha256:${string}`"))] String);

impl TryFrom<String> for DocId {
    type Error = ErrorCode;
    fn try_from(value: String) -> Result<Self, ErrorCode> {
        let hex = value.strip_prefix("sha256:").ok_or(ErrorCode::BadInput)?;
        if hex.len() != 64
            || !hex
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            return Err(ErrorCode::BadInput);
        }
        Ok(Self(value))
    }
}

impl DocId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for DocId {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        Self::try_from(String::deserialize(input)?)
            .map_err(|_| serde::de::Error::custom("expected sha256:<64 lowercase hex>"))
    }
}

#[test]
fn canonical_identity() {
    let vectors: serde_json::Value =
        serde_json::from_str(include_str!("../../tests/contracts.json")).unwrap();
    let id: DocId = serde_json::from_value(vectors["docId"].clone()).unwrap();
    assert_eq!(serde_json::to_value(id).unwrap(), vectors["docId"]);
    for bad in vectors["invalidDocIds"].as_array().unwrap() {
        assert!(serde_json::from_value::<DocId>(bad.clone()).is_err());
    }
}
