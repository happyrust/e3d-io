//! AF-60 / AF-61 (TASK-11, `docs/evidence/2026-12-07-b3-new-extent.md`): where real
//! E3D 3.1 numbers a new element, as offline checks of e3d-io's `Transaction`.
//!
//! E3D takes a session's refnos from the bucket it claims at its first NEW
//! (`2GNE` @ `0x5af7480`): the first page-1 entry nobody claims, or, when there
//! is none, a new one — bucket number `NXTBKT` (page 0 word 12), extent word
//! `dbno & 0x1FFF | ((NXTBKT | dbno & 0x3E000) << 13)`, first `word1` 1, page 0
//! word 12 (`NXTBKT`) one up, an entry appended to page 1. (`2GNE` also raises
//! word 96, `HCCNT`, but the SAVEWORK commit point zeroes it again, as e3d-io's
//! commit does; the 1 left on E3D's files comes from its exit.)
//! The owner's extent plays no part. Live: on an empty DBNO 1112 database a
//! SITE under the WORLD is `17496/1`; on DBNO 7998 S1, Z1 (under S1), S2 and,
//! a session later, S3 are `24382/1` to `/4`; on `ams8000_0001` an ATTA under
//! BRAN `32576/2` is `24384/26731`.
//!
//! These tests state that rule and fail on e3d-io as it stands (it keeps an
//! empty page 1's database in the primary extent and follows the owner's
//! extent otherwise); they are ignored until the allocator follows it.

mod common;

use common::DESVIR;
use e3d_attlib::db1_hash;
use e3d_io::page::PageSize;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::SessionDate;
use e3d_io::write::{create_database, CreateRequest, SessionClock, SessionRequest, Transaction};
use e3d_io::RefNo;

const AMS8000: &str = common::ams000!("ams8000_0001");

fn date(year: u32, month: u32, day: u32, hour: u32, minute: u32, second: u32, millisecond: u32) -> SessionDate {
    SessionDate { year, month, day, hour, minute, second, millisecond }
}

/// The empty DESI the B3 gate stood in for `*ACCOM/DESI`.
fn dbno1112() -> CreateRequest<'static> {
    CreateRequest {
        db_type: "DESI",
        dbno: 1112,
        page_size: PageSize::from_header_words(512).unwrap(),
        format: 1,
        sub_type: 1,
        user: "dpc",
        creation_info: "dpc at 23:30:17 on Sun, 6  Dec 2026 using WINDOWS-NT 0.0 with e3d-io",
        created: SessionClock::fixed(date(2026, 12, 6, 23, 30, 17, 0), date(2026, 12, 6, 15, 30, 17, 554)),
        initial_elements: SessionClock::fixed(date(2026, 12, 6, 23, 30, 17, 0), date(2026, 12, 6, 15, 30, 17, 557)),
    }
}

fn words(path: &std::path::Path, page: usize, count: usize) -> Vec<u32> {
    let bytes = std::fs::read(path).unwrap();
    (0..count).map(|i| u32::from_be_bytes(bytes[page * 2048 + i * 4..page * 2048 + i * 4 + 4].try_into().unwrap())).collect()
}

fn commit(tx: Transaction<'_>, comment: &str) {
    tx.commit(&SessionRequest { user: "e3dio", comment, clock: None }).unwrap();
}

/// AF-60: an empty page 1 gets a new bucket, extent 2, at the first insert;
/// the next session claims that bucket again rather than opening extent 3.
#[test]
#[ignore = "AF-60: Transaction keeps an empty page 1's database in the primary extent (B4)"]
fn the_first_insert_in_an_empty_database_opens_extent_2() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ams1112_0001");
    let created = create_database(&path, &dbno1112()).unwrap();
    assert_eq!(created.world, RefNo::new(9304, 0));
    let page0 = words(&path, 0, 128);
    assert_eq!((page0[12], page0[14], page0[15], page0[96]), (2, 9304, 2, 0));
    assert_eq!(words(&path, 1, 3), [1, 0xFFFF_FFFF, 2]);

    let mut provider = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();
    let (s1, z1, s2) = {
        let mut tx = Transaction::open(&path, &mut provider).unwrap();
        let s1 = tx.insert(created.world, db1_hash("SITE"), Some("/E3DIO-X-S1"), |_, _| Ok(())).unwrap();
        let z1 = tx.insert(s1, db1_hash("ZONE"), Some("/E3DIO-X-Z1"), |_, _| Ok(())).unwrap();
        let s2 = tx.insert(created.world, db1_hash("SITE"), Some("/E3DIO-X-S2"), |_, _| Ok(())).unwrap();
        commit(tx, "AF-60 first session");
        (s1, z1, s2)
    };
    assert_eq!([s1, z1, s2], [RefNo::new(17496, 1), RefNo::new(17496, 2), RefNo::new(17496, 3)]);
    let page0 = words(&path, 0, 128);
    assert_eq!(page0[12], 3, "NXTBKT: bucket 2 is taken");
    assert_eq!(page0[96], 0, "HCCNT: zeroed at the commit point, as after E3D's SAVEWORK");
    assert_eq!((page0[14], page0[15]), (9304, 2), "the primary extent and its counter stay as they were");
    // Counter = next word1 after the session (SAVEWORK raises it in place); claim word 0 at rest.
    assert_eq!(words(&path, 1, 6), [1, 0xFFFF_FFFF, 5, 17496, 4, 0]);

    let s3 = {
        let mut tx = Transaction::open(&path, &mut provider).unwrap();
        let s3 = tx.insert(created.world, db1_hash("SITE"), Some("/E3DIO-X-S3"), |_, _| Ok(())).unwrap();
        commit(tx, "AF-60 second session");
        s3
    };
    assert_eq!(s3, RefNo::new(17496, 4), "the unclaimed bucket 2 is taken again");
    let page0 = words(&path, 0, 128);
    assert_eq!((page0[12], page0[96]), (3, 0), "no second bucket");
    assert_eq!(words(&path, 1, 6), [1, 0xFFFF_FFFF, 5, 17496, 5, 0]);
}

/// AF-61: the session's bucket, not the owner's extent, numbers the element.
#[test]
#[ignore = "AF-61: Transaction numbers a new element in its owner's extent (B4)"]
fn an_element_under_an_owner_in_extent_3_is_numbered_in_the_claimed_bucket() {
    if common::missing(&[AMS8000]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ams8000_0001");
    std::fs::copy(AMS8000, &path).unwrap();
    assert_eq!(words(&path, 1, 9), [1, 0xFFFF_FFFF, 8, 24_384, 26_731, 0, 32_576, 99, 0]);
    let mut provider = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();
    let mut tx = Transaction::open(&path, &mut provider).unwrap();
    let bran = RefNo::new(32_576, 2);
    let atta = tx.insert(bran, db1_hash("ATTA"), None, |_, _| Ok(())).unwrap();
    assert_eq!(atta, RefNo::new(24_384, 26_731), "E3D 3.1 NEW ATTA under 32576/2");
}
