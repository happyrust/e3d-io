//! The rule registry (`.kiro/specs/write-path-phase-3/design.md`, 规则注册表
//! and D7 回退): every place the SPAMAP codec, the built-in AABB, the allocator
//! or the page-1 writer depends on how E3D_Core behaves, by name, with whether
//! that behaviour is confirmed and where the evidence is.
//!
//! A rule's implementation sits in a typed [`Slot`] of a [`RuleSet`]. The write
//! side uses only [`RuleSet::confirmed`], where all 41 registered rules (30
//! phase-3 rules and 11 `spamap.branch.*` phase-4 rules) are now
//! [`Slot::Confirmed`]. Any rule marked `Pending` in a synthetic or ablation
//! rule set falls back as D7 says (`recompute_row`, `member_order_row`,
//! `descendants_included`, or reporting `NeedsUnconfirmed`).
//!
//! Candidate assumptions in `src/spatial/candidates.rs` reach a rule set only
//! through [`RuleSet::override_with`] or [`RuleSet::candidates_alone`], for
//! ablation, Codec_Check and tests. The write side never names candidates
//! (`tests/core_rules_registry.rs`).

use crate::refno::RefNo;
use crate::spatial::{Axis, EntryBoxes, SpatialState, UndecodableAttr};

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
    Unconfirmed {
        assumption: &'static str,
        inputs: &'static str,
        evidence: Option<&'static str>,
    },
}

impl RuleStatus {
    pub const fn is_confirmed(&self) -> bool {
        matches!(self, RuleStatus::Confirmed { .. })
    }
}

const fn confirmed(evidence: &'static str) -> RuleStatus {
    RuleStatus::Confirmed { evidence }
}

/// The row of `id`.
pub fn rule(id: RuleId) -> &'static Rule {
    RULES
        .iter()
        .find(|rule| rule.id == id)
        .expect("every rule id has a row in RULES")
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
    /// An assumption under test; only in rule sets from
    /// [`RuleSet::override_with`] or [`RuleSet::candidates_alone`].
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
    pub type EntriesK =
        fn(refno: RefNo, state: &dyn SpatialState, aabb: [i64; 6]) -> Result<EntryBoxes, UndecodableAttr>;

    /// `spamap.flags`: an entry's Spatial_Flags, `Ok(None)` when the
    /// candidate does not cover the element.
    pub type Flags =
        fn(refno: RefNo, state: &dyn SpatialState, k: u32) -> Result<Option<u32>, UndecodableAttr>;

    /// `spamap.coverage`: whether E3D gives the element entries once it has a
    /// box — the element is of a Geometric_Noun — or never does; `None` when
    /// the candidate does not say.
    pub type Coverage =
        fn(refno: RefNo, state: &dyn SpatialState) -> Result<Option<bool>, UndecodableAttr>;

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
    pub type PyramidAabb = fn(
        frame: &WorldFrame,
        top_mm: [f64; 2],
        bottom_mm: [f64; 2],
        heig_mm: f64,
        offset_mm: [f64; 2],
    ) -> [f64; 6];

    /// `aabb.dish`: a DISH's world box in mm from its frame, HEIG, DIAM and
    /// RADI.
    pub type DishAabb = fn(frame: &WorldFrame, heig_mm: f64, diam_mm: f64, radi_mm: f64) -> [f64; 6];

    /// `aabb.snout`: a SNOU's world box in mm from its frame, HEIG, XOFF and
    /// YOFF, DTOP and DBOT.
    pub type SnoutAabb =
        fn(frame: &WorldFrame, heig_mm: f64, offset_mm: [f64; 2], dtop_mm: f64, dbot_mm: f64) -> [f64; 6];

    /// `aabb.torus`: a CTOR's or an RTOR's world box in mm from its frame,
    /// RINS, ROUT, ANGL in degrees and the height `BOXELE` measures.
    pub type TorusAabb =
        fn(frame: &WorldFrame, rins_mm: f64, rout_mm: f64, angl_deg: f64, heig_mm: f64) -> [f64; 6];

    /// `aabb.uncatalogued`: the world box in mm of a box type 24 element
    /// whose catalogue `MBXCMP` cannot reach, from its frame.
    pub type UncataloguedAabb = fn(frame: &WorldFrame) -> [f64; 6];

    /// `aabb.section`: the world box in mm of a SCTN without a catalogue,
    /// from its frame, POSS and POSE.
    pub type SectionAabb = fn(frame: &WorldFrame, poss_mm: [f64; 3], pose_mm: [f64; 3]) -> [f64; 6];

    /// `aabb.node`: the world box in mm of a node — a PNOD at its NPOS, an
    /// SNOD at its place on its SCTN — from its frame and that point.
    pub type NodeAabb = fn(frame: &WorldFrame, at_mm: [f64; 3]) -> [f64; 6];

    /// `aabb.members`: whether an element whose noun has `IMAP` `owner_imap`
    /// takes into its box the box of a member whose noun has `member_imap`.
    pub type Members = fn(owner_imap: u8, member_imap: u8) -> bool;

    /// `aabb.degenerate`: the size measured for a stored size below 0.5 mm,
    /// or `None` when the candidate does not say.
    pub type Degenerate = fn(size_mm: f64) -> Option<f64>;

    /// `aabb.arithmetic`: how a value of the computation is held — as it is
    /// for double precision, through `f32` for single.
    pub type Arithmetic = fn(value: f64) -> f64;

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

