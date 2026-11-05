//! Branch trees: the read side the SPAMAP writer is checked against
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, requirement 2).
//!
//! Nothing here is in `src/write/`: the corpus checks that gate the first
//! branch write run this code before any write-side commit exists, and the
//! write side then runs the same arithmetic over its batch end state.
//!
//! [`catalogue::CatalogueSource`] is the only door to a catalogue database.
//! The design database itself is never mounted there: its state has to come
//! from [`super::SpatialState`], or the write side would read the previous
//! session instead of the batch's end state.

pub mod catalogue;
#[doc(hidden)]
pub mod design_host;
pub mod geometry;

use std::fmt;

use crate::core_rules::RuleId;
use crate::refno::RefNo;
use crate::spatial::UndecodableAttr;

/// A catalogue reference that does not resolve: which element asked, which
/// attribute, which value, and where the chain stopped
/// (requirement 2.5, requirement 6.8).
///
/// The four fields are exactly what a refusal has to name, so a caller never
/// has to reconstruct them from a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueUnreachable {
    /// The element the reference was read from.
    pub element: RefNo,
    /// The reference attribute (`SPRE`, `LSTU`, `LSRO`, `HSTU`, `HSRO`, …).
    pub attr: &'static str,
    /// The value stored in that attribute.
    pub value: RefNo,
    /// Which of the three ways it failed.
    pub cause: CatalogueBreak,
}

/// Where a catalogue chain stopped.
///
/// Three cases, because they need three different answers from the caller: a
/// database nobody mounted, an element that is not in the database it names,
/// and a link that broke part way along a chain.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogueBreak {
    /// The value's database number is not one of the mounted databases.
    NotMounted { dbno: u32 },
    /// The database is mounted and indexes no such element.
    NoSuchElement { refno: RefNo },
    /// The chain broke at an element that is not in its database.
    BrokenLink { at: RefNo, attr: &'static str },
}

impl fmt::Display for CatalogueBreak {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotMounted { dbno } => write!(f, "database {dbno} is not mounted"),
            Self::NoSuchElement { refno } => write!(f, "{refno} is not in its database"),
            Self::BrokenLink { at, attr } => {
                write!(f, "the chain breaks at {at} on {attr}")
            }
        }
    }
}

impl fmt::Display for CatalogueUnreachable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} = {} is unreachable: {}",
            self.element, self.attr, self.value, self.cause
        )
    }
}

impl std::error::Error for CatalogueUnreachable {}

/// One P point of a catalogue point set, in the world frame, in millimetres.
///
/// `catalogue` is the point element the numbers came from (`PTCA`, `PTAX`, …),
/// not the component: a report that says which point disagreed with E3D has to
/// name the element whose formula was read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PPoint {
    /// The point's `NUMB` inside its `PTSET`.
    pub number: i32,
    /// The catalogue element that defines the point.
    pub catalogue: RefNo,
    pub position_mm: [f64; 3],
    /// A unit vector: `|length − 1| ≤ 1e-6`.
    pub direction: [f64; 3],
    pub bore_mm: f64,
}

/// The two ends of a Branch_Member.
///
/// Which two points they are is `spamap.branch.member_box`'s to say, so this
/// type only carries the answer, not the choice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemberEnds {
    pub member: RefNo,
    pub ends: [PPoint; 2],
}

/// Which entry of a Branch_Element a box belongs to: k = 0, k = 1 member, or
/// k = 1 owner.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EntryKind {
    /// k = 0, the member's own box.
    Member,
    /// k = 1, the tube leaving a member.
    Tube,
    /// k = 1, the owner's head tube.
    Head,
}

impl EntryKind {
    /// The `k` the entry is stored under.
    pub fn k(&self) -> u32 {
        match self {
            Self::Member => 0,
            Self::Tube | Self::Head => 1,
        }
    }
}

/// A tube specification as `mapboxlib/MGTUBE` hands it on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TubeSpec {
    /// The spec element the values were read from.
    pub spec: RefNo,
    /// `TUBE` (631901) or another geometry type.
    pub type_word: u32,
    /// The outside diameter, in millimetres.
    pub diameter_mm: f64,
    /// The three logicals `MAPINS` packs into `Spatial_Flags`.
    pub flags: u32,
}

