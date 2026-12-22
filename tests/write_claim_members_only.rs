//! The claim session E3D 3.1 gives an existing primary, against the element
//! write path on `ams8000_0001` (`docs/evidence/2026-12-03-af2-claim-refresh.md`,
//! scenarios b, c, f, g and i): a primary whose only change is its member list
//! keeps its claim session, while a primary whose own record changed, or the
//! primary above a touched non-primary, has it bumped to the new session.

mod common;

use std::collections::BTreeMap;

use common::write_fixture::{DbCopy, AMS8000};
use common::DESVIR;
use e3d_attlib::db1_hash;
use e3d_io::index::ClaimTable;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::{DbView, SessionDate};
use e3d_io::spatial::SpatialPolicy;
use e3d_io::write::{MemberPosition, SessionClock, SessionRequest, Transaction};
use e3d_io::{ReadOnlyEngine, RefNo};

/// The claim tree as `refno -> (owner, session)`.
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

/// An element of the sample's extent 24384, where every refno here lives.
fn r(word1: u32) -> RefNo {
    RefNo::new(24_384, word1)
}

fn templates() -> TemplateProvider {
    TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir")
}

fn request(comment: &str) -> SessionRequest<'_> {
    let d = SessionDate { year: 2026, month: 12, day: 3, hour: 12, minute: 0, second: 0, millisecond: 0 };
    SessionRequest { user: "e3dio", comment, clock: Some(SessionClock::fixed(d, d)) }
}

fn session_of(claims: &ClaimMap, refno: RefNo) -> Option<u32> {
    claims.get(&key(refno)).map(|(_, session)| *session)
}

/// Every claim in `before` except those of `bumped` keeps its session in `after`.
fn assert_no_other_session_moved(before: &ClaimMap, after: &ClaimMap, bumped: &[RefNo]) {
    for (refno, (_, session)) in before {
        if bumped.iter().any(|b| key(*b) == *refno) {
            continue;
        }
        assert_eq!(after.get(refno).map(|(_, s)| *s), Some(*session), "{refno:?} keeps its claim session");
    }
}

/// NEW EQUI /E3DIO-AF2 under ZONE /1RX03-MSUP (scenario i, and the A1 parity
/// run's difference on 24384/47): the new EQUI is claimed for the session and
/// the ZONE, rewritten only to list it, keeps its claim. Deleting the EQUI in
/// the next session (the member-list shrink of scenario b) withdraws its claim
/// and again leaves the ZONE alone.
#[test]
fn a_new_member_and_its_delete_leave_the_owner_claim_alone() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut templates = templates();
    let zone = ReadOnlyEngine::open(&copy.path)
        .expect("open")
        .find_by_name("/1RX03-MSUP")
        .expect("lookup")
        .expect("the ZONE");
    assert_eq!(zone, r(47));
    let before = claims(&copy.path);
    let s = sesno(&copy.path);
    assert!(before.contains_key(&key(zone)), "the ZONE is a claimed primary");

    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    let equi = tx.insert(zone, db1_hash("EQUI"), Some("/E3DIO-AF2"), |_, _| Ok(())).expect("insert");
    tx.commit(&request("e3d-io claim: new equi")).expect("commit S+1");
    let after1 = claims(&copy.path);
    assert_eq!(after1.get(&key(zone)), before.get(&key(zone)), "the ZONE only gained a member, so its claim stays");
    assert_eq!(session_of(&after1, equi), Some(s + 1), "the new EQUI is claimed for this session");
    assert_eq!(after1.len(), before.len() + 1, "only the EQUI was added");
    assert_no_other_session_moved(&before, &after1, &[]);

    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    tx.delete(equi).expect("delete");
    tx.commit(&request("e3d-io claim: delete equi")).expect("commit S+2");
    let after2 = claims(&copy.path);
    assert_eq!(after2.get(&key(equi)), None, "the deleted EQUI's claim is withdrawn");
    assert_eq!(after2, before, "and the tree, the ZONE included, is as it started");
}

