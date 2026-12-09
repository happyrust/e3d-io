//! AF-66 (TASK-12, `docs/evidence/2026-12-07-b4-af66-claim.md`): which primary's
//! claim session E3D 3.1 moves when a member is added under, or deleted from,
//! a BRAN on `ams8000_0001`, measured live with `tools/e3d/claim_probe.ps1`
//! (`tools/e3d/claim_probe_af66.json`).
//!
//! E3D claims, and at SAVEWORK bumps, the nearest primary of an element whose
//! attribute it updates (`db4_check_element_update_ok` @ `0x5AE8E40`); the
//! member list (`LIST`) is exempt, a new primary is claimed for itself in the
//! create path, and the `CACHID` raise on the owner claims nothing. The
//! owner's extent plays no part. So a new or deleted *primary* member (ATTA)
//! leaves the BRAN's claim alone, in the session bucket's extent or not,
//! while a non-primary member (FTUB, BEND) added, changed or deleted bumps it.
//!
//! The tests verify that a new or deleted primary member (`ATTA`) leaves its
//! owner `BRAN`'s claim alone regardless of extent, while non-primary members
//! (`FTUB`, `BEND`) and `REORDER` bump the nearest primary as expected.

mod common;

use std::collections::BTreeMap;

use common::write_fixture::{DbCopy, AMS8000};
use common::DESVIR;
use e3d_attlib::db1_hash;
use e3d_io::index::ClaimTable;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::{DbView, SessionDate};
use e3d_io::spatial::SpatialPolicy;
use e3d_io::write::{SessionClock, SessionRequest, Transaction};
use e3d_io::RefNo;

type ClaimMap = BTreeMap<(u32, u32), (u32, u32)>;

fn claims(path: &std::path::Path) -> ClaimMap {
    let mut view = DbView::open(path).expect("open");
    let mut table = ClaimTable::open(&mut view);
    table
        .iter()
        .map(|entry| {
            let entry = entry.expect("the claim tree walks");
            ((entry.refno.word0, entry.refno.word1), (entry.owner, entry.session))
        })
        .collect()
}

fn sesno(path: &std::path::Path) -> u32 {
    DbView::open(path).expect("open").session().sesno
}

fn key(refno: RefNo) -> (u32, u32) {
    (refno.word0, refno.word1)
}

fn request(comment: &str) -> SessionRequest<'_> {
    let d = SessionDate { year: 2026, month: 12, day: 7, hour: 12, minute: 0, second: 0, millisecond: 0 };
    SessionRequest { user: "e3dio", comment, clock: Some(SessionClock::fixed(d, d)) }
}

/// BRAN /CODEX_DB8000_BR_COPY: extent 32576, outside the session bucket 24384.
const OTHER: RefNo = RefNo::new(32_576, 2);
/// BRAN /LV-CO-1RX-3070A: extent 24384, the session bucket's.
const SAME: RefNo = RefNo::new(24_384, 2517);

/// Insert one member of each noun under `owner` in one session; the claims
/// before and after, the new session number, and what was inserted.
fn insert_under(owner: RefNo, nouns: &[&str]) -> Option<(ClaimMap, ClaimMap, u32, Vec<RefNo>)> {
    if common::missing(&[AMS8000, DESVIR]) {
        return None;
    }
    let copy = DbCopy::of(AMS8000);
    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let before = claims(&copy.path);
    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    let made = nouns.iter().map(|noun| tx.insert(owner, db1_hash(noun), None, |_, _| Ok(())).expect("insert")).collect();
    tx.commit(&request("AF-66")).expect("commit");
    let new_sesno = sesno(&copy.path);
    Some((before, claims(&copy.path), new_sesno, made))
}

