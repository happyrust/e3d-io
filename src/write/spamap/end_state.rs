use super::super::{ElementWrite, RecordDraft, WriteError};
use crate::record::descriptor::{DescriptorValue, ElementExtraction};
use crate::record::element::ParsedElement;
use crate::record::template::TemplateProvider;
use crate::refno::RefNo;
use crate::spatial::{
    extraction_attr_value, parsed_explicit_value, parsed_expression_words, SpatialState,
    UndecodableAttr,
};
use crate::ReadOnlyEngine;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

pub(crate) type Templates<'a> = Rc<RefCell<&'a mut TemplateProvider>>;
type Records = HashMap<RefNo, Result<Option<Rc<RecordDraft>>, String>>;
type Values = RefCell<HashMap<(RefNo, u32), Result<Option<DescriptorValue>, UndecodableAttr>>>;
type ParsedCache = RefCell<HashMap<RefNo, Result<Rc<ParsedElement>, ()>>>;
type ExtractionCache = RefCell<HashMap<RefNo, Result<Rc<ElementExtraction>, ()>>>;

enum EngineHandle<'a> {
    Owned(Box<ReadOnlyEngine>),
    Borrowed(&'a mut ReadOnlyEngine),
}

impl EngineHandle<'_> {
    fn as_ref(&self) -> &ReadOnlyEngine {
        match self {
            Self::Owned(engine) => engine,
            Self::Borrowed(engine) => engine,
        }
    }

    fn as_mut(&mut self) -> &mut ReadOnlyEngine {
        match self {
            Self::Owned(engine) => engine,
            Self::Borrowed(engine) => engine,
        }
    }
}

/// Lazy exact-session view; merge views share the caller's schema.
pub(crate) struct Snapshot<'a> {
    engine: RefCell<EngineHandle<'a>>,
    templates: Templates<'a>,
    records: RefCell<Records>,
    values: Values,
    parsed_cache: ParsedCache,
    extractions: ExtractionCache,
}
impl<'a> Snapshot<'a> {
    pub(crate) fn open(
        path: &Path,
        sesno: u32,
        templates: Templates<'a>,
    ) -> Result<Self, WriteError> {
        Ok(Self::from_handle(
            EngineHandle::Owned(Box::new(ReadOnlyEngine::open_at(path, sesno)?)),
            templates,
        ))
    }

    pub(crate) fn from_engine(
        engine: &'a mut ReadOnlyEngine,
        templates: Templates<'a>,
    ) -> Self {
        Self::from_handle(EngineHandle::Borrowed(engine), templates)
    }

    fn from_handle(engine: EngineHandle<'a>, templates: Templates<'a>) -> Self {
        Self {
            engine: RefCell::new(engine),
            templates,
            records: RefCell::new(HashMap::new()),
            values: RefCell::default(),
            parsed_cache: RefCell::default(),
            extractions: RefCell::default(),
        }
    }

    pub(crate) fn text_format(&self) -> crate::record::text::TextFormat {
        self.engine.borrow().as_ref().text_format()
    }

