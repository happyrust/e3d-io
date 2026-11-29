//! A synthetic Branch_Tree as a [`SpatialState`]
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 4.4).
//!
//! Property 1, 2 and 4 need a tree whose shape the test chooses — 0 to 12
//! members, members that are ATTA and members that are not, two members at the
//! same point, an owner chain with a random rotation — and none of that can be
//! made by writing to a sample database. So the tree is built in memory and
//! only its *catalogue* references are real: every member's `SPRE` is a
//! reference taken from the pinned snapshot, which is what makes the P points
//! come out of the real evaluator.
//!
//! The owner chain is `WORL → SITE → ZONE → BRAN`, each link with its own POS
//! and ORI, so a frame the composer gets wrong shows up as a wrong position
//! rather than as a tree that happens to sit at the origin.

#![allow(dead_code)]

use std::collections::BTreeMap;

use e3d_attlib::db1_hash;
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::refno::RefNo;
use e3d_io::spatial::{SpatialState, UndecodableAttr};

/// The world element every chain in these tests hangs from.
pub const WORLD: RefNo = RefNo::new(16_192, 0);
pub const SITE: RefNo = RefNo::new(24_384, 90_001);
pub const ZONE: RefNo = RefNo::new(24_384, 90_002);

/// One element of the synthetic tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub noun: u32,
    pub owner: Option<RefNo>,
    pub attrs: BTreeMap<u32, DescriptorValue>,
    /// The members in file order. `None` means "this state cannot list them",
    /// which is a case requirement 2.2 has an answer for.
    pub members: Option<Vec<RefNo>>,
}

impl Element {
    fn new(noun: &str, owner: Option<RefNo>) -> Self {
        Self {
            noun: db1_hash(noun),
            owner,
            attrs: BTreeMap::new(),
            members: Some(Vec::new()),
        }
    }
}

/// A Branch_Tree in memory: the elements, and the owner chain's poses.
#[derive(Debug, Clone, Default)]
pub struct BranchTree {
    elements: BTreeMap<RefNo, Element>,
}

/// A pose: a translation in millimetres and a rotation about z, in degrees.
///
/// One angle is enough to make a frame distinguishable from the identity — the
/// composer composes rotations, so a single-turn pose still catches an origin
/// applied to a direction or a rotation applied twice — and it keeps the
/// expected position something a test can write down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub pos_mm: [f64; 3],
    pub turn_z_deg: f64,
}

impl Pose {
    pub const ORIGIN: Pose = Pose {
        pos_mm: [0.0; 3],
        turn_z_deg: 0.0,
    };

    pub fn at(pos_mm: [f64; 3], turn_z_deg: f64) -> Self {
        Self { pos_mm, turn_z_deg }
    }

    /// The rotation this pose's angle gives, as a row-major matrix.
    pub fn rotation(&self) -> [[f64; 3]; 3] {
        let angle = self.turn_z_deg.to_radians();
        let (sin, cos) = angle.sin_cos();
        [[cos, -sin, 0.0], [sin, cos, 0.0], [0.0, 0.0, 1.0]]
    }

    /// The world position of a point given in this pose's own axes, when the
    /// pose sits at the world origin's chain of zero poses.
    pub fn point(&self, own_mm: [f64; 3]) -> [f64; 3] {
        let rotation = self.rotation();
        let mut world = self.pos_mm;
        for (at, row) in world.iter_mut().zip(&rotation) {
            *at += row[0] * own_mm[0] + row[1] * own_mm[1] + row[2] * own_mm[2];
        }
        world
    }
}

impl BranchTree {
    /// A tree with WORL, a SITE and a ZONE, each posed as given.
    pub fn with_owners(site: Pose, zone: Pose) -> Self {
        let mut tree = Self::default();
        tree.elements.insert(WORLD, Element::new("WORL", None));
        tree.put_pose(SITE, "SITE", WORLD, site);
        tree.put_pose(ZONE, "ZONE", SITE, zone);
        tree
    }

    /// A tree whose owners all sit at the origin.
    pub fn flat() -> Self {
        Self::with_owners(Pose::ORIGIN, Pose::ORIGIN)
    }

    fn put_pose(&mut self, refno: RefNo, noun: &str, owner: RefNo, pose: Pose) -> &mut Self {
        let element = self
            .elements
            .entry(refno)
            .or_insert_with(|| Element::new(noun, Some(owner)));
        element.noun = db1_hash(noun);
        element.owner = Some(owner);
        element.attrs.insert(
            db1_hash("POS"),
            DescriptorValue::RealArray(pose.pos_mm.to_vec()),
        );
        element.attrs.insert(
            db1_hash("ORI"),
            DescriptorValue::RealArray(vec![0.0, 0.0, pose.turn_z_deg]),
        );
        self
    }