fn delete(refno: RefNo) -> Option<(ClaimMap, ClaimMap, u32)> {
    if common::missing(&[AMS8000, DESVIR]) {
        return None;
    }
    let copy = DbCopy::of(AMS8000);
    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let before = claims(&copy.path);
    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    tx.delete(refno).expect("delete");
    tx.commit(&request("AF-66 delete")).expect("commit");
    let new_sesno = sesno(&copy.path);
    Some((before, claims(&copy.path), new_sesno))
}

/// Live o1 (and the parity case `create/atta-under-bran-other-extent`).
#[test]
fn a_new_atta_leaves_a_bran_outside_the_bucket_extent_alone() {
    let Some((before, after, new_sesno, made)) = insert_under(OTHER, &["ATTA"]) else { return };
    assert_eq!(made[0].word0, 24_384);
    let prev = before.get(&key(OTHER)).copied().expect("owner claimed");
    assert_ne!(prev.1, new_sesno);
    assert_eq!(after.get(&key(OTHER)), Some(&prev), "E3D keeps BRAN claim after NEW ATTA");
    assert_eq!(after.get(&key(made[0])), Some(&(0, new_sesno)), "the new ATTA is a primary, claimed for itself");
}

/// Live s1 (and the parity case `create/atta-under-bran-same-extent`): the
/// extent is not what decides.
#[test]
fn a_new_atta_leaves_a_bran_in_the_bucket_extent_alone_too() {
    let Some((before, after, new_sesno, made)) = insert_under(SAME, &["ATTA"]) else { return };
    let prev = before.get(&key(SAME)).copied().expect("owner claimed");
    assert_ne!(prev.1, new_sesno);
    assert_eq!(after.get(&key(SAME)), Some(&prev), "E3D keeps BRAN claim after NEW ATTA");
    assert_eq!(after.get(&key(made[0])), Some(&(0, new_sesno)));
}

/// Live o2 and s2: two primary members, the same.
#[test]
fn two_new_attas_leave_either_bran_alone() {
    for owner in [OTHER, SAME] {
        let Some((before, after, new_sesno, made)) = insert_under(owner, &["ATTA", "ATTA"]) else { return };
        let prev = before.get(&key(owner)).copied().expect("owner claimed");
        assert_ne!(prev.1, new_sesno);
        assert_eq!(after.get(&key(owner)), Some(&prev), "{owner:?}");
        for atta in made {
            assert_eq!(after.get(&key(atta)), Some(&(0, new_sesno)));
        }
    }
}

/// Live s7: DELETE ATTA 24384/2508 withdraws its claim and leaves BRAN 24384/2506 alone.
#[test]
fn deleting_an_atta_leaves_its_bran_alone() {
    let atta = RefNo::new(24_384, 2508);
    let bran = RefNo::new(24_384, 2506);
    let Some((before, after, new_sesno)) = delete(atta) else { return };
    let prev = before.get(&key(bran)).copied().expect("bran claimed");
    assert_ne!(prev.1, new_sesno);
    assert!(before.contains_key(&key(atta)));
    assert_eq!(after.get(&key(atta)), None);
    assert_eq!(after.get(&key(bran)), Some(&prev));
}

/// Live o6, o8: a non-primary member climbs to the BRAN and bumps it, outside
/// the bucket's extent as well; with an ATTA beside it, the FTUB still decides.
#[test]
fn a_new_ftub_bumps_a_bran_outside_the_bucket_extent() {
    for nouns in [&["FTUB"][..], &["ATTA", "FTUB"][..]] {
        let Some((_, after, new_sesno, _)) = insert_under(OTHER, nouns) else { return };
        assert_eq!(after.get(&key(OTHER)), Some(&(0, new_sesno)), "{nouns:?}");
    }
}

/// Live o3: DELETE BEND 32576/4 bumps its BRAN 32576/2.
#[test]
fn deleting_a_bend_bumps_its_bran_outside_the_bucket_extent() {
    let Some((_, after, new_sesno)) = delete(RefNo::new(32_576, 4)) else { return };
    assert_eq!(after.get(&key(OTHER)), Some(&(0, new_sesno)));
}