    pub(crate) fn view_mut(&self) -> std::cell::RefMut<'_, crate::session::DbView> {
        std::cell::RefMut::map(self.engine.borrow_mut(), |handle| {
            handle.as_mut().view_mut()
        })
    }

    pub(crate) fn record(&self, r: RefNo) -> Result<Option<RecordDraft>, String> {
        self.shared_record(r).map(|d| d.map(|d| (*d).clone()))
    }
    fn shared_record(&self, r: RefNo) -> Result<Option<Rc<RecordDraft>>, String> {
        if let Some(record) = self.records.borrow().get(&r) {
            return record.clone();
        }
        let record = self
            .engine
            .borrow_mut()
            .as_mut()
            .find_element(r)
            .map_err(|e| e.to_string())
            .and_then(|v| {
                v.map(|v| {
                    RecordDraft::from_record_bytes(&v.raw_bytes)
                        .map(Rc::new)
                        .map_err(|e| e.to_string())
                }).transpose()
            });
        self.records.borrow_mut().insert(r, record.clone());
        record
    }
    pub(crate) fn check_reads(&self) -> Result<(), crate::spatial::SpatialError> {
        let records = self.records.borrow();
        if let Some((&refno, Err(detail))) = records
            .iter()
            .filter(|(_, value)| value.is_err())
            .min_by_key(|(r, _)| **r)
        {
            return Err(crate::spatial::SpatialError::UndecodableAttr {
                refno,
                name: detail.clone(),
                hash: 0,
            });
        }
        Ok(())
    }
    pub(crate) fn undecodable_attr(refno: RefNo, hash: u32) -> UndecodableAttr {
        UndecodableAttr {
            refno,
            hash,
            name: e3d_attlib::lookup_system_name(hash)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{hash:#x}")),
        }
    }
    pub(crate) fn parsed(&self, draft: &RecordDraft) -> Result<ParsedElement, ()> {
        let error = || ();
        let text = self.engine.borrow().as_ref().text_format();
        let mut parsed =
            ParsedElement::parse_as(&draft.encode(0, 0, 0).bytes, text).map_err(|_| error())?;
        // Pending hunks have no disk address; decode before following retained entries.
        for pending in draft.pending_hunks() {
            if let Some(a) = parsed
                .explicit_attributes
                .iter_mut()
                .find(|a| a.hash == pending.hash)
            {
                let words = [1, 0, 0, pending.count, pending.payload.len() as u32];
                let hunk =
                    crate::record::hunk::HunkRef::from_words(pending.hunk_type << 10, &words)
                        .ok_or_else(error)?;
                a.value = crate::record::hunk::decode_hunk_value(&hunk, &pending.payload, text);
            }
        }
        self.engine
            .borrow_mut()
            .as_mut()
            .resolve_hunks(&mut parsed)
            .map_err(|_| error())?;
        Ok(parsed)
    }
    fn committed_parsed(&self, draft: &RecordDraft) -> Result<Rc<ParsedElement>, ()> {
        if let Some(cached) = self.parsed_cache.borrow().get(&draft.refno) {
            return cached.clone();
        }
        let result = self.parsed(draft).map(Rc::new);
        self.parsed_cache.borrow_mut().insert(draft.refno, result.clone());
        result
    }
    fn extract_with_parsed(
        &self,
        draft: &RecordDraft,
        parsed: &ParsedElement,
    ) -> Result<ElementExtraction, ()> {
        let error = || ();
        let mut templates = self.templates.borrow_mut();
        let template = templates
            .template_for(draft.noun_hash)
            .map_err(|_| error())?
            .ok_or_else(error)?;
        crate::engine::extract_parsed_with_optional_dictionary(draft.refno, parsed, None, template)
            .map_err(|_| error())
    }
    fn committed_extract(&self, draft: &RecordDraft) -> Result<Rc<ElementExtraction>, ()> {
        if let Some(cached) = self.extractions.borrow().get(&draft.refno) {
            return cached.clone();
        }
        let result = self
            .committed_parsed(draft)
            .and_then(|parsed| self.extract_with_parsed(draft, &parsed))
            .map(Rc::new);
        self.extractions.borrow_mut().insert(draft.refno, result.clone());
        result
    }
    fn changed_attrs_extracted(
        &self,
        old: &RecordDraft,
        old_values: Result<Rc<ElementExtraction>, ()>,
        new: &RecordDraft,
        new_values: Result<Rc<ElementExtraction>, ()>,
    ) -> Vec<u32> {
        let hashes: Vec<u32> = self
            .templates
            .borrow_mut()
            .template_for(new.noun_hash)
            .ok()
            .flatten()
            .map(|t| t.attrs.iter().map(|a| a.hash).collect())
            .unwrap_or_default();
        hashes
            .into_iter()
            .filter(|h| match (
                old_values
                    .as_ref()
                    .map_err(|_| ())
                    .and_then(|e| extraction_attr_value(e, new.refno, *h).map_err(|_| ())),
                new_values
                    .as_ref()
                    .map_err(|_| ())
                    .and_then(|e| extraction_attr_value(e, new.refno, *h).map_err(|_| ())),
            ) {
                (Ok(a), Ok(b)) => a != b,
                _ => {
                    let mut templates = self.templates.borrow_mut();
                    let attr = templates
                        .template_for(new.noun_hash)
                        .ok()
                        .flatten()
                        .and_then(|t| t.attrs.iter().find(|a| a.hash == *h));
                    match attr {
                        Some(a) if a.wide.location.word_offset() != 0 => {
                            let at = a.wide.location.word_offset() as usize;
                            let to = at + a.wide.storage_words as usize;
                            old.implicit().get(at..to) != new.implicit().get(at..to)
                        }
                        _ => {
                            old.explicit_words(*h) != new.explicit_words(*h)
                                || old
                                    .pending_hunks()
                                    .iter()
                                    .find(|a| a.hash == *h)
                                    .map(|a| &a.payload)
                                    != new
                                        .pending_hunks()
                                        .iter()
                                        .find(|a| a.hash == *h)
                                        .map(|a| &a.payload)
                        }
                    }
                }
            })
            .collect()
    }
}
impl SpatialState for Snapshot<'_> {
    fn noun(&self, r: RefNo) -> Option<u32> {
        self.shared_record(r).ok().flatten().map(|d| d.noun_hash)
    }
    fn owner(&self, r: RefNo) -> Option<RefNo> {
        self.shared_record(r)
            .ok()
            .flatten()
            .map(|d| d.owner)
            .filter(|r| r.is_valid())
    }
    fn members(&self, r: RefNo) -> Option<Vec<RefNo>> {
        self.shared_record(r).ok().flatten().map(|d| d.members().to_vec())
    }
    fn attr(&self, r: RefNo, hash: u32) -> Result<Option<DescriptorValue>, UndecodableAttr> {
        if let Some(value) = self.values.borrow().get(&(r, hash)) {
            return value.clone();
        }
        let value = match self.shared_record(r) {
            Ok(Some(d)) => self
                .committed_extract(&d)
                .map_err(|_| Self::undecodable_attr(r, hash))
                .and_then(|extraction| extraction_attr_value(&extraction, r, hash)),
            Ok(None) => Ok(None),
            Err(_) => Err(UndecodableAttr {
                refno: r,
                hash,
                name: format!("{hash:#x}"),
            }),
        };
        self.values.borrow_mut().insert((r, hash), value.clone());
        value
    }

    fn expression_words(&self, r: RefNo, hash: u32) -> Option<Vec<i32>> {
        let record = self.shared_record(r).ok().flatten()?;
        let parsed = self.committed_parsed(&record).ok()?;
        parsed_expression_words(&parsed, hash)
    }

    fn explicit_value(&self, r: RefNo, hash: u32) -> Option<DescriptorValue> {
        let record = self.shared_record(r).ok().flatten()?;
        let parsed = self.committed_parsed(&record).ok()?;
        parsed_explicit_value(&parsed, hash)
    }

    fn noun_attr_hashes(
        &self,
        noun: u32,
    ) -> Option<Result<Option<Vec<u32>>, crate::record::template::TemplateLoadError>> {
        Some(
            self.templates
                .borrow_mut()
                .template_for(noun)
                .map(|opt| opt.map(|template| template.attrs.iter().map(|attr| attr.hash).collect())),
        )
    }
}