    /// A Branch_Owner of `noun` under the ZONE, posed as given, with no
    /// members yet.
    pub fn owner(mut self, refno: RefNo, noun: &str, pose: Pose) -> Self {
        self.put_pose(refno, noun, ZONE, pose);
        self
    }

    /// A member of `owner`, of `noun`, with the given `SPRE` and point numbers.
    ///
    /// The member's own pose is the owner's origin, so the point a test reads
    /// back is the catalogue point moved by the owner's frame alone.
    pub fn member(
        mut self,
        refno: RefNo,
        noun: &str,
        owner: RefNo,
        spec: RefNo,
        arri: i32,
        leav: i32,
    ) -> Self {
        self.put_pose(refno, noun, owner, Pose::ORIGIN);
        let element = self.elements.get_mut(&refno).expect("just inserted");
        element
            .attrs
            .insert(db1_hash("SPRE"), DescriptorValue::RefNo(spec));
        element.attrs.insert(
            db1_hash("ARRI"),
            DescriptorValue::Word {
                raw: arri as u32,
                text: None,
            },
        );
        element.attrs.insert(
            db1_hash("LEAV"),
            DescriptorValue::Word {
                raw: leav as u32,
                text: None,
            },
        );
        let branch = self
            .elements
            .get_mut(&owner)
            .expect("a member needs an owner already in the tree");
        branch.members.get_or_insert_with(Vec::new).push(refno);
        self
    }

    /// The same member without a pose: an element the composer cannot place.
    pub fn unposed(mut self, refno: RefNo, noun: &str, owner: RefNo, spec: RefNo) -> Self {
        self.put_pose(refno, noun, owner, Pose::ORIGIN);
        let element = self.elements.get_mut(&refno).expect("just inserted");
        element.attrs.remove(&db1_hash("POS"));
        element.attrs.remove(&db1_hash("ORI"));
        element
            .attrs
            .insert(db1_hash("SPRE"), DescriptorValue::RefNo(spec));
        let branch = self
            .elements
            .get_mut(&owner)
            .expect("owner already in the tree");
        branch.members.get_or_insert_with(Vec::new).push(refno);
        self
    }

    /// The same member, but with an `SPRE` the mounted catalogues cannot
    /// resolve: requirement 2.5's injection.
    pub fn member_reaching(
        self,
        refno: RefNo,
        noun: &str,
        owner: RefNo,
        spec: RefNo,
        arri: i32,
        leav: i32,
    ) -> Self {
        self.member(refno, noun, owner, spec, arri, leav)
    }

    /// An owner whose member list this state cannot produce: `members` returns
    /// `None` for it, which is what a state without an index answers.
    pub fn unlisted(mut self, owner: RefNo) -> Self {
        if let Some(element) = self.elements.get_mut(&owner) {
            element.members = None;
        }
        self
    }

    /// Set an attribute on an element, for a test that needs one more.
    pub fn with_attribute(mut self, refno: RefNo, attr: &str, value: DescriptorValue) -> Self {
        if let Some(element) = self.elements.get_mut(&refno) {
            element.attrs.insert(db1_hash(attr), value);
        }
        self
    }

    /// Replace a member's `SPRE` with another reference.
    pub fn with_spec(mut self, member: RefNo, spec: RefNo) -> Self {
        if let Some(element) = self.elements.get_mut(&member) {
            element
                .attrs
                .insert(db1_hash("SPRE"), DescriptorValue::RefNo(spec));
        }
        self
    }

    /// The element's noun, for a test that asserts what it built.
    pub fn noun_of(&self, refno: RefNo) -> Option<u32> {
        self.elements.get(&refno).map(|element| element.noun)
    }

    /// The members the tree records for `owner`, in file order.
    pub fn members_of(&self, owner: RefNo) -> Vec<RefNo> {
        self.elements
            .get(&owner)
            .and_then(|element| element.members.clone())
            .unwrap_or_default()
    }
}

impl SpatialState for BranchTree {
    fn noun(&self, refno: RefNo) -> Option<u32> {
        self.elements.get(&refno).map(|element| element.noun)
    }

    fn owner(&self, refno: RefNo) -> Option<RefNo> {
        self.elements.get(&refno).and_then(|element| element.owner)
    }

    fn attr(&self, refno: RefNo, hash: u32) -> Result<Option<DescriptorValue>, UndecodableAttr> {
        Ok(self
            .elements
            .get(&refno)
            .and_then(|element| element.attrs.get(&hash).cloned()))
    }

    fn members(&self, refno: RefNo) -> Option<Vec<RefNo>> {
        self.elements
            .get(&refno)
            .and_then(|element| element.members.clone())
    }
}
