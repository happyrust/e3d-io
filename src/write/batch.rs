//! Declarative batch write specification, structured JSON parsing, and
//! transactional execution built directly on [`super::Transaction`].

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;

use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use super::transaction::{MemberPosition, Transaction, TransactionError};
use crate::refno::RefNo;
use crate::session::SessionSelector;
use crate::spatial::{SpatialError, WorldAabb};
use crate::ReadOnlyEngine;

/// How a batch instruction names an element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ElementRef {
    RefNo(RefNo),
    Name(String),
    Id(String),
}

impl ElementRef {
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if let Some(id) = text.strip_prefix('@') {
            if id.is_empty() {
                return Err("an @id needs the id".to_string());
            }
            return Ok(Self::Id(id.to_string()));
        }
        if text.starts_with('/') {
            return Ok(Self::Name(text.to_string()));
        }
        let body = text.strip_prefix('=').unwrap_or(text);
        if let Some((word0, word1)) = body.split_once('/') {
            if let (Ok(word0), Ok(word1)) =
                (word0.trim().parse::<u32>(), word1.trim().parse::<u32>())
            {
                return Ok(Self::RefNo(RefNo::new(word0, word1)));
            }
        }
        Err(format!(
            "{text:?} is not an element: write =word0/word1, /NAME (/* for the WORL) or @id"
        ))
    }
}

impl std::fmt::Display for ElementRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RefNo(refno) => write!(f, "={refno}"),
            Self::Name(name) => f.write_str(name),
            Self::Id(id) => write!(f, "@{id}"),
        }
    }
}

/// Declarative insertion/reorder anchor in a batch instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchPosition {
    Last,
    First,
    After(ElementRef),
    Before(ElementRef),
}

/// One attribute assignment inside a batch instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttrInput {
    pub name: String,
    pub text: String,
    pub hunk: bool,
}

/// Declarative instruction targeting a single [`Transaction`].
#[derive(Debug, Clone, PartialEq)]
pub enum BatchOp {
    Insert {
        id: Option<String>,
        owner: ElementRef,
        noun: String,
        name: Option<String>,
        attrs: Vec<AttrInput>,
        at: Option<BatchPosition>,
        aabb: Option<[f64; 6]>,
    },
    Set {
        refno: ElementRef,
        attrs: Vec<AttrInput>,
        aabb: Option<[f64; 6]>,
    },
    Rename {
        refno: ElementRef,
        name: String,
    },
    Delete {
        refno: ElementRef,
    },
    Move {
        refno: ElementRef,
        owner: ElementRef,
        at: BatchPosition,
        aabb: Option<[f64; 6]>,
    },
    Reorder {
        refno: ElementRef,
        at: BatchPosition,
    },
    Reference {
        group: ElementRef,
        member: ElementRef,
        at: BatchPosition,
    },
    Unreference {
        group: ElementRef,
        member: ElementRef,
    },
}

impl BatchOp {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Insert { .. } => "insert",
            Self::Set { .. } => "set",
            Self::Rename { .. } => "rename",
            Self::Delete { .. } => "delete",
            Self::Move { .. } => "move",
            Self::Reorder { .. } => "reorder",
            Self::Reference { .. } => "reference",
            Self::Unreference { .. } => "unreference",
        }
    }
}

/// Parsed batch specification (session metadata + instruction list).
#[derive(Debug, Clone, PartialEq)]
pub struct BatchSpec {
    pub user: Option<String>,
    pub comment: Option<String>,
    pub ops: Vec<BatchOp>,
}

/// Structured classification of JSON batch parsing errors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BatchParseError {
    #[error("not JSON: {0}")]
    InvalidJson(String),
    #[error("{0}")]
    InvalidRoot(String),
    #[error("op #{op}: id {id:?} is already op #{earlier}'s")]
    DuplicateId {
        op: usize,
        earlier: usize,
        id: String,
    },
    #[error("op #{op}: {message}")]
    OpField {
        op: usize,
        is_aabb: bool,
        message: String,
    },
}

enum OrderedJson {
    Leaf(Value),
    Array(Vec<OrderedJson>),
    Object(Vec<(String, OrderedJson)>),
}

impl OrderedJson {
    fn into_value(self) -> Value {
        match self {
            Self::Leaf(v) => v,
            Self::Array(items) => Value::Array(items.into_iter().map(Self::into_value).collect()),
            Self::Object(entries) => {
                let mut map = Map::with_capacity(entries.len());
                for (k, v) in entries {
                    map.insert(k, v.into_value());
                }
                Value::Object(map)
            }
        }
    }
}

impl<'de> de::Deserialize<'de> for OrderedJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OrderedJsonVisitor;

        impl<'de> Visitor<'de> for OrderedJsonVisitor {
            type Value = OrderedJson;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any valid JSON value")
            }

            fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
                Ok(OrderedJson::Leaf(Value::Bool(v)))
            }

            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(OrderedJson::Leaf(Value::Number(v.into())))
            }

            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
                Ok(OrderedJson::Leaf(Value::Number(v.into())))
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                let num = serde_json::Number::from_f64(v)
                    .ok_or_else(|| de::Error::custom("non-finite JSON number"))?;
                Ok(OrderedJson::Leaf(Value::Number(num)))
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(OrderedJson::Leaf(Value::String(v.to_owned())))
            }

            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                Ok(OrderedJson::Leaf(Value::String(v)))
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(OrderedJson::Leaf(Value::Null))
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(OrderedJson::Leaf(Value::Null))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(elem) = seq.next_element()? {
                    items.push(elem);
                }
                Ok(OrderedJson::Array(items))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some((k, v)) = map.next_entry()? {
                    entries.push((k, v));
                }
                Ok(OrderedJson::Object(entries))
            }
        }

        deserializer.deserialize_any(OrderedJsonVisitor)
    }
}

impl BatchSpec {
    /// Decode a one-operation work command. Keep the ordered batch parser's
    /// existing handling of repeated attribute assignments inside an ops list.
    pub fn parse_work_command(text: &str) -> Result<(String, Value), BatchParseError> {
        let value = serde_json::from_str::<OrderedJson>(text)
            .map_err(|e| BatchParseError::InvalidJson(e.to_string()))?;
        if let OrderedJson::Object(mut fields) = value {
            if fields.len() == 1 {
                if let Some((name, value)) = fields.pop() {
                    return Ok((name, value.into_value()));
                }
            }
        }
        Err(BatchParseError::InvalidRoot("expected one operation per object".into()))
    }

    /// Parse a batch JSON file (array of ops or `{"user", "comment", "ops"}`),
    /// stripping any leading UTF-8 BOM while preserving `"attrs"` key order.
    pub fn from_json_str(text: &str) -> Result<Self, BatchParseError> {
        Self::from_json_str_inner(text, false)
    }

