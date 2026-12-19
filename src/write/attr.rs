//! Setting an attribute on a [`RecordDraft`] by its descriptor — the inverse
//! of [`crate::engine::extract_parsed_element_with_descriptors`].
//!
//! A noun's template says, for every attribute, its storage type, how many
//! elements it may hold and — when the value lives in the implicit region —
//! the word the slot starts at (`encoded_location & 0xFFFFF`, the wide
//! column) and how many words the slot has. [`set_attribute`] takes a
//! [`DescriptorValue`] the read side would produce and lays it down where the
//! descriptor says, in the shape the read side decodes:
//!
//! | storage type | shape | implicit slot | explicit field (`type << 10`) |
//! |---|---|---|---|
//! | 2 real, 6 real array | `f64`, two Fortran-ordered words | value; `[n][2n]` | same |
//! | 3 word, 7 word array, 18 | one word | value; `[n][n]` | same |
//! | 4 ref, 8 ref array, 16, 17 | two words | value; `[n][2n]` | same |
//! | 5 bool | one bit of the slot word, `location >> 20` | read-modify-write | `[0 \| 1]` |
//! | 9 bool array | 32 to a word | `[n][ceil(n/32)]` | same |
//! | 10, 15 text | four bytes to a word, NUL-padded | `[bytes][ceil(bytes/4)]` | same |
//! | 14 record | `stride` words per element | `[n][n·stride]` | verbatim |
//! | 19 string list | `[n] { [i][words][bytes][packed text] }*` ([`crate::record::hunk`]) | the buffer | the buffer, no count word |
//!
//! Only what the value needs is written: an implicit slot's words past the
//! count and elements keep whatever they held, the way `4SCEA` leaves them,
//! and a record read off the disk and written back through this comes out
//! word for word the same for every non-zero value and every attribute whose
//! descriptor word 6 (`compact.flags`) bit 1 permits explicit zeros; setting
//! an explicit attribute with `compact.flags & 2 == 0` to zero omits it on
//! insert and physically deletes it if present (`4SCEA` / `4RCEDA`).
//! [`DescriptorValue::Unset`] writes the unset marker into an implicit slot
//! and removes an explicit field, which is what makes the read side fall back
//! to the noun's default.
//!
//! What the read side collapses, this takes back the way it came: a one-word
//! `Word { raw }` is its raw word, a `Bool` on a one-word slot is 0 or 1, an
//! angle attribute's `Real` degrees are the signed centidegrees the word
//! stores, a `TextList` is the string-list buffer (an empty list unsets, as
//! a length-0 value does in `4SCEA`), and a `RawWords` value is the elements
//! of an implicit slot but the whole data of an explicit field whose type the
//! stream decoder hands over raw (14, 17, 18 …), because that is exactly what
//! it handed over.
//!
//! Records are written in the **wide** layout only, the one every element of
//! the corpus uses; a compact record (format-word bit 29 clear) is refused.
//! Text is stored as the header's `FORMAT` says ([`crate::record::text`]):
//! its UTF-8 bytes under `FORMAT 1`, the project code page in `&~ … &` runs
//! under any other, the count word being the stored byte count either way.

use crate::record::descriptor::{descriptor_is_array, DescriptorValue, StorageShape, UNSET_SENTINELS};
use crate::record::element::ParsedElement;
use crate::record::explicit::ExplicitValue;
use crate::record::hunk;
use crate::record::template::{NounTemplate, TemplateAttr, WIDE_LAYOUT_FLAG};
use crate::record::text::{self, TextEncodeError, TextFormat};
use crate::refno::RefNo;

use super::record::{RecordDraft, RecordEncodeError};
use super::reverse::REFERENCE_ARRAY_STORAGE_TYPE;

/// The word written where an implicit value is unset. `core.dll` treats both
/// [`crate::record::descriptor::UNSET_SENTINELS`] alike on read;
/// `sub_5AB4CF0` fills what it did not read with this one.
pub const UNSET_WORD: u32 = 0x8000_0001;

/// Word range containing complete references only. Never interpret the count
/// word or unused capacity as part of a RefNo.
pub(super) fn reference_range(words: &[u32], array: bool) -> Option<std::ops::Range<usize>> {
    if !array {
        return (words.len() == 2).then_some(0..2);
    }
    let count = *words.first()?;
    if UNSET_SENTINELS.contains(&count) {
        return Some(1..1);
    }
    let end = (count as usize).checked_mul(2)?.checked_add(1)?;
    (end <= words.len()).then_some(1..end)
}