/// One segment of a Branch_Tree, in `MPBXBR`'s processing order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TubeSegment {
    /// The element the entry is recorded on: the member for a `Tube`, the
    /// Branch_Owner for a `Head`.
    pub element: RefNo,
    pub kind: EntryKind,
    /// The two ends, in the world frame, when both could be read.
    pub ends_mm: Option<[[f64; 3]; 2]>,
    pub spec: Option<TubeSpec>,
    /// Whether the segment holds; a `Tube` and a `Head` are judged by their
    /// own conjunction (`spamap.branch.tube_condition`).
    pub holds: Result<(), SegmentFailure>,
}

/// Why a segment does not hold. The set is the one requirement 1 confirmed:
/// nothing else may be reported.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SegmentFailure {
    /// An `ATTA` that is not a break point: it is not a tube component, so its
    /// k = 1 entry is always removed.
    NotTubeComponent,
    /// One of the two ends could not be read.
    EndMissing,
    /// The ends are closer than 1 mm² in distance squared.
    TooShort { distance2_mm2: f64 },
    /// `build/LIMPOK` says the two ends do not connect.
    NotConnected,
    /// The tube spec could not be read.
    NoSpec,
}

impl fmt::Display for SegmentFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotTubeComponent => f.write_str("not a tube component"),
            Self::EndMissing => f.write_str("an end is missing"),
            Self::TooShort { distance2_mm2 } => {
                write!(f, "the ends are {distance2_mm2} mm² apart")
            }
            Self::NotConnected => f.write_str("the ends do not connect"),
            Self::NoSpec => f.write_str("no tube spec"),
        }
    }
}

/// What the branch read side refuses, and why.
///
/// Every variant is an answer about the whole call: requirement 2.5, 2.6 and
/// 2.7 all say "no partial result", so a caller either gets every P point or
/// segment or gets one of these.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BranchGeometryError {
    #[error("{refno}: noun {noun:#x} is not a Branch_Member")]
    NotBranchMember { refno: RefNo, noun: u32 },
    #[error("{refno}: noun {noun:#x} is not a Branch_Owner")]
    NotBranchOwner { refno: RefNo, noun: u32 },
    #[error(transparent)]
    Catalogue(CatalogueUnreachable),
    /// A catalogue expression the environment cannot work out. `text` is what
    /// E3D would print, so a report names the formula rather than only the
    /// attribute.
    #[error("{at}: {attr} = {text} cannot be evaluated")]
    Unevaluable {
        at: RefNo,
        attr: String,
        text: String,
    },
    #[error(transparent)]
    Undecodable(UndecodableAttr),
    /// The element's owner chain does not reach a WORL, so it has no world
    /// frame to put a P_Point in. A design fault, not a catalogue one.
    #[error("{refno}: the owner chain does not reach a WORL")]
    NoWorld { refno: RefNo },
    /// The state cannot list an element's members, so a tree's order is
    /// unknowable. Requirement 2.2 asks for the whole sequence; half of it is
    /// not an answer.
    #[error("{refno}: this state cannot list its members")]
    MembersUnlisted { refno: RefNo },
    /// The rules this call needs, in [`RuleId`] order.
    #[error("needs rules the evidence has not confirmed: {0:?}")]
    NeedsUnconfirmed(Vec<RuleId>),
}

impl From<CatalogueUnreachable> for BranchGeometryError {
    fn from(error: CatalogueUnreachable) -> Self {
        Self::Catalogue(error)
    }
}

impl From<UndecodableAttr> for BranchGeometryError {
    fn from(error: UndecodableAttr) -> Self {
        Self::Undecodable(error)
    }
}

/// One element of a tree as a partial walk sees it: where it sits in
/// `MPBXBR`'s order, and either its segment or why it has none.
///
/// The list itself is always complete and in order, which is what
/// `Branch_Codec` needs to keep the rest of a tree while one element's
/// catalogue is unreachable (requirement 3.9). [`geometry::BranchGeometry::segments`]
/// is this list's "first error wins" wrapper.
#[derive(Debug, Clone, PartialEq)]
pub struct PartialSegment {
    pub element: RefNo,
    pub kind: EntryKind,
    pub outcome: Result<TubeSegment, BranchGeometryError>,
}

