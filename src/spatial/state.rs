//! [`ReadState`]: element state as one session of a database stores it.

use std::cell::{OnceCell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use crate::fast_hash::FxHashMap;

use e3d_attlib::{db1_dehash, AttlibData};

use super::{
    extraction_attr_value, parsed_explicit_value, parsed_expression_words, SpatialState,
    UndecodableAttr,
};
use crate::engine::{ReadOnlyEngine, ScanTier};
use crate::error::E3dReaderError;
use crate::record::descriptor::{DescriptorValue, ElementExtraction};
use crate::record::template::TemplateProvider;
use crate::record::RecordHeader;
use crate::refno::RefNo;
use crate::session::SessionSelector;

/// Element state as one session of a database stores it — what Codec_Check,
/// gate question Q13g and requirement 6.9 hold the codec and the built-in AABB
/// against.
///
/// An element's record header (noun, owner, the page it is on) is read the
/// first time the element is asked about; its attributes go through the
/// descriptor path only when one is asked for. Both are kept.
///
/// A record that cannot be read answers like a missing element to `noun` and
/// `owner` and as undecodable to `attr`; [`ReadState::failures`] says which
/// records those were and why, so a check can tell them from absent ones.
pub struct ReadState {
    engine: RefCell<ReadOnlyEngine>,
    attlib: Arc<AttlibData>,
    templates: RefCell<TemplateProvider>,
    elements: RefCell<FxHashMap<RefNo, Rc<Element>>>,
    /// Single header scan providing both the indexed element list and owner-to-members index.
    header_scan: OnceCell<Result<HeaderScan, String>>,
}

struct HeaderScan {
    all_elements: Vec<RefNo>,
    members: FxHashMap<RefNo, Vec<RefNo>>,
}

enum Element {
    Absent,
    Read {
        header: RecordHeader,
        page: u32,
        parsed: OnceCell<Result<Box<crate::record::element::ParsedElement>, String>>,
        attributes: OnceCell<Result<ElementExtraction, String>>,
    },
    Unreadable(String),
}

/// The owner a record states when it has none.
const NO_OWNER: RefNo = RefNo { word0: 0, word1: 0 };

impl ReadState {
    /// Open `path` at the session `at` selects; a session not on the chain is
    /// an error, not another session.
    pub fn open(
        path: impl AsRef<Path>,
        at: impl Into<SessionSelector>,
        attlib: AttlibData,
        templates: TemplateProvider,
    ) -> Result<Self, E3dReaderError> {
        Self::open_shared(path, at, Arc::new(attlib), templates)
    }

    /// Open `path` sharing a pre-parsed [`AttlibData`] across multiple databases.
    pub fn open_shared(
        path: impl AsRef<Path>,
        at: impl Into<SessionSelector>,
        attlib: Arc<AttlibData>,
        templates: TemplateProvider,
    ) -> Result<Self, E3dReaderError> {
        Ok(Self {
            engine: RefCell::new(ReadOnlyEngine::open_at(path, at)?),
            attlib,
            templates: RefCell::new(templates),
            elements: RefCell::default(),
            header_scan: OnceCell::new(),
        })
    }

    /// Open `path` directly from `desvir` and `attlib` schema file paths.
    pub fn open_from_paths(
        path: impl AsRef<Path>,
        at: impl Into<SessionSelector>,
        desvir: &Path,
        attlib_path: &Path,
    ) -> Result<Self, String> {
        const DESIGN_TEMPLATE_TYPE: u32 = 0x000B_0692;
        let attlib = AttlibData::parse_file(attlib_path).map_err(|e| format!("attlib: {e}"))?;
        let templates = TemplateProvider::open(desvir, Some(DESIGN_TEMPLATE_TYPE))
            .map_err(|e| format!("templates: {e}"))?;
        Self::open(path.as_ref(), at, attlib, templates)
            .map_err(|e| format!("open database {}: {e}", path.as_ref().display()))
    }

    fn scan_headers(&self) -> Result<&HeaderScan, String> {
        let res = self.header_scan.get_or_init(|| {
            let mut engine = self.engine.borrow_mut();
            let scan = engine
                .scan_elements(ScanTier::Header)
                .map_err(|e| format!("walk the refno index: {e}"))?;
            let mut all_elements = Vec::new();
            let mut members: FxHashMap<RefNo, Vec<RefNo>> = FxHashMap::default();
            for item in scan {
                let element = item.map_err(|e| format!("read an indexed element: {e}"))?;
                all_elements.push(element.refno);
                members.entry(element.owner).or_default().push(element.refno);
            }
            Ok(HeaderScan {
                all_elements,
                members,
            })
        });
        res.as_ref().map_err(String::clone)
    }

    /// Every indexed element in the selected session, cached from a single header scan
    /// shared with [`SpatialState::members`] for non-branch owners.
    pub fn indexed_elements(&self) -> Result<Vec<RefNo>, String> {
        self.scan_headers()
            .map(|scan| scan.all_elements.clone())
    }

    pub fn sesno(&self) -> u32 {
        self.engine.borrow().session().sesno
    }

    pub fn templates(&self) -> &RefCell<TemplateProvider> {
        &self.templates
    }

    /// The page the element's record starts on, or `None` when there is no
    /// such element or its record cannot be read.
    pub fn record_page(&self, refno: RefNo) -> Option<u32> {
        match &*self.element(refno) {
            Element::Read { page, .. } => Some(*page),
            Element::Absent | Element::Unreadable(_) => None,
        }
    }

    /// The records asked about so far that could not be read, with why, in
    /// refno order: unreadable headers, and attributes that failed to extract.
    pub fn failures(&self) -> Vec<(RefNo, String)> {
        let mut failures: Vec<(RefNo, String)> = self
            .elements
            .borrow()
            .iter()
            .filter_map(|(refno, element)| match &**element {
                Element::Unreadable(why) => Some((*refno, why.clone())),
                Element::Read { parsed, attributes, .. } => {
                    let why = parsed.get().and_then(|r| r.as_ref().err())
                        .or_else(|| attributes.get().and_then(|r| r.as_ref().err()));
                    why.map(|message| (*refno, message.clone()))
                }
                Element::Absent => None,
            })
            .collect();
        failures.sort_by_key(|(refno, _)| (refno.word0, refno.word1));
        failures
    }

    fn element(&self, refno: RefNo) -> Rc<Element> {
        if let Some(known) = self.elements.borrow().get(&refno) {
            return Rc::clone(known);
        }
        let element = Rc::new(match self.engine.borrow_mut().find_element(refno) {
            Ok(Some(view)) => Element::Read {
                header: view.header(),
                page: view.page_no,
                parsed: OnceCell::new(),
                attributes: OnceCell::new(),
            },
            Ok(None) => Element::Absent,
            Err(error) => Element::Unreadable(error.to_string()),
        });
        self.elements.borrow_mut().insert(refno, Rc::clone(&element));
        element
    }

    fn parsed_element_result<'a>(
        &self,
        element: &'a Element,
        refno: RefNo,
    ) -> Result<&'a crate::record::element::ParsedElement, String> {
        let Element::Read { parsed, .. } = element else {
            return Err("element absent or unreadable".to_string());
        };
        let result = parsed.get_or_init(|| {
            let mut engine = self.engine.borrow_mut();
            let view = engine
                .find_element(refno)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| format!("{refno} absent on second read"))?;
            let mut parsed =
                crate::record::element::ParsedElement::parse_as(&view.raw_bytes, engine.text_format())
                    .map_err(|error| error.to_string())?;
            // A formula can live in a hunk like any other value; the descriptor
            // path resolves those before it looks, so this must too.
            engine
                .resolve_hunks(&mut parsed)
                .map_err(|error| error.to_string())?;
            Ok(Box::new(parsed))
        });
        result.as_deref().map_err(String::clone)
    }

    fn parsed_element<'a>(
        &self,
        element: &'a Element,
        refno: RefNo,
    ) -> Option<&'a crate::record::element::ParsedElement> {
        self.parsed_element_result(element, refno).ok()
    }
}