macro_rules! define_candidate_enums {
    ($(
        $(#[$meta:meta])*
        $Enum:ident { $(#[$vmeta:meta])* $Variant:ident } => $cand:ty = $target:path;
    )*) => {
        $(
            $(#[$meta])*
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum $Enum {
                $(#[$vmeta])*
                $Variant,
            }

            impl Implementation<$cand> for $Enum {
                fn function(&self) -> $cand {
                    match self {
                        Self::$Variant => $target,
                    }
                }
            }
        )*
    };
}

define_candidate_enums! {
    /// `spamap.word_sign`.
    WordSign { SignedWithinDatum } => candidate::WordSign = crate::spatial::rules::SIGNED_WORDS;
    /// `spamap.rounding`.
    Rounding { HalfAwayFromZero } => candidate::Rounding = crate::spatial::rules::round_half_away_from_zero;
    /// `spamap.key0`.
    Key0 { Mapky2 } => candidate::Key0 = crate::spatial::rules::key0_by_mapky2;
    /// `spamap.short_axis`.
    ShortAxis { LastOfTies } => candidate::ShortAxis = crate::spatial::rules::least_axis_last_of_ties;
    /// `spamap.zero_extent`.
    ZeroExtent { ByBucketRule } => candidate::ZeroExtent = crate::spatial::rules::leave_zero_extent_to_the_bucket;
    /// `spamap.bucket`.
    Bucket { Mapkey } => candidate::Bucket = crate::spatial::rules::bucket_by_mapkey;
    /// `spamap.entries_k`.
    EntriesK { ByMpbox } => candidate::EntriesK = crate::spatial::rules::entries_by_mpbox;
    /// `spamap.flags`.
    Flags { ByMpbox } => candidate::Flags = crate::spatial::rules::flags_by_mpbox;
    /// `spamap.coverage`.
    Coverage { ByImap } => candidate::Coverage = crate::spatial::rules::coverage_by_imap;
    /// `aabb.ori_form`.
    OriForm { Gtori1 } => candidate::OriForm = crate::spatial::rules::ori_by_gtori1;
    /// `aabb.compose`.
    Compose { FromTheElementUp } => candidate::Compose = crate::spatial::rules::every_pose_from_the_element_up;
    /// `aabb.box`.
    BoxAabb { Mbxbox } => candidate::BoxAabb = crate::spatial::rules::box_by_mbxbox;
    /// `aabb.cyli`.
    CyliAabb { EndCircles } => candidate::CyliAabb = crate::spatial::rules::cylinder_by_end_circles;
    /// `aabb.cone`.
    ConeAabb { EndCircles } => candidate::ConeAabb = crate::spatial::rules::cone_by_end_circles;
    /// `aabb.pyramid`.
    PyramidAabb { Corners } => candidate::PyramidAabb = crate::spatial::rules::pyramid_by_corners;
    /// `aabb.dish`.
    DishAabb { Mbxdsh } => candidate::DishAabb = crate::spatial::rules::dish_by_mbxdsh;
    /// `aabb.snout`.
    SnoutAabb { EndCircles } => candidate::SnoutAabb = crate::spatial::rules::snout_by_end_circles;
    /// `aabb.torus`.
    TorusAabb { Mbxtor } => candidate::TorusAabb = crate::spatial::rules::torus_by_mbxtor;
    /// `aabb.uncatalogued`.
    UncataloguedAabb { PointAtOrigin } => candidate::UncataloguedAabb = crate::spatial::rules::point_at_the_origin;
    /// `aabb.section`.
    SectionAabb { TwoEnds } => candidate::SectionAabb = crate::spatial::rules::section_by_its_two_ends;
    /// `aabb.node`.
    NodeAabb { PointAt } => candidate::NodeAabb = crate::spatial::rules::node_at_its_point;
    /// `aabb.members`.
    Members { Imap3IntoImap5 } => candidate::Members = crate::spatial::rules::imap_3_into_imap_5;
    /// `aabb.degenerate`.
    Degenerate { BelowHalf } => candidate::Degenerate = crate::spatial::rules::degenerate_below_half;
    /// `aabb.arithmetic`.
    Arithmetic { Double } => candidate::Arithmetic = crate::spatial::rules::double_precision;
    /// `spamap.branch.walk`: the walk over a Branch_Owner's members.
    BranchWalk { TailFirstThenHead } => candidate::BranchWalk = crate::spatial::rules::walk_tail_first_then_the_head;
    /// `spamap.branch.member_box`: a member's k = 0 box and its two endpoints.
    BranchMemberBox { MbxcomOrPointBox } => candidate::BranchMemberBox = crate::spatial::rules::member_box_from_catalogue;
    /// `spamap.branch.tube_spec`: the type, diameter, offset and second section size a tube spec takes.
    BranchTubeSpec { ByMgtube } => candidate::BranchTubeSpec = crate::spatial::rules::tube_spec_from_the_catalogue;
    /// `spamap.branch.tube_box`: a k = 1 entry's box from the segment ends and the spec.
    BranchTubeBox { ByMbxcy2AndMbxduc } => candidate::BranchTubeBox = crate::spatial::rules::tube_box_by_the_two_routines;
    /// `spamap.branch.tube_condition`: the conjunction that makes a segment hold.
    BranchTubeCondition { ByMpbxbrConjunction } => candidate::BranchTubeCondition = crate::spatial::rules::segment_holds_by_the_conjunction;
    /// `spamap.branch.connect`: LIMPOK's test that two endpoints connect.
    BranchConnect { ByLimpok } => candidate::BranchConnect = crate::spatial::rules::connects_by_limpoks_quantities;
    /// `spamap.branch.atta_break`: the ATTA break condition.
    BranchAttaBreak { BySpkbrk } => candidate::BranchAttaBreak = crate::spatial::rules::atta_breaks_by_its_spkbrk;
    /// `spamap.branch.flags`: the source of each Spatial_Flags bit.
    BranchFlags { ByThreeBits } => candidate::BranchFlags = crate::spatial::rules::flags_by_the_three_bits;
    /// `spamap.branch.hngt_variants`: the attributes of the five HNGT nouns.
    BranchHngtVariants { ByOwnerNoun } => candidate::BranchHngtVariants = crate::spatial::rules::hngt_attributes_by_owner_noun;
}

/// `spamap.table_shape`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableShape {
    /// Page type 5, name hash 230902453, level, a 4-word key
    /// `[Key0, refno word0, refno word1, k]` and a 7-word leaf value; an
    /// internal slot is a key and the child's `(pgno, extno)`.
    KeyedTable,
}

/// `spamap.table_header_rest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableHeaderRest {
    /// Words 3 to 5 of every page, leaf or internal: key width 4, value width
    /// 7, and 1; word 6 the free words, page words − 7 on a new root.
    KeyWidthValueWidthOne,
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
    /// The element is queued and `mapboxlib/MPBOX` recomputes its whole subtree,
    /// stopping below where [`crate::spatial::rules::mpbox_walks_below`] says no.
    WholeSubtree,
}

/// `spamap.delete_residue`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteResidue {
    /// The deleting session's table keeps no entry of the deleted element nor
    /// of any element below it.
    NoneLeft,
}

/// `spamap.record_item.<NOUN>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordItem {
    /// Every noun: the record's type 14 `SPAMAP` attribute holds the Key0 of
    /// each of the element's entries at index k, 0x80000001 in a slot no
    /// entry holds.
    Key0ByK,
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
    /// [`branch_recompute_row`]: the 9 confirmed `Branch_Recompute_Rows`.
    ByMlsaddAndVdempr,
}

macro_rules! slot_ty {
    ($ImplTy:ty, $CandTy:ty) => {
        Slot<$ImplTy, $CandTy>
    };
    ($ImplTy:ty) => {
        Slot<$ImplTy>
    };
}

macro_rules! define_candidate_pick {
    (@acc [ $($out:tt)* ]) => {
        /// Which candidate each rule takes in [`RuleSet::override_with`] or
        /// [`RuleSet::candidates_alone`]; `None` leaves the rule untouched.
        /// `src/spatial/candidates.rs` has the candidates and a pick of them.
        #[doc(hidden)]
        #[non_exhaustive]
        #[derive(Debug, Clone, Copy, Default)]
        pub struct CandidatePick {
            $($out)*
        }
    };
    (@acc [ $($out:tt)* ] ($field:ident, $CandTy:ty) $($rest:tt)*) => {
        define_candidate_pick!(@acc [ $($out)* pub $field: Option<$CandTy>, ] $($rest)*);
    };
    (@acc [ $($out:tt)* ] ($field:ident) $($rest:tt)*) => {
        define_candidate_pick!(@acc [ $($out)* ] $($rest)*);
    };
}

macro_rules! fill_picked_slots {
    ($set:ident, $pick:ident, $overwrite:ident, ) => {};
    ($set:ident, $pick:ident, $overwrite:ident, ($field:ident, $CandTy:ty) $($rest:tt)*) => {
        if let Some(cand) = $pick.$field {
            if $overwrite || matches!($set.$field, Slot::Pending) {
                $set.$field = Slot::Candidate(cand);
            }
        }
        fill_picked_slots!($set, $pick, $overwrite, $($rest)*);
    };
    ($set:ident, $pick:ident, $overwrite:ident, ($field:ident) $($rest:tt)*) => {
        fill_picked_slots!($set, $pick, $overwrite, $($rest)*);
    };
}

macro_rules! define_rule_registry {
    ($(
        (
            $Variant:ident,
            $field:ident,
            $ImplTy:ty => $InitVariant:ident
            $(, cand: $CandTy:ty)?
        ) => ($name:expr, $governs:expr, $evidence:expr)
    ),* $(,)?) => {
        /// One row of the design's rule table. A family named per noun
        /// (`spamap.recompute.<NOUN>`, `spamap.record_item.<NOUN>`) is one id until
        /// its evidence names the nouns.
        #[non_exhaustive]
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
        pub enum RuleId {
            $( $Variant, )*
        }

        impl RuleId {
            pub const ALL: [RuleId; 47] = [
                $( RuleId::$Variant, )*
            ];

            /// The rule's name, as error reasons and Evidence_Docs spell it.
            pub fn name(self) -> &'static str {
                rule(self).name
            }
        }

        /// Every rule, in the design's order.
        pub const RULES: &[Rule] = &[
            $(
                Rule {
                    id: RuleId::$Variant,
                    name: $name,
                    governs: $governs,
                    status: confirmed($evidence),
                },
            )*
        ];

        /// One implementation slot per rule.
        #[derive(Debug, Clone, Copy)]
        pub struct RuleSet {
            $( pub(crate) $field: slot_ty!($ImplTy $(, $CandTy)?), )*
        }

        /// What the evidence has confirmed.
        const CONFIRMED: RuleSet = RuleSet {
            $( $field: Slot::Confirmed(<$ImplTy>::$InitVariant), )*
        };

        static CONFIRMED_SET: RuleSet = CONFIRMED;

        const NOTHING_CONFIRMED: RuleSet = RuleSet {
            $( $field: Slot::Pending, )*
        };

        define_candidate_pick!(@acc [] $( ($field $(, $CandTy)?) )* );

        impl RuleSet {
            /// Whether `id`'s slot is pending, confirmed or a candidate in this set.
            pub const fn state(&self, id: RuleId) -> SlotState {
                match id {
                    $( RuleId::$Variant => self.$field.state(), )*
                }
            }

            fn fill_slots(mut set: RuleSet, pick: &CandidatePick, overwrite_confirmed: bool) -> RuleSet {
                fill_picked_slots!(set, pick, overwrite_confirmed, $( ($field $(, $CandTy)?) )*);
                set
            }
        }
    };
}

