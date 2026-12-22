use std::path::{Path, PathBuf};

use crate::element_name;
use crate::error::E3dReaderError;
use crate::index::reference::ReferenceTable;
use crate::index::{IndexCursor, IndexEntry, SearchResult};
use crate::meta::{DbDescriptor, FileInfo};
use crate::page::cache::PageCache;
use crate::page::{PageHeader, PageId};
use crate::record::element::ParsedElement;
use crate::record::text::TextFormat;
use crate::record::{self, ElementRecordView};
use crate::refno::RefNo;
use crate::session::{
    ChangedElements, SessionDiff, SessionInfo, SessionPage, SessionSelector, TableRoot,
};

/// How much of each element [`ReadOnlyEngine::scan_elements`] reads.
///
/// The tiers exist because the price of a whole-database scan is set by what
/// each element costs: a derived type index needs four header words, a name
/// index needs one explicit attribute, and only a reference index needs the
/// record parsed whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanTier {
    /// The eleven-word record header: noun and owner at one page read per
    /// element, no chain walking.
    Header,
    /// The whole record gathered and parsed, and its stored `NAME` kept.
    Named,
    /// The whole record gathered, parsed and handed over: members and every
    /// explicit attribute, reference-valued ones included.
    Full,
}

/// One element out of [`ReadOnlyEngine::scan_elements`].
#[derive(Debug, Clone)]
pub struct ScannedElement {
    /// The key the index enumerates — confirmed against the record's own
    /// header before this struct is handed out.
    pub refno: RefNo,
    /// Where the record lives: page number in the tree's extent, and the
    /// packed word offset an index leaf states.
    pub page_no: u32,
    pub offset_words: u32,
    pub noun_hash: u32,
    pub owner: RefNo,
    /// The stored `NAME`, from [`ScanTier::Named`] up. `None` on the many
    /// elements that store none — a positional display name is a rendering,
    /// not a stored fact, and a scan hands out stored facts.
    pub name: Option<String>,
    /// The parsed record, on [`ScanTier::Full`].
    pub parsed: Option<ParsedElement>,
}

/// Optional enrichment steps for [`ReadOnlyEngine::extract_element_with_options`].
#[derive(Debug, Default, Clone, Copy)]
pub struct ExtractionOptions<'a> {
    pub catalog: Option<&'a crate::noun_catalog::NounCatalog>,
    pub uda: Option<&'a crate::uda_catalog::UdaCatalog>,
}

/// A streaming pass over every element the selected session indexes.
///
/// Yields elements in key order, one `Result` each: a page or record that
/// cannot be read fails that element and the scan carries on, so the caller
/// decides whether one bad record poisons the whole pass.
pub struct ElementScan<'a> {
    cache: &'a mut PageCache,
    ext: u16,
    tier: ScanTier,
    text_format: TextFormat,
    entries: std::vec::IntoIter<IndexEntry>,
}

fn read_scanned_entry(
    cache: &mut PageCache,
    ext: u16,
    tier: ScanTier,
    text_format: TextFormat,
    entry: &IndexEntry,
) -> Result<ScannedElement, E3dReaderError> {
    let confirm = |stated: RefNo| {
        if stated == entry.refno {
            Ok(())
        } else {
            Err(E3dReaderError::IndexRecordMismatch {
                refno: entry.refno,
                page_no: entry.page_no,
                byte_offset: entry.offset_words * 2,
                found: stated,
            })
        }
    };

    if tier == ScanTier::Header {
        let header = record::read_record_header(
            cache,
            PageId::new(ext, entry.page_no),
            entry.offset_words,
        )?;
        confirm(header.refno)?;
        return Ok(ScannedElement {
            refno: entry.refno,
            page_no: entry.page_no,
            offset_words: entry.offset_words,
            noun_hash: header.noun_hash,
            owner: header.owner,
            name: None,
            parsed: None,
        });
    }

    let view = record::read_element_record(cache, ext, entry)?;
    let parsed =
        ParsedElement::parse_as(&view.raw_bytes, text_format).map_err(|error| {
            E3dReaderError::Other(format!("{}: gathered record parses: {error}", entry.refno))
        })?;
    confirm(parsed.refno)?;
    Ok(ScannedElement {
        refno: entry.refno,
        page_no: entry.page_no,
        offset_words: entry.offset_words,
        noun_hash: parsed.noun_hash,
        owner: parsed.owner,
        name: element_name::stored_name(&parsed),
        parsed: (tier == ScanTier::Full).then_some(parsed),
    })
}

impl ElementScan<'_> {
    /// How many elements remain, the one about to be yielded included.
    pub fn remaining(&self) -> usize {
        self.entries.len()
    }

    fn read(&mut self, entry: &IndexEntry) -> Result<ScannedElement, E3dReaderError> {
        read_scanned_entry(self.cache, self.ext, self.tier, self.text_format, entry)
    }
}

impl Iterator for ElementScan<'_> {
    type Item = Result<ScannedElement, E3dReaderError>;

    fn next(&mut self) -> Option<Self::Item> {
        let entry = self.entries.next()?;
        crate::read_stats::note_scanned_element();
        Some(self.read(&entry))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.entries.size_hint()
    }
}

/// Version-adjacent facts persisted in the database header and selected
/// session.
///
/// These fields deliberately carry no inferred [`crate::E3dVersion`]:
/// `CRINFO` names the creator, `TMPLVN` protects template compatibility, and
/// the DAB tag names the engine that wrote one session. None is, by itself, a
/// durable selector between the `e3d210` and `e3d31` SchemaPacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseHeaderDiagnostics {
    pub database: PathBuf,
    pub template_type_hash: u32,
    pub template_type_name: Option<String>,
    pub template_version: i32,
    pub creation_info: Option<String>,
    pub header_format: Option<u32>,
    pub session_page: PageId,
    pub session_number: u32,
    pub dabacon_version_tag: Option<String>,
}

