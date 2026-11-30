//! The rule registry (`.kiro/specs/write-path-phase-3/design.md`, 规则注册表
//! and D7 回退): every place the SPAMAP codec, the built-in AABB, the allocator
//! or the page-1 writer depends on how E3D_Core behaves, by name, with whether
//! that behaviour is confirmed and where the evidence is.
//!
//! A rule's implementation sits in a typed [`Slot`] of a [`RuleSet`]. The write
//! side reaches one rule set, [`RuleSet::confirmed`], and in it the slot of
//! every rule [`RULES`] does not call confirmed is [`Slot::Pending`]: no build
//! runs an unconfirmed rule. Whoever needs a pending rule treats the element
//! as having no usable World_AABB and names the rule; the other fallbacks are
//! [`recompute_row`], [`member_order_row`] and [`descendants_included`].
//!
//! Every implementation type starts empty, so nothing about E3D_Core is
//! presumed before its evidence exists. Confirming a rule is one commit: the
//! Evidence_Doc, a variant in the rule's implementation type, the slot filled
//! in `RuleSet::confirmed`, and the status in `RULES`. A compile-time check
//! refuses a filled slot whose rule is not confirmed.
//!
//! The 11 `spamap.branch.*` rules of `write-path-phase-4` follow the phase-3
//! 30 in [`RuleId::ALL`] and all start [`RuleStatus::Unconfirmed`]: their
//! Evidence_Docs read the routines, but the Corpus cross-check (`tasks.md`
//! 6.7) and the session measurement (`tasks.md` 2.13) are not filled in. Their
//! implementation types are empty enums until each is confirmed.
//!
//! Candidates — assumptions checked against the corpus — are functions of the
//! types in [`candidate`], written in `src/spatial/candidates.rs`, and reach a
//! rule set only through [`RuleSet::candidates`], for Codec_Check and tests.
//! The write side never names it (`tests/core_rules_registry.rs`).

use crate::spatial::{Axis, EntryBoxes, SpatialState, UndecodableAttr};
use crate::refno::RefNo;

/// One row of the design's rule table. A family named per noun
/// (`spamap.recompute.<NOUN>`, `spamap.record_item.<NOUN>`) is one id until
/// its evidence names the nouns.
#[non_exhaustive]
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum RuleId {
    SpamapTableShape,
    SpamapTableHeaderRest,
    SpamapWordSign,
    SpamapRounding,
    SpamapKey0,
    SpamapShortAxis,
    SpamapZeroExtent,
    SpamapBucket,
    SpamapEntriesK,
    SpamapFlags,
    SpamapCoverage,
    SpamapRecompute,
    SpamapDescendantsMove,
    SpamapDescendantsPos,
    SpamapDescendantsOri,
    SpamapDeleteResidue,
    SpamapRecordItem,
    AabbOriForm,
    AabbCompose,
    AabbBox,
    AabbCyli,
    AabbCone,
    AabbPyramid,
    AabbMembers,
    AabbDegenerate,
    AabbArithmetic,
    AllocCounterSemantics,
    AllocIndexOrder,
    BucketCollision,
    BucketPersist,
    // The branch tree of `write-path-phase-4`, in the design's order. Every
    // one starts unconfirmed: the Evidence_Docs read the routines but the
    // Corpus cross-check (6.7) has not been filled in.
    SpamapBranchWalk,
    SpamapBranchMemberBox,
    SpamapBranchTubeSpec,
    SpamapBranchTubeBox,
    SpamapBranchTubeCondition,
    SpamapBranchConnect,
    SpamapBranchAttaBreak,
    SpamapBranchFlags,
    SpamapBranchHngtVariants,
    SpamapBranchQueue,
    SpamapBranchRecompute,
}

impl RuleId {
    pub const ALL: [RuleId; 41] = [
        RuleId::SpamapTableShape,
        RuleId::SpamapTableHeaderRest,
        RuleId::SpamapWordSign,
        RuleId::SpamapRounding,
        RuleId::SpamapKey0,
        RuleId::SpamapShortAxis,
        RuleId::SpamapZeroExtent,
        RuleId::SpamapBucket,
        RuleId::SpamapEntriesK,
        RuleId::SpamapFlags,
        RuleId::SpamapCoverage,
        RuleId::SpamapRecompute,
        RuleId::SpamapDescendantsMove,
        RuleId::SpamapDescendantsPos,
        RuleId::SpamapDescendantsOri,
        RuleId::SpamapDeleteResidue,
        RuleId::SpamapRecordItem,
        RuleId::AabbOriForm,
        RuleId::AabbCompose,
        RuleId::AabbBox,
        RuleId::AabbCyli,
        RuleId::AabbCone,
        RuleId::AabbPyramid,
        RuleId::AabbMembers,
        RuleId::AabbDegenerate,
        RuleId::AabbArithmetic,
        RuleId::AllocCounterSemantics,
        RuleId::AllocIndexOrder,
        RuleId::BucketCollision,
        RuleId::BucketPersist,
        RuleId::SpamapBranchWalk,
        RuleId::SpamapBranchMemberBox,
        RuleId::SpamapBranchTubeSpec,
        RuleId::SpamapBranchTubeBox,
        RuleId::SpamapBranchTubeCondition,
        RuleId::SpamapBranchConnect,
        RuleId::SpamapBranchAttaBreak,
        RuleId::SpamapBranchFlags,
        RuleId::SpamapBranchHngtVariants,
        RuleId::SpamapBranchQueue,
        RuleId::SpamapBranchRecompute,
    ];