/// Why an attribute could not be set. Nothing is changed on the draft when
/// one of these comes back.
#[derive(Debug, thiserror::Error)]
pub enum AttributeWriteError {
    #[error("attribute {hash:#x} is not in the template of noun {noun:#x}")]
    NotInTemplate { noun: u32, hash: u32 },
    #[error("attribute {hash:#x}: the template carries no physical descriptor for it")]
    NotAuthoritative { hash: u32 },
    #[error("attribute {hash:#x}: storage type {storage_type} is not one the schema files use")]
    UnknownStorageType { hash: u32, storage_type: u32 },
    #[error("attribute {hash:#x} (storage type {storage_type}, {shape}) cannot take a {given}")]
    TypeMismatch {
        hash: u32,
        storage_type: u32,
        shape: &'static str,
        given: &'static str,
    },
    #[error("attribute {hash:#x}: {count} elements, the descriptor allows {max}")]
    TooManyElements { hash: u32, count: usize, max: u32 },
    #[error("attribute {hash:#x}: {words} words do not fit its {slot}-word implicit slot")]
    SlotTooSmall { hash: u32, words: usize, slot: u32 },
    #[error("attribute {hash:#x}: its implicit slot at word {offset} runs past the {len}-word implicit region")]
    SlotOutOfRecord { hash: u32, offset: usize, len: usize },
    #[error("attribute {hash:#x}: the record is in the compact layout, which this writer does not produce")]
    CompactLayout { hash: u32 },
    #[error("attribute {hash:#x}: {source}")]
    Text { hash: u32, source: TextEncodeError },
    #[error("attribute {hash:#x}: packed-bit index {bit} exceeds 31")]
    BitIndex { hash: u32, bit: u32 },
    #[error("attribute {hash:#x}: a type-14 record of {words} words is not a whole number of {stride}-word elements")]
    RecordStride { hash: u32, words: usize, stride: u32 },
    #[error("attribute {hash:#x}: expected a count and unique [len][key][payload…] set entries, each len counting itself")]
    SetValueRefused { hash: u32 },
    #[error(transparent)]
    Record(#[from] RecordEncodeError),
}

/// Where the encoded value goes.
enum Encoded {
    /// Words to write from the slot's first word on.
    Implicit(Vec<u32>),
    /// One bit of the slot's word, set or cleared.
    Bit(bool),
    /// An explicit field: type code and data words.
    Explicit(u16, Vec<u32>),
}

/// `word0`/`word1` 构成有效目标引用时返回 `Some(RefNo)`；全零或命中
/// [`UNSET_SENTINELS`] 一律返回 `None`。
fn valid_refno_words(word0: u32, word1: u32) -> Option<RefNo> {
    if UNSET_SENTINELS.contains(&word0)
        || UNSET_SENTINELS.contains(&word1)
        || (word0 == 0 && word1 == 0)
    {
        None
    } else {
        Some(RefNo::new(word0, word1))
    }
}

/// 从 `explicit_words` 数据切片解码单引用。
pub(crate) fn refno_from_explicit_words(words: &[u32]) -> Option<RefNo> {
    (words.len() == 2)
        .then(|| valid_refno_words(words[0], words[1]))
        .flatten()
}

/// 按 `template` 描述符从 `draft` 读取单引用属性 `hash`：
/// 模板将其摆在 wide 隐式槽时先读隐式区（命中 [`UNSET_SENTINELS`] 即判 unset），
/// 无隐式槽或隐式槽全零时再兜底显式流；不存在、全零或 unset 时返回 `None`。
pub fn read_reference_attribute(
    draft: &RecordDraft,
    template: &NounTemplate,
    hash: u32,
) -> Option<RefNo> {
    let slot = template
        .attrs
        .iter()
        .find(|attr| attr.hash == hash)
        .map(|attr| attr.wide.location.word_offset() as usize)
        .filter(|offset| *offset != 0);
    if let Some(offset) = slot {
        if let Some(words) = draft.implicit_words_at(offset, 2) {
            if UNSET_SENTINELS.contains(&words[0]) || UNSET_SENTINELS.contains(&words[1]) {
                return None;
            }
            if let Some(refno) = valid_refno_words(words[0], words[1]) {
                return Some(refno);
            }
        }
    }
    draft
        .explicit_words(hash)
        .and_then(|(_, words)| refno_from_explicit_words(&words))
}

/// [`read_reference_attribute`] 的只读解析态版本，直接从 [`ParsedElement`] 读取
/// （隐式区为大端 32 位字），不构造 [`RecordDraft`]。
pub(crate) fn read_reference_from_parsed(
    parsed: &ParsedElement,
    template: Option<&NounTemplate>,
    hash: u32,
) -> Option<RefNo> {
    let slot = template
        .and_then(|t| t.attrs.iter().find(|attr| attr.hash == hash))
        .map(|attr| attr.wide.location.word_offset() as usize)
        .filter(|offset| *offset != 0);
    if let Some(offset) = slot {
        if let Some(start) = offset.checked_mul(4) {
            if let Some(slice) = parsed.implicit_data.get(start..start + 8) {
                let w0 = u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]);
                let w1 = u32::from_be_bytes([slice[4], slice[5], slice[6], slice[7]]);
                if UNSET_SENTINELS.contains(&w0) || UNSET_SENTINELS.contains(&w1) {
                    return None;
                }
                if let Some(refno) = valid_refno_words(w0, w1) {
                    return Some(refno);
                }
            }
        }
    }
    parsed
        .explicit_attributes
        .iter()
        .rev()
        .find(|attr| attr.hash == hash)
        .and_then(|attr| match &attr.value {
            ExplicitValue::RefNo(target) => valid_refno_words(target.word0, target.word1),
            ExplicitValue::RawWords(words) => refno_from_explicit_words(words),
            _ => None,
        })
}

/// For an occupancy decision, distinguish an unset reference from a slot
/// that cannot be interpreted. The peer may be compact even on a wide writer.
pub(super) fn checked_reference(
    parsed: &ParsedElement,
    template: &NounTemplate,
    hash: u32,
) -> Result<Option<RefNo>, &'static str> {
    let attr = template.attrs.iter().find(|a| a.hash == hash)
        .ok_or("missing reference descriptor")?;
    if !attr.authoritative || StorageShape::of(attr.storage_type_code) != Some(StorageShape::Reference)
        || descriptor_is_array(attr)
    {
        return Err("expected a physical scalar reference");
    }
    let word = |i: usize| -> Result<u32, &'static str> {
        let bytes = parsed.implicit_data.get(i * 4..i * 4 + 4).ok_or("truncated implicit slot")?;
        Ok(u32::from_be_bytes(bytes.try_into().unwrap()))
    };
    let slot = attr.storage(NounTemplate::layout_from_format_word(word(10)?));
    let offset = slot.location.word_offset() as usize;
    let mut explicit = parsed.explicit_attributes.iter().filter(|a| a.hash == hash);
    let field = explicit.next();
    if explicit.next().is_some() {
        return Err("duplicate explicit reference");
    }
    let mut value = None;
    if offset != 0 {
        if slot.storage_words != 2 {
            return Err("invalid implicit reference width");
        }
        value = valid_refno_words(word(offset)?, word(offset + 1)?);
    }
    if let Some(field) = field {
        if field.data_words != 2 || !matches!(field.type_code >> 10, 4 | 8 | 16) {
            return Err("invalid explicit reference layout");
        }
        let stored = match &field.value {
            ExplicitValue::RefNo(r) => valid_refno_words(r.word0, r.word1),
            ExplicitValue::RawWords(words) if words.len() == 2 => refno_from_explicit_words(words),
            _ => return Err("invalid explicit reference value"),
        };
        if value.is_some() && value != stored {
            return Err("conflicting reference slots");
        }
        value = stored;
    }
    Ok(value)
}

