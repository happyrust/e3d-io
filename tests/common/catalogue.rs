//! The catalogue databases the branch read side reads, and the pinned
//! Branch_Members the branch tests point synthetic trees at
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 4.4).
//!
//! Two things make this file load-bearing rather than convenience:
//!
//! * **Nothing is discovered by scanning a project.** The databases are named
//!   here, in the order the Evidence_Doc's reproduction section names them, and
//!   [`source`] mounts exactly those. A machine without them reports a skip
//!   through [`common::missing`], not a silently empty catalogue.
//! * **The design side is pinned.** `ams8000_0001` at session 650 is the copy
//!   the branch counts were measured on, so a test that takes a member's spec
//!   reference from it gets the same reference on every machine that has the
//!   snapshot.
//!
//! Every read here is read-only: the catalogue files are mounted through
//! `ReadOnlyEngine`, and the design database is opened through `ReadState`.

#![allow(dead_code)]

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use e3d_attlib::{db1_hash, AttlibData};
use e3d_io::engine::ScanTier;
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::record::template::TemplateProvider;
use e3d_io::refno::RefNo;
use e3d_io::schema::{bundled_schema_root, SchemaPack};
use e3d_io::spatial::branch::catalogue::CatalogueSource;
use e3d_io::spatial::state::ReadState;
use e3d_io::spatial::SpatialState;
use e3d_io::ReadOnlyEngine;

use super::write_fixture::SNAPSHOT_DIR;
use super::{missing, ATTLIB, DESVIR};

/// The installed catalogue project directory.
pub const AMS_DIR: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000";

/// The catalogue databases the branch read side is checked against: the
/// Evidence_Doc's reproduction section names `ams5052_0001` and `ams7351_0001`
/// and the two beside them that the sample's specs also reach into.
pub const CATALOGUE_DBS: &[&str] = &[
    "ams5052_0001",
    "ams5053_0001",
    "ams5054_0001",
    "ams7351_0001",
];

/// The session the pinned `ams8000_0001` is read at: the one the branch counts
/// of `docs/evidence/2026-11-04-spamap-branch-member.md` were measured on.
pub const PINNED_SESSION: u32 = 650;

/// The noun template type a `DESI` database uses.
pub const DESIGN_TEMPLATE_TYPE: u32 = 0x000B_0692;

/// The pinned design database, else the installed sample.
pub fn design_path() -> PathBuf {
    let pinned = Path::new(SNAPSHOT_DIR).join("ams8000_0001");
    if pinned.is_file() {
        pinned
    } else {
        PathBuf::from(super::corpus::AMS8000)
    }
}