    /// The rule's name, as error reasons and Evidence_Docs spell it.
    pub fn name(self) -> &'static str {
        rule(self).name
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub id: RuleId,
    pub name: &'static str,
    /// What the rule decides, in a line.
    pub governs: &'static str,
    pub status: RuleStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleStatus {
    /// `evidence` is the Evidence_Doc and the section whose 结论 states the
    /// rule, as `path#section`.
    Confirmed { evidence: &'static str },
    /// `assumption` is what a candidate assumes, `inputs` the inputs that need
    /// the rule, `evidence` a document that has looked at it without
    /// confirming it.
    Unconfirmed { assumption: &'static str, inputs: &'static str, evidence: Option<&'static str> },
}

impl RuleStatus {
    pub const fn is_confirmed(&self) -> bool {
        matches!(self, RuleStatus::Confirmed { .. })
    }
}

const fn confirmed(evidence: &'static str) -> RuleStatus {
    RuleStatus::Confirmed { evidence }
}

/// A rule whose evidence has read it without confirming it: `assumption` is
/// what a candidate assumes, `inputs` the inputs that need it, `evidence` the
/// section that looked at it. The branch rules start here (`tasks.md` 3.3).
#[allow(dead_code)]
const fn unconfirmed(
    assumption: &'static str,
    inputs: &'static str,
    evidence: &'static str,
) -> RuleStatus {
    RuleStatus::Unconfirmed { assumption, inputs, evidence: Some(evidence) }
}

/// Every rule, in the design's order.
pub const RULES: &[Rule] = &[
    Rule {
        id: RuleId::SpamapTableShape,
        name: "spamap.table_shape",
        governs: "page type, name hash, key width 4, leaf value width 7 and internal slots of a SPAMAP page",
        status: confirmed("docs/evidence/2026-10-03-spamap-encoding.md#spamap.table_shape"),
    },
    Rule {
        id: RuleId::SpamapTableHeaderRest,
        name: "spamap.table_header_rest",
        governs: "the other header words of a new table's pages and of internal pages",
        status: confirmed("docs/evidence/2026-10-03-spamap-encoding.md#spamap.table_header_rest"),
    },
    Rule {
        id: RuleId::SpamapWordSign,
        name: "spamap.word_sign",
        governs: "whether key and value words are signed, how keys compare, Key0's width and overflow",
        status: confirmed("docs/evidence/2026-10-03-spamap-encoding.md#spamap.word_sign"),
    },
    Rule {
        id: RuleId::SpamapRounding,
        name: "spamap.rounding",
        governs: "how min and max round when millimetres become 0.1 mm",
        status: confirmed("docs/evidence/2026-10-03-spamap-encoding.md#spamap.rounding"),
    },
    Rule {
        id: RuleId::SpamapKey0,
        name: "spamap.key0",
        governs: "Key0 = N * 10^8 + the short axis' min, N = 6 * axis order + bucket",
        status: confirmed("docs/evidence/2026-10-03-spamap-encoding.md#spamap.key0"),
    },
    Rule {
        id: RuleId::SpamapShortAxis,
        name: "spamap.short_axis",
        governs: "whether the short axis is judged in mm or 0.1 mm, and which axis a tie takes",
        status: confirmed("docs/evidence/2026-10-03-spamap-encoding.md#spamap.short_axis"),
    },
    Rule {
        id: RuleId::SpamapZeroExtent,
        name: "spamap.zero_extent",
        governs: "a short axis of extent 0",
        status: confirmed("docs/evidence/2026-10-03-spamap-encoding.md#spamap.zero_extent"),
    },
    Rule {
        id: RuleId::SpamapBucket,
        name: "spamap.bucket",
        governs: "how buckets divide, which side a boundary falls on, values beyond the corpus' range",
        status: confirmed("docs/evidence/2026-10-03-spamap-encoding.md#spamap.bucket"),
    },
    Rule {
        id: RuleId::SpamapEntriesK,
        name: "spamap.entries_k",
        governs: "how many entries an element has, what k means, where a k >= 1 entry's value words come from",
        status: confirmed("docs/evidence/2026-10-03-spamap-branch-entries.md#spamap.entries_k"),
    },
    Rule {
        id: RuleId::SpamapFlags,
        name: "spamap.flags",
        governs: "the meaning of each Spatial_Flags bit",
        status: confirmed("docs/evidence/2026-10-03-spamap-flags.md#spamap.flags"),
    },
    Rule {
        id: RuleId::SpamapCoverage,
        name: "spamap.coverage",
        governs: "whether E3D gives an element entries once it has a box: yes, no or unsaid, from its noun's IMAP, \
                  its owner's for IMAP 7, and its catalogue for the box type 1 nouns",
        status: confirmed("docs/evidence/2026-10-03-spamap-coverage.md#spamap.coverage"),
    },
    Rule {
        id: RuleId::SpamapRecompute,
        name: "spamap.recompute.<NOUN>",
        governs: "which own attributes, and member order, make E3D recompute an element's entries",
        status: confirmed("docs/evidence/2026-10-03-spamap-recompute.md#spamap.recompute.<NOUN>"),
    },
    Rule {
        id: RuleId::SpamapDescendantsMove,
        name: "spamap.descendants.move",
        governs: "which levels of descendants are recomputed when an element changes owner",
        status: confirmed("docs/evidence/2026-10-03-spamap-recompute.md#spamap.descendants.move"),
    },
    Rule {
        id: RuleId::SpamapDescendantsPos,
        name: "spamap.descendants.pos",
        governs: "which levels of descendants are recomputed when an element's POS changes",
        status: confirmed("docs/evidence/2026-10-03-spamap-recompute.md#spamap.descendants.pos"),
    },
    Rule {
        id: RuleId::SpamapDescendantsOri,
        name: "spamap.descendants.ori",
        governs: "which levels of descendants are recomputed when an element's ORI changes",
        status: confirmed("docs/evidence/2026-10-03-spamap-recompute.md#spamap.descendants.ori"),
    },
    Rule {
        id: RuleId::SpamapDeleteResidue,
        name: "spamap.delete_residue",
        governs: "whether a deleted element's descendants keep entries (the write side deletes them either way)",
        status: confirmed("docs/evidence/2026-10-03-spamap-recompute.md#spamap.delete_residue"),
    },
    Rule {
        id: RuleId::SpamapRecordItem,
        name: "spamap.record_item.<NOUN>",
        governs: "whether E3D_Core writes SPAMAP_Record_Item into the element record, and its layout",
        status: confirmed("docs/evidence/2026-10-03-spamap-record-item.md#spamap.record_item.<NOUN>"),
    },
    Rule {
        id: RuleId::AabbOriForm,
        name: "aabb.ori_form",
        governs: "how ORI is stored",
        status: confirmed("docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.ori_form"),
    },
    Rule {
        id: RuleId::AabbCompose,
        name: "aabb.compose",
        governs: "the order poses compose in, and which owner nouns take part",
        status: confirmed("docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.compose"),
    },
    Rule {
        id: RuleId::AabbBox,
        name: "aabb.box",
        governs: "how a BOX's or an NBOX's bounding box follows from XLEN / YLEN / ZLEN",
        status: confirmed("docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.box"),
    },
    Rule {
        id: RuleId::AabbCyli,
        name: "aabb.cyli",
        governs: "how a CYLI's or an NCYL's bounding box follows from DIAM / HEIG",
        status: confirmed("docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.cyli"),
    },
    Rule {
        id: RuleId::AabbCone,
        name: "aabb.cone",
        governs: "how an NCON's bounding box follows from HEIG / DTOP / DBOT",
        status: confirmed("docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.cone"),
    },
    Rule {
        id: RuleId::AabbPyramid,
        name: "aabb.pyramid",
        governs: "how an NPYR's bounding box follows from XTOP / YTOP / XBOT / YBOT / HEIG / XOFF / YOFF",
        status: confirmed("docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.pyramid"),
    },
    Rule {
        id: RuleId::AabbMembers,
        name: "aabb.members",
        governs: "which members' boxes an element's box takes in, and in which frame",
        status: confirmed("docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.members"),
    },
    Rule {
        id: RuleId::AabbDegenerate,
        name: "aabb.degenerate",
        governs: "a size below 0.5 mm",
        status: confirmed("docs/evidence/2026-10-03-spamap-aabb.md#aabb.degenerate"),
    },
    Rule {
        id: RuleId::AabbArithmetic,
        name: "aabb.arithmetic",
        governs: "the precision of the arithmetic, and the criterion used where it cannot be reproduced exactly",
        status: confirmed("docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.arithmetic"),
    },
    Rule {
        id: RuleId::AllocCounterSemantics,
        name: "alloc.counter_semantics",
        governs: "what page 1's per-extent counter says about the next word1 (Counter_Semantics)",
        status: confirmed("docs/evidence/2026-10-05-allocation-counter-index.md#alloc.counter_semantics"),
    },
    Rule {
        id: RuleId::AllocIndexOrder,
        name: "alloc.index_order",
        governs: "whether index keys sort by (word0, word1), and how they compare",
        status: confirmed("docs/evidence/2026-10-05-allocation-counter-index.md#alloc.index_order"),
    },
    Rule {
        id: RuleId::BucketCollision,
        name: "bucket.collision",
        governs: "whether E3D hands out a word1 e3d-io has already used",
        status: confirmed("docs/evidence/2026-10-05-s6b-bucket-evidence.md#bucket.collision"),
    },
    Rule {
        id: RuleId::BucketPersist,
        name: "bucket.persist",
        governs: "how page 1 reaches the disk: copied on write and pointed to by page 0, or rewritten in place",
        status: confirmed("docs/evidence/2026-10-05-s6b-bucket-evidence.md#bucket.persist"),
    },
    Rule {
        id: RuleId::SpamapBranchWalk,
        name: "spamap.branch.walk",
        governs: "how MPBXBR walks a Branch_Owner's members, writes and deletes each entry, and which head points an empty member list leaves",
        status: confirmed("docs/evidence/2026-11-04-spamap-branch-walk.md#spamap.branch.walk"),
    },
    Rule {
        id: RuleId::SpamapBranchMemberBox,
        name: "spamap.branch.member_box",
        governs: "a member's k = 0 box, which two P_Points a segment takes, and the catalogue hops that reach them",
        status: confirmed("docs/evidence/2026-11-04-spamap-branch-member.md#spamap.branch.member_box"),
    },
    Rule {
        id: RuleId::SpamapBranchTubeSpec,
        name: "spamap.branch.tube_spec",
        governs: "the type, diameter, offset and second section size a tube spec takes, and where each comes from",
        status: confirmed("docs/evidence/2026-11-04-spamap-branch-member.md#spamap.branch.tube_spec"),
    },
    Rule {
        id: RuleId::SpamapBranchTubeBox,
        name: "spamap.branch.tube_box",
        governs: "how a Tube_Entry's and a Head_Entry's box follows from the segment ends and the tube spec",
        status: confirmed("docs/evidence/2026-11-04-spamap-branch-tube.md#spamap.branch.tube_box"),
    },
    Rule {
        id: RuleId::SpamapBranchTubeCondition,
        name: "spamap.branch.tube_condition",
        governs: "the full conjunction that makes a segment hold, and the head condition",
        status: confirmed("docs/evidence/2026-11-04-spamap-branch-walk.md#spamap.branch.tube_condition"),
    },
    Rule {
        id: RuleId::SpamapBranchConnect,
        name: "spamap.branch.connect",
        governs: "LIMPOK's test that two endpoints connect: quantities, thresholds, operators, and the and / or structure",
        status: confirmed("docs/evidence/2026-11-04-spamap-branch-tube.md#spamap.branch.connect"),
    },
    Rule {
        id: RuleId::SpamapBranchAttaBreak,
        name: "spamap.branch.atta_break",
        governs: "the ATTA break condition, and what a non-break ATTA does to the previous point",
        status: confirmed("docs/evidence/2026-11-04-spamap-branch-walk.md#spamap.branch.atta_break"),
    },
    Rule {
        id: RuleId::SpamapBranchFlags,
        name: "spamap.branch.flags",
        governs: "where each Spatial_Flags bit of a branch entry comes from",
        status: confirmed("docs/evidence/2026-11-04-spamap-branch-member.md#spamap.branch.flags"),
    },
    Rule {
        id: RuleId::SpamapBranchHngtVariants,
        name: "spamap.branch.hngt_variants",
        governs: "the head, tail and spec attributes of BRAN, HANG, LUG, SUPC and TRUNNI",
        status: confirmed("docs/evidence/2026-11-04-spamap-branch-walk.md#spamap.branch.hngt_variants"),
    },
    Rule {
        id: RuleId::SpamapBranchQueue,
        name: "spamap.branch.queue",
        governs: "which member's which entry a queue-mode pass rewrites",
        status: confirmed("docs/evidence/2026-11-04-spamap-branch-recompute.md#spamap.branch.queue"),
    },
    Rule {
        id: RuleId::SpamapBranchRecompute,
        name: "spamap.branch.recompute",
        governs: "which change recomputes which entry kind, and over what scope",
        status: confirmed("docs/evidence/2026-11-04-spamap-branch-recompute.md#spamap.branch.recompute"),
    },
];

/// The row of `id`.
pub fn rule(id: RuleId) -> &'static Rule {
    RULES.iter().find(|rule| rule.id == id).expect("every rule id has a row in RULES")
}

/// One rule's implementation in a rule set: the confirmed form `T`, a variant
/// of the rule's implementation type here, or a candidate `C`, a function from
/// `src/spatial/candidates.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot<T, C = NoCandidate> {
    /// Not confirmed: whoever needs the rule falls back as D7 says.
    Pending,
    /// As the rule's Evidence_Doc states it.
    Confirmed(T),
    /// An assumption under test; only in rule sets from [`RuleSet::candidates`].
    Candidate(C),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotState {
    Pending,
    Confirmed,
    Candidate,
}

impl<T, C> Slot<T, C> {
    pub const fn state(&self) -> SlotState {
        match self {
            Slot::Pending => SlotState::Pending,
            Slot::Confirmed(_) => SlotState::Confirmed,
            Slot::Candidate(_) => SlotState::Candidate,
        }
    }
}

/// The candidate type of a rule nothing tests a candidate for yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoCandidate {}

/// How a confirmed implementation is called: as the same function a
/// candidate for its rule is, so the codec does not care which it has.
pub trait Implementation<C> {
    fn function(&self) -> C;
}

/// What a candidate is, per rule the codec or the built-in AABB consults: a
/// function called where the confirmed rule would be. Coordinates are 0.1 mm
/// integers unless named otherwise.
pub mod candidate {
    use super::{Axis, EntryBoxes, RefNo, SpatialState, UndecodableAttr};
    use crate::record::descriptor::DescriptorValue;
    use crate::spatial::aabb::{Link, WorldFrame};
    use crate::spatial::branch::{
        BranchAttrs, ConnectInputs, FlagInputs, MemberGeometry, MemberInputs, SegmentEnds,
        SegmentFacts, SegmentFailure, SpecInputs, TubeSpec, WalkPlan,
    };

    /// `spamap.rounding`: one axis' millimetre range as 0.1 mm integers.
    pub type Rounding = fn(min_mm: f64, max_mm: f64) -> (i64, i64);

    /// `spamap.word_sign`: how a coordinate becomes a word and back, and the
    /// coordinates a word can hold.
    #[derive(Debug, Clone, Copy)]
    pub struct WordSign {
        pub encode: fn(i64) -> Option<u32>,
        pub decode: fn(u32) -> i64,
        pub range: (i64, i64),
    }

    /// `spamap.short_axis`: the short axis of a box with these extents.
    pub type ShortAxis = fn(extents: [i64; 3]) -> Axis;

    /// `spamap.zero_extent`: the bucket of an entry whose short axis has
    /// extent 0, or `None` to leave it to the bucket rule.
    pub type ZeroExtent = fn(axis: Axis) -> Option<u8>;

    /// `spamap.bucket`: the bucket of a short-axis extent, `None` beyond what
    /// the candidate covers.
    pub type Bucket = fn(extent: i64) -> Option<u8>;

    /// `spamap.key0`: Key0 from the short axis, the bucket and the axis' min;
    /// when it cannot be represented, the mins that could be for this axis
    /// and bucket.
    pub type Key0 = fn(axis: Axis, bucket: u8, min: i64) -> Result<u32, (i64, i64)>;

    /// `spamap.entries_k`: an element's entries, given its AABB.
    pub type EntriesK = fn(refno: RefNo, state: &dyn SpatialState, aabb: [i64; 6]) -> Result<EntryBoxes, UndecodableAttr>;

    /// `spamap.flags`: an entry's Spatial_Flags, `Ok(None)` when the
    /// candidate does not cover the element.
    pub type Flags = fn(refno: RefNo, state: &dyn SpatialState, k: u32) -> Result<Option<u32>, UndecodableAttr>;

    /// `spamap.coverage`: whether E3D gives the element entries once it has a
    /// box — the element is of a Geometric_Noun — or never does; `None` when
    /// the candidate does not say.
    pub type Coverage = fn(refno: RefNo, state: &dyn SpatialState) -> Result<Option<bool>, UndecodableAttr>;

    /// `aabb.ori_form`: the rotation a stored ORI stands for — the matrix
    /// whose columns are the element's axes in its owner's — or `None` for a
    /// value the candidate does not read.
    pub type OriForm = fn(ori: &DescriptorValue) -> Option<[[f64; 3]; 3]>;

    /// `aabb.compose`: the world frame of the first link of an owner chain
    /// (the element, then each owner up to the one the world owns), or `None`
    /// when the candidate does not say for some link.
    pub type Compose = fn(chain: &[Link]) -> Option<WorldFrame>;

    /// `aabb.box`: a BOX's world box, `[minx, miny, minz, maxx, maxy, maxz]`
    /// in mm, from its frame and XLEN, YLEN, ZLEN.
    pub type BoxAabb = fn(frame: &WorldFrame, size_mm: [f64; 3]) -> [f64; 6];

    /// `aabb.cyli`: a CYLI's world box in mm from its frame, DIAM and HEIG.
    pub type CyliAabb = fn(frame: &WorldFrame, diam_mm: f64, heig_mm: f64) -> [f64; 6];

    /// `aabb.cone`: an NCON's world box in mm from its frame, HEIG, DTOP and
    /// DBOT.
    pub type ConeAabb = fn(frame: &WorldFrame, heig_mm: f64, dtop_mm: f64, dbot_mm: f64) -> [f64; 6];

    /// `aabb.pyramid`: an NPYR's world box in mm from its frame, XTOP and
    /// YTOP, XBOT and YBOT, HEIG, and XOFF and YOFF.
    pub type PyramidAabb =
        fn(frame: &WorldFrame, top_mm: [f64; 2], bottom_mm: [f64; 2], heig_mm: f64, offset_mm: [f64; 2]) -> [f64; 6];

    /// `aabb.members`: whether an element whose noun has `IMAP` `owner_imap`
    /// takes into its box the box of a member whose noun has `member_imap`.
    pub type Members = fn(owner_imap: u8, member_imap: u8) -> bool;

    /// `aabb.degenerate`: the size measured for a stored size below 0.5 mm,
    /// or `None` when the candidate does not say.
    pub type Degenerate = fn(size_mm: f64) -> Option<f64>;

    /// `aabb.arithmetic`: how a value of the computation is held — as it is
    /// for double precision, through `f32` for single.
    pub type Arithmetic = fn(value: f64) -> f64;

    // --- spamap.branch.* -----------------------------------------------------------
    //
    // The branch rules of `write-path-phase-4`. Each takes only the value types
    // of `src/spatial/branch/` and `&dyn SpatialState`, so nothing here depends
    // on `src/write/`. `None` means "this candidate does not cover the case",
    // which counts as the rule pending.

    /// `spamap.branch.walk`: the processing order and the head points an empty
    /// member list leaves.
    pub type BranchWalk =
        fn(owner: RefNo, state: &dyn SpatialState) -> Result<Option<WalkPlan>, UndecodableAttr>;

    /// `spamap.branch.member_box`: a member's k = 0 box, or the member's world
    /// origin when the box is a point box.
    pub type BranchMemberBox = fn(member: &MemberInputs<'_>) -> Option<MemberGeometry>;

    /// `spamap.branch.tube_spec`: the type, diameter and flags of a tube spec.
    pub type BranchTubeSpec = fn(spec: &SpecInputs<'_>) -> Option<TubeSpec>;

    /// `spamap.branch.tube_box`: a k = 1 entry's box in millimetres from the
    /// segment ends and the spec.
    pub type BranchTubeBox = fn(segment: &SegmentEnds, spec: &TubeSpec) -> Option<[f64; 6]>;

    /// `spamap.branch.connect`: whether two P points connect.
    pub type BranchConnect = fn(inputs: &ConnectInputs) -> Option<bool>;

    /// `spamap.branch.atta_break`: whether an ATTA is a break point.
    pub type BranchAttaBreak =
        fn(atta: RefNo, state: &dyn SpatialState) -> Result<Option<bool>, UndecodableAttr>;

    /// `spamap.branch.tube_condition`: whether a segment holds.
    pub type BranchTubeCondition = fn(facts: &SegmentFacts) -> Option<Result<(), SegmentFailure>>;

    /// `spamap.branch.flags`: an entry's Spatial_Flags.
    pub type BranchFlags = fn(inputs: &FlagInputs) -> Option<u32>;

    /// `spamap.branch.hngt_variants`: the spec attributes of a Branch_Owner
    /// noun.
    pub type BranchHngtVariants = fn(noun: u32) -> Option<BranchAttrs>;
}

/// `spamap.table_shape`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableShape {
    /// Page type 5, name hash 230902453, level, a 4-word key
    /// `[Key0, refno word0, refno word1, k]` and a 7-word leaf value; an
    /// internal slot is a key and the child's `(pgno, extno)`. core.dll's
    /// type 14 table attribute (`sub_5AB91B0`) through its generic table code.
    KeyedTable,
}

/// `spamap.table_header_rest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableHeaderRest {
    /// Words 3 to 5 of every page, leaf or internal: key width 4, value width
    /// 7, and 1; word 6 the free words, page words − 7 on a new root
    /// (core.dll `sub_5AFF6D0`).
    KeyWidthValueWidthOne,
}

/// `aabb.degenerate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Degenerate {
    /// [`crate::spatial::rules::degenerate_below_half`].
    BelowHalf,
}

impl Implementation<candidate::Degenerate> for Degenerate {
    fn function(&self) -> candidate::Degenerate {
        match self {
            Degenerate::BelowHalf => crate::spatial::rules::degenerate_below_half,
        }
    }
}

/// `spamap.record_item.<NOUN>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordItem {
    /// Every noun: the record's type 14 `SPAMAP` attribute holds the Key0 of
    /// each of the element's entries at index k, 0x80000001 in a slot no
    /// entry holds — kept with the table by core.dll's type 14 table
    /// attribute (`sub_5AB91B0`).
    Key0ByK,
}

