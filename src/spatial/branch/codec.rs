//! Branch_Codec: a whole Branch_Tree's SPAMAP entries, as `mapboxlib/MPBXBR`
//! @ `0x102FC293` writes them (`.kiro/specs/write-path-phase-4-branch-spamap`,
//! requirement 3).
//!
//! The codec is in two halves, and the split is what makes the entry count and
//! the k of each entry testable without a database:
//!
//! * [`BranchCodec::encode_tree`] reads — the tree's processing order and each
//!   element's segment from the reader's partial walk (`segments_partial`,
//!   crate-private), each member's k = 0 box from [`super::member_box`] — and
//!   turns them into [`ElementFacts`].
//! * [`BranchCodec::assemble`] is pure: from the facts alone it decides each
//!   element's disposition at each k and calls [`SpamapCodec::encode_box`].
//!   Requirements 3.1–3.3 and 3.11 live there, so Property 6 and 8 need no
//!   catalogue.
//!
//! Three answers per element, never a partial one (requirement 3.8):
//! complete entries with the candidate rules that stood in, `NeedsUnconfirmed`
//! with every pending rule the element needs, or `MissingInput` naming what was
//! missing. A tree whose one element's catalogue is unreachable still answers
//! for the rest (requirement 3.9): the walk is the reader's partial one, which
//! answers per element, not `segments`, which refuses the whole call.
//!
//! Every entry goes through the phase-3 [`SpamapCodec::encode_box`], so the six
//! coordinate rules are the confirmed ones and there is no second encoder
//! (requirement 3.5).

use std::collections::BTreeMap;

use super::geometry::{BranchGeometry, MemberK0Snapshot, WalkedElement};
use super::member_box::{member_box, MemberBox as BoxAnswer};
use crate::spatial::rules::BranchCoverage;
use super::{BranchGeometryError, CatalogueUnreachable, EntryKind, PartialSegment};
use crate::core_rules::{RuleId, RuleSet};
use crate::index::SpamapEntry;
use crate::refno::RefNo;
use crate::spatial::aabb::ChainComposer;
use crate::spatial::branch::catalogue::CatalogueSource;
use crate::spatial::branch::{
    FlagInputs, MemberInputs, SegmentEnds, SegmentFailure,
};
use crate::spatial::codec::{CodecError, SpamapCodec};
use crate::spatial::{SpatialState, Walk, WorldAabb};

pub(crate) fn is_non_break_atta(state: &dyn SpatialState, refno: RefNo) -> bool {
    if state.noun(refno) != Some(e3d_attlib::db1_hash("ATTA")) {
        return false;
    }
    matches!(
        crate::spatial::rules::atta_breaks_by_its_spkbrk(refno, state),
        Ok(Some(false))
    )
}

fn is_component_catalogue_break(unreachable: &CatalogueUnreachable) -> bool {
    !matches!(unreachable.attr, "LSTU" | "LSRO" | "HSTU" | "HSRO")
}

fn is_non_tube_outcome(outcome: &Result<super::TubeSegment, BranchGeometryError>) -> bool {
    matches!(outcome, Ok(t) if matches!(t.holds, Err(SegmentFailure::NotTubeComponent)))
}

pub(crate) enum MemberBoxPolicy<'a> {
    Given(&'a dyn Fn(RefNo) -> Option<WorldAabb>),
    ForTargets {
        needs_k0: &'a dyn Fn(RefNo) -> bool,
        given: &'a dyn Fn(RefNo) -> Option<WorldAabb>,
        fallback: Option<&'a dyn Fn(RefNo) -> Option<WorldAabb>>,
    },
    FallbackWhenNeeded(&'a dyn Fn(RefNo) -> Option<WorldAabb>),
}

/// What happened to one entry of an element: written, or deleted.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KDisposition {
    Write(SpamapEntry),
    /// The entry must go: the segment does not hold (`MBXGO` with valid = 0).
    Remove,
}

/// Where an element's k = 0 box came from, for a report.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberBoxSource {
    /// The caller supplied it (requirement 7.3).
    Given,
    /// A [`super::member_box::MemberCase`] computed it; the name is the case's.
    BuiltIn(&'static str),
    /// `MBXPOI`: the member's world origin, with no extension (requirement 3.1).
    PointBox,
}

/// What a tree could not answer for one element.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchMissing {
    /// No catalogue is mounted (requirement 6.7).
    NoCatalogue,
    /// A catalogue reference does not resolve (requirement 3.9).
    Catalogue(CatalogueUnreachable),
    /// The member's k = 0 box has to come from the caller and did not
    /// (requirement 3.1, 7.11).
    MemberBoxNeeded,
    /// An input that is neither a catalogue break nor a member box: a formula
    /// the environment cannot work out, a state that cannot list its members.
    Unreadable(String),
}

/// One element of a tree, as the codec answers for it.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchElementOutcome {
    /// Every k the element carries has a disposition, and `relied_on` is the
    /// candidate rules that stood in (empty under `RuleSet::confirmed()`).
    Entries {
        by_k: BTreeMap<u32, KDisposition>,
        member_box: Option<MemberBoxSource>,
        relied_on: Vec<RuleId>,
    },
    /// The rules the element needs that are pending, in [`RuleId`] order.
    NeedsUnconfirmed(Vec<RuleId>),
    /// An input the element needs that nothing supplies.
    MissingInput(BranchMissing),
}

/// A tree's entries, element by element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchEncoded {
    pub owner: RefNo,
    /// `MPBXBR`'s processing order: the members from the last to the first,
    /// then the owner.
    pub order: Vec<RefNo>,
    pub elements: BTreeMap<RefNo, BranchElementOutcome>,
}

