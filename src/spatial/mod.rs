//! The values SPAMAP maintenance is computed from
//! (`.kiro/specs/write-path-phase-3/design.md`, SPAMAP_Codec and Built_In_AABB):
//! a world-axis bounding box, the policy for an element without one, and a
//! read-only view of element state that the read side ([`state::ReadState`])
//! and the write side's batch end state both provide, so the same arithmetic
//! is checked against the corpus and then used to write.
//!
//! Nothing here is in `src/write/`: the corpus checks that gate the first
//! SPAMAP write run this code before any write-side commit exists.

pub mod aabb;
pub mod branch;
#[doc(hidden)]
pub mod candidates;
pub mod census;
pub mod check;
pub mod codec;
pub mod noun_fields;
pub mod rules;
pub mod state;

use crate::core_rules::{Implementation, RuleId, Slot};
use crate::index::{SpamapEntry, SpamapReadError};
use crate::record::descriptor::{
    stored_expression_words, AttributeExtractionStatus, DescriptorValue, ElementExtraction,
};
use crate::record::element::ParsedElement;
use crate::refno::RefNo;

pub use branch::catalogue::{CatalogueMount, CatalogueMountError};

/// A world axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];
}

impl std::fmt::Display for Axis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Axis::X => "x",
            Axis::Y => "y",
            Axis::Z => "z",
        })
    }
}

/// An element's bounding box on the world axes, in millimetres.
///
/// Only [`WorldAabb::new`] makes one, and it refuses a coordinate that is not
/// finite and an axis whose min exceeds its max. Rounding to the 0.1 mm SPAMAP
/// stores is the codec's, under `spamap.rounding`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldAabb {
    min_mm: [f64; 3],
    max_mm: [f64; 3],
}

impl WorldAabb {
    pub fn new(min_mm: [f64; 3], max_mm: [f64; 3]) -> Result<Self, InvalidAabb> {
        for axis in Axis::ALL {
            let (min, max) = (min_mm[axis as usize], max_mm[axis as usize]);
            if !min.is_finite() || !max.is_finite() {
                return Err(InvalidAabb::NotFinite { axis });
            }
            if min > max {
                return Err(InvalidAabb::MinAboveMax { axis, min, max });
            }
        }
        Ok(Self { min_mm, max_mm })
    }

    /// From `[minx, miny, minz, maxx, maxy, maxz]`, the shape `e3d-write`'s
    /// `aabb` and `Transaction::set_aabb` take.
    pub fn from_mm(aabb_mm: [f64; 6]) -> Result<Self, InvalidAabb> {
        let [min_x, min_y, min_z, max_x, max_y, max_z] = aabb_mm;
        Self::new([min_x, min_y, min_z], [max_x, max_y, max_z])
    }

    pub fn min_mm(&self) -> [f64; 3] {
        self.min_mm
    }

    pub fn max_mm(&self) -> [f64; 3] {
        self.max_mm
    }
}

/// Why six numbers are not a bounding box.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum InvalidAabb {
    #[error("the {axis} axis has a coordinate that is not a finite number")]
    NotFinite { axis: Axis },
    #[error("the {axis} axis has min {min} above max {max}")]
    MinAboveMax { axis: Axis, min: f64, max: f64 },
}

/// What a batch does with an element that needs SPAMAP entries and has no
/// usable World_AABB. The default is the one statement of D3.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SpatialPolicy {
    /// Refuse the whole batch.
    #[default]
    Require,
    /// Write the batch; the element gets no entries and the report says so.
    Skip,
    /// Do not maintain SPAMAP: no table read, no page written.
    Off,
}

/// The change made to the SPAMAP table by a staged write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpamapTableChange {
    #[default]
    Unchanged,
    Rewritten {
        root: u32,
    },
    Created {
        root: u32,
    },
}

/// Why a recomputed element did not receive a usable AABB.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingReason {
    NoValue,
    Invalidated,
    Unconfirmed(Vec<&'static str>),
    MissingInput(&'static str),
    NoCatalogue,
    CatalogueUnreachable {
        attr: &'static str,
        value: RefNo,
        cause: branch::CatalogueBreak,
    },
    Unevaluable {
        at: RefNo,
        attr: String,
        text: String,
    },
    MemberBoxNeeded,
}

/// One element refused or skipped by spatial planning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingAabb {
    pub refno: RefNo,
    pub given_as: Option<RefNo>,
    pub reasons: Vec<MissingReason>,
}