    /// Parse a `project-apply` batch manifest (array of ops, `{"ops": ...}`, or
    /// `{"kind": "batch", "ops": ...}`), preserving `"attrs"` key order without
    /// normalizing top-level keys through `serde_json::Value`.
    pub fn from_project_batch_json_str(text: &str) -> Result<Self, BatchParseError> {
        Self::from_json_str_inner(text, true)
    }

    fn from_json_str_inner(text: &str, allow_batch_kind: bool) -> Result<Self, BatchParseError> {
        let text = text.trim_start_matches('\u{feff}');
        let ordered: OrderedJson = serde_json::from_str(text)
            .map_err(|e| BatchParseError::InvalidJson(e.to_string()))?;
        let (user, comment, list) = match ordered {
            OrderedJson::Array(list) => (None, None, list),
            OrderedJson::Object(entries) => {
                let mut object = Map::new();
                let mut ops_raw = None;
                for (k, v) in entries {
                    if k == "ops" {
                        ops_raw = Some(v);
                    } else {
                        object.insert(k, v.into_value());
                    }
                }
                if allow_batch_kind {
                    if let Some(kind) = take_string(&mut object, "kind")
                        .map_err(BatchParseError::InvalidRoot)?
                    {
                        if kind != "batch" {
                            return Err(BatchParseError::InvalidRoot(format!(
                                "unsupported manifest kind {kind:?}; expected \"batch\""
                            )));
                        }
                    }
                }
                let user = take_string(&mut object, "user")
                    .map_err(BatchParseError::InvalidRoot)?;
                let comment = take_string(&mut object, "comment")
                    .map_err(BatchParseError::InvalidRoot)?;
                let ops = match ops_raw {
                    Some(OrderedJson::Array(list)) => list,
                    Some(_) => {
                        return Err(BatchParseError::InvalidRoot(
                            "\"ops\" must be an array of instructions".to_string(),
                        ))
                    }
                    None => {
                        return Err(BatchParseError::InvalidRoot(
                            "an instruction file is an array, or an object with \"ops\""
                                .to_string(),
                        ))
                    }
                };
                if let Some(stray) = object.keys().next() {
                    return Err(BatchParseError::InvalidRoot(format!(
                        "unknown field {stray:?} beside \"user\" / \"comment\" / \"ops\""
                    )));
                }
                (user, comment, ops)
            }
            _ => {
                return Err(BatchParseError::InvalidRoot(
                    "an instruction file is an array, or an object with \"ops\"".to_string(),
                ))
            }
        };
        let mut ops = Vec::with_capacity(list.len());
        let mut ids: HashMap<String, usize> = HashMap::new();
        for (index, item) in list.into_iter().enumerate() {
            let op = parse_op(item).map_err(|(is_aabb, message)| BatchParseError::OpField {
                op: index,
                is_aabb,
                message,
            })?;
            if let BatchOp::Insert { id: Some(id), .. } = &op {
                if let Some(earlier) = ids.insert(id.clone(), index) {
                    return Err(BatchParseError::DuplicateId {
                        op: index,
                        earlier,
                        id: id.clone(),
                    });
                }
            }
            ops.push(op);
        }
        Ok(Self { user, comment, ops })
    }
}

fn take_string(object: &mut Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match object.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(other) => Err(format!("\"{key}\" must be a string, not {other}")),
    }
}

fn take_element(object: &mut Map<String, Value>, key: &str) -> Result<ElementRef, String> {
    let text = take_string(object, key)?.ok_or_else(|| format!("\"{key}\" is required"))?;
    ElementRef::parse(&text).map_err(|reason| format!("\"{key}\": {reason}"))
}

fn take_position(
    object: &mut Map<String, Value>,
    key: &str,
) -> Result<Option<BatchPosition>, String> {
    let position = match object.remove(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(word)) => match word.to_ascii_lowercase().as_str() {
            "last" => BatchPosition::Last,
            "first" => BatchPosition::First,
            other => {
                return Err(format!(
                    "\"{key}\": {other:?} is not a position: \"last\", \"first\", {{\"after\": e}} or {{\"before\": e}}"
                ))
            }
        },
        Some(Value::Object(mut anchor)) => {
            let after = take_string(&mut anchor, "after")?;
            let before = take_string(&mut anchor, "before")?;
            if let Some(stray) = anchor.keys().next() {
                return Err(format!(
                    "\"{key}\": unknown field {stray:?}; a position is {{\"after\": e}} or {{\"before\": e}}"
                ));
            }
            match (after, before) {
                (Some(after), None) => BatchPosition::After(
                    ElementRef::parse(&after).map_err(|r| format!("\"{key}\".after: {r}"))?,
                ),
                (None, Some(before)) => BatchPosition::Before(
                    ElementRef::parse(&before).map_err(|r| format!("\"{key}\".before: {r}"))?,
                ),
                _ => {
                    return Err(format!(
                        "\"{key}\": a position is either {{\"after\": e}} or {{\"before\": e}}"
                    ))
                }
            }
        }
        Some(other) => return Err(format!("\"{key}\": {other} is not a position")),
    };
    Ok(Some(position))
}

fn parse_attr_entry(name: String, value: Value) -> Result<AttrInput, String> {
    match value {
        Value::String(text) => Ok(AttrInput {
            name,
            text,
            hunk: false,
        }),
        Value::Object(mut spec) => {
            let text = take_string(&mut spec, "value")?
                .ok_or_else(|| format!("attrs.{name}: {{\"value\": …}} is required"))?;
            let hunk = match spec.remove("hunk") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(hunk)) => hunk,
                Some(other) => {
                    return Err(format!(
                        "attrs.{name}.hunk must be true or false, not {other}"
                    ))
                }
            };
            if let Some(stray) = spec.keys().next() {
                return Err(format!(
                    "attrs.{name}: unknown field {stray:?} beside \"value\" / \"hunk\""
                ));
            }
            Ok(AttrInput { name, text, hunk })
        }
        other => Err(format!(
            "attrs.{name}: a text, or {{\"value\": …, \"hunk\": true}}, not {other}"
        )),
    }
}

fn take_ordered_attrs(raw: Option<OrderedJson>) -> Result<Vec<AttrInput>, String> {
    let Some(attrs) = raw else {
        return Ok(Vec::new());
    };
    let OrderedJson::Object(entries) = attrs else {
        return Err("\"attrs\" must be an object of attribute name to text".to_string());
    };
    let mut out: Vec<AttrInput> = Vec::with_capacity(entries.len());
    for (name, value) in entries {
        let attr = parse_attr_entry(name, value.into_value())?;
        if let Some(existing) = out.iter_mut().find(|a| a.name == attr.name) {
            *existing = attr;
        } else {
            out.push(attr);
        }
    }
    Ok(out)
}

