//! Branch_Geometry_Reader: a Branch_Member's P points and a Branch_Owner's
//! Tube_Segment sequence (`.kiro/specs/write-path-phase-4-branch-spamap`,
//! requirement 2).
//!
//! Two very different halves live here, and the split is the point of the
//! design:
//!
//! * [`BranchGeometry::p_point`] depends on **no** branch rule. It walks
//!   `SPRE → [SPCO → CATR]* → SCOM → PTRE → PTSE`, picks the point whose
//!   `NUMB` matches, works the coordinates out with the catalogue expression
//!   evaluator, and puts them in the member's world frame with the phase-3
//!   [`crate::spatial::aabb::ChainComposer`]. That is what requirement 2.8's
//!   independent E3D check compares, and it can be answered before any rule is
//!   confirmed.
//! * [`BranchGeometry::member_ends`] and [`BranchGeometry::segments`] are the
//!   rule-governed half. Which two P points a member's segment takes is
//!   `spamap.branch.member_box`'s to say, and the walk, the ATTA break, the
//!   connectivity test, the spec and the hold condition are six more rules. A
//!   pending one of those is `NeedsUnconfirmed` with the rule names in
//!   [`RuleId`] order — never a partial answer (requirement 2.5, 2.6, 2.7).
//!
//! What is **structural** rather than rule-governed is the order, and that is
//! why [`BranchGeometry::walk_order`] answers even while every rule is
//! pending: `MPBXBR` walks the members from the last to the first and then
//! writes the owner's head tube (`docs/evidence/2026-11-04-spamap-branch-walk.md`,
//! `spamap.branch.walk` points 6 and 7). A caller that needs the order of a
//! tree, or `Branch_Codec` needing "the rest of the tree while one element's
//! catalogue is unreachable", gets the full list from `segments_partial` and
//! only the per-element outcomes carry the rule gate.
//!
//! Read-only and stateless: nothing is cached between calls, so the same input
//! gives bit-identical output (requirement 2.1). The only state read is the
//! `SpatialState` the caller passes and the mounted catalogues.

use e3d_attlib::db1_hash;

use super::{
    BranchGeometryError, CatalogueBreak, ConnectInputs, EntryKind, MemberEnds, PPoint,
    PartialSegment, SegmentFacts, SpecInputs, TubeSegment,
};
use crate::core_rules::{RuleId, RuleSet, SlotState};
use crate::db_element::DbElement;
use crate::db_param_env::DesignHostParamEnv;
use crate::record::catalogue_eval::AttributeNumber;
use crate::record::descriptor::DescriptorValue;
use crate::record::template::TemplateProvider;
use crate::record::{axis_spec, direction_spec};
use crate::refno::RefNo;
use crate::spatial::aabb::{FrameComposer, FrameOutcome, WorldFrame};
use crate::spatial::rules::records_its_members;
use crate::spatial::{SpatialState, Walk};

use super::catalogue::CatalogueSource;
use super::design_host::StateDesignHost;

/// The attribute a Branch_Member keeps its two point numbers in
/// (`docs/evidence/2026-11-04-spamap-branch-member.md`, `spamap.branch.member_box`).
const ARRI: &str = "ARRI";
const LEAV: &str = "LEAV";
/// The reference from a design element to its spec / catalogue component.
const SPRE: &str = "SPRE";
/// The reference from a catalogue component to its point set.
const PTRE: &str = "PTRE";
/// The direction specification a `PTCA` / `PTPOS` carries when its `DIR` slot is
/// empty. Hash 612916; the schema's layout file spells the same hash `PTCDI`,
/// but a template names attributes by `db1_dehash`, which spells this one.
const DIRECTION_SPEC: &str = "PTCD";

/// How many `SPCO → CATR` hops a spec chain may take before it is taken for a
/// loop. `catdblib/GATGOC` follows the same shape and the corpus never nests
/// deeper than two.
const MAX_COMPONENT_HOPS: usize = 8;

/// The point nouns whose coordinates this reader knows how to work out.
///
/// The list is the one the corpus actually reaches through a Branch_Member's
/// spec (`tests/spamap_branch_geometry_real.rs` prints the census); a point of
/// any other noun is `Unevaluable` rather than a guessed position.
const KNOWN_POINTS: &[&str] = &["PTCA", "PTAX", "PTMI", "PTPOS"];

/// The branch rules a segment needs, in [`RuleId`] order.
///
/// The order is `RuleId`'s, which is also the order a refusal lists them in:
/// a caller comparing two refusals must not see the same set in two orders.
const SEGMENT_RULES: &[RuleId] = &[
    RuleId::SpamapBranchWalk,
    RuleId::SpamapBranchMemberBox,
    RuleId::SpamapBranchTubeSpec,
    RuleId::SpamapBranchTubeBox,
    RuleId::SpamapBranchTubeCondition,
    RuleId::SpamapBranchConnect,
    RuleId::SpamapBranchAttaBreak,
    RuleId::SpamapBranchHngtVariants,
];

/// The branch rules `member_ends` needs: which two points, and the HNGT
/// attribute choice that says which spec attribute a member has.
const MEMBER_END_RULES: &[RuleId] = &[
    RuleId::SpamapBranchMemberBox,
    RuleId::SpamapBranchHngtVariants,
];

/// The read side of a Branch_Tree.
///
/// `composer` is the phase-3 [`FrameComposer`] — the same one the built-in AABB
/// uses, so a member's pose and its P points are composed by one piece of
/// arithmetic rather than two that could drift.
pub struct BranchGeometry<'r> {
    rules: &'r RuleSet,
    catalogue: &'r CatalogueSource,
    composer: &'r dyn FrameComposer,
    /// The template provider the state's own records were decoded with.
    ///
    /// [`StateDesignHost`] needs it to answer "does this noun declare `PBOR`",
    /// which the catalogue's selection questions ask. Without it a design-side
    /// attribute lookup that goes through a selector is an error rather than an
    /// answer, so a caller that has one passes it with
    /// [`BranchGeometry::with_templates`].
    templates: Option<&'r std::cell::RefCell<TemplateProvider>>,
}

impl std::fmt::Debug for BranchGeometry<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BranchGeometry")
            .field("catalogue", &self.catalogue.mounts().len())
            .field("templates", &self.templates.is_some())
            .finish_non_exhaustive()
    }
}

impl<'r> BranchGeometry<'r> {
    pub fn new(
        rules: &'r RuleSet,
        catalogue: &'r CatalogueSource,
        composer: &'r dyn FrameComposer,
    ) -> Self {
        Self {
            rules,
            catalogue,
            composer,
            templates: None,
        }
    }

    /// The same reader, with the template provider its design side needs.
    ///
    /// Additive on purpose: [`BranchGeometry::new`]'s signature is the one the
    /// design fixes, and a reader without templates still answers every P point
    /// whose formula does not go through a catalogue selector.
    pub fn with_templates(mut self, templates: &'r std::cell::RefCell<TemplateProvider>) -> Self {
        self.templates = Some(templates);
        self
    }

    /// The P point whose `NUMB` is `number`, in the world frame.
    ///
    /// Needs no branch rule: it is the catalogue chain plus the member's world
    /// frame, which is what makes it usable as requirement 2.8's independent
    /// check against E3D before anything is confirmed. The role check is
    /// requirement 2.7's, and it comes before any read so that the answer is
    /// the same whichever rule slots are filled.
    pub fn p_point(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
        number: i32,
    ) -> Result<PPoint, BranchGeometryError> {
        self.assert_branch_member(state, member)?;
        let frame = self.member_frame(state, member)?;
        let component = self.component(state, member)?;
        let point = self.point_element(member, &component, number)?;
        self.read_point(state, member, &component, &point, &frame)
    }

    /// Every P point of the member's point set, in set order, in the world
    /// frame.
    ///
    /// This is [`BranchGeometry::p_point`] without a number: requirement 2.8's
    /// independent check compares the member's whole point set against E3D, and
    /// a caller asking "what does this member look like" has no number to name
    /// yet. Same walk, same frame, same arithmetic — one pass over the set
    /// rather than one walk per point.
    ///
    /// Requirement 2.5 and 2.6 hold here too: a point whose expression cannot
    /// be worked out is `Unevaluable`, and a point set that cannot be read is
    /// `Catalogue`. Neither shortens the list into a partial answer.
    pub fn p_points(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
    ) -> Result<Vec<PPoint>, BranchGeometryError> {
        self.assert_branch_member(state, member)?;
        let frame = self.member_frame(state, member)?;
        let component = self.component(state, member)?;
        let set = self.point_set(member, &component)?;
        let listed = set
            .members()
            .map_err(|error| BranchGeometryError::Unevaluable {
                at: set.refno(),
                attr: "members".to_string(),
                text: error.to_string(),
            })?;
        let mut points = Vec::new();
        for point in listed {
            points.push(self.read_point(state, member, &component, &point, &frame)?);
        }
        Ok(points)
    }