/// The source used for an element's final AABB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AabbSource {
    Given,
    BuiltIn,
    None,
}

/// Why an element was included in the recompute set.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecomputeCause {
    Inserted,
    OwnAttrs(Vec<u32>),
    MemberOrder,
    OwnerChanged,
    AncestorOwner(RefNo),
    AncestorPose(RefNo),
    AncestorAttrs { ancestor: RefNo, attrs: Vec<u32> },
    AncestorMemberOrder(RefNo),
    Imap3Member(RefNo),
    Deleted,
    AncestorDeleted(RefNo),
    Branch {
        change: crate::core_rules::BranchChange,
        at: RefNo,
        kinds: Vec<branch::EntryKind>,
    },
}

/// Spatial result for one recomputed element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementSpatial {
    pub given_as: Option<RefNo>,
    pub causes: Vec<RecomputeCause>,
    pub aabb: AabbSource,
    pub registered: Vec<SpamapEntry>,
    pub removed: Vec<SpamapEntry>,
}

/// Report returned by staging and commits.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpatialReport {
    pub policy: SpatialPolicy,
    pub table: SpamapTableChange,
    pub pages: Vec<u32>,
    pub elements: std::collections::BTreeMap<RefNo, ElementSpatial>,
    pub skipped: Vec<MissingAabb>,
    pub unused_aabb: Vec<RefNo>,
    pub unreachable: Vec<(RefNo, RefNo)>,
    pub catalogues: Vec<CatalogueMount>,
    pub branch_elements: std::collections::BTreeSet<RefNo>,
    pub unused_branch_owners: std::collections::BTreeSet<RefNo>,
}

/// Errors raised while planning or writing spatial state.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum SpatialError {
    #[error("{refno}: invalid AABB on {axis}")]
    InvalidAabb { refno: RefNo, axis: Axis },
    #[error("{refno}: noun {noun:#x} is not geometric")]
    NotGeometric { refno: RefNo, noun: u32 },
    #[error("one or more elements have no usable AABB: {0:?}")]
    MissingAabb(Vec<MissingAabb>),
    #[error("{refno}: attribute {name} ({hash}) could not be decoded")]
    UndecodableAttr {
        refno: RefNo,
        name: String,
        hash: u32,
    },
    #[error("{refno}: {value_mm} mm on {axis} is outside {range:?}")]
    OutOfRange {
        refno: RefNo,
        axis: Axis,
        value_mm: f64,
        range: (i64, i64),
    },
    #[error("malformed SPAMAP: {0}")]
    MalformedTable(SpamapReadError),
    #[error("SPAMAP table directory is full ({count} entries, {room} free)")]
    DirectoryFull { count: u32, room: u32 },
    #[error(transparent)]
    Catalogue(#[from] CatalogueMountError),
}

/// Element state as of one session, or as of the end of one batch.
pub trait SpatialState {
    /// The element's noun, or `None` when there is no such element.
    fn noun(&self, refno: RefNo) -> Option<u32>;
    /// The element's owner, or `None` for one without (the world, or no element).
    fn owner(&self, refno: RefNo) -> Option<RefNo>;
    /// The attribute `hash` of the element: `None` when the element has no
    /// such attribute or does not exist, an error when it has one that cannot
    /// be decoded.
    fn attr(&self, refno: RefNo, hash: u32) -> Result<Option<DescriptorValue>, UndecodableAttr>;
    /// Children of this element, or `None` if they cannot be listed. For
    /// branch owners the stored member order defines tube adjacency.
    fn members(&self, _refno: RefNo) -> Option<Vec<RefNo>> {
        None
    }
    /// The words of a formula stored under the two's-complement negation of
    /// `hash` — the explicit stream entry `stored_expression_words` reads off a
    /// parsed record.
    ///
    /// `attr` cannot answer this: the negated key is not an attribute any noun
    /// declares, so a state that only decodes the template's rows has no row
    /// for it. States that hold parsed records answer it; the rest return
    /// `None`, which reads as "this element carries no formula here".
    fn expression_words(&self, _refno: RefNo, _hash: u32) -> Option<Vec<i32>> {
        None
    }
    /// The value the element's explicit stream stores under `hash` — a user
    /// defined attribute's `UKEY` or `OLDKEY`, which no noun template declares.
    ///
    /// [`SpatialState::attr`] decodes the template's rows, so it has no row for
    /// a UDA key and answers `None` for every one of them. The value itself is
    /// an ordinary explicit attribute, which is where
    /// `DbElement::uda_by_key` reads it. States that hold parsed records answer
    /// this; the rest return `None`, which reads as "nothing stored here" and
    /// lets the Dictionary default answer instead.
    fn explicit_value(&self, _refno: RefNo, _hash: u32) -> Option<DescriptorValue> {
        None
    }
    /// The attribute hashes declared by `noun` in the schema templates backing this state,
    /// or `None` when this state carries no template metadata.
    fn noun_attr_hashes(
        &self,
        _noun: u32,
    ) -> Option<Result<Option<Vec<u32>>, crate::record::template::TemplateLoadError>> {
        None
    }
}