/// Why a tree could not be encoded at all.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BranchCodecError {
    #[error(transparent)]
    Geometry(#[from] BranchGeometryError),
    #[error(transparent)]
    Codec(#[from] CodecError),
}

/// What `facts` reads off one element: everything `assemble` decides from.
///
/// Public only so the property tests can build one without a database; nothing
/// outside this crate constructs it in production.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub struct ElementFacts {
    pub element: RefNo,
    pub kind: EntryKind,
    /// The member's k = 0 box answer; `None` for a Branch_Owner.
    pub member_box: Option<BoxAnswer>,
    /// Whether the segment holds; `None` when its inputs could not be read.
    pub holds: Option<Result<(), SegmentFailure>>,
    /// The k = 1 box in millimetres, when the segment holds.
    pub segment_box_mm: Option<[f64; 6]>,
    /// The k = 0 entry's Spatial_Flags.
    pub member_flags: u32,
    /// The k = 1 entry's Spatial_Flags.
    pub segment_flags: u32,
    /// A missing input that takes the whole element out.
    pub missing: Option<BranchMissing>,
    /// The rules the element needs that are pending.
    pub needs_unconfirmed: Vec<RuleId>,
    /// The candidate rules that stood in, in [`RuleId`] order.
    pub relied_on: Vec<RuleId>,
}

/// The read side of a Branch_Tree's entries.
pub struct BranchCodec<'r> {
    rules: &'r RuleSet,
    geometry: BranchGeometry<'r>,
    codec: SpamapCodec<'r>,
}

impl std::fmt::Debug for BranchCodec<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BranchCodec")
            .field("geometry", &self.geometry)
            .finish_non_exhaustive()
    }
}

impl<'r> BranchCodec<'r> {
    pub fn new(
        rules: &'r RuleSet,
        catalogue: &'r CatalogueSource,
        composer: &'r ChainComposer<'r>,
    ) -> Self {
        Self {
            rules,
            geometry: BranchGeometry::new(rules, catalogue, composer),
            codec: SpamapCodec::new(rules),
        }
    }

    /// The same codec with the template provider its design side needs; see
    /// [`BranchGeometry::with_templates`].
    pub fn with_templates(
        mut self,
        templates: &'r std::cell::RefCell<crate::record::template::TemplateProvider>,
    ) -> Self {
        self.geometry = self.geometry.with_templates(templates);
        self
    }

    pub(crate) fn with_shared_templates(
        mut self,
        templates: &'r dyn super::design_host::TemplateAccess,
    ) -> Self {
        self.geometry = self.geometry.with_shared_templates(templates);
        self
    }

    /// Whether `owner`'s `Head_Entry` (`k = 1`) holds, for [`crate::spatial::rules::coverage_with_branches`].
    ///
    /// Unlike [`Self::encode_tree`], this asks only whether the head segment
    /// holds (requirement 3.7, 4.5), so it does not consult `spamap.branch.flags`
    /// or caller-supplied member boxes.
    pub(crate) fn head_coverage(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
    ) -> Result<BranchCoverage, CodecError> {
        let partial = match self.geometry.segments_partial(state, owner) {
            Ok(partial) => partial,
            Err(BranchGeometryError::Undecodable(error)) => {
                return Err(CodecError::Undecodable(error))
            }
            Err(BranchGeometryError::Catalogue(unreachable)) => {
                return Ok(BranchCoverage::Unreachable(unreachable))
            }
            Err(_) => return Ok(BranchCoverage::Missing("the tree cannot be walked")),
        };
        let order: Vec<RefNo> = partial.iter().map(|segment| segment.element).collect();
        let walk_pending = self.walk_rule_disagrees(state, owner, &order);
        Ok(Self::head_coverage_from_partial(&partial, walk_pending))
    }

    fn head_coverage_from_partial(
        partial: &[PartialSegment],
        walk_pending: bool,
    ) -> BranchCoverage {
        let Some(head) = partial.last() else {
            return BranchCoverage::Missing("the tree cannot be walked");
        };
        if let Err(BranchGeometryError::Catalogue(unreachable)) = &head.outcome {
            return BranchCoverage::Unreachable(unreachable.clone());
        }
        // Requirement 3.9: if the headward-most tube-component member (skipping
        // non-break ATTAs) broke on a non-spec catalogue reference, its leave/arrive
        // P_Point is missing and propagates one hop to `owner`'s Head_Entry.
        if let Some(prev_member) = partial[..partial.len().saturating_sub(1)]
            .iter()
            .rev()
            .find(|seg| !is_non_tube_outcome(&seg.outcome))
        {
            if let Err(BranchGeometryError::Catalogue(unreachable)) = &prev_member.outcome {
                if is_component_catalogue_break(unreachable) {
                    return BranchCoverage::Unreachable(unreachable.clone());
                }
            }
        }
        match &head.outcome {
            Ok(tube) => {
                if walk_pending {
                    BranchCoverage::Waiting(vec![RuleId::SpamapBranchWalk])
                } else {
                    BranchCoverage::Gives(tube.holds.is_ok())
                }
            }
            Err(BranchGeometryError::NeedsUnconfirmed(ids)) => {
                let mut ids = ids.clone();
                if walk_pending {
                    ids.push(RuleId::SpamapBranchWalk);
                    ids.sort();
                    ids.dedup();
                }
                BranchCoverage::Waiting(ids)
            }
            Err(BranchGeometryError::Catalogue(unreachable)) => {
                BranchCoverage::Unreachable(unreachable.clone())
            }
            Err(_) => BranchCoverage::Missing("an input cannot be read"),
        }
    }

    /// A whole Branch_Tree's entries. `given` is the caller's box per member.
    ///
    /// The tree is walked once (`segments_partial_cached`), so one element whose
    /// catalogue is unreachable leaves the rest answered (requirement 3.9).
    pub fn encode_tree(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
        given: &dyn Fn(RefNo) -> Option<WorldAabb>,
    ) -> Result<BranchEncoded, BranchCodecError> {
        self.encode_tree_with(state, owner, MemberBoxPolicy::Given(given))
    }

    pub(crate) fn encode_tree_with(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
        policy: MemberBoxPolicy<'_>,
    ) -> Result<BranchEncoded, BranchCodecError> {
        self.encode_tree_and_coverage_with(state, owner, policy)
            .map(|(encoded, _)| encoded)
    }