/// Read-only engine for supported E3D 2.1/3.1 database files, as of one session.
pub struct ReadOnlyEngine {
    view: crate::session::DbView,
    file_info: FileInfo,
}

/// Open a database read-only and return its descriptor/latest-session
/// diagnostics without scanning any element tree.
pub fn database_header_diagnostics(
    path: impl AsRef<Path>,
) -> Result<DatabaseHeaderDiagnostics, E3dReaderError> {
    Ok(ReadOnlyEngine::open(path)?.header_diagnostics())
}

impl ReadOnlyEngine {
    /// Open a database file for read-only access.
    ///
    /// Reads page 0 (descriptor), page 1 (file info) and the newest session
    /// page, which is where the index root comes from.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, E3dReaderError> {
        Self::open_with_cache(path, 256)
    }

    pub fn open_with_cache(
        path: impl AsRef<Path>,
        cache_capacity: usize,
    ) -> Result<Self, E3dReaderError> {
        Self::open_selected(path, SessionSelector::Latest, cache_capacity)
    }

    /// Open as of one named session rather than the newest.
    ///
    /// The index is copy-on-write, so a session page carries the root as it
    /// stood then and opening "at session N" is the choice of which root to
    /// descend — see [`crate::session`]. A caller pinning a watermark wants
    /// exactly this: the tree as of the session whose data is known to have
    /// landed, not whatever the file has grown since.
    ///
    /// A session that is not in the chain is an `Err` naming it. Falling back
    /// to the newest would answer a different question than the one asked, and
    /// one level up that reads as "the element changed".
    ///
    /// Takes a bare session number or any [`SessionSelector`]:
    /// `open_at(path, 264)` and `open_at(path, SessionSelector::AtOrBefore(200))`
    /// both work.
    pub fn open_at(
        path: impl AsRef<Path>,
        at: impl Into<SessionSelector>,
    ) -> Result<Self, E3dReaderError> {
        Self::open_selected(path, at.into(), 256)
    }

    /// The one open path: `open` is this with [`SessionSelector::Latest`].
    ///
    /// Session selection goes through [`crate::session::resolve`], the crate's
    /// only resolver, rather than a second one written here. It costs one page
    /// per session step, once per engine.
    fn open_selected(
        path: impl AsRef<Path>,
        at: SessionSelector,
        cache_capacity: usize,
    ) -> Result<Self, E3dReaderError> {
        let view = crate::session::DbView::open_at_with_cache(path, at, cache_capacity)?;
        Self::from_view(view)
    }

    /// Promotes an already-open [`crate::session::DbView`] without reopening
    /// the file, re-walking the session chain, or recounting a database open.
    pub(crate) fn from_view(mut view: crate::session::DbView) -> Result<Self, E3dReaderError> {
        let page1 = view.pages_mut().get_page(FileInfo::PAGE_INDEX)?;
        let file_info = FileInfo::parse_page1(page1)?;
        Ok(Self { view, file_info })
    }

    pub fn descriptor(&self) -> &DbDescriptor {
        self.view.descriptor()
    }

    /// How this database stores text, from the header's `FORMAT` word
    /// (`+0x154`): `1` is UTF-8 as it lies, anything else is the escaped
    /// project charset. This is what `core.dll` branches on before reading any
    /// string, and what every record and session page parsed through this
    /// engine decodes under. See [`crate::record::text`].
    pub fn text_format(&self) -> TextFormat {
        self.view.text_format()
    }

    pub(crate) fn view_mut(&mut self) -> &mut crate::session::DbView {
        &mut self.view
    }

    /// Header diagnostics for the session this engine was opened at.
    ///
    /// [`Self::open`] reports the newest session. [`Self::open_at`] reports the
    /// selected historical session, including the DAB engine tag stored on
    /// that exact session page.
    pub fn header_diagnostics(&self) -> DatabaseHeaderDiagnostics {
        let descriptor = self.view.descriptor();
        let session = self.view.session();
        DatabaseHeaderDiagnostics {
            database: self.view.path().to_path_buf(),
            template_type_hash: descriptor.db_type_hash,
            template_type_name: descriptor.db_type_name(),
            template_version: descriptor.template_version,
            creation_info: descriptor.creation_info.clone(),
            header_format: descriptor.header_format,
            session_page: session.page,
            session_number: session.sesno,
            dabacon_version_tag: session.dabacon_version_tag.clone(),
        }
    }

    pub fn file_info(&self) -> &FileInfo {
        &self.file_info
    }

    pub fn page_size(&self) -> u32 {
        self.view.pages().page_size()
    }

    pub fn io_stats(&self) -> crate::page::IoStats {
        self.view.stats()
    }

    pub fn sessions_read(&self) -> u32 {
        self.view.sessions_read()
    }

    pub fn pages_mut(&mut self) -> &mut PageCache {
        self.view.pages_mut()
    }

    /// Complete pages addressable in this file.
    ///
    /// Nothing in the header records a page count, so the file length is the
    /// only bound. The word previously used here was page 1's extent-table
    /// cursor target — a refno prefix — which capped `ams7000_0001` at 15192
    /// of its 53406 pages.
    pub fn readable_page_count(&self) -> u32 {
        self.view.pages().physical_page_count()
    }

    pub fn path(&self) -> &Path {
        self.view.path()
    }

    /// The files this engine reads, as `(extent number, path)` in extent
    /// order: the primary it was opened on and the sibling extents the open
    /// attached (see [`crate::page::io::PageReader::extent_paths`]).
    pub fn extent_paths(&self) -> Vec<(u16, PathBuf)> {
        self.view.pages().reader().extent_paths()
    }

    /// Read raw page bytes.
    pub fn read_page(&mut self, page_no: u32) -> Result<&[u8], E3dReaderError> {
        if page_no >= self.readable_page_count() {
            return Err(E3dReaderError::PageOutOfRange {
                page_no,
                total_pages: self.readable_page_count(),
            });
        }
        self.view.pages_mut().get_page(page_no)
    }

    /// Parse the header of a page.
    pub fn read_page_header(&mut self, page_no: u32) -> Result<PageHeader, E3dReaderError> {
        let data = self.read_page(page_no)?;
        PageHeader::parse(data).ok_or_else(|| E3dReaderError::InvalidPage {
            page_no,
            detail: "page too small for header".to_string(),
        })
    }

    /// Every session, newest first.
    ///
    /// Delegates to [`crate::session::DbView::walk_sessions`] so every session
    /// page is read and parsed at most once over this engine's lifetime.
    pub fn sessions(&mut self) -> Result<Vec<SessionInfo>, E3dReaderError> {
        let chain = self.view.walk_sessions()?;
        Ok(chain.iter().map(SessionInfo::from).collect())
    }

    /// The session this engine answers as of, and the root it descends from.
    pub fn session(&self) -> &SessionPage {
        self.view.session()
    }

    pub fn index_root(&self) -> PageId {
        self.view.index_root()
    }

    /// Shared cursor over this engine's pinned session, for internal planners.
    pub(crate) fn index_cursor(&mut self) -> IndexCursor<'_> {
        let root = self.view.index_root();
        IndexCursor::at_root(self.view.pages_mut(), root)
    }

    /// What changed between two sessions of this file.
    pub fn diff_sessions(
        &mut self,
        from: impl Into<SessionSelector>,
        to: impl Into<SessionSelector>,
    ) -> Result<SessionDiff, E3dReaderError> {
        self.view.diff_sessions(from, to)
    }

    /// The same range one retained session at a time. See
    /// [`crate::session::diff::diff_steps`].
    pub fn diff_steps(
        &mut self,
        from: impl Into<SessionSelector>,
        to: impl Into<SessionSelector>,
    ) -> Result<Vec<SessionDiff>, E3dReaderError> {
        self.view.diff_steps(from, to)
    }

    /// The records behind a diff, read through this engine's cache. See
    /// [`SessionDiff::elements`].
    pub fn changed_elements<'a>(&'a mut self, diff: &'a SessionDiff) -> ChangedElements<'a> {
        self.view.changed_elements(diff)
    }

    /// The named trees this session points at, beyond the refno index.
    pub fn tables(&self) -> &[TableRoot] {
        self.view.tables()
    }

    /// One reverse-reference table of the selected session, or `None` when the
    /// session names no table by that hash.
    ///
    /// `name_hash` is `db1_hash("SPRE")` and the like — the reference
    /// attribute, not the `SPBREF`-style pseudo-attribute that reads it back.
    pub fn reference_table(&mut self, name_hash: u32) -> Option<ReferenceTable<'_>> {
        let root = self.view.table_root(name_hash)?;
        Some(ReferenceTable::at_root(self.view.pages_mut(), root, name_hash))
    }

    /// Everything **in this database** that references `target` through
    /// `name_hash`.
    ///
    /// An absent table answers empty: a database that never wrote through this
    /// attribute has no referrers to report, which is the same fact. A table
    /// that is there and cannot be read is an `Err`, never an empty answer.
    ///
    /// This is one database's half of the answer. `DB_MDB::findElements` runs
    /// the same search over every database of a type and unions the results,
    /// because a table is stored in the *referring* database — see the module
    /// note on [`crate::index::reference`].
    pub fn referrers_of(
        &mut self,
        name_hash: u32,
        target: RefNo,
    ) -> Result<Vec<RefNo>, E3dReaderError> {
        let Some(mut table) = self.reference_table(name_hash) else {
            return Ok(Vec::new());
        };
        table
            .referrers_of(target)
            .map_err(|source| E3dReaderError::Other(source.to_string()))
    }

    /// The `NAME` table of the selected session — every stored name and the
    /// element it belongs to — or `None` when the session names no such table.
    ///
    /// See [`crate::index::named`] for the page layout; this is the table
    /// `core.dll` keeps a type-15 attribute's uniqueness in.
    pub fn name_table(&mut self) -> Option<crate::index::NamedTable<'_>> {
        let hash = crate::index::name_table_hash();
        let root = self.view.table_root(hash)?;
        Some(crate::index::NamedTable::at_root(
            self.view.pages_mut(),
            root,
            hash,
        ))
    }

    /// The element stored under exactly `name` (leading `/` included), by one
    /// descent of the `NAME` table — no element scan. The name is keyed the
    /// way this file stores text ([`Self::text_format`]), so `反应堆` is
    /// found on a `FORMAT 0` file under its `&~ … &` key.
    ///
    /// `Ok(None)` means the table has no such name, or the session has no
    /// `NAME` table at all; a table that is there and cannot be read is an
    /// `Err`.
    pub fn find_by_name(&mut self, name: &str) -> Result<Option<RefNo>, E3dReaderError> {
        let format = self.text_format();
        let Some(mut table) = self.name_table() else {
            return Ok(None);
        };
        Ok(table.lookup_name_as(name, format)?)
    }

    /// Find one RefNo in the index of the selected session.
    ///
    /// Delegates to [`IndexCursor`], which is the crate's only descent.
    pub fn search_index(&mut self, target: RefNo) -> Result<Option<SearchResult>, E3dReaderError> {
        self.search_index_at(self.view.index_root(), target)
    }

    fn search_index_at(
        &mut self,
        root: PageId,
        target: RefNo,
    ) -> Result<Option<SearchResult>, E3dReaderError> {
        crate::read_stats::note_index_point_lookup();
        let found = IndexCursor::at_root(self.view.pages_mut(), root)
            .seek(target)
            .map_err(|source| E3dReaderError::IndexError {
                page_no: root.page,
                detail: source.to_string(),
            })?
            .found;

        Ok(found.map(|record| SearchResult {
            entry: record.entry(),
            leaf_page_no: record.leaf.page,
        }))
    }

    /// Every RefNo the selected session indexes, in key order.
    ///
    /// Walks the one live tree. The scan this replaces read every page in the
    /// file and took the leaf entries of every index page it found, live or
    /// not: on the 429-database corpus that is 940 694 entries against the
    /// 789 831 the live trees hold, so 16% of what it returned was an address
    /// out of a tree no session can reach.
    pub fn indexed_refnos(&mut self) -> Result<Vec<(RefNo, u32, u32)>, E3dReaderError> {
        let root = self.view.index_root();
        let mut out = Vec::new();
        for found in IndexCursor::at_root(self.view.pages_mut(), root).walk() {
            let found = found.map_err(|source| E3dReaderError::IndexError {
                page_no: root.page,
                detail: source.to_string(),
            })?;
            out.push((found.refno, found.loc.page.page, found.loc.offset_words));
        }
        Ok(out)
    }

    /// Every element the selected session indexes, read at the chosen depth.
    ///
    /// One walk of the live tree names the elements — the same walk
    /// [`Self::indexed_refnos`] makes, so the two cannot disagree about what
    /// exists — then each element's pages are read as the iterator is driven.
    /// Elements arrive in key order. This is the primitive a derived index is
    /// built from: the file states no index but the RefNo tree, so type, name
    /// and back-reference lookups all start as one pass over everything.
    ///
    /// The entry list is collected up front (24 bytes an element, ~19 MiB for
    /// the largest corpus file), so the tree is not descended per element and
    /// the scan's page reads run in tree order.
    pub fn scan_elements(&mut self, tier: ScanTier) -> Result<ElementScan<'_>, E3dReaderError> {
        crate::read_stats::note_scan_call();
        let root = self.view.index_root();
        let text_format = self.text_format();
        let mut entries = Vec::new();
        for found in IndexCursor::at_root(self.view.pages_mut(), root).walk() {
            let found = found.map_err(|source| E3dReaderError::IndexError {
                page_no: root.page,
                detail: source.to_string(),
            })?;
            entries.push(found.entry());
        }
        Ok(ElementScan {
            text_format,
            cache: self.view.pages_mut(),
            ext: root.ext,
            tier,
            entries: entries.into_iter(),
        })
    }

    /// Parallel counterpart of [`Self::scan_elements`]: preserves key order and element fields
    /// identically while distributing page reads and record parsing across contiguous index chunks.
    pub fn scan_elements_parallel(
        &mut self,
        tier: ScanTier,
        threads: usize,
    ) -> Result<Vec<Result<ScannedElement, E3dReaderError>>, E3dReaderError> {
        if threads <= 1 {
            return Ok(self.scan_elements(tier)?.collect());
        }
        crate::read_stats::note_scan_call();
        let root = self.view.index_root();
        let text_format = self.text_format();
        let mut entries = Vec::new();
        for found in IndexCursor::at_root(self.view.pages_mut(), root).walk() {
            let found = found.map_err(|source| E3dReaderError::IndexError {
                page_no: root.page,
                detail: source.to_string(),
            })?;
            entries.push(found.entry());
        }
        if entries.len() < 256 {
            let ext = root.ext;
            let cache = self.view.pages_mut();
            return Ok(entries
                .iter()
                .map(|entry| {
                    crate::read_stats::note_scanned_element();
                    read_scanned_entry(cache, ext, tier, text_format, entry)
                })
                .collect());
        }

        let n_workers = threads.min(entries.len() / 128).max(1);
        if n_workers <= 1 {
            let ext = root.ext;
            let cache = self.view.pages_mut();
            return Ok(entries
                .iter()
                .map(|entry| {
                    crate::read_stats::note_scanned_element();
                    read_scanned_entry(cache, ext, tier, text_format, entry)
                })
                .collect());
        }

        let ext = root.ext;
        let base_reader = self.view.pages().reader();
        let chunk_size = entries.len().div_ceil(n_workers);
        let chunk_results: Vec<Vec<Result<ScannedElement, E3dReaderError>>> =
            std::thread::scope(|scope| {
                let mut handles = Vec::with_capacity(n_workers);
                for chunk in entries.chunks(chunk_size) {
                    let reader = base_reader.clone_for_parallel_read();
                    handles.push(scope.spawn(move || {
                        let mut local_cache = PageCache::new(reader, 256);
                        chunk
                            .iter()
                            .map(|entry| {
                                read_scanned_entry(&mut local_cache, ext, tier, text_format, entry)
                            })
                            .collect::<Vec<_>>()
                    }));
                }
                handles
                    .into_iter()
                    .map(|h| h.join().expect("scan_elements_parallel worker panicked"))
                    .collect()
            });

        let mut out = Vec::with_capacity(entries.len());
        for chunk in chunk_results {
            for item in chunk {
                crate::read_stats::note_scanned_element();
                out.push(item);
            }
        }
        Ok(out)
    }

    /// Find an element by RefNo: one descent, then the record it addresses.
    ///
    /// `Ok(None)` means the session does not index that RefNo. A record that
    /// answers to a different name is an error, not a miss — across the 429
    /// databases the index was settled on, none of the 789 831 keys does.
    ///
    /// Three fallbacks used to sit under this call, and all three were paying
    /// for the wrong root. It searched every tree in the file, kept the copy
    /// furthest into it, and if nothing confirmed, read the whole file
    /// backwards looking for the RefNo as a byte pattern. The eleven leaves
    /// `ams1112_0001` has for 17496/950, ten of them addressing an unrelated
    /// element, are ten dead trees and one live one.
    pub fn find_element(
        &mut self,
        refno: RefNo,
    ) -> Result<Option<ElementRecordView>, E3dReaderError> {
        self.find_element_at_root(self.view.index_root(), refno)
    }

    /// Read the unpublished tree while a staged writer holds the file lock.
    pub(crate) fn find_element_at_root(
        &mut self,
        root: PageId,
        refno: RefNo,
    ) -> Result<Option<ElementRecordView>, E3dReaderError> {
        let Some(found) = self.search_index_at(root, refno)? else {
            return Ok(None);
        };
        // The index entry inherits its root's physical extent.
        let ext = root.ext;
        let view = record::read_element_record(self.view.pages_mut(), ext, &found.entry)?;
        let stated = RefNo::new(
            u32::from_be_bytes(view.raw_bytes[4..8].try_into().expect("record header")),
            u32::from_be_bytes(view.raw_bytes[8..12].try_into().expect("record header")),
        );
        if stated != refno {
            return Err(E3dReaderError::IndexRecordMismatch {
                refno,
                page_no: found.entry.page_no,
                byte_offset: found.entry.offset_words * 2,
                found: stated,
            });
        }
        Ok(Some(view))
    }

    /// The database's WORLD element, by point lookup — no element scan.
    ///
    /// Looks up [`DbDescriptor::world_refno`] (`primary_extent_ref / 0`) in
    /// this session's index and confirms the record really is a `WORL` with a
    /// null owner. `Ok(None)` means the index has no element at that address
    /// (the three project-administration database types keep their WORLD
    /// elsewhere; see [`DbDescriptor::world_refno`]). An element *is* there
    /// but is not a `WORL` is data this library does not understand and is
    /// reported as [`E3dReaderError::NotAWorld`] rather than guessed around.
    ///
    /// This is the tree-root entry point that replaces "scan the database for
    /// the `WORL` noun": one B+tree descent and one record read per database.
    pub fn world(&mut self) -> Result<Option<ElementRecordView>, E3dReaderError> {
        let refno = self.descriptor().world_refno();
        let Some(view) = self.find_element(refno)? else {
            return Ok(None);
        };
        let header = view.header();
        if header.noun_hash != e3d_attlib::db1_hash("WORL") || header.owner.is_valid() {
            return Err(E3dReaderError::NotAWorld {
                refno,
                noun_hash: header.noun_hash,
                owner: header.owner,
            });
        }
        Ok(Some(view))
    }

    /// Read the record at an address the caller already has.
    ///
    /// A bare page number names a page of the primary extent; a caller who
    /// has an address in another extent has a `PageId` saying so and
    /// [`record::read_element_record`] takes it directly.
    ///
    /// The RefNo is carried into the view unchecked, so a caller probing a
    /// location can still see which element is really there.
    pub fn read_element_direct(
        &mut self,
        refno: RefNo,
        page_no: u32,
        offset_words: u32,
    ) -> Result<ElementRecordView, E3dReaderError> {
        use crate::index::IndexEntry;
        let entry = IndexEntry {
            refno,
            page_no,
            offset_words,
            flag: 0,
        };
        record::read_element_record(self.view.pages_mut(), PageId::PRIMARY, &entry)
    }

    /// Decode every descriptor-backed attribute for one persisted element.
    ///
    /// The returned vector preserves descriptor order and includes an explicit status
    /// for non-implicit, metadata-missing, unsupported, and out-of-bounds attributes.
    ///
    /// A value the record keeps out of itself in a hunk (storage types 20–23)
    /// is read through its directory entry first ([`Self::resolve_hunks`]),
    /// so it arrives as the int array, real array, text or string list it is
    /// — `DecodedExplicit`, like any other explicit value — rather than as
    /// the five address words. A chain that cannot be read is
    /// [`ResolveError::Hunk`].
    pub fn extract_element_with_descriptors(
        &mut self,
        refno: RefNo,
        attlib: &e3d_attlib::AttlibData,
        provider: &mut record::template::TemplateProvider,
    ) -> Result<record::descriptor::ElementExtraction, ResolveError> {
        let (extraction, _) = self.extract_element_with_parsed(refno, attlib, provider)?;
        Ok(extraction)
    }

    /// Single-pass extraction returning both decoded attributes and the
    /// hunk-resolved [`ParsedElement`], so callers never re-read the record
    /// from disk or miss [`Self::resolve_hunks`] when materializing UDAs.
    pub fn extract_element_with_parsed(
        &mut self,
        refno: RefNo,
        attlib: &e3d_attlib::AttlibData,
        provider: &mut record::template::TemplateProvider,
    ) -> Result<(record::descriptor::ElementExtraction, ParsedElement), ResolveError> {
        let view = self
            .find_element(refno)
            .map_err(ResolveError::Io)?
            .ok_or(ResolveError::ElementNotFound(refno))?;
        let mut parsed = ParsedElement::parse_as(&view.raw_bytes, self.text_format())
            .map_err(ResolveError::ParseFailed)?;
        self.resolve_hunks(&mut parsed)?;
        let template = provider
            .template_for(parsed.noun_hash)
            .map_err(ResolveError::TemplateLoad)?
            .ok_or(ResolveError::TemplateMissing(parsed.noun_hash))?;

        let extraction =
            self.extract_parsed_element_with_descriptors(refno, &parsed, attlib, template)?;
        Ok((extraction, parsed))
    }

    /// Extract one element and apply optional logical-catalog enrichment and
    /// UDA materialization in a single disk read and hunk-resolution pass.
    pub fn extract_element_with_options(
        &mut self,
        refno: RefNo,
        attlib: &e3d_attlib::AttlibData,
        provider: &mut record::template::TemplateProvider,
        options: ExtractionOptions<'_>,
    ) -> Result<record::descriptor::ElementExtraction, ResolveError> {
        let (mut extraction, parsed) =
            self.extract_element_with_parsed(refno, attlib, provider)?;
        if let Some(catalog) = options.catalog {
            catalog.enrich_extraction(&mut extraction);
        }
        if let Some(uda) = options.uda {
            uda.materialize_for_element(&mut extraction, &parsed.explicit_attributes);
        }
        Ok(extraction)
    }

    /// Replace every hunk directory entry in `parsed`'s explicit stream with
    /// the value it points at, read off this engine's pages
    /// ([`record::hunk::resolve_hunks`]). Returns how many entries were
    /// resolved — 0 for the vast majority of records, which keep every value
    /// inline. The entry keeps its hunk type code, so a caller can still tell
    /// where the value lived; a writer re-emitting the record wants the
    /// unresolved form (`RecordDraft::from_record_bytes` reads the bytes, not
    /// this).
    pub fn resolve_hunks(
        &mut self,
        parsed: &mut record::element::ParsedElement,
    ) -> Result<usize, record::hunk::HunkError> {
        // Every page of the descended tree inherits the root's extent, and a
        // hunk is on the writer's output page beside its record.
        let ext = self.view.index_root().ext;
        record::hunk::resolve_hunks(self.view.pages_mut(), ext, parsed)
    }

    /// Decode a record the caller already holds. Delegates to the free
    /// function [`extract_parsed_element_with_descriptors`]; nothing here needs
    /// the engine — which also means a hunk directory entry in the record
    /// stays the five words it is unless the caller ran
    /// [`Self::resolve_hunks`] over the record first.
    pub fn extract_parsed_element_with_descriptors(
        &self,
        refno: RefNo,
        parsed: &record::element::ParsedElement,
        attlib: &e3d_attlib::AttlibData,
        template: &record::template::NounTemplate,
    ) -> Result<record::descriptor::ElementExtraction, ResolveError> {
        extract_parsed_element_with_descriptors(refno, parsed, attlib, template)
    }
}