/// REORDER =24384/63 BEFORE =24384/48 in /1RX03-MSUP (scenario g): the ZONE's
/// record changes only in its member order, and its claim stays. E3D also
/// bumps STRU 63 itself, whose record this write path does not rewrite on a
/// reorder, so that claim is not asserted here.
#[test]
fn reordering_members_leaves_the_owner_claim_alone() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut templates = templates();
    let before = claims(&copy.path);
    assert!(before.contains_key(&key(r(47))), "the ZONE is a claimed primary");

    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    tx.reorder(r(63), MemberPosition::Before(r(48))).expect("reorder");
    tx.commit(&request("e3d-io claim: reorder")).expect("commit");
    let after = claims(&copy.path);
    assert_eq!(after.get(&key(r(47))), before.get(&key(r(47))), "the ZONE's members were only reordered, so its claim stays");
    // AF-12: the reordered STRU gets its CACHID raised and is claimed anew; the
    // SCTNs and PNODs beneath it are rewritten for their CACHID only and, as in
    // E3D 3.1, keep their claim.
    assert_eq!(session_of(&after, r(63)), Some(sesno(&copy.path)), "the reordered STRU is bumped");
    assert_no_other_session_moved(&before, &after, &[r(63)]);
}

/// INCLUDE of STRU 24384/48 into ZONE 24384/24775 (scenario f): the STRU, whose
/// owner changed, is bumped to the new session; neither ZONE, whose records
/// change only in their member lists, is. The SCTNs and PNODs beneath it are
/// rewritten with their CACHID raised (AF-12) but keep their claim.
#[test]
fn moving_a_primary_bumps_it_and_neither_owner() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut templates = templates();
    let before = claims(&copy.path);
    let s = sesno(&copy.path);

    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    tx.move_to(r(48), r(24_775), MemberPosition::Last).expect("move");
    tx.commit(&request("e3d-io claim: move")).expect("commit");
    let after = claims(&copy.path);
    assert_eq!(session_of(&after, r(48)), Some(s + 1), "the moved STRU is bumped");
    assert_eq!(after.get(&key(r(47))), before.get(&key(r(47))), "the ZONE it left keeps its claim");
    assert_eq!(after.get(&key(r(24_775))), before.get(&key(r(24_775))), "the ZONE it joined keeps its claim");
    // AF-12: its SCTNs and PNODs are rewritten for their CACHID only and keep
    // their claim, as in E3D 3.1.
    assert_no_other_session_moved(&before, &after, &[r(48)]);
}

/// NEW BOX under EQUI 24384/24776 (scenario c): a BOX is not a primary, so its
/// creation bumps the EQUI above it even though the EQUI's own record changes
/// only in its member list; the EQUI's ZONE keeps its claim.
#[test]
fn a_new_non_primary_bumps_the_primary_it_hangs_under() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut templates = templates();
    let before = claims(&copy.path);
    let s = sesno(&copy.path);
    let equi = r(24_776);
    assert!(before.contains_key(&key(equi)), "the EQUI is a claimed primary");

    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    tx.insert(equi, db1_hash("BOX"), None, |_, _| Ok(())).expect("insert");
    tx.commit(&request("e3d-io claim: new box")).expect("commit");
    let after = claims(&copy.path);
    assert_eq!(session_of(&after, equi), Some(s + 1), "the EQUI is bumped by its new BOX");
    assert_eq!(after.get(&key(r(24_775))), before.get(&key(r(24_775))), "its ZONE keeps its claim");
    assert_eq!(after.len(), before.len(), "a BOX is no claim key");
    assert_no_other_session_moved(&before, &after, &[equi]);
}

#[test]
fn changing_a_deep_child_refreshes_the_containing_primary() {
    let copy = DbCopy::of(AMS8000);
    let mut provider = templates();
    let primary = r(24_776);
    let mut create = Transaction::open(&copy.path, &mut provider).unwrap().with_spatial(SpatialPolicy::Off);
    let mut owner = primary;
    for _ in 0..260 {
        owner = create.insert(owner, db1_hash("BOX"), None, |_, _| Ok(())).unwrap();
    }
    let leaf = create.insert(owner, db1_hash("BOX"), None, |_, _| Ok(())).unwrap();
    create.commit(&request("create deep path")).unwrap();
    let before = claims(&copy.path);
    assert_eq!(session_of(&before, primary), Some(sesno(&copy.path)));
    let mut change = Transaction::open(&copy.path, &mut provider).unwrap().with_spatial(SpatialPolicy::Off);
    change.set(leaf, "XLEN", "412").unwrap();
    let saved = change.commit(&request("update deep child")).unwrap();
    let after = claims(&copy.path);
    assert_eq!(session_of(&after, primary), Some(saved.written.sesno));
    assert_no_other_session_moved(&before, &after, &[primary]);
}