    /// The member's two ends: the points `ARRI` and `LEAV` name.
    ///
    /// `spamap.branch.member_box` decides that those are the two, so a pending
    /// rule is `NeedsUnconfirmed` rather than a guess at some other pair. The
    /// role check comes first: a caller that asked about the wrong element gets
    /// that answer whether or not the rule is confirmed (requirement 2.7).
    pub fn member_ends(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
    ) -> Result<MemberEnds, BranchGeometryError> {
        self.assert_branch_member(state, member)?;
        let pending = self.pending(MEMBER_END_RULES);
        if !pending.is_empty() {
            return Err(BranchGeometryError::NeedsUnconfirmed(pending));
        }
        let arrive = self.point_number(state, member, ARRI)?;
        let leave = self.point_number(state, member, LEAV)?;
        Ok(MemberEnds {
            member,
            ends: [
                self.p_point(state, member, arrive)?,
                self.p_point(state, member, leave)?,
            ],
        })
    }

    /// The tree's segments, in `MPBXBR`'s processing order, or the first
    /// refusal (requirement 2.2, 2.5).
    ///
    /// A tree with no members still has one segment: the owner's Head_Entry
    /// (requirement 2.3), which is why the list is never empty.
    pub fn segments(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
    ) -> Result<Vec<TubeSegment>, BranchGeometryError> {
        let partial = self.segments_partial(state, owner)?;
        let mut out = Vec::with_capacity(partial.len());
        for segment in partial {
            let tube = segment.outcome?;
            if matches!(tube.holds, Err(super::SegmentFailure::NotTubeComponent)) {
                self.catalogue_reach(state, tube.element)?;
            }
            out.push(tube);
        }
        Ok(out)
    }

    /// The tree's elements in processing order, each with its own outcome.
    ///
    /// This is what `Branch_Codec` calls: requirement 3.9 needs the rest of a
    /// tree while one element's catalogue is unreachable, and requirement 2.5
    /// needs `segments` to refuse the whole call. Both are the same walk, so
    /// there is one walk and two wrappers.
    pub(crate) fn segments_partial(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
    ) -> Result<Vec<PartialSegment>, BranchGeometryError> {
        let order = self.walk_order(state, owner)?;
        let pending = self.pending(SEGMENT_RULES);
        if !pending.is_empty() {
            return Ok(order
                .into_iter()
                .map(|(element, kind)| PartialSegment {
                    element,
                    kind,
                    outcome: Err(BranchGeometryError::NeedsUnconfirmed(pending.clone())),
                })
                .collect());
        }
        self.walk_segments(state, owner, &order)
    }

    /// The tree's elements in `MPBXBR`'s processing order: the members from the
    /// last to the first, then the owner.
    ///
    /// Order is structure, not a rule: `DAFTER` puts the cursor past the last
    /// member, `DFIND(PREV)` steps back one at a time, and the head tube is
    /// written after the loop (`spamap.branch.walk` points 6 and 7). An owner
    /// with no members therefore yields exactly one element, its own head.
    pub fn walk_order(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
    ) -> Result<Vec<(RefNo, EntryKind)>, BranchGeometryError> {
        self.owner_members(state, owner).map(|members| {
            let mut order: Vec<(RefNo, EntryKind)> = members
                .into_iter()
                .rev()
                .map(|member| (member, EntryKind::Tube))
                .collect();
            order.push((owner, EntryKind::Head));
            order
        })
    }

    /// An element's world origin, or why it has none.
    ///
    /// `MBXPOI` turns a member's world origin into a point box (requirement
    /// 3.1), so `Branch_Codec` needs the origin without needing a rule: this is
    /// the composer alone, and a chain that does not reach a WORL is `None`
    /// rather than a guessed origin.
    pub(crate) fn world_origin(
        &self,
        state: &dyn SpatialState,
        element: RefNo,
    ) -> Result<Option<[f64; 3]>, BranchGeometryError> {
        match self.composer.world_frame(state, element)? {
            FrameOutcome::Frame(frame) => Ok(Some(frame.origin_mm)),
            FrameOutcome::NeedsUnconfirmed(pending) => {
                Err(BranchGeometryError::NeedsUnconfirmed(pending))
            }
            FrameOutcome::NoWorld => Ok(None),
        }
    }

    /// Whether a Branch_Member's catalogue reference resolves at all.
    ///
    /// Requirement 2.5 makes "the catalogue is unreachable" an answer about the
    /// element, not about a rule: the reference and the hops are read the same
    /// way whatever the rule slots say. Requirement 3.9 then puts that answer
    /// ahead of every other one the element could give, so `Branch_Codec` asks
    /// this before it reports a rule that waits — otherwise a break would be
    /// invisible until the segment rules are confirmed, and Property 9's
    /// one-hop scope would have nothing to measure.
    ///
    /// The walk stops at the component, which is where the `SPRE` chain ends.
    /// The point set behind it is not part of "is this reference reachable":
    /// `PTRE` is a reference *inside* the catalogue component, and a component
    /// without a geometry set is D1's "the box must come from the caller"
    /// rather than a break. Reading it here would turn every caller-boxed
    /// member of the corpus into an unreachable one.
    pub(crate) fn catalogue_reach(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
    ) -> Result<(), BranchGeometryError> {
        self.assert_branch_member(state, member)?;
        if let Some(spre) = Self::optional_ref_attr(state, member, SPRE)? {
            self.resolve_component(member, SPRE, spre)?;
        }
        Ok(())
    }

