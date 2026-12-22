//! Checked inline project attributes. The caller supplies the dictionary
//! snapshot in MDB order. Reference-valued and external storage require
//! separate index/heap handling and are refused here.
use super::{DescriptorValue, ElementWrite, RecordDraft, RefNo, Transaction, TransactionError};
use crate::uda_catalog::{UdaCatalog, UdaDefaultResolution};

fn invalid(message: impl Into<String>) -> TransactionError {
    TransactionError::Integrity {
        detail: message.into(),
    }
}

impl Transaction<'_> {
    /// Set a scalar project attribute from the caller's ordered Dictionary
    /// snapshot. Both STUDNA and DYUDNA names are resolved by UdaCatalog.
    /// Unset removes the physical value, including an unambiguous old key.
    /// The return value is the dictionary default after an unset, or the
    /// supplied value. No default is inserted into the explicit stream.
    pub fn set_dictionary_uda(
        &mut self,
        refno: RefNo,
        catalog: &UdaCatalog,
        name: &str,
        value: &DescriptorValue,
    ) -> Result<DescriptorValue, TransactionError> {
        let noun = self.draft_noun(refno, "edit UDA")?;
        let key_name = name.strip_prefix(':').unwrap_or(name);
        if key_name.trim().is_empty() {
            return Err(invalid("missing UDA name"));
        }
        let def = catalog
            .by_name(key_name)
            .into_iter()
            .find(|d| d.applies_to(noun))
            .ok_or_else(|| invalid(format!("{refno}: no applicable UDA {name}")))?;
        let key = def.key;
        if def.is_pseudo {
            return Err(invalid("pseudo UDA"));
        }
        Self::check_uda_target(key, 0)?;
        // A first assignment has no existing field to check. Its new UKEY
        // must not also supply a value for a different definition's OLDKEY.
        let ambiguous = |hash| {
            catalog
                .definitions()
                .iter()
                .filter(|d| d.answers_key(hash))
                .nth(1)
                .is_some()
        };
        if ambiguous(key) {
            return Err(invalid("ambiguous UDA destination key"));
        }
        let mut draft = match self.writes.get(&refno) {
            Some(ElementWrite::Insert(d) | ElementWrite::Update(d)) => d.clone(),
            Some(ElementWrite::Delete(_)) => return Err(invalid("deleted UDA owner")),
            None => {
                let raw = self
                    .engine
                    .find_element(refno)?
                    .ok_or(TransactionError::NotFound { refno })?;
                self.widen_if_needed(RecordDraft::from_record_bytes(&raw.raw_bytes)?)?
            }
        };
        let fields = draft.parse_explicit_fields();
        let consumed = fields
            .iter()
            .map(|(_, _, words)| words.len() + 2)
            .sum::<usize>();
        if draft.explicit_stream_words()[consumed..]
            .iter()
            .any(|&w| w != 0)
        {
            return Err(invalid("malformed explicit stream"));
        }
        let mut old_code = None;
        for &(hash, code, _) in &fields {
            if !def.answers_key(hash) {
                continue;
            }
            Self::check_uda_target(hash, code)?;
            if (hash != key && ambiguous(hash)) || old_code.replace(code).is_some() {
                return Err(invalid("ambiguous old/current UDA keys"));
            }
        }
        let kind = def
            .value_type
            .as_deref()
            .ok_or_else(|| invalid("unknown UDA type"))?;
        let storage = match kind {
            "TEXT" if old_code == Some(0x2800) => 0x2800,
            "TEXT" => 0x3c00,
            "REAL" => 0x0800,
            "INT" => 0x0c00,
            "LOG" => 0x1400,
            _ => return Err(invalid(format!("unsupported dictionary UDA type {kind}"))),
        };
        if old_code.is_some_and(|n| n != storage) {
            return Err(invalid("stored UDA type differs from dictionary"));
        }
        let words = match (kind, value) {
            (_, DescriptorValue::Unset) => None,
            ("TEXT", DescriptorValue::Text(text)) => {
                let bytes = crate::record::text::encode_as(text, self.text_format)
                    .map_err(|e| invalid(format!("UDA text encoding: {e}")))?;
                if text.contains('\0')
                    || (def.length > 0 && bytes.len() > def.length as usize)
                    || bytes.len().div_ceil(4) >= crate::write::record::MAX_INLINE_DATA_WORDS
                {
                    return Err(invalid("invalid or overlong inline UDA text"));
                }
                let mut words = vec![bytes.len() as u32];
                words.extend(crate::record::text::pack_words(&bytes));
                Some(words)
            }
            ("INT", DescriptorValue::Int(v)) => Some(vec![*v as u32]),
            ("LOG", DescriptorValue::Bool(v)) => Some(vec![u32::from(*v)]),
            ("REAL", DescriptorValue::Real(v)) if v.is_finite() => {
                let bits = v.to_bits();
                Some(vec![bits as u32, (bits >> 32) as u32])
            }
            _ => return Err(invalid(format!("invalid value for {kind} UDA {name}"))),
        };
        if let Some(old) = def.old_key.filter(|old| *old != key) {
            draft.remove_explicit(old);
        }
        let result = if let Some(data) = words {
            draft.set_explicit_words_checked(key, storage, data)?;
            value.clone()
        } else {
            draft.remove_explicit(key);
            match def.resolve_default() {
                UdaDefaultResolution::Value(v) => v,
                _ => DescriptorValue::Unset,
            }
        };
        self.batch_checks.managed = true;
        self.batch_checks.watch(refno);
        *self.draft_mut(refno, "edit UDA")? = draft;
        Ok(result)
    }
}
