//! Codec_Check (`.kiro/specs/write-path-phase-3`, requirements 4.10, 4.11,
//! 4.15, 4.16, 6.9): the codec held against the entries E3D_Core wrote, in
//! three items counted apart, so a miss on one is no miss on another — and
//! the built-in AABB held against them whole.
//!
//! - Key0: every entry of the table, from its own six coordinate words.
//! - Entry count and k: every element E3D wrote that has entries, given the
//!   box of its first entry.
//! - Spatial_Flags: every entry of an element E3D wrote.
//! - Built_In_AABB: every element of a built-in noun E3D wrote that has entries, encoded
//!   from the box the built-in AABB computes, word for word.
//!
//! Apart from them, [`check_coverage`] holds `spamap.coverage` against every
//! element E3D wrote, entries or none (Property 7).
//!
//! Counting only; `e3d-descriptor spamap-check` and the corpus tests call the
//! same functions.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use e3d_attlib::{db1_dehash, AttlibData};

use super::aabb::{AabbOutcome, BuiltInAabb, ChainComposer};
use super::branch::catalogue::CatalogueSource;
use super::branch::check::{
    check_branches, count_encoded_tree, fallback_k0_box, finalize_unreachable, record_tree_error,
    BranchChecked,
};
use super::branch::codec::{
    BranchCodec, BranchCodecError, BranchElementOutcome, BranchEncoded, BranchMissing, KDisposition,
    MemberBoxPolicy,
};
use super::branch::BranchGeometryError;
use super::codec::{Encoded, EntriesOf, SpamapCodec};
use super::rules::{branch_owner_coverage, records_its_members, BranchCoverage};
use super::state::ReadState;
use super::{SpatialState, Walk, WorldAabb};
use crate::core_rules::{RuleId, RuleSet};
use crate::index::{read_spamap, SpamapEntry, SpamapRead};
use crate::record::template::TemplateProvider;
use crate::refno::RefNo;
use crate::session::{DbView, SessionPage, SessionSelector};

/// How many misses an item lists in full.
pub const LISTED: usize = 100;

/// One item's count.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Item {
    pub agree: u64,
    pub total: u64,
    /// Of the misses, those for want of a pending rule or of an input e3d-io
    /// cannot have (requirement 6.15): under the confirmed rules D7's
    /// fallback, not a counterexample. `agree + waiting = total` is the
    /// item's whole criterion once its rules are confirmed.
    pub waiting: u64,
    /// The first [`LISTED`] misses, in key order.
    pub misses: Vec<Miss>,
    /// The first [`LISTED`] counterexample misses (non-waiting), in key order.
    pub counterexample_misses: Vec<Miss>,
    /// `(agree, total)` by noun; empty for Key0, which is checked on words.
    pub by_noun: BTreeMap<String, (u64, u64)>,
}

/// Classification of why a case missed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissKind {
    /// The codec produced a value that disagrees with what was stored.
    Mismatch,
    /// It waits on these pending rules.
    WaitingRules(Vec<RuleId>),
    /// A confirmed rule needs this input, which e3d-io cannot have.
    MissingInput(String),
    /// Something no rule would change.
    Error(String),
}

/// One disagreement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Miss {
    /// What the table holds: the entry, or every entry of the element.
    pub stored: Vec<SpamapEntry>,
    /// Why this entry was recorded as a miss.
    pub kind: MissKind,
    /// What the codec made of it: a Key0, the k of each entry, flags, or the
    /// eleven words of each entry the built-in box encodes to; empty when it
    /// made nothing.
    pub codec: Vec<u32>,
    /// Why it made nothing: the pending rules by name, or the input it
    /// lacked. Empty when it made something else.
    pub reasons: Vec<String>,
}

impl Miss {
    /// Whether this miss waits on a pending rule or on an input e3d-io cannot
    /// have (D7 fallback, not a counterexample).
    pub fn is_waiting(&self) -> bool {
        matches!(self.kind, MissKind::WaitingRules(_) | MissKind::MissingInput(_))
    }
}

/// The items of one table.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Checked {
    pub key0: Item,
    pub entries_k: Item,
    pub flags: Item,
    pub built_in_aabb: Item,
    /// Elements E3D wrote that have entries, and of them how many the
    /// exclusion list took out of the count and flags items.
    pub authored_elements: u64,
    pub excluded_elements: u64,
    /// The branch items (requirement 4.9); all `waiting` when no catalogue is
    /// mounted.
    pub branch: BranchChecked,
}

impl Item {
    /// Number of misses that are genuine counterexamples (`total - agree - waiting`).
    pub fn counterexamples(&self) -> u64 {
        self.total - self.agree - self.waiting
    }