/// Set attribute `hash` of `draft` to `value` where `template`'s descriptor
/// places it. `text` is the database header's `FORMAT` reading, for text
/// values. See the module documentation for the shapes.
pub fn set_attribute(
    draft: &mut RecordDraft,
    template: &NounTemplate,
    hash: u32,
    value: &DescriptorValue,
    text: TextFormat,
) -> Result<(), AttributeWriteError> {
    let attr = template
        .attrs
        .iter()
        .find(|attr| attr.hash == hash)
        .ok_or(AttributeWriteError::NotInTemplate { noun: template.noun_hash, hash })?;
    if !attr.authoritative {
        return Err(AttributeWriteError::NotAuthoritative { hash });
    }
    if draft.implicit().get(10).is_some_and(|format| format & WIDE_LAYOUT_FLAG == 0) {
        return Err(AttributeWriteError::CompactLayout { hash });
    }
    let implicit = attr.wide.location.word_offset() != 0;

    // Validate the counted set before changing the draft. Its complete
    // entries also form the variable-width table keys at commit.
    if attr.storage_type_code == 18 {
        let well_formed = match value {
            DescriptorValue::Unset => true,
            DescriptorValue::RawWords(words) => super::merge::record_merge::set_records(words).is_some(),
            _ => false,
        };
        if !well_formed {
            return Err(AttributeWriteError::SetValueRefused { hash });
        }
    }

    // An attribute the record keeps out of the record: its explicit field is
    // a hunk directory entry, which the read side hands over as the five raw
    // words it is. Handed back, it is re-emitted as it stands — address and
    // all, the way a rewritten record keeps its hunks where they are
    // (`sub_5AE9960`). A new value for such an attribute goes through the
    // hunk setters on [`RecordDraft`].
    if let (DescriptorValue::RawWords(words), Some((type_code, _))) = (value, draft.explicit_words(hash)) {
        if hunk::HunkRef::from_words(type_code, words).is_some() {
            draft.set_explicit_words(hash, type_code, words.clone());
            return Ok(());
        }
    }

    // An empty string list reaches `4SCEA` as a value of length 0, which
    // unsets the attribute — the same as handing over `Unset`.
    let empty_list = matches!(value, DescriptorValue::TextList(items) if items.is_empty());
    let empty_set = attr.storage_type_code == 18 && matches!(value, DescriptorValue::RawWords(words) if words.is_empty());
    if matches!(value, DescriptorValue::Unset) || empty_list || empty_set {
        if implicit {
            let offset = attr.wide.location.word_offset() as usize;
            if attr.storage_type_code == 5 {
                return write_bit(draft, attr, false);
            }
            check_slot(draft, attr, 1)?;
            *draft.implicit_word_mut(offset).expect("checked") = UNSET_WORD;
        } else {
            draft.remove_explicit(hash);
        }
        return Ok(());
    }

    match encode(attr, value, implicit, text)? {
        Encoded::Implicit(words) => {
            check_slot(draft, attr, words.len())?;
            let offset = attr.wide.location.word_offset() as usize;
            for (index, word) in words.into_iter().enumerate() {
                *draft.implicit_word_mut(offset + index).expect("checked") = word;
            }
        }
        Encoded::Bit(set) => write_bit(draft, attr, set)?,
        Encoded::Explicit(type_code, data) => {
            // Descriptor word 6 (`compact.flags`) bit 1 permits zero-valued
            // explicit items (`4SCEA` / `4RCEDA`); otherwise zero omits/deletes.
            if (attr.compact.flags & 2) == 0 && is_explicit_zero(attr, value) {
                draft.remove_explicit(hash);
            } else {
                let mut data = data;
                // E3D 3.1 stores a type-17 array it is given at the descriptor's
                // full width, its unused pairs zero (`MDSYSF` 21 words for 1 or
                // 2 entries, parity cases `references/ref17-*`); stored words
                // handed back go back as they were.
                if attr.storage_type_code == REFERENCE_ARRAY_STORAGE_TYPE
                    && matches!(value, DescriptorValue::RefNoArray(_))
                {
                    let width = attr.wide.storage_words as usize;
                    if data.len() < width {
                        data.resize(width, 0);
                    }
                }
                draft.set_explicit_words_checked(hash, type_code, data)?;
            }
        }
    }
    Ok(())
}

/// Whether `4SCEA` treats `value` as zero for explicit omission / deletion.
fn is_explicit_zero(attr: &TemplateAttr, value: &DescriptorValue) -> bool {
    match value {
        DescriptorValue::Unset => true,
        DescriptorValue::Bool(set) => !set,
        DescriptorValue::Int(int) => *int == 0,
        DescriptorValue::Real(real) => *real == 0.0,
        DescriptorValue::Text(text) => text.is_empty(),
        DescriptorValue::RefNo(refno) => refno.word0 == 0 && refno.word1 == 0,
        DescriptorValue::Word { raw, .. } => *raw == 0,
        DescriptorValue::IntArray(items) => items.is_empty(),
        DescriptorValue::RealArray(items) => items.is_empty(),
        DescriptorValue::RefNoArray(items) => items.is_empty(),
        DescriptorValue::WordArray(items) => items.is_empty(),
        DescriptorValue::BoolArray(items) => items.is_empty(),
        DescriptorValue::TextList(items) => items.is_empty(),
        DescriptorValue::RawWords(words) => {
            !explicit_is_verbatim(attr.storage_type_code)
                && ((!descriptor_is_array(attr) && words.as_slice() == [0])
                    || (descriptor_is_array(attr) && words.is_empty()))
        }
    }
}

impl RecordDraft {
    /// [`set_attribute`] on this draft.
    pub fn set_attribute(
        &mut self,
        template: &NounTemplate,
        hash: u32,
        value: &DescriptorValue,
        text: TextFormat,
    ) -> Result<(), AttributeWriteError> {
        set_attribute(self, template, hash, value, text)
    }
}

/// The implicit slot has room for `words` words and lies inside the record.
fn check_slot(draft: &RecordDraft, attr: &TemplateAttr, words: usize) -> Result<(), AttributeWriteError> {
    let hash = attr.hash;
    let offset = attr.wide.location.word_offset() as usize;
    let slot = attr.wide.storage_words;
    if words > slot as usize {
        return Err(AttributeWriteError::SlotTooSmall { hash, words, slot });
    }
    let len = draft.implicit().len();
    if offset + words > len {
        return Err(AttributeWriteError::SlotOutOfRecord { hash, offset, len });
    }
    Ok(())
}

fn write_bit(draft: &mut RecordDraft, attr: &TemplateAttr, set: bool) -> Result<(), AttributeWriteError> {
    let hash = attr.hash;
    let bit = attr
        .wide
        .location
        .bool_bit_index()
        .ok_or(AttributeWriteError::BitIndex { hash, bit: attr.wide.location.upper_bits() })?;
    check_slot(draft, attr, 1)?;
    let offset = attr.wide.location.word_offset() as usize;
    let word = draft.implicit_word_mut(offset).expect("checked");
    if set {
        *word |= 1 << bit;
    } else {
        *word &= !(1 << bit);
    }
    Ok(())
}

/// Whether an explicit field of this storage type reaches the read side as
/// raw data words (`crate::record::explicit::decode_value`'s fall-through),
/// so that a [`DescriptorValue::RawWords`] for it is the whole field.
fn explicit_is_verbatim(storage_type: u32) -> bool {
    !matches!(storage_type, 2 | 3 | 4 | 5 | 6 | 7 | 8 | 10 | 15 | 16)
}

fn mismatch(attr: &TemplateAttr, shape: &'static str, value: &DescriptorValue) -> AttributeWriteError {
    AttributeWriteError::TypeMismatch {
        hash: attr.hash,
        storage_type: attr.storage_type_code,
        shape,
        given: value_name(value),
    }
}

pub(crate) fn value_name(value: &DescriptorValue) -> &'static str {
    match value {
        DescriptorValue::Unset => "Unset",
        DescriptorValue::Bool(_) => "Bool",
        DescriptorValue::Int(_) => "Int",
        DescriptorValue::Real(_) => "Real",
        DescriptorValue::Text(_) => "Text",
        DescriptorValue::RefNo(_) => "RefNo",
        DescriptorValue::Word { .. } => "Word",
        DescriptorValue::IntArray(_) => "IntArray",
        DescriptorValue::RealArray(_) => "RealArray",
        DescriptorValue::RefNoArray(_) => "RefNoArray",
        DescriptorValue::WordArray(_) => "WordArray",
        DescriptorValue::BoolArray(_) => "BoolArray",
        DescriptorValue::TextList(_) => "TextList",
        DescriptorValue::RawWords(_) => "RawWords",
    }
}

fn check_count(attr: &TemplateAttr, count: usize) -> Result<(), AttributeWriteError> {
    if attr.logical_count != 0 && count > attr.logical_count as usize {
        return Err(AttributeWriteError::TooManyElements {
            hash: attr.hash,
            count,
            max: attr.logical_count,
        });
    }
    Ok(())
}

fn real_words(value: f64) -> [u32; 2] {
    let bits = value.to_bits();
    [bits as u32, (bits >> 32) as u32]
}