/// `spamap.word_sign`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordSign {
    /// [`crate::spatial::rules::SIGNED_WORDS`].
    SignedWithinDatum,
}

/// `spamap.rounding`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rounding {
    /// [`crate::spatial::rules::round_half_away_from_zero`].
    HalfAwayFromZero,
}

/// `spamap.key0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key0 {
    /// [`crate::spatial::rules::key0_by_mapky2`].
    Mapky2,
}

/// `spamap.short_axis`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortAxis {
    /// [`crate::spatial::rules::least_axis_last_of_ties`].
    LastOfTies,
}

/// `spamap.zero_extent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZeroExtent {
    /// [`crate::spatial::rules::leave_zero_extent_to_the_bucket`].
    ByBucketRule,
}

/// `spamap.bucket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    /// [`crate::spatial::rules::bucket_by_mapkey`].
    Mapkey,
}

/// `spamap.entries_k`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntriesK {
    /// [`crate::spatial::rules::entries_by_mpbox`].
    ByMpbox,
}

/// `spamap.flags`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flags {
    /// [`crate::spatial::rules::flags_by_mpbox`].
    ByMpbox,
}

impl Implementation<candidate::Flags> for Flags {
    fn function(&self) -> candidate::Flags {
        match self {
            Flags::ByMpbox => crate::spatial::rules::flags_by_mpbox,
        }
    }
}