    /// Count one case: whether what the codec made agrees and what it made,
    /// or why it made nothing.
    pub(crate) fn count(
        &mut self,
        noun: Option<&str>,
        made: Result<(bool, Vec<u32>), MissKind>,
        stored: impl FnOnce() -> Vec<SpamapEntry>,
    ) {
        let agreed = matches!(made, Ok((true, _)));
        self.total += 1;
        if agreed {
            self.agree += 1;
        } else {
            let waiting = matches!(
                made,
                Err(MissKind::WaitingRules(_) | MissKind::MissingInput(_))
            );
            if waiting {
                self.waiting += 1;
            }
            let need_all = self.misses.len() < LISTED;
            let need_counterexample = !waiting && self.counterexample_misses.len() < LISTED;
            if need_all || need_counterexample {
                let (kind, codec, reasons) = match made {
                    Ok((_, made)) => (MissKind::Mismatch, made, Vec::new()),
                    Err(MissKind::Mismatch) => (MissKind::Mismatch, Vec::new(), Vec::new()),
                    Err(MissKind::WaitingRules(pending)) => {
                        let reasons = names(&pending);
                        (MissKind::WaitingRules(pending), Vec::new(), reasons)
                    }
                    Err(MissKind::MissingInput(input)) => {
                        let reasons = vec![format!("missing input: {input}")];
                        (MissKind::MissingInput(input), Vec::new(), reasons)
                    }
                    Err(MissKind::Error(why)) => {
                        let reasons = vec![why.clone()];
                        (MissKind::Error(why), Vec::new(), reasons)
                    }
                };
                let miss = Miss {
                    stored: stored(),
                    kind,
                    codec,
                    reasons,
                };
                if need_all && need_counterexample {
                    self.misses.push(miss.clone());
                    self.counterexample_misses.push(miss);
                } else if need_all {
                    self.misses.push(miss);
                } else {
                    self.counterexample_misses.push(miss);
                }
            }
        }
        if let Some(noun) = noun {
            let tally = self.by_noun.entry(noun.to_owned()).or_default();
            tally.1 += 1;
            if agreed {
                tally.0 += 1;
            }
        }
    }
}

/// Who wrote each page: the USER of the session whose region holds it.
#[derive(Debug, Clone)]
pub struct Authors {
    /// `(last page the session wrote, its USER)`, by page.
    ends: Vec<(u32, String)>,
}

impl Authors {
    pub fn from_sessions(sessions: &[SessionPage]) -> Self {
        let mut ends: Vec<(u32, String)> = sessions.iter().map(|session| (session.end.page, session.user.clone())).collect();
        ends.sort();
        Self { ends }
    }

    /// The USER of the first session whose last page is at or past `page`.
    pub fn user_of(&self, page: u32) -> Option<&str> {
        let at = self.ends.partition_point(|(end, _)| *end < page);
        self.ends.get(at).map(|(_, user)| user.as_str())
    }

    /// Whether E3D wrote the element as `state` has it (E3D_Authored_Element):
    /// its record is in a session whose USER is not [`E3DIO_USER`].
    pub fn e3d_wrote(&self, state: &ReadState, refno: RefNo) -> bool {
        state
            .record_page(refno)
            .and_then(|page| self.user_of(page))
            .is_some_and(|user| !user.eq_ignore_ascii_case(E3DIO_USER))
    }
}

/// The USER e3d-io's own sessions carry; anything else counts as E3D's.
pub const E3DIO_USER: &str = "e3dio";

type BranchTreeCache = BTreeMap<RefNo, Result<(BranchEncoded, BranchCoverage), BranchCodecError>>;

/// Run the items over `table`, the entries of one session in key order.
/// `authored` says whether E3D wrote an element (its latest record is in a
/// session whose USER is not [`E3DIO_USER`]); `excluded` is the exclusion
/// list of requirement 4.17.
pub fn check(
    table: &[SpamapEntry],
    state: &dyn SpatialState,
    codec: &SpamapCodec<'_>,
    built_in: &BuiltInAabb<'_>,
    authored: &dyn Fn(RefNo) -> bool,
    excluded: &dyn Fn(RefNo) -> bool,
) -> Checked {
    let mut tree_cache = BranchTreeCache::new();
    let (checked, _) = check_inner(
        table,
        state,
        codec,
        built_in,
        None,
        &mut tree_cache,
        authored,
        excluded,
    );
    checked
}