pub(crate) fn take_attrs(object: &mut Map<String, Value>) -> Result<Vec<AttrInput>, String> {
    let Some(attrs) = object.remove("attrs") else {
        return Ok(Vec::new());
    };
    let Value::Object(attrs) = attrs else {
        return Err("\"attrs\" must be an object of attribute name to text".to_string());
    };
    let mut out = Vec::with_capacity(attrs.len());
    for (name, value) in attrs {
        out.push(parse_attr_entry(name, value)?);
    }
    Ok(out)
}

pub(crate) fn take_aabb(object: &mut Map<String, Value>) -> Result<Option<[f64; 6]>, String> {
    let Some(value) = object.remove("aabb") else {
        return Ok(None);
    };
    let Value::Array(values) = value else {
        return Err("\"aabb\" must be an array of six numbers".into());
    };
    if values.len() != 6 {
        return Err("\"aabb\" must contain exactly six numbers".into());
    }
    let mut out = [0.0; 6];
    for (index, value) in values.into_iter().enumerate() {
        out[index] = value
            .as_f64()
            .ok_or_else(|| format!("aabb[{index}] must be a number"))?;
        if !out[index].is_finite() {
            return Err(format!("aabb[{index}] must be finite"));
        }
    }
    WorldAabb::from_mm(out).map_err(|e| format!("aabb: invalid AABB: {e}"))?;
    Ok(Some(out))
}

fn parse_op(item: OrderedJson) -> Result<BatchOp, (bool, String)> {
    let field_err = |msg: String| (false, msg);
    let aabb_err = |msg: String| (true, msg);
    let OrderedJson::Object(entries) = item else {
        let val = item.into_value();
        return Err(field_err(format!("an instruction is an object, not {val}")));
    };
    let mut object = Map::new();
    let mut raw_attrs = None;
    for (k, v) in entries {
        if k == "attrs" {
            raw_attrs = Some(v);
        } else {
            object.insert(k, v.into_value());
        }
    }
    let kind = take_string(&mut object, "op")
        .map_err(field_err)?
        .ok_or_else(|| field_err("\"op\" is required".to_string()))?;
    let kind_lc = kind.to_ascii_lowercase();
    if kind_lc != "insert" && kind_lc != "set" && kind_lc != "update" {
        if let Some(attrs) = raw_attrs.take() {
            object.insert("attrs".to_string(), attrs.into_value());
        }
    }
    let op = match kind_lc.as_str() {
        "insert" => BatchOp::Insert {
            id: take_string(&mut object, "id").map_err(field_err)?,
            owner: take_element(&mut object, "owner").map_err(field_err)?,
            noun: take_string(&mut object, "noun")
                .map_err(field_err)?
                .ok_or_else(|| field_err("\"noun\" is required".to_string()))?
                .trim()
                .to_ascii_uppercase(),
            name: take_string(&mut object, "name").map_err(field_err)?,
            attrs: take_ordered_attrs(raw_attrs).map_err(field_err)?,
            at: take_position(&mut object, "at").map_err(field_err)?,
            aabb: take_aabb(&mut object).map_err(aabb_err)?,
        },
        "set" | "update" => BatchOp::Set {
            refno: take_element(&mut object, "refno").map_err(field_err)?,
            attrs: take_ordered_attrs(raw_attrs).map_err(field_err)?,
            aabb: take_aabb(&mut object).map_err(aabb_err)?,
        },
        "rename" => BatchOp::Rename {
            refno: take_element(&mut object, "refno").map_err(field_err)?,
            name: take_string(&mut object, "name")
                .map_err(field_err)?
                .ok_or_else(|| field_err("\"name\" is required".to_string()))?,
        },
        "delete" => BatchOp::Delete {
            refno: take_element(&mut object, "refno").map_err(field_err)?,
        },
        "move" => BatchOp::Move {
            refno: take_element(&mut object, "refno").map_err(field_err)?,
            owner: take_element(&mut object, "owner").map_err(field_err)?,
            at: take_position(&mut object, "at")
                .map_err(field_err)?
                .unwrap_or(BatchPosition::Last),
            aabb: take_aabb(&mut object).map_err(aabb_err)?,
        },
        "reorder" => BatchOp::Reorder {
            refno: take_element(&mut object, "refno").map_err(field_err)?,
            at: take_position(&mut object, "at")
                .map_err(field_err)?
                .ok_or_else(|| field_err("\"at\" is required for a reorder".to_string()))?,
        },
        "reference" => BatchOp::Reference {
            group: take_element(&mut object, "group").map_err(field_err)?,
            member: take_element(&mut object, "member").map_err(field_err)?,
            at: take_position(&mut object, "at")
                .map_err(field_err)?
                .unwrap_or(BatchPosition::Last),
        },
        "unreference" => BatchOp::Unreference {
            group: take_element(&mut object, "group").map_err(field_err)?,
            member: take_element(&mut object, "member").map_err(field_err)?,
        },
        other => {
            return Err(field_err(format!(
                "\"op\": {other:?} is not an instruction: insert, set, rename, delete, move, reorder, reference, unreference"
            )))
        }
    };
    if let Some(stray) = object.keys().next() {
        let msg = format!("unknown field {stray:?} on a {kind}");
        return Err(if stray == "aabb" {
            aabb_err(msg)
        } else {
            field_err(msg)
        });
    }
    Ok(op)
}

/// Strongly typed record of an applied batch instruction.
#[derive(Debug, Clone, PartialEq)]
pub struct AppliedOp {
    pub index: usize,
    pub detail: AppliedOpDetail,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AppliedOpDetail {
    Insert {
        id: Option<String>,
        owner: RefNo,
        noun: String,
        name: Option<String>,
        attrs: Vec<String>,
        at: Option<MemberPosition>,
        aabb: Option<[f64; 6]>,
        given: RefNo,
        refno: RefNo,
        taken_in_latest: Option<bool>,
    },
    Set {
        refno: RefNo,
        attrs: Vec<String>,
        aabb: Option<[f64; 6]>,
    },
    Rename {
        refno: RefNo,
        name: String,
    },
    Delete {
        refno: RefNo,
    },
    Move {
        refno: RefNo,
        owner: RefNo,
        at: MemberPosition,
        aabb: Option<[f64; 6]>,
    },
    Reorder {
        refno: RefNo,
        at: MemberPosition,
    },
    Reference {
        group: RefNo,
        member: RefNo,
        at: MemberPosition,
    },
    Unreference {
        group: RefNo,
        member: RefNo,
    },
}

fn remap_refno(refno: &mut RefNo, remint: &HashMap<RefNo, RefNo>) {
    if let Some(&written) = remint.get(refno) {
        *refno = written;
    }
}

fn remap_position(at: &mut MemberPosition, remint: &HashMap<RefNo, RefNo>) {
    match at {
        MemberPosition::After(anchor) | MemberPosition::Before(anchor) => {
            remap_refno(anchor, remint);
        }
        MemberPosition::Last | MemberPosition::First => {}
    }
}

impl AppliedOp {
    pub fn kind(&self) -> &'static str {
        match &self.detail {
            AppliedOpDetail::Insert { .. } => "insert",
            AppliedOpDetail::Set { .. } => "set",
            AppliedOpDetail::Rename { .. } => "rename",
            AppliedOpDetail::Delete { .. } => "delete",
            AppliedOpDetail::Move { .. } => "move",
            AppliedOpDetail::Reorder { .. } => "reorder",
            AppliedOpDetail::Reference { .. } => "reference",
            AppliedOpDetail::Unreference { .. } => "unreference",
        }
    }

