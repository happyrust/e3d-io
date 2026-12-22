//! Resource checks for partial publication. Inserts, name resolution, and
//! changes of ownership can rebind later instructions and stay indivisible.
use super::{invalid, Entry, WorkError};
use crate::write::batch::{BatchOp, BatchPosition, BatchSpec, ElementRef};
use crate::write::Transaction;
use crate::RefNo;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Dependencies {
    attributes: BTreeSet<(RefNo, String)>,
    exclusive: BTreeSet<RefNo>,
    reads: BTreeSet<RefNo>,
}

fn numeric(value: &ElementRef) -> Result<RefNo, WorkError> {
    match value {
        ElementRef::RefNo(id) if id.is_valid() => Ok(*id),
        _ => Err(invalid("partial save needs stable numeric references")),
    }
}

impl Dependencies {
    fn anchor(&mut self, pos: &BatchPosition) -> Result<(), WorkError> {
        if let BatchPosition::Before(id) | BatchPosition::After(id) = pos {
            self.reads.insert(numeric(id)?);
        }
        Ok(())
    }

    pub(super) fn collect(tx: &mut Transaction<'_>, entries: &[Entry]) -> Result<Self, WorkError> {
        let mut set = Self::default();
        for entry in entries {
            let batch = BatchSpec::from_json_str(&entry.instructions).map_err(invalid)?;
            for op in batch.ops {
                match op {
                    BatchOp::Set {
                        refno,
                        attrs,
                        aabb: None,
                    } if !attrs.is_empty() => {
                        let id = numeric(&refno)?;
                        for attr in attrs {
                            let name = attr.name.to_ascii_uppercase();
                            if super::super::integrity::independent_attribute(&name) {
                                set.attributes.insert((id, name));
                            } else if name == "MDSYSF" && !attr.hunk {
                                use crate::record::descriptor::DescriptorValue;
                                match tx.parse_attr_value(id, &name, &attr.text)? {
                                    DescriptorValue::RefNoArray(ids) => {
                                        for target in ids {
                                            if target == RefNo::new(0, 0) {
                                                continue;
                                            }
                                            if target.dbno() != tx.dbno()
                                                || !tx.contains(target)?
                                                || tx.noun_of(target)?
                                                    != e3d_attlib::db1_hash("SYSGRP")
                                            {
                                                return Err(invalid(
                                                    "unresolved system group dependency",
                                                ));
                                            }
                                            set.reads.insert(target);
                                        }
                                    }
                                    DescriptorValue::Unset => {}
                                    _ => return Err(invalid("invalid system group dependency")),
                                }
                                set.attributes.insert((id, name));
                            } else if !attr.hunk
                                && matches!(
                                    name.as_str(),
                                    "POS" | "ORI" | "XLEN" | "YLEN" | "ZLEN" | "DIAM" | "HEIG"
                                )
                                && ["BOX", "CYLI"]
                                    .map(e3d_attlib::db1_hash)
                                    .contains(&tx.noun_of(id)?)
                            {
                                set.exclusive.insert(id);
                                let parent = tx
                                    .owner_of(id)?
                                    .filter(|p| p.is_valid())
                                    .ok_or_else(|| invalid("missing geometry owner"))?;
                                set.exclusive.insert(parent);
                            } else {
                                return Err(invalid("unqualified partial-save attribute"));
                            }
                        }
                    }
                    BatchOp::Reorder { refno, at } => {
                        let id = numeric(&refno)?;
                        let owner = tx
                            .owner_of(id)?
                            .filter(|p| p.is_valid())
                            .ok_or_else(|| invalid("missing member owner"))?;
                        set.exclusive.extend([id, owner]);
                        set.anchor(&at)?;
                    }
                    BatchOp::Reference { group, member, at } => {
                        set.exclusive.insert(numeric(&group)?);
                        set.reads.insert(numeric(&member)?);
                        set.anchor(&at)?;
                    }
                    BatchOp::Unreference { group, member } => {
                        set.exclusive.insert(numeric(&group)?);
                        set.reads.insert(numeric(&member)?);
                    }
                    _ => return Err(invalid(
                        "partial save cannot split creation, naming, deletion or ownership changes",
                    )),
                }
            }
        }
        Ok(set)
    }

    pub(super) fn check(&self, other: &Self) -> Result<(), WorkError> {
        if let Some((id, name)) = self.attributes.intersection(&other.attributes).next() {
            return Err(invalid(format!(
                "selected and retained batches both write {id}.{name}"
            )));
        }
        for (a, b) in [(self, other), (other, self)] {
            for id in &a.exclusive {
                if b.exclusive.contains(id)
                    || b.reads.contains(id)
                    || b.attributes.iter().any(|(r, _)| r == id)
                {
                    return Err(invalid(format!("shared partial-save dependency at {id}")));
                }
            }
        }
        Ok(())
    }
}