/// [`check`] with `Branch_Element`s answered by [`BranchCodec`].
#[allow(clippy::too_many_arguments)]
fn check_all_with_branches(
    elements: &[RefNo],
    table: &[SpamapEntry],
    state: &dyn SpatialState,
    rules: &RuleSet,
    codec: &SpamapCodec<'_>,
    built_in: &BuiltInAabb<'_>,
    branch: &BranchCodec<'_>,
    authored: &dyn Fn(RefNo) -> bool,
    excluded: &dyn Fn(RefNo) -> bool,
) -> (Checked, Item) {
    let mut tree_cache = BranchTreeCache::new();
    let (mut checked, stored_by_refno) = check_inner(
        table,
        state,
        codec,
        built_in,
        Some(branch),
        &mut tree_cache,
        authored,
        excluded,
    );

    let coverage = reconcile_coverage_with_cache(
        elements,
        table,
        state,
        rules,
        Some(branch),
        &stored_by_refno,
        codec,
        &mut tree_cache,
        authored,
    );

    let mut owners: Vec<RefNo> = elements
        .iter()
        .copied()
        .filter(|refno| authored(*refno) && !excluded(*refno))
        .filter(|refno| state.noun(*refno).is_some_and(records_its_members))
        .collect();
    owners.sort_unstable();
    owners.dedup();

    for owner in owners {
        let entry = encode_tree_for_check_cached(
            owner,
            state,
            codec,
            branch,
            &stored_by_refno,
            &mut tree_cache,
        );
        match entry {
            Ok((encoded, _)) => {
                count_encoded_tree(&mut checked.branch, state, encoded, &|refno| {
                    stored_by_refno.get(&refno).cloned().unwrap_or_default()
                });
            }
            Err(error) => {
                record_tree_error(&mut checked.branch, owner, error);
            }
        }
    }
    finalize_unreachable(&mut checked.branch);

    (checked, coverage)
}

/// Predicate called for each checked database path and element `RefNo` to
/// mark caller-excluded elements before comparison.
pub type ExcludePred<'a> = &'a dyn Fn(&Path, RefNo) -> bool;

/// Options controlling a [`DatabaseChecker::check_database`] run.
#[derive(Default)]
pub struct DatabaseCheckOptions<'a> {
    pub session: Option<u32>,
    pub only: Option<RefNo>,
    pub excluded: Option<ExcludePred<'a>>,
    /// Include elements written in sessions whose `USER` is `e3dio`
    /// (for checking rewritten databases produced by `e3d-write load`).
    pub all_authors: bool,
}

/// Structured outcome of checking one database's SPAMAP table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseCheckReport {
    NoTable {
        sesno: u32,
    },
    Checked {
        sesno: u32,
        entries: usize,
        checked: Box<Checked>,
        coverage: Item,
        unreadable_records: Vec<(RefNo, String)>,
    },
}

/// Shared schema/attlib/catalogue handle for checking one or more databases
/// against the SPAMAP rules without re-parsing attlib per database.
pub struct DatabaseChecker<'a> {
    rules: &'a RuleSet,
    desvir: PathBuf,
    attlib: Arc<AttlibData>,
    catalogue: Option<&'a CatalogueSource>,
}

impl<'a> DatabaseChecker<'a> {
    const DESIGN_TEMPLATE_TYPE: u32 = 0x000B_0692;

    /// Load `attlib` once and retain `desvir` and mounted `catalogue` for checks.
    pub fn open_files(
        rules: &'a RuleSet,
        desvir: impl Into<PathBuf>,
        attlib_path: &Path,
        catalogue: Option<&'a CatalogueSource>,
    ) -> Result<Self, String> {
        let attlib = match catalogue {
            Some(source) => Arc::clone(source.attlib()),
            None => Arc::new(
                AttlibData::parse_file(attlib_path).map_err(|e| format!("attlib: {e}"))?,
            ),
        };
        Ok(Self {
            rules,
            desvir: desvir.into(),
            attlib,
            catalogue,
        })
    }

