//! Single-row branch batches stay within `branch_recompute_row` scope
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 10.10; Property 14;
//! requirements 5.8 and 5.9).

mod common;
#[path = "common/spatial_write.rs"]
mod spatial_write;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use common::catalogue::{self, AMS_DIR, CATALOGUE_DBS};
use common::corpus::AMS251142;
use common::write_fixture::DbCopy;
use e3d_attlib::db1_hash;
use e3d_io::core_rules::{branch_recompute_row, BranchChange, Scope, Trigger};
use e3d_io::index::SpamapEntry;
use e3d_io::schema::{bundled_schema_root, SchemaPack};
use e3d_io::spatial::branch::EntryKind;
use e3d_io::spatial::SpatialPolicy;
use e3d_io::write::{MemberPosition, Transaction};
use e3d_io::{ReadOnlyEngine, RefNo};
use spatial_write::*;

struct SeededRows {
    bytes: Vec<u8>,
    zone: RefNo,
    other_pipe: RefNo,
    other_bran: RefNo,
    untouched_member: RefNo,
    bran: RefNo,
    members: [RefNo; 3],
    loose_member: RefNo,
}

fn shared_schema() -> &'static SchemaPack {
    static SCHEMA: OnceLock<SchemaPack> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        SchemaPack::open_version(bundled_schema_root(), "e3d31").expect("bundled schema opens")
    })
}

fn shared_seeded_rows() -> &'static SeededRows {
    static SEEDED: OnceLock<SeededRows> = OnceLock::new();
    SEEDED.get_or_init(|| {
        let copy = DbCopy::of(AMS251142);
        let world = {
            let mut eng = ReadOnlyEngine::open(&copy.path).unwrap();
            eng.scan_elements(e3d_io::engine::ScanTier::Header)
                .unwrap()
                .map(Result::unwrap)
                .find(|e| e.noun_hash == db1_hash("WORL"))
                .unwrap()
                .refno
        };
        let schema = shared_schema();
        let mut templates = provider();
        let mut tx = Transaction::open(&copy.path, &mut templates).unwrap();
        tx.mount_catalogue(Path::new(AMS_DIR).join(CATALOGUE_DBS[0]), schema)
            .unwrap();

        let zone = tx.insert(world, db1_hash("ZONE"), None, |_, _| Ok(())).unwrap();
        let pipe = tx.insert(zone, db1_hash("PIPE"), None, |_, _| Ok(())).unwrap();

        // Untouched sibling BRAN: must remain 100% byte-for-byte identical on
        // every single-tree row edit!
        let other_zone = tx.insert(world, db1_hash("ZONE"), None, |_, _| Ok(())).unwrap();
        tx.set(other_zone, "POS", "250 0 0").unwrap();
        let other_pipe = tx
            .insert(other_zone, db1_hash("PIPE"), None, |_, _| Ok(()))
            .unwrap();
        let other_bran = tx
            .insert(other_zone, db1_hash("BRAN"), None, |_, _| Ok(()))
            .unwrap();
        let untouched_member = tx
            .insert(other_bran, db1_hash("FTUB"), None, |_, _| Ok(()))
            .unwrap();
        tx.set(untouched_member, "POS", "9000 9000 9000").unwrap();

        // Target BRAN with 3 members (`SPRE = 0/0` point-box members so single-row
        // commits succeed under `Require` without extra caller-box edits).
        let bran = tx.insert(pipe, db1_hash("BRAN"), None, |_, _| Ok(())).unwrap();
        tx.set(bran, "HPOS", "0 0 0").unwrap();
        tx.set(bran, "TPOS", "0 0 3000").unwrap();
        let mut ms = Vec::new();
        for i in 0..3 {
            let m = tx.insert(bran, db1_hash("FTUB"), None, |_, _| Ok(())).unwrap();
            let z = (i + 1) * 600;
            tx.set(m, "POS", &format!("0 0 {z}")).unwrap();
            ms.push(m);
        }

        // Loose FTUB in `other_zone` ready for `MovedIn`.
        let loose_member = tx
            .insert(other_zone, db1_hash("FTUB"), None, |_, _| Ok(()))
            .unwrap();
        tx.set(loose_member, "POS", "500 500 500").unwrap();
        tx.set_aabb(loose_member, [490.0, 490.0, 490.0, 510.0, 510.0, 510.0])
            .unwrap();

        tx.commit(&request()).expect("seed rows commit");
        SeededRows {
            bytes: fs::read(&copy.path).unwrap(),
            zone,
            other_pipe,
            other_bran,
            untouched_member,
            bran,
            members: ms.try_into().unwrap(),
            loose_member,
        }
    })
}