/// Decode every descriptor-backed attribute of a parsed record.
///
/// Pure: the record, the schema and the template are all in hand, so no page
/// is read and no engine is needed. [`ReadOnlyEngine::extract_element_with_descriptors`]
/// finds and parses the record first and then comes here;
/// [`crate::session::delta`] comes here with the two records of a changed
/// element, which it read through a diff rather than through a lookup.
pub fn extract_parsed_element_with_descriptors(
    refno: RefNo,
    parsed: &record::element::ParsedElement,
    attlib: &e3d_attlib::AttlibData,
    template: &record::template::NounTemplate,
) -> Result<record::descriptor::ElementExtraction, ResolveError> {
    extract_parsed_with_optional_dictionary(refno, parsed, Some(attlib), template)
}

pub(crate) fn extract_parsed_with_optional_dictionary(
    refno: RefNo,
    parsed: &record::element::ParsedElement,
    attlib: Option<&e3d_attlib::AttlibData>,
    template: &record::template::NounTemplate,
) -> Result<record::descriptor::ElementExtraction, ResolveError> {
    {
        if template.noun_hash != parsed.noun_hash {
            return Err(ResolveError::TemplateNounMismatch {
                expected: parsed.noun_hash,
                actual: template.noun_hash,
            });
        }
        if !template.is_authoritative() {
            return Err(ResolveError::TemplateNotAuthoritative(parsed.noun_hash));
        }
        let (format_word_10, layout) = match read_implicit_u32(parsed, 10) {
            Some(format_word) => (
                format_word,
                record::template::NounTemplate::layout_from_format_word(format_word),
            ),
            None if template.attrs.iter().all(|attribute| {
                attribute.compact.location.word_offset() == 0
                    && attribute.wide.location.word_offset() == 0
            }) =>
            {
                (0, record::template::StorageLayout::Compact)
            }
            None => return Err(ResolveError::FormatWordMissing(parsed.noun_hash)),
        };
        let template_index = template.attr_index(attlib);
        let attributes = template
            .attrs
            .iter()
            .zip(template_index.metas.iter())
            .map(|(descriptor, meta)| {
                let def = meta.def.as_ref();
                let mut extracted = record::descriptor::extract_attribute_with_semantics(
                    parsed,
                    descriptor,
                    meta.semantics,
                    def,
                    layout,
                    meta.name.clone(),
                );
                if extracted.status == record::descriptor::AttributeExtractionStatus::NonImplicit {
                    if let Some(explicit) = parsed
                        .explicit_attributes
                        .iter()
                        .rev()
                        .find(|attribute| attribute.hash == descriptor.hash)
                    {
                        extracted.value = Some(explicit_bitset(explicit, descriptor).unwrap_or_else(|| {
                            explicit_value_to_descriptor_value(
                                &explicit.value,
                                meta.semantics,
                                def,
                                descriptor.storage_type_code,
                                descriptor.hash,
                            )
                        }));
                        extracted.status =
                            record::descriptor::AttributeExtractionStatus::DecodedExplicit;
                    }
                }
                // Nothing persisted: the noun's own default record answers,
                // exactly as `sub_5B03B90` answers a `GCEA` that found no value.
                if matches!(
                    extracted.status,
                    record::descriptor::AttributeExtractionStatus::NonImplicit
                        | record::descriptor::AttributeExtractionStatus::DefaultRequired
                ) {
                    if let Some(default) = record::descriptor::extract_default_with_semantics(
                        descriptor,
                        meta.semantics,
                        def,
                        &template.defaults,
                        meta.name.clone(),
                    ) {
                        extracted.value = default.value;
                        extracted.status =
                            record::descriptor::AttributeExtractionStatus::TemplateDefault;
                    }
                }
                extracted
            })
            .collect();

        Ok(record::descriptor::ElementExtraction {
            refno,
            owner: parsed.owner,
            noun_hash: parsed.noun_hash,
            noun_name: template_index.noun_name.clone(),
            implicit_word_count: parsed.impl_len_words.max(0) as u32,
            format_word_10,
            layout,
            attributes,
            attr_index: record::descriptor::AttrIndexSlot(Some(template_index)),
        })
    }
}