    /// Primary element refno targeted or created by this instruction, if any.
    pub fn primary_refno(&self) -> Option<RefNo> {
        match &self.detail {
            AppliedOpDetail::Insert { refno, .. }
            | AppliedOpDetail::Set { refno, .. }
            | AppliedOpDetail::Rename { refno, .. }
            | AppliedOpDetail::Delete { refno }
            | AppliedOpDetail::Move { refno, .. }
            | AppliedOpDetail::Reorder { refno, .. } => Some(*refno),
            AppliedOpDetail::Reference { .. } | AppliedOpDetail::Unreference { .. } => None,
        }
    }

    /// Rewrite live references in this instruction after merge reminting while
    /// keeping `Insert.given` intact as the originally allocated number.
    pub fn apply_reminting(&mut self, remint: &HashMap<RefNo, RefNo>) {
        match &mut self.detail {
            AppliedOpDetail::Insert {
                owner,
                at,
                refno,
                ..
            } => {
                remap_refno(owner, remint);
                remap_refno(refno, remint);
                if let Some(at) = at {
                    remap_position(at, remint);
                }
            }
            AppliedOpDetail::Set { refno, .. }
            | AppliedOpDetail::Rename { refno, .. }
            | AppliedOpDetail::Delete { refno } => {
                remap_refno(refno, remint);
            }
            AppliedOpDetail::Move { refno, owner, at, .. } => {
                remap_refno(refno, remint);
                remap_refno(owner, remint);
                remap_position(at, remint);
            }
            AppliedOpDetail::Reorder { refno, at } => {
                remap_refno(refno, remint);
                remap_position(at, remint);
            }
            AppliedOpDetail::Reference { group, member, at } => {
                remap_refno(group, remint);
                remap_refno(member, remint);
                remap_position(at, remint);
            }
            AppliedOpDetail::Unreference { group, member } => {
                remap_refno(group, remint);
                remap_refno(member, remint);
            }
        }
    }
}

/// Output of applying all [`BatchOp`] items onto a [`Transaction`].
#[derive(Debug, Clone, Default)]
pub struct AppliedBatch {
    pub ops: Vec<AppliedOp>,
    pub inserts: Vec<(usize, RefNo)>,
}

impl AppliedBatch {
    /// Update all live refnos from `remint` (preserving `Insert.given`).
    pub fn apply_reminting(&mut self, reminted: &[(RefNo, RefNo)]) {
        if reminted.is_empty() {
            return;
        }
        let map: HashMap<RefNo, RefNo> = reminted.iter().copied().collect();
        for op in &mut self.ops {
            op.apply_reminting(&map);
        }
    }

    /// Check which inserts already exist in a newer `latest` snapshot.
    pub fn mark_taken_in_latest(
        &mut self,
        latest: &mut ReadOnlyEngine,
    ) -> Result<Vec<(usize, RefNo, bool)>, crate::error::E3dReaderError> {
        let mut results = Vec::with_capacity(self.inserts.len());
        for &(index, given) in &self.inserts {
            let taken = latest.find_element(given)?.is_some();
            if let Some(AppliedOp {
                detail: AppliedOpDetail::Insert { taken_in_latest, .. },
                ..
            }) = self.ops.get_mut(index)
            {
                *taken_in_latest = Some(taken);
            }
            results.push((index, given, taken));
        }
        Ok(results)
    }
}

/// Failure while resolving or applying one instruction onto a [`Transaction`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("op #{op} ({context}): {reason}")]
pub struct BatchApplyError {
    pub op: usize,
    pub context: String,
    pub reason: String,
}

fn resolve_element(
    tx: &mut Transaction<'_>,
    ids: &HashMap<String, RefNo>,
    element: &ElementRef,
    action: &'static str,
) -> Result<RefNo, String> {
    let refno = match element {
        ElementRef::RefNo(refno) => *refno,
        ElementRef::Id(id) => ids
            .get(id)
            .copied()
            .ok_or_else(|| format!("@{id}: no earlier insert in this file has id {id:?}"))?,
        ElementRef::Name(name) if name == "/*" => tx
            .world()
            .map_err(|e| format!("/*: {e}"))?
            .ok_or_else(|| "/*: the database indexes no WORL".to_string())?,
        ElementRef::Name(name) => {
            let resolved = tx
                .find_by_name(name)
                .map_err(|e| format!("{name}: {e}"))?
                .ok_or_else(|| format!("{name}: no element of the base session is so named (an element inserted in this file is named by its @id)"))?;
            tx.note_operand(resolved);
            return Ok(resolved);
        }
    };
    // Numeric references and @ids can outlive the element they identify.
    tx.draft_noun(refno, action).map_err(|e| match e {
        TransactionError::NotFound { .. } => format!(
            "={refno} is not indexed in the base session (an element inserted in this file is named by its @id)"
        ),
        other => other.to_string(),
    })?;
    tx.note_operand(refno);
    Ok(refno)
}

fn resolve_position(
    tx: &mut Transaction<'_>,
    ids: &HashMap<String, RefNo>,
    at: &BatchPosition,
) -> Result<MemberPosition, String> {
    Ok(match at {
        BatchPosition::Last => MemberPosition::Last,
        BatchPosition::First => MemberPosition::First,
        BatchPosition::After(anchor) => {
            MemberPosition::After(resolve_element(tx, ids, anchor, "used as an anchor")?)
        }
        BatchPosition::Before(anchor) => {
            MemberPosition::Before(resolve_element(tx, ids, anchor, "used as an anchor")?)
        }
    })
}

pub(crate) fn set_attr(tx: &mut Transaction<'_>, refno: RefNo, attr: &AttrInput) -> Result<(), String> {
    let result = if attr.hunk {
        tx.set_hunk(refno, &attr.name, &attr.text)
    } else {
        tx.set(refno, &attr.name, &attr.text)
    };
    result.map_err(|e| match e {
        TransactionError::Value { .. }
        | TransactionError::Dictionary(_)
        | TransactionError::NotAHunk { .. } => e.to_string(),
        other => {
            let mut shown = attr.text.chars().take(40).collect::<String>();
            if shown.len() < attr.text.len() {
                shown.push('…');
            }
            format!(
                "{} = {shown:?}{}: {other}",
                attr.name,
                if attr.hunk { " (as a hunk)" } else { "" }
            )
        }
    })
}