define_rule_registry! {
    (SpamapTableShape, table_shape, TableShape => KeyedTable)
        => ("spamap.table_shape", "page type, name hash, key width 4, leaf value width 7 and internal slots of a SPAMAP page", "docs/evidence/2026-10-03-spamap-encoding.md#spamap.table_shape"),
    (SpamapTableHeaderRest, table_header_rest, TableHeaderRest => KeyWidthValueWidthOne)
        => ("spamap.table_header_rest", "the other header words of a new table's pages and of internal pages", "docs/evidence/2026-10-03-spamap-encoding.md#spamap.table_header_rest"),
    (SpamapWordSign, word_sign, WordSign => SignedWithinDatum, cand: candidate::WordSign)
        => ("spamap.word_sign", "whether key and value words are signed, how keys compare, Key0's width and overflow", "docs/evidence/2026-10-03-spamap-encoding.md#spamap.word_sign"),
    (SpamapRounding, rounding, Rounding => HalfAwayFromZero, cand: candidate::Rounding)
        => ("spamap.rounding", "how min and max round when millimetres become 0.1 mm", "docs/evidence/2026-10-03-spamap-encoding.md#spamap.rounding"),
    (SpamapKey0, key0, Key0 => Mapky2, cand: candidate::Key0)
        => ("spamap.key0", "Key0 = N * 10^8 + the short axis' min, N = 6 * axis order + bucket", "docs/evidence/2026-10-03-spamap-encoding.md#spamap.key0"),
    (SpamapShortAxis, short_axis, ShortAxis => LastOfTies, cand: candidate::ShortAxis)
        => ("spamap.short_axis", "whether the short axis is judged in mm or 0.1 mm, and which axis a tie takes", "docs/evidence/2026-10-03-spamap-encoding.md#spamap.short_axis"),
    (SpamapZeroExtent, zero_extent, ZeroExtent => ByBucketRule, cand: candidate::ZeroExtent)
        => ("spamap.zero_extent", "a short axis of extent 0", "docs/evidence/2026-10-03-spamap-encoding.md#spamap.zero_extent"),
    (SpamapBucket, bucket, Bucket => Mapkey, cand: candidate::Bucket)
        => ("spamap.bucket", "how buckets divide, which side a boundary falls on, values beyond the corpus' range", "docs/evidence/2026-10-03-spamap-encoding.md#spamap.bucket"),
    (SpamapEntriesK, entries_k, EntriesK => ByMpbox, cand: candidate::EntriesK)
        => ("spamap.entries_k", "how many entries an element has, what k means, where a k >= 1 entry's value words come from", "docs/evidence/2026-10-03-spamap-branch-entries.md#spamap.entries_k"),
    (SpamapFlags, flags, Flags => ByMpbox, cand: candidate::Flags)
        => ("spamap.flags", "the meaning of each Spatial_Flags bit", "docs/evidence/2026-10-03-spamap-flags.md#spamap.flags"),
    (SpamapCoverage, coverage, Coverage => ByImap, cand: candidate::Coverage)
        => ("spamap.coverage", "whether E3D gives an element entries once it has a box: yes, no or unsaid, from its noun's IMAP, its owner's for IMAP 7, and its catalogue for the box type 1 nouns", "docs/evidence/2026-10-03-spamap-coverage.md#spamap.coverage"),
    (SpamapRecompute, recompute, Recompute => ByDchc)
        => ("spamap.recompute.<NOUN>", "which own attributes, and member order, make E3D recompute an element's entries", "docs/evidence/2026-10-03-spamap-recompute.md#spamap.recompute.<NOUN>"),
    (SpamapDescendantsMove, descendants_move, DescendantRecompute => WholeSubtree)
        => ("spamap.descendants.move", "which levels of descendants are recomputed when an element changes owner", "docs/evidence/2026-10-03-spamap-recompute.md#spamap.descendants.move"),
    (SpamapDescendantsPos, descendants_pos, DescendantRecompute => WholeSubtree)
        => ("spamap.descendants.pos", "which levels of descendants are recomputed when an element's POS changes", "docs/evidence/2026-10-03-spamap-recompute.md#spamap.descendants.pos"),
    (SpamapDescendantsOri, descendants_ori, DescendantRecompute => WholeSubtree)
        => ("spamap.descendants.ori", "which levels of descendants are recomputed when an element's ORI changes", "docs/evidence/2026-10-03-spamap-recompute.md#spamap.descendants.ori"),
    (SpamapDeleteResidue, delete_residue, DeleteResidue => NoneLeft)
        => ("spamap.delete_residue", "whether a deleted element's descendants keep entries (the write side deletes them either way)", "docs/evidence/2026-10-03-spamap-recompute.md#spamap.delete_residue"),
    (SpamapRecordItem, record_item, RecordItem => Key0ByK)
        => ("spamap.record_item.<NOUN>", "whether E3D_Core writes SPAMAP_Record_Item into the element record, and its layout", "docs/evidence/2026-10-03-spamap-record-item.md#spamap.record_item.<NOUN>"),
    (AabbOriForm, ori_form, OriForm => Gtori1, cand: candidate::OriForm)
        => ("aabb.ori_form", "how ORI is stored", "docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.ori_form"),
    (AabbCompose, compose, Compose => FromTheElementUp, cand: candidate::Compose)
        => ("aabb.compose", "the order poses compose in, and which owner nouns take part", "docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.compose"),
    (AabbBox, box_aabb, BoxAabb => Mbxbox, cand: candidate::BoxAabb)
        => ("aabb.box", "how a BOX's or an NBOX's bounding box follows from XLEN / YLEN / ZLEN", "docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.box"),
    (AabbCyli, cyli_aabb, CyliAabb => EndCircles, cand: candidate::CyliAabb)
        => ("aabb.cyli", "how a CYLI's or an NCYL's bounding box follows from DIAM / HEIG", "docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.cyli"),
    (AabbCone, cone_aabb, ConeAabb => EndCircles, cand: candidate::ConeAabb)
        => ("aabb.cone", "how an NCON's bounding box follows from HEIG / DTOP / DBOT", "docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.cone"),
    (AabbPyramid, pyramid_aabb, PyramidAabb => Corners, cand: candidate::PyramidAabb)
        => ("aabb.pyramid", "how an NPYR's bounding box follows from XTOP / YTOP / XBOT / YBOT / HEIG / XOFF / YOFF", "docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.pyramid"),
    (AabbMembers, members, Members => Imap3IntoImap5, cand: candidate::Members)
        => ("aabb.members", "which members' boxes an element's box takes in, and in which frame", "docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.members"),
    (AabbDegenerate, degenerate, Degenerate => BelowHalf, cand: candidate::Degenerate)
        => ("aabb.degenerate", "a size below 0.5 mm", "docs/evidence/2026-10-03-spamap-aabb.md#aabb.degenerate"),
    (AabbArithmetic, arithmetic, Arithmetic => Double, cand: candidate::Arithmetic)
        => ("aabb.arithmetic", "the precision of the arithmetic, and the criterion used where it cannot be reproduced exactly", "docs/evidence/2026-10-03-spamap-aabb-members.md#aabb.arithmetic"),
    (AllocCounterSemantics, counter_semantics, CounterSemantics => NextAvailable)
        => ("alloc.counter_semantics", "what page 1's per-extent counter says about the next word1 (Counter_Semantics)", "docs/evidence/2026-10-05-allocation-counter-index.md#alloc.counter_semantics"),
    (AllocIndexOrder, index_order, IndexOrder => NonnegativeLexicographic)
        => ("alloc.index_order", "whether index keys sort by (word0, word1), and how they compare", "docs/evidence/2026-10-05-allocation-counter-index.md#alloc.index_order"),
    (BucketCollision, bucket_collision, BucketCollision => HistoricalReuse)
        => ("bucket.collision", "whether E3D hands out a word1 e3d-io has already used", "docs/evidence/2026-10-05-s6b-bucket-evidence.md#bucket.collision"),
    (BucketPersist, bucket_persist, BucketPersist => InPlace)
        => ("bucket.persist", "how page 1 reaches the disk: copied on write and pointed to by page 0, or rewritten in place", "docs/evidence/2026-10-05-s6b-bucket-evidence.md#bucket.persist"),
    (SpamapBranchWalk, branch_walk, BranchWalk => TailFirstThenHead, cand: candidate::BranchWalk)
        => ("spamap.branch.walk", "how MPBXBR walks a Branch_Owner's members, writes and deletes each entry, and which head points an empty member list leaves", "docs/evidence/2026-11-04-spamap-branch-walk.md#spamap.branch.walk"),
    (SpamapBranchMemberBox, branch_member_box, BranchMemberBox => MbxcomOrPointBox, cand: candidate::BranchMemberBox)
        => ("spamap.branch.member_box", "a member's k = 0 box, which two P_Points a segment takes, and the catalogue hops that reach them", "docs/evidence/2026-11-04-spamap-branch-member.md#spamap.branch.member_box"),
    (SpamapBranchTubeSpec, branch_tube_spec, BranchTubeSpec => ByMgtube, cand: candidate::BranchTubeSpec)
        => ("spamap.branch.tube_spec", "the type, diameter, offset and second section size a tube spec takes, and where each comes from", "docs/evidence/2026-11-04-spamap-branch-member.md#spamap.branch.tube_spec"),
    (SpamapBranchTubeBox, branch_tube_box, BranchTubeBox => ByMbxcy2AndMbxduc, cand: candidate::BranchTubeBox)
        => ("spamap.branch.tube_box", "how a Tube_Entry's and a Head_Entry's box follows from the segment ends and the tube spec", "docs/evidence/2026-11-04-spamap-branch-tube.md#spamap.branch.tube_box"),
    (SpamapBranchTubeCondition, branch_tube_condition, BranchTubeCondition => ByMpbxbrConjunction, cand: candidate::BranchTubeCondition)
        => ("spamap.branch.tube_condition", "the full conjunction that makes a segment hold, and the head condition", "docs/evidence/2026-11-04-spamap-branch-walk.md#spamap.branch.tube_condition"),
    (SpamapBranchConnect, branch_connect, BranchConnect => ByLimpok, cand: candidate::BranchConnect)
        => ("spamap.branch.connect", "LIMPOK's test that two endpoints connect: quantities, thresholds, operators, and the and / or structure", "docs/evidence/2026-11-04-spamap-branch-tube.md#spamap.branch.connect"),
    (SpamapBranchAttaBreak, branch_atta_break, BranchAttaBreak => BySpkbrk, cand: candidate::BranchAttaBreak)
        => ("spamap.branch.atta_break", "the ATTA break condition, and what a non-break ATTA does to the previous point", "docs/evidence/2026-11-04-spamap-branch-walk.md#spamap.branch.atta_break"),
    (SpamapBranchFlags, branch_flags, BranchFlags => ByThreeBits, cand: candidate::BranchFlags)
        => ("spamap.branch.flags", "where each Spatial_Flags bit of a branch entry comes from", "docs/evidence/2026-11-04-spamap-branch-member.md#spamap.branch.flags"),
    (SpamapBranchHngtVariants, branch_hngt_variants, BranchHngtVariants => ByOwnerNoun, cand: candidate::BranchHngtVariants)
        => ("spamap.branch.hngt_variants", "the head, tail and spec attributes of BRAN, HANG, LUG, SUPC and TRUNNI", "docs/evidence/2026-11-04-spamap-branch-walk.md#spamap.branch.hngt_variants"),
    (SpamapBranchQueue, branch_queue, BranchQueue => ByMpbxbrAndMbxpar)
        => ("spamap.branch.queue", "which member's which entry a queue-mode pass rewrites", "docs/evidence/2026-11-04-spamap-branch-recompute.md#spamap.branch.queue"),
    (SpamapBranchRecompute, branch_recompute, BranchRecompute => ByMlsaddAndVdempr)
        => ("spamap.branch.recompute", "which change recomputes which entry kind, and over what scope", "docs/evidence/2026-11-04-spamap-branch-recompute.md#spamap.branch.recompute"),
    (AabbDish, dish_aabb, DishAabb => Mbxdsh, cand: candidate::DishAabb)
        => ("aabb.dish", "how a DISH's bounding box follows from HEIG / DIAM / RADI", "docs/evidence/2026-12-06-a7-primitive-aabb.md#aabb.dish"),
    (AabbSnout, snout_aabb, SnoutAabb => EndCircles, cand: candidate::SnoutAabb)
        => ("aabb.snout", "how a SNOU's bounding box follows from HEIG / XOFF / YOFF / DTOP / DBOT", "docs/evidence/2026-12-06-a7-primitive-aabb.md#aabb.snout"),
    (AabbTorus, torus_aabb, TorusAabb => Mbxtor, cand: candidate::TorusAabb)
        => ("aabb.torus", "how a CTOR's or an RTOR's bounding box follows from RINS / ROUT / ANGL / HEIG", "docs/evidence/2026-12-06-a7-primitive-aabb.md#aabb.torus"),
    (AabbUncatalogued, uncatalogued_aabb, UncataloguedAabb => PointAtOrigin, cand: candidate::UncataloguedAabb)
        => ("aabb.uncatalogued", "the box of a NOZZ whose catalogue MBXCMP cannot reach", "docs/evidence/2026-12-06-a7-primitive-aabb.md#aabb.uncatalogued"),
    (AabbSection, section_aabb, SectionAabb => TwoEnds, cand: candidate::SectionAabb)
        => ("aabb.section", "the box of a SCTN without a catalogue, from POSS / POSE", "docs/evidence/2026-12-06-a7-section-aabb.md#aabb.section"),
    (AabbNode, node_aabb, NodeAabb => PointAt, cand: candidate::NodeAabb)
        => ("aabb.node", "the box of a PNOD from NPOS, and of an SNOD from ZDIS on its SCTN", "docs/evidence/2026-12-06-a7-section-aabb.md#aabb.node"),
}