/// `spamap.coverage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    /// [`crate::spatial::rules::coverage_by_imap`].
    ByImap,
}

impl Implementation<candidate::WordSign> for WordSign {
    fn function(&self) -> candidate::WordSign {
        match self {
            WordSign::SignedWithinDatum => crate::spatial::rules::SIGNED_WORDS,
        }
    }
}

impl Implementation<candidate::Rounding> for Rounding {
    fn function(&self) -> candidate::Rounding {
        match self {
            Rounding::HalfAwayFromZero => crate::spatial::rules::round_half_away_from_zero,
        }
    }
}

impl Implementation<candidate::Key0> for Key0 {
    fn function(&self) -> candidate::Key0 {
        match self {
            Key0::Mapky2 => crate::spatial::rules::key0_by_mapky2,
        }
    }
}

impl Implementation<candidate::ShortAxis> for ShortAxis {
    fn function(&self) -> candidate::ShortAxis {
        match self {
            ShortAxis::LastOfTies => crate::spatial::rules::least_axis_last_of_ties,
        }
    }
}

impl Implementation<candidate::ZeroExtent> for ZeroExtent {
    fn function(&self) -> candidate::ZeroExtent {
        match self {
            ZeroExtent::ByBucketRule => crate::spatial::rules::leave_zero_extent_to_the_bucket,
        }
    }
}

impl Implementation<candidate::Bucket> for Bucket {
    fn function(&self) -> candidate::Bucket {
        match self {
            Bucket::Mapkey => crate::spatial::rules::bucket_by_mapkey,
        }
    }
}

impl Implementation<candidate::EntriesK> for EntriesK {
    fn function(&self) -> candidate::EntriesK {
        match self {
            EntriesK::ByMpbox => crate::spatial::rules::entries_by_mpbox,
        }
    }
}

impl Implementation<candidate::Coverage> for Coverage {
    fn function(&self) -> candidate::Coverage {
        match self {
            Coverage::ByImap => crate::spatial::rules::coverage_by_imap,
        }
    }
}

/// `spamap.recompute.<NOUN>`: the recompute table and member-order rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recompute {
    /// Core3D `descases/VDESPT` queues the element for an attribute whose
    /// dictionary `DCHC` is not 0, `descases/VDESRO` the element reordered
    /// ([`crate::spatial::rules::recompute_by_dchc`]).
    ByDchc,
}

/// `spamap.descendants.{move,pos,ori}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DescendantRecompute {
    /// The element is queued (`descases/VDESIR` for a move, `VDESPT` for POS
    /// and ORI, `DCHC` 3) and `mapboxlib/MPBOX` recomputes its whole subtree,
    /// every level, not walking below where
    /// [`crate::spatial::rules::mpbox_walks_below`] says no.
    WholeSubtree,
}

/// `spamap.delete_residue`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteResidue {
    /// The deleting session's table keeps no entry of the deleted element nor
    /// of any element below it.
    NoneLeft,
}

/// `aabb.ori_form`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriForm {
    /// [`crate::spatial::rules::ori_by_gtori1`].
    Gtori1,
}

impl Implementation<candidate::OriForm> for OriForm {
    fn function(&self) -> candidate::OriForm {
        match self {
            OriForm::Gtori1 => crate::spatial::rules::ori_by_gtori1,
        }
    }
}

/// `aabb.compose`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compose {
    /// [`crate::spatial::rules::every_pose_from_the_element_up`].
    FromTheElementUp,
}

impl Implementation<candidate::Compose> for Compose {
    fn function(&self) -> candidate::Compose {
        match self {
            Compose::FromTheElementUp => crate::spatial::rules::every_pose_from_the_element_up,
        }
    }
}

/// `aabb.box`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxAabb {
    /// [`crate::spatial::rules::box_by_mbxbox`].
    Mbxbox,
}

impl Implementation<candidate::BoxAabb> for BoxAabb {
    fn function(&self) -> candidate::BoxAabb {
        match self {
            BoxAabb::Mbxbox => crate::spatial::rules::box_by_mbxbox,
        }
    }
}

/// `aabb.cyli`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CyliAabb {
    /// [`crate::spatial::rules::cylinder_by_end_circles`].
    EndCircles,
}

impl Implementation<candidate::CyliAabb> for CyliAabb {
    fn function(&self) -> candidate::CyliAabb {
        match self {
            CyliAabb::EndCircles => crate::spatial::rules::cylinder_by_end_circles,
        }
    }
}

/// `aabb.cone`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConeAabb {
    /// [`crate::spatial::rules::cone_by_end_circles`].
    EndCircles,
}

impl Implementation<candidate::ConeAabb> for ConeAabb {
    fn function(&self) -> candidate::ConeAabb {
        match self {
            ConeAabb::EndCircles => crate::spatial::rules::cone_by_end_circles,
        }
    }
}

/// `aabb.pyramid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PyramidAabb {
    /// [`crate::spatial::rules::pyramid_by_corners`].
    Corners,
}

impl Implementation<candidate::PyramidAabb> for PyramidAabb {
    fn function(&self) -> candidate::PyramidAabb {
        match self {
            PyramidAabb::Corners => crate::spatial::rules::pyramid_by_corners,
        }
    }
}

/// `aabb.members`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Members {
    /// [`crate::spatial::rules::imap_3_into_imap_5`].
    Imap3IntoImap5,
}

impl Implementation<candidate::Members> for Members {
    fn function(&self) -> candidate::Members {
        match self {
            Members::Imap3IntoImap5 => crate::spatial::rules::imap_3_into_imap_5,
        }
    }
}

/// `aabb.arithmetic`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arithmetic {
    /// [`crate::spatial::rules::double_precision`].
    Double,
}

impl Implementation<candidate::Arithmetic> for Arithmetic {
    fn function(&self) -> candidate::Arithmetic {
        match self {
            Arithmetic::Double => crate::spatial::rules::double_precision,
        }
    }
}

/// `alloc.counter_semantics`: page 1 stores the first unused word1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterSemantics {
    NextAvailable,
}

/// `alloc.index_order`: fixed-width INDEX keys compare signed words;
/// ordinary native refnos have nonnegative words, so RefNo::Ord agrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexOrder {
    NonnegativeLexicographic,
}

/// `bucket.collision`: E3D may reuse a word1 that e3d-io issued and later
/// deleted when the page-1 counter is below that historical high water mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BucketCollision {
    HistoricalReuse,
}

/// `bucket.persist`: E3D updates page 1 in place while claiming and releasing
/// a bucket; the page-1 mutation is not a page-0-only commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BucketPersist {
    InPlace,
}

/// `spamap.branch.walk`: the walk over a Branch_Owner's members.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchWalk {
    /// [`crate::spatial::rules::walk_tail_first_then_the_head`].
    TailFirstThenHead,
}

impl Implementation<candidate::BranchWalk> for BranchWalk {
    fn function(&self) -> candidate::BranchWalk {
        match self {
            BranchWalk::TailFirstThenHead => crate::spatial::rules::walk_tail_first_then_the_head,
        }
    }
}

/// `spamap.branch.member_box`: a member's k = 0 box and its two endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchMemberBox {
    /// [`crate::spatial::rules::member_box_from_catalogue`].
    MbxcomOrPointBox,
}

impl Implementation<candidate::BranchMemberBox> for BranchMemberBox {
    fn function(&self) -> candidate::BranchMemberBox {
        match self {
            BranchMemberBox::MbxcomOrPointBox => crate::spatial::rules::member_box_from_catalogue,
        }
    }
}

