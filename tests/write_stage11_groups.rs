//! Stage 11 of the write path: the GPWL / GPSET / GPITEM group facade
//! (`src/write/group.rs`), checked the way E3D's secondary hierarchy reads it
//! back — member list, `GPREF`, `SCOSEL` — on a throw-away copy of the sample.
//!
//! What these cases pin, in order of how easy each is to get wrong:
//!
//! 1. A `GPITEM` added through [`Transaction::insert_gpset_member`] lands in the
//!    GPSET's **member list** (not as a `GROU`-style reference entry), and its
//!    `GPREF` reads back as the target — including a target in another database
//!    number, which is the case the real sample shows.
//! 2. The same target twice yields one GPITEM: the second call returns
//!    `Existing` with the first item's refno, and the member list does not grow.
//!    This is the write-side half of `resolved_members_on`'s `seen` dedupe.
//! 3. `SCOSEL` written through [`Transaction::set_gpset_rules`] reads back as a
//!    type-20 int-array hunk with the same words.
//! 4. A parent of the wrong noun is refused with
//!    [`TransactionError::NotAGroupContainer`] rather than filed where the
//!    secondary hierarchy will never see it.
//!
//! The sample has no writable GPWL, so the world a GPWL needs is taken from the
//! database's own `WORL`; the GPWL and GPSET themselves are created here.

mod common;

use common::write_fixture::{DbCopy, APS250218};
use common::{ATTLIB, DESVIR};
use e3d_attlib::db1_hash;
use e3d_io::engine::ScanTier;
use e3d_io::record::element::ParsedElement;
use e3d_io::record::explicit::ExplicitValue;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::{SessionDate, SessionSelector, DbView};
use e3d_io::write::group::{attrs, GpsetMember};
use e3d_io::write::{
    MemberPosition, SessionClock, SessionRequest, Transaction, TransactionError,
};
use e3d_io::{ReadOnlyEngine, RefNo};

const DESIGN_TEMPLATE_TYPE: u32 = 0x000B_0692;

fn clock() -> SessionClock {
    SessionClock::fixed(
        SessionDate { year: 2026, month: 11, day: 8, hour: 10, minute: 0, second: 0, millisecond: 0 },
        SessionDate { year: 2026, month: 11, day: 8, hour: 2, minute: 0, second: 0, millisecond: 0 },
    )
}

fn provider() -> TemplateProvider {
    TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir")
}

fn request() -> SessionRequest<'static> {
    SessionRequest { user: "e3dio", comment: "e3d-io S11 group facade", clock: Some(clock()) }
}

/// The database's `WORL`, and two existing design elements to reference — one in
/// this database, one in another (the cross-database `GPREF` the sample shows).
struct Sample {
    world: RefNo,
    here: RefNo,
    elsewhere: RefNo,
}

fn sample_of(path: &std::path::Path) -> Option<Sample> {
    let mut engine = ReadOnlyEngine::open(path).ok()?;
    let world_hash = db1_hash("WORL");
    let mut world = None;
    let mut here = None;
    let mut elsewhere = None;
    for element in engine.scan_elements(ScanTier::Header).ok()? {
        let element = element.ok()?;
        if world.is_none() && element.noun_hash == world_hash {
            world = Some(element.refno);
        }
        // A design element: something with a name and a noun that is neither a
        // group container nor the world itself.
        let noun = e3d_attlib::db1_dehash(element.noun_hash).unwrap_or_default();
        if noun.is_empty() || noun == "WORL" || noun.starts_with("GP") {
            continue;
        }
        if here.is_none() && element.refno.word0 == world?.word0 {
            here = Some(element.refno);
        } else if elsewhere.is_none() && element.refno.word0 != world?.word0 {
            elsewhere = Some(element.refno);
        }
    }
    Some(Sample { world: world?, here: here?, elsewhere: elsewhere? })
}

/// The explicit attribute `hash` of `refno`, read straight off the record with
/// its hunks resolved — a value stored out of line reads back as the array it
/// points at, not as the five-word directory entry.
fn explicit_of(path: &std::path::Path, refno: RefNo, hash: u32) -> Option<ExplicitValue> {
    let mut engine = ReadOnlyEngine::open(path).ok()?;
    let view = engine.find_element(refno).ok()??;
    let mut parsed = ParsedElement::parse_as(&view.raw_bytes, engine.text_format()).ok()?;
    engine.resolve_hunks(&mut parsed).ok()?;
    parsed
        .explicit_attributes
        .iter()
        .find(|attr| attr.hash == hash)
        .map(|attr| attr.value.clone())
}