    /// Check one database file at `options.session` (or latest) using shared `attlib`
    /// and single header scan for both `members` and `indexed_elements`.
    pub fn check_database(
        &self,
        path: &Path,
        options: &DatabaseCheckOptions<'_>,
    ) -> Result<DatabaseCheckReport, String> {
        let at = options
            .session
            .map_or(SessionSelector::Latest, SessionSelector::Exact);
        let mut view = DbView::open_at(path, at).map_err(|e| format!("open: {e}"))?;
        let sesno = view.selected_session();
        let authors = Authors::from_sessions(
            &view
                .walk_sessions()
                .map_err(|e| format!("walk the sessions: {e}"))?,
        );
        let table = match read_spamap(&mut view).map_err(|e| format!("read the SPAMAP: {e}"))? {
            SpamapRead::NoTable { .. } => return Ok(DatabaseCheckReport::NoTable { sesno }),
            SpamapRead::Table { table, .. } => table,
        };
        let templates = TemplateProvider::open(&self.desvir, Some(Self::DESIGN_TEMPLATE_TYPE))
            .map_err(|e| format!("templates: {e}"))?;
        let state = ReadState::open_shared(path, sesno, Arc::clone(&self.attlib), templates)
            .map_err(|e| format!("open the element state: {e}"))?;

        let target_refs: Option<Vec<RefNo>> = options.only.map(|refno| {
            let mut refs = vec![refno];
            if state.noun(refno).is_some_and(records_its_members) {
                if let Some(members) = state.members(refno) {
                    refs.extend(members);
                }
            }
            refs
        });
        let entries: Vec<SpamapEntry> = match &target_refs {
            Some(refs) => {
                let mut collected = Vec::new();
                for &r in refs {
                    collected.extend(table.for_refno(r).copied());
                }
                collected.sort_unstable();
                collected
            }
            None => table.entries().to_vec(),
        };
        let authored = |refno: RefNo| {
            options.all_authors
                || authors.e3d_wrote(&state, refno)
                || target_refs.as_ref().is_some_and(|refs| refs.contains(&refno))
        };
        let excluded = |refno: RefNo| options.excluded.is_some_and(|f| f(path, refno));
        let elements: Vec<RefNo> = match &target_refs {
            Some(refs) => refs.clone(),
            None => state.indexed_elements()?,
        };

        let codec = SpamapCodec::new(self.rules);
        let composer = ChainComposer::new(self.rules);
        let built_in = BuiltInAabb::new(self.rules, &composer);
        let branch_codec = self.catalogue.map(|catalogue| {
            BranchCodec::new(self.rules, catalogue, &composer).with_templates(state.templates())
        });

        let (checked, coverage) = match &branch_codec {
            Some(branch) => check_all_with_branches(
                &elements,
                &entries,
                &state,
                self.rules,
                &codec,
                &built_in,
                branch,
                &authored,
                &excluded,
            ),
            None => {
                let mut checked = check(&entries, &state, &codec, &built_in, &authored, &excluded);
                let coverage = check_coverage(&elements, &entries, &state, self.rules, &authored);
                checked.branch = check_branches(
                    &elements,
                    &entries,
                    &state,
                    &codec,
                    None,
                    &authored,
                    &excluded,
                );
                (checked, coverage)
            }
        };

        Ok(DatabaseCheckReport::Checked {
            sesno,
            entries: entries.len(),
            checked: Box::new(checked),
            coverage,
            unreadable_records: state.failures(),
        })
    }
}

fn branch_owner_of(refno: RefNo, state: &dyn SpatialState) -> Option<RefNo> {
    if state.noun(refno).is_some_and(records_its_members) {
        return Some(refno);
    }
    let owner = state.owner(refno)?;
    state.noun(owner).is_some_and(records_its_members).then_some(owner)
}