    /// Single-walk evaluation producing both [`BranchEncoded`] and head
    /// [`BranchCoverage`] without walking the branch tree or resolving
    /// member frames/catalogue specs more than once.
    pub(crate) fn encode_tree_and_coverage_with(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
        policy: MemberBoxPolicy<'_>,
    ) -> Result<(BranchEncoded, BranchCoverage), BranchCodecError> {
        let need_k0_fn = |element: RefNo| match &policy {
            MemberBoxPolicy::ForTargets { needs_k0, .. } => needs_k0(element),
            _ => true,
        };
        let walked = self.geometry.walk_tree_with_k0(state, owner, &need_k0_fn)?;
        let segments: Vec<&PartialSegment> = walked.iter().map(|item| &item.segment).collect();
        let order: Vec<RefNo> = segments.iter().map(|segment| segment.element).collect();
        let walk_pending = self.walk_rule_disagrees(state, owner, &order);
        let coverage = Self::head_coverage_from_partial(
            &segments.iter().copied().cloned().collect::<Vec<_>>(),
            walk_pending,
        );

        let mut facts = Vec::with_capacity(walked.len());
        let mut include_member_k0 = Vec::with_capacity(walked.len());
        let flags_enabled = crate::spatial::rules::flags_enabled(owner, state)
            .map_err(CodecError::Undecodable)?
            .unwrap_or(true);
        for item in &walked {
            let need_k0 = need_k0_fn(item.segment.element);
            let mut fact = self.element_facts_with(
                state,
                owner,
                flags_enabled,
                item,
                &policy,
            )?;
            if walk_pending {
                fact.needs_unconfirmed.push(RuleId::SpamapBranchWalk);
                fact.needs_unconfirmed.sort();
                fact.needs_unconfirmed.dedup();
            } else if self.walk_rule_relied() {
                fact.relied_on.push(RuleId::SpamapBranchWalk);
                fact.relied_on = Walk::sorted(fact.relied_on);
            }
            facts.push(fact);
            include_member_k0.push(need_k0);
        }
        Self::propagate_catalogue_breaks(&order, &mut facts);
        let mut elements = BTreeMap::new();
        for (fact, need_k0) in facts.iter().zip(include_member_k0) {
            elements.insert(fact.element, self.assemble_one(fact, need_k0)?);
        }
        Ok((
            BranchEncoded {
                owner,
                order,
                elements,
            },
            coverage,
        ))
    }

    /// Requirement 3.9: an element whose catalogue is unreachable takes with it
    /// the element that reads its `P_Point` as the previous point.
    ///
    /// `MPBXBR` walks tail first, and each segment is the member's `LEAV` point
    /// joined to the previous point, which the step before it advanced
    /// (`docs/evidence/2026-11-04-spamap-branch-walk.md`, `spamap.branch.walk`
    /// point 8). So a broken element's `P_Point` is read by exactly the element
    /// after it in `order` — one hop, never the whole rest of the tree. The
    /// broken element keeps its own, more specific, answer.
    fn propagate_catalogue_breaks(order: &[RefNo], facts: &mut [ElementFacts]) {
        let by_element: BTreeMap<RefNo, usize> = facts
            .iter()
            .enumerate()
            .map(|(index, fact)| (fact.element, index))
            .collect();
        let mut inherited: Vec<(usize, BranchMissing)> = Vec::new();
        for (position, element) in order.iter().enumerate() {
            let Some(&index) = by_element.get(element) else {
                continue;
            };
            let Some(BranchMissing::Catalogue(unreachable)) = facts[index].missing.as_ref() else {
                continue;
            };
            if !is_component_catalogue_break(unreachable)
                || matches!(facts[index].holds, Some(Err(SegmentFailure::NotTubeComponent)))
            {
                continue;
            }
            let heir = order[(position + 1)..]
                .iter()
                .filter_map(|next| by_element.get(next).copied())
                .find(|&i| i != index && !matches!(facts[i].holds, Some(Err(SegmentFailure::NotTubeComponent))));
            let Some(heir) = heir else {
                continue;
            };
            inherited.push((heir, BranchMissing::Catalogue(unreachable.clone())));
        }
        for (index, missing) in inherited {
            if !matches!(facts[index].missing, Some(BranchMissing::Catalogue(_))) {
                facts[index].missing = Some(missing);
            }
        }
    }

    /// Whether `spamap.branch.walk` refuses this tree: pending, or a candidate
    /// that names an order other than the one the reader walked.
    fn walk_rule_disagrees(&self, state: &dyn SpatialState, owner: RefNo, order: &[RefNo]) -> bool {
        let mut walk = Walk::default();
        let Some(function) = walk.take(RuleId::SpamapBranchWalk, &self.rules.branch_walk) else {
            return true;
        };
        match function(owner, state) {
            Ok(Some(plan)) => {
                let planned: Vec<RefNo> = plan.order.iter().map(|(element, _)| *element).collect();
                planned != order
            }
            // A candidate that does not cover the tree, or a state that cannot
            // list its members, is not an answer.
            Ok(None) | Err(_) => true,
        }
    }

    /// Whether `spamap.branch.walk` was answered by a candidate rather than the
    /// confirmed form, so a report can name it.
    fn walk_rule_relied(&self) -> bool {
        self.rules.state(RuleId::SpamapBranchWalk) == crate::core_rules::SlotState::Candidate
    }