fn by_refno_k(entries: &[SpamapEntry]) -> BTreeMap<(RefNo, u32), SpamapEntry> {
    entries.iter().map(|e| ((e.refno(), e.k()), *e)).collect()
}

fn allowed_by_row(
    owner: RefNo,
    owner_noun: u32,
    change: BranchChange,
    at: RefNo,
    members_for_neighbour: &[RefNo],
    surviving_members: &[RefNo],
) -> BTreeSet<(RefNo, u32)> {
    let row = branch_recompute_row(owner_noun, change);
    let mut allowed = BTreeSet::new();
    for (kind, (trigger, scopes)) in [
        (EntryKind::Member, row.member),
        (EntryKind::Tube, row.tube),
        (EntryKind::Head, row.head),
    ] {
        if trigger == Trigger::DoesNotTrigger {
            continue;
        }
        let k = kind.k();
        for sc in scopes {
            match sc {
                Scope::Itself => {
                    allowed.insert((at, k));
                }
                Scope::HeadwardNeighbour => {
                    if let Some(pos) = members_for_neighbour.iter().position(|&m| m == at) {
                        if pos > 0 {
                            allowed.insert((members_for_neighbour[pos - 1], k));
                        }
                    }
                }
                Scope::OwnerHead => {
                    allowed.insert((owner, 1));
                }
                Scope::WholeTree => {
                    if kind == EntryKind::Head {
                        allowed.insert((owner, 1));
                    } else {
                        for &m in surviving_members {
                            allowed.insert((m, k));
                        }
                    }
                }
                other => panic!("unexpected Scope variant: {other:?}"),
            }
        }
    }
    allowed
}