/// `spamap.branch.tube_spec`: the type, diameter, offset and second section
/// size a tube spec takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchTubeSpec {
    /// [`crate::spatial::rules::tube_spec_from_the_catalogue`].
    ByMgtube,
}

impl Implementation<candidate::BranchTubeSpec> for BranchTubeSpec {
    fn function(&self) -> candidate::BranchTubeSpec {
        match self {
            BranchTubeSpec::ByMgtube => crate::spatial::rules::tube_spec_from_the_catalogue,
        }
    }
}

/// `spamap.branch.tube_box`: a k = 1 entry's box from the segment ends and
/// the spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchTubeBox {
    /// [`crate::spatial::rules::tube_box_by_the_two_routines`].
    ByMbxcy2AndMbxduc,
}

impl Implementation<candidate::BranchTubeBox> for BranchTubeBox {
    fn function(&self) -> candidate::BranchTubeBox {
        match self {
            BranchTubeBox::ByMbxcy2AndMbxduc => crate::spatial::rules::tube_box_by_the_two_routines,
        }
    }
}

/// `spamap.branch.tube_condition`: the conjunction that makes a segment hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchTubeCondition {
    /// [`crate::spatial::rules::segment_holds_by_the_conjunction`].
    ByMpbxbrConjunction,
}

impl Implementation<candidate::BranchTubeCondition> for BranchTubeCondition {
    fn function(&self) -> candidate::BranchTubeCondition {
        match self {
            BranchTubeCondition::ByMpbxbrConjunction => crate::spatial::rules::segment_holds_by_the_conjunction,
        }
    }
}

/// `spamap.branch.connect`: LIMPOK's test that two endpoints connect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchConnect {
    /// [`crate::spatial::rules::connects_by_limpoks_quantities`].
    ByLimpok,
}

impl Implementation<candidate::BranchConnect> for BranchConnect {
    fn function(&self) -> candidate::BranchConnect {
        match self {
            BranchConnect::ByLimpok => crate::spatial::rules::connects_by_limpoks_quantities,
        }
    }
}

/// `spamap.branch.atta_break`: the ATTA break condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchAttaBreak {
    /// [`crate::spatial::rules::atta_breaks_by_its_spkbrk`].
    BySpkbrk,
}

impl Implementation<candidate::BranchAttaBreak> for BranchAttaBreak {
    fn function(&self) -> candidate::BranchAttaBreak {
        match self {
            BranchAttaBreak::BySpkbrk => crate::spatial::rules::atta_breaks_by_its_spkbrk,
        }
    }
}

/// `spamap.branch.flags`: the source of each Spatial_Flags bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchFlags {
    /// [`crate::spatial::rules::flags_by_the_three_bits`].
    ByThreeBits,
}

impl Implementation<candidate::BranchFlags> for BranchFlags {
    fn function(&self) -> candidate::BranchFlags {
        match self {
            BranchFlags::ByThreeBits => crate::spatial::rules::flags_by_the_three_bits,
        }
    }
}

/// `spamap.branch.hngt_variants`: the attributes of the five HNGT nouns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchHngtVariants {
    /// [`crate::spatial::rules::hngt_attributes_by_owner_noun`].
    ByOwnerNoun,
}

impl Implementation<candidate::BranchHngtVariants> for BranchHngtVariants {
    fn function(&self) -> candidate::BranchHngtVariants {
        match self {
            BranchHngtVariants::ByOwnerNoun => crate::spatial::rules::hngt_attributes_by_owner_noun,
        }
    }
}

/// `spamap.branch.queue`: which entry a queue-mode pass rewrites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchQueue {
    /// [`branch_recompute_row`]: `Itself` for `Member_Entry`,
    /// `Itself + HeadwardNeighbour` (skipping non-break `ATTA`s) for `Tube_Entry`,
    /// and `OwnerHead` for `Head_Entry` (`MPBXBR` @ `0x102FC293`, `MBXPAR` @ `0x102FE99B`).
    ByMpbxbrAndMbxpar,
}

/// `spamap.branch.recompute`: which change recomputes which entry kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchRecompute {
    /// [`branch_recompute_row`]: the 9 confirmed `Branch_Recompute_Rows`
    /// (`MLSADD` @ `0x10220F82`, `VDEMPR` @ `0x102208C7`, `MPDEL` @ `0x10220D21`,
    /// `MPBOX` @ `0x102FB475`, `VDESCR` @ `0x101F1290`, `VDESR1` @ `0x101F27F2`,
    /// `VDESI1` @ `0x101F23F4`, `VDESIR` @ `0x101F2755`).
    ByMlsaddAndVdempr,
}

/// One implementation slot per rule.
#[derive(Debug, Clone, Copy)]
pub struct RuleSet {
    pub(crate) table_shape: Slot<TableShape>,
    pub(crate) table_header_rest: Slot<TableHeaderRest>,
    pub(crate) word_sign: Slot<WordSign, candidate::WordSign>,
    pub(crate) rounding: Slot<Rounding, candidate::Rounding>,
    pub(crate) key0: Slot<Key0, candidate::Key0>,
    pub(crate) short_axis: Slot<ShortAxis, candidate::ShortAxis>,
    pub(crate) zero_extent: Slot<ZeroExtent, candidate::ZeroExtent>,
    pub(crate) bucket: Slot<Bucket, candidate::Bucket>,
    pub(crate) entries_k: Slot<EntriesK, candidate::EntriesK>,
    pub(crate) flags: Slot<Flags, candidate::Flags>,
    pub(crate) coverage: Slot<Coverage, candidate::Coverage>,
    pub(crate) recompute: Slot<Recompute>,
    pub(crate) descendants_move: Slot<DescendantRecompute>,
    pub(crate) descendants_pos: Slot<DescendantRecompute>,
    pub(crate) descendants_ori: Slot<DescendantRecompute>,
    pub(crate) delete_residue: Slot<DeleteResidue>,
    pub(crate) record_item: Slot<RecordItem>,
    pub(crate) ori_form: Slot<OriForm, candidate::OriForm>,
    pub(crate) compose: Slot<Compose, candidate::Compose>,
    pub(crate) box_aabb: Slot<BoxAabb, candidate::BoxAabb>,
    pub(crate) cyli_aabb: Slot<CyliAabb, candidate::CyliAabb>,
    pub(crate) cone_aabb: Slot<ConeAabb, candidate::ConeAabb>,
    pub(crate) pyramid_aabb: Slot<PyramidAabb, candidate::PyramidAabb>,
    pub(crate) members: Slot<Members, candidate::Members>,
    pub(crate) degenerate: Slot<Degenerate, candidate::Degenerate>,
    pub(crate) arithmetic: Slot<Arithmetic, candidate::Arithmetic>,
    pub(crate) counter_semantics: Slot<CounterSemantics>,
    pub(crate) index_order: Slot<IndexOrder>,
    pub(crate) bucket_collision: Slot<BucketCollision>,
    pub(crate) bucket_persist: Slot<BucketPersist>,
    // The branch rules of `write-path-phase-4`. Each starts `Pending`; a
    // confirmed one fills its slot in `CONFIRMED` in the same commit that
    // adds a variant to its implementation type. The nine with candidates
    // carry one; `queue` and `recompute` have confirmed forms only.
    pub(crate) branch_walk: Slot<BranchWalk, candidate::BranchWalk>,
    pub(crate) branch_member_box: Slot<BranchMemberBox, candidate::BranchMemberBox>,
    pub(crate) branch_tube_spec: Slot<BranchTubeSpec, candidate::BranchTubeSpec>,
    pub(crate) branch_tube_box: Slot<BranchTubeBox, candidate::BranchTubeBox>,
    pub(crate) branch_tube_condition: Slot<BranchTubeCondition, candidate::BranchTubeCondition>,
    pub(crate) branch_connect: Slot<BranchConnect, candidate::BranchConnect>,
    pub(crate) branch_atta_break: Slot<BranchAttaBreak, candidate::BranchAttaBreak>,
    pub(crate) branch_flags: Slot<BranchFlags, candidate::BranchFlags>,
    pub(crate) branch_hngt_variants: Slot<BranchHngtVariants, candidate::BranchHngtVariants>,
    pub(crate) branch_queue: Slot<BranchQueue>,
    pub(crate) branch_recompute: Slot<BranchRecompute>,
}