    /// What one element's segment and box say, as [`ElementFacts`].
    fn element_facts_with(
        &self,
        state: &dyn SpatialState,
        _owner: RefNo,
        flags_enabled: bool,
        walked: &WalkedElement,
        policy: &MemberBoxPolicy<'_>,
    ) -> Result<ElementFacts, BranchCodecError> {
        let segment = &walked.segment;
        let mut walk = Walk::default();
        let mut facts = ElementFacts {
            element: segment.element,
            kind: segment.kind,
            member_box: None,
            holds: None,
            segment_box_mm: None,
            member_flags: 0,
            segment_flags: 0,
            missing: None,
            needs_unconfirmed: Vec::new(),
            relied_on: Vec::new(),
        };

        // The segment: its ends, spec and hold are the reader's, and a refusal
        // is one of the three answers rather than a short entry list.
        match &segment.outcome {
            Ok(tube) => {
                for id in super::BRANCH_SEGMENT_RULES
                    .iter()
                    .copied()
                    .filter(|id| *id != RuleId::SpamapBranchTubeBox)
                {
                    if self.rules.state(id) == crate::core_rules::SlotState::Candidate
                        && !walk.relied_on.contains(&id)
                    {
                        walk.relied_on.push(id);
                    }
                }
                facts.holds = Some(tube.holds);
                facts.segment_box_mm = self.segment_box(&mut walk, tube);
                if matches!(tube.holds, Ok(())) {
                    facts.segment_flags = self.flags(
                        &mut walk,
                        FlagInputs {
                            kind: tube.kind,
                            enabled: flags_enabled,
                            member_raw_flags: None,
                            member_point_box: false,
                            spec: tube.spec,
                        },
                    );
                }
            }
            Err(BranchGeometryError::NeedsUnconfirmed(ids)) => {
                if segment.kind != EntryKind::Head {
                    if let Some(Err(BranchGeometryError::Catalogue(unreachable))) =
                        walked.k0.as_ref().map(|k0: &MemberK0Snapshot| &k0.catalogue_reach)
                    {
                        facts.missing = Some(BranchMissing::Catalogue(unreachable.clone()));
                    }
                }
                facts.needs_unconfirmed.extend(ids.iter().copied());
            }
            Err(BranchGeometryError::Catalogue(unreachable)) => {
                facts.missing = Some(BranchMissing::Catalogue(unreachable.clone()));
            }
            Err(other) => {
                facts.missing = Some(BranchMissing::Unreadable(other.to_string()));
            }
        }

        // A member's k = 0 box, by the D1 order. The owner never has one.
        let skip_member_k0 = matches!(policy, MemberBoxPolicy::ForTargets { needs_k0, .. } if !needs_k0(segment.element));
        if segment.kind != EntryKind::Head && !skip_member_k0 {
            let k0 = walked
                .k0
                .as_ref()
                .expect("walk_tree_with_k0 populates k0 whenever need_k0 holds");
            let origin_mm = k0.origin_mm.as_ref().ok().copied().flatten();
            let (has_catalogue_box, catalogue_box_mm, raw_flags) = match &k0.catalogue_box {
                Ok(cat) => (cat.has_catalogue_box, cat.aabb_mm, Some(cat.flags)),
                Err(BranchGeometryError::Catalogue(unreachable)) => {
                    if facts.missing.is_none() {
                        facts.missing = Some(BranchMissing::Catalogue(unreachable.clone()));
                    }
                    (false, None, None)
                }
                Err(other) => {
                    if facts.missing.is_none() {
                        facts.missing = Some(BranchMissing::Unreadable(other.to_string()));
                    }
                    (false, None, None)
                }
            };
            let inputs = MemberInputs {
                member: segment.element,
                noun: state.noun(segment.element).unwrap_or(0),
                state,
                origin_mm,
                has_catalogue_box,
                catalogue_box_mm,
            };
            let given_box = match policy {
                MemberBoxPolicy::Given(f) | MemberBoxPolicy::ForTargets { given: f, .. } => {
                    f(segment.element)
                }
                MemberBoxPolicy::FallbackWhenNeeded(_) => None,
            };
            if self.rules.state(RuleId::SpamapBranchMemberBox)
                == crate::core_rules::SlotState::Candidate
                && !walk.relied_on.contains(&RuleId::SpamapBranchMemberBox)
            {
                walk.relied_on.push(RuleId::SpamapBranchMemberBox);
            }
            let answer = match (member_box(self.rules, &inputs, given_box.as_ref()), policy) {
                (BoxAnswer::NeedsCaller, MemberBoxPolicy::FallbackWhenNeeded(fallback)) => {
                    match fallback(segment.element) {
                        Some(aabb) => BoxAnswer::Given(aabb),
                        None => BoxAnswer::NeedsCaller,
                    }
                }
                (
                    BoxAnswer::NeedsCaller,
                    MemberBoxPolicy::ForTargets {
                        fallback: Some(fallback),
                        ..
                    },
                ) => match fallback(segment.element) {
                    Some(aabb) => BoxAnswer::Given(aabb),
                    None => BoxAnswer::NeedsCaller,
                },
                (other, _) => other,
            };
            match answer {
                BoxAnswer::NeedsCaller => {
                    if facts.missing.is_none() {
                        facts.missing = Some(BranchMissing::MemberBoxNeeded);
                    }
                }
                BoxAnswer::NeedsUnconfirmed(ids) => {
                    facts.needs_unconfirmed.extend(ids);
                }
                resolved => {
                    let member_point_box = matches!(resolved, BoxAnswer::PointBox(_));
                    facts.member_flags = self.flags(
                        &mut walk,
                        FlagInputs {
                            kind: EntryKind::Member,
                            enabled: flags_enabled,
                            member_raw_flags: raw_flags,
                            member_point_box,
                            spec: None,
                        },
                    );
                    facts.member_box = Some(resolved);
                }
            }
        }

        facts.needs_unconfirmed.extend(walk.pending.iter().copied());
        facts.needs_unconfirmed.sort();
        facts.needs_unconfirmed.dedup();
        facts.relied_on = Walk::sorted(walk.relied_on);
        Ok(facts)
    }

    /// A k = 1 box from the segment's ends and spec, through `tube_box`.
    fn segment_box(&self, walk: &mut Walk, tube: &super::TubeSegment) -> Option<[f64; 6]> {
        let ends = tube.ends_mm?;
        let spec = tube.spec?;
        let function = walk.take(RuleId::SpamapBranchTubeBox, &self.rules.branch_tube_box)?;
        match function(&SegmentEnds { ends_mm: ends }, &spec) {
            Some(box_mm) => Some(box_mm),
            None => {
                walk.need(RuleId::SpamapBranchTubeBox);
                None
            }
        }
    }