fn read_implicit_u32(parsed: &record::element::ParsedElement, word: u32) -> Option<u32> {
    let start = word as usize * 4;
    Some(u32::from_be_bytes(
        parsed
            .implicit_data
            .get(start..start + 4)?
            .try_into()
            .ok()?,
    ))
}

// Only interpret a canonical counted bitset when both the persisted tag and
// the template agree. Preserve unknown shapes as raw words for lossless reads.
fn explicit_bitset(
    field: &record::explicit::ExplicitAttribute,
    descriptor: &record::template::TemplateAttr,
) -> Option<record::descriptor::DescriptorValue> {
    if descriptor.storage_type_code != 9 || field.type_code != 9 << 10 {
        return None;
    }
    let record::explicit::ExplicitValue::RawWords(words) = &field.value else {
        return None;
    };
    let (&count, data) = words.split_first()?;
    if usize::from(field.data_words) != words.len()
        || count == 0
        || (descriptor.logical_count != 0 && count > descriptor.logical_count)
        || count.div_ceil(32) as usize != data.len()
        || (count % 32 != 0 && data.last()? >> (count % 32) != 0)
    {
        return None;
    }
    let bits = (0..count)
        .map(|i| data[(i / 32) as usize] & (1 << (i % 32)) != 0)
        .collect();
    Some(record::descriptor::DescriptorValue::BoolArray(bits))
}