// A slot filled in the confirmed set belongs to a rule RULES calls confirmed,
// and the confirmed set holds no candidate.
const _: () = {
    let mut index = 0;
    while index < RULES.len() {
        let rule = &RULES[index];
        match CONFIRMED.state(rule.id) {
            SlotState::Pending => {}
            SlotState::Confirmed => {
                assert!(
                    rule.status.is_confirmed(),
                    "RuleSet::confirmed fills the slot of a rule RULES does not call confirmed"
                )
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

    /// The confirmed rules with every picked slot explicitly overridden by its
    /// candidate — for ablation tests and Codec_Check, never for writing.
    #[doc(hidden)]
    pub fn override_with(pick: &CandidatePick) -> RuleSet {
        Self::fill_slots(CONFIRMED, pick, true)
    }

    /// The picked candidates alone, every other slot pending, confirmed ones
    /// included — for a test that draws every rule (Property 6), never for
    /// writing.
    #[doc(hidden)]
    pub fn candidates_alone(pick: &CandidatePick) -> RuleSet {
        Self::fill_slots(NOTHING_CONFIRMED, pick, false)
    }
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
/// have their entries recomputed (`spamap.descendants.{move,pos,ori}`).
pub fn descendants_included(_kind: DescendantKind, _depth: u32) -> bool {
    const {
        assert!(matches!(
            (CONFIRMED.descendants_move, CONFIRMED.descendants_pos, CONFIRMED.descendants_ori),
            (
                Slot::Confirmed(DescendantRecompute::WholeSubtree),
                Slot::Confirmed(DescendantRecompute::WholeSubtree),
                Slot::Confirmed(DescendantRecompute::WholeSubtree),
            )
        ));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_id_has_exactly_one_row() {
        assert_eq!(RULES.len(), RuleId::ALL.len());
        for id in RuleId::ALL {
            assert_eq!(
                RULES.iter().filter(|rule| rule.id == id).count(),
                1,
                "{id:?}"
            );
        }
    }

    #[test]
    fn the_confirmed_set_fills_exactly_the_rules_confirmed_by_evidence() {
        for id in RuleId::ALL {
            let filled = RuleSet::confirmed().state(id) == SlotState::Confirmed;
            assert_eq!(filled, rule(id).status.is_confirmed(), "{}", id.name());
            assert_ne!(
                RuleSet::confirmed().state(id),
                SlotState::Candidate,
                "{}",
                id.name()
            );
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
        assert_eq!(recompute_row(bx, 0x7FFF_FFFF), Trigger::Unconfirmed);
        assert_eq!(recompute_row(hash("EQUI"), hash("POS")), Trigger::Triggers);
        assert_eq!(recompute_row(0, 0), Trigger::Unconfirmed);
        assert_eq!(member_order_row(bx), Trigger::Triggers);
        for kind in [DescendantKind::Move, DescendantKind::Pos, DescendantKind::Ori] {
            assert!((1..=4).all(|depth| descendants_included(kind, depth)));
        }
        assert!(mpbox_walks_below(hash("SUBE")));
        assert!(!mpbox_walks_below(0));
        assert!(!mpbox_walks_below(hash("BRAN")));
        assert!(!mpbox_walks_below(hash("HANG")));
    }

    #[test]
    fn every_branch_recompute_row_falls_back_to_the_whole_tree_while_unconfirmed() {
        for id in [RuleId::SpamapBranchRecompute, RuleId::SpamapBranchQueue] {
            assert_eq!(
                NOTHING_CONFIRMED.state(id),
                SlotState::Pending,
                "{}",
                id.name()
            );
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
        let local_tube = (
            Trigger::Triggers,
            vec![Scope::Itself, Scope::HeadwardNeighbour],
        );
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

    #[test]
    fn override_with_replaces_confirmed_slots_while_leaving_unpicked_confirmed() {
        let pick = CandidatePick {
            rounding: Some(crate::spatial::candidates::round_to_nearest),
            bucket: Some(crate::spatial::candidates::bucket_by_extent),
            ..CandidatePick::default()
        };
        let overridden = RuleSet::override_with(&pick);
        assert_eq!(overridden.state(RuleId::SpamapRounding), SlotState::Candidate);
        assert_eq!(overridden.state(RuleId::SpamapBucket), SlotState::Candidate);
        assert_eq!(overridden.state(RuleId::SpamapKey0), SlotState::Confirmed);
        assert_eq!(
            overridden.state(RuleId::SpamapBranchWalk),
            SlotState::Confirmed
        );
    }
}