    /// An entry's Spatial_Flags, through `branch_flags`.
    fn flags(&self, walk: &mut Walk, inputs: FlagInputs) -> u32 {
        match walk.take(RuleId::SpamapBranchFlags, &self.rules.branch_flags) {
            Some(function) => match function(&inputs) {
                Some(flags) => flags,
                None => {
                    walk.need(RuleId::SpamapBranchFlags);
                    0
                }
            },
            None => 0,
        }
    }

    /// The entries from the facts alone: requirement 3.1–3.3, 3.11 and 3.8.
    ///
    /// Reads no state and no database, which is what makes Property 6 and 8
    /// testable from a made-up fact list.
    pub fn assemble(
        &self,
        facts: &[ElementFacts],
    ) -> Result<BTreeMap<RefNo, BranchElementOutcome>, BranchCodecError> {
        let mut out = BTreeMap::new();
        for fact in facts {
            out.insert(fact.element, self.assemble_one(fact, true)?);
        }
        Ok(out)
    }

    fn assemble_one(
        &self,
        fact: &ElementFacts,
        include_member_k0: bool,
    ) -> Result<BranchElementOutcome, BranchCodecError> {
        if let Some(missing) = &fact.missing {
            return Ok(BranchElementOutcome::MissingInput(missing.clone()));
        }
        if !fact.needs_unconfirmed.is_empty() {
            return Ok(BranchElementOutcome::NeedsUnconfirmed(
                fact.needs_unconfirmed.clone(),
            ));
        }

        let mut by_k: BTreeMap<u32, KDisposition> = BTreeMap::new();
        let mut member_box = None;

        if fact.kind != EntryKind::Head && include_member_k0 {
            // Every member has exactly one k = 0 entry, whether or not its box
            // was found (requirement 3.1).
            let aabb = match &fact.member_box {
                Some(BoxAnswer::Given(aabb)) => {
                    member_box = Some(MemberBoxSource::Given);
                    *aabb
                }
                Some(BoxAnswer::BuiltIn(aabb, name)) => {
                    member_box = Some(MemberBoxSource::BuiltIn(name));
                    *aabb
                }
                Some(BoxAnswer::PointBox(origin)) => {
                    member_box = Some(MemberBoxSource::PointBox);
                    WorldAabb::from_mm([
                        origin[0], origin[1], origin[2], origin[0], origin[1], origin[2],
                    ])
                    .expect("a point box is a box")
                }
                Some(BoxAnswer::NeedsCaller) | None => {
                    return Ok(BranchElementOutcome::MissingInput(
                        BranchMissing::MemberBoxNeeded,
                    ))
                }
                Some(BoxAnswer::NeedsUnconfirmed(ids)) => {
                    return Ok(BranchElementOutcome::NeedsUnconfirmed(ids.clone()))
                }
            };
            match self.encode(fact.element, 0, &aabb, fact.member_flags)? {
                Ok(entry) => {
                    by_k.insert(0, KDisposition::Write(entry));
                }
                Err(ids) => return Ok(BranchElementOutcome::NeedsUnconfirmed(ids)),
            }
        }

        // k = 1: written when the segment holds, removed otherwise.
        match &fact.holds {
            Some(Ok(())) => {
                let Some(box_mm) = fact.segment_box_mm else {
                    return Ok(BranchElementOutcome::MissingInput(
                        BranchMissing::Unreadable(
                            "the segment holds but its box is unknown".to_string(),
                        ),
                    ));
                };
                let aabb = WorldAabb::from_mm(box_mm).expect("a segment box is a box");
                match self.encode(fact.element, 1, &aabb, fact.segment_flags)? {
                    Ok(entry) => {
                        by_k.insert(1, KDisposition::Write(entry));
                    }
                    Err(ids) => return Ok(BranchElementOutcome::NeedsUnconfirmed(ids)),
                }
            }
            _ => {
                by_k.insert(1, KDisposition::Remove);
            }
        }

        Ok(BranchElementOutcome::Entries {
            by_k,
            member_box,
            relied_on: fact.relied_on.clone(),
        })
    }

    /// One entry through the phase-3 encoder; the inner `Err` names the
    /// pending rules its six coordinate steps need.
    fn encode(
        &self,
        refno: RefNo,
        k: u32,
        aabb: &WorldAabb,
        flags: u32,
    ) -> Result<Result<SpamapEntry, Vec<RuleId>>, BranchCodecError> {
        Ok(self.codec.encode_box(refno, k, aabb, flags)?)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::spatial::branch::TubeSpec;
    use crate::spatial::Axis;

    fn refno(word1: u32) -> RefNo {
        RefNo::new(24_384, word1)
    }

    /// A box inside what SPAMAP holds, on the 0.1 mm grid.
    fn any_box_mm() -> impl Strategy<Value = [f64; 6]> {
        (
            -5_000i64..5_000,
            -5_000i64..5_000,
            -5_000i64..5_000,
            0i64..1_000,
            0i64..1_000,
            0i64..1_000,
        )
            .prop_map(|(x, y, z, dx, dy, dz)| {
                let min = [x as f64 / 10.0, y as f64 / 10.0, z as f64 / 10.0];
                let max = [
                    min[0] + dx as f64 / 10.0,
                    min[1] + dy as f64 / 10.0,
                    min[2] + dz as f64 / 10.0,
                ];
                [min[0], min[1], min[2], max[0], max[1], max[2]]
            })
    }

    /// A member fact with every input present: the shape Property 6 draws from.
    fn member_fact(element: RefNo, holds: bool, member_box: BoxAnswer) -> ElementFacts {
        ElementFacts {
            element,
            kind: EntryKind::Tube,
            member_box: Some(member_box),
            holds: Some(if holds {
                Ok(())
            } else {
                Err(SegmentFailure::TooShort { distance2_mm2: 0.5 })
            }),
            segment_box_mm: Some([0.0, 0.0, 0.0, 10.0, 10.0, 10.0]),
            member_flags: 3,
            segment_flags: 2,
            missing: None,
            needs_unconfirmed: Vec::new(),
            relied_on: Vec::new(),
        }
    }

    fn owner_fact(element: RefNo, holds: bool) -> ElementFacts {
        ElementFacts {
            element,
            kind: EntryKind::Head,
            member_box: None,
            holds: Some(if holds {
                Ok(())
            } else {
                Err(SegmentFailure::NotConnected)
            }),
            segment_box_mm: Some([0.0, 0.0, 0.0, 20.0, 20.0, 20.0]),
            member_flags: 0,
            segment_flags: 6,
            missing: None,
            needs_unconfirmed: Vec::new(),
            relied_on: Vec::new(),
        }
    }

    /// The empty catalogue every property case shares.
    ///
    /// `assemble` reads neither the catalogue nor the composer, but
    /// `BranchCodec` still needs both, and opening the schema pack parses the
    /// attribute library. Doing that once per case under a 256-case run is what
    /// exhausted the machine's memory (mission rule: hoist the mount out of the
    /// case).
    fn empty_source() -> &'static crate::spatial::branch::catalogue::CatalogueSource {
        static SOURCE: std::sync::OnceLock<crate::spatial::branch::catalogue::CatalogueSource> =
            std::sync::OnceLock::new();
        SOURCE.get_or_init(|| {
            let schema = crate::schema::SchemaPack::open_version(
                crate::schema::bundled_schema_root(),
                "e3d31",
            )
            .expect("the shipped schema pack opens");
            crate::spatial::branch::catalogue::CatalogueSource::new(&schema)
                .expect("an empty source opens")
        })
    }

