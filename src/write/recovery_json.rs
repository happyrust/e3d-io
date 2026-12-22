//! Strict decoding for recovery evidence and immutable write plans.
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;

/// Read one JSON value, rejecting repeated keys at every nesting level.
/// Recovery documents bind each field once, including escaped spellings
/// of the same key. Batch attribute assignments have separate semantics.
pub fn parse_recovery_json(bytes: &[u8]) -> serde_json::Result<Value> {
    serde_json::from_slice::<Unique>(bytes).map(|value| value.0)
}

struct Unique(Value);

impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        input.deserialize_any(Fields).map(Self)
    }
}

struct Fields;

impl<'de> Visitor<'de> for Fields {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON with distinct object keys")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
        let mut fields = Map::new();
        while let Some(key) = input.next_key::<String>()? {
            if fields.contains_key(&key) {
                return Err(de::Error::custom(format!(
                    "duplicate recovery field {key:?}"
                )));
            }
            fields.insert(key, input.next_value::<Unique>()?.0);
        }
        Ok(Value::Object(fields))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = input.next_element::<Unique>()? {
            items.push(item.0);
        }
        Ok(Value::Array(items))
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_string<E>(self, v: String) -> Result<Value, E> {
        Ok(v.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaped_aliases_duplicate_decoded_names_only_in_the_same_object() {
        let bytes = br#"{"data":[{"dbno":7997,"\u0064bno":8000}]}"#;
        assert!(parse_recovery_json(bytes)
            .unwrap_err()
            .to_string()
            .contains("duplicate recovery field"));
        let valid = br#"{"a":{"k":1},"b":{"k":2},"xs":[true,false,null,-2,1.25,18446744073709551615,"\u4e2d"]}"#;
        assert_eq!(
            parse_recovery_json(valid).unwrap(),
            serde_json::from_slice::<Value>(valid).unwrap()
        );
        assert!(parse_recovery_json(br#"{"a":1} []"#).is_err());
    }
}