/// Committed records overlaid with the final, possibly merged batch.
/// How many parsed records and extractions of the batch's own drafts are kept
/// at once. The planner asks for one element's attributes in a burst and
/// [`EndState::attr`] keeps the answers, so a bounded cache costs little time;
/// an unbounded one held every extraction of a million-element batch at once
/// (7 GB at 10⁶ BOXes).
const DRAFT_CACHE_LIMIT: usize = 4096;

fn bounded_insert<V>(cache: &mut HashMap<RefNo, V>, r: RefNo, value: V) {
    if cache.len() >= DRAFT_CACHE_LIMIT {
        cache.clear();
    }
    cache.insert(r, value);
}

pub(crate) struct EndState<'a, 't> {
    pub(crate) previous: &'a Snapshot<'t>,
    pub(crate) base: Option<&'a Snapshot<'t>>,
    pub(crate) drafts: BTreeMap<RefNo, Option<RecordDraft>>,
    pub(crate) inserted: HashSet<RefNo>,
    values: Values,
    draft_parsed: ParsedCache,
    draft_extractions: ExtractionCache,
    children_by_owner: BTreeMap<RefNo, Vec<RefNo>>,
}
impl<'a, 't> EndState<'a, 't> {
    pub(crate) fn new(
        previous: &'a Snapshot<'t>,
        base: Option<&'a Snapshot<'t>>,
        elements: &[ElementWrite],
    ) -> Self {
        let mut drafts = BTreeMap::new();
        let mut inserted = HashSet::new();
        for e in elements {
            match e {
                ElementWrite::Insert(d) => {
                    inserted.insert(d.refno);
                    drafts.insert(d.refno, Some(d.clone()));
                }
                ElementWrite::Update(d) => {
                    drafts.insert(d.refno, Some(d.clone()));
                }
                ElementWrite::Delete(r) => {
                    drafts.insert(*r, None);
                }
            }
        }
        let mut children_by_owner: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (&child, draft) in &drafts {
            if let Some(draft) = draft {
                children_by_owner.entry(draft.owner).or_default().push(child);
            }
        }
        Self {
            previous,
            base,
            drafts,
            inserted,
            values: RefCell::default(),
            draft_parsed: RefCell::default(),
            draft_extractions: RefCell::default(),
            children_by_owner,
        }
    }
    fn cached_draft_parsed(&self, r: RefNo, draft: &RecordDraft) -> Result<Rc<ParsedElement>, ()> {
        if let Some(cached) = self.draft_parsed.borrow().get(&r) {
            return cached.clone();
        }
        let result = self.previous.parsed(draft).map(Rc::new);
        bounded_insert(&mut self.draft_parsed.borrow_mut(), r, result.clone());
        result
    }
    fn cached_draft_extract(
        &self,
        r: RefNo,
        draft: &RecordDraft,
    ) -> Result<Rc<ElementExtraction>, ()> {
        if let Some(cached) = self.draft_extractions.borrow().get(&r) {
            return cached.clone();
        }
        let result = self
            .cached_draft_parsed(r, draft)
            .and_then(|parsed| self.previous.extract_with_parsed(draft, &parsed))
            .map(Rc::new);
        bounded_insert(&mut self.draft_extractions.borrow_mut(), r, result.clone());
        result
    }
    pub(crate) fn changed_attrs_for(
        &self,
        r: RefNo,
        old: &RecordDraft,
        new: &RecordDraft,
    ) -> Vec<u32> {
        let old_values = self.previous.committed_extract(old);
        let new_values = self.cached_draft_extract(r, new);
        self.previous
            .changed_attrs_extracted(old, old_values, new, new_values)
    }
    pub(crate) fn record(&self, r: RefNo) -> Result<Option<RecordDraft>, String> {
        self.drafts
            .get(&r)
            .cloned()
            .map(Ok)
            .unwrap_or_else(|| self.previous.record(r))
    }
    pub(crate) fn children(&self, r: RefNo, deleted: bool) -> Vec<RefNo> {
        let mut members = if deleted {
            self.previous.members(r).unwrap_or_default()
        } else {
            self.members(r).unwrap_or_default()
        };
        members.retain(|m| {
            self.owner(*m) == Some(r) || (deleted && matches!(self.drafts.get(m), Some(None)))
        });
        let mut present: HashSet<_> = members.iter().copied().collect();
        for &child in self.children_by_owner.get(&r).into_iter().flatten() {
            if present.insert(child) {
                members.push(child);
            }
        }
        members
    }
    pub(crate) fn blocking_ancestor(&self, r: RefNo) -> Option<RefNo> {
        let mut seen = HashSet::new();
        let mut at = r;
        loop {
            if !seen.insert(at) {
                return Some(at);
            }
            let Some(noun) = self.noun(at) else {
                return Some(at);
            };
            if noun == e3d_attlib::db1_hash("WORL") {
                return None;
            }
            let Some(owner) = self.owner(at) else {
                return Some(at);
            };
            at = owner;
        }
    }
    pub(crate) fn given_invalidated(&self, r: RefNo) -> bool {
        let Some(base) = self.base else { return false };
        if !self.inserted.contains(&r) {
            match (base.record(r), self.previous.record(r)) {
                (Ok(Some(old)), Ok(Some(new))) => {
                    if old.owner != new.owner
                        || self
                            .previous
                            .changed_attrs_extracted(
                                &old,
                                base.committed_extract(&old),
                                &new,
                                self.previous.committed_extract(&new),
                            )
                            .iter()
                            .any(|h| {
                                crate::core_rules::recompute_row(new.noun_hash, *h)
                                    != crate::core_rules::Trigger::DoesNotTrigger
                            })
                    {
                        return true;
                    }
                }
                _ => return true,
            }
        }
        let mut at = self.owner(r);
        let mut seen = HashSet::new();
        while let Some(owner) = at {
            if !seen.insert(owner) {
                return true;
            }
            match (base.record(owner), self.previous.record(owner)) {
                (Ok(Some(old)), Ok(Some(new))) => {
                    if old.owner != new.owner
                        || self
                            .previous
                            .changed_attrs_extracted(
                                &old,
                                base.committed_extract(&old),
                                &new,
                                self.previous.committed_extract(&new),
                            )
                            .iter()
                            .any(|h| {
                                *h == e3d_attlib::db1_hash("POS") || *h == e3d_attlib::db1_hash("ORI")
                            })
                    {
                        return true;
                    }
                }
                (Ok(None), Ok(None)) if self.inserted.contains(&owner) => {}
                _ => return true,
            }
            at = self.owner(owner);
        }
        false
    }
}
impl SpatialState for EndState<'_, '_> {
    fn noun(&self, r: RefNo) -> Option<u32> {
        match self.drafts.get(&r) {
            Some(draft) => draft.as_ref().map(|d| d.noun_hash),
            None => self.previous.noun(r),
        }
    }
    fn owner(&self, r: RefNo) -> Option<RefNo> {
        match self.drafts.get(&r) {
            Some(draft) => draft.as_ref().map(|d| d.owner).filter(|r| r.is_valid()),
            None => self.previous.owner(r),
        }
    }
    fn members(&self, r: RefNo) -> Option<Vec<RefNo>> {
        match self.drafts.get(&r) {
            Some(draft) => draft.as_ref().map(|d| d.members().to_vec()),
            None => self.previous.members(r),
        }
    }
    fn attr(&self, r: RefNo, hash: u32) -> Result<Option<DescriptorValue>, UndecodableAttr> {
        let Some(draft) = self.drafts.get(&r) else {
            return self.previous.attr(r, hash);
        };
        if let Some(value) = self.values.borrow().get(&(r, hash)) {
            return value.clone();
        }
        let value = match draft {
            Some(d) => self
                .cached_draft_extract(r, d)
                .map_err(|_| Snapshot::undecodable_attr(r, hash))
                .and_then(|extraction| extraction_attr_value(&extraction, r, hash)),
            None => Ok(None),
        };
        let mut values = self.values.borrow_mut();
        if values.len() >= DRAFT_CACHE_LIMIT * 16 {
            values.clear();
        }
        values.insert((r, hash), value.clone());
        value
    }