    fn a_codec<'r>(
        rules: &'r RuleSet,
        composer: &'r crate::spatial::aabb::ChainComposer<'r>,
    ) -> BranchCodec<'r> {
        BranchCodec::new(rules, empty_source(), composer)
    }

    // Feature: write-path-phase-4-branch-spamap, Property 6: Branch_Entries 的条数与 k
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn every_member_has_one_k0_and_k1_follows_the_segment(
            members in 0usize..=12,
            holds in proptest::collection::vec(any::<bool>(), 0..=12),
            head_holds in any::<bool>(),
            boxes in proptest::collection::vec(any_box_mm(), 0..=12),
        ) {
            let rules = RuleSet::confirmed();
            let composer = crate::spatial::aabb::ChainComposer::new(rules);
            let codec = a_codec(rules, &composer);
            let owner = refno(90_100);
            let mut facts = Vec::new();
            for index in 0..members {
                let element = refno(31_500 + index as u32);
                let box_mm = match boxes.get(index % boxes.len().max(1)) {
                    Some(box_mm) => *box_mm,
                    None => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                };
                let aabb = WorldAabb::from_mm(box_mm).expect("a box");
                let holds = holds.get(index).copied().unwrap_or(false);
                facts.push(member_fact(element, holds, BoxAnswer::Given(aabb)));
            }
            facts.push(owner_fact(owner, head_holds));

            let assembled = codec.assemble(&facts).expect("assemble answers");
            for fact in &facts {
                let outcome = assembled.get(&fact.element).expect("every element answered");
                let BranchElementOutcome::Entries { by_k, .. } = outcome else {
                    prop_assert!(false, "{:?} is not Entries: {outcome:?}", fact.element);
                    continue;
                };
                if fact.kind == EntryKind::Head {
                    // A Branch_Owner never has k = 0 (requirement 3.3).
                    prop_assert!(!by_k.contains_key(&0));
                } else {
                    // Exactly one k = 0, written whether or not the box was
                    // found (requirement 3.1).
                    prop_assert!(matches!(by_k.get(&0), Some(KDisposition::Write(_))));
                }
                let holds = matches!(fact.holds, Some(Ok(())));
                match by_k.get(&1) {
                    Some(KDisposition::Write(entry)) => {
                        prop_assert!(holds);
                        prop_assert_eq!(entry.k(), 1);
                    }
                    Some(KDisposition::Remove) => prop_assert!(!holds),
                    None => prop_assert!(false, "{:?} has no k = 1", fact.element),
                }
            }
        }
    }

    // Feature: write-path-phase-4-branch-spamap, Property 8: Branch_Codec 结果三分
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn every_element_is_exactly_one_of_entries_pending_or_missing(
            members in 0usize..=12,
            choice in proptest::collection::vec(0u8..3, 0..=12),
            rule in 0usize..9,
        ) {
            let rules = RuleSet::confirmed();
            let composer = crate::spatial::aabb::ChainComposer::new(rules);
            let codec = a_codec(rules, &composer);
            let mut facts = Vec::new();
            for index in 0..members {
                let element = refno(31_500 + index as u32);
                let mut fact = member_fact(element, true, BoxAnswer::Given(
                    WorldAabb::from_mm([0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).expect("a box"),
                ));
                match choice.get(index).copied().unwrap_or(0) {
                    0 => {}
                    1 => {
                        fact.needs_unconfirmed = vec![branch_rule(rule)];
                    }
                    _ => {
                        fact.missing = Some(BranchMissing::MemberBoxNeeded);
                    }
                }
                facts.push(fact);
            }
            let assembled = codec.assemble(&facts).expect("assemble answers");
            prop_assert_eq!(assembled.len(), facts.len());
            for fact in &facts {
                match assembled.get(&fact.element).expect("every element answered") {
                    BranchElementOutcome::Entries { by_k, .. } => {
                        prop_assert!(fact.needs_unconfirmed.is_empty() && fact.missing.is_none());
                        // Never a partial k set: a member has 0 and 1, an owner 1.
                        let expected = if fact.kind == EntryKind::Head { 1 } else { 2 };
                        prop_assert_eq!(by_k.len(), expected);
                    }
                    BranchElementOutcome::NeedsUnconfirmed(ids) => {
                        prop_assert!(!fact.needs_unconfirmed.is_empty());
                        prop_assert_eq!(ids, &fact.needs_unconfirmed);
                    }
                    BranchElementOutcome::MissingInput(_) => {
                        prop_assert!(fact.missing.is_some());
                    }
                }
            }
        }
    }

    // Feature: write-path-phase-4-branch-spamap, Property 9: 单个目录断点只
    // 影响它与用到它 P 点的邻元素
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn a_break_takes_its_element_and_one_neighbour(
            members in 1usize..=12,
            broken in 0usize..=12,
            holds in proptest::collection::vec(any::<bool>(), 0..=12),
        ) {
            use crate::spatial::branch::CatalogueBreak;

            let box_mm = WorldAabb::from_mm([0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).expect("a box");
            let owner = refno(90_100);
            let elements: Vec<RefNo> = (0..members).map(|index| refno(31_500 + index as u32)).collect();
            // `MPBXBR`'s order: members tail first, the owner last.
            let mut order: Vec<RefNo> = elements.iter().rev().copied().collect();
            order.push(owner);

            let mut facts: Vec<ElementFacts> = elements
                .iter()
                .enumerate()
                .map(|(index, element)| {
                    member_fact(*element, holds.get(index).copied().unwrap_or(false), BoxAnswer::Given(box_mm))
                })
                .collect();
            facts.push(owner_fact(owner, true));

            let at = broken.min(order.len() - 1);
            let target = order[at];
            let unreachable = CatalogueUnreachable {
                element: target,
                attr: "SPRE",
                value: RefNo::new(9_999, 1),
                cause: CatalogueBreak::NotMounted { dbno: 9_999 },
            };
            let index_of = |facts: &[ElementFacts], element: RefNo| {
                facts.iter().position(|fact| fact.element == element).expect("every element has a fact")
            };
            let before = {
                let rules = RuleSet::confirmed();
                let composer = crate::spatial::aabb::ChainComposer::new(rules);
            let codec = a_codec(rules, &composer);
                codec.assemble(&facts).expect("assemble answers")
            };
            let target_index = index_of(&facts, target);
            facts[target_index].missing = Some(BranchMissing::Catalogue(unreachable.clone()));

            let rules = RuleSet::confirmed();
            let composer = crate::spatial::aabb::ChainComposer::new(rules);
            let codec = a_codec(rules, &composer);
            let after = {
                let mut broken_facts = facts.clone();
                BranchCodec::propagate_catalogue_breaks(&order, &mut broken_facts);
                codec.assemble(&broken_facts).expect("assemble answers")
            };

            // The broken element and exactly the one after it in the order.
            let heir = order.get(at + 1).copied();
            for element in &order {
                let now = after.get(element).expect("every element answered");
                let was = before.get(element).expect("every element answered");
                let takes = *element == target || Some(*element) == heir;
                if takes {
                    prop_assert!(
                        matches!(now, BranchElementOutcome::MissingInput(BranchMissing::Catalogue(_))),
                        "{element} should be the same missing input, is {now:?}"
                    );
                } else {
                    prop_assert_eq!(now, was, "{} must be untouched", element);
                }
            }
        }
    }

    fn branch_rule(index: usize) -> RuleId {
        if index < 7 {
            super::super::BRANCH_SEGMENT_RULES[index]
        } else if index == 7 {
            RuleId::SpamapBranchFlags
        } else {
            super::super::BRANCH_SEGMENT_RULES[7]
        }
    }

    /// Requirement 3.1: a point box is the member's world origin on every axis.
    #[test]
    fn a_point_box_is_the_members_world_origin() {
        let rules = RuleSet::confirmed();
        let composer = crate::spatial::aabb::ChainComposer::new(rules);
        let codec = a_codec(rules, &composer);
        let element = refno(31_500);
        let origin = [1234.5, -678.9, 12.25];
        let facts = vec![member_fact(element, true, BoxAnswer::PointBox(origin))];
        let assembled = codec.assemble(&facts).expect("assemble answers");
        let BranchElementOutcome::Entries {
            by_k, member_box, ..
        } = assembled.get(&element).expect("answered")
        else {
            panic!("the member has entries");
        };
        assert_eq!(*member_box, Some(MemberBoxSource::PointBox));
        let Some(KDisposition::Write(entry)) = by_k.get(&0) else {
            panic!("k = 0 is written");
        };
        // The stored words are 0.1 mm; both corners are the same point.
        let words = entry.value;
        for axis in Axis::ALL {
            let index = axis as usize;
            assert_eq!(words[index], words[index + 3], "{axis} min and max differ");
        }
    }

    /// Requirement 3.11: an owner with no members is judged on its head alone.
    #[test]
    fn an_owner_with_no_members_has_only_its_head() {
        let rules = RuleSet::confirmed();
        let composer = crate::spatial::aabb::ChainComposer::new(rules);
        let codec = a_codec(rules, &composer);
        let owner = refno(90_100);
        let assembled = codec
            .assemble(&[owner_fact(owner, true)])
            .expect("assemble answers");
        let BranchElementOutcome::Entries { by_k, .. } = assembled.get(&owner).expect("answered")
        else {
            panic!("the owner has entries");
        };
        assert_eq!(by_k.keys().copied().collect::<Vec<_>>(), vec![1]);
        assert!(matches!(by_k.get(&1), Some(KDisposition::Write(_))));
    }

    /// Requirement 3.2: a segment that does not hold removes k = 1 and keeps
    /// k = 0.
    #[test]
    fn a_segment_that_does_not_hold_removes_only_k1() {
        let rules = RuleSet::confirmed();
        let composer = crate::spatial::aabb::ChainComposer::new(rules);
        let codec = a_codec(rules, &composer);
        let element = refno(31_500);
        let facts = vec![member_fact(
            element,
            false,
            BoxAnswer::Given(WorldAabb::from_mm([0.0; 6]).expect("a box")),
        )];
        let assembled = codec.assemble(&facts).expect("assemble answers");
        let BranchElementOutcome::Entries { by_k, .. } = assembled.get(&element).expect("answered")
        else {
            panic!("the member has entries");
        };
        assert!(matches!(by_k.get(&0), Some(KDisposition::Write(_))));
        assert_eq!(by_k.get(&1), Some(&KDisposition::Remove));
    }

    /// Requirement 3.1, 7.11: a member whose box must come from the caller and
    /// did not is `MissingInput`, not an entry with a guessed box.
    #[test]
    fn a_member_without_its_box_is_missing_input() {
        let rules = RuleSet::confirmed();
        let composer = crate::spatial::aabb::ChainComposer::new(rules);
        let codec = a_codec(rules, &composer);
        let element = refno(31_500);
        let mut fact = member_fact(
            element,
            true,
            BoxAnswer::Given(WorldAabb::from_mm([0.0; 6]).expect("a box")),
        );
        fact.member_box = Some(BoxAnswer::NeedsCaller);
        let assembled = codec.assemble(&[fact]).expect("assemble answers");
        assert_eq!(
            assembled.get(&element),
            Some(&BranchElementOutcome::MissingInput(
                BranchMissing::MemberBoxNeeded
            )),
        );
    }

    /// Requirement 3.8: a pending rule withholds the entry and names itself,
    /// rather than leaving a half-answered element.
    #[test]
    fn a_pending_rule_withholds_every_entry_of_the_element() {
        let rules = RuleSet::confirmed();
        let composer = crate::spatial::aabb::ChainComposer::new(rules);
        let codec = a_codec(rules, &composer);
        let element = refno(31_500);
        let mut fact = member_fact(
            element,
            true,
            BoxAnswer::Given(WorldAabb::from_mm([0.0; 6]).expect("a box")),
        );
        fact.needs_unconfirmed = vec![RuleId::SpamapBranchTubeCondition];
        let assembled = codec.assemble(&[fact]).expect("assemble answers");
        assert_eq!(
            assembled.get(&element),
            Some(&BranchElementOutcome::NeedsUnconfirmed(vec![
                RuleId::SpamapBranchTubeCondition
            ])),
        );
    }

    /// Requirement 3.9: a catalogue break takes the element and the one
    /// neighbour whose segment reads its P_Point as the "previous point", and
    /// leaves the rest of the tree alone. Property 9's one-hop scope, asserted
    /// here without a database so the propagation itself is pinned before the
    /// break-scope feature builds a real break.
    #[test]
    fn a_catalogue_break_takes_only_its_heir() {
        use crate::spatial::branch::CatalogueBreak;

        let broken = refno(31_500);
        let heir = refno(31_501);
        let owner = refno(90_100);
        let order = vec![broken, heir, owner];
        let box_mm = WorldAabb::from_mm([0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).expect("a box");
        let mut facts = vec![
            member_fact(broken, true, BoxAnswer::Given(box_mm)),
            member_fact(heir, true, BoxAnswer::Given(box_mm)),
            owner_fact(owner, true),
        ];
        facts[0].missing = Some(BranchMissing::Catalogue(CatalogueUnreachable {
            element: broken,
            attr: "SPRE",
            value: RefNo::new(9_999, 1),
            cause: CatalogueBreak::NotMounted { dbno: 9_999 },
        }));

        BranchCodec::propagate_catalogue_breaks(&order, &mut facts);

        assert!(
            matches!(facts[0].missing, Some(BranchMissing::Catalogue(_))),
            "the broken element keeps its own answer"
        );
        assert!(
            matches!(facts[1].missing, Some(BranchMissing::Catalogue(_))),
            "the neighbour that reads its P_Point is the same missing input"
        );
        assert!(
            facts[2].missing.is_none(),
            "one hop only: the next element reads a point that is not broken"
        );

        // The same break one element further along takes the owner instead.
        let mut facts = vec![
            member_fact(broken, true, BoxAnswer::Given(box_mm)),
            member_fact(heir, true, BoxAnswer::Given(box_mm)),
            owner_fact(owner, true),
        ];
        facts[1].missing = Some(BranchMissing::Catalogue(CatalogueUnreachable {
            element: heir,
            attr: "SPRE",
            value: RefNo::new(9_999, 1),
            cause: CatalogueBreak::NotMounted { dbno: 9_999 },
        }));
        BranchCodec::propagate_catalogue_breaks(&order, &mut facts);
        assert!(
            facts[0].missing.is_none(),
            "the element before it is untouched"
        );
        assert!(matches!(
            facts[2].missing,
            Some(BranchMissing::Catalogue(_))
        ));
    }

    /// Requirement 3.8: a candidate that does not cover the case is no rule at
    /// all, so the element waits on it rather than answering with an entry made
    /// from a box nothing worked out.
    #[test]
    fn a_candidate_that_does_not_cover_the_box_names_its_rule() {
        let pick = crate::spatial::candidates::pick();
        let rules = RuleSet::override_with(&pick);
        let composer = crate::spatial::aabb::ChainComposer::new(&rules);
        let codec = a_codec(&rules, &composer);
        let mut walk = Walk::default();
        let tube = crate::spatial::branch::TubeSegment {
            element: refno(31_500),
            kind: EntryKind::Tube,
            ends_mm: Some([[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0]]),
            // The candidate covers TUBE (631901) only; anything else is a case
            // it does not answer.
            spec: Some(TubeSpec {
                spec: refno(20_000),
                type_word: 1,
                diameter_mm: 50.0,
                flags: 0,
            }),
            holds: Ok(()),
        };
        assert_eq!(codec.segment_box(&mut walk, &tube), None);
        assert_eq!(walk.pending, vec![RuleId::SpamapBranchTubeBox]);
    }

    /// Requirement 3.8: a candidate that stood in is reported by name.
    #[test]
    fn the_candidates_that_stood_in_are_reported() {
        let rules = RuleSet::confirmed();
        let composer = crate::spatial::aabb::ChainComposer::new(rules);
        let codec = a_codec(rules, &composer);
        let element = refno(31_500);
        let mut fact = member_fact(
            element,
            true,
            BoxAnswer::Given(WorldAabb::from_mm([0.0; 6]).expect("a box")),
        );
        fact.relied_on = vec![RuleId::SpamapBranchWalk];
        let assembled = codec.assemble(&[fact]).expect("assemble answers");
        let BranchElementOutcome::Entries { relied_on, .. } =
            assembled.get(&element).expect("answered")
        else {
            panic!("the member has entries");
        };
        assert_eq!(relied_on, &vec![RuleId::SpamapBranchWalk]);
    }
}
