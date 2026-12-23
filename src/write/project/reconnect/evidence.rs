//! The CLI and the durable journal describe the same staged change.
use super::{NozzleEnd, ReconnectChange};
use crate::record::descriptor::{DescriptorValue, ElementExtraction};
use crate::spatial::SpatialReport;
use serde_json::{json, Map, Value};

impl ReconnectChange {
    /// Add the existing reconnect report fields to an object without changing the CLI wire format.
    #[doc(hidden)]
    pub fn write_evidence(&self, data: &mut Map<String, Value>) {
        data.insert(
            "end".into(),
            json!(match self.end {
                NozzleEnd::Head => "head",
                NozzleEnd::Tail => "tail",
            }),
        );
        data.insert("old_nozzle".into(), json!(self.old_nozzle.to_string()));
        data.insert("new_nozzle".into(), json!(self.new_nozzle.to_string()));
        data.insert(
            "other_end".into(),
            json!(self.other_end.map(|id| id.to_string())),
        );
        data.insert("old_position_mm".into(), json!(self.old_position_mm));
        data.insert("new_position_mm".into(), json!(self.new_position_mm));
        data.insert(
            "moved_member".into(),
            json!(self.moved_member.map(|id| id.to_string())),
        );
        data.insert("member_position_mm".into(), json!(self.member_position_mm));
        if let Some(r) = &self.rotation {
            data.insert("rotation".into(), json!({
                "old_direction": r.old_direction, "new_direction": r.new_direction,
                "old_orientation_deg": r.old_orientation_deg, "orientation_deg": r.orientation_deg,
            }));
        }
        data.insert(
            "adjacent_move".into(),
            json!(self
                .adjacent_move
                .map(|(id, pos)| { json!({"refno":id.to_string(), "position_mm":pos}) })),
        );
    }

    /// Canonical stored fields for a BRAN or one ordered member, shared with recovery.
    #[doc(hidden)]
    pub fn stored_route_fields(element: &ElementExtraction, branch: bool) -> Result<Value, String> {
        let names: &[&str] = if branch {
            &[
                "HPOS", "HDIR", "HBOR", "HCON", "HSTU", "TPOS", "TDIR", "TBOR", "TCON",
            ]
        } else {
            &["ARRI", "LEAV", "SPRE", "LSTU", "CREF", "POS", "ORI"]
        };
        let mut fields = json!({"refno":element.refno.to_string(), "owner":element.owner.to_string(),
                               "noun":element.noun_hash});
        for &key in names {
            fields[key] = match element.find_attribute(key).and_then(|a| a.value.as_ref()) {
                None | Some(DescriptorValue::Unset) => Value::Null,
                Some(DescriptorValue::RefNo(r)) => json!(r.to_string()),
                Some(DescriptorValue::Word { raw, .. }) => json!(raw),
                Some(DescriptorValue::Int(n)) => json!(n),
                Some(DescriptorValue::Real(x)) if x.is_finite() => json!(x.to_string()),
                Some(DescriptorValue::RealArray(v))
                    if v.len() == 3 && v.iter().all(|x| x.is_finite()) =>
                {
                    json!(v.iter().map(ToString::to_string).collect::<Vec<_>>())
                }
                _ => {
                    return Err(format!(
                        "invalid route attribute {key} on {}",
                        element.refno
                    ))
                }
            };
        }
        Ok(fields)
    }

    pub(in crate::write::project) fn journal_evidence(&self, spatial: &SpatialReport) -> Value {
        let mut fields = Map::new();
        self.write_evidence(&mut fields);
        // Journal digests are checked after parsing the envelope. Store coordinates
        // as shortest round-tripping decimal strings so parsing cannot change a byte.
        for value in fields.values_mut() {
            encode_coordinates(value);
        }
        let mut changes = Vec::new();
        for (id, element) in &spatial.elements {
            for (action, entries) in [
                ("remove", &element.removed),
                ("register", &element.registered),
            ] {
                for entry in entries {
                    changes.push(json!({"refno":id.to_string(),"action":action,"key":entry.key,"value":entry.value}));
                }
            }
        }
        json!({"format":"reconnect/1","change":fields,"spatial_changes":changes})
    }
}

fn encode_coordinates(value: &mut Value) {
    match value {
        Value::Array(vector) => {
            for entry in vector {
                if let Some(n) = entry.as_f64() {
                    *entry = Value::String(n.to_string());
                }
            }
        }
        Value::Object(fields) => fields.values_mut().for_each(encode_coordinates),
        _ => (),
    }
}
