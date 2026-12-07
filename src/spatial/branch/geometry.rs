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

use super::cat_box::CatalogueBoxResult;
use super::catalogue::CatalogueSource;
use super::design_host::state_param_env;
use super::{
    BranchGeometryError, CatalogueBreak, ConnectInputs, ElementPPoint, EntryKind, MemberEnds,
    PPoint, PartialSegment, SegmentFacts, SpecInputs, TubeSegment,
};
use crate::core_rules::{RuleId, RuleSet, SlotState};
use crate::db_element::DbElement;
use crate::db_param_env::DesignHostParamEnv;
use crate::record::catalogue_eval::AttributeNumber;
use crate::record::descriptor::DescriptorValue;
use crate::record::template::TemplateProvider;
use crate::record::{axis_spec, direction_spec};
use crate::refno::RefNo;
use crate::spatial::aabb::{self, ChainComposer, FrameOutcome, WorldFrame};
use crate::spatial::rules::records_its_members;
use crate::spatial::{SpatialState, Walk};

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

/// The point nouns whose coordinates this reader knows how to work out.
///
/// The list is the one the corpus actually reaches through a Branch_Member's
/// spec (`tests/spamap_branch_geometry_real.rs` prints the census); a point of
/// any other noun is `Unevaluable` rather than a guessed position.
const KNOWN_POINTS: &[&str] = &["PTCA", "PTAX", "PTMI", "PTPOS"];

use super::BRANCH_SEGMENT_RULES as SEGMENT_RULES;

/// The branch rules `member_ends` needs: which two points, and the HNGT
/// attribute choice that says which spec attribute a member has.
const MEMBER_END_RULES: &[RuleId] = &[
    RuleId::SpamapBranchMemberBox,
    RuleId::SpamapBranchHngtVariants,
];

