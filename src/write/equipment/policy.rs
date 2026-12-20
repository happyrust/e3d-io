use super::storage::require;
use super::{refused, Result};
use crate::write::{batch::BatchTarget, BatchOp, BatchSpec, Transaction};
use crate::RefNo;
use e3d_attlib::db1_hash;
use std::collections::BTreeSet;

const PRIMITIVES: [&str; 8] = [
    "BOX", "CYLI", "CONE", "DISH", "SNOU", "PYRA", "CTOR", "RTOR",
];
fn allowed(noun: u32) -> bool {
    noun == db1_hash("EQUI")
        || noun == db1_hash("SUBE")
        || PRIMITIVES.iter().any(|v| noun == db1_hash(v))
}
fn check_parent(tx: &mut Transaction<'_>, owner: RefNo, noun: u32) -> Result<()> {
    require(
        tx.layout_of(owner)? == crate::record::template::StorageLayout::Wide,
        "compact owner refused",
    )?;
    let parent = tx.noun_of(owner)?;
    let ok = if noun == db1_hash("EQUI") {
        parent == db1_hash("ZONE")
    } else {
        parent == db1_hash("EQUI") || (noun != db1_hash("SUBE") && parent == db1_hash("SUBE"))
    };
    require(
        ok && owner.dbno() == tx.dbno(),
        "unsupported equipment owner or foreign database",
    )
}
pub(super) struct Scope {
    pub affected: BTreeSet<String>,
}
impl Scope {
    pub fn new(spec: &BatchSpec) -> Result<Self> {
        require(!spec.ops.is_empty(), "empty equipment batch")?;
        for op in &spec.ops {
            match op {
                BatchOp::Insert { noun, .. } => require(
                    noun == "EQUI" || noun == "SUBE" || PRIMITIVES.contains(&noun.as_str()),
                    "unsupported equipment noun",
                )?,
                BatchOp::Reference { .. } | BatchOp::Unreference { .. } => {
                    return Err(refused("group edits are outside the equipment scope"))
                }
                _ => {}
            }
            match op {
                BatchOp::Insert { attrs, aabb, .. } | BatchOp::Set { attrs, aabb, .. } => {
                    require(aabb.is_none(), "caller supplied AABB not allowed")?;
                    for attr in attrs {
                        require(!attr.hunk, "hunks are not enabled for equipment")?;
                        let name = attr.name.to_ascii_uppercase();
                        match name.as_str() {
                            "NAME" | "DESC" | "PURP" | "FUNC" | "BUIL" | "NUMB" => {}
                            "POS" | "ORI" | "ORIENT" | "XOFF" | "YOFF" | "XTSH" | "YTSH"
                            | "XBTS" | "YBTS" => {
                                let expected = if matches!(name.as_str(), "POS" | "ORI" | "ORIENT")
                                {
                                    3
                                } else {
                                    1
                                };
                                require(
                                    attr.text.split_whitespace().count() == expected,
                                    "wrong geometry component count",
                                )?;
                                for v in attr.text.split_whitespace() {
                                    require(
                                        v.parse::<f64>().is_ok_and(f64::is_finite),
                                        "invalid geometry component",
                                    )?;
                                }
                            }
                            "XLEN" | "YLEN" | "ZLEN" | "DIAM" | "HEIG" | "DTOP" | "DBOT"
                            | "RADI" | "RINS" | "ROUT" | "ANGL" | "XTOP" | "YTOP" | "XBOT"
                            | "YBOT" | "CRAD" | "DRAD" | "BDIA" | "TDIA" | "XTLE" | "YTLE"
                            | "XBLE" | "YBLE" => {
                                let v = attr.text.parse::<f64>().map_err(refused)?;
                                require(v.is_finite() && v > 0., "invalid equipment dimension")?;
                            }
                            _ => {
                                return Err(refused(format!(
                                    "attribute {name} has not been qualified for equipment edits"
                                )))
                            }
                        }
                    }
                }
                BatchOp::Move { aabb: Some(_), .. } => {
                    return Err(refused("caller supplied AABB not allowed"))
                }
                _ => {}
            }
        }
        Ok(Self {
            affected: BTreeSet::new(),
        })
    }

    pub fn check(&mut self, tx: &mut Transaction<'_>, target: BatchTarget<'_>) -> Result<()> {
        let deleting = matches!(target, BatchTarget::Delete(_));
        let id = match target {
            BatchTarget::Insert { owner, noun } => {
                check_parent(tx, owner, db1_hash(noun))?;
                self.affected.insert(owner.to_string());
                return Ok(());
            }
            BatchTarget::Move { target, owner } => {
                let noun = tx.noun_of(target)?;
                check_parent(tx, owner, noun)?;
                self.affected.insert(owner.to_string());
                target
            }
            BatchTarget::Set(id)
            | BatchTarget::Rename(id)
            | BatchTarget::Delete(id)
            | BatchTarget::Reorder(id) => id,
            BatchTarget::Group(_) => return Err(refused("groups not supported")),
        };
        let mut stack = vec![id];
        let mut visited = BTreeSet::new();
        while let Some(item) = stack.pop() {
            require(visited.insert(item), "cycle or duplicate child")?;
            require(
                tx.layout_of(item)? == crate::record::template::StorageLayout::Wide,
                "compact equipment refused",
            )?;
            let noun = tx.noun_of(item)?;
            require(
                item.dbno() == tx.dbno() && allowed(noun),
                "unsupported equipment subtree, connected object or foreign database",
            )?;
            let owner = tx.owner_of(item)?.ok_or_else(|| refused("missing owner"))?;
            check_parent(tx, owner, noun)?;
            self.affected.insert(owner.to_string());
            self.affected.insert(item.to_string());
            stack.extend(tx.members_after_batch(item)?);
        }
        if deleting {
            tx.require_no_group_dependents(&visited)?;
        }
        Ok(())
    }
}