// Feature: write-path-phase-4-branch-spamap, Property 14: 单行批次的差异不超出触发范围
#[test]
fn every_single_row_batch_changes_only_entries_within_its_triggered_scope() {
    if catalogue::catalogue_paths().is_none()
        || common::missing(&[AMS251142, common::DESVIR])
    {
        return;
    }
    let seeded = shared_seeded_rows();
    let bran_noun = db1_hash("BRAN");
    let schema = shared_schema();

    for row_case in 0u8..9 {
        let temp = tempfile::tempdir().unwrap();
        let db_path = temp.path().join("ams251142_0001");
        fs::write(&db_path, &seeded.bytes).unwrap();
        let before = by_refno_k(&table(&db_path));

        let mut templates = provider();
        let mut tx = Transaction::open(&db_path, &mut templates)
            .unwrap()
            .with_spatial(SpatialPolicy::Require);
        tx.mount_catalogue(Path::new(AMS_DIR).join(CATALOGUE_DBS[0]), schema)
            .unwrap();

        let middle = seeded.members[1];
        let mut allowed: BTreeSet<(RefNo, u32)>;

        match row_case {
            // 0: MemberAttr (`POS` on middle member)
            0 => {
                tx.set(middle, "POS", "120 0 1200").unwrap();
                allowed = allowed_by_row(
                    seeded.bran,
                    bran_noun,
                    BranchChange::MemberAttr {
                        attr: db1_hash("POS"),
                    },
                    middle,
                    &seeded.members,
                    &seeded.members,
                );
            }
            // 1: OwnerAttr (`TPOS` on `bran`)
            1 => {
                tx.set(seeded.bran, "TPOS", "0 0 3500").unwrap();
                allowed = allowed_by_row(
                    seeded.bran,
                    bran_noun,
                    BranchChange::OwnerAttr {
                        attr: db1_hash("TPOS"),
                    },
                    seeded.bran,
                    &seeded.members,
                    &seeded.members,
                );
            }
            // 2: MemberInserted
            2 => {
                let ins = tx
                    .insert(seeded.bran, db1_hash("FTUB"), None, |_, _| Ok(()))
                    .unwrap();
                tx.set(ins, "POS", "0 0 2400").unwrap();
                let mut surv = seeded.members.to_vec();
                surv.push(ins);
                allowed = allowed_by_row(
                    seeded.bran,
                    bran_noun,
                    BranchChange::MemberInserted,
                    ins,
                    &surv,
                    &surv,
                );
            }
            // 3: MemberDeleted (middle member deleted)
            3 => {
                tx.delete(middle).unwrap();
                let surv = vec![seeded.members[0], seeded.members[2]];
                allowed = allowed_by_row(
                    seeded.bran,
                    bran_noun,
                    BranchChange::MemberDeleted,
                    middle,
                    &seeded.members,
                    &surv,
                );
                allowed.insert((middle, 0));
                allowed.insert((middle, 1));
            }
            // 4: MemberReordered
            4 => {
                tx.reorder(middle, MemberPosition::First).unwrap();
                let surv = vec![middle, seeded.members[0], seeded.members[2]];
                allowed = allowed_by_row(
                    seeded.bran,
                    bran_noun,
                    BranchChange::MemberReordered,
                    middle,
                    &surv,
                    &surv,
                );
                allowed.extend(allowed_by_row(
                    seeded.bran,
                    bran_noun,
                    BranchChange::MemberReordered,
                    seeded.members[0],
                    &surv,
                    &surv,
                ));
            }
            // 5: MovedIn (`loose_member` moved into `bran`)
            5 => {
                tx.move_to(seeded.loose_member, seeded.bran, MemberPosition::Last)
                    .unwrap();
                let mut surv = seeded.members.to_vec();
                surv.push(seeded.loose_member);
                allowed = allowed_by_row(
                    seeded.bran,
                    bran_noun,
                    BranchChange::MovedIn,
                    seeded.loose_member,
                    &surv,
                    &surv,
                );
            }
            // 6: MovedOut (`middle` moved out into `zone`, with caller box for FTUB in `zone`)
            6 => {
                tx.move_to(middle, seeded.zone, MemberPosition::Last).unwrap();
                tx.set_aabb(middle, [-10.0, -10.0, -10.0, 10.0, 10.0, 10.0])
                    .unwrap();
                let surv = vec![seeded.members[0], seeded.members[2]];
                allowed = allowed_by_row(
                    seeded.bran,
                    bran_noun,
                    BranchChange::MovedOut,
                    middle,
                    &seeded.members,
                    &surv,
                );
                allowed.insert((middle, 0));
                allowed.insert((middle, 1));
            }
            // 7: OwnerPose (reparenting `bran` under `other_pipe` in translated `other_zone` changes `bran`'s world pose)
            7 => {
                tx.move_to(seeded.bran, seeded.other_pipe, MemberPosition::Last)
                    .unwrap();
                allowed = allowed_by_row(
                    seeded.bran,
                    bran_noun,
                    BranchChange::OwnerPose,
                    seeded.bran,
                    &seeded.members,
                    &seeded.members,
                );
            }
            // 8: AncestorPose (`POS` on `zone`)
            _ => {
                tx.set(seeded.zone, "POS", "0 300 0").unwrap();
                allowed = allowed_by_row(
                    seeded.bran,
                    bran_noun,
                    BranchChange::AncestorPose,
                    seeded.zone,
                    &seeded.members,
                    &seeded.members,
                );
            }
        }

        tx.commit(&request())
            .unwrap_or_else(|e| panic!("row_case {row_case} failed: {e}"));
        let after = by_refno_k(&table(&db_path));

        let all_keys: BTreeSet<(RefNo, u32)> =
            before.keys().chain(after.keys()).copied().collect();
        for key in all_keys {
            if before.get(&key) != after.get(&key) {
                assert!(
                    allowed.contains(&key),
                    "row_case {row_case}: {:?} changed outside triggered scope {:?}",
                    key,
                    allowed
                );
            }
        }

        // Sibling `other_bran` and `untouched_member` are never touched in any case!
        assert_eq!(
            before.get(&(seeded.other_bran, 1)),
            after.get(&(seeded.other_bran, 1)),
            "row_case {row_case}: sibling BRAN untouched"
        );
        assert_eq!(
            before.get(&(seeded.untouched_member, 0)),
            after.get(&(seeded.untouched_member, 0)),
            "row_case {row_case}: sibling member untouched"
        );
    }
}