/// The read side of a Branch_Tree.
///
/// `composer` is the phase-3 [`ChainComposer`] — the same one the built-in AABB
/// uses, so a member's pose and its P points are composed by one piece of
/// arithmetic rather than two that could drift.
pub struct BranchGeometry<'r> {
    rules: &'r RuleSet,
    pub(super) catalogue: &'r CatalogueSource,
    composer: &'r ChainComposer<'r>,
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
        composer: &'r ChainComposer<'r>,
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

    /// Evaluate P point `number` for any catalogue-referenced design element
    /// (`Branch_Member` via `SPRE` or `NOZZ`/equipment via `CATR`), returning
    /// its world pose, bore, and optional `PCON` connection code.
    pub fn element_p_point(
        &self,
        state: &dyn SpatialState,
        element: RefNo,
        number: i32,
    ) -> Result<ElementPPoint, BranchGeometryError> {
        let frame = self.member_frame(state, element)?;
        let component = self.element_component(state, element)?;
        let point_el = self.point_element(element, &component, number)?;
        let env = self.param_env(state, element, &component);
        let point = self.read_point_with_env(element, &component, &point_el, &frame, &env)?;
        let connection = self.point_connection(&point_el, &env);
        Ok(ElementPPoint { point, connection })
    }

    fn point_connection(&self, point_el: &DbElement, env: &DesignHostParamEnv<'_>) -> Option<String> {
        let normalize_code = |s: &str| -> Option<String> {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("UNSET") {
                None
            } else {
                Some(trimmed.to_string())
            }
        };
        match point_el.attribute("PCON").ok().flatten() {
            Some(DescriptorValue::Word { text: Some(t), .. }) => {
                if let Some(code) = normalize_code(&t) {
                    return Some(code);
                }
            }
            Some(DescriptorValue::Word { raw, text: None }) if raw != 0 => {
                if let Some(code) = e3d_attlib::db1_dehash(raw).and_then(|s| normalize_code(&s)) {
                    return Some(code);
                }
            }
            _ => {}
        }
        if let Ok(AttributeNumber::Stored(v) | AttributeNumber::Evaluated { value: v, .. }) =
            point_el.get_number("PCON", env)
        {
            if v.is_finite() && v > 0.0 && v <= u32::MAX as f64 {
                let raw = v.round() as u32;
                if raw != 0 {
                    if let Some(code) = e3d_attlib::db1_dehash(raw).and_then(|s| normalize_code(&s)) {
                        return Some(code);
                    }
                }
            }
        }
        None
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
        let env = self.param_env(state, member, &component);
        let mut points = Vec::new();
        for point in listed {
            points.push(self.read_point_with_env(member, &component, &point, &frame, &env)?);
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
        let walked = self.segments_partial(state, owner)?;
        let mut out = Vec::with_capacity(walked.len());
        for segment in walked {
            let tube = segment.outcome?;
            if matches!(tube.holds, Err(super::SegmentFailure::NotTubeComponent)) {
                self.catalogue_reach(state, tube.element)?;
            }
            out.push(tube);
        }
        Ok(out)
    }

    /// Single-walk evaluation for [`super::codec::BranchCodec`]: walks segments
    /// once and attaches precomputed k = 0 snapshots whenever requested or when
    /// `SEGMENT_RULES` are pending.
    pub(crate) fn walk_tree_with_k0(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
        need_k0: &dyn Fn(RefNo) -> bool,
    ) -> Result<Vec<WalkedElement>, BranchGeometryError> {
        self.walk_branch_internal(state, owner, Some(need_k0))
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
        self.walk_branch_internal(state, owner, None)
            .map(|items| items.into_iter().map(|item| item.segment).collect())
    }

    fn walk_branch_internal(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
        need_k0: Option<&dyn Fn(RefNo) -> bool>,
    ) -> Result<Vec<WalkedElement>, BranchGeometryError> {
        let order = self.walk_order(state, owner)?;
        let pending = self.pending(SEGMENT_RULES);
        if !pending.is_empty() {
            return Ok(order
                .into_iter()
                .map(|(element, kind)| {
                    let k0 = if kind != EntryKind::Head && need_k0.is_some() {
                        Some(self.build_k0_snapshot(state, element, None, None))
                    } else {
                        None
                    };
                    WalkedElement {
                        segment: PartialSegment {
                            element,
                            kind,
                            outcome: Err(BranchGeometryError::NeedsUnconfirmed(pending.clone())),
                        },
                        k0,
                    }
                })
                .collect());
        }
        self.walk_segments(state, owner, &order, need_k0)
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

    fn catalogue_reach(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
    ) -> Result<(), BranchGeometryError> {
        self.assert_branch_member(state, member)?;
        if let Some(spre) = Self::optional_ref_attr(state, member, SPRE)? {
            self.catalogue.resolve_component(member, SPRE, spre)?;
        }
        Ok(())
    }

    fn resolve_optional_scom(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
    ) -> Result<Option<DbElement>, BranchGeometryError> {
        match Self::optional_ref_attr(state, member, SPRE)? {
            Some(spre) => self.catalogue.resolve_component(member, SPRE, spre).map(Some),
            None => Ok(None),
        }
    }

    fn inspect_member_box_with(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
        scom_res: &Result<Option<DbElement>, BranchGeometryError>,
        frame_cell: &mut Option<Result<WorldFrame, BranchGeometryError>>,
    ) -> Result<CatalogueBoxResult, BranchGeometryError> {
        let Some(scom) = (match scom_res {
            Ok(opt) => opt.as_ref(),
            Err(err) => return Err(err.clone()),
        }) else {
            return Ok(CatalogueBoxResult {
                has_catalogue_box: false,
                aabb_mm: None,
                flags: 0,
            });
        };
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
            if !primitives.is_empty() {
                let has_ispe = Self::optional_ref_attr(state, member, "ISPE")
                    .ok()
                    .flatten()
                    .is_some();
                let frame_res = frame_cell.get_or_insert_with(|| self.member_frame(state, member));
                let frame = match frame_res {
                    Ok(frame) => *frame,
                    Err(err) => return Err(err.clone()),
                };
                return self.mbxcat_box(state, member, scom, &primitives, &frame, has_ispe);
            }
        }
        if state.noun(member) == Some(db1_hash("BEND")) {
            return Ok(CatalogueBoxResult {
                has_catalogue_box: true,
                aabb_mm: None,
                flags: 2,
            });
        }
        Ok(CatalogueBoxResult {
            has_catalogue_box: false,
            aabb_mm: None,
            flags: 0,
        })
    }

    fn build_k0_snapshot(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
        pre_scom: Option<&Result<Option<DbElement>, BranchGeometryError>>,
        pre_frame: Option<&Result<WorldFrame, BranchGeometryError>>,
    ) -> MemberK0Snapshot {
        let mut owned_scom = None;
        let scom_res = match pre_scom {
            Some(res) => res,
            None => owned_scom.insert(self.resolve_optional_scom(state, member)),
        };
        let catalogue_reach = match self.assert_branch_member(state, member) {
            Err(err) => Err(err),
            Ok(()) => match scom_res {
                Ok(_) => Ok(()),
                Err(err) => Err(err.clone()),
            },
        };
        let mut frame_cell = pre_frame.cloned();
        let catalogue_box = self.inspect_member_box_with(state, member, scom_res, &mut frame_cell);
        let origin_mm = match frame_cell.get_or_insert_with(|| self.member_frame(state, member)) {
            Ok(frame) => Ok(Some(frame.origin_mm)),
            Err(BranchGeometryError::NoWorld { .. }) => Ok(None),
            Err(err) => Err(err.clone()),
        };
        MemberK0Snapshot {
            catalogue_reach,
            origin_mm,
            catalogue_box,
        }
    }

    /// Core3D `dbboxlib/BOXELE` box type 24 for a design element outside any
    /// branch tree (a NOZZ): `MBXCMP` reaches its SPRE's component and
    /// `MBXCAT` boxes the component's geometry set in the element's own world
    /// frame. `has_catalogue_box` is false when the component has no `GMRE`
    /// primitives; `aabb_mm` is `None` when none of them gave a box, where
    /// `BOXELE` falls back to `MBXPOI` at the element's origin.
    pub(crate) fn design_catalogue_box(
        &self,
        state: &dyn SpatialState,
        element: RefNo,
    ) -> Result<(CatalogueBoxResult, WorldFrame), BranchGeometryError> {
        // MBXCMP reads SPRE and, where the element has none, CATR (NOZZ).
        let scom = match Self::optional_ref_attr(state, element, SPRE)? {
            Some(spre) => self.catalogue.resolve_component(element, SPRE, spre).map(Some),
            None => match Self::optional_ref_attr(state, element, "CATR")? {
                Some(catr) => self.catalogue.resolve_component(element, "CATR", catr).map(Some),
                None => Ok(None),
            },
        };
        let mut frame_cell = None;
        let result = self.inspect_member_box_with(state, element, &scom, &mut frame_cell)?;
        let frame = frame_cell.unwrap_or_else(|| self.member_frame(state, element))?;
        Ok((result, frame))
    }

    /// The World_AABB and k = 0 flags `BOXELE` box type 24 gives a design
    /// element with a catalogue (a NOZZ): [`Self::design_catalogue_box`], or
    /// `MBXPOI` at its origin when the geometry set boxes nothing. The flags
    /// are `BOXELE`'s OBST bit of the element (n = 86–88) and the bits
    /// `MBXCAT` adds from its primitives, all cleared where `MPBOX` does not
    /// enable them. `None` when the element's flags cannot be told.
    #[doc(hidden)]
    pub fn design_element_box(
        &self,
        state: &dyn SpatialState,
        element: RefNo,
    ) -> Result<Option<([f64; 6], u32)>, BranchGeometryError> {
        let (result, frame) = self.design_catalogue_box(state, element)?;
        let aabb = result.aabb_mm.unwrap_or_else(|| {
            let [x, y, z] = frame.origin_mm;
            [x, y, z, x, y, z]
        });
        let Some(enabled) = crate::spatial::rules::flags_enabled(element, state)? else { return Ok(None) };
        let flags = if enabled { crate::spatial::rules::obst_bit(element, state, 2)? | result.flags } else { 0 };
        Ok(Some((aabb, flags)))
    }

    /// The member's world frame, by the phase-3 composer.
    pub(super) fn member_frame(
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
        self.catalogue.resolve_component(member, SPRE, spec)
    }

    fn element_component(
        &self,
        state: &dyn SpatialState,
        element: RefNo,
    ) -> Result<DbElement, BranchGeometryError> {
        if let Some(spre) = Self::optional_ref_attr(state, element, SPRE)? {
            return self.catalogue.resolve_component(element, SPRE, spre);
        }
        let catr = self.reference(state, element, "CATR")?;
        self.catalogue.resolve_component(element, "CATR", catr)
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
    pub(super) fn point_element(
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
        self.read_point_with_env(member, component, point, frame, &env)
    }

    fn read_point_with_env(
        &self,
        member: RefNo,
        component: &DbElement,
        point: &DbElement,
        frame: &WorldFrame,
        env: &DesignHostParamEnv<'_>,
    ) -> Result<PPoint, BranchGeometryError> {
        let (own_mm, direction) = self.local_point_pose(member, component, point, env, 0)?;
        let at = point.refno();
        let bore_mm = self.number(point, "PBOR", env)?;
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
                let own = aabb::vec_add_scaled(origin, axis, distance);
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
    pub(super) fn axis_origin_and_direction(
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
    pub(super) fn param_env<'s>(
        &'s self,
        state: &'s dyn SpatialState,
        member: RefNo,
        component: &DbElement,
    ) -> DesignHostParamEnv<'s> {
        state_param_env(state, member, self.catalogue, self.templates, component)
    }

    /// Walk `order` as `MPBXBR` @ `0x102FC293` does: tail attributes on the
    /// owner seed the previous point, each member steps toward the head, and
    /// the owner's head tube closes the pass (`walk.md` 2.2–2.5).
    fn walk_segments(
        &self,
        state: &dyn SpatialState,
        owner: RefNo,
        order: &[(RefNo, EntryKind)],
        need_k0: Option<&dyn Fn(RefNo) -> bool>,
    ) -> Result<Vec<WalkedElement>, BranchGeometryError> {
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
            return Ok(Self::all_pending_walked(
                order,
                vec![RuleId::SpamapBranchHngtVariants],
                |element, kind| {
                    (kind != EntryKind::Head && need_k0.is_some())
                        .then(|| self.build_k0_snapshot(state, element, None, None))
                },
            ));
        };
        let Some(branch_attrs) = hngt_fn(owner_noun) else {
            return Ok(Self::all_pending_walked(
                order,
                vec![RuleId::SpamapBranchHngtVariants],
                |element, kind| {
                    (kind != EntryKind::Head && need_k0.is_some())
                        .then(|| self.build_k0_snapshot(state, element, None, None))
                },
            ));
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

        let mut ctx = WalkContext {
            state,
            spec_attr: branch_attrs.member_spec,
            posf_hash: POSF_HASH,
            orif_hash: ORIF_HASH,
            hvac_duct_bypass: Self::hvac_has_duct_shape(state, owner),
            prev_point: PPoint {
                number: 0,
                catalogue: owner,
                position_mm: owner_frame.point(tpos),
                direction: tdir_world,
                bore_mm: tbor,
            },
            prev_pos_ok: ltai,
            prev_ori_ok: ltai && tail_has_dir,
            prev_valid: true,
        };

        let mut out = Vec::with_capacity(order.len());
        for &(element, kind) in order {
            let mut walk = Walk::default();
            let want_k0 = kind != EntryKind::Head
                && need_k0.is_some_and(|predicate| predicate(element));
            let walked = match kind {
                EntryKind::Tube => {
                    self.step_member(&mut ctx, element, &mut walk, want_k0, need_k0.is_some())
                }
                EntryKind::Head => WalkedElement {
                    segment: PartialSegment {
                        element,
                        kind,
                        outcome: self.step_head(
                            &ctx,
                            owner,
                            &owner_frame,
                            branch_attrs.head_spec,
                            &mut walk,
                        ),
                    },
                    k0: None,
                },
                EntryKind::Member => unreachable!("walk_order yields Tube and Head only"),
            };
            out.push(walked);
        }
        Ok(out)
    }

    /// `sub_108C7410` + `sub_108D13F0` @ `0x108D13F0` (`Core3D.dll`): true
    /// only when `owner` is inside an `HVAC` hierarchy AND has a non-empty
    /// `HDSHAP`. Non-`HVAC` (piping / hanger) branches always return `false`.
    fn hvac_has_duct_shape(state: &dyn SpatialState, owner: RefNo) -> bool {
        let hvac = db1_hash("HVAC");
        let mut cur = Some(owner);
        let mut under_hvac = false;
        for _ in 0..64 {
            let Some(r) = cur else {
                break;
            };
            if state.noun(r) == Some(hvac) {
                under_hvac = true;
                break;
            }
            cur = state.owner(r);
        }
        if !under_hvac {
            return false;
        }
        matches!(
            state.attr(owner, db1_hash("HDSHAP")),
            Ok(Some(DescriptorValue::Text(s))) if !s.is_empty()
        ) || matches!(
            state.attr(owner, db1_hash("HDSHAP")),
            Ok(Some(DescriptorValue::Word { raw, .. })) if raw != 0
        )
    }

    fn step_member(
        &self,
        ctx: &mut WalkContext<'_>,
        member: RefNo,
        walk: &mut Walk,
        want_k0: bool,
        allow_reach_on_pending: bool,
    ) -> WalkedElement {
        let mut scom_res: Option<Result<Option<DbElement>, BranchGeometryError>> = None;
        let mut frame_res: Option<Result<WorldFrame, BranchGeometryError>> = None;
        let outcome = self.step_member_outcome(
            ctx,
            member,
            walk,
            &mut scom_res,
            &mut frame_res,
        );
        let need_snapshot = want_k0
            || (allow_reach_on_pending && matches!(outcome, Err(BranchGeometryError::NeedsUnconfirmed(_))));
        let k0 = need_snapshot.then(|| {
            self.build_k0_snapshot(ctx.state, member, scom_res.as_ref(), frame_res.as_ref())
        });
        WalkedElement {
            segment: PartialSegment {
                element: member,
                kind: EntryKind::Tube,
                outcome,
            },
            k0,
        }
    }

    fn step_member_outcome(
        &self,
        ctx: &mut WalkContext<'_>,
        member: RefNo,
        walk: &mut Walk,
        scom_slot: &mut Option<Result<Option<DbElement>, BranchGeometryError>>,
        frame_slot: &mut Option<Result<WorldFrame, BranchGeometryError>>,
    ) -> Result<TubeSegment, BranchGeometryError> {
        let state = ctx.state;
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

        let scom_res = scom_slot.insert(self.resolve_optional_scom(state, member));
        let component = match scom_res {
            Ok(comp) => comp.as_ref(),
            Err(err) => {
                ctx.prev_valid = false;
                return Err(err.clone());
            }
        };

        let member_frame = match frame_slot.insert(self.member_frame(state, member)) {
            Ok(frame) => *frame,
            Err(err) => return Err(err.clone()),
        };
        let cur_pos_ok = Self::bool_attr(state, member, ctx.posf_hash)?.unwrap_or(true);
        let cur_ori_ok = Self::bool_attr(state, member, ctx.orif_hash)?.unwrap_or(true);

        let (arri_opt, leav_opt) = match component {
            Some(comp) => {
                let arri = match self.optional_point(state, member, comp, ARRI, &member_frame) {
                    Ok(pt) => pt,
                    Err(err) => {
                        ctx.prev_valid = false;
                        return Err(err);
                    }
                };
                let leav = match self.optional_point(state, member, comp, LEAV, &member_frame) {
                    Ok(pt) => pt,
                    Err(err) => {
                        if let Some(arri) = arri {
                            ctx.prev_point = arri;
                            ctx.prev_valid = true;
                            ctx.prev_pos_ok = cur_pos_ok;
                            ctx.prev_ori_ok = cur_ori_ok;
                        } else {
                            ctx.prev_valid = false;
                        }
                        return Err(err);
                    }
                };
                (arri, leav)
            }
            None => (None, None),
        };

        let member_spec_ref = Self::optional_ref_attr(state, member, ctx.spec_attr)?;

        // Advance `MPBXBR` previous-point state (`n = 203–218`) before any
        // error from the current segment's `LSTU` check, so this member's own
        // valid `ARRI` seeds the next chain member cleanly.
        let prev_pt_snapshot = ctx.prev_point;
        let prev_pos_snapshot = ctx.prev_pos_ok;
        let prev_ori_snapshot = ctx.prev_ori_ok;
        let prev_valid_snapshot = ctx.prev_valid;

        if let Some(arri) = arri_opt {
            ctx.prev_point = arri;
            ctx.prev_valid = true;
        } else {
            ctx.prev_valid = false;
        }
        ctx.prev_pos_ok = cur_pos_ok;
        ctx.prev_ori_ok = cur_ori_ok;

        let mut ends_mm = None;
        let mut connected = false;
        let mut resolved_spec = None;

        if let (true, Some(leav)) = (prev_valid_snapshot, leav_opt) {
            let pair = [prev_pt_snapshot.position_mm, leav.position_mm];
            ends_mm = Some(pair);
            let distance2 = aabb::vec_len_sq(aabb::vec_sub(pair[1], pair[0]));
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
                    this: leav,
                    this_pos_ok: cur_pos_ok,
                    this_ori_ok: cur_ori_ok,
                    hvac_duct_shapes_match: ctx.hvac_duct_bypass,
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
                        resolved_spec =
                            self.eval_tube_spec(state, member, ctx.spec_attr, spec_ref, walk)?;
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

    fn step_head(
        &self,
        ctx: &WalkContext<'_>,
        owner: RefNo,
        owner_frame: &WorldFrame,
        head_spec_attr: &'static str,
        walk: &mut Walk,
    ) -> Result<TubeSegment, BranchGeometryError> {
        let state = ctx.state;
        let Some(cond_fn) = walk.take(
            RuleId::SpamapBranchTubeCondition,
            &self.rules.branch_tube_condition,
        ) else {
            return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                walk.pending.clone(),
            )));
        };

        if !ctx.prev_valid {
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
            previous: ctx.prev_point,
            previous_pos_ok: ctx.prev_pos_ok,
            previous_ori_ok: ctx.prev_ori_ok,
            this: head_point,
            this_pos_ok: lhea,
            this_ori_ok: lhea && head_has_dir,
            hvac_duct_shapes_match: ctx.hvac_duct_bypass,
        };
        let Some(connected) = connect_fn(&conn_in) else {
            walk.need(RuleId::SpamapBranchConnect);
            return Err(BranchGeometryError::NeedsUnconfirmed(Walk::sorted(
                walk.pending.clone(),
            )));
        };

        let ends = [ctx.prev_point.position_mm, head_point.position_mm];
        let distance2 = aabb::vec_len_sq(aabb::vec_sub(ends[1], ends[0]));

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
        // reports `CatalogueUnreachable` rather than `NoSpec` (requirement 6.8),
        // and pass the resolved SCOM directly to avoid walking the chain twice.
        let scom = self.catalogue.resolve_component(design_element, attr, spec_ref)?;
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
            resolved_scom: Some(&scom),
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

    fn all_pending_walked(
        order: &[(RefNo, EntryKind)],
        pending: Vec<RuleId>,
        mut build_k0: impl FnMut(RefNo, EntryKind) -> Option<MemberK0Snapshot>,
    ) -> Vec<WalkedElement> {
        order
            .iter()
            .map(|&(element, kind)| WalkedElement {
                segment: PartialSegment {
                    element,
                    kind,
                    outcome: Err(BranchGeometryError::NeedsUnconfirmed(pending.clone())),
                },
                k0: build_k0(element, kind),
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
            .filter(|id| self.rules.state(*id) == SlotState::Pending)
            .collect()
    }
}

/// Precomputed k = 0 snapshot produced alongside a member's segment during
/// a single branch walk.
pub(crate) struct MemberK0Snapshot {
    pub catalogue_reach: Result<(), BranchGeometryError>,
    pub origin_mm: Result<Option<[f64; 3]>, BranchGeometryError>,
    pub catalogue_box: Result<CatalogueBoxResult, BranchGeometryError>,
}

/// One element yielded by [`BranchGeometry::walk_tree_with_k0`].
pub(crate) struct WalkedElement {
    pub segment: PartialSegment,
    pub k0: Option<MemberK0Snapshot>,
}

struct WalkContext<'a> {
    state: &'a dyn SpatialState,
    spec_attr: &'static str,
    posf_hash: u32,
    orif_hash: u32,
    hvac_duct_bypass: bool,
    prev_point: PPoint,
    prev_pos_ok: bool,
    prev_ori_ok: bool,
    prev_valid: bool,
}

/// A vector scaled to unit length, or `None` when it has no length.
fn unit(vector: [f64; 3]) -> Option<[f64; 3]> {
    aabb::normalize(vector, 0.0)
}

/// A direction given in a frame's own axes, in the world's.
///
/// A direction takes the rotation only: the frame's origin moves points, not
/// directions (`mathlib/MVMULT` with a zero translation).
fn turn(frame: &WorldFrame, direction: [f64; 3]) -> [f64; 3] {
    unit(aabb::rotate_vec(&frame.rotation, direction)).unwrap_or(direction)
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

    #[test]
    fn world_frame_inverse_round_trips_point_and_dir() {
        let (sin, cos) = 34.0_f64.to_radians().sin_cos();
        let frame = WorldFrame {
            rotation: [[cos, -sin, 0.0], [sin, cos, 0.0], [0.0, 0.0, 1.0]],
            origin_mm: [1200.5, -3400.25, 780.0],
        };
        let local_pt = [100.0, -50.0, 25.0];
        let world_pt = frame.point(local_pt);
        let back_pt = frame.inverse_point(world_pt);
        for i in 0..3 {
            assert!((back_pt[i] - local_pt[i]).abs() < 1e-10);
        }
        let local_dir = [0.6, 0.8, 0.0];
        let world_dir = turn(&frame, local_dir);
        let back_dir = frame.inverse_dir(world_dir);
        for i in 0..3 {
            assert!((back_dir[i] - local_dir[i]).abs() < 1e-10);
        }
    }

    #[test]
    fn ams_cross_db_nozzle_p1_matches_e3d_probe_d() {
        use std::path::Path;
        use crate::spatial::state::ReadState;
        let db = Path::new(r"D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000\ams7997_0001");
        let cat5052 = Path::new(r"D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000\ams5052_0001");
        let cat5053 = Path::new(r"D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000\ams5053_0001");
        if !db.exists() || !cat5052.exists() || !cat5053.exists() {
            return;
        }
        let schema = crate::SchemaPack::open("schema/e3d31").unwrap();
        let attlib = e3d_attlib::AttlibData::parse_file(schema.attlib().unwrap()).unwrap();
        let templates =
            TemplateProvider::open(schema.template("DESI").unwrap(), None).unwrap();
        let state = ReadState::open(
            db,
            crate::session::SessionSelector::Latest,
            attlib,
            templates,
        )
        .unwrap();
        let mut source = CatalogueSource::new(&schema).unwrap();
        source.mount(cat5052).unwrap();
        source.mount(cat5053).unwrap();
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(&rules);
        let reader = BranchGeometry::new(&rules, &source, &composer);
        let ep = reader
            .element_p_point(&state, RefNo::new(24381, 57710), 1)
            .unwrap();
        let expected_pos = [9765.34995042361, 9341.290308035961, -4004.8];
        let expected_dir = [-0.5591929034707469, 0.8290375725550416, 0.0];
        for i in 0..3 {
            assert!(
                (ep.point.position_mm[i] - expected_pos[i]).abs() < 0.05,
                "pos[{i}] got {} want {}",
                ep.point.position_mm[i],
                expected_pos[i]
            );
            assert!(
                (ep.point.direction[i] - expected_dir[i]).abs() < 1e-4,
                "dir[{i}] got {} want {}",
                ep.point.direction[i],
                expected_dir[i]
            );
        }
        assert_eq!(ep.point.bore_mm, 65.0);
        assert_eq!(ep.connection.as_deref(), Some("FBD"));
    }
}