fn explicit_value_to_descriptor_value(
    value: &record::explicit::ExplicitValue,
    semantics: Option<e3d_attlib::AttrSemantics>,
    def: Option<&e3d_attlib::AttrDefEntry>,
    storage_type_code: u32,
    attribute_hash: u32,
) -> record::descriptor::DescriptorValue {
    use record::descriptor::DescriptorValue;
    use record::explicit::ExplicitValue;
    match value {
        // Explicit one-word angles carry the same signed centidegrees as
        // implicit words (descriptor::decode_value). A missing ATGTDF entry
        // must not erase the catalog's ANGL unit, as it did for RAIL.BANG.
        ExplicitValue::Integer(value)
            if storage_type_code == 3
                && (semantics.is_some_and(e3d_attlib::AttrSemantics::is_angle)
                    || (semantics.is_none() && e3d_attlib::is_angle_attr(attribute_hash)))
                && !semantics.is_some_and(|s| matches!(s.logical_type, 1 | 3))
                && !def.is_some_and(|def| matches!(def.data_type, 1 | 3)) =>
        {
            DescriptorValue::Real(f64::from(*value) / 100.0)
        }
        ExplicitValue::Integer(value) if semantics.is_some() => {
            let sem = semantics.unwrap();
            if sem.logical_type == 1 {
                DescriptorValue::Int(*value)
            } else if sem.logical_type == 3 && (*value == 0 || *value == 1) {
                DescriptorValue::Bool(*value == 1)
            } else if sem.logical_type == 6 || storage_type_code == 3 {
                let raw = *value as u32;
                DescriptorValue::Word {
                    raw,
                    text: e3d_attlib::lookup_system_name(raw)
                        .map(String::from)
                        .or_else(|| e3d_attlib::db1_dehash(raw)),
                }
            } else {
                DescriptorValue::Int(*value)
            }
        }
        ExplicitValue::Integer(value)
            if def.is_some_and(|def| matches!(def.data_type, 5 | 6)) || storage_type_code == 3 =>
        {
            let raw = *value as u32;
            DescriptorValue::Word {
                raw,
                text: e3d_attlib::lookup_system_name(raw)
                    .map(String::from)
                    .or_else(|| e3d_attlib::db1_dehash(raw)),
            }
        }
        ExplicitValue::Integer(value) => DescriptorValue::Int(*value),
        ExplicitValue::Real(value) => DescriptorValue::Real(*value),
        ExplicitValue::Bool(value) => DescriptorValue::Bool(*value),
        ExplicitValue::Text(value) => DescriptorValue::Text(value.clone()),
        ExplicitValue::RefNo(value) => DescriptorValue::RefNo(*value),
        ExplicitValue::IntArray(value) if semantics.is_some() => {
            let sem = semantics.unwrap();
            if sem.logical_type == 6 {
                DescriptorValue::WordArray(value.iter().map(|item| *item as u32).collect())
            } else if matches!(sem.logical_type, 1 | 10 | 12) {
                DescriptorValue::IntArray(value.clone())
            } else {
                DescriptorValue::RawWords(value.iter().map(|item| *item as u32).collect())
            }
        }
        // A word array is stored exactly like an integer array, so it arrives
        // here as one: SBOL's `Bitems` reported [546602, 702806, 702806,
        // 546602] where E3D reports NUT WASH WASH NUT — the same four words
        // undehashed.
        ExplicitValue::IntArray(value)
            if def.is_some_and(|def| matches!(def.data_type, 5 | 6)) || storage_type_code == 3 =>
        {
            DescriptorValue::WordArray(value.iter().map(|item| *item as u32).collect())
        }
        ExplicitValue::IntArray(value) if def.is_none() => {
            DescriptorValue::RawWords(value.iter().map(|item| *item as u32).collect())
        }
        ExplicitValue::IntArray(value) => DescriptorValue::IntArray(value.clone()),
        ExplicitValue::RealArray(value) => DescriptorValue::RealArray(value.clone()),
        ExplicitValue::RefNoArray(value) => DescriptorValue::RefNoArray(value.clone()),
        ExplicitValue::TextList(value) => DescriptorValue::TextList(value.clone()),
        ExplicitValue::RawWords(value) => DescriptorValue::RawWords(value.clone()),
    }
}

