//! Widen a gathered compact record using its exact physical descriptors.
//! Retain the original draft on any ambiguity. The on-disk header and block
//! addresses are finalized by the normal record placer.
use super::record::{put_real_wide, RecordDraft};
use crate::record::descriptor::descriptor_is_array;
use crate::record::descriptor::UNSET_SENTINELS;
use crate::record::template::{NounTemplate, DEFAULT_RECORD_WORD_BIAS, WIDE_LAYOUT_FLAG};

const HEADER: usize = DEFAULT_RECORD_WORD_BIAS as usize;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("cannot widen compact record at attribute {hash:#x}: {reason}")]
pub struct WidenError {
    pub hash: u32,
    pub reason: &'static str,
}
fn error(hash: u32, reason: &'static str) -> WidenError {
    WidenError { hash, reason }
}

fn real_slots(
    hash: u32,
    source: &[u32],
    target: &mut [u32],
    array: bool,
) -> Result<(), WidenError> {
    let prefix = usize::from(array);
    if source.is_empty()
        || target.is_empty()
        || source.len() < prefix
        || target.len() != prefix + (source.len() - prefix) * 2
    {
        return Err(error(hash, "invalid real width"));
    }
    if !array && source.len() != 1 {
        return Err(error(hash, "unexpected scalar width"));
    }
    if UNSET_SENTINELS.contains(&source[0]) {
        target.fill(0);
        target[0] = super::attr::UNSET_WORD;
        return Ok(());
    }
    if array {
        if source[0] as usize > source.len() - 1 {
            return Err(error(hash, "invalid array length"));
        }
        target[0] = source[0];
    }
    for (i, &bits) in source[prefix..].iter().enumerate() {
        let value = f32::from_bits(bits);
        if !value.is_finite() {
            return Err(error(hash, "non-finite compact real"));
        }
        put_real_wide(target, prefix + 2 * i, f64::from(value));
    }
    Ok(())
}

fn widen_explicit(bytes: &[u8]) -> Result<Vec<u8>, WidenError> {
    if !bytes.len().is_multiple_of(4) {
        return Err(error(0, "partial explicit word"));
    }
    let mut result = Vec::with_capacity(bytes.len());
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        if bytes[cursor..cursor + 4] == [0; 4] {
            if bytes[cursor..].iter().any(|b| *b != 0) {
                return Err(error(0, "unexpected bytes after explicit terminator"));
            }
            result.extend_from_slice(&bytes[cursor..]);
            break;
        }
        let Some(head) = bytes.get(cursor..cursor + 8) else {
            return Err(error(0, "partial explicit header"));
        };
        let hash = u32::from_be_bytes(head[0..4].try_into().unwrap());
        let header = u32::from_be_bytes(head[4..8].try_into().unwrap());
        let n = (header & 0xffff) as usize;
        let flags = header & 0x03ff_0000;
        let ty = header >> 26;
        let start = cursor + 8;
        let end = start + 4 * n;
        let data = bytes
            .get(start..end)
            .ok_or_else(|| error(hash, "truncated explicit attribute"))?;
        if !matches!(ty, 2 | 6) {
            result.extend_from_slice(&bytes[cursor..end]);
        } else {
            let prefix = usize::from(ty == 6);
            if n == 0 || (ty == 2 && n != 1) || n > 0xffff || 2 * n - prefix > 0xffff {
                return Err(error(hash, "unexpected explicit real width"));
            }
            let words: Vec<_> = data
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(u32::from_be_bytes)
                .collect();
            let mut wide = vec![0; 2 * n - prefix];
            real_slots(hash, &words, &mut wide, ty == 6)?;
            result.extend_from_slice(&head[0..4]);
            result.extend_from_slice(&((ty << 26) | flags | wide.len() as u32).to_be_bytes());
            for word in wide {
                result.extend_from_slice(&word.to_be_bytes());
            }
        }
        cursor = end;
    }
    Ok(result)
}

