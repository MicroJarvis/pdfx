use crate::ErrorCode;
use serde::de::{self, MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize};

/// Physical page number. Only the owner of the document knows its page count.
/// Do not derive Deserialize here: a raw IPC integer must first pass that check.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct PageIndex(
    #[cfg_attr(test, ts(type = "number & { readonly __pageIndex: unique symbol }"))] u32,
);

impl PageIndex {
    pub fn new(index: u32, page_count: u32) -> Result<Self, ErrorCode> {
        if index >= page_count {
            return Err(ErrorCode::BadInput);
        }
        Ok(Self(index))
    }

    pub fn get(self) -> u32 {
        self.0
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum GeometryVersion {
    #[serde(rename = "visual-normalized-v1")]
    VisualNormalizedV1,
}

// A derived unit enum also accepts {"visual-normalized-v1": null}.
impl<'de> Deserialize<'de> for GeometryVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)?.as_str() {
            "visual-normalized-v1" => Ok(Self::VisualNormalizedV1),
            other => Err(de::Error::unknown_variant(other, &["visual-normalized-v1"])),
        }
    }
}

/// Visual top-left origin after intrinsic rotation, independent of the view.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Point([f64; 2]);

impl TryFrom<[f64; 2]> for Point {
    type Error = &'static str;

    fn try_from(uv: [f64; 2]) -> Result<Self, Self::Error> {
        if !uv.iter().all(|c| (0.0..=1.0).contains(c)) {
            return Err("expected finite normalized coordinates");
        }
        Ok(Self(uv))
    }
}

impl Point {
    pub fn uv(self) -> [f64; 2] {
        self.0
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Rect([f64; 4]);

impl TryFrom<[f64; 4]> for Rect {
    type Error = &'static str;

    fn try_from([u0, v0, u1, v1]: [f64; 4]) -> Result<Self, Self::Error> {
        Point::try_from([u0, v0])?;
        Point::try_from([u1, v1])?;
        if u0 >= u1 || v0 >= v1 {
            return Err("expected ordered bounds with positive area");
        }
        Ok(Self([u0, v0, u1, v1]))
    }
}

impl Rect {
    pub fn bounds(self) -> [f64; 4] {
        self.0
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RegionFields {
    page_index: u32,
    geometry_version: GeometryVersion,
    bbox: [f64; 4],
}

#[derive(Debug)]
pub struct RegionInput(RegionFields);

impl<'de> Deserialize<'de> for RegionInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RegionVisitor;

        impl<'de> Visitor<'de> for RegionVisitor {
            type Value = RegionInput;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a region object with named fields")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                RegionFields::deserialize(MapAccessDeserializer::new(map)).map(RegionInput)
            }
        }

        // Only visit maps. A derived struct also accepts a positional array.
        deserializer.deserialize_map(RegionVisitor)
    }
}

impl RegionInput {
    pub fn validate(self, page_count: u32) -> Result<Region, ErrorCode> {
        let Self(fields) = self;
        Ok(Region {
            page_index: PageIndex::new(fields.page_index, page_count)?,
            geometry_version: fields.geometry_version,
            bbox: Rect::try_from(fields.bbox).map_err(|_| ErrorCode::GeometryUnsafe)?,
        })
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Region {
    pub page_index: PageIndex,
    pub geometry_version: GeometryVersion,
    pub bbox: Rect,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, from_str, from_value, to_value};

    #[test]
    fn page_count_is_exclusive() {
        assert_eq!(PageIndex::new(0, 1).unwrap().get(), 0);
        assert!(PageIndex::new(0, 0).is_err());
        assert!(PageIndex::new(10, 10).is_err());
        assert!(PageIndex::new(u32::MAX, u32::MAX).is_err());
    }

    #[test]
    fn rejects_non_finite_coordinates() {
        for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(Point::try_from([x, 0.]).is_err());
            assert!(Rect::try_from([0., 0., 1., x]).is_err());
        }
    }

    #[test]
    fn rejects_non_object_regions_and_non_string_versions_during_deserialization() {
        let vectors: Value = from_str(include_str!("../../tests/contracts.json")).unwrap();
        let cases: Vec<_> = vectors["invalidRegions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|raw| !raw.is_object() || !raw["geometryVersion"].is_string())
            .collect();
        assert_eq!(cases.len(), 2);
        for raw in cases {
            let value_result = from_value::<RegionInput>(raw.clone());
            let text_result = from_str::<RegionInput>(&raw.to_string());
            assert!(
                value_result.is_err() && text_result.is_err(),
                "{raw}: {value_result:?}, {text_result:?}"
            );
        }
    }

    #[test]
    fn shared_regions_check_version_shape_bounds_and_document() {
        let vectors: Value = from_str(include_str!("../../tests/contracts.json")).unwrap();
        for raw in vectors["validRegions"].as_array().unwrap() {
            let page_count = if raw["pageIndex"] == 0 { 1 } else { 3 };
            for input in [
                from_value::<RegionInput>(raw.clone()).unwrap(),
                from_str::<RegionInput>(&raw.to_string()).unwrap(),
            ] {
                assert_eq!(&to_value(input.validate(page_count).unwrap()).unwrap(), raw);
            }
        }
        for raw in vectors["invalidRegions"].as_array().unwrap() {
            if let Ok(input) = from_value::<RegionInput>(raw.clone()) {
                assert!(input.validate(3).is_err(), "{raw}");
            }
        }
    }
}