fn refno_words(value: RefNo) -> [u32; 2] {
    [value.word0, value.word1]
}

/// Signed centidegrees, the word an angle attribute stores (`SCTN.Bangle`
/// holds -9000 for -90°). Rounded, so a value read as `raw / 100.0` goes
/// back to `raw`.
fn centidegrees(degrees: f64) -> u32 {
    (degrees * 100.0).round() as i32 as u32
}

/// `[stored bytes][packed text]`: the text as the header's `FORMAT` stores
/// it ([`text::encode_as`]), the count the stored length — escapes included
/// under a non-UTF-8 header, which is what the read side's count says too.
fn text_words(attr: &TemplateAttr, text_value: &str, format: TextFormat) -> Result<Vec<u32>, AttributeWriteError> {
    let bytes = text::encode_as(text_value, format).map_err(|source| AttributeWriteError::Text { hash: attr.hash, source })?;
    let mut words = Vec::with_capacity(1 + bytes.len().div_ceil(4));
    words.push(bytes.len() as u32);
    words.extend(text::pack_words(&bytes));
    Ok(words)
}

fn encode(
    attr: &TemplateAttr,
    value: &DescriptorValue,
    implicit: bool,
    text: TextFormat,
) -> Result<Encoded, AttributeWriteError> {
    let hash = attr.hash;
    let storage_type = attr.storage_type_code;
    let type_code = (storage_type as u16) << 10;
    let shape = StorageShape::of(storage_type)
        .ok_or(AttributeWriteError::UnknownStorageType { hash, storage_type })?;
    let is_array = descriptor_is_array(attr);

    // An explicit field the stream decoder hands over raw goes back raw.
    if let (false, true, DescriptorValue::RawWords(words)) = (implicit, explicit_is_verbatim(storage_type), value) {
        return Ok(Encoded::Explicit(type_code, words.clone()));
    }

    let words: Vec<u32> = match shape {
        StorageShape::PackedBit => {
            let DescriptorValue::Bool(set) = value else {
                return Err(mismatch(attr, "a packed bit", value));
            };
            if implicit {
                return Ok(Encoded::Bit(*set));
            }
            vec![u32::from(*set)]
        }
        StorageShape::Real if !is_array => {
            let real = match value {
                DescriptorValue::Real(real) => *real,
                DescriptorValue::Int(int) => f64::from(*int),
                _ => return Err(mismatch(attr, "a real", value)),
            };
            real_words(real).to_vec()
        }
        StorageShape::Real => {
            let DescriptorValue::RealArray(reals) = value else {
                return Err(mismatch(attr, "a real array", value));
            };
            check_count(attr, reals.len())?;
            let mut words = Vec::with_capacity(1 + 2 * reals.len());
            words.push(reals.len() as u32);
            for real in reals {
                words.extend_from_slice(&real_words(*real));
            }
            words
        }
        StorageShape::Word if !is_array => {
            let word = match value {
                DescriptorValue::Int(int) => *int as u32,
                DescriptorValue::Bool(set) => u32::from(*set),
                DescriptorValue::Word { raw, .. } => *raw,
                DescriptorValue::Real(degrees) if e3d_attlib::is_angle_attr(hash) => centidegrees(*degrees),
                DescriptorValue::RawWords(words) if words.len() == 1 => words[0],
                _ => return Err(mismatch(attr, "a word", value)),
            };
            vec![word]
        }
        StorageShape::Word => {
            let elements: Vec<u32> = match value {
                DescriptorValue::IntArray(ints) => ints.iter().map(|int| *int as u32).collect(),
                DescriptorValue::WordArray(words) => words.clone(),
                DescriptorValue::RawWords(words) => words.clone(),
                _ => return Err(mismatch(attr, "a word array", value)),
            };
            check_count(attr, elements.len())?;
            let mut words = Vec::with_capacity(1 + elements.len());
            words.push(elements.len() as u32);
            words.extend(elements);
            words
        }
        StorageShape::Reference if !is_array => {
            let DescriptorValue::RefNo(refno) = value else {
                return Err(mismatch(attr, "a reference", value));
            };
            refno_words(*refno).to_vec()
        }
        StorageShape::Reference => {
            let DescriptorValue::RefNoArray(refnos) = value else {
                return Err(mismatch(attr, "a reference array", value));
            };
            check_count(attr, refnos.len())?;
            let mut words = Vec::with_capacity(1 + 2 * refnos.len());
            words.push(refnos.len() as u32);
            for refno in refnos {
                words.extend_from_slice(&refno_words(*refno));
            }
            words
        }
        StorageShape::BitSet => {
            let DescriptorValue::BoolArray(bits) = value else {
                return Err(mismatch(attr, "a boolean array", value));
            };
            check_count(attr, bits.len())?;
            let mut words = vec![0u32; 1 + bits.len().div_ceil(32)];
            words[0] = bits.len() as u32;
            for (index, set) in bits.iter().enumerate() {
                if *set {
                    words[1 + index / 32] |= 1 << (index % 32);
                }
            }
            words
        }
        StorageShape::Characters => {
            let DescriptorValue::Text(text_value) = value else {
                return Err(mismatch(attr, "a text", value));
            };
            let words = text_words(attr, text_value, text)?;
            check_count(attr, words[0] as usize)?;
            words
        }
        // The string-list buffer `db_cxx_put_str_vector` builds, written
        // verbatim wherever the descriptor puts it (`4SCEA`'s `type == 19`
        // arm); an explicit field carries it under `19 << 10` with no count
        // word of its own. The descriptor's count is not a bound on the items
        // — `ROKEYS` declares 500000 — so only the slot's room is checked.
        StorageShape::TextList => {
            let DescriptorValue::TextList(items) = value else {
                return Err(mismatch(attr, "a string list", value));
            };
            let (words, _count) = super::record::text_list_data(items, text)?;
            words
        }
        StorageShape::Record => {
            let elements: Vec<u32> = match value {
                DescriptorValue::IntArray(ints) => ints.iter().map(|int| *int as u32).collect(),
                DescriptorValue::RawWords(words) => words.clone(),
                _ => return Err(mismatch(attr, "a record array", value)),
            };
            // `sub_5AB5600`: the stride comes from the compact column.
            let stride = attr
                .compact
                .storage_words
                .saturating_sub(1)
                .checked_div(attr.logical_count.max(1))
                .filter(|stride| *stride > 0)
                .ok_or(AttributeWriteError::UnknownStorageType { hash, storage_type })?;
            if !elements.len().is_multiple_of(stride as usize) {
                return Err(AttributeWriteError::RecordStride { hash, words: elements.len(), stride });
            }
            let count = elements.len() / stride as usize;
            check_count(attr, count)?;
            let mut words = Vec::with_capacity(1 + elements.len());
            words.push(count as u32);
            words.extend(elements);
            words
        }
    };

    Ok(if implicit {
        Encoded::Implicit(words)
    } else {
        Encoded::Explicit(type_code, words)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::template::{EncodedLocation, StorageDescriptor};
    use e3d_attlib::db1_hash;

    fn attr(hash: u32, storage_type_code: u32, logical_count: u32, wide_offset: u32, storage_words: u32) -> TemplateAttr {
        let storage = StorageDescriptor {
            storage_words,
            location: EncodedLocation { raw: wide_offset },
            flags: 0,
        };
        TemplateAttr {
            hash,
            stride: 10,
            aux: storage_type_code,
            storage_type_code,
            logical_count,
            compact: storage,
            wide: storage,
            tail: Vec::new(),
            authoritative: true,
        }
    }

    fn bit_attr(hash: u32, wide_offset: u32, bit: u32) -> TemplateAttr {
        attr(hash, 5, 1, wide_offset | (bit << 20), 1)
    }

    const NOUN: u32 = 0x9C5ED;

    fn template() -> NounTemplate {
        let mut template = NounTemplate::new(NOUN);
        template.attrs = vec![
            attr(db1_hash("XLEN"), 2, 1, 12, 2),     // real scalar
            attr(db1_hash("POS"), 2, 3, 14, 7),      // real array of three
            attr(db1_hash("LOCK"), 3, 1, 21, 1),     // word (bool by attlib)
            attr(db1_hash("BANG"), 3, 1, 22, 1),     // angle word
            attr(db1_hash("PARA"), 7, 4, 23, 5),     // word array
            attr(db1_hash("CREF"), 4, 1, 28, 2),     // reference
            attr(db1_hash("HREF"), 8, 2, 30, 5),     // reference array
            bit_attr(db1_hash("INVI"), 35, 3),       // packed bit 3 of word 35
            attr(db1_hash("DEPTYP"), 9, 40, 36, 3),  // bool array of up to 40
            attr(db1_hash("FUNC"), 10, 12, 39, 4),   // text of up to 12 bytes
            attr(db1_hash("NAME"), 15, 200, 0, 51),  // explicit text
            attr(db1_hash("DESC"), 10, 120, 0, 31),  // explicit text
            attr(db1_hash("SPRE"), 16, 1, 0, 2),     // explicit reference
            attr(db1_hash("HCREF"), 17, 100, 0, 201), // explicit reference array
            attr(db1_hash("TYPEX"), 14, 1, 0, 2),    // explicit record, verbatim
            attr(db1_hash("BITE"), 7, 4, 0, 5),      // explicit word array
            attr(db1_hash("ROKEYS"), 19, 20, 0, 21), // string list
        ];
        template
    }

    fn draft() -> RecordDraft {
        let mut implicit = vec![0u32; 44];
        implicit[10] = WIDE_LAYOUT_FLAG;
        RecordDraft::new(RefNo::new(24_384, 47), NOUN, RefNo::new(24_384, 46), implicit, vec![], vec![]).unwrap()
    }

    fn set(draft: &mut RecordDraft, name: &str, value: DescriptorValue) -> Result<(), AttributeWriteError> {
        draft.set_attribute(&template(), db1_hash(name), &value, TextFormat::Utf8)
    }

    #[test]
    fn implicit_values_land_in_their_slots_in_the_shape_the_reader_decodes() {
        let mut draft = draft();
        set(&mut draft, "XLEN", DescriptorValue::Real(300.0)).unwrap();
        let bits = 300.0f64.to_bits();
        assert_eq!(draft.implicit()[12..14], [bits as u32, (bits >> 32) as u32], "low half first");

        set(&mut draft, "POS", DescriptorValue::RealArray(vec![1000.0, 2000.0, 3000.0])).unwrap();
        assert_eq!(draft.implicit()[14], 3);
        assert_eq!(draft.implicit()[15..17], real_words(1000.0));
        assert_eq!(draft.implicit()[19..21], real_words(3000.0));

        set(&mut draft, "LOCK", DescriptorValue::Bool(true)).unwrap();
        assert_eq!(draft.implicit()[21], 1);
        set(&mut draft, "LOCK", DescriptorValue::Word { raw: 0x1234, text: None }).unwrap();
        assert_eq!(draft.implicit()[21], 0x1234, "a word goes back as its raw word");
        set(&mut draft, "LOCK", DescriptorValue::Int(-2)).unwrap();
        assert_eq!(draft.implicit()[21], (-2i32) as u32);

        assert!(e3d_attlib::is_angle_attr(db1_hash("BANG")), "BANG is a catalogue angle");
        set(&mut draft, "BANG", DescriptorValue::Real(-90.0)).unwrap();
        assert_eq!(draft.implicit()[22] as i32, -9000, "centidegrees, as SCTN.Bangle stores -90");
        set(&mut draft, "BANG", DescriptorValue::Real(11.5)).unwrap();
        assert_eq!(draft.implicit()[22] as i32, 1150);

        set(&mut draft, "PARA", DescriptorValue::IntArray(vec![50, -1, 7])).unwrap();
        assert_eq!(draft.implicit()[23..27], [3, 50, (-1i32) as u32, 7]);
        assert_eq!(draft.implicit()[27], 0, "the slot's fifth word was not needed and not touched");
        set(&mut draft, "PARA", DescriptorValue::WordArray(vec![546_602, 702_806])).unwrap();
        assert_eq!(draft.implicit()[23..27], [2, 546_602, 702_806, 7], "the old third element stays behind the count");

        let target = RefNo::new(13_245, 918_008);
        set(&mut draft, "CREF", DescriptorValue::RefNo(target)).unwrap();
        assert_eq!(draft.implicit()[28..30], [13_245, 918_008]);
        set(&mut draft, "HREF", DescriptorValue::RefNoArray(vec![target, RefNo::new(1, 2)])).unwrap();
        assert_eq!(draft.implicit()[30..35], [2, 13_245, 918_008, 1, 2]);

        *draft.implicit_word_mut(35).unwrap() = 0xF0;
        set(&mut draft, "INVI", DescriptorValue::Bool(true)).unwrap();
        assert_eq!(draft.implicit()[35], 0xF8, "bit 3 set, the other bits of the word kept");
        set(&mut draft, "INVI", DescriptorValue::Bool(false)).unwrap();
        assert_eq!(draft.implicit()[35], 0xF0);

        let mut bools = vec![false; 34];
        bools[0] = true;
        bools[31] = true;
        bools[33] = true;
        set(&mut draft, "DEPTYP", DescriptorValue::BoolArray(bools)).unwrap();
        assert_eq!(draft.implicit()[36..39], [34, 0x8000_0001, 0b10]);

        set(&mut draft, "FUNC", DescriptorValue::Text("PUMP-1".into())).unwrap();
        assert_eq!(
            draft.implicit()[39..42],
            [6, u32::from_be_bytes(*b"PUMP"), u32::from_be_bytes(*b"-1\0\0")],
            "byte count, four bytes to a word, NUL-padded"
        );
        assert_eq!(draft.implicit()[42], 0, "the slot's last word was not needed");
    }

    #[test]
    fn explicit_values_become_fields_of_their_storage_type_code() {
        let mut draft = draft();
        set(&mut draft, "NAME", DescriptorValue::Text("/E3DIO-1".into())).unwrap();
        assert_eq!(
            draft.explicit_words(db1_hash("NAME")),
            Some((15 << 10, vec![8, u32::from_be_bytes(*b"/E3D"), u32::from_be_bytes(*b"IO-1")]))
        );
        set(&mut draft, "DESC", DescriptorValue::Text("abc".into())).unwrap();
        assert_eq!(
            draft.explicit_words(db1_hash("DESC")),
            Some((10 << 10, vec![3, u32::from_be_bytes(*b"abc\0")]))
        );
        let target = RefNo::new(13_244, 108_564);
        set(&mut draft, "SPRE", DescriptorValue::RefNo(target)).unwrap();
        assert_eq!(draft.explicit_words(db1_hash("SPRE")), Some((16 << 10, vec![13_244, 108_564])));
        set(&mut draft, "HCREF", DescriptorValue::RefNoArray(vec![target, RefNo::new(9, 9)])).unwrap();
        let (type_code, words) = draft.explicit_words(db1_hash("HCREF")).expect("HCREF");
        assert_eq!(type_code, 17 << 10);
        assert_eq!(words.len(), 201, "a type-17 field is stored at the descriptor's full width");
        assert_eq!(words[..5], [2, 13_244, 108_564, 9, 9]);
        assert!(words[5..].iter().all(|word| *word == 0), "the unused pairs are zero");
        set(&mut draft, "TYPEX", DescriptorValue::RawWords(vec![1, NOUN])).unwrap();
        assert_eq!(
            draft.explicit_words(db1_hash("TYPEX")),
            Some((14 << 10, vec![1, NOUN])),
            "a raw explicit record is the field's data verbatim, count included"
        );
        set(&mut draft, "BITE", DescriptorValue::RawWords(vec![546_602, 702_806])).unwrap();
        assert_eq!(
            draft.explicit_words(db1_hash("BITE")),
            Some((7 << 10, vec![2, 546_602, 702_806])),
            "a raw word array is its elements, behind a count, because the stream decoder strips the count"
        );
        // A string list is the buffer `db_cxx_put_str_vector` builds, under
        // `19 << 10` with no count word of its own; an empty one unsets.
        set(&mut draft, "ROKEYS", DescriptorValue::TextList(vec!["AB".into(), "CDEFG".into()])).unwrap();
        assert_eq!(
            draft.explicit_words(db1_hash("ROKEYS")),
            Some((19 << 10, vec![2, 0, 1, 2, 0x4142_0000, 1, 2, 5, 0x4344_4546, 0x4700_0000]))
        );
        set(&mut draft, "ROKEYS", DescriptorValue::TextList(vec![])).unwrap();
        assert!(draft.explicit_words(db1_hash("ROKEYS")).is_none());

        // Unset removes an explicit field and marks an implicit slot.
        set(&mut draft, "SPRE", DescriptorValue::Unset).unwrap();
        assert!(draft.explicit_words(db1_hash("SPRE")).is_none());
        set(&mut draft, "POS", DescriptorValue::RealArray(vec![1.0])).unwrap();
        set(&mut draft, "POS", DescriptorValue::Unset).unwrap();
        assert_eq!(draft.implicit()[14], UNSET_WORD);
        assert_eq!(draft.implicit()[15..17], real_words(1.0), "only the count word is marked");
    }

    #[test]
    fn what_does_not_fit_or_match_is_refused_and_changes_nothing() {
        let mut draft = draft();
        let before = draft.clone();
        let template = template();
        let text = TextFormat::Utf8;

        assert!(matches!(
            draft.set_attribute(&template, db1_hash("NOPE"), &DescriptorValue::Int(1), text),
            Err(AttributeWriteError::NotInTemplate { .. })
        ));
        assert!(matches!(
            set(&mut draft, "XLEN", DescriptorValue::Text("x".into())),
            Err(AttributeWriteError::TypeMismatch { shape: "a real", given: "Text", .. })
        ));
        assert!(matches!(
            set(&mut draft, "POS", DescriptorValue::RealArray(vec![1.0; 4])),
            Err(AttributeWriteError::TooManyElements { count: 4, max: 3, .. })
        ));
        assert!(matches!(
            set(&mut draft, "FUNC", DescriptorValue::Text("thirteen chars".into())),
            Err(AttributeWriteError::TooManyElements { count: 14, max: 12, .. })
        ));
        assert!(matches!(
            set(&mut draft, "ROKEYS", DescriptorValue::Text("K1".into())),
            Err(AttributeWriteError::TypeMismatch { shape: "a string list", given: "Text", .. })
        ));
        // `–` is GBK A843, a trail byte below 0xA0: no escaped form.
        assert!(matches!(
            draft.set_attribute(&template, db1_hash("DESC"), &DescriptorValue::Text("a–b".into()), TextFormat::Escaped),
            Err(AttributeWriteError::Text { source: TextEncodeError::Unmappable { ch: '–', .. }, .. })
        ));
        assert!(matches!(
            draft.set_attribute(&template, db1_hash("DESC"), &DescriptorValue::Text("反应堆".into()), TextFormat::Detect),
            Err(AttributeWriteError::Text { source: TextEncodeError::FormatUnknown { .. }, .. })
        ));
        assert!(draft.content_eq(&before), "every refusal left the draft as it was");

        // A slot the record is too short for, and a compact record.
        let mut short = RecordDraft::new(
            RefNo::new(1, 1),
            NOUN,
            RefNo::new(1, 0),
            {
                let mut implicit = vec![0u32; 20];
                implicit[10] = WIDE_LAYOUT_FLAG;
                implicit
            },
            vec![],
            vec![],
        )
        .unwrap();
        assert!(matches!(
            short.set_attribute(&template, db1_hash("CREF"), &DescriptorValue::RefNo(RefNo::new(1, 2)), text),
            Err(AttributeWriteError::SlotOutOfRecord { offset: 28, len: 20, .. })
        ));
        let mut compact = RecordDraft::new(RefNo::new(1, 1), NOUN, RefNo::new(1, 0), vec![0u32; 44], vec![], vec![]).unwrap();
        assert!(matches!(
            compact.set_attribute(&template, db1_hash("XLEN"), &DescriptorValue::Real(1.0), text),
            Err(AttributeWriteError::CompactLayout { .. })
        ));

        // UTF-8 text is stored as its bytes under FORMAT 1.
        let mut utf8 = draft.clone();
        utf8.set_attribute(&template, db1_hash("DESC"), &DescriptorValue::Text("反应堆".into()), TextFormat::Utf8).unwrap();
        let (_, data) = utf8.explicit_words(db1_hash("DESC")).unwrap();
        assert_eq!(data[0], 9, "three CJK characters are nine UTF-8 bytes");
        assert_eq!(data.len(), 4);

        // Under any other FORMAT the same text is the escaped run
        // `&~74S&6Q &` (`ams1112_0001` stores 反应堆厂房 as `&~74S&6Q3'7? &`),
        // and the count word is the ten stored bytes, escapes included.
        let mut escaped = draft.clone();
        escaped
            .set_attribute(&template, db1_hash("DESC"), &DescriptorValue::Text("反应堆".into()), TextFormat::Escaped)
            .unwrap();
        let (_, data) = escaped.explicit_words(db1_hash("DESC")).unwrap();
        assert_eq!(data, vec![10, u32::from_be_bytes(*b"&~74"), u32::from_be_bytes(*b"S&6Q"), u32::from_be_bytes(*b" &\0\0")]);
    }

    #[test]
    fn explicit_zero_omits_and_deletes_unless_descriptor_word6_bit1_permits() {
        let mut tpl = template();
        let keep_zero_hash = db1_hash("HDSHAP");
        let mut keep_zero_attr = attr(keep_zero_hash, 3, 1, 0, 1);
        keep_zero_attr.compact.flags = 2;
        tpl.attrs.push(keep_zero_attr);
        let explicit_int_hash = db1_hash("CACHID");
        tpl.attrs.push(attr(explicit_int_hash, 3, 1, 0, 1));
        let explicit_bool_hash = db1_hash("ISOH");
        tpl.attrs.push(attr(explicit_bool_hash, 5, 1, 0, 1));
        let explicit_reals_hash = db1_hash("DESP");
        tpl.attrs.push(attr(explicit_reals_hash, 6, 100, 0, 201));

        let mut draft = draft();
        // Omitted on insert when compact.flags & 2 == 0.
        draft.set_attribute(&tpl, db1_hash("DESC"), &DescriptorValue::Text(String::new()), TextFormat::Utf8).unwrap();
        draft.set_attribute(&tpl, explicit_int_hash, &DescriptorValue::Int(0), TextFormat::Utf8).unwrap();
        draft.set_attribute(&tpl, explicit_bool_hash, &DescriptorValue::Bool(false), TextFormat::Utf8).unwrap();
        draft.set_attribute(&tpl, db1_hash("SPRE"), &DescriptorValue::RefNo(RefNo::new(0, 0)), TextFormat::Utf8).unwrap();
        draft.set_attribute(&tpl, explicit_reals_hash, &DescriptorValue::RealArray(vec![]), TextFormat::Utf8).unwrap();
        assert!(draft.explicit_words(db1_hash("DESC")).is_none());
        assert!(draft.explicit_words(explicit_int_hash).is_none());
        assert!(draft.explicit_words(explicit_bool_hash).is_none());
        assert!(draft.explicit_words(db1_hash("SPRE")).is_none());
        assert!(draft.explicit_words(explicit_reals_hash).is_none());

        // Set non-zero, then zero deletes physically (`4RCEDA`).
        draft.set_attribute(&tpl, db1_hash("DESC"), &DescriptorValue::Text("hello".into()), TextFormat::Utf8).unwrap();
        draft.set_attribute(&tpl, explicit_int_hash, &DescriptorValue::Int(7), TextFormat::Utf8).unwrap();
        draft.set_attribute(&tpl, db1_hash("SPRE"), &DescriptorValue::RefNo(RefNo::new(1, 2)), TextFormat::Utf8).unwrap();
        draft.set_attribute(&tpl, db1_hash("DESC"), &DescriptorValue::Text(String::new()), TextFormat::Utf8).unwrap();
        draft.set_attribute(&tpl, explicit_int_hash, &DescriptorValue::Int(0), TextFormat::Utf8).unwrap();
        draft.set_attribute(&tpl, db1_hash("SPRE"), &DescriptorValue::RefNo(RefNo::new(0, 0)), TextFormat::Utf8).unwrap();
        assert!(draft.explicit_words(db1_hash("DESC")).is_none());
        assert!(draft.explicit_words(explicit_int_hash).is_none());
        assert!(draft.explicit_words(db1_hash("SPRE")).is_none());

        // compact.flags & 2 != 0 preserves explicit zero (`HDSHAP`, etc.).
        draft.set_attribute(&tpl, keep_zero_hash, &DescriptorValue::Int(0), TextFormat::Utf8).unwrap();
        assert_eq!(draft.explicit_words(keep_zero_hash), Some((3 << 10, vec![0])));

        // Wrong-type zero (`Int(0)` for `DESC`) still returns TypeMismatch without deleting `DESC`.
        draft.set_attribute(&tpl, db1_hash("DESC"), &DescriptorValue::Text("kept".into()), TextFormat::Utf8).unwrap();
        assert!(matches!(
            draft.set_attribute(&tpl, db1_hash("DESC"), &DescriptorValue::Int(0), TextFormat::Utf8),
            Err(AttributeWriteError::TypeMismatch { shape: "a text", given: "Int", .. })
        ));
        assert!(draft.explicit_words(db1_hash("DESC")).is_some());

        // RawWords zero for explicit scalar (type 3) and empty word array (type 7) also follow 4SCEA
        // when compact.flags & 2 == 0, while verbatim type-14 (TYPEX) stays preserved.
        draft.set_attribute(&tpl, explicit_int_hash, &DescriptorValue::Int(9), TextFormat::Utf8).unwrap();
        draft.set_attribute(&tpl, explicit_int_hash, &DescriptorValue::RawWords(vec![0]), TextFormat::Utf8).unwrap();
        assert!(draft.explicit_words(explicit_int_hash).is_none());

        draft.set_attribute(&tpl, db1_hash("BITE"), &DescriptorValue::WordArray(vec![546_602]), TextFormat::Utf8).unwrap();
        draft.set_attribute(&tpl, db1_hash("BITE"), &DescriptorValue::RawWords(vec![]), TextFormat::Utf8).unwrap();
        assert!(draft.explicit_words(db1_hash("BITE")).is_none());

        draft.set_attribute(&tpl, db1_hash("TYPEX"), &DescriptorValue::RawWords(vec![1, NOUN]), TextFormat::Utf8).unwrap();
        assert_eq!(draft.explicit_words(db1_hash("TYPEX")), Some((14 << 10, vec![1, NOUN])));
        draft.set_attribute(&tpl, db1_hash("TYPEX"), &DescriptorValue::RawWords(vec![0]), TextFormat::Utf8).unwrap();
        assert_eq!(draft.explicit_words(db1_hash("TYPEX")), Some((14 << 10, vec![0])));
    }

    #[test]
    fn occupancy_requires_an_unambiguous_scalar_in_the_actual_layout() {
        let mut t = template();
        let h = db1_hash("CREF");
        let target = RefNo::new(24383, 101743);
        let mut d = draft();
        d.set_implicit_refno(h, target, 28).unwrap();
        let mut parsed = ParsedElement::parse_as(&d.encode(1, 0, 0).bytes, TextFormat::Utf8).unwrap();
        assert_eq!(checked_reference(&parsed, &t, h), Ok(Some(target)));
        assert!(checked_reference(&parsed, &t, db1_hash("HREF")).is_err());
        assert!(checked_reference(&parsed, &t, db1_hash("MISSING")).is_err());
        let field = t.attrs.iter_mut().find(|a| a.hash == h).unwrap();
        field.compact.location.raw = 26;
        field.compact.storage_words = 2;
        parsed.implicit_data[40..44].fill(0);
        assert_eq!(checked_reference(&parsed, &t, h), Ok(None));
        parsed.implicit_data[26 * 4..27 * 4].copy_from_slice(&target.word0.to_be_bytes());
        parsed.implicit_data[27 * 4..28 * 4].copy_from_slice(&target.word1.to_be_bytes());
        assert_eq!(checked_reference(&parsed, &t, h), Ok(Some(target)));
        parsed.implicit_data.truncate(27 * 4);
        assert!(checked_reference(&parsed, &t, h).is_err());
    }

    #[test]
    fn remint_only_visits_live_aligned_references() {
        let old = RefNo::new(100, 3);
        let new = RefNo::new(100, 4);
        let mut d = draft();
        let t = template();
        let h = db1_hash("HCREF");
        let other = db1_hash("UDASTB");
        let refs = vec![2, 11, 100, 3, 22, 100, 3];
        d.set_explicit_words(h, 17 << 10, refs.clone());
        d.set_explicit_words(other, 18 << 10, vec![1, 3, 100, 3]);
        d.set_implicit_words(db1_hash("HREF"), refs[..5].to_vec(), 30).unwrap();
        d.set_implicit_refno(db1_hash("CREF"), old, 28).unwrap();
        d.rewrite_references(Some(&t), old, new).unwrap();
        assert_eq!(d.explicit_words(h).unwrap().1, refs);
        assert_eq!(d.explicit_words(other).unwrap().1, [1, 3, 100, 3]);
        assert_eq!(d.implicit()[30..35], refs[..5]);
        assert_eq!(d.implicit()[28..30], [100, 4]);
        d.set_implicit_words(db1_hash("HREF"), vec![1, 100, 3, 100, 3], 30).unwrap();
        d.rewrite_references(Some(&t), old, new).unwrap();
        assert_eq!(d.implicit()[30..35], [1, 100, 4, 100, 3]);
        d.set_explicit_words(h, 17 << 10, vec![2, 100, 3]);
        assert_eq!(d.rewrite_references(Some(&t), old, new), Err(h));
    }

    #[test]
    fn reference_readers_handle_implicit_explicit_and_unset_sentinels() {
        let mut template = template();
        template.attrs.push(TemplateAttr {
            hash: db1_hash("GPREF"),
            stride: 10,
            aux: 16,
            storage_type_code: 16,
            logical_count: 1,
            compact: StorageDescriptor {
                storage_words: 2,
                location: EncodedLocation { raw: 11 },
                flags: 0,
            },
            wide: StorageDescriptor {
                storage_words: 2,
                location: EncodedLocation { raw: 11 },
                flags: 0,
            },
            tail: Vec::new(),
            authoritative: true,
        });

        let target = RefNo::new(250209, 42);
        let mut draft = draft();
        // 初始隐式槽为 0，读取应为 None
        assert_eq!(read_reference_attribute(&draft, &template, db1_hash("GPREF")), None);

        // 写入隐式引用后可读出，并与 ParsedElement 读取结果一致
        draft
            .set_attribute(&template, db1_hash("GPREF"), &DescriptorValue::RefNo(target), TextFormat::Utf8)
            .unwrap();
        assert_eq!(
            read_reference_attribute(&draft, &template, db1_hash("GPREF")),
            Some(target)
        );
        let placed = draft.encode(1, 0, 0);
        let parsed = ParsedElement::parse_as(&placed.bytes, TextFormat::Utf8).unwrap();
        assert_eq!(
            read_reference_from_parsed(&parsed, Some(&template), db1_hash("GPREF")),
            Some(target)
        );

        // 置为 Unset 后写入 UNSET_WORD，两侧均不得误认作有效 RefNo
        draft
            .set_attribute(&template, db1_hash("GPREF"), &DescriptorValue::Unset, TextFormat::Utf8)
            .unwrap();
        assert_eq!(read_reference_attribute(&draft, &template, db1_hash("GPREF")), None);
        let unset_placed = draft.encode(1, 0, 0);
        let unset_parsed = ParsedElement::parse_as(&unset_placed.bytes, TextFormat::Utf8).unwrap();
        assert_eq!(
            read_reference_from_parsed(&unset_parsed, Some(&template), db1_hash("GPREF")),
            None
        );

        // 显式引用字段（SPRE）读取及哨兵过滤
        set(&mut draft, "SPRE", DescriptorValue::RefNo(target)).unwrap();
        assert_eq!(
            read_reference_attribute(&draft, &template, db1_hash("SPRE")),
            Some(target)
        );
        let explicit_placed = draft.encode(1, 0, 0);
        let explicit_parsed = ParsedElement::parse_as(&explicit_placed.bytes, TextFormat::Utf8).unwrap();
        assert_eq!(
            read_reference_from_parsed(&explicit_parsed, Some(&template), db1_hash("SPRE")),
            Some(target)
        );

        // 显式流落入哨兵值或零 refno 均判空
        draft.set_explicit_refno(db1_hash("SPRE"), RefNo::new(UNSET_SENTINELS[0], 0));
        assert_eq!(read_reference_attribute(&draft, &template, db1_hash("SPRE")), None);
    }

    #[test]
    fn a_type_18_set_takes_well_formed_records_and_reads_them_back() {
        let hash = db1_hash("UDASTB");
        let mut template = template();
        template.attrs.push(attr(hash, 18, 1, 0, 2));
        let mut draft = draft();
        let data = vec![2, 3, 41, 7, 4, 42, 8, 9];
        draft.set_attribute(&template, hash, &DescriptorValue::RawWords(data.clone()), TextFormat::Utf8).unwrap();
        assert_eq!(draft.explicit_words(hash).map(|(_, words)| words), Some(data.clone()));
        let reread = RecordDraft::from_record_bytes(&draft.encode(1, 0, 0).bytes).unwrap();
        assert_eq!(reread.explicit_words(hash).map(|(_, words)| words), Some(data), "the records read back word for word");
    }

    #[test]
    fn a_type_18_set_refuses_malformed_records_and_can_be_cleared() {
        let hash = db1_hash("UDASTB");
        let mut template = template();
        template.attrs.push(attr(hash, 18, 1, 0, 2));
        let mut draft = draft();
        let before = draft.encode(1, 0, 0).bytes;

        for value in [
            DescriptorValue::RawWords(vec![7, 9]),
            DescriptorValue::Int(3),
            DescriptorValue::RawWords(vec![0]),
            DescriptorValue::RawWords(vec![1, 1]), // no key
            DescriptorValue::RawWords(vec![2, 2, 5]), // wrong count
            DescriptorValue::RawWords(vec![1, 2, 5, 0]), // trailing word
            DescriptorValue::RawWords(vec![1, u32::MAX, 5]),
            DescriptorValue::RawWords(vec![1, 2, 0x8000_0001]), // table sentinel
            DescriptorValue::RawWords(vec![3, 41, 7]), // no count
            DescriptorValue::RawWords(vec![2, 3, 41, 7, 3, 41, 8]), // duplicate key
        ] {
            let err = draft.set_attribute(&template, hash, &value, TextFormat::Utf8).unwrap_err();
            assert!(matches!(err, AttributeWriteError::SetValueRefused { hash: h } if h == hash), "{value:?}: {err}");
        }
        assert_eq!(draft.encode(1, 0, 0).bytes, before, "a refused set leaves the record as it was");

        draft.set_attribute(&template, hash, &DescriptorValue::Unset, TextFormat::Utf8).unwrap();
        draft.set_attribute(&template, hash, &DescriptorValue::RawWords(vec![]), TextFormat::Utf8).unwrap();
        assert!(draft.explicit_words(hash).is_none(), "clearing leaves no explicit field");
    }
}