/// AF-2 g / AF-12 (`structure/reorder` and `structure/reorder-stru`):
/// reordering a primary bumps its own claim, keeps its owner's claim, and
/// keeps any subtree carrier whose `CACHID` was raised alone.
#[test]
fn reordering_a_primary_bumps_itself_while_owner_and_subtree_carriers_stay_put() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let before = claims(&copy.path);
    let zone = RefNo::new(24_384, 47);
    let stru = RefNo::new(24_384, 63);
    let sctn = RefNo::new(24_384, 65);
    let anchor = RefNo::new(24_384, 48);

    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    tx.reorder(stru, e3d_io::write::MemberPosition::Before(anchor)).expect("reorder");
    tx.commit(&request("AF-66 reorder")).expect("commit");

    let new_sesno = sesno(&copy.path);
    let after = claims(&copy.path);
    assert_eq!(after.get(&key(stru)), Some(&(0, new_sesno)));
    assert_eq!(after.get(&key(zone)), before.get(&key(zone)));
    assert_eq!(after.get(&key(sctn)), before.get(&key(sctn)));
}

/// Regression: if a newly inserted and `REORDER`ed member has its refno reminted
/// during merge, `reordered` must follow the remint rather than bumping the
/// concurrent element that claimed the original refno.
#[test]
fn reminting_a_reordered_insert_does_not_bump_the_concurrent_occupant() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut t1 = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let mut t2 = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let zone = RefNo::new(24_384, 47);
    let other_equi = RefNo::new(24_384, 24_798);

    let mut tx1 = Transaction::open(&copy.path, &mut t1).expect("open1").with_spatial(SpatialPolicy::Off);
    let mut tx2 = Transaction::open(&copy.path, &mut t2).expect("open2").with_spatial(SpatialPolicy::Off);

    let concurrent = tx1.insert(zone, db1_hash("EQUI"), None, |_, _| Ok(())).expect("insert1");
    let b_box = tx2.insert(other_equi, db1_hash("BOX"), None, |_, _| Ok(())).expect("insert2");
    tx2.reorder(b_box, e3d_io::write::MemberPosition::First).expect("reorder");

    tx1.commit(&request("AF-66 remint concurrent")).expect("commit1");
    let s1 = sesno(&copy.path);
    let report = tx2.commit_reporting(&request("AF-66 remint reorder")).expect("commit2");
    assert_eq!(report.reminted.len(), 1);
    assert_eq!(report.reminted[0].0, concurrent);
    assert_ne!(report.reminted[0].1, concurrent);

    let after = claims(&copy.path);
    assert_eq!(after.get(&key(concurrent)), Some(&(0, s1)), "concurrent primary keeps its session");
    assert_eq!(after.get(&key(other_equi)), Some(&(0, sesno(&copy.path))));
}