impl SpatialState for ReadState {
    fn noun(&self, refno: RefNo) -> Option<u32> {
        match &*self.element(refno) {
            Element::Read { header, .. } => Some(header.noun_hash),
            Element::Absent | Element::Unreadable(_) => None,
        }
    }

    fn owner(&self, refno: RefNo) -> Option<RefNo> {
        match &*self.element(refno) {
            Element::Read { header, .. } if header.owner != NO_OWNER => Some(header.owner),
            _ => None,
        }
    }

    fn attr(&self, refno: RefNo, hash: u32) -> Result<Option<DescriptorValue>, UndecodableAttr> {
        let undecodable = |name: String| UndecodableAttr { refno, name, hash };
        let element = self.element(refno);
        let attributes = match &*element {
            Element::Read {
                header, attributes, ..
            } => attributes.get_or_init(|| {
                let parsed = self.parsed_element_result(&element, refno)?;
                let mut templates = self.templates.borrow_mut();
                let template = templates
                    .template_for(header.noun_hash)
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| format!("missing template for noun 0x{:08X}", header.noun_hash))?;
                crate::engine::extract_parsed_with_optional_dictionary(
                    refno,
                    parsed,
                    Some(&self.attlib),
                    template,
                )
                .map_err(|error| error.to_string())
            }),
            Element::Absent => return Ok(None),
            Element::Unreadable(_) => return Err(undecodable(db1_dehash(hash).unwrap_or_default())),
        };
        let Ok(extraction) = attributes else {
            return Err(undecodable(db1_dehash(hash).unwrap_or_default()));
        };
        extraction_attr_value(extraction, refno, hash)
    }

    fn members(&self, refno: RefNo) -> Option<Vec<RefNo>> {
        // A replacement can have a larger RefNo than its downstream neighbour.
        // Only the stored list defines which P points each tube connects.
        if self.noun(refno).is_some_and(super::rules::records_its_members) {
            let owner = self.element(refno);
            return Some(self.parsed_element(&owner, refno)?.members.clone());
        }
        self.scan_headers()
            .ok()
            .map(|scan| scan.members.get(&refno).cloned().unwrap_or_default())
    }

    fn expression_words(&self, refno: RefNo, hash: u32) -> Option<Vec<i32>> {
        let element = self.element(refno);
        let parsed = self.parsed_element(&element, refno)?;
        parsed_expression_words(parsed, hash)
    }

    fn explicit_value(&self, refno: RefNo, hash: u32) -> Option<DescriptorValue> {
        let element = self.element(refno);
        let parsed = self.parsed_element(&element, refno)?;
        parsed_explicit_value(parsed, hash)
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