/// What the evidence has confirmed.
const CONFIRMED: RuleSet = RuleSet {
    table_shape: Slot::Confirmed(TableShape::KeyedTable),
    table_header_rest: Slot::Confirmed(TableHeaderRest::KeyWidthValueWidthOne),
    word_sign: Slot::Confirmed(WordSign::SignedWithinDatum),
    rounding: Slot::Confirmed(Rounding::HalfAwayFromZero),
    key0: Slot::Confirmed(Key0::Mapky2),
    short_axis: Slot::Confirmed(ShortAxis::LastOfTies),
    zero_extent: Slot::Confirmed(ZeroExtent::ByBucketRule),
    bucket: Slot::Confirmed(Bucket::Mapkey),
    entries_k: Slot::Confirmed(EntriesK::ByMpbox),
    flags: Slot::Confirmed(Flags::ByMpbox),
    coverage: Slot::Confirmed(Coverage::ByImap),
    recompute: Slot::Confirmed(Recompute::ByDchc),
    descendants_move: Slot::Confirmed(DescendantRecompute::WholeSubtree),
    descendants_pos: Slot::Confirmed(DescendantRecompute::WholeSubtree),
    descendants_ori: Slot::Confirmed(DescendantRecompute::WholeSubtree),
    delete_residue: Slot::Confirmed(DeleteResidue::NoneLeft),
    record_item: Slot::Confirmed(RecordItem::Key0ByK),
    ori_form: Slot::Confirmed(OriForm::Gtori1),
    compose: Slot::Confirmed(Compose::FromTheElementUp),
    box_aabb: Slot::Confirmed(BoxAabb::Mbxbox),
    cyli_aabb: Slot::Confirmed(CyliAabb::EndCircles),
    cone_aabb: Slot::Confirmed(ConeAabb::EndCircles),
    pyramid_aabb: Slot::Confirmed(PyramidAabb::Corners),
    members: Slot::Confirmed(Members::Imap3IntoImap5),
    degenerate: Slot::Confirmed(Degenerate::BelowHalf),
    arithmetic: Slot::Confirmed(Arithmetic::Double),
    counter_semantics: Slot::Confirmed(CounterSemantics::NextAvailable),
    index_order: Slot::Confirmed(IndexOrder::NonnegativeLexicographic),
    bucket_collision: Slot::Confirmed(BucketCollision::HistoricalReuse),
    bucket_persist: Slot::Confirmed(BucketPersist::InPlace),
    branch_walk: Slot::Confirmed(BranchWalk::TailFirstThenHead),
    branch_member_box: Slot::Confirmed(BranchMemberBox::MbxcomOrPointBox),
    branch_tube_spec: Slot::Confirmed(BranchTubeSpec::ByMgtube),
    branch_tube_box: Slot::Confirmed(BranchTubeBox::ByMbxcy2AndMbxduc),
    branch_tube_condition: Slot::Confirmed(BranchTubeCondition::ByMpbxbrConjunction),
    branch_connect: Slot::Confirmed(BranchConnect::ByLimpok),
    branch_atta_break: Slot::Confirmed(BranchAttaBreak::BySpkbrk),
    branch_flags: Slot::Confirmed(BranchFlags::ByThreeBits),
    branch_hngt_variants: Slot::Confirmed(BranchHngtVariants::ByOwnerNoun),
    branch_queue: Slot::Confirmed(BranchQueue::ByMpbxbrAndMbxpar),
    branch_recompute: Slot::Confirmed(BranchRecompute::ByMlsaddAndVdempr),
};

static CONFIRMED_SET: RuleSet = CONFIRMED;

const NOTHING_CONFIRMED: RuleSet = RuleSet {
    table_shape: Slot::Pending,
    table_header_rest: Slot::Pending,
    word_sign: Slot::Pending,
    rounding: Slot::Pending,
    key0: Slot::Pending,
    short_axis: Slot::Pending,
    zero_extent: Slot::Pending,
    bucket: Slot::Pending,
    entries_k: Slot::Pending,
    flags: Slot::Pending,
    coverage: Slot::Pending,
    recompute: Slot::Pending,
    descendants_move: Slot::Pending,
    descendants_pos: Slot::Pending,
    descendants_ori: Slot::Pending,
    delete_residue: Slot::Pending,
    record_item: Slot::Pending,
    ori_form: Slot::Pending,
    compose: Slot::Pending,
    box_aabb: Slot::Pending,
    cyli_aabb: Slot::Pending,
    cone_aabb: Slot::Pending,
    pyramid_aabb: Slot::Pending,
    members: Slot::Pending,
    degenerate: Slot::Pending,
    arithmetic: Slot::Pending,
    counter_semantics: Slot::Pending,
    index_order: Slot::Pending,
    bucket_collision: Slot::Pending,
    bucket_persist: Slot::Pending,
    branch_walk: Slot::Pending,
    branch_member_box: Slot::Pending,
    branch_tube_spec: Slot::Pending,
    branch_tube_box: Slot::Pending,
    branch_tube_condition: Slot::Pending,
    branch_connect: Slot::Pending,
    branch_atta_break: Slot::Pending,
    branch_flags: Slot::Pending,
    branch_hngt_variants: Slot::Pending,
    branch_queue: Slot::Pending,
    branch_recompute: Slot::Pending,
};

// A slot filled in the confirmed set belongs to a rule RULES calls confirmed,
// and the confirmed set holds no candidate.
const _: () = {
    let mut index = 0;
    while index < RULES.len() {
        let rule = &RULES[index];
        match CONFIRMED.state(rule.id) {
            SlotState::Pending => {}
            SlotState::Confirmed => {
                assert!(rule.status.is_confirmed(), "RuleSet::confirmed fills the slot of a rule RULES does not call confirmed")
            }
            SlotState::Candidate => panic!("RuleSet::confirmed holds a candidate"),
        }
        index += 1;
    }
};

impl RuleSet {
    /// Confirmed counter interpretation, or None for the index-only fallback.
    pub fn counter_semantics(&self) -> Option<CounterSemantics> {
        match self.counter_semantics {
            Slot::Confirmed(value) => Some(value),
            _ => None,
        }
    }

    /// Confirmed ordinary INDEX ordering, or None for the eager scan fallback.
    pub fn index_order(&self) -> Option<IndexOrder> {
        match self.index_order {
            Slot::Confirmed(value) => Some(value),
            _ => None,
        }
    }

    /// Confirmed collision behaviour, or None to leave page 1 unwritten.
    pub fn bucket_collision(&self) -> Option<BucketCollision> {
        match self.bucket_collision {
            Slot::Confirmed(value) => Some(value),
            _ => None,
        }
    }

    /// Confirmed page-1 persistence, or None to leave page 1 unwritten.
    pub fn bucket_persist(&self) -> Option<BucketPersist> {
        match self.bucket_persist {
            Slot::Confirmed(value) => Some(value),
            _ => None,
        }
    }

    /// The rules the evidence has confirmed: the only rule set the write side uses.
    pub fn confirmed() -> &'static RuleSet {
        &CONFIRMED_SET
    }

    /// The confirmed rules with the picked candidates in the pending slots —
    /// for Codec_Check and tests, never for writing.
    #[doc(hidden)]
    pub fn candidates(pick: &CandidatePick) -> RuleSet {
        Self::fill(CONFIRMED, pick)
    }

    /// The picked candidates alone, every other slot pending, confirmed ones
    /// included — for a test that draws every rule (Property 6), never for
    /// writing.
    #[doc(hidden)]
    pub fn candidates_alone(pick: &CandidatePick) -> RuleSet {
        Self::fill(NOTHING_CONFIRMED, pick)
    }

    fn fill(mut set: RuleSet, pick: &CandidatePick) -> RuleSet {
        fn fill<T, C>(slot: &mut Slot<T, C>, candidate: Option<C>) {
            if let (Slot::Pending, Some(candidate)) = (&*slot, candidate) {
                *slot = Slot::Candidate(candidate);
            }
        }
        let CandidatePick {
            rounding,
            word_sign,
            short_axis,
            zero_extent,
            bucket,
            key0,
            entries_k,
            flags,
            coverage,
            ori_form,
            compose,
            box_aabb,
            cyli_aabb,
            cone_aabb,
            pyramid_aabb,
            members,
            degenerate,
            arithmetic,
            branch_walk,
            branch_member_box,
            branch_tube_spec,
            branch_tube_box,
            branch_tube_condition,
            branch_connect,
            branch_atta_break,
            branch_flags,
            branch_hngt_variants,
        } = *pick;
        fill(&mut set.rounding, rounding);
        fill(&mut set.word_sign, word_sign);
        fill(&mut set.short_axis, short_axis);
        fill(&mut set.zero_extent, zero_extent);
        fill(&mut set.bucket, bucket);
        fill(&mut set.key0, key0);
        fill(&mut set.entries_k, entries_k);
        fill(&mut set.flags, flags);
        fill(&mut set.coverage, coverage);
        fill(&mut set.ori_form, ori_form);
        fill(&mut set.compose, compose);
        fill(&mut set.box_aabb, box_aabb);
        fill(&mut set.cyli_aabb, cyli_aabb);
        fill(&mut set.cone_aabb, cone_aabb);
        fill(&mut set.pyramid_aabb, pyramid_aabb);
        fill(&mut set.members, members);
        fill(&mut set.degenerate, degenerate);
        fill(&mut set.arithmetic, arithmetic);
        fill(&mut set.branch_walk, branch_walk);
        fill(&mut set.branch_member_box, branch_member_box);
        fill(&mut set.branch_tube_spec, branch_tube_spec);
        fill(&mut set.branch_tube_box, branch_tube_box);
        fill(&mut set.branch_tube_condition, branch_tube_condition);
        fill(&mut set.branch_connect, branch_connect);
        fill(&mut set.branch_atta_break, branch_atta_break);
        fill(&mut set.branch_flags, branch_flags);
        fill(&mut set.branch_hngt_variants, branch_hngt_variants);
        set
    }

    /// Whether `id`'s slot is pending, confirmed or a candidate in this set.
    pub const fn state(&self, id: RuleId) -> SlotState {
        match id {
            RuleId::SpamapTableShape => self.table_shape.state(),
            RuleId::SpamapTableHeaderRest => self.table_header_rest.state(),
            RuleId::SpamapWordSign => self.word_sign.state(),
            RuleId::SpamapRounding => self.rounding.state(),
            RuleId::SpamapKey0 => self.key0.state(),
            RuleId::SpamapShortAxis => self.short_axis.state(),
            RuleId::SpamapZeroExtent => self.zero_extent.state(),
            RuleId::SpamapBucket => self.bucket.state(),
            RuleId::SpamapEntriesK => self.entries_k.state(),
            RuleId::SpamapFlags => self.flags.state(),
            RuleId::SpamapCoverage => self.coverage.state(),
            RuleId::SpamapRecompute => self.recompute.state(),
            RuleId::SpamapDescendantsMove => self.descendants_move.state(),
            RuleId::SpamapDescendantsPos => self.descendants_pos.state(),
            RuleId::SpamapDescendantsOri => self.descendants_ori.state(),
            RuleId::SpamapDeleteResidue => self.delete_residue.state(),
            RuleId::SpamapRecordItem => self.record_item.state(),
            RuleId::AabbOriForm => self.ori_form.state(),
            RuleId::AabbCompose => self.compose.state(),
            RuleId::AabbBox => self.box_aabb.state(),
            RuleId::AabbCyli => self.cyli_aabb.state(),
            RuleId::AabbCone => self.cone_aabb.state(),
            RuleId::AabbPyramid => self.pyramid_aabb.state(),
            RuleId::AabbMembers => self.members.state(),
            RuleId::AabbDegenerate => self.degenerate.state(),
            RuleId::AabbArithmetic => self.arithmetic.state(),
            RuleId::AllocCounterSemantics => self.counter_semantics.state(),
            RuleId::AllocIndexOrder => self.index_order.state(),
            RuleId::BucketCollision => self.bucket_collision.state(),
            RuleId::BucketPersist => self.bucket_persist.state(),
            RuleId::SpamapBranchWalk => self.branch_walk.state(),
            RuleId::SpamapBranchMemberBox => self.branch_member_box.state(),
            RuleId::SpamapBranchTubeSpec => self.branch_tube_spec.state(),
            RuleId::SpamapBranchTubeBox => self.branch_tube_box.state(),
            RuleId::SpamapBranchTubeCondition => self.branch_tube_condition.state(),
            RuleId::SpamapBranchConnect => self.branch_connect.state(),
            RuleId::SpamapBranchAttaBreak => self.branch_atta_break.state(),
            RuleId::SpamapBranchFlags => self.branch_flags.state(),
            RuleId::SpamapBranchHngtVariants => self.branch_hngt_variants.state(),
            RuleId::SpamapBranchQueue => self.branch_queue.state(),
            RuleId::SpamapBranchRecompute => self.branch_recompute.state(),
        }
    }
}