impl RecordDraft {
    /// Convert only a matching compact draft. Returns false for an already
    /// wide record. A failed conversion leaves all fields untouched.
    pub fn widen_compact(&mut self, template: &NounTemplate) -> Result<bool, WidenError> {
        if self.implicit.len() < HEADER || self.noun_hash != template.noun_hash {
            return Err(error(0, "wrong noun or incomplete header"));
        }
        if self.implicit[10] & WIDE_LAYOUT_FLAG != 0 {
            return Ok(false);
        }
        // An explicit-only noun such as ATTRRL has no chunk-1 payload.
        // Accept that shape only when the gathered record and every physical
        // descriptor agree that the body contains no implicit slots.
        if !template.is_authoritative()
            || (template.defaults.implicit.is_empty()
                && (self.implicit.len() != HEADER
                    || template.attrs.iter().any(|a| {
                        a.compact.location.word_offset() != 0 || a.wide.location.word_offset() != 0
                    })))
        {
            return Err(error(0, "missing physical layout"));
        }
        if self.implicit[0] as usize != self.implicit.len() {
            return Err(error(0, "inconsistent implicit length"));
        }
        if template.attrs.is_empty() {
            return Err(error(0, "missing widened physical mapping"));
        }
        let mut dest = vec![0; HEADER + template.defaults.implicit.len()];
        dest[..6].copy_from_slice(&self.implicit[..6]);
        dest[0] = dest.len() as u32;
        dest[10] = (self.implicit[10] & 0xf000_0000) | WIDE_LAYOUT_FLAG;
        let mut occupied = vec![None; dest.len()];
        let mut covered = vec![false; self.implicit.len()];
        for attr in &template.attrs {
            let hash = attr.hash;
            let from = attr.compact.location.word_offset() as usize;
            let to = attr.wide.location.word_offset() as usize;
            if from == 0 && to == 0 {
                continue;
            }
            if from < HEADER || to < HEADER || !attr.authoritative {
                return Err(error(hash, "unconfirmed implicit mapping"));
            }
            let source_len = attr.compact.storage_words as usize;
            let dest_len = attr.wide.storage_words as usize;
            if source_len == 0 || dest_len == 0 {
                return Err(error(hash, "empty storage"));
            }
            let a = from
                .checked_add(source_len)
                .ok_or_else(|| error(hash, "source overflow"))?;
            let b = to
                .checked_add(dest_len)
                .ok_or_else(|| error(hash, "destination overflow"))?;
            let input = self
                .implicit
                .get(from..a)
                .ok_or_else(|| error(hash, "compact slot outside record"))?;
            let output = dest
                .get_mut(to..b)
                .ok_or_else(|| error(hash, "wide slot outside record"))?;
            if attr.storage_type_code == 5
                && (attr.compact.location.bool_bit_index() != attr.wide.location.bool_bit_index()
                    || attr.compact.location.bool_bit_index().is_none()
                    || source_len != 1
                    || dest_len != 1)
            {
                return Err(error(hash, "incompatible packed bit layout"));
            }
            if occupied[to..b].iter().any(Option::is_some) {
                if attr.storage_type_code == 5 && occupied[to] == Some((from, true)) {
                    continue;
                }
                return Err(error(hash, "overlapping wide mappings"));
            }
            if covered[from..a].iter().any(|v| *v) {
                return Err(error(hash, "overlapping compact mappings"));
            }
            covered[from..a].fill(true);
            occupied[to..b].fill(Some((from, attr.storage_type_code == 5)));
            match attr.storage_type_code {
                2 | 6 => real_slots(hash, input, output, descriptor_is_array(attr))?,
                _ if source_len == dest_len => output.copy_from_slice(input),
                _ => return Err(error(hash, "unsupported width change")),
            }
        }
        if self.implicit[HEADER..]
            .iter()
            .zip(&covered[HEADER..])
            .any(|(&v, ok)| v != 0 && !ok)
        {
            return Err(error(0, "unmapped nonzero implicit data"));
        }
        let tail = widen_explicit(self.raw_explicit_stream())?;
        self.replace_compact_storage(dest, tail);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::template::{
        EncodedLocation, MemberListKind, NounDefaults, StorageDescriptor, TemplateAttr,
    };
    use crate::RefNo;
    fn slot(i: u32, n: u32) -> StorageDescriptor {
        StorageDescriptor {
            storage_words: n,
            location: EncodedLocation { raw: i },
            flags: 0,
        }
    }
    fn attr(h: u32, ty: u32, i: u32, n: u32, j: u32, m: u32) -> TemplateAttr {
        TemplateAttr {
            hash: h,
            stride: 40,
            aux: 0,
            storage_type_code: ty,
            logical_count: if ty == 6 { 2 } else { 1 },
            compact: slot(i, n),
            wide: slot(j, m),
            tail: vec![],
            authoritative: true,
        }
    }
    fn setup() -> (RecordDraft, NounTemplate) {
        let t = NounTemplate {
            noun_hash: 900,
            cached_index: Default::default(),
            member_list_kind: MemberListKind::Owned,
            is_primary: false,
            attrs: vec![
                attr(1, 2, 11, 1, 11, 2),
                attr(2, 6, 12, 3, 13, 5),
                attr(3, 5, 15, 1, 18, 1),
                attr(4, 5, 15 + (3 << 20), 1, 18 + (3 << 20), 1),
                attr(5, 4, 16, 2, 19, 2),
            ],
            defaults: NounDefaults {
                implicit: vec![0; 10],
                explicit: vec![],
            },
        };
        let mut raw = vec![0; 18];
        raw[0] = 18;
        raw[6] = 9;
        raw[10] = 0x1000_0230;
        raw[11] = 1.5f32.to_bits();
        raw[12] = 2;
        raw[13] = (-2.25f32).to_bits();
        raw[14] = 3.75f32.to_bits();
        raw[15] = 9;
        raw[16] = 24384;
        raw[17] = 47;
        let mut d = RecordDraft::new(
            RefNo::new(24384, 10),
            900,
            RefNo::new(24384, 5),
            raw,
            vec![RefNo::new(24384, 15)],
            vec![],
        )
        .unwrap();
        d.set_explicit_words(17, 2 << 10, vec![0.125f32.to_bits()]);
        d.set_explicit_words(18, 6 << 10, vec![2, 1.0f32.to_bits(), (-7.0f32).to_bits()]);
        d.set_explicit_words(19, 3 << 10, vec![55]);
        (d, t)
    }
    #[test]
    fn moves_words_and_promotes_both_numeric_streams_once() {
        let (mut d, t) = setup();
        assert!(d.widen_compact(&t).unwrap());
        assert_eq!(d.implicit()[0], 21);
        assert_eq!(&d.implicit()[6..10], &[0; 4]);
        assert_eq!(d.implicit()[10], 0x3000_0000);
        assert_eq!(&d.implicit()[11..13], &[0, 0x3ff80000]);
        assert_eq!(&d.implicit()[13..18], &[2, 0, 0xc0020000, 0, 0x400e0000]);
        assert_eq!(&d.implicit()[18..], &[9, 24384, 47]);
        assert_eq!(d.explicit_words(17).unwrap().1, vec![0, 0x3fc00000]);
        assert_eq!(
            d.explicit_words(18).unwrap().1,
            vec![2, 0, 0x3ff00000, 0, 0xc01c0000]
        );
        assert_eq!(d.explicit_words(19).unwrap().1, vec![55]);
        assert_eq!(d.members(), &[RefNo::new(24384, 15)]);
        assert!(!d.widen_compact(&t).unwrap());
    }
    #[test]
    fn invalid_layout_and_counts_never_partially_promote() {
        for which in 0..6 {
            let (mut d, mut t) = setup();
            match which {
                0 => t.attrs[0].wide.location.raw = 60,
                1 => t.attrs[1].authoritative = false,
                2 => t.attrs[1].wide.location.raw = 11,
                3 => d.implicit[12] = 3,
                4 => t.attrs[0].compact.location.raw = 0,
                _ => d.set_explicit_words(17, 2 << 10, vec![1, 2]),
            }
            let old = d.implicit.clone();
            let tail = d.explicit_stream_words();
            assert!(d.widen_compact(&t).is_err());
            assert_eq!(old, d.implicit);
            assert_eq!(tail, d.explicit_stream_words());
        }
    }

    #[test]
    fn widening_keeps_unknown_tails_and_pending_hunks() {
        let (mut d, t) = setup();
        let raw = vec![0x7fff_ffff, 0, 0x0102_0304];
        d.set_explicit_words(21, (14 << 10) | 7, raw.clone());
        d.set_int_array_hunk(34, &[1, 2, 3]).unwrap();
        let hunks = d.hunks.clone();
        d.widen_compact(&t).unwrap();
        assert_eq!(d.hunks, hunks);
        assert_eq!(d.explicit_words(21), Some(((14 << 10) | 7, raw)));
    }

    #[test]
    fn widen_promotes_negative_numbers_and_normalizes_unset() {
        let (mut d, t) = setup();
        d.implicit[11] = UNSET_SENTINELS[0];
        d.implicit[12] = UNSET_SENTINELS[1];
        d.widen_compact(&t).unwrap();
        assert_eq!(d.implicit[11], super::super::attr::UNSET_WORD);
        assert_eq!(d.implicit[13], super::super::attr::UNSET_WORD);
        assert_eq!(&d.implicit[14..18], &[0; 4]);
        let bytes = d.encode(13, 0, 1).bytes;
        let decoded = RecordDraft::from_record_bytes(&bytes).unwrap();
        assert_eq!(&decoded.implicit[11..], &d.implicit[11..]);
        assert_eq!(decoded.explicit_words(18), d.explicit_words(18));
        assert_eq!(decoded.members(), d.members());
    }

    #[test]
    fn missing_real_and_duplicate_slots_leave_the_source_intact() {
        let (mut d, mut template) = setup();
        let same = d.implicit.clone();
        template.attrs[3].wide.location.raw = 19 + (3 << 20);
        assert!(d.widen_compact(&template).is_err());
        assert_eq!(d.implicit, same);
        let (mut d, t) = setup();
        d.implicit[11] = f32::INFINITY.to_bits();
        let before = d.implicit.clone();
        assert!(d.widen_compact(&t).is_err());
        assert_eq!(d.implicit, before);
        let (mut d, t) = setup();
        d.implicit[11] = 0f32.to_bits();
        d.widen_compact(&t).unwrap();
        assert_eq!(&d.implicit()[11..13], &[0, 0]);
    }

    #[test]
    fn explicit_only_layout_is_valid_without_chunk_one() {
        let (mut d, mut t) = setup();
        d.implicit.truncate(HEADER);
        d.implicit[0] = HEADER as u32;
        t.defaults.implicit.clear();
        t.attrs = vec![attr(17, 2, 0, 1, 0, 2)];
        assert!(d.widen_compact(&t).unwrap());
        assert_eq!(d.implicit.len(), HEADER);
        assert_eq!(d.explicit_words(17).unwrap().1, vec![0, 0x3fc00000]);
    }
}