#[cfg(test)]
mod explicit_semantic_tests {
    use super::*;

    #[test]
    fn explicit_bitset_rejects_noncanonical_or_unrelated_storage() {
        use record::explicit::{ExplicitAttribute, ExplicitValue};
        let mut attr = record::template::TemplateAttr::single_word(42);
        attr.storage_type_code = 9;
        attr.logical_count = 100;
        let field = |words: &[u32]| ExplicitAttribute {
            hash: 42,
            type_code: 9 << 10,
            data_words: words.len() as u16,
            is_uda: false,
            value: ExplicitValue::RawWords(words.to_vec()),
        };
        for bad in [
            &[][..],
            &[0],
            &[1],
            &[33, 1],
            &[1, 2],
            &[32, 1, 0],
            &[101, 0, 0, 0, 0],
            &[u32::MAX, 1],
        ] {
            assert_eq!(explicit_bitset(&field(bad), &attr), None);
        }
        let mut good = field(&[3, 5]);
        assert_eq!(
            explicit_bitset(&good, &attr),
            Some(record::descriptor::DescriptorValue::BoolArray(vec![true, false, true]))
        );
        good.data_words = 1;
        assert_eq!(explicit_bitset(&good, &attr), None);
        good.data_words = 2;
        good.type_code = 17 << 10;
        assert_eq!(explicit_bitset(&good, &attr), None);
        good.type_code = 9 << 10;
        attr.storage_type_code = 17;
        assert_eq!(explicit_bitset(&good, &attr), None);
    }