    /// Inspect `member`'s `SPRE → SCOM → GMRE` (and `BEND` fallback) for
    /// `MBXCOM`: returns `(has_catalogue_box, raw_flags, catalogue_box)`
    /// (`member.md` 2.6, 2.8; `gmse-aabb.md`).
    #[allow(clippy::type_complexity)]
    pub(crate) fn inspect_member_box(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
    ) -> Result<(bool, u32, Option<([f64; 6], &'static str)>), BranchGeometryError> {
        use super::gmse_box::{
            evaluate_mbxcat, evaluate_mbxgml_bend, MbxcatOutcome, MbxgmlOutcome,
        };

        let Some(spre) = Self::optional_ref_attr(state, member, SPRE)? else {
            return Ok((false, 0, None));
        };
        let scom = self.resolve_component(member, SPRE, spre)?;
        let member_frame = self.member_frame(state, member)?;
        let has_ispe = Self::optional_ref_attr(state, member, "ISPE")?;
        if let Some(ispe) = has_ispe {
            self.catalogue.element(member, "ISPE", ispe)?;
        }

        if let Some(gmre) = scom
            .get_ref("GMRE")
            .map_err(|e| BranchGeometryError::Unevaluable {
                at: scom.refno(),
                attr: "GMRE".to_string(),
                text: e.to_string(),
            })?
            .filter(RefNo::is_valid)
        {
            let gmse = self.catalogue.element(scom.refno(), "GMRE", gmre)?;
            let primitives: Vec<DbElement> = gmse
                .members()
                .map_err(|e| BranchGeometryError::Unevaluable {
                    at: gmse.refno(),
                    attr: "members".to_string(),
                    text: e.to_string(),
                })?
                .collect();
            if primitives.is_empty() {
                return Ok((false, 0, None));
            }
            let env = self.param_env(state, member, &scom);
            let mbxcat =
                evaluate_mbxcat(self, state, member, &scom, &primitives, &env, &member_frame)?;
            if matches!(mbxcat, MbxcatOutcome::Empty) {
                return Ok((false, 0, None));
            }
            let mut bit0 = false;
            let mut bit1 = false;
            let mut ins_used = false;
            if has_ispe.is_some() {
                let env_bare = self.param_env(state, member, &scom).without_insulation();
                Self::scan_gmse_flags(
                    &primitives,
                    Some((&env, &env_bare)),
                    &mut bit0,
                    &mut bit1,
                    &mut ins_used,
                );
            } else {
                Self::scan_gmse_flags(
                    &primitives,
                    None,
                    &mut bit0,
                    &mut bit1,
                    &mut ins_used,
                );
            }
            let bit2 = ins_used && (bit0 || bit1);
            let flags = u32::from(bit0) | (u32::from(bit1) << 1) | (u32::from(bit2) << 2);
            let computed = match mbxcat {
                MbxcatOutcome::Box(aabb) => Some((aabb, "mbxcat_gmse")),
                MbxcatOutcome::NeedsCaller => None,
                MbxcatOutcome::Empty => unreachable!(),
            };
            return Ok((true, flags, computed));
        }
        if state.noun(member) == Some(db1_hash("BEND")) {
            let computed = match evaluate_mbxgml_bend(self, state, member, &scom, &member_frame)? {
                MbxgmlOutcome::Box(aabb) => Some((aabb, "mbxgml_bend")),
                MbxgmlOutcome::NeedsCaller => None,
            };
            return Ok((true, 2, computed));
        }
        Ok((false, 0, None))
    }

    fn scan_gmse_flags(
        primitives: &[DbElement],
        envs: Option<(&DesignHostParamEnv<'_>, &DesignHostParamEnv<'_>)>,
        bit0: &mut bool,
        bit1: &mut bool,
        ins_used: &mut bool,
    ) {
        const INS_ATTRS: &[&str] = &[
            "PDIA", "PBDI", "PTDI", "PBDM", "PTDM", "PRAD", "ORAD", "PXLE", "PYLE", "PZLE",
            "PHEI", "PDIS", "PCON", "PBTP", "PCTP", "PBBT", "PCBT", "PTOF", "PBOF", "PCOF",
            "POFF", "PWID", "PTOP", "PBOT",
        ];
        for prim in primitives {
            match prim.attribute("OBST").ok().flatten() {
                Some(DescriptorValue::Int(1)) | Some(DescriptorValue::Word { raw: 1, .. }) => {
                    *bit0 = true;
                }
                Some(DescriptorValue::Int(2)) | Some(DescriptorValue::Word { raw: 2, .. }) => {
                    *bit1 = true;
                }
                _ => {}
            }
            if !*ins_used {
                if let Some((env, env_bare)) = envs {
                    let noun = prim.element_type().unwrap_or_default();
                    let attrs: &[&str] = match noun.as_str() {
                        "LCYL" | "NLCY" => &["PDIA", "PBDI", "PTDI"],
                        "TUBE" => &["PDIA"],
                        "SCYL" | "NSCY" | "SSLC" | "NSSL" | "SDSH" | "NSDS" => {
                            &["PDIA", "PHEI", "PDIS", "PRAD"]
                        }
                        "SBOX" | "NSBO" => &["PXLE", "PYLE", "PZLE", "PX", "PY", "PZ"],
                        "BOXI" => &["PXLE", "PZLE"],
                        "SCON" | "NSCO" | "SSPH" | "NSSP" => &["PDIA", "PDIS"],
                        "LSNO" | "NLSN" => &["PBDM", "PTDM", "PBDI", "PTDI", "POFF"],
                        "LPYR" | "NLPY" => {
                            &["PBTP", "PCTP", "PBBT", "PCBT", "PTDI", "PBDI", "PBOF", "PCOF"]
                        }
                        "SCTO" | "NSCT" => &["PDIA"],
                        "SRTO" | "NSRT" => &["PDIA", "PHEI"],
                        "SEXT" | "NSEX" => &["PHEI", "PX", "PY", "PZ"],
                        "SREV" | "NSRE" => &["PX", "PY", "PZ"],
                        "LINE" | "SLINE" => &[],
                        _ => INS_ATTRS,
                    };
                    for &name in attrs {
                        let ins = prim.get_number(name, env);
                        if let Ok(AttributeNumber::Evaluated { value: a, .. }) = ins {
                            if let Ok(AttributeNumber::Evaluated { value: b, .. }) =
                                prim.get_number(name, env_bare)
                            {
                                if (a - b).abs() > 0.0 {
                                    *ins_used = true;
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// The member's world frame, by the phase-3 composer.
    fn member_frame(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
    ) -> Result<WorldFrame, BranchGeometryError> {
        match self.composer.world_frame(state, member)? {
            FrameOutcome::Frame(frame) => Ok(frame),
            FrameOutcome::NeedsUnconfirmed(pending) => {
                Err(BranchGeometryError::NeedsUnconfirmed(pending))
            }
            FrameOutcome::NoWorld => Err(BranchGeometryError::NoWorld { refno: member }),
        }
    }

    /// The catalogue component a member's `SPRE` reaches.
    ///
    /// `catdblib/GATGOC`'s shape: start at `SPRE`, follow `CATR` through the
    /// selection nouns (`SPCO`, `GPART`, `PRTELE`), follow `PRTREF` through a
    /// table item, and stop at anything else. Every hop goes through
    /// [`CatalogueSource::element`], so a break names the attribute and the
    /// value that broke it (requirement 2.5).
    fn component(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
    ) -> Result<DbElement, BranchGeometryError> {
        let spec = self.reference(state, member, SPRE)?;
        self.resolve_component(member, SPRE, spec)
    }

    fn resolve_component(
        &self,
        from_element: RefNo,
        first_attr: &'static str,
        spec: RefNo,
    ) -> Result<DbElement, BranchGeometryError> {
        let mut cursor = self.catalogue.element(from_element, first_attr, spec)?;
        for _ in 0..MAX_COMPONENT_HOPS {
            let noun = cursor
                .element_type()
                .map_err(|error| BranchGeometryError::Unevaluable {
                    at: cursor.refno(),
                    attr: "TYPE".to_string(),
                    text: error.to_string(),
                })?;
            let via: &'static str = match noun.as_str() {
                "SPCO" | "GPART" | "PRTELE" => "CATR",
                "TABITE" | "TABITEM" => "PRTREF",
                _ => return Ok(cursor),
            };
            let from = cursor.refno();
            let target = cursor
                .get_ref(via)
                .map_err(|error| BranchGeometryError::Unevaluable {
                    at: from,
                    attr: via.to_string(),
                    text: error.to_string(),
                })?;
            let Some(target) = target.filter(RefNo::is_valid) else {
                return Err(BranchGeometryError::Catalogue(
                    super::CatalogueUnreachable {
                        element: from,
                        attr: via,
                        value: RefNo::new(0, 0),
                        cause: CatalogueBreak::BrokenLink {
                            at: from,
                            attr: via,
                        },
                    },
                ));
            };
            cursor = self.catalogue.element(from, via, target)?;
        }
        Err(BranchGeometryError::Catalogue(
            super::CatalogueUnreachable {
                element: from_element,
                attr: first_attr,
                value: RefNo::new(0, 0),
                cause: CatalogueBreak::BrokenLink {
                    at: from_element,
                    attr: first_attr,
                },
            },
        ))
    }

    /// The component's point set (`PTRE → PTSE`).
    fn point_set(
        &self,
        member: RefNo,
        component: &DbElement,
    ) -> Result<DbElement, BranchGeometryError> {
        let from = component.refno();
        let target = component
            .get_ref(PTRE)
            .map_err(|error| BranchGeometryError::Unevaluable {
                at: from,
                attr: PTRE.to_string(),
                text: error.to_string(),
            })?;
        let Some(target) = target else {
            return Err(BranchGeometryError::Catalogue(
                super::CatalogueUnreachable {
                    element: from,
                    attr: PTRE,
                    value: RefNo::new(0, 0),
                    cause: CatalogueBreak::BrokenLink {
                        at: from,
                        attr: PTRE,
                    },
                },
            ));
        };
        let _ = member;
        Ok(self.catalogue.element(from, PTRE, target)?)
    }

    /// The point of the set whose `NUMB` is `number`.
    fn point_element(
        &self,
        member: RefNo,
        component: &DbElement,
        number: i32,
    ) -> Result<DbElement, BranchGeometryError> {
        let set = self.point_set(member, component)?;
        let listed = set
            .members()
            .map_err(|error| BranchGeometryError::Unevaluable {
                at: set.refno(),
                attr: "members".to_string(),
                text: error.to_string(),
            })?;
        let mut seen: Vec<String> = Vec::new();
        for point in listed {
            let noun = point.element_type().unwrap_or_else(|_| "?".to_string());
            let number_here = self.point_number_of(&point);
            seen.push(match number_here {
                Some(number) => format!("{noun}#{number}"),
                None => noun.clone(),
            });
            if !KNOWN_POINTS.contains(&noun.as_str()) {
                continue;
            }
            if number_here == Some(number) {
                return Ok(point);
            }
        }
        Err(BranchGeometryError::Unevaluable {
            at: set.refno(),
            attr: format!("NUMB={number}"),
            text: format!("the point set holds {seen:?}"),
        })
    }

    /// A point element's `NUMB`, read as the word group the catalogue stores it
    /// in rather than as a template `Int` slot.
    fn point_number_of(&self, point: &DbElement) -> Option<i32> {
        match point.attribute("NUMB").ok().flatten()? {
            DescriptorValue::Int(number) => Some(number),
            DescriptorValue::Word { raw, .. } => Some(raw as i32),
            DescriptorValue::IntArray(items) => items.first().copied(),
            DescriptorValue::WordArray(items) => items.first().map(|word| *word as i32),
            _ => None,
        }
    }

    /// One point's world position, direction and bore.
    fn read_point(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
        component: &DbElement,
        point: &DbElement,
        frame: &WorldFrame,
    ) -> Result<PPoint, BranchGeometryError> {
        let env = self.param_env(state, member, component);
        let (own_mm, direction) = self.local_point_pose(member, component, point, &env, 0)?;
        let at = point.refno();
        let bore_mm = self.number(point, "PBOR", &env)?;
        let direction = unit(direction).ok_or_else(|| BranchGeometryError::Unevaluable {
            at,
            attr: "direction".to_string(),
            text: format!("{direction:?} is not a direction"),
        })?;
        let number = self.point_number_of(point).unwrap_or_default();
        Ok(PPoint {
            number,
            catalogue: at,
            position_mm: frame.point(own_mm),
            direction: turn(frame, direction),
            bore_mm,
        })
    }

    fn local_point_pose(
        &self,
        member: RefNo,
        component: &DbElement,
        point: &DbElement,
        env: &DesignHostParamEnv<'_>,
        depth: usize,
    ) -> Result<([f64; 3], [f64; 3]), BranchGeometryError> {
        let at = point.refno();
        if depth > 8 {
            return Err(BranchGeometryError::Unevaluable {
                at,
                attr: "PAXI".to_string(),
                text: "point-axis reference cycle".to_string(),
            });
        }
        let noun = point
            .element_type()
            .map_err(|error| BranchGeometryError::Unevaluable {
                at,
                attr: "TYPE".to_string(),
                text: error.to_string(),
            })?;
        match noun.as_str() {
            "PTCA" => {
                let own = [
                    self.number(point, "PX", env)?,
                    self.number(point, "PY", env)?,
                    self.number(point, "PZ", env)?,
                ];
                Ok((own, self.point_direction(point, env)?))
            }
            "PTMI" => {
                let own = [
                    self.number(point, "PX", env)?,
                    self.number(point, "PY", env)?,
                    self.number(point, "PZ", env)?,
                ];
                let (_, axis) =
                    self.axis_origin_and_direction(member, component, point, "PAXI", env, depth)?;
                Ok((own, axis))
            }
            "PTAX" => {
                let distance = self.number(point, "PDIS", env)?;
                let (origin, axis) =
                    self.axis_origin_and_direction(member, component, point, "PAXI", env, depth)?;
                let own = [
                    origin[0] + axis[0] * distance,
                    origin[1] + axis[1] * distance,
                    origin[2] + axis[2] * distance,
                ];
                Ok((own, axis))
            }
            "PTPOS" => {
                let text = point
                    .attribute("PTCPOS")
                    .ok()
                    .flatten()
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "unset".to_string());
                Err(BranchGeometryError::Unevaluable {
                    at,
                    attr: "PTCPOS".to_string(),
                    text,
                })
            }
            other => Err(BranchGeometryError::Unevaluable {
                at,
                attr: "TYPE".to_string(),
                text: format!("point noun {other} is not read here"),
            }),
        }
    }

    /// A point's direction: the stored `DIR` triple when the noun has one, and
    /// the `PTCD` specification otherwise.
    ///
    /// The attribute's name is `PTCD`, not the `PTCDI` the schema layout file
    /// prints for the same hash (612916): a template names an attribute by
    /// `db1_dehash` of its hash, and that spells `PTCD`.
    fn point_direction(
        &self,
        point: &DbElement,
        env: &DesignHostParamEnv<'_>,
    ) -> Result<[f64; 3], BranchGeometryError> {
        let has_ptcd = matches!(
            point.attribute(DIRECTION_SPEC),
            Ok(Some(
                DescriptorValue::RawWords(ref w) | DescriptorValue::WordArray(ref w)
            )) if !w.is_empty()
        ) || matches!(
            point.attribute(DIRECTION_SPEC),
            Ok(Some(DescriptorValue::IntArray(ref w))) if !w.is_empty()
        ) || matches!(
            point.attribute(DIRECTION_SPEC),
            Ok(Some(DescriptorValue::Word { .. }))
        );
        if has_ptcd {
            return self.direction_attribute(point, DIRECTION_SPEC, env);
        }
        match point.attribute("DIR") {
            Ok(Some(DescriptorValue::RealArray(items))) if items.len() >= 3 => {
                Ok([items[0], items[1], items[2]])
            }
            Ok(Some(DescriptorValue::IntArray(items))) if items.len() >= 3 => Ok([
                f64::from(items[0]),
                f64::from(items[1]),
                f64::from(items[2]),
            ]),
            _ => self.direction_attribute(point, DIRECTION_SPEC, env),
        }
    }

    /// An axis specification as `(origin_mm, unit_direction)`, resolving `Pn` /
    /// `-Pn` against the same component's `PTSE` (`pplib/NAXIS` + `PTAXIS`).
    fn axis_origin_and_direction(
        &self,
        member: RefNo,
        component: &DbElement,
        point: &DbElement,
        attr: &'static str,
        env: &DesignHostParamEnv<'_>,
        depth: usize,
    ) -> Result<([f64; 3], [f64; 3]), BranchGeometryError> {
        let words = self.words(point, attr)?;
        if let Some((target_num, negated)) = axis_spec::point_reference(&words) {
            let target_pt = self.point_element(member, component, target_num)?;
            let (target_pos, target_dir) =
                self.local_point_pose(member, component, &target_pt, env, depth + 1)?;
            let dir = unit(target_dir).ok_or_else(|| BranchGeometryError::Unevaluable {
                at: point.refno(),
                attr: attr.to_string(),
                text: format!("{target_dir:?} is not a direction"),
            })?;
            let dir = if negated {
                [-dir[0], -dir[1], -dir[2]]
            } else {
                dir
            };
            return Ok((target_pos, dir));
        }
        let direction =
            axis_spec::direction(&words, env).ok_or_else(|| BranchGeometryError::Unevaluable {
                at: point.refno(),
                attr: attr.to_string(),
                text: axis_spec::render(&words).unwrap_or_else(|| format!("{words:?}")),
            })?;
        Self::refuse_tube_stand_in(env, point.refno(), attr)?;
        Ok(([0.0, 0.0, 0.0], direction))
    }

    /// A direction specification as a unit vector.
    fn direction_attribute(
        &self,
        point: &DbElement,
        attr: &'static str,
        env: &DesignHostParamEnv<'_>,
    ) -> Result<[f64; 3], BranchGeometryError> {
        let words = self.words(point, attr)?;
        let direction = direction_spec::direction(&words, env).ok_or_else(|| {
            BranchGeometryError::Unevaluable {
                at: point.refno(),
                attr: attr.to_string(),
                text: direction_spec::render(&words).unwrap_or_else(|| format!("{words:?}")),
            }
        })?;
        Self::refuse_tube_stand_in(env, point.refno(), attr)?;
        Ok(direction)
    }

    /// A stored word group, the shape both specification readers take.
    fn words(
        &self,
        point: &DbElement,
        attr: &'static str,
    ) -> Result<Vec<u32>, BranchGeometryError> {
        let unevaluable = |text: String| BranchGeometryError::Unevaluable {
            at: point.refno(),
            attr: attr.to_string(),
            text,
        };
        match point.attribute(attr) {
            Ok(Some(DescriptorValue::RawWords(words) | DescriptorValue::WordArray(words))) => {
                Ok(words)
            }
            Ok(Some(DescriptorValue::IntArray(words))) => {
                Ok(words.into_iter().map(|word| word as u32).collect())
            }
            Ok(Some(DescriptorValue::Word { raw, .. })) => Ok(vec![raw]),
            Ok(Some(other)) => Err(unevaluable(format!("{other:?}"))),
            Ok(None) => Err(unevaluable("unset".to_string())),
            Err(error) => Err(unevaluable(error.to_string())),
        }
    }

    /// A stored number, or the number its formula works out to.
    ///
    /// An unresolved formula names itself the way requirement 2.6 asks: the
    /// element, the attribute, and the text E3D would print.
    fn number(
        &self,
        point: &DbElement,
        attr: &'static str,
        env: &DesignHostParamEnv<'_>,
    ) -> Result<f64, BranchGeometryError> {
        let unevaluable = |text: String| BranchGeometryError::Unevaluable {
            at: point.refno(),
            attr: attr.to_string(),
            text,
        };
        let value = match point.get_number(attr, env) {
            Ok(AttributeNumber::Stored(value)) => value,
            Ok(AttributeNumber::Evaluated { value, .. }) => value,
            Ok(AttributeNumber::Unresolved { text, .. }) => {
                return Err(unevaluable(text.unwrap_or_else(|| "unresolved".to_string())))
            }
            Ok(AttributeNumber::Unset) => return Err(unevaluable("unset".to_string())),
            Ok(AttributeNumber::NotNumeric) => {
                // Catalogue P-point slots (e.g. `PBOR` on non-piping support
                // points in `acp7320_0001`) store an all-zero word tuple for an
                // explicit numeric zero when no negated-hash formula exists.
                // `DbElement::get_number` checks the formula stream before
                // returning `NotNumeric`, so this never masks an unresolved
                // formula.
                let is_zero_tuple = matches!(
                    point.attribute(attr),
                    Ok(Some(DescriptorValue::RawWords(words)))
                        if !words.is_empty() && words.iter().all(|&word| word == 0)
                );
                if is_zero_tuple {
                    0.0
                } else {
                    return Err(unevaluable("not a number".to_string()));
                }
            }
            Err(error) => return Err(unevaluable(error.to_string())),
        };
        Self::refuse_tube_stand_in(env, point.refno(), attr)?;
        Ok(value)
    }

    /// Refuses a value that was worked out with a stand-in for the tube's
    /// outside diameter.
    ///
    /// A catalogue reaches the leave tube's outside diameter as `ATTRIB RPRO
    /// PLOD`, whose design-table row is `( ATTRIB POD )`; the MDS support
    /// catalogue places P points with it. `POD` walks the design element's
    /// `LSTU`, or its `COMPRE`, to the tube's catalogue component. When the
    /// walk breaks it answers 0, or a support's leave bore, and the environment
    /// keeps the miss: that is what E3D answers when the tube's catalogue is
    /// outside the MDB.
    ///
    /// The design side here reads one database, so the walk breaks at the first
    /// reference that leaves it, whether or not E3D could follow that
    /// reference. The stand-in is then this reader's reach and not E3D's value,
    /// and a P point placed with it is a guess that looks like a reading.
    /// Requirements 2.5 and 2.6 both make a miss the error.
    ///
    /// Every miss is refused, the ones decided inside the design database (no
    /// `LSTU` and a null `COMPRE`) included: `db_param_env` has E3D's answer
    /// for those for supports and pipe members only, and a branch holds other
    /// nouns.
    fn refuse_tube_stand_in(
        env: &DesignHostParamEnv<'_>,
        at: RefNo,
        attr: &str,
    ) -> Result<(), BranchGeometryError> {
        match env.pipe_outside_diameter_miss() {
            None => Ok(()),
            Some(miss) => Err(BranchGeometryError::Unevaluable {
                at,
                attr: attr.to_string(),
                text: miss.to_string(),
            }),
        }
    }

    /// The environment a point's formulas are worked out in: the member as the
    /// design side, its catalogue component as the catalogue side.
    ///
    /// That is the pair `src/db_param_env.rs`'s module header measures — the
    /// design element answers `ANGL` / `RADI` / `DESP`, the component answers
    /// `PARA` — and requirement 2.4 says to reuse it rather than write a second
    /// evaluator.
    pub(crate) fn gmse_axis_cached(
        &self,
        member: RefNo,
        component: &DbElement,
        primitive: &DbElement,
        attr: &'static str,
        env: &DesignHostParamEnv<'_>,
        pt_cache: &mut Option<super::gmse_box::PointPoseMap>,
    ) -> Result<super::gmse_box::AxisPose, BranchGeometryError> {
        let words = self.words(primitive, attr)?;
        if let Some((target_num, negated)) = axis_spec::point_reference(&words) {
            if pt_cache.is_none() {
                let set = self.point_set(member, component)?;
                let listed = set
                    .members()
                    .map_err(|error| BranchGeometryError::Unevaluable {
                        at: set.refno(),
                        attr: "members".to_string(),
                        text: error.to_string(),
                    })?;
                let mut map = std::collections::HashMap::new();
                for pt in listed {
                    let noun = pt.element_type().unwrap_or_else(|_| "?".to_string());
                    if !KNOWN_POINTS.contains(&noun.as_str()) {
                        continue;
                    }
                    if let Some(num) = self.point_number_of(&pt) {
                        if let Ok(pose) = self.gmse_point_pose(member, component, &pt, env, 1) {
                            map.insert(num, pose);
                        }
                    }
                }
                *pt_cache = Some(map);
            }
            let (target_pos, target_dir) = pt_cache
                .as_ref()
                .and_then(|m| m.get(&target_num).copied())
                .ok_or_else(|| BranchGeometryError::Unevaluable {
                    at: primitive.refno(),
                    attr: attr.to_string(),
                    text: format!("NUMB={target_num} missing from PTSE"),
                })?;
            let dir = unit(target_dir).ok_or_else(|| BranchGeometryError::Unevaluable {
                at: primitive.refno(),
                attr: attr.to_string(),
                text: format!("{target_dir:?} is not a direction"),
            })?;
            let dir = if negated {
                [-dir[0], -dir[1], -dir[2]]
            } else {
                dir
            };
            return Ok((target_pos, dir));
        }
        let direction =
            axis_spec::direction(&words, env).ok_or_else(|| BranchGeometryError::Unevaluable {
                at: primitive.refno(),
                attr: attr.to_string(),
                text: axis_spec::render(&words).unwrap_or_else(|| format!("{words:?}")),
            })?;
        Ok(([0.0, 0.0, 0.0], direction))
    }

    /// `pplib/NAXIS` (`0x103BB4F4`) + `PPARAM` (`0x103BADAC`) + `DPARAM`
    /// (`0x103BAC30`): unlike route-endpoint `P_Point` checks (requirement 2.6),
    /// an unresolved `YPARAM` coordinate in `PPARAM` yields `0.0` (`YPARUN`
    /// `0x103C453C` n=118) and an unresolved `PTCD` in `DPARAM` falls back to
    /// `+Y` (`[0.0, 1.0, 0.0]`).
    fn gmse_axis_depth(
        &self,
        member: RefNo,
        component: &DbElement,
        element: &DbElement,
        attr: &'static str,
        env: &DesignHostParamEnv<'_>,
        depth: usize,
    ) -> Result<([f64; 3], [f64; 3]), BranchGeometryError> {
        if depth > 8 {
            return Err(BranchGeometryError::Unevaluable {
                at: element.refno(),
                attr: attr.to_string(),
                text: "point chain cycle".to_string(),
            });
        }
        let words = self.words(element, attr)?;
        if let Some((target_num, negated)) = axis_spec::point_reference(&words) {
            let target_pt = self.point_element(member, component, target_num)?;
            let (target_pos, target_dir) =
                self.gmse_point_pose(member, component, &target_pt, env, depth + 1)?;
            let dir = unit(target_dir).ok_or_else(|| BranchGeometryError::Unevaluable {
                at: element.refno(),
                attr: attr.to_string(),
                text: format!("{target_dir:?} is not a direction"),
            })?;
            let dir = if negated {
                [-dir[0], -dir[1], -dir[2]]
            } else {
                dir
            };
            return Ok((target_pos, dir));
        }
        let direction =
            axis_spec::direction(&words, env).ok_or_else(|| BranchGeometryError::Unevaluable {
                at: element.refno(),
                attr: attr.to_string(),
                text: axis_spec::render(&words).unwrap_or_else(|| format!("{words:?}")),
            })?;
        Ok(([0.0, 0.0, 0.0], direction))
    }

    fn gmse_point_pose(
        &self,
        member: RefNo,
        component: &DbElement,
        point: &DbElement,
        env: &DesignHostParamEnv<'_>,
        depth: usize,
    ) -> Result<([f64; 3], [f64; 3]), BranchGeometryError> {
        let ynum = |attr: &'static str| -> f64 {
            match point.get_number(attr, env) {
                Ok(AttributeNumber::Stored(v)) | Ok(AttributeNumber::Evaluated { value: v, .. }) => v,
                _ => 0.0,
            }
        };
        let ptcd_or_y = || -> [f64; 3] {
            let has_ptcd = matches!(
                point.attribute(DIRECTION_SPEC),
                Ok(Some(DescriptorValue::RawWords(ref w) | DescriptorValue::WordArray(ref w))) if !w.is_empty()
            ) || matches!(
                point.attribute(DIRECTION_SPEC),
                Ok(Some(DescriptorValue::IntArray(ref w))) if !w.is_empty()
            ) || matches!(
                point.attribute(DIRECTION_SPEC),
                Ok(Some(DescriptorValue::Word { .. }))
            );
            if has_ptcd {
                return self
                    .words(point, DIRECTION_SPEC)
                    .ok()
                    .and_then(|w| direction_spec::direction(&w, env))
                    .unwrap_or([0.0, 1.0, 0.0]);
            }
            match point.attribute("DIR") {
                Ok(Some(DescriptorValue::RealArray(items))) if items.len() >= 3 => {
                    [items[0], items[1], items[2]]
                }
                Ok(Some(DescriptorValue::IntArray(items))) if items.len() >= 3 => {
                    [f64::from(items[0]), f64::from(items[1]), f64::from(items[2])]
                }
                _ => [0.0, 1.0, 0.0],
            }
        };
        let noun = point
            .element_type()
            .map_err(|e| BranchGeometryError::Unevaluable {
                at: point.refno(),
                attr: "TYPE".to_string(),
                text: e.to_string(),
            })?;
        match noun.as_str() {
            "PTCA" => Ok(([ynum("PX"), ynum("PY"), ynum("PZ")], ptcd_or_y())),
            "PTAX" => {
                let (origin, dir) =
                    self.gmse_axis_depth(member, component, point, "PAXI", env, depth)?;
                let distance = ynum("PDIS");
                Ok((
                    [
                        origin[0] + dir[0] * distance,
                        origin[1] + dir[1] * distance,
                        origin[2] + dir[2] * distance,
                    ],
                    dir,
                ))
            }
            "PTMI" => {
                let pos = [ynum("PX"), ynum("PY"), ynum("PZ")];
                let dir = match self.gmse_axis_depth(member, component, point, "PAXI", env, depth)
                {
                    Ok((_, d)) => d,
                    Err(_) => ptcd_or_y(),
                };
                Ok((pos, dir))
            }
            _ => self.local_point_pose(member, component, point, env, depth),
        }
    }

    /// When a `GMSE` expression consulted `POD` (`RPRO PLOD`) and missed,
    /// verify that `member`'s `LSTU` / `COMPRE` did not break on an unmounted or
    /// missing catalogue element; a genuinely unset `LSTU = 0/0` keeps E3D's
    /// `pplib/PPOD` stand-in (`0.0` or support leave bore).
    pub(crate) fn check_pod_catalogue_reach(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
        env: &DesignHostParamEnv<'_>,
    ) -> Result<(), BranchGeometryError> {
        if env.pipe_outside_diameter_miss().is_none() {
            return Ok(());
        }
        if let Some(lstu) = Self::optional_ref_attr(state, member, "LSTU")? {
            self.resolve_component(member, "LSTU", lstu)?;
        }
        if let Some(compre) = Self::optional_ref_attr(state, member, "COMPRE")? {
            if state.noun(compre).is_some() {
                if let Some(lstu) = Self::optional_ref_attr(state, compre, "LSTU")? {
                    self.resolve_component(compre, "LSTU", lstu)?;
                }
                if let Some(hstu) = Self::optional_ref_attr(state, compre, "HSTU")? {
                    self.resolve_component(compre, "HSTU", hstu)?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn local_end_point(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
        component: &DbElement,
        attr: &'static str,
    ) -> Result<Option<super::gmse_box::AxisPose>, BranchGeometryError> {
        let Ok(number) = self.point_number(state, member, attr) else {
            return Ok(None);
        };
        if number <= 0 {
            return Ok(None);
        }
        let from = component.refno();
        let Some(ptre) = component
            .get_ref(PTRE)
            .map_err(|error| BranchGeometryError::Unevaluable {
                at: from,
                attr: PTRE.to_string(),
                text: error.to_string(),
            })?
            .filter(RefNo::is_valid)
        else {
            return Ok(None);
        };
        let set = self.catalogue.element(from, PTRE, ptre)?;
        let listed = set
            .members()
            .map_err(|error| BranchGeometryError::Unevaluable {
                at: set.refno(),
                attr: "members".to_string(),
                text: error.to_string(),
            })?;
        let env = self.param_env(state, member, component);
        for point in listed {
            let noun = point.element_type().unwrap_or_else(|_| "?".to_string());
            if !KNOWN_POINTS.contains(&noun.as_str()) {
                continue;
            }
            if self.point_number_of(&point) == Some(number) {
                return self
                    .local_point_pose(member, component, &point, &env, 0)
                    .map(Some);
            }
        }
        Ok(None)
    }

    pub(crate) fn member_tube_od(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
    ) -> Result<Option<f64>, BranchGeometryError> {
        let Some(lstu) = Self::optional_ref_attr(state, member, "LSTU")? else {
            return Ok(None);
        };
        let mut walk = Walk::default();
        Ok(self
            .eval_tube_spec(state, member, "LSTU", lstu, &mut walk)?
            .map(|spec| spec.diameter_mm))
    }

    pub(crate) fn param_env<'s>(
        &'s self,
        state: &'s dyn SpatialState,
        member: RefNo,
        component: &DbElement,
    ) -> DesignHostParamEnv<'s> {
        DesignHostParamEnv::with_design_host(
            Some(Box::new(
                StateDesignHost::new(state, member, self.templates, None)
                    .with_catalogue(self.catalogue),
            )),
            Some(component.clone()),
        )
    }

    /// Walk `order` as `MPBXBR` @ `0x102FC293` does: tail attributes on the
    /// owner seed the previous point, each member steps toward the head, and
    /// the owner's head tube closes the pass (`walk.md` 2.2–2.5).
    fn walk_segments(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
        order: &[(RefNo, EntryKind)],
    ) -> Result<Vec<PartialSegment>, BranchGeometryError> {
        const POSF_HASH: u32 = 722_860;
        const ORIF_HASH: u32 = 774_699;

        let owner_noun = state.noun(owner).ok_or(BranchGeometryError::NotBranchOwner {
            refno: owner,
            noun: 0,
        })?;
        let mut root_walk = Walk::default();
        let Some(hngt_fn) = root_walk.take(
            RuleId::SpamapBranchHngtVariants,
            &self.rules.branch_hngt_variants,
        ) else {
            return Ok(Self::all_pending(order, vec![RuleId::SpamapBranchHngtVariants]));
        };
        let Some(branch_attrs) = hngt_fn(owner_noun) else {
            return Ok(Self::all_pending(order, vec![RuleId::SpamapBranchHngtVariants]));
        };

        let owner_frame = self.member_frame(state, owner)?;
        let tpos = Self::vec3_attr(state, owner, db1_hash("TPOS"))?.unwrap_or([0.0; 3]);
        let tdir_raw = Self::vec3_attr(state, owner, db1_hash("TDIR"))?.unwrap_or([0.0; 3]);
        let tbor = Self::real_attr(state, owner, db1_hash("TBOR"))?.unwrap_or(0.0);
        let ltai = Self::bool_attr(state, owner, db1_hash("LTAI"))?.unwrap_or(false);
        let (tdir_world, tail_has_dir) = match unit(tdir_raw) {
            Some(u) => (turn(&owner_frame, u), true),
            None => ([0.0; 3], false),
        };

        let mut prev_point = PPoint {
            number: 0,
            catalogue: owner,
            position_mm: owner_frame.point(tpos),
            direction: tdir_world,
            bore_mm: tbor,
        };
        let mut prev_pos_ok = ltai;
        let mut prev_ori_ok = ltai && tail_has_dir;
        let mut prev_valid = true;
        let mut prev_spec: Option<RefNo> = None;

        let mut out = Vec::with_capacity(order.len());
        for &(element, kind) in order {
            let mut walk = Walk::default();
            let outcome = match kind {
                EntryKind::Tube => self.step_member(
                    state,
                    element,
                    branch_attrs.member_spec,
                    POSF_HASH,
                    ORIF_HASH,
                    &mut walk,
                    &mut prev_point,
                    &mut prev_pos_ok,
                    &mut prev_ori_ok,
                    &mut prev_valid,
                    &mut prev_spec,
                ),
                EntryKind::Head => self.step_head(
                    state,
                    owner,
                    &owner_frame,
                    branch_attrs.head_spec,
                    &mut walk,
                    &prev_point,
                    prev_pos_ok,
                    prev_ori_ok,
                    prev_valid,
                    prev_spec,
                ),
                EntryKind::Member => unreachable!("walk_order yields Tube and Head only"),
            };
            out.push(PartialSegment {
                element,
                kind,
                outcome,
            });
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn step_member(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
        spec_attr: &'static str,
        posf_hash: u32,
        orif_hash: u32,
        walk: &mut Walk,
        prev_point: &mut PPoint,
        prev_pos_ok: &mut bool,
        prev_ori_ok: &mut bool,
        prev_valid: &mut bool,
        prev_spec: &mut Option<RefNo>,
    ) -> Result<TubeSegment, BranchGeometryError> {
        let member_noun = state.noun(member).unwrap_or(0);
        let tube_component = if member_noun == db1_hash("ATTA") {
            let Some(atta_fn) =
                walk.take(RuleId::SpamapBranchAttaBreak, &self.rules.branch_atta_break)
            else {
                return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                    walk.pending.clone(),
                )));
            };
            match atta_fn(member, state)? {
                Some(is_break) => is_break,
                None => {
                    walk.need(RuleId::SpamapBranchAttaBreak);
                    return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                        walk.pending.clone(),
                    )));
                }
            }
        } else {
            true
        };

        let Some(cond_fn) = walk.take(
            RuleId::SpamapBranchTubeCondition,
            &self.rules.branch_tube_condition,
        ) else {
            return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                walk.pending.clone(),
            )));
        };

        if !tube_component {
            let facts = SegmentFacts {
                kind: EntryKind::Tube,
                ends_mm: None,
                connected: false,
                has_spec: false,
                tube_component: false,
            };
            let Some(holds) = cond_fn(&facts) else {
                walk.need(RuleId::SpamapBranchTubeCondition);
                return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                    walk.pending.clone(),
                )));
            };
            return Ok(TubeSegment {
                element: member,
                kind: EntryKind::Tube,
                ends_mm: None,
                spec: None,
                holds,
            });
        }

        let component = match Self::optional_ref_attr(state, member, SPRE)? {
            Some(spre) => match self.resolve_component(member, SPRE, spre) {
                Ok(comp) => Some(comp),
                Err(err) => {
                    *prev_valid = false;
                    return Err(err);
                }
            },
            None => None,
        };

        let member_frame = self.member_frame(state, member)?;
        let cur_pos_ok = Self::bool_attr(state, member, posf_hash)?.unwrap_or(true);
        let cur_ori_ok = Self::bool_attr(state, member, orif_hash)?.unwrap_or(true);

        let (arri_opt, leav_opt) = match &component {
            Some(comp) => {
                let arri = match self.optional_point(state, member, comp, ARRI, &member_frame) {
                    Ok(pt) => pt,
                    Err(err) => {
                        *prev_valid = false;
                        return Err(err);
                    }
                };
                let leav = match self.optional_point(state, member, comp, LEAV, &member_frame) {
                    Ok(pt) => pt,
                    Err(err) => {
                        if let Some(arri) = arri {
                            *prev_point = arri;
                            *prev_valid = true;
                            *prev_pos_ok = cur_pos_ok;
                            *prev_ori_ok = cur_ori_ok;
                            *prev_spec = Self::optional_ref_attr(state, member, spec_attr)?;
                        } else {
                            *prev_valid = false;
                        }
                        return Err(err);
                    }
                };
                (arri, leav)
            }
            None => (None, None),
        };

        let member_spec_ref = Self::optional_ref_attr(state, member, spec_attr)?;

        // Advance `MPBXBR` previous-point state (`n = 203–218`) before any
        // error from the current segment's `LSTU` check, so this member's own
        // valid `ARRI` seeds the next chain member cleanly.
        let prev_pt_snapshot = *prev_point;
        let prev_pos_snapshot = *prev_pos_ok;
        let prev_ori_snapshot = *prev_ori_ok;
        let prev_valid_snapshot = *prev_valid;
        let prev_spec_snapshot = *prev_spec;

        if let Some(arri) = arri_opt {
            *prev_point = arri;
            *prev_valid = true;
        } else {
            *prev_valid = false;
        }
        *prev_pos_ok = cur_pos_ok;
        *prev_ori_ok = cur_ori_ok;
        *prev_spec = member_spec_ref;

        let mut ends_mm = None;
        let mut connected = false;
        let mut resolved_spec = None;

        if let (true, Some(leav)) = (prev_valid_snapshot, leav_opt) {
            let pair = [prev_pt_snapshot.position_mm, leav.position_mm];
            ends_mm = Some(pair);
            let dx = pair[1][0] - pair[0][0];
            let dy = pair[1][1] - pair[0][1];
            let dz = pair[1][2] - pair[0][2];
            let distance2 = dx * dx + dy * dy + dz * dz;
            if distance2 >= 1.0 {
                let Some(connect_fn) =
                    walk.take(RuleId::SpamapBranchConnect, &self.rules.branch_connect)
                else {
                    return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                        walk.pending.clone(),
                    )));
                };
                let conn_in = ConnectInputs {
                    previous: prev_pt_snapshot,
                    previous_pos_ok: prev_pos_snapshot,
                    previous_ori_ok: prev_ori_snapshot,
                    previous_spec: prev_spec_snapshot,
                    this: leav,
                    this_pos_ok: cur_pos_ok,
                    this_ori_ok: cur_ori_ok,
                    this_spec: member_spec_ref,
                };
                let Some(is_conn) = connect_fn(&conn_in) else {
                    walk.need(RuleId::SpamapBranchConnect);
                    return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                        walk.pending.clone(),
                    )));
                };
                connected = is_conn;
                if connected {
                    if let Some(spec_ref) = member_spec_ref {
                        resolved_spec = self.eval_tube_spec(state, member, spec_attr, spec_ref, walk)?;
                    }
                }
            }
        }

        let facts = SegmentFacts {
            kind: EntryKind::Tube,
            ends_mm,
            connected,
            has_spec: resolved_spec.is_some(),
            tube_component: true,
        };
        let Some(holds) = cond_fn(&facts) else {
            walk.need(RuleId::SpamapBranchTubeCondition);
            return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                walk.pending.clone(),
            )));
        };
        Ok(TubeSegment {
            element: member,
            kind: EntryKind::Tube,
            ends_mm,
            spec: resolved_spec,
            holds,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn step_head(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
        owner_frame: &WorldFrame,
        head_spec_attr: &'static str,
        walk: &mut Walk,
        prev_point: &PPoint,
        prev_pos_ok: bool,
        prev_ori_ok: bool,
        prev_valid: bool,
        prev_spec: Option<RefNo>,
    ) -> Result<TubeSegment, BranchGeometryError> {
        let Some(cond_fn) = walk.take(
            RuleId::SpamapBranchTubeCondition,
            &self.rules.branch_tube_condition,
        ) else {
            return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                walk.pending.clone(),
            )));
        };

        if !prev_valid {
            let facts = SegmentFacts {
                kind: EntryKind::Head,
                ends_mm: None,
                connected: false,
                has_spec: false,
                tube_component: true,
            };
            let Some(holds) = cond_fn(&facts) else {
                walk.need(RuleId::SpamapBranchTubeCondition);
                return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                    walk.pending.clone(),
                )));
            };
            return Ok(TubeSegment {
                element: owner,
                kind: EntryKind::Head,
                ends_mm: None,
                spec: None,
                holds,
            });
        }

        let hpos = Self::vec3_attr(state, owner, db1_hash("HPOS"))?.unwrap_or([0.0; 3]);
        let hdir_raw = Self::vec3_attr(state, owner, db1_hash("HDIR"))?.unwrap_or([0.0; 3]);
        let hbor = Self::real_attr(state, owner, db1_hash("HBOR"))?.unwrap_or(0.0);
        let lhea = Self::bool_attr(state, owner, db1_hash("LHEA"))?.unwrap_or(false);
        let (hdir_world, head_has_dir) = match unit(hdir_raw) {
            Some(u) => (turn(owner_frame, u), true),
            None => ([0.0; 3], false),
        };
        let head_point = PPoint {
            number: 0,
            catalogue: owner,
            position_mm: owner_frame.point(hpos),
            direction: hdir_world,
            bore_mm: hbor,
        };
        let head_spec_ref = Self::optional_ref_attr(state, owner, head_spec_attr)?;

        let Some(connect_fn) = walk.take(RuleId::SpamapBranchConnect, &self.rules.branch_connect)
        else {
            return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                walk.pending.clone(),
            )));
        };
        let conn_in = ConnectInputs {
            previous: *prev_point,
            previous_pos_ok: prev_pos_ok,
            previous_ori_ok: prev_ori_ok,
            previous_spec: prev_spec,
            this: head_point,
            this_pos_ok: lhea,
            this_ori_ok: lhea && head_has_dir,
            this_spec: head_spec_ref,
        };
        let Some(connected) = connect_fn(&conn_in) else {
            walk.need(RuleId::SpamapBranchConnect);
            return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                walk.pending.clone(),
            )));
        };

        let ends = [prev_point.position_mm, head_point.position_mm];
        let dx = ends[1][0] - ends[0][0];
        let dy = ends[1][1] - ends[0][1];
        let dz = ends[1][2] - ends[0][2];
        let distance2 = dx * dx + dy * dy + dz * dz;

        let mut resolved_spec = None;
        if connected && distance2 >= 1.0 {
            if let Some(spec_ref) = head_spec_ref {
                resolved_spec =
                    self.eval_tube_spec(state, owner, head_spec_attr, spec_ref, walk)?;
            }
        }

        let facts = SegmentFacts {
            kind: EntryKind::Head,
            ends_mm: Some(ends),
            connected,
            has_spec: resolved_spec.is_some(),
            tube_component: true,
        };
        let Some(holds) = cond_fn(&facts) else {
            walk.need(RuleId::SpamapBranchTubeCondition);
            return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                walk.pending.clone(),
            )));
        };
        Ok(TubeSegment {
            element: owner,
            kind: EntryKind::Head,
            ends_mm: Some(ends),
            spec: resolved_spec,
            holds,
        })
    }

    fn eval_tube_spec(
        &self,
        state: &dyn SpatialState,
        design_element: RefNo,
        attr: &'static str,
        spec_ref: RefNo,
        walk: &mut Walk,
    ) -> Result<Option<super::TubeSpec>, BranchGeometryError> {
        // Verify reachability of the spec chain first so an unmounted database
        // reports `CatalogueUnreachable` rather than `NoSpec` (requirement 6.8).
        self.resolve_component(design_element, attr, spec_ref)?;
        let Some(spec_fn) = walk.take(RuleId::SpamapBranchTubeSpec, &self.rules.branch_tube_spec)
        else {
            return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                walk.pending.clone(),
            )));
        };
        let inputs = SpecInputs {
            spec: spec_ref,
            state,
            design_element,
            catalogue: Some(self.catalogue),
            templates: self.templates,
        };
        Ok(spec_fn(&inputs))
    }

    /// Resolve `attr` (`ARRI` / `LEAV`) on `member` against `component`'s
    /// `PTRE → PTSE`: returns `Ok(None)` when `attr` or `PTRE` is unset / 0 or
    /// the point number is absent from `PTSE` (`PARRIV` / `PLEAVE` valid = 0),
    /// while propagating `CatalogueUnreachable` and `Unevaluable` formulas.
    fn optional_point(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
        component: &DbElement,
        attr: &'static str,
        frame: &WorldFrame,
    ) -> Result<Option<PPoint>, BranchGeometryError> {
        let Ok(number) = self.point_number(state, member, attr) else {
            return Ok(None);
        };
        if number <= 0 {
            return Ok(None);
        }
        let from = component.refno();
        let Some(ptre) = component
            .get_ref(PTRE)
            .map_err(|error| BranchGeometryError::Unevaluable {
                at: from,
                attr: PTRE.to_string(),
                text: error.to_string(),
            })?
            .filter(RefNo::is_valid)
        else {
            return Ok(None);
        };
        let set = self.catalogue.element(from, PTRE, ptre)?;
        let listed = set
            .members()
            .map_err(|error| BranchGeometryError::Unevaluable {
                at: set.refno(),
                attr: "members".to_string(),
                text: error.to_string(),
            })?;
        for point in listed {
            let noun = point.element_type().unwrap_or_else(|_| "?".to_string());
            if !KNOWN_POINTS.contains(&noun.as_str()) {
                continue;
            }
            if self.point_number_of(&point) == Some(number) {
                return self.read_point(state, member, component, &point, frame).map(Some);
            }
        }
        Ok(None)
    }

    fn all_pending(order: &[(RefNo, EntryKind)], pending: Vec<RuleId>) -> Vec<PartialSegment> {
        order
            .iter()
            .map(|&(element, kind)| PartialSegment {
                element,
                kind,
                outcome: Err(BranchGeometryError::NeedsUnconfirmed(pending.clone())),
            })
            .collect()
    }

    fn optional_ref_attr(
        state: &dyn SpatialState,
        element: RefNo,
        attr: &'static str,
    ) -> Result<Option<RefNo>, BranchGeometryError> {
        let value = state.attr(element, db1_hash(attr))?;
        Ok(match value {
            Some(DescriptorValue::RefNo(target)) if target.is_valid() => Some(target),
            Some(DescriptorValue::RefNoArray(items)) => items.into_iter().find(RefNo::is_valid),
            _ => None,
        })
    }

    fn vec3_attr(
        state: &dyn SpatialState,
        element: RefNo,
        hash: u32,
    ) -> Result<Option<[f64; 3]>, BranchGeometryError> {
        Ok(match state.attr(element, hash)? {
            Some(DescriptorValue::RealArray(v)) if v.len() >= 3 => Some([v[0], v[1], v[2]]),
            Some(DescriptorValue::IntArray(v)) if v.len() >= 3 => {
                Some([f64::from(v[0]), f64::from(v[1]), f64::from(v[2])])
            }
            _ => None,
        })
    }

    fn real_attr(
        state: &dyn SpatialState,
        element: RefNo,
        hash: u32,
    ) -> Result<Option<f64>, BranchGeometryError> {
        Ok(match state.attr(element, hash)? {
            Some(DescriptorValue::Real(v)) => Some(v),
            Some(DescriptorValue::Int(v)) => Some(f64::from(v)),
            _ => None,
        })
    }

    fn bool_attr(
        state: &dyn SpatialState,
        element: RefNo,
        hash: u32,
    ) -> Result<Option<bool>, BranchGeometryError> {
        Ok(match state.attr(element, hash)? {
            Some(DescriptorValue::Bool(b)) => Some(b),
            Some(DescriptorValue::Int(v)) => Some(v != 0),
            Some(DescriptorValue::Word { raw, .. }) => Some(raw != 0),
            _ => None,
        })
    }

    /// The point number a member keeps in `attr`.
    fn point_number(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
        attr: &'static str,
    ) -> Result<i32, BranchGeometryError> {
        let hash = db1_hash(attr);
        let value = state.attr(member, hash)?;
        match value {
            Some(DescriptorValue::Int(number)) => Ok(number),
            Some(DescriptorValue::Word { raw, .. }) => Ok(raw as i32),
            Some(DescriptorValue::Real(number)) => Ok(number as i32),
            Some(other) => Err(BranchGeometryError::Unevaluable {
                at: member,
                attr: attr.to_string(),
                text: format!("{other:?}"),
            }),
            None => Err(BranchGeometryError::Unevaluable {
                at: member,
                attr: attr.to_string(),
                text: "unset".to_string(),
            }),
        }
    }

    /// A reference the member holds, or a break naming it.
    fn reference(
        &self,
        state: &dyn SpatialState,
        element: RefNo,
        attr: &'static str,
    ) -> Result<RefNo, BranchGeometryError> {
        let hash = db1_hash(attr);
        let value = state.attr(element, hash)?;
        match value {
            Some(DescriptorValue::RefNo(target)) if target.is_valid() => Ok(target),
            Some(DescriptorValue::RefNo(target)) => Err(BranchGeometryError::Catalogue(
                super::CatalogueUnreachable {
                    element,
                    attr,
                    value: target,
                    cause: CatalogueBreak::NoSuchElement { refno: target },
                },
            )),
            Some(DescriptorValue::RefNoArray(items)) => {
                items.into_iter().find(RefNo::is_valid).ok_or_else(|| {
                    BranchGeometryError::Catalogue(super::CatalogueUnreachable {
                        element,
                        attr,
                        value: RefNo::new(0, 0),
                        cause: CatalogueBreak::BrokenLink { at: element, attr },
                    })
                })
            }
            _ => Err(BranchGeometryError::Catalogue(
                super::CatalogueUnreachable {
                    element,
                    attr,
                    value: RefNo::new(0, 0),
                    cause: CatalogueBreak::BrokenLink { at: element, attr },
                },
            )),
        }
    }

    /// The owner's members, with the role check requirement 2.7 asks for.
    fn owner_members(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
    ) -> Result<Vec<RefNo>, BranchGeometryError> {
        let Some(noun) = state.noun(owner) else {
            return Err(BranchGeometryError::NotBranchOwner {
                refno: owner,
                noun: 0,
            });
        };
        if !records_its_members(noun) {
            return Err(BranchGeometryError::NotBranchOwner { refno: owner, noun });
        }
        state
            .members(owner)
            .ok_or(BranchGeometryError::MembersUnlisted { refno: owner })
    }

    /// A Branch_Member, or the refusal that says which noun it was instead.
    ///
    /// Membership is `spamap.branch.walk`'s reading of `MPBXBR`: the element's
    /// owner is one [`records_its_members`] accepts. The member's own noun is
    /// anything — `FTUB`, `ATTA`, `BEND` and the rest — which is why the test
    /// is on the owner and not on the element.
    fn assert_branch_member(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
    ) -> Result<(), BranchGeometryError> {
        let Some(noun) = state.noun(member) else {
            return Err(BranchGeometryError::NotBranchMember {
                refno: member,
                noun: 0,
            });
        };
        let under_a_branch = state
            .owner(member)
            .and_then(|owner| state.noun(owner))
            .is_some_and(records_its_members);
        if under_a_branch {
            Ok(())
        } else {
            Err(BranchGeometryError::NotBranchMember {
                refno: member,
                noun,
            })
        }
    }

    /// The rules of `wanted` that are pending, in the order given.
    fn pending(&self, wanted: &[RuleId]) -> Vec<RuleId> {
        wanted
            .iter()
            .copied()
            .filter(|id| self.slot_state(*id) == SlotState::Pending)
            .collect()
    }

    fn slot_state(&self, id: RuleId) -> SlotState {
        let rules = self.rules;
        match id {
            RuleId::SpamapBranchWalk => rules.branch_walk.state(),
            RuleId::SpamapBranchMemberBox => rules.branch_member_box.state(),
            RuleId::SpamapBranchTubeSpec => rules.branch_tube_spec.state(),
            RuleId::SpamapBranchTubeBox => rules.branch_tube_box.state(),
            RuleId::SpamapBranchTubeCondition => rules.branch_tube_condition.state(),
            RuleId::SpamapBranchConnect => rules.branch_connect.state(),
            RuleId::SpamapBranchAttaBreak => rules.branch_atta_break.state(),
            RuleId::SpamapBranchFlags => rules.branch_flags.state(),
            RuleId::SpamapBranchHngtVariants => rules.branch_hngt_variants.state(),
            RuleId::SpamapBranchQueue => rules.branch_queue.state(),
            RuleId::SpamapBranchRecompute => rules.branch_recompute.state(),
            _ => SlotState::Confirmed,
        }
    }
}