/// The mounted catalogue files, or `None` after reporting the skip.
pub fn catalogue_paths() -> Option<Vec<PathBuf>> {
    let paths: Vec<PathBuf> = CATALOGUE_DBS
        .iter()
        .map(|name| Path::new(AMS_DIR).join(name))
        .collect();
    let absent: Vec<String> = paths
        .iter()
        .filter(|path| !path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    if absent.is_empty() {
        Some(paths)
    } else {
        eprintln!(
            "skipped: catalogue fixtures not installed: {}",
            absent.join(", ")
        );
        None
    }
}

/// A catalogue source with the named databases mounted, or `None` after
/// reporting the skip.
pub fn source() -> Option<CatalogueSource> {
    let paths = catalogue_paths()?;
    if missing(&[ATTLIB, DESVIR]) {
        return None;
    }
    let schema = SchemaPack::open_version(bundled_schema_root(), "e3d31")
        .expect("the shipped schema pack opens");
    let mut source = CatalogueSource::new(&schema).expect("the source opens");
    for path in paths {
        source.mount(&path).expect("the named catalogue mounts");
    }
    Some(source)
}

/// The pinned design database as a state, or `None` after reporting the skip.
pub fn pinned_state() -> Option<ReadState> {
    let path = design_path();
    if missing(&[&path.to_string_lossy(), ATTLIB, DESVIR]) {
        return None;
    }
    let attlib = AttlibData::parse_file(ATTLIB).expect("the shipped attlib parses");
    let templates =
        TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens");
    Some(ReadState::open(&path, PINNED_SESSION, attlib, templates).expect("the pinned db opens"))
}

/// A template provider for the design side of a synthetic tree.
pub fn templates() -> RefCell<TemplateProvider> {
    RefCell::new(TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens"))
}

/// One Branch_Member of the pinned database, reduced to what a synthetic tree
/// needs: whose member it is, which catalogue component its `SPRE` reaches,
/// and which point numbers that component's point set holds.
#[derive(Debug, Clone, PartialEq)]
pub struct PinnedMember {
    /// The member's own refno.
    pub member: RefNo,
    /// The Branch_Owner it sits under.
    pub owner: RefNo,
    /// The member's `SPRE` value, which a synthetic tree copies verbatim.
    pub spec: RefNo,
    /// The member's `ARRI` and `LEAV` point numbers, when it carries them.
    pub arri: Option<i32>,
    pub leav: Option<i32>,
    /// Every `NUMB` of the component's point set, in set order.
    pub numbers: Vec<i32>,
    /// The point nouns those numbers belong to, in set order.
    pub nouns: Vec<String>,
}

impl PinnedMember {
    /// A number the point set really holds, for a test that wants one that
    /// resolves rather than one it has to invent.
    pub fn any_number(&self) -> Option<i32> {
        self.numbers.first().copied()
    }
}

/// The first Branch_Member of the pinned database whose `SPRE` resolves in the
/// mounted catalogues, or `None` when the fixture set is absent.
///
/// `want` filters on the member's own noun and its spec's database, so a test
/// can ask for "a member whose spec is in a database nobody mounted" as easily
/// as for one that resolves.
pub fn pinned_member(
    state: &ReadState,
    source: &CatalogueSource,
    want: impl Fn(RefNo, u32, RefNo) -> bool,
) -> Option<PinnedMember> {
    let bran = db1_hash("BRAN");
    let path = design_path();
    let mut engine = ReadOnlyEngine::open(&path).expect("the pinned database opens");
    let owners: Vec<RefNo> = engine
        .scan_elements(ScanTier::Header)
        .expect("walk the session's index")
        .filter_map(Result::ok)
        .filter(|element| element.noun_hash == bran)
        .map(|element| element.refno)
        .collect();
    for owner in owners {
        for member in state.members(owner).unwrap_or_default() {
            let Some(noun) = state.noun(member) else {
                continue;
            };
            let Some(spec) = reference(state, member, "SPRE") else {
                continue;
            };
            if !want(member, noun, spec) {
                continue;
            }
            let (numbers, nouns) = point_set(source, spec);
            return Some(PinnedMember {
                member,
                owner,
                spec,
                arri: point_number(state, member, "ARRI"),
                leav: point_number(state, member, "LEAV"),
                numbers,
                nouns,
            });
        }
    }
    None
}

/// Every `NUMB` a spec's point set holds, and each point's noun.
pub fn point_set(source: &CatalogueSource, spec: RefNo) -> (Vec<i32>, Vec<String>) {
    let Some(component) = component(source, spec) else {
        return (Vec::new(), Vec::new());
    };
    let Some(set_ref) = component.get_ref("PTRE").ok().flatten() else {
        return (Vec::new(), Vec::new());
    };
    let Ok(set) = source.element(component.refno(), "PTRE", set_ref) else {
        return (Vec::new(), Vec::new());
    };
    let mut numbers = Vec::new();
    let mut nouns = Vec::new();
    for point in set
        .members()
        .map(|items| items.collect::<Vec<_>>())
        .unwrap_or_default()
    {
        nouns.push(point.element_type().unwrap_or_default());
        if let Some(number) = match point.attribute("NUMB").ok().flatten() {
            Some(DescriptorValue::Int(number)) => Some(number),
            Some(DescriptorValue::Word { raw, .. }) => Some(raw as i32),
            _ => None,
        } {
            numbers.push(number);
        }
    }
    (numbers, nouns)
}

/// The catalogue component a spec reference reaches: `SPRE → [CATR]* → SCOM`.
///
/// The hop list is `catdblib/GATGOC`'s, the same one the reader walks, so a
/// fixture that disagrees with the reader fails here rather than later.
pub fn component(source: &CatalogueSource, spec: RefNo) -> Option<e3d_io::db_element::DbElement> {
    let mut cursor = source.element(RefNo::new(0, 0), "SPRE", spec).ok()?;
    for _ in 0..8 {
        let noun = cursor.element_type().ok()?;
        let via: &'static str = match noun.as_str() {
            "SPCO" | "GPART" | "PRTELE" => "CATR",
            "TABITEM" => "PRTREF",
            _ => return Some(cursor),
        };
        let target = cursor.get_ref(via).ok().flatten()?;
        cursor = source.element(cursor.refno(), via, target).ok()?;
    }
    None
}

/// A reference the element holds under `attr`.
pub fn reference(state: &ReadState, element: RefNo, attr: &str) -> Option<RefNo> {
    match state.attr(element, db1_hash(attr)).ok().flatten()? {
        DescriptorValue::RefNo(target) if target.is_valid() => Some(target),
        _ => None,
    }
}

/// The point number the element keeps under `attr`, as the word group the
/// catalogue stores it in.
pub fn point_number(state: &ReadState, element: RefNo, attr: &str) -> Option<i32> {
    match state.attr(element, db1_hash(attr)).ok().flatten()? {
        DescriptorValue::Int(number) => Some(number),
        DescriptorValue::Word { raw, .. } => Some(raw as i32),
        _ => None,
    }
}