/// Which candidate each rule takes in [`RuleSet::candidates`]; `None` leaves
/// the rule as the confirmed set has it. `src/spatial/candidates.rs` has the
/// candidates and a pick of them.
#[doc(hidden)]
#[non_exhaustive]
#[derive(Debug, Clone, Copy, Default)]
pub struct CandidatePick {
    pub rounding: Option<candidate::Rounding>,
    pub word_sign: Option<candidate::WordSign>,
    pub short_axis: Option<candidate::ShortAxis>,
    pub zero_extent: Option<candidate::ZeroExtent>,
    pub bucket: Option<candidate::Bucket>,
    pub key0: Option<candidate::Key0>,
    pub entries_k: Option<candidate::EntriesK>,
    pub flags: Option<candidate::Flags>,
    pub coverage: Option<candidate::Coverage>,
    pub ori_form: Option<candidate::OriForm>,
    pub compose: Option<candidate::Compose>,
    pub box_aabb: Option<candidate::BoxAabb>,
    pub cyli_aabb: Option<candidate::CyliAabb>,
    pub cone_aabb: Option<candidate::ConeAabb>,
    pub pyramid_aabb: Option<candidate::PyramidAabb>,
    pub members: Option<candidate::Members>,
    pub degenerate: Option<candidate::Degenerate>,
    pub arithmetic: Option<candidate::Arithmetic>,
    // The branch rules of `write-path-phase-4`. `queue` and `recompute` have
    // no candidate, so they are absent here.
    pub branch_walk: Option<candidate::BranchWalk>,
    pub branch_member_box: Option<candidate::BranchMemberBox>,
    pub branch_tube_spec: Option<candidate::BranchTubeSpec>,
    pub branch_tube_box: Option<candidate::BranchTubeBox>,
    pub branch_tube_condition: Option<candidate::BranchTubeCondition>,
    pub branch_connect: Option<candidate::BranchConnect>,
    pub branch_atta_break: Option<candidate::BranchAttaBreak>,
    pub branch_flags: Option<candidate::BranchFlags>,
    pub branch_hngt_variants: Option<candidate::BranchHngtVariants>,
}

/// Whether a change makes E3D_Core recompute an element's entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Triggers,
    DoesNotTrigger,
    /// Not confirmed either way; the write side treats it as triggering (D7).
    Unconfirmed,
}

/// Whether writing `attr` on an element of `noun` recomputes that element's
/// entries (`spamap.recompute.<NOUN>`). An attribute the confirmed table does
/// not list is [`Trigger::Unconfirmed`].
pub fn recompute_row(noun: u32, attr: u32) -> Trigger {
    match CONFIRMED.recompute {
        Slot::Pending => Trigger::Unconfirmed,
        Slot::Confirmed(Recompute::ByDchc) => crate::spatial::rules::recompute_by_dchc(noun, attr),
        Slot::Candidate(none) => match none {},
    }
}

/// Whether reordering an element of `noun` among its owner's members
/// recomputes its entries (`spamap.recompute.<NOUN>`).
pub fn member_order_row(noun: u32) -> Trigger {
    let _ = noun;
    match CONFIRMED.recompute {
        Slot::Pending => Trigger::Unconfirmed,
        Slot::Confirmed(Recompute::ByDchc) => Trigger::Triggers,
        Slot::Candidate(none) => match none {},
    }
}

/// One change a batch can make to a Branch_Tree: what a row of
/// Branch_Recompute_Rows is for (requirement 5, clause 2, of
/// `.kiro/specs/write-path-phase-4-branch-spamap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BranchChange {
    /// An attribute of a Branch_Member: POS, ORI, SPRE, LSTU / LSRO, ARRI,
    /// LEAV, or another attribute `spamap.recompute` reads as recomputing.
    MemberAttr { attr: u32 },
    /// An attribute of the Branch_Owner: HPOS, HDIR, HBOR, HSTU / HSRO, TPOS,
    /// TDIR, TBOR, LHEA, LTAI and the like.
    OwnerAttr { attr: u32 },
    MemberInserted,
    MemberDeleted,
    MemberReordered,
    /// A member came into this tree from another owner.
    MovedIn,
    /// A member left this tree for another owner.
    MovedOut,
    /// The Branch_Owner's own POS / ORI.
    OwnerPose,
    /// The POS / ORI of an ancestor of the Branch_Owner.
    AncestorPose,
}

/// Which Branch_Elements of the tree a row names, seen from the element the
/// change is on. The evidence can only combine these four (requirement 5,
/// clause 1); a fifth means the requirement changes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Scope {
    Itself,
    HeadwardNeighbour,
    OwnerHead,
    WholeTree,
}

/// One row of Branch_Recompute_Rows: for each kind of entry, whether the
/// change recomputes it and on which elements.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct BranchRow {
    pub member: (Trigger, Vec<Scope>),
    pub tube: (Trigger, Vec<Scope>),
    pub head: (Trigger, Vec<Scope>),
}

/// The row of Branch_Recompute_Rows for `change` in a tree whose owner is an
/// `owner_noun` (`spamap.branch.recompute`, `spamap.branch.queue`).
///
/// Until both rules are confirmed every row is the same: each kind of entry is
/// `(Trigger::Unconfirmed, [Scope::WholeTree])`, which the write side treats
/// as triggering over the whole tree (requirement 5, clause 6; D7). That is
/// wider than E3D_Core may go, and an entry rewritten to the value it already
/// had is no edit.
pub fn branch_recompute_row(owner_noun: u32, change: BranchChange) -> BranchRow {
    branch_recompute_row_in(&CONFIRMED, owner_noun, change)
}

pub(crate) fn branch_recompute_row_in(
    rules: &RuleSet,
    owner_noun: u32,
    change: BranchChange,
) -> BranchRow {
    match (rules.branch_recompute, rules.branch_queue) {
        (Slot::Pending, _) | (_, Slot::Pending) => {
            let whole_tree = || (Trigger::Unconfirmed, vec![Scope::WholeTree]);
            BranchRow {
                member: whole_tree(),
                tube: whole_tree(),
                head: whole_tree(),
            }
        }
        (
            Slot::Confirmed(BranchRecompute::ByMlsaddAndVdempr),
            Slot::Confirmed(BranchQueue::ByMpbxbrAndMbxpar),
        ) => {
            let local_queue = |t: Trigger| BranchRow {
                member: (t, vec![Scope::Itself]),
                tube: (t, vec![Scope::Itself, Scope::HeadwardNeighbour]),
                head: (t, vec![Scope::OwnerHead]),
            };
            let whole = |t: Trigger| BranchRow {
                member: (t, vec![Scope::WholeTree]),
                tube: (t, vec![Scope::WholeTree]),
                head: (t, vec![Scope::WholeTree]),
            };
            let none = || BranchRow {
                member: (Trigger::DoesNotTrigger, Vec::new()),
                tube: (Trigger::DoesNotTrigger, Vec::new()),
                head: (Trigger::DoesNotTrigger, Vec::new()),
            };
            match change {
                BranchChange::MemberAttr { attr } => match recompute_row(0, attr) {
                    Trigger::DoesNotTrigger => none(),
                    t => local_queue(t),
                },
                BranchChange::OwnerAttr { attr } => match recompute_row(owner_noun, attr) {
                    Trigger::DoesNotTrigger => none(),
                    t => whole(t),
                },
                BranchChange::MemberInserted | BranchChange::MovedIn => {
                    local_queue(Trigger::Triggers)
                }
                BranchChange::MemberDeleted
                | BranchChange::MemberReordered
                | BranchChange::MovedOut
                | BranchChange::OwnerPose
                | BranchChange::AncestorPose => whole(Trigger::Triggers),
            }
        }
        (Slot::Candidate(none), _) | (_, Slot::Candidate(none)) => match none {},
    }
}