fn encode_tree_for_check_cached<'a>(
    owner: RefNo,
    state: &dyn SpatialState,
    codec: &SpamapCodec<'_>,
    branch: &BranchCodec<'_>,
    stored_by_refno: &HashMap<RefNo, Vec<SpamapEntry>>,
    tree_cache: &'a mut BranchTreeCache,
) -> &'a Result<(BranchEncoded, BranchCoverage), BranchCodecError> {
    tree_cache.entry(owner).or_insert_with(|| {
        let fallback = |refno: RefNo| -> Option<WorldAabb> {
            stored_by_refno
                .get(&refno)
                .and_then(|entries| fallback_k0_box(codec, entries))
        };
        branch.encode_tree_and_coverage_with(
            state,
            owner,
            MemberBoxPolicy::FallbackWhenNeeded(&fallback),
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn check_inner(
    table: &[SpamapEntry],
    state: &dyn SpatialState,
    codec: &SpamapCodec<'_>,
    built_in: &BuiltInAabb<'_>,
    branch: Option<&BranchCodec<'_>>,
    tree_cache: &mut BranchTreeCache,
    authored: &dyn Fn(RefNo) -> bool,
    excluded: &dyn Fn(RefNo) -> bool,
) -> (Checked, HashMap<RefNo, Vec<SpamapEntry>>) {
    let mut checked = Checked::default();
    let noun_of = |refno: RefNo| -> String {
        match state.noun(refno) {
            Some(noun) => db1_dehash(noun).unwrap_or_else(|| format!("#{noun}")),
            None => "(no element)".to_owned(),
        }
    };

    for entry in table {
        let made = match codec.key0_of(&entry.aabb_words()) {
            Ok(Some(key0)) => Ok((key0 == entry.key0(), vec![key0])),
            Ok(None) => Err(MissKind::Error("Key0 cannot be represented".to_owned())),
            Err(pending) => Err(MissKind::WaitingRules(pending)),
        };
        checked.key0.count(None, made, || vec![*entry]);
    }

    let mut elements: Vec<(RefNo, Vec<SpamapEntry>)> = Vec::new();
    let mut at: HashMap<RefNo, usize> = HashMap::new();
    let mut stored_by_refno: HashMap<RefNo, Vec<SpamapEntry>> = HashMap::new();
    for entry in table {
        let index = *at.entry(entry.refno()).or_insert_with(|| {
            elements.push((entry.refno(), Vec::new()));
            elements.len() - 1
        });
        elements[index].1.push(*entry);
        stored_by_refno.entry(entry.refno()).or_default().push(*entry);
    }

    let mut counted: HashMap<RefNo, String> = HashMap::new();
    for (refno, stored) in &elements {
        if !authored(*refno) {
            continue;
        }
        checked.authored_elements += 1;
        if excluded(*refno) {
            checked.excluded_elements += 1;
            continue;
        }
        let noun = noun_of(*refno);
        let mut stored_k: Vec<u32> = stored.iter().map(SpamapEntry::k).collect();
        stored_k.sort_unstable();

        if let (Some(branch_codec), Some(owner)) = (branch, branch_owner_of(*refno, state)) {
            let tree = encode_tree_for_check_cached(
                owner,
                state,
                codec,
                branch_codec,
                &stored_by_refno,
                tree_cache,
            );
            let made = match tree {
                Ok((encoded, _)) => match encoded.elements.get(refno) {
                    Some(BranchElementOutcome::Entries { by_k, .. }) => {
                        let mut ks: Vec<u32> = by_k
                            .iter()
                            .filter_map(|(k, disp)| matches!(disp, KDisposition::Write(_)).then_some(*k))
                            .collect();
                        ks.sort_unstable();
                        Ok((ks == stored_k, ks))
                    }
                    Some(BranchElementOutcome::NeedsUnconfirmed(pending)) => {
                        Err(MissKind::WaitingRules(pending.clone()))
                    }
                    Some(BranchElementOutcome::MissingInput(BranchMissing::Catalogue(_))) => continue,
                    Some(BranchElementOutcome::MissingInput(other)) => {
                        Err(MissKind::MissingInput(format!("{other:?}")))
                    }
                    None => Err(MissKind::Error("element absent from its branch tree".to_owned())),
                },
                Err(BranchCodecError::Geometry(BranchGeometryError::Catalogue(_))) => continue,
                Err(BranchCodecError::Geometry(BranchGeometryError::NeedsUnconfirmed(pending))) => {
                    Err(MissKind::WaitingRules(pending.clone()))
                }
                Err(error) => Err(MissKind::Error(error.to_string())),
            };
            checked.entries_k.count(Some(&noun), made, || stored.clone());
            counted.insert(*refno, noun);
            continue;
        }

        let made = codec_ks(codec, *refno, state, &stored[0]).map(|ks| (ks == stored_k, ks));
        checked.entries_k.count(Some(&noun), made, || stored.clone());
        if let Some(made) = built_in_entries(codec, built_in, *refno, state) {
            let made = made.map(|entries| {
                let mut stored = stored.clone();
                stored.sort_unstable();
                (entries == stored, entries.iter().flat_map(|entry| entry.key.into_iter().chain(entry.value)).collect())
            });
            checked.built_in_aabb.count(Some(&noun), made, || stored.clone());
        }
        counted.insert(*refno, noun);
    }

    for entry in table {
        let Some(noun) = counted.get(&entry.refno()) else { continue };
        if let (Some(_), Some(owner)) = (branch, branch_owner_of(entry.refno(), state)) {
            let made = match tree_cache.get(&owner) {
                Some(Ok((encoded, _))) => match encoded.elements.get(&entry.refno()) {
                    Some(BranchElementOutcome::Entries { by_k, .. }) => match by_k.get(&entry.k()) {
                        Some(KDisposition::Write(made_entry)) => {
                            Ok((made_entry.flags() == entry.flags(), vec![made_entry.flags()]))
                        }
                        _ => Ok((false, Vec::new())),
                    },
                    Some(BranchElementOutcome::NeedsUnconfirmed(pending)) => {
                        Err(MissKind::WaitingRules(pending.clone()))
                    }
                    Some(BranchElementOutcome::MissingInput(other)) => {
                        Err(MissKind::MissingInput(format!("{other:?}")))
                    }
                    None => Err(MissKind::Error("element absent from its branch tree".to_owned())),
                },
                Some(Err(BranchCodecError::Geometry(BranchGeometryError::NeedsUnconfirmed(pending)))) => {
                    Err(MissKind::WaitingRules(pending.clone()))
                }
                Some(Err(error)) => Err(MissKind::Error(error.to_string())),
                None => Err(MissKind::Error("branch tree was not evaluated".to_owned())),
            };
            checked.flags.count(Some(noun), made, || vec![*entry]);
            continue;
        }
        let made = match codec.flags_of(entry.refno(), state, entry.k()) {
            Ok(Ok(flags)) => Ok((flags == entry.flags(), vec![flags])),
            Ok(Err(pending)) => Err(MissKind::WaitingRules(pending)),
            Err(undecodable) => Err(MissKind::Error(undecodable.to_string())),
        };
        checked.flags.count(Some(noun), made, || vec![*entry]);
    }
    (checked, stored_by_refno)
}

/// Property 7 (requirement 5.7) over `elements`, the elements of the session
/// `table` belongs to: each one E3D wrote has entries exactly when
/// `spamap.coverage` says E3D gives it entries. The rule's word is `1` or `0`
/// in a miss; a rule pending, or unsaid for the element, is waiting (D7).
pub fn check_coverage(
    elements: &[RefNo],
    table: &[SpamapEntry],
    state: &dyn SpatialState,
    rules: &RuleSet,
    authored: &dyn Fn(RefNo) -> bool,
) -> Item {
    reconcile_coverage(elements, table, state, rules, None, authored)
}

/// Property 11 (requirement 4.5): [`check_coverage`] with the Branch_Owners
/// answered by [`super::rules::coverage_with_branches`] — entries exactly when
/// the tree's Head_Entry holds — rather than left unsaid.
///
/// One item, not two: requirement 4.5 asks for one reconciliation whose
/// Branch_Owners are decided by the branch rules, and a Branch_Owner that
/// waits on them is the same D7 fallback as any other pending rule.
pub fn check_coverage_with_branches(
    elements: &[RefNo],
    table: &[SpamapEntry],
    state: &dyn SpatialState,
    rules: &RuleSet,
    branch: &BranchCodec<'_>,
    authored: &dyn Fn(RefNo) -> bool,
) -> Item {
    reconcile_coverage(elements, table, state, rules, Some(branch), authored)
}

#[allow(clippy::too_many_arguments)]
fn reconcile_coverage_with_cache(
    elements: &[RefNo],
    table: &[SpamapEntry],
    state: &dyn SpatialState,
    rules: &RuleSet,
    branch: Option<&BranchCodec<'_>>,
    stored_by_refno: &HashMap<RefNo, Vec<SpamapEntry>>,
    codec: &SpamapCodec<'_>,
    tree_cache: &mut BranchTreeCache,
    authored: &dyn Fn(RefNo) -> bool,
) -> Item {
    let mut item = Item::default();
    for &refno in elements {
        if !authored(refno) {
            continue;
        }
        let entries = stored_by_refno.get(&refno);
        let made = match branch.filter(|_| state.noun(refno).is_some_and(records_its_members)) {
            Some(branch) => {
                let cached = encode_tree_for_check_cached(
                    refno,
                    state,
                    codec,
                    branch,
                    stored_by_refno,
                    tree_cache,
                );
                match cached {
                    Ok((_, coverage)) => match coverage {
                        BranchCoverage::Gives(gives) => {
                            Ok((*gives == entries.is_some(), vec![u32::from(*gives)]))
                        }
                        BranchCoverage::Waiting(ids) => Err(MissKind::WaitingRules(ids.clone())),
                        BranchCoverage::Unreachable(_) => continue,
                        BranchCoverage::Missing(why) => Err(MissKind::MissingInput((*why).to_owned())),
                    },
                    Err(BranchCodecError::Codec(error)) => Err(MissKind::Error(error.to_string())),
                    Err(BranchCodecError::Geometry(BranchGeometryError::Undecodable(error))) => {
                        Err(MissKind::Error(error.to_string()))
                    }
                    Err(BranchCodecError::Geometry(BranchGeometryError::Catalogue(_))) => continue,
                    Err(BranchCodecError::Geometry(_)) => {
                        Err(MissKind::MissingInput("the tree cannot be walked".to_owned()))
                    }
                }
            }
            None => {
                let mut walk = Walk::default();
                match walk.take(RuleId::SpamapCoverage, &rules.coverage) {
                    None => Err(MissKind::WaitingRules(walk.pending)),
                    Some(coverage) => match coverage(refno, state) {
                        Ok(Some(gives)) => Ok((gives == entries.is_some(), vec![u32::from(gives)])),
                        Ok(None) => Err(MissKind::WaitingRules(vec![RuleId::SpamapCoverage])),
                        Err(undecodable) => Err(MissKind::Error(undecodable.to_string())),
                    },
                }
            }
        };
        let noun = match state.noun(refno) {
            Some(noun) => db1_dehash(noun).unwrap_or_else(|| format!("#{noun}")),
            None => "(no element)".to_owned(),
        };
        let _ = table;
        item.count(Some(&noun), made, || entries.cloned().unwrap_or_default());
    }
    item
}

fn reconcile_coverage(
    elements: &[RefNo],
    table: &[SpamapEntry],
    state: &dyn SpatialState,
    rules: &RuleSet,
    branch: Option<&BranchCodec<'_>>,
    authored: &dyn Fn(RefNo) -> bool,
) -> Item {
    let mut stored: HashMap<RefNo, Vec<SpamapEntry>> = HashMap::new();
    for entry in table {
        stored.entry(entry.refno()).or_default().push(*entry);
    }
    let mut item = Item::default();
    for &refno in elements {
        if !authored(refno) {
            continue;
        }
        let entries = stored.get(&refno);
        let made = match branch.filter(|_| state.noun(refno).is_some_and(records_its_members)) {
            Some(branch) => match branch_owner_coverage(refno, state, branch) {
                Ok(BranchCoverage::Gives(gives)) => Ok((gives == entries.is_some(), vec![u32::from(gives)])),
                Ok(BranchCoverage::Waiting(ids)) => Err(MissKind::WaitingRules(ids)),
                // Requirements 4.5 and 4.9: catalogue-unreachable elements are
                // excluded from agree, total, waiting and counterexamples.
                Ok(BranchCoverage::Unreachable(_)) => continue,
                Ok(BranchCoverage::Missing(why)) => Err(MissKind::MissingInput(why.to_owned())),
                Err(error) => Err(MissKind::Error(error.to_string())),
            },
            None => {
                let mut walk = Walk::default();
                match walk.take(RuleId::SpamapCoverage, &rules.coverage) {
                    None => Err(MissKind::WaitingRules(walk.pending)),
                    Some(coverage) => match coverage(refno, state) {
                        Ok(Some(gives)) => Ok((gives == entries.is_some(), vec![u32::from(gives)])),
                        Ok(None) => Err(MissKind::WaitingRules(vec![RuleId::SpamapCoverage])),
                        Err(undecodable) => Err(MissKind::Error(undecodable.to_string())),
                    },
                }
            }
        };
        let noun = match state.noun(refno) {
            Some(noun) => db1_dehash(noun).unwrap_or_else(|| format!("#{noun}")),
            None => "(no element)".to_owned(),
        };
        item.count(Some(&noun), made, || entries.cloned().unwrap_or_default());
    }
    item
}

/// The k of each entry the codec gives `refno` for the box of `first`, in
/// order, or why it gives none.
fn codec_ks(codec: &SpamapCodec<'_>, refno: RefNo, state: &dyn SpatialState, first: &SpamapEntry) -> Result<Vec<u32>, MissKind> {
    let words = codec.decode_words(&first.aabb_words()).map_err(MissKind::WaitingRules)?;
    let mm = words.map(|word| word as f64 / 10.0);
    let aabb = WorldAabb::new([mm[0], mm[1], mm[2]], [mm[3], mm[4], mm[5]])
        .map_err(|invalid| MissKind::Error(format!("the stored box is not one: {invalid}")))?;
    match codec.entries_of(refno, state, &aabb) {
        Ok(EntriesOf::Entries(boxes)) => {
            let mut ks: Vec<u32> = boxes.iter().map(|(k, _)| *k).collect();
            ks.sort_unstable();
            Ok(ks)
        }
        Ok(EntriesOf::NeedsUnconfirmed(pending)) => Err(MissKind::WaitingRules(pending)),
        Ok(EntriesOf::MissingInput(input)) => Err(MissKind::MissingInput(input.to_owned())),
        Err(error) => Err(MissKind::Error(error.to_string())),
    }
}

/// The entries, in key order, the codec encodes from the box the built-in
/// AABB computes for `refno`, or why there are none; `None` when the noun
/// is not built in.
fn built_in_entries(
    codec: &SpamapCodec<'_>,
    built_in: &BuiltInAabb<'_>,
    refno: RefNo,
    state: &dyn SpatialState,
) -> Option<Result<Vec<SpamapEntry>, MissKind>> {
    let aabb = match built_in.compute(state, refno) {
        Ok(AabbOutcome::Aabb(aabb)) => aabb,
        Ok(AabbOutcome::NotBuiltIn) => return None,
        Ok(AabbOutcome::NeedsUnconfirmed(pending)) => return Some(Err(MissKind::WaitingRules(pending))),
        Ok(AabbOutcome::MissingInput(input)) => return Some(Err(MissKind::MissingInput(input.to_owned()))),
        Ok(AabbOutcome::NoWorld) => return Some(Err(MissKind::Error("the owner chain does not reach a WORL".to_owned()))),
        Err(undecodable) => return Some(Err(MissKind::Error(undecodable.to_string()))),
    };
    Some(match codec.encode(refno, state, &aabb) {
        Ok(Encoded::Entries { entries, .. }) => Ok(entries),
        Ok(Encoded::NeedsUnconfirmed(pending)) => Err(MissKind::WaitingRules(pending)),
        Ok(Encoded::MissingInput(input)) => Err(MissKind::MissingInput(input.to_owned())),
        Err(error) => Err(MissKind::Error(error.to_string())),
    })
}

fn names(ids: &[RuleId]) -> Vec<String> {
    ids.iter().map(|id| format!("unconfirmed:{}", id.name())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::descriptor::DescriptorValue;
    use crate::schema::SchemaPack;
    use crate::spatial::aabb::ChainComposer;
    use crate::spatial::branch::catalogue::CatalogueSource;
    use crate::spatial::UndecodableAttr;
    use e3d_attlib::db1_hash;

    struct StateEntry {
        noun: u32,
        owner: Option<RefNo>,
        attrs: HashMap<u32, DescriptorValue>,
        members: Vec<RefNo>,
    }

    #[derive(Default)]
    struct StateMap(HashMap<RefNo, StateEntry>);

    impl StateMap {
        fn with(
            mut self,
            refno: RefNo,
            noun: &str,
            owner: Option<RefNo>,
            attrs: &[(&str, DescriptorValue)],
        ) -> Self {
            if let Some(p) = owner {
                if let Some(parent) = self.0.get_mut(&p) {
                    parent.members.push(refno);
                }
            }
            let attr_map = attrs
                .iter()
                .map(|(name, val)| (db1_hash(name), val.clone()))
                .collect();
            self.0.insert(
                refno,
                StateEntry {
                    noun: db1_hash(noun),
                    owner,
                    attrs: attr_map,
                    members: Vec::new(),
                },
            );
            self
        }
    }

    impl SpatialState for StateMap {
        fn noun(&self, refno: RefNo) -> Option<u32> {
            self.0.get(&refno).map(|e| e.noun)
        }
        fn owner(&self, refno: RefNo) -> Option<RefNo> {
            self.0.get(&refno).and_then(|e| e.owner)
        }
        fn attr(&self, refno: RefNo, hash: u32) -> Result<Option<DescriptorValue>, UndecodableAttr> {
            Ok(self.0.get(&refno).and_then(|e| e.attrs.get(&hash).cloned()))
        }
        fn members(&self, refno: RefNo) -> Option<Vec<RefNo>> {
            self.0.get(&refno).map(|e| e.members.clone())
        }
    }

    #[test]
    fn check_all_with_branches_matches_the_three_separate_passes() {
        let pack = SchemaPack::open_version(crate::bundled_schema_root(), "e3d31").unwrap();
        let catalogue = CatalogueSource::new(&pack).unwrap();
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(rules);
        let codec = SpamapCodec::new(rules);
        let built_in = BuiltInAabb::new(rules, &composer);
        let branch = BranchCodec::new(rules, &catalogue, &composer);

        let (worl, site, zone, bx, bran_empty, bran_excluded) = (
            RefNo::new(1, 1),
            RefNo::new(1, 2),
            RefNo::new(1, 3),
            RefNo::new(1, 4),
            RefNo::new(1, 5),
            RefNo::new(1, 6),
        );
        let state = StateMap::default()
            .with(worl, "WORL", None, &[])
            .with(site, "SITE", Some(worl), &[])
            .with(zone, "ZONE", Some(site), &[])
            .with(
                bx,
                "BOX",
                Some(zone),
                &[
                    ("XLEN", DescriptorValue::Real(100.0)),
                    ("YLEN", DescriptorValue::Real(100.0)),
                    ("ZLEN", DescriptorValue::Real(100.0)),
                ],
            )
            .with(bran_empty, "BRAN", Some(zone), &[])
            .with(bran_excluded, "BRAN", Some(zone), &[]);

        let Encoded::Entries { entries, .. } = codec
            .encode(bx, &state, &WorldAabb::new([-50.0; 3], [50.0; 3]).unwrap())
            .unwrap()
        else {
            panic!("expected BOX entry");
        };
        let elements = vec![worl, site, zone, bx, bran_empty, bran_excluded];
        let authored = |refno: RefNo| matches!(refno, r if r == bx || r == bran_empty || r == bran_excluded);
        let excluded = |refno: RefNo| refno == bran_excluded;

        let (all_checked, all_coverage) = check_all_with_branches(
            &elements,
            &entries,
            &state,
            rules,
            &codec,
            &built_in,
            &branch,
            &authored,
            &excluded,
        );
        let mut tree_cache = BranchTreeCache::new();
        let (mut sep_checked, _) = check_inner(
            &entries,
            &state,
            &codec,
            &built_in,
            Some(&branch),
            &mut tree_cache,
            &authored,
            &excluded,
        );
        let sep_coverage =
            check_coverage_with_branches(&elements, &entries, &state, rules, &branch, &authored);
        sep_checked.branch = super::super::branch::check::check_branches(
            &elements,
            &entries,
            &state,
            &codec,
            Some(&branch),
            &authored,
            &excluded,
        );

        assert_eq!(all_checked, sep_checked);
        assert_eq!(all_coverage, sep_coverage);
        assert_eq!(all_checked.built_in_aabb.agree, 1);
        assert_eq!(all_coverage.total, 3);
        assert_eq!(all_checked.branch.head.total, 1);
    }

    #[test]
    fn counterexample_misses_are_retained_even_after_listed_waiting_misses() {
        let mut item = Item::default();
        for _ in 0..=LISTED {
            item.count(None, Err(MissKind::MissingInput("no catalogue".to_owned())), Vec::new);
        }
        item.count(None, Ok((false, vec![42])), Vec::new);
        item.count(None, Err(MissKind::Error("boom".to_owned())), Vec::new);

        assert_eq!(item.misses.len(), LISTED);
        assert!(item.misses.iter().all(Miss::is_waiting));
        assert_eq!(item.counterexamples(), 2);
        assert_eq!(item.counterexample_misses.len(), 2);
        assert_eq!(item.counterexample_misses[0].kind, MissKind::Mismatch);
        assert_eq!(item.counterexample_misses[0].codec, vec![42]);
        assert_eq!(
            item.counterexample_misses[1].kind,
            MissKind::Error("boom".to_owned())
        );
    }
}