/// A vector scaled to unit length, or `None` when it has no length.
fn unit(vector: [f64; 3]) -> Option<[f64; 3]> {
    let length = (vector[0] * vector[0] + vector[1] * vector[1] + vector[2] * vector[2]).sqrt();
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    Some([vector[0] / length, vector[1] / length, vector[2] / length])
}

/// A direction given in a frame's own axes, in the world's.
///
/// A direction takes the rotation only: the frame's origin moves points, not
/// directions (`mathlib/MVMULT` with a zero translation).
fn turn(frame: &WorldFrame, direction: [f64; 3]) -> [f64; 3] {
    let mut world = [0.0; 3];
    for (at, row) in world.iter_mut().zip(&frame.rotation) {
        *at = row[0] * direction[0] + row[1] * direction[1] + row[2] * direction[2];
    }
    unit(world).unwrap_or(direction)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_direction_with_no_length_has_no_unit_vector() {
        assert_eq!(unit([0.0, 0.0, 0.0]), None);
        assert_eq!(unit([f64::NAN, 0.0, 0.0]), None);
    }

    #[test]
    fn a_unit_vector_stays_a_unit_vector_and_a_long_one_is_scaled() {
        assert_eq!(unit([1.0, 0.0, 0.0]), Some([1.0, 0.0, 0.0]));
        let scaled = unit([3.0, 4.0, 0.0]).expect("a length");
        assert!((scaled[0] - 0.6).abs() < 1e-12);
        assert!((scaled[1] - 0.8).abs() < 1e-12);
        assert!((scaled[2]).abs() < 1e-12);
    }

    #[test]
    fn a_direction_takes_the_rotation_and_not_the_origin() {
        let frame = WorldFrame {
            rotation: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            origin_mm: [100.0, 200.0, 300.0],
        };
        assert_eq!(turn(&frame, [1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
    }

    /// The frame's rotation is orthonormal, so turning a unit direction leaves
    /// its length alone. Requirement 2.1 asks for exactly this, and it has to
    /// hold for any frame rather than for the identity.
    #[test]
    fn turning_a_unit_direction_about_z_keeps_it_a_unit_direction() {
        for degrees in [0.0f64, 30.0, 45.0, 90.0, 135.0, 180.0, -60.0, 359.0] {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let frame = WorldFrame {
                rotation: [[cos, -sin, 0.0], [sin, cos, 0.0], [0.0, 0.0, 1.0]],
                origin_mm: [0.0; 3],
            };
            for direction in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]] {
                let turned = turn(&frame, direction);
                let length =
                    (turned[0] * turned[0] + turned[1] * turned[1] + turned[2] * turned[2]).sqrt();
                assert!(
                    (length - 1.0).abs() <= 1e-12,
                    "{degrees}°: |{length} − 1| > 1e-12 for {direction:?}"
                );
            }
        }
    }

    /// A direction that is already a unit vector and a frame that is the
    /// identity: the answer is the input, bit for bit. This is what makes two
    /// calls with the same input answer the same bits — nothing is renormalised
    /// on a path where nothing moved.
    #[test]
    fn the_identity_frame_leaves_a_unit_direction_untouched() {
        for direction in [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.6, 0.8, 0.0]] {
            assert_eq!(turn(&WorldFrame::WORLD, direction), direction);
        }
    }

    /// The rule lists are in [`RuleId`] order, which is also the order a refusal
    /// lists them in: two refusals over the same set must compare equal.
    #[test]
    fn the_rule_lists_are_in_ruleid_order() {
        for list in [SEGMENT_RULES, MEMBER_END_RULES] {
            let mut sorted = list.to_vec();
            sorted.sort();
            assert_eq!(sorted, list.to_vec(), "{list:?} is not in RuleId order");
        }
        assert!(
            MEMBER_END_RULES.iter().all(|id| SEGMENT_RULES.contains(id)),
            "a rule the ends need is a rule a segment needs"
        );
    }
}