/// Apply all declarative [`BatchOp`] instructions onto `tx` using `tx`'s own
/// live transactional view, returning all successfully applied instructions.
pub fn apply_batch(
    tx: &mut Transaction<'_>,
    ops: &[BatchOp],
) -> Result<AppliedBatch, BatchApplyError> {
    let mut applied = AppliedBatch::default();
    apply_batch_into(tx, ops, &mut applied)?;
    Ok(applied)
}

/// Apply all declarative [`BatchOp`] instructions onto `tx`, appending each
/// successfully executed instruction into `applied` even if a later operation fails.
/// On rejection the failing instruction leaves no draft, name or membership
/// changes. The successfully applied prefix remains available to the caller.
pub fn apply_batch_into(
    tx: &mut Transaction<'_>,
    ops: &[BatchOp],
    applied: &mut AppliedBatch,
) -> Result<(), BatchApplyError> {
    apply_batch_checked(tx, ops, applied, |_, _| Ok(()))
}

/// Resolved records a project must validate before this instruction changes them.
pub(super) enum BatchTarget<'a> {
    Insert { owner: RefNo, noun: &'a str },
    Set(RefNo),
    Rename(RefNo),
    Delete(RefNo),
    Move { target: RefNo, owner: RefNo },
    Reorder(RefNo),
    Group(RefNo),
}

use super::integrity::protect as protect_connected;

pub(super) fn apply_batch_checked<E: From<BatchApplyError>>(
    tx: &mut Transaction<'_>,
    ops: &[BatchOp],
    applied: &mut AppliedBatch,
    mut check: impl FnMut(&mut Transaction<'_>, BatchTarget<'_>) -> Result<(), E>,
) -> Result<(), E> {
    let mut ids: HashMap<String, RefNo> = HashMap::new();
    applied.ops.reserve(ops.len());

    for (index, op) in ops.iter().enumerate() {
        let detail = tx.instruction(|tx| {
            apply_instruction(tx, op, index, &mut ids, &mut check)
        })?;
        tx.batch_checks.managed = true;
        if let AppliedOpDetail::Insert { refno, .. } = &detail {
            applied.inserts.push((index, *refno));
        }
        applied.ops.push(AppliedOp { index, detail });
    }
    Ok(())
}

fn apply_instruction<E: From<BatchApplyError>>(
    tx: &mut Transaction<'_>,
    op: &BatchOp,
    index: usize,
    ids: &mut HashMap<String, RefNo>,
    check: &mut impl FnMut(&mut Transaction<'_>, BatchTarget<'_>) -> Result<(), E>,
) -> Result<AppliedOpDetail, E> {
    let refused = |context: String, reason: String| BatchApplyError {
        op: index,
        context,
        reason,
    };
    let detail = match op {
        BatchOp::Insert {
            id,
            owner,
            noun,
            name,
            attrs,
            at,
            aabb,
        } => {
            let what = format!("insert {noun} under {owner}");
            let owner_refno = resolve_element(tx, ids, owner, "an owner")
                .map_err(|r| refused(what.clone(), r))?;
            check(
                tx,
                BatchTarget::Insert {
                    owner: owner_refno,
                    noun,
                },
            )?;
            if tx.noun_of(owner_refno).map_err(|e| refused(what.clone(), e.to_string()))?
                == e3d_attlib::db1_hash("BRAN")
            {
                protect_connected(tx, owner_refno).map_err(|e| refused(what.clone(), e))?;
            }
            let noun_hash = e3d_attlib::db1_hash(noun);
            let refno = tx
                .insert(owner_refno, noun_hash, name.as_deref(), |_, _| Ok(()))
                .map_err(|e| refused(what.clone(), e.to_string()))?;
            for attr in attrs {
                super::integrity::qualify_attr(tx, refno, attr)
                    .and_then(|()| set_attr(tx, refno, attr))
                    .map_err(|r| refused(format!("{what}: {}", attr.name), r))?;
            }
            if let Some(aabb) = aabb {
                tx.set_aabb(refno, *aabb)
                    .map_err(|e| refused(what.clone(), e.to_string()))?;
            }
            let resolved_at = match at {
                Some(at) => {
                    let position =
                        resolve_position(tx, ids, at).map_err(|r| refused(what.clone(), r))?;
                    tx.reorder(refno, position).map_err(|e| {
                        refused(
                            format!("{what} at {}", format_position(&position)),
                            e.to_string(),
                        )
                    })?;
                    Some(position)
                }
                None => None,
            };
            if let Some(id) = id {
                ids.insert(id.clone(), refno);
            }
            AppliedOpDetail::Insert {
                id: id.clone(),
                owner: owner_refno,
                noun: noun.clone(),
                name: name.clone(),
                attrs: attrs.iter().map(|a| a.name.clone()).collect(),
                at: resolved_at,
                aabb: *aabb,
                given: refno,
                refno,
                taken_in_latest: None,
            }
        }
        BatchOp::Set { refno, attrs, aabb } => {
            let what = format!("set {refno}");
            let target = resolve_element(tx, ids, refno, "set")
                .map_err(|r| refused(what.clone(), r))?;
            if aabb.is_some() || attrs.iter().any(|a| super::integrity::touches_geometry(&a.name)) {
                protect_connected(tx, target).map_err(|e| refused(what.clone(), e))?;
            }
            check(tx, BatchTarget::Set(target))?;
            for attr in attrs {
                super::integrity::qualify_attr(tx, target, attr)
                    .and_then(|()| set_attr(tx, target, attr))
                    .map_err(|r| refused(format!("set {target} {}", attr.name), r))?;
            }
            if let Some(aabb) = aabb {
                tx.set_aabb(target, *aabb)
                    .map_err(|e| refused(what.clone(), e.to_string()))?;
            }
            AppliedOpDetail::Set {
                refno: target,
                attrs: attrs.iter().map(|a| a.name.clone()).collect(),
                aabb: *aabb,
            }
        }
        BatchOp::Rename { refno, name } => {
            let what = format!("rename {refno} {name}");
            let target = resolve_element(tx, ids, refno, "renamed")
                .map_err(|r| refused(what.clone(), r))?;
            check(tx, BatchTarget::Rename(target))?;
            tx.rename(target, name)
                .map_err(|e| refused(what, e.to_string()))?;
            AppliedOpDetail::Rename {
                refno: target,
                name: name.clone(),
            }
        }
        BatchOp::Delete { refno } => {
            let what = format!("delete {refno}");
            let target = resolve_element(tx, ids, refno, "deleted")
                .map_err(|r| refused(what.clone(), r))?;
            protect_connected(tx, target).map_err(|e| refused(what.clone(), e))?;
            check(tx, BatchTarget::Delete(target))?;
            tx.delete(target)
                .map_err(|e| refused(what, e.to_string()))?;
            AppliedOpDetail::Delete { refno: target }
        }
        BatchOp::Move {
            refno,
            owner,
            at,
            aabb,
        } => {
            let what = format!("move {refno} under {owner}");
            let target = resolve_element(tx, ids, refno, "moved")
                .map_err(|r| refused(what.clone(), r))?;
            let owner_refno = resolve_element(tx, ids, owner, "an owner")
                .map_err(|r| refused(what.clone(), r))?;
            let position =
                resolve_position(tx, ids, at).map_err(|r| refused(what.clone(), r))?;
            protect_connected(tx, target).map_err(|e| refused(what.clone(), e))?;
            check(
                tx,
                BatchTarget::Move {
                    target,
                    owner: owner_refno,
                },
            )?;
            if tx.noun_of(owner_refno).map_err(|e| refused(what.clone(), e.to_string()))?
                == e3d_attlib::db1_hash("BRAN")
            {
                protect_connected(tx, owner_refno).map_err(|e| refused(what.clone(), e))?;
            }
            tx.move_to(target, owner_refno, position)
                .map_err(|e| refused(what, e.to_string()))?;
            if let Some(aabb) = aabb {
                tx.set_aabb(target, *aabb)
                    .map_err(|e| refused(format!("move {target}"), e.to_string()))?;
            }
            AppliedOpDetail::Move {
                refno: target,
                owner: owner_refno,
                at: position,
                aabb: *aabb,
            }
        }
        BatchOp::Reorder { refno, at } => {
            let what = format!("reorder {refno}");
            let target = resolve_element(tx, ids, refno, "reordered")
                .map_err(|r| refused(what.clone(), r))?;
            let position =
                resolve_position(tx, ids, at).map_err(|r| refused(what.clone(), r))?;
            protect_connected(tx, target).map_err(|e| refused(what.clone(), e))?;
            check(tx, BatchTarget::Reorder(target))?;
            tx.reorder(target, position)
                .map_err(|e| refused(what, e.to_string()))?;
            AppliedOpDetail::Reorder {
                refno: target,
                at: position,
            }
        }
        BatchOp::Reference { group, member, at } => {
            let what = format!("reference {member} in {group}");
            let group_refno = resolve_element(tx, ids, group, "a reference list")
                .map_err(|r| refused(what.clone(), r))?;
            let member_refno = resolve_element(tx, ids, member, "referenced")
                .map_err(|r| refused(what.clone(), r))?;
            let position =
                resolve_position(tx, ids, at).map_err(|r| refused(what.clone(), r))?;
            check(tx, BatchTarget::Group(group_refno))?;
            tx.add_reference_member(group_refno, member_refno, position)
                .map_err(|e| refused(what, e.to_string()))?;
            AppliedOpDetail::Reference {
                group: group_refno,
                member: member_refno,
                at: position,
            }
        }
        BatchOp::Unreference { group, member } => {
            let what = format!("unreference {member} from {group}");
            let group_refno = resolve_element(tx, ids, group, "a reference list")
                .map_err(|r| refused(what.clone(), r))?;
            let member_refno = resolve_element(tx, ids, member, "referenced")
                .map_err(|r| refused(what.clone(), r))?;
            check(tx, BatchTarget::Group(group_refno))?;
            tx.remove_reference_member(group_refno, member_refno)
                .map_err(|e| refused(what, e.to_string()))?;
            AppliedOpDetail::Unreference {
                group: group_refno,
                member: member_refno,
            }
        }
    };
    Ok(detail)
}