/// `GPREF` read the way the read side reads it — from the template's implicit
/// slot when the noun declares one, from the explicit stream otherwise.
///
/// `GPITEM`'s template puts `GPREF` in the implicit region (`wide.word_offset =
/// 11`, two words), so a value written into the explicit stream is never seen:
/// this helper is the reader's door, and the case below pins that the facade
/// goes through it.
fn gpref_of(path: &std::path::Path, item: RefNo) -> Option<RefNo> {
    let gpref = db1_hash(attrs::GPREF);
    let mut provider = provider();
    let template = provider.template_for(db1_hash("GPITEM")).ok()??;
    let slot = template
        .attrs
        .iter()
        .find(|attr| attr.hash == gpref)
        .map(|attr| attr.wide.location.word_offset())
        .filter(|offset| *offset != 0);

    let mut engine = ReadOnlyEngine::open(path).ok()?;
    let view = engine.find_element(item).ok()??;
    let mut parsed = ParsedElement::parse_as(&view.raw_bytes, engine.text_format()).ok()?;
    engine.resolve_hunks(&mut parsed).ok()?;

    if let Some(offset) = slot {
        return e3d_io::record::attrs::read_refno(&parsed.implicit_data, offset);
    }
    parsed
        .explicit_attributes
        .iter()
        .find(|attr| attr.hash == gpref)
        .and_then(|attr| match &attr.value {
            ExplicitValue::RefNo(target) => Some(*target),
            _ => None,
        })
}

fn members_of(path: &std::path::Path, refno: RefNo) -> Vec<RefNo> {
    let mut engine = ReadOnlyEngine::open(path).expect("open");
    let view = engine.find_element(refno).expect("read").expect("exists");
    ParsedElement::parse_as(&view.raw_bytes, engine.text_format())
        .expect("parse")
        .members
}

