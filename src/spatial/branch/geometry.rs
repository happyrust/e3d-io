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
    BranchGeometryError, CatalogueBreak, EntryKind, MemberEnds, PPoint, PartialSegment, TubeSegment,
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
use crate::spatial::SpatialState;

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
            out.push(segment.outcome?);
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
        Ok(order
            .into_iter()
            .map(|(element, kind)| {
                let outcome = if pending.is_empty() {
                    self.segment(state, element, kind)
                } else {
                    Err(BranchGeometryError::NeedsUnconfirmed(pending.clone()))
                };
                PartialSegment {
                    element,
                    kind,
                    outcome,
                }
            })
            .collect())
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
        self.component(state, member)?;
        Ok(())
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
        let mut cursor = self.catalogue.element(member, SPRE, spec)?;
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
                "TABITEM" => "PRTREF",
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
            let Some(target) = target else {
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
                element: member,
                attr: SPRE,
                value: RefNo::new(0, 0),
                cause: CatalogueBreak::BrokenLink {
                    at: member,
                    attr: SPRE,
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
        let noun = point
            .element_type()
            .map_err(|error| BranchGeometryError::Unevaluable {
                at: point.refno(),
                attr: "TYPE".to_string(),
                text: error.to_string(),
            })?;
        let env = self.param_env(state, member, component);
        let at = point.refno();
        let (own_mm, direction) = match noun.as_str() {
            // `PTCA` / `PTMI`: three coordinates and a stored `DIR` triple,
            // with `PTCDI` — the direction *specification* the schema also
            // calls PTCDI — for the points that carry one instead
            // (`spamap.branch.member_box`, "PTCA 的 `DIR` 是 `[0,1,0]`").
            "PTCA" | "PTMI" => {
                let own = [
                    self.number(point, "PX", &env)?,
                    self.number(point, "PY", &env)?,
                    self.number(point, "PZ", &env)?,
                ];
                (own, self.point_direction(point, &env)?)
            }
            // `PTAX`: a distance along an axis specification. The point sits
            // at `PDIS` along that axis, and the axis is the direction too.
            "PTAX" => {
                let distance = self.number(point, "PDIS", &env)?;
                let axis = self.axis_direction(point, "PAXI", &env)?;
                let own = [axis[0] * distance, axis[1] * distance, axis[2] * distance];
                (own, axis)
            }
            // `PTPOS`: the position is a stored PML *position* expression
            // (`PTCPOS`), not three numbers. `catalogue_pml` answers one
            // scalar, so a vector is out of its reach: this is the noun the
            // design names as `Unevaluable` rather than guessed
            // (`docs/evidence/2026-11-04-spamap-branch-member.md`, the
            // member_box section's point-noun census).
            "PTPOS" => {
                let text = point
                    .attribute("PTCPOS")
                    .ok()
                    .flatten()
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "unset".to_string());
                return Err(BranchGeometryError::Unevaluable {
                    at,
                    attr: "PTCPOS".to_string(),
                    text,
                });
            }
            other => {
                return Err(BranchGeometryError::Unevaluable {
                    at,
                    attr: "TYPE".to_string(),
                    text: format!("point noun {other} is not read here"),
                })
            }
        };
        // `PBOR` is a bore, and the corpus stores it as a formula rather than a
        // number: `src/db_param_env.rs`'s header measures `PTAX.PBOR = PARAM 1`
        // at 115 places, and `PARAM n` asks the catalogue component's `PARA`.
        // A component without one therefore cannot answer, and the 0.0 this
        // used to fold every miss into is not "no bore" — it is a diameter a
        // caller hands to a TubeSpec. Requirement 2.6 makes the miss the error,
        // through the same reader every other number here goes through.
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

    /// An axis specification as a unit vector.
    fn axis_direction(
        &self,
        point: &DbElement,
        attr: &'static str,
        env: &DesignHostParamEnv<'_>,
    ) -> Result<[f64; 3], BranchGeometryError> {
        let words = self.words(point, attr)?;
        let direction =
            axis_spec::direction(&words, env).ok_or_else(|| BranchGeometryError::Unevaluable {
                at: point.refno(),
                attr: attr.to_string(),
                text: format!("{words:?}"),
            })?;
        Self::refuse_tube_stand_in(env, point.refno(), attr)?;
        Ok(direction)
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
            Ok(AttributeNumber::NotNumeric) => return Err(unevaluable("not a number".to_string())),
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
    fn param_env<'s>(
        &'s self,
        state: &'s dyn SpatialState,
        member: RefNo,
        component: &DbElement,
    ) -> DesignHostParamEnv<'s> {
        DesignHostParamEnv::with_design_host(
            Some(Box::new(StateDesignHost::new(
                state,
                member,
                self.templates,
                None,
            ))),
            Some(component.clone()),
        )
    }

    /// One segment of a tree, by the rules.
    ///
    /// Unreachable while any of [`SEGMENT_RULES`] is pending, which is every
    /// one of them today: [`BranchGeometry::segments_partial`] answers
    /// `NeedsUnconfirmed` before it gets here. It refuses rather than guesses
    /// so that a rule confirmed one at a time cannot make this answer look like
    /// a read result.
    fn segment(
        &self,
        _state: &dyn SpatialState,
        _element: RefNo,
        _kind: EntryKind,
    ) -> Result<TubeSegment, BranchGeometryError> {
        Err(BranchGeometryError::NeedsUnconfirmed(
            SEGMENT_RULES.to_vec(),
        ))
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