fn format_position(at: &MemberPosition) -> String {
    match at {
        MemberPosition::Last => "\"last\"".to_string(),
        MemberPosition::First => "\"first\"".to_string(),
        MemberPosition::After(anchor) => format!("{{\"after\":\"{anchor}\"}}"),
        MemberPosition::Before(anchor) => format!("{{\"before\":\"{anchor}\"}}"),
    }
}

/// Attribute a spatial staging/commit error back to the batch instruction indices
/// responsible (lazily walking base ancestors only when an error actually fires).
pub fn attribute_source_ops(
    db_path: &Path,
    base_sesno: u32,
    error: &TransactionError,
    applied: &[AppliedOp],
) -> Vec<usize> {
    let TransactionError::Spatial(spatial) = error else {
        return Vec::new();
    };
    let mut refs = Vec::new();
    match spatial {
        SpatialError::MissingAabb(missing) => {
            refs.extend(missing.iter().map(|m| m.given_as.unwrap_or(m.refno)));
        }
        SpatialError::UndecodableAttr { refno, .. } | SpatialError::OutOfRange { refno, .. } => {
            refs.push(*refno)
        }
        _ => {}
    }
    if refs.is_empty() {
        return Vec::new();
    }
    if let Ok(mut base) = ReadOnlyEngine::open_at(db_path, SessionSelector::Exact(base_sesno)) {
        for r in refs.clone() {
            let mut at = r;
            let mut seen = HashSet::new();
            while seen.insert(at) {
                let Ok(Some(record)) = base.find_element(at) else {
                    break;
                };
                at = record.header().owner;
                if !at.is_valid() {
                    break;
                }
                refs.push(at);
            }
        }
    }
    applied
        .iter()
        .filter(|op| op.primary_refno().is_some_and(|r| refs.contains(&r)))
        .map(|op| op.index)
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::record::template::TemplateProvider;
    use crate::spatial::SpatialPolicy;
    use proptest::prelude::*;
    use serde_json::json;
    use std::fs::File;
    use std::io::Write as _;
    use std::path::PathBuf;

    proptest! {
        #[test]
        fn valid_aabb_roundtrips(x in -100000i32..100000, width in 0u32..10000) {
            let values = [x as f64, 2., 3., x as f64 + width as f64, 2., 3.];
            let json_str = serde_json::to_string(&json!([{"op": "set", "refno": "1/1", "aabb": values}])).unwrap();
            let spec = BatchSpec::from_json_str(&json_str).unwrap();
            prop_assert_eq!(
                spec.ops,
                vec![BatchOp::Set {
                    refno: ElementRef::RefNo(RefNo::new(1, 1)),
                    attrs: vec![],
                    aabb: Some(values),
                }]
            );
        }

        #[test]
        fn wrong_lengths_and_reversed_axes_are_rejected(length in 0usize..12, axis in 0usize..3) {
            let wrong = serde_json::to_string(&json!([{"op": "set", "refno": "1/1", "aabb": vec![0.; length]}])).unwrap();
            prop_assert_eq!(BatchSpec::from_json_str(&wrong).is_ok(), length == 6);
            let mut values = [0.; 6];
            values[axis] = 1.;
            let reversed = serde_json::to_string(&json!([{"op": "set", "refno": "1/1", "aabb": values}])).unwrap();
            let is_aabb_err = matches!(
                BatchSpec::from_json_str(&reversed),
                Err(BatchParseError::OpField { op: 0, is_aabb: true, .. })
            );
            prop_assert!(is_aabb_err);
        }
    }

    #[test]
    fn only_insert_set_and_move_accept_aabb() {
        for mut op in [
            json!({"op":"insert","owner":"1/1","noun":"BOX"}),
            json!({"op":"set","refno":"1/1"}),
            json!({"op":"move","refno":"1/1","owner":"1/2"}),
        ] {
            op["aabb"] = json!([0, 0, 0, 1, 1, 1]);
            assert!(BatchSpec::from_json_str(&Value::Array(vec![op]).to_string()).is_ok());
        }
        for mut op in [
            json!({"op":"rename","refno":"1/1","name":"/X"}),
            json!({"op":"delete","refno":"1/1"}),
            json!({"op":"reorder","refno":"1/1","at":"first"}),
            json!({"op":"reference","group":"1/1","member":"1/2"}),
            json!({"op":"unreference","group":"1/1","member":"1/2"}),
        ] {
            op["aabb"] = json!([0, 0, 0, 1, 1, 1]);
            assert!(matches!(
                BatchSpec::from_json_str(&Value::Array(vec![op]).to_string()),
                Err(BatchParseError::OpField {
                    op: 0,
                    is_aabb: true,
                    ..
                })
            ));
        }
        let stray_other = json!({"op":"delete","refno":"1/1","extra":1});
        assert!(matches!(
            BatchSpec::from_json_str(&Value::Array(vec![stray_other]).to_string()),
            Err(BatchParseError::OpField {
                op: 0,
                is_aabb: false,
                ..
            })
        ));
    }

    #[test]
    fn from_json_str_classifies_aabb_separately_from_setup_errors_and_strips_bom() {
        let bad_aabb = "\u{feff}[{\"op\":\"set\",\"refno\":\"=1/2\",\"aabb\":[1,2,3]}]";
        assert!(matches!(
            BatchSpec::from_json_str(bad_aabb),
            Err(BatchParseError::OpField {
                op: 0,
                is_aabb: true,
                ..
            })
        ));

        let non_aabb_mention = "{\"ops\":[], \"file_aabb_note\": true}";
        assert!(matches!(
            BatchSpec::from_json_str(non_aabb_mention),
            Err(BatchParseError::InvalidRoot(_))
        ));
    }

    #[test]
    fn apply_reminting_rewrites_live_fields_and_preserves_given() {
        let given = RefNo::new(24384, 9001);
        let written = RefNo::new(24384, 9999);
        let owner = RefNo::new(24384, 1);
        let mut batch = AppliedBatch {
            ops: vec![
                AppliedOp {
                    index: 0,
                    detail: AppliedOpDetail::Insert {
                        id: Some("x".into()),
                        owner,
                        noun: "BOX".into(),
                        name: None,
                        attrs: vec![],
                        at: Some(MemberPosition::After(given)),
                        aabb: None,
                        given,
                        refno: given,
                        taken_in_latest: Some(true),
                    },
                },
                AppliedOp {
                    index: 1,
                    detail: AppliedOpDetail::Reference {
                        group: given,
                        member: owner,
                        at: MemberPosition::Before(given),
                    },
                },
            ],
            inserts: vec![(0, given)],
        };
        batch.apply_reminting(&[(given, written)]);
        match &batch.ops[0].detail {
            AppliedOpDetail::Insert {
                given: g,
                refno: r,
                at,
                ..
            } => {
                assert_eq!(*g, given, "given must retain the originally allocated refno");
                assert_eq!(*r, written, "refno must be updated to the reminted value");
                assert_eq!(*at, Some(MemberPosition::After(written)));
            }
            other => panic!("unexpected op detail: {other:?}"),
        }
        assert_eq!(
            batch.ops[1].detail,
            AppliedOpDetail::Reference {
                group: written,
                member: owner,
                at: MemberPosition::Before(written),
            }
        );
    }

    pub(crate) fn write_synthetic_world_db(dir: &Path) -> (PathBuf, RefNo, RefNo) {
        const WORDS_PER_PAGE: u32 = 512;
        const PAGE_BYTES: usize = WORDS_PER_PAGE as usize * 4;
        const INDEX_NOUN: u32 = 13_387_743;
        let put = |page: &mut [u8], offset: usize, value: u32| {
            page[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
        };
        let dbno = 1_000_u32;
        let primary = (dbno & 0x1FFF) | (1 << 13);
        let world = RefNo::new(primary, 0);
        let site = RefNo::new(primary, 1);
        let mut pages = vec![vec![0_u8; PAGE_BYTES]; 4];

        // Page 0 descriptor
        put(&mut pages[0], 0x08, dbno);
        put(&mut pages[0], 0x28, 1);
        put(&mut pages[0], 0x2C, 1);
        put(&mut pages[0], 0x30, 1);
        put(&mut pages[0], 0x34, WORDS_PER_PAGE);
        put(&mut pages[0], 0x38, primary);

        // Page 1 session page pointing index root at page 2 (and bucket page_no = 1 so allocator ignores empty table)
        put(&mut pages[1], 0x00, 3);
        put(&mut pages[1], 0x04, u32::MAX);
        put(&mut pages[1], 0x0C, 7);
        put(&mut pages[1], 0x1C, 2);
        put(&mut pages[1], 0x20, 1);

        // Page 2 index leaf with WORL at word 20 and existing SITE at word 42
        put(&mut pages[2], 0x00, 5);
        for (i, v) in [INDEX_NOUN, 0, 2, 2, 0, WORDS_PER_PAGE - 15]
            .into_iter()
            .enumerate()
        {
            put(&mut pages[2], (i + 1) * 4, v);
        }
        for (i, v) in [
            world.word0,
            world.word1,
            3,
            (20_u32 << 12) | 1,
            site.word0,
            site.word1,
            3,
            (42_u32 << 12) | 1,
        ]
        .into_iter()
        .enumerate()
        {
            put(&mut pages[2], (7 + i) * 4, v);
        }

        // Page 3 records: WORL at word 20 (byte 40) and SITE at word 42 (byte 84)
        put(&mut pages[3], 0x00, 7);
        for (i, v) in [
            11,
            world.word0,
            world.word1,
            e3d_attlib::db1_hash("WORL"),
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ]
        .into_iter()
        .enumerate()
        {
            put(&mut pages[3], 40 + i * 4, v);
        }
        for (i, v) in [
            11,
            site.word0,
            site.word1,
            e3d_attlib::db1_hash("SITE"),
            world.word0,
            world.word1,
            0,
            0,
            0,
            0,
            0,
        ]
        .into_iter()
        .enumerate()
        {
            put(&mut pages[3], 84 + i * 4, v);
        }

        let path = dir.join("syn1000_0001");
        let mut file = File::create(&path).unwrap();
        for p in pages {
            file.write_all(&p).unwrap();
        }
        file.flush().unwrap();
        (path, world, site)
    }

    #[test]
    fn transaction_live_view_tracks_set_name_insert_attrs_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let (db, world, base_site) = write_synthetic_world_db(dir.path());
        let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31/binaries/desvir.dat");
        let mut templates = TemplateProvider::open(&schema, Some(0x000B_0692)).unwrap();

        let mut tx = Transaction::open(&db, &mut templates)
            .unwrap()
            .with_spatial(SpatialPolicy::Off);
        assert_eq!(tx.world().unwrap(), Some(world));
        assert!(tx.contains(world).unwrap());
        assert!(tx.contains(base_site).unwrap());

        let spec = BatchSpec::from_json_str(&format!(
            r#"[
              {{"op":"insert","id":"s1","owner":"/*","noun":"SITE","attrs":{{"NAME":"/SITE-A"}}}},
              {{"op":"set","refno":"/SITE-A","attrs":{{"NAME":"/SITE-B"}}}},
              {{"op":"insert","id":"z1","owner":"/SITE-B","noun":"ZONE","name":"/ZONE-Z"}},
              {{"op":"delete","refno":"={base_site}"}}
            ]"#
        ))
        .unwrap();

        // Op 0: attrs.NAME "/SITE-A" resolves in live view.
        let b0 = apply_batch(&mut tx, &spec.ops[..1]).unwrap();
        let site = match b0.ops[0].detail {
            AppliedOpDetail::Insert { refno, .. } => refno,
            _ => panic!(),
        };
        assert_eq!(tx.find_by_name("/SITE-A").unwrap(), Some(site));
        assert!(tx.contains(site).unwrap());

        // Op 1..2: Set("NAME") moves "/SITE-A" -> "/SITE-B" and withdraws "/SITE-A".
        let ids = HashMap::from([("s1".to_string(), site)]);
        assert_eq!(
            resolve_element(&mut tx, &ids, &ElementRef::Name("/SITE-A".into()), "read").unwrap(),
            site
        );
        let b1 = apply_batch(&mut tx, &spec.ops[1..3]).unwrap();
        assert_eq!(tx.find_by_name("/SITE-A").unwrap(), None);
        assert_eq!(tx.find_by_name("/SITE-B").unwrap(), Some(site));
        let zone = match b1.ops[1].detail {
            AppliedOpDetail::Insert { refno, .. } => refno,
            _ => panic!(),
        };
        assert_eq!(tx.find_by_name("/ZONE-Z").unwrap(), Some(zone));

        // Op 3: Delete drops `contains` while still keeping refno known to Transaction::Deleted.
        apply_batch(&mut tx, &spec.ops[3..]).unwrap();
        assert!(!tx.contains(base_site).unwrap());
        assert!(tx.is_known_refno(base_site).unwrap());
    }

    #[test]
    fn from_json_str_preserves_attr_key_order() {
        let parsed = BatchSpec::from_json_str(
            r#"{
                "ops": [
                    {
                        "op": "set",
                        "refno": "=24384/1",
                        "attrs": {
                            "TPRESS": "6.5",
                            "PLANU": "N1-PLANU"
                        }
                    }
                ]
            }"#,
        )
        .unwrap();
        let names: Vec<&str> = match &parsed.ops[0] {
            BatchOp::Set { attrs, .. } => attrs.iter().map(|a| a.name.as_str()).collect(),
            other => panic!("expected Set op, got {other:?}"),
        };
        assert_eq!(names, vec!["TPRESS", "PLANU"]);

        let dup_spec = BatchSpec::from_json_str(
            r#"{"ops": [{"op": "set", "refno": "=24384/1", "attrs": {"TPRESS": "1", "PLANU": "X", "TPRESS": "6.5"}}]}"#,
        )
        .unwrap();
        let dup_pairs: Vec<(&str, &str)> = match &dup_spec.ops[0] {
            BatchOp::Set { attrs, .. } => attrs
                .iter()
                .map(|a| (a.name.as_str(), a.text.as_str()))
                .collect(),
            other => panic!("expected Set op, got {other:?}"),
        };
        assert_eq!(dup_pairs, vec![("TPRESS", "6.5"), ("PLANU", "X")]);

        let proj_batch = BatchSpec::from_project_batch_json_str(
            r#"{"kind":"batch","ops":[{"op":"set","refno":"=24384/1","attrs":{"TPRESS":"6.5","PLANU":"N1"}}]}"#,
        )
        .unwrap();
        let proj_names: Vec<&str> = match &proj_batch.ops[0] {
            BatchOp::Set { attrs, .. } => attrs.iter().map(|a| a.name.as_str()).collect(),
            other => panic!("expected Set op, got {other:?}"),
        };
        assert_eq!(proj_names, vec!["TPRESS", "PLANU"]);
        assert!(BatchSpec::from_json_str(
            r#"{"kind":"batch","ops":[{"op":"set","refno":"=24384/1","attrs":{"TPRESS":"6.5"}}]}"#,
        )
        .is_err());

        let dir = tempfile::tempdir().unwrap();
        let (db, world, _) = write_synthetic_world_db(dir.path());
        let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31/binaries/desvir.dat");
        let mut templates = TemplateProvider::open(&schema, Some(0x000B_0692)).unwrap();

        let mut tx = Transaction::open(&db, &mut templates)
            .unwrap()
            .with_spatial(SpatialPolicy::Off);
        // Use reverse-alphabetical TPRESS before PLANU to catch any alphabetical reordering regression.
        let pipe_spec = BatchSpec::from_json_str(&format!(
            r#"{{
                "ops": [
                    {{"op":"insert","id":"s","owner":"={world}","noun":"SITE"}},
                    {{"op":"insert","id":"z","owner":"@s","noun":"ZONE"}},
                    {{"op":"insert","id":"p","owner":"@z","noun":"PIPE","attrs":{{"TPRESS":"6.5","PLANU":"SECOND"}}}}
                ]
            }}"#,
        ))
        .unwrap();
        let applied = apply_batch(&mut tx, &pipe_spec.ops).unwrap();
        let pipe = match applied.ops[2].detail {
            AppliedOpDetail::Insert { refno, .. } => refno,
            _ => panic!(),
        };
        let hashes: Vec<u32> = tx
            .draft_mut(pipe, "inspect")
            .unwrap()
            .parse_explicit_fields()
            .into_iter()
            .map(|(h, _, _)| h)
            .collect();
        let tpress_pos = hashes
            .iter()
            .position(|&h| h == e3d_attlib::db1_hash("TPRESS"))
            .unwrap();
        let planu_pos = hashes
            .iter()
            .position(|&h| h == e3d_attlib::db1_hash("PLANU"))
            .unwrap();
        assert!(
            tpress_pos < planu_pos,
            "expected TPRESS before PLANU in explicit stream, hashes={hashes:?}"
        );
    }
}