/// A GPWL and a GPSET written into the copy, then a member added — the whole
/// chain, read back through the member lists and `GPREF`.
#[test]
fn a_group_written_through_the_facade_reads_back_through_the_member_lists() {
    if common::missing(&[APS250218, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(APS250218);
    let Some(sample) = sample_of(&copy.path) else {
        eprintln!("APS250218 has no WORL or no design element to reference; skipping");
        return;
    };
    let mut provider = provider();

    let (gpwl, gpset, member) = {
        let mut tx = Transaction::open(&copy.path, &mut provider)
            .expect("open tx")
            .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
        let gpwl = tx.insert_gpwl(sample.world, "/E3DIO-TEST-GPWL").expect("gpwl");
        let gpset = tx.insert_gpset(gpwl, "/E3DIO-TEST-GPWL/SET-1").expect("gpset");
        let member = tx
            .insert_gpset_member(gpset, sample.here, MemberPosition::Last)
            .expect("member");
        tx.commit(&request()).expect("commit");
        (gpwl, gpset, member)
    };

    // The GPWL is a member of the world, the GPSET of the GPWL — the chain E3D
    // walks to reach a secondary hierarchy at all.
    assert!(
        members_of(&copy.path, sample.world).contains(&gpwl),
        "the world lists the new GPWL"
    );
    assert!(
        members_of(&copy.path, gpwl).contains(&gpset),
        "the GPWL lists the new GPSET"
    );

    // The GPITEM is a member of the GPSET, and its GPREF is the target.
    let members = members_of(&copy.path, gpset);
    assert_eq!(members.len(), 1, "the GPSET holds exactly the one GPITEM");
    let item = members[0];
    assert_eq!(member.item(), item, "the facade reports the GPITEM it created");
    assert_eq!(
        gpref_of(&copy.path, item),
        Some(sample.here),
        "GPREF reads back as the target through the reader's own door"
    );

    // And the session really is a new one: three inserts (GPWL, GPSET, GPITEM)
    // and one modify — the WORL. The GPWL's own member list is filled in at
    // staging from the queued member op, so the GPWL is an insert, not a second
    // modify.
    let mut view = DbView::open(&copy.path).expect("open view");
    let latest = view.session().sesno;
    let diff = view
        .diff_sessions(SessionSelector::Exact(latest - 1), SessionSelector::Exact(latest))
        .expect("diff");
    assert_eq!(
        (diff.tally().inserted, diff.tally().modified),
        (3, 1),
        "three inserts (GPWL, GPSET, GPITEM) and one owner update (WORL)"
    );
}

/// The same target twice is one GPITEM — the write-side half of the read side's
/// `seen` dedupe.
#[test]
fn adding_the_same_target_twice_keeps_one_gpitem() {
    if common::missing(&[APS250218, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(APS250218);
    let Some(sample) = sample_of(&copy.path) else {
        eprintln!("APS250218 has no WORL or no design element to reference; skipping");
        return;
    };
    let mut provider = provider();

    let (first, second, members) = {
        let mut tx = Transaction::open(&copy.path, &mut provider)
            .expect("open tx")
            .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
        let gpwl = tx.insert_gpwl(sample.world, "/E3DIO-DEDUPE").expect("gpwl");
        let gpset = tx.insert_gpset(gpwl, "/E3DIO-DEDUPE/SET").expect("gpset");
        let first = tx
            .insert_gpset_member(gpset, sample.here, MemberPosition::Last)
            .expect("first");
        let second = tx
            .insert_gpset_member(gpset, sample.here, MemberPosition::Last)
            .expect("second");
        tx.commit(&request()).expect("commit");
        (first, second, members_of(&copy.path, gpset))
    };

    assert!(matches!(first, GpsetMember::Inserted(_)), "the first call inserts");
    assert!(matches!(second, GpsetMember::Existing(_)), "the second finds it");
    assert_eq!(first.item(), second.item(), "both name the same GPITEM");
    assert_eq!(members.len(), 1, "the GPSET still holds one member");
}

/// A target in another database number goes into `GPREF` as itself — the write
/// side does not care which database the target lives in, and must not.
#[test]
fn a_cross_database_target_is_stored_as_its_own_refno() {
    if common::missing(&[APS250218, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(APS250218);
    let Some(sample) = sample_of(&copy.path) else {
        eprintln!("APS250218 has no WORL or no design element to reference; skipping");
        return;
    };
    assert_ne!(
        sample.here.word0, sample.elsewhere.word0,
        "the sample has an element in another database number"
    );
    let mut provider = provider();

    let item = {
        let mut tx = Transaction::open(&copy.path, &mut provider)
            .expect("open tx")
            .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
        let gpwl = tx.insert_gpwl(sample.world, "/E3DIO-CROSS").expect("gpwl");
        let gpset = tx.insert_gpset(gpwl, "/E3DIO-CROSS/SET").expect("gpset");
        let member = tx
            .insert_gpset_member(gpset, sample.elsewhere, MemberPosition::Last)
            .expect("member");
        tx.commit(&request()).expect("commit");
        member.item()
    };

    assert_eq!(
        gpref_of(&copy.path, item),
        Some(sample.elsewhere),
        "the cross-database refno is stored whole, database number included"
    );
}

/// `SCOSEL` written as an int array reads back as the same words.
#[test]
fn scosel_reads_back_as_the_words_it_was_written_with() {
    if common::missing(&[APS250218, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(APS250218);
    let Some(sample) = sample_of(&copy.path) else {
        eprintln!("APS250218 has no WORL or no design element to reference; skipping");
        return;
    };
    let mut provider = provider();
    // A shape the read side's decoder recognises: header, class segment, rule
    // group, filter segment with one `before` over a text literal.
    let words: Vec<i32> = vec![
        9, 100_016, 1, 100_009, 0, 100_007, 0x1234, 100_015, 3, 1, 1307, 118, 0,
    ];

    let gpset = {
        let mut tx = Transaction::open(&copy.path, &mut provider)
            .expect("open tx")
            .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
        let gpwl = tx.insert_gpwl(sample.world, "/E3DIO-RULES").expect("gpwl");
        let gpset = tx.insert_gpset(gpwl, "/E3DIO-RULES/SET").expect("gpset");
        tx.set_gpset_rules(gpset, &words).expect("rules");
        tx.commit(&request()).expect("commit");
        gpset
    };

    match explicit_of(&copy.path, gpset, db1_hash(attrs::SCOSEL)) {
        Some(ExplicitValue::IntArray(read)) => assert_eq!(read, words, "SCOSEL round-trips"),
        other => panic!("SCOSEL reads back as {other:?}"),
    }
}

/// A GPSET filed under something that is not a GPWL is refused, not written.
#[test]
fn a_set_under_a_non_gpwl_parent_is_refused() {
    if common::missing(&[APS250218, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(APS250218);
    let Some(sample) = sample_of(&copy.path) else {
        eprintln!("APS250218 has no WORL or no design element to reference; skipping");
        return;
    };
    let mut provider = provider();

    let mut tx = Transaction::open(&copy.path, &mut provider)
        .expect("open tx")
        .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
    // The world is not a GPWL, so a GPSET under it would be invisible to the
    // secondary hierarchy.
    let error = tx
        .insert_gpset(sample.world, "/E3DIO-WRONG-PARENT")
        .expect_err("a GPSET under WORL must be refused");
    assert!(
        matches!(error, TransactionError::NotAGroupContainer { .. }),
        "refused as a group container problem, got {error:?}"
    );
    // A GPWL under something that is not WORL is refused the same way.
    let error = tx
        .insert_gpwl(sample.here, "/E3DIO-WRONG-WORLD")
        .expect_err("a GPWL under a design element must be refused");
    assert!(matches!(error, TransactionError::NotAGroupContainer { .. }));
    drop(tx);
}

/// Adding the same target across two separate transactions must still dedupe:
/// the second transaction reads the committed `GPITEM`'s implicit `GPREF` slot
/// from base storage (big-endian) and returns `Existing` without growing the
/// member list. Regression test for P0-1 (`from_le_bytes` byte-swap bug).
#[test]
fn adding_the_same_target_across_two_transactions_keeps_one_gpitem() {
    if common::missing(&[APS250218, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(APS250218);
    let Some(sample) = sample_of(&copy.path) else {
        eprintln!("APS250218 has no WORL or no design element to reference; skipping");
        return;
    };
    let mut provider = provider();

    // Transaction 1: create GPWL / GPSET and add `sample.here`.
    let (gpset, first) = {
        let mut tx = Transaction::open(&copy.path, &mut provider)
            .expect("open tx1")
            .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
        let gpwl = tx.insert_gpwl(sample.world, "/E3DIO-DEDUPE-XTX").expect("gpwl");
        let gpset = tx.insert_gpset(gpwl, "/E3DIO-DEDUPE-XTX/SET").expect("gpset");
        let first = tx
            .insert_gpset_member(gpset, sample.here, MemberPosition::Last)
            .expect("first");
        tx.commit(&request()).expect("commit tx1");
        (gpset, first)
    };
    assert!(matches!(first, GpsetMember::Inserted(_)), "tx1 inserts the GPITEM");
    assert_eq!(members_of(&copy.path, gpset), vec![first.item()]);

    // Transaction 2: add the exact same `sample.here` into the committed GPSET.
    let second = {
        let mut tx = Transaction::open(&copy.path, &mut provider)
            .expect("open tx2")
            .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
        let second = tx
            .insert_gpset_member(gpset, sample.here, MemberPosition::Last)
            .expect("second across tx");
        tx.commit(&request()).expect("commit tx2");
        second
    };

    assert_eq!(
        second,
        GpsetMember::Existing(first.item()),
        "cross-transaction dedupe must find the committed GPITEM"
    );
    assert_eq!(
        members_of(&copy.path, gpset),
        vec![first.item()],
        "the GPSET member count must not grow across transactions"
    );
}

/// Passing a non-existent anchor to `After` / `Before` must fail immediately
/// with `AnchorNotAMember` and leave zero orphan `GPITEM` in the transaction or
/// committed database.
#[test]
fn insert_gpset_member_with_missing_anchor_leaves_no_orphan_gpitem() {
    if common::missing(&[APS250218, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(APS250218);
    let Some(sample) = sample_of(&copy.path) else {
        eprintln!("APS250218 has no WORL or no design element to reference; skipping");
        return;
    };
    let mut provider = provider();
    let bogus_after = RefNo::new(sample.world.word0, 999_991);
    let bogus_before = RefNo::new(sample.world.word0, 999_992);

    let (gpset, valid_item) = {
        let mut tx = Transaction::open(&copy.path, &mut provider)
            .expect("open tx")
            .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
        let gpwl = tx.insert_gpwl(sample.world, "/E3DIO-ANCHOR").expect("gpwl");
        let gpset = tx.insert_gpset(gpwl, "/E3DIO-ANCHOR/SET").expect("gpset");
        let valid = tx
            .insert_gpset_member(gpset, sample.here, MemberPosition::Last)
            .expect("valid member");

        let err_after = tx
            .insert_gpset_member(gpset, sample.elsewhere, MemberPosition::After(bogus_after))
            .expect_err("After(missing) must be refused");
        assert!(
            matches!(
                err_after,
                TransactionError::AnchorNotAMember { owner, anchor }
                    if owner == gpset && anchor == bogus_after
            ),
            "After(missing) must return AnchorNotAMember, got {err_after:?}"
        );

        let err_before = tx
            .insert_gpset_member(gpset, sample.elsewhere, MemberPosition::Before(bogus_before))
            .expect_err("Before(missing) must be refused");
        assert!(
            matches!(
                err_before,
                TransactionError::AnchorNotAMember { owner, anchor }
                    if owner == gpset && anchor == bogus_before
            ),
            "Before(missing) must return AnchorNotAMember, got {err_before:?}"
        );

        let zero_anchor = RefNo::new(0, 0);
        let err_invalid = tx
            .insert_gpset_member(gpset, sample.elsewhere, MemberPosition::After(zero_anchor))
            .expect_err("After(0/0) must be refused");
        assert!(
            matches!(
                err_invalid,
                TransactionError::AnchorNotAMember { owner, anchor }
                    if owner == gpset && anchor == zero_anchor
            ),
            "After(0/0) must return AnchorNotAMember, got {err_invalid:?}"
        );

        tx.commit(&request()).expect("commit tx with valid writes only");
        (gpset, valid.item())
    };

    // Only the single valid GPITEM is in the GPSET's member list.
    assert_eq!(
        members_of(&copy.path, gpset),
        vec![valid_item],
        "no orphan GPITEM in GPSET member list"
    );

    // And the session diff must record exactly 3 inserts (GPWL, GPSET, valid GPITEM),
    // proving no unlinked orphan GPITEM leaked into the transaction's write set.
    let mut view = DbView::open(&copy.path).expect("open view");
    let latest = view.session().sesno;
    let diff = view
        .diff_sessions(SessionSelector::Exact(latest - 1), SessionSelector::Exact(latest))
        .expect("diff");
    assert_eq!(
        (diff.tally().inserted, diff.tally().modified),
        (3, 1),
        "only GPWL, GPSET, and the single valid GPITEM were inserted (no orphan GPITEM)"
    );
}

/// `putAtt` writes `GPRFTY` only for an implied tube (`TUBI`): a non-zero noun
/// hash is an explicit integer on the new GPITEM; zero, and the old
/// [`Transaction::insert_gpset_member`], leave no non-zero `GPRFTY`.
///
/// The copy is throw-away. Nothing here opens the sample path for writing.
#[test]
fn gprfty_is_stored_only_when_the_caller_passes_a_nonzero_noun_hash() {
    if common::missing(&[APS250218, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(APS250218);
    let Some(sample) = sample_of(&copy.path) else {
        eprintln!("APS250218 has no WORL or no design element to reference; skipping");
        return;
    };
    let tubi = db1_hash("TUBI");
    assert_ne!(
        tubi, 0,
        "TUBI's noun hash is the non-zero GPRFTY putAtt writes"
    );
    let mut provider = provider();

    let (marked, zeroed, plain) = {
        let mut tx = Transaction::open(&copy.path, &mut provider)
            .expect("open tx")
            .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
        let gpwl = tx.insert_gpwl(sample.world, "/E3DIO-GPRFTY").expect("gpwl");
        let gpset = tx.insert_gpset(gpwl, "/E3DIO-GPRFTY/SET").expect("gpset");
        let marked = tx
            .insert_gpset_member_with_gprfty(gpset, sample.here, MemberPosition::Last, tubi)
            .expect("marked")
            .item();
        let zeroed = tx
            .insert_gpset_member_with_gprfty(gpset, sample.elsewhere, MemberPosition::Last, 0)
            .expect("zero")
            .item();
        let plain_set = tx
            .insert_gpset(gpwl, "/E3DIO-GPRFTY/PLAIN")
            .expect("plain set");
        let plain = tx
            .insert_gpset_member(plain_set, sample.here, MemberPosition::Last)
            .expect("plain")
            .item();
        tx.commit(&request()).expect("commit");
        (marked, zeroed, plain)
    };

    assert_eq!(
        gpref_of(&copy.path, marked),
        Some(sample.here),
        "GPREF is still the target when GPRFTY is set"
    );
    assert_eq!(
        explicit_of(&copy.path, marked, db1_hash(attrs::GPRFTY)),
        Some(ExplicitValue::Integer(tubi as i32)),
        "a non-zero GPRFTY reads back as that integer"
    );
    assert_eq!(
        nonzero_gprfty(&copy.path, zeroed),
        None,
        "gprfty 0 does not write a non-zero GPRFTY"
    );
    assert_eq!(
        nonzero_gprfty(&copy.path, plain),
        None,
        "insert_gpset_member leaves GPRFTY unset / zero"
    );
}

/// Explicit `GPRFTY` when it is a non-zero integer; anything else (absent or 0)
/// is the ordinary-member case.
fn nonzero_gprfty(path: &std::path::Path, item: RefNo) -> Option<i32> {
    match explicit_of(path, item, db1_hash(attrs::GPRFTY)) {
        Some(ExplicitValue::Integer(value)) if value != 0 => Some(value),
        _ => None,
    }
}