/// What happened to an element whose descendants may need new entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DescendantKind {
    /// It changed owner.
    Move,
    /// Its POS changed.
    Pos,
    /// Its ORI changed.
    Ori,
}

/// Whether descendants `depth` levels below such an element (1 = its members)
/// have their entries recomputed (`spamap.descendants.{move,pos,ori}`). Every
/// level is, as far as Core3D walks: a walk for Recompute_Set stops below an
/// element [`crate::spatial::rules::mpbox_walks_below`] refuses.
///
/// Unconfirmed is `false`: Recompute_Set takes only the descendants confirmed
/// to be recomputed (definitions ④ and ⑤, D8). This is the one place to
/// change that.
pub fn descendants_included(kind: DescendantKind, depth: u32) -> bool {
    let _ = depth;
    let slot = match kind {
        DescendantKind::Move => CONFIRMED.descendants_move,
        DescendantKind::Pos => CONFIRMED.descendants_pos,
        DescendantKind::Ori => CONFIRMED.descendants_ori,
    };
    match slot {
        Slot::Pending => false,
        Slot::Confirmed(DescendantRecompute::WholeSubtree) => true,
        Slot::Candidate(none) => match none {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_id_has_exactly_one_row() {
        assert_eq!(RULES.len(), RuleId::ALL.len());
        for id in RuleId::ALL {
            assert_eq!(RULES.iter().filter(|rule| rule.id == id).count(), 1, "{id:?}");
        }
    }

    #[test]
    fn the_confirmed_set_fills_exactly_the_rules_confirmed_by_evidence() {
        for id in RuleId::ALL {
            let filled = RuleSet::confirmed().state(id) == SlotState::Confirmed;
            assert_eq!(filled, rule(id).status.is_confirmed(), "{}", id.name());
            assert_ne!(RuleSet::confirmed().state(id), SlotState::Candidate, "{}", id.name());
        }
    }

    #[test]
    fn the_recompute_rows_and_the_descendant_levels() {
        use crate::spatial::rules::mpbox_walks_below;
        let hash = e3d_attlib::db1_hash;
        let bx = hash("BOX");
        assert_eq!(recompute_row(bx, hash("XLEN")), Trigger::Triggers);
        assert_eq!(recompute_row(bx, hash("POS")), Trigger::Triggers);
        assert_eq!(recompute_row(bx, hash("NAME")), Trigger::DoesNotTrigger);
        // A UDA is past the system names; EQUI is no Geometric_Noun.
        assert_eq!(recompute_row(bx, 0x7FFF_FFFF), Trigger::Unconfirmed);
        assert_eq!(recompute_row(hash("EQUI"), hash("POS")), Trigger::Triggers);
        assert_eq!(recompute_row(0, 0), Trigger::Unconfirmed);
        assert_eq!(member_order_row(bx), Trigger::Triggers);
        for kind in [DescendantKind::Move, DescendantKind::Pos, DescendantKind::Ori] {
            assert!((1..=4).all(|depth| descendants_included(kind, depth)));
        }
        assert!(mpbox_walks_below(hash("SUBE")));
        // 0 is in no IMAP list.
        assert!(!mpbox_walks_below(0));
        assert!(!mpbox_walks_below(hash("BRAN")));
        assert!(!mpbox_walks_below(hash("HANG")));
    }

    /// Requirement 5, clause 6: until `spamap.branch.recompute` and
    /// `spamap.branch.queue` are both confirmed, every row of
    /// Branch_Recompute_Rows reads as "unconfirmed, the whole tree" for all
    /// three kinds of entry, whatever the change and whichever Branch_Owner.
    #[test]
    fn every_branch_recompute_row_falls_back_to_the_whole_tree_while_unconfirmed() {
        for id in [RuleId::SpamapBranchRecompute, RuleId::SpamapBranchQueue] {
            assert_eq!(NOTHING_CONFIRMED.state(id), SlotState::Pending, "{}", id.name());
        }

        let hash = e3d_attlib::db1_hash;
        let changes = [
            BranchChange::MemberAttr { attr: hash("POS") },
            BranchChange::OwnerAttr { attr: hash("HPOS") },
            BranchChange::MemberInserted,
            BranchChange::MemberDeleted,
            BranchChange::MemberReordered,
            BranchChange::MovedIn,
            BranchChange::MovedOut,
            BranchChange::OwnerPose,
            BranchChange::AncestorPose,
        ];
        // A variant added to `BranchChange` stops this from compiling until it
        // is listed here and in `changes`.
        for change in changes {
            match change {
                BranchChange::MemberAttr { .. }
                | BranchChange::OwnerAttr { .. }
                | BranchChange::MemberInserted
                | BranchChange::MemberDeleted
                | BranchChange::MemberReordered
                | BranchChange::MovedIn
                | BranchChange::MovedOut
                | BranchChange::OwnerPose
                | BranchChange::AncestorPose => {}
            }
        }

        let whole_tree = (Trigger::Unconfirmed, vec![Scope::WholeTree]);
        for owner in ["BRAN", "HANG", "LUG", "SUPC", "TRUNNI"] {
            for change in changes {
                let row = branch_recompute_row_in(&NOTHING_CONFIRMED, hash(owner), change);
                assert_eq!(row.member, whole_tree, "{owner} {change:?}: Member_Entry");
                assert_eq!(row.tube, whole_tree, "{owner} {change:?}: Tube_Entry");
                assert_eq!(row.head, whole_tree, "{owner} {change:?}: Head_Entry");
            }
        }
    }

    #[test]
    fn confirmed_branch_recompute_rows_match_evidence_for_all_owner_nouns() {
        for id in RuleId::ALL {
            assert_eq!(
                RuleSet::confirmed().state(id),
                SlotState::Confirmed,
                "every registered rule in RuleId::ALL is now Confirmed: {}",
                id.name()
            );
        }

        let hash = e3d_attlib::db1_hash;
        let local_member = (Trigger::Triggers, vec![Scope::Itself]);
        let local_tube = (Trigger::Triggers, vec![Scope::Itself, Scope::HeadwardNeighbour]);
        let local_head = (Trigger::Triggers, vec![Scope::OwnerHead]);
        let whole = (Trigger::Triggers, vec![Scope::WholeTree]);
        let no_trigger = (Trigger::DoesNotTrigger, Vec::<Scope>::new());

        for owner in ["BRAN", "HANG", "LUG", "SUPC", "TRUNNI"] {
            let owner_h = hash(owner);
            for local_change in [
                BranchChange::MemberAttr { attr: hash("POS") },
                BranchChange::MemberAttr { attr: hash("SPRE") },
                BranchChange::MemberAttr { attr: hash("LSTU") },
                BranchChange::MemberInserted,
                BranchChange::MovedIn,
            ] {
                let row = branch_recompute_row(owner_h, local_change);
                assert_eq!(row.member, local_member, "{owner} {local_change:?}");
                assert_eq!(row.tube, local_tube, "{owner} {local_change:?}");
                assert_eq!(row.head, local_head, "{owner} {local_change:?}");
            }

            for whole_change in [
                BranchChange::OwnerAttr { attr: hash("HPOS") },
                BranchChange::OwnerAttr { attr: hash("TPOS") },
                BranchChange::MemberDeleted,
                BranchChange::MemberReordered,
                BranchChange::MovedOut,
                BranchChange::OwnerPose,
                BranchChange::AncestorPose,
            ] {
                let row = branch_recompute_row(owner_h, whole_change);
                assert_eq!(row.member, whole, "{owner} {whole_change:?}");
                assert_eq!(row.tube, whole, "{owner} {whole_change:?}");
                assert_eq!(row.head, whole, "{owner} {whole_change:?}");
            }

            for non_geom in [
                BranchChange::MemberAttr { attr: hash("DESC") },
                BranchChange::OwnerAttr { attr: hash("DESC") },
            ] {
                let row = branch_recompute_row(owner_h, non_geom);
                assert_eq!(row.member, no_trigger, "{owner} {non_geom:?}");
                assert_eq!(row.tube, no_trigger, "{owner} {non_geom:?}");
                assert_eq!(row.head, no_trigger, "{owner} {non_geom:?}");
            }
        }
    }

    #[test]
    fn candidates_alone_leave_every_unpicked_slot_pending() {
        let alone = RuleSet::candidates_alone(&CandidatePick::default());
        for id in RuleId::ALL {
            assert_eq!(alone.state(id), SlotState::Pending, "{}", id.name());
        }
    }
}