    fn expression_words(&self, r: RefNo, hash: u32) -> Option<Vec<i32>> {
        let Some(draft) = self.drafts.get(&r) else {
            return self.previous.expression_words(r, hash);
        };
        let draft = draft.as_ref()?;
        let parsed = self.cached_draft_parsed(r, draft).ok()?;
        parsed_expression_words(&parsed, hash)
    }

    fn explicit_value(&self, r: RefNo, hash: u32) -> Option<DescriptorValue> {
        let Some(draft) = self.drafts.get(&r) else {
            return self.previous.explicit_value(r, hash);
        };
        let draft = draft.as_ref()?;
        let parsed = self.cached_draft_parsed(r, draft).ok()?;
        parsed_explicit_value(&parsed, hash)
    }

    fn noun_attr_hashes(
        &self,
        noun: u32,
    ) -> Option<Result<Option<Vec<u32>>, crate::record::template::TemplateLoadError>> {
        self.previous.noun_attr_hashes(noun)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_and_committed_hunks_share_the_descriptor_decoder() {
        let source = crate::sample_roots::pinned("ams8000_0001");
        if !source.exists() {
            eprintln!("skipped: fixtures not installed: {}", source.display());
            return;
        }
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("db");
        std::fs::copy(&source, &path).expect("required pinned fixture");
        let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31/binaries/desvir.dat");
        let mut provider = TemplateProvider::open(schema, Some(0x000B_0692)).unwrap();
        let mut engine = ReadOnlyEngine::open(&path).unwrap();
        let sesno = engine.session().sesno;
        let r = engine
            .scan_elements(crate::engine::ScanTier::Header)
            .unwrap()
            .map(Result::unwrap)
            .find(|e| e.noun_hash == e3d_attlib::db1_hash("EQUI"))
            .unwrap()
            .refno;
        let desc = e3d_attlib::db1_hash("DESC");
        let text = engine.text_format();
        {
            let shared = Rc::new(RefCell::new(&mut provider));
            let snapshot = Snapshot::open(&path, sesno, shared).unwrap();
            let mut draft = snapshot.record(r).unwrap().unwrap();
            let original = snapshot.attr(r, desc).unwrap();
            assert_eq!(snapshot.attr(r, desc).unwrap(), original);
            draft.set_text_hunk(desc, "a pending hunk", text).unwrap();
            let end = EndState::new(&snapshot, None, &[ElementWrite::Update(draft)]);
            assert_eq!(
                end.attr(r, desc).unwrap(),
                Some(DescriptorValue::Text("a pending hunk".into()))
            );
            assert_eq!(end.attr(r, desc).unwrap(), Some(DescriptorValue::Text("a pending hunk".into())));
            assert_eq!(snapshot.attr(r, desc).unwrap(), original, "draft cache must not replace the committed snapshot value");
        }
        let mut tx = super::super::super::Transaction::open(&path, &mut provider)
            .unwrap()
            .with_spatial(crate::spatial::SpatialPolicy::Off);
        tx.set_hunk(r, "DESC", "a committed hunk").unwrap();
        tx.commit(&super::super::super::SessionRequest {
            user: "e3dio",
            comment: "hunk",
            clock: None,
        })
        .unwrap();
        let latest = ReadOnlyEngine::open(&path).unwrap().session().sesno;
        let snapshot = Snapshot::open(&path, latest, Rc::new(RefCell::new(&mut provider))).unwrap();
        assert_eq!(
            snapshot.attr(r, desc).unwrap(),
            Some(DescriptorValue::Text("a committed hunk".into()))
        );
    }

    #[test]
    fn end_state_reads_pending_hunk_formulas_and_template_hashes() {
        let dir = tempfile::tempdir().unwrap();
        let (db, _world, base_site) =
            super::super::super::batch::tests::write_synthetic_world_db(dir.path());
        let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31/binaries/desvir.dat");
        if !schema.exists() {
            return;
        }
        let mut provider = TemplateProvider::open(&schema, Some(0x000B_0692)).unwrap();
        let engine = ReadOnlyEngine::open(&db).unwrap();
        let sesno = engine.session().sesno;
        let snapshot = Snapshot::open(&db, sesno, Rc::new(RefCell::new(&mut provider))).unwrap();

        let refno = base_site;
        let site_noun = e3d_attlib::db1_hash("SITE");
        let attr_hash = e3d_attlib::db1_hash("XLEN");
        let formula_words = vec![101, 202, 303];
        let mut draft = snapshot.record(refno).unwrap().unwrap();
        draft
            .set_hunk_words(
                attr_hash.wrapping_neg(),
                20,
                formula_words.len() as u32,
                formula_words.iter().map(|&w| w as u32).collect(),
            )
            .unwrap();

        let end = EndState::new(&snapshot, None, &[ElementWrite::Update(draft)]);
        assert_eq!(end.expression_words(refno, attr_hash), Some(formula_words));
        let hashes = end
            .noun_attr_hashes(site_noun)
            .expect("provides hashes")
            .unwrap()
            .expect("SITE template exists");
        assert!(!hashes.is_empty());
    }
}