/// NF-4 (`docs/evidence/2026-12-08-nf4-cref-claim.md`): updates limited to
/// connection references (`CREF`, `HREF`, `TREF`) leave the element's primary
/// `CLAIM` session untouched.
#[test]
fn updating_cref_href_or_tref_alone_leaves_primary_claim_unchanged() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let zone = RefNo::new(24_384, 47);
    let equi = RefNo::new(24_384, 24_776);

    let mut tx_setup = Transaction::open(&copy.path, &mut templates)
        .expect("open setup")
        .with_spatial(SpatialPolicy::Off);
    let nozz_a = tx_setup
        .insert(equi, db1_hash("NOZZ"), Some("/NF4-OFFLINE-NOZZ-A"), |_, _| Ok(()))
        .expect("insert nozz_a");
    let nozz_b = tx_setup
        .insert(equi, db1_hash("NOZZ"), Some("/NF4-OFFLINE-NOZZ-B"), |_, _| Ok(()))
        .expect("insert nozz_b");
    let pipe = tx_setup
        .insert(zone, db1_hash("PIPE"), None, |_, _| Ok(()))
        .expect("insert pipe");
    let bran = tx_setup
        .insert(pipe, db1_hash("BRAN"), None, |_, _| Ok(()))
        .expect("insert bran");
    tx_setup.commit(&request("NF-4 setup")).expect("commit setup");

    let ses_setup = sesno(&copy.path);
    let before = claims(&copy.path);
    assert_eq!(before.get(&key(equi)), Some(&(0, ses_setup)));
    assert_eq!(before.get(&key(bran)), Some(&(0, ses_setup)));

    let mut tx_cref = Transaction::open(&copy.path, &mut templates)
        .expect("open cref")
        .with_spatial(SpatialPolicy::Off);
    tx_cref
        .set(nozz_a, "CREF", &format!("={}/{}", nozz_b.word0, nozz_b.word1))
        .expect("set CREF");
    tx_cref.commit(&request("NF-4 CREF")).expect("commit cref");
    let after_cref = claims(&copy.path);
    assert_eq!(after_cref.get(&key(equi)), Some(&(0, ses_setup)), "CREF-only change keeps EQUI CLAIM");

    let mut tx_href = Transaction::open(&copy.path, &mut templates)
        .expect("open href")
        .with_spatial(SpatialPolicy::Off);
    tx_href
        .set(bran, "HREF", &format!("={}/{}", nozz_a.word0, nozz_a.word1))
        .expect("set HREF");
    tx_href.commit(&request("NF-4 HREF")).expect("commit href");
    let after_href = claims(&copy.path);
    assert_eq!(after_href.get(&key(bran)), Some(&(0, ses_setup)), "HREF-only change keeps BRAN CLAIM");

    let mut tx_tref = Transaction::open(&copy.path, &mut templates)
        .expect("open tref")
        .with_spatial(SpatialPolicy::Off);
    tx_tref
        .set(bran, "TREF", &format!("={}/{}", nozz_b.word0, nozz_b.word1))
        .expect("set TREF");
    tx_tref.commit(&request("NF-4 TREF")).expect("commit tref");
    let after_tref = claims(&copy.path);
    assert_eq!(after_tref.get(&key(bran)), Some(&(0, ses_setup)), "TREF-only change keeps BRAN CLAIM");
}

/// Control for NF-4: touching a non-connection attribute alongside `CREF`
/// refreshes the primary's `CLAIM` session.
#[test]
fn updating_cref_with_other_attribute_bumps_primary_claim() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let equi = RefNo::new(24_384, 24_776);

    let mut tx_setup = Transaction::open(&copy.path, &mut templates)
        .expect("open setup")
        .with_spatial(SpatialPolicy::Off);
    let nozz_a = tx_setup
        .insert(equi, db1_hash("NOZZ"), Some("/NF4-CTRL-NOZZ-A"), |_, _| Ok(()))
        .expect("insert nozz_a");
    let nozz_b = tx_setup
        .insert(equi, db1_hash("NOZZ"), Some("/NF4-CTRL-NOZZ-B"), |_, _| Ok(()))
        .expect("insert nozz_b");
    tx_setup.commit(&request("NF-4 ctrl setup")).expect("commit setup");

    let ses_setup = sesno(&copy.path);
    let mut tx_both = Transaction::open(&copy.path, &mut templates)
        .expect("open both")
        .with_spatial(SpatialPolicy::Off);
    tx_both
        .set(nozz_a, "CREF", &format!("={}/{}", nozz_b.word0, nozz_b.word1))
        .expect("set CREF");
    tx_both.set(nozz_a, "DESC", "NF4-CTRL").expect("set DESC");
    tx_both.commit(&request("NF-4 ctrl both")).expect("commit both");

    let ses_both = sesno(&copy.path);
    assert_ne!(ses_both, ses_setup);
    assert_eq!(claims(&copy.path).get(&key(equi)), Some(&(0, ses_both)));
}