    #[test]
    fn authoritative_zero_attribute_noun_extracts_as_empty() {
        let noun_hash = 0x000B_FA34;
        let parsed = record::element::ParsedElement {
            impl_len_words: 6,
            refno: RefNo::new(24_575, 13),
            noun_hash,
            owner: RefNo::new(24_575, 1),
            prefix_offset: 0,
            implicit_data: vec![0; 24],
            members: Vec::new(),
            explicit_attributes: Vec::new(),
            record_end: 24,
            total_size: 24,
            text_format: record::text::TextFormat::Detect,
        };

        let extraction = extract_parsed_element_with_descriptors(
            parsed.refno,
            &parsed,
            &e3d_attlib::AttlibData::default(),
            &record::template::NounTemplate::new(noun_hash),
        )
        .expect("an authoritative zero-attribute template is a complete description");

        assert_eq!(extraction.noun_hash, noun_hash);
        assert_eq!(extraction.noun_name.as_deref(), Some("DTWL"));
        assert_eq!(extraction.implicit_word_count, 6);
        assert_eq!(extraction.format_word_10, 0);
        assert!(extraction.attributes.is_empty());
    }

    #[test]
    fn explicit_integer_uses_word_storage_semantics_without_attlib_definition() {
        let value = explicit_value_to_descriptor_value(
            &record::explicit::ExplicitValue::Integer(914_199),
            None,
            None,
            3,
            0,
        );

        assert_eq!(
            value,
            record::descriptor::DescriptorValue::Word {
                raw: 914_199,
                text: Some("FALS".into()),
            }
        );
    }