/// Decodes a stored formula entry (`-hash`) off an already-hunk-resolved [`ParsedElement`].
pub(crate) fn parsed_expression_words(parsed: &ParsedElement, hash: u32) -> Option<Vec<i32>> {
    stored_expression_words(parsed, hash).map(<[i32]>::to_vec)
}

/// Decodes the first explicit entry stored under `hash` (UDA `UKEY` / `OLDKEY`) off a [`ParsedElement`].
pub(crate) fn parsed_explicit_value(
    parsed: &ParsedElement,
    hash: u32,
) -> Option<DescriptorValue> {
    parsed
        .explicit_attributes
        .iter()
        .find(|attribute| attribute.hash == hash)
        .map(|attribute| crate::uda_catalog::explicit_value(&attribute.value))
}

/// Projects a single decoded attribute row out of an [`ElementExtraction`], preserving the
/// `NonImplicit` unset rule and mapping missing/undecodable statuses consistently across states.
pub(crate) fn extraction_attr_value(
    extraction: &ElementExtraction,
    refno: RefNo,
    hash: u32,
) -> Result<Option<DescriptorValue>, UndecodableAttr> {
    let Some(row) = extraction.attributes.iter().find(|row| row.hash == hash) else {
        return Ok(None);
    };
    match (&row.value, &row.status) {
        (Some(value), _) => Ok(Some(value.clone())),
        (None, AttributeExtractionStatus::NonImplicit) => Ok(None),
        (None, _) => Err(UndecodableAttr {
            refno,
            name: row.name.clone(),
            hash,
        }),
    }
}

/// What `spamap.entries_k` makes of one element: its entries as `(k, AABB)` in
/// 0.1 mm, or the input it would need and cannot have (requirement 6.15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryBoxes {
    Entries(Vec<(u32, [i64; 6])>),
    MissingInput(&'static str),
}

/// An attribute a computation needs and cannot read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{refno}: attribute {name} ({hash}) cannot be decoded")]
pub struct UndecodableAttr {
    pub refno: RefNo,
    pub name: String,
    pub hash: u32,
}

/// The rules one computation consulted: those pending, and those a candidate
/// answered for, each once.
#[derive(Default)]
pub(crate) struct Walk {
    pub(crate) pending: Vec<RuleId>,
    pub(crate) relied_on: Vec<RuleId>,
}

impl Walk {
    /// The rule's function, or `None` with the rule noted as pending.
    pub(crate) fn take<T: Implementation<C>, C: Copy>(
        &mut self,
        id: RuleId,
        slot: &Slot<T, C>,
    ) -> Option<C> {
        match slot {
            Slot::Pending => {
                self.need(id);
                None
            }
            Slot::Confirmed(confirmed) => Some(confirmed.function()),
            Slot::Candidate(candidate) => {
                if !self.relied_on.contains(&id) {
                    self.relied_on.push(id);
                }
                Some(*candidate)
            }
        }
    }

    /// Note `id` as pending: a candidate that does not cover the case counts
    /// as no rule.
    pub(crate) fn need(&mut self, id: RuleId) {
        if !self.pending.contains(&id) {
            self.pending.push(id);
        }
    }

    pub(crate) fn sorted(mut ids: Vec<RuleId>) -> Vec<RuleId> {
        ids.sort();
        ids
    }
}