    #[test]
    fn explicit_word_angle_uses_the_same_units_as_implicit_storage() {
        use record::descriptor::DescriptorValue;
        use record::explicit::ExplicitValue;
        for (raw, expected) in [(0, 0.0), (-9000, -90.0), (1150, 11.5)] {
            let value = explicit_value_to_descriptor_value(
                &ExplicitValue::Integer(raw),
                None,
                None,
                3,
                e3d_attlib::db1_hash("BANG"),
            );
            assert_eq!(value, DescriptorValue::Real(expected));
        }
        assert_eq!(
            explicit_value_to_descriptor_value(
                &ExplicitValue::Real(11.5),
                None,
                None,
                3,
                e3d_attlib::db1_hash("BANG")
            ),
            DescriptorValue::Real(11.5)
        );
        assert!(matches!(
            explicit_value_to_descriptor_value(
                &ExplicitValue::Integer(-9000),
                None,
                None,
                3,
                e3d_attlib::db1_hash("JUSL")
            ),
            DescriptorValue::Word { .. }
        ));
    }

    #[test]
    fn explicit_non_word_storage_with_ityp11_does_not_become_word() {
        let sem = e3d_attlib::AttrSemantics {
            hash: e3d_attlib::db1_hash("BDIA"),
            logical_type: 4,
            db_type: 1,
            size: 1000,
            ityp: Some(11),
            unit: None,
        };
        assert_eq!(
            explicit_value_to_descriptor_value(
                &record::explicit::ExplicitValue::Integer(42),
                Some(sem),
                None,
                2,
                sem.hash,
            ),
            record::descriptor::DescriptorValue::Int(42)
        );
    }
}

/// Error returned when extracting descriptor-backed element attributes.
#[derive(Debug, thiserror::Error)]
pub enum ResolveError {
    #[error("I/O error during element lookup: {0}")]
    Io(E3dReaderError),
    #[error("element not found: RefNo({0})")]
    ElementNotFound(RefNo),
    #[error("element record parse failed: {0}")]
    ParseFailed(String),
    #[error(transparent)]
    TemplateLoad(#[from] record::template::TemplateLoadError),
    #[error("noun descriptor template is missing for 0x{0:08X}")]
    TemplateMissing(u32),
    #[error("noun descriptor template is empty for 0x{0:08X}")]
    TemplateEmpty(u32),
    #[error("noun template 0x{0:08X} has names but no physical descriptor locations")]
    TemplateNotAuthoritative(u32),
    #[error("element noun 0x{0:08X} has no implicit format word 10")]
    FormatWordMissing(u32),
    #[error("template noun mismatch: element noun 0x{expected:08X}, template noun 0x{actual:08X}")]
    TemplateNounMismatch { expected: u32, actual: u32 },
    #[error("a value stored out of the record could not be read: {0}")]
    Hunk(#[from] record::hunk::HunkError),
}
