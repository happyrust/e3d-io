//! Re-emit an isolated primary-extent database's current indexed snapshot.
//! Unlike the text dump, no attribute is translated to display text here.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

use super::{build_session_page, new_data_page, put_word, BlockCursor, NewSession, SessionClock};
use crate::engine::ReadOnlyEngine;
use crate::page::PageId;
use crate::record::hunk::{is_hunk_type, read_hunk, HunkRef};
use crate::refno::RefNo;
use sha2::{Digest, Sha256};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const WORDS: usize = 512;
const BYTES: usize = WORDS * 4;
const INDEX: u32 = 13_387_743;
const CLAIM: u32 = 7_618_377;
const NAME: u32 = 639_374;
const SPATIAL: u32 = 230_902_453;
const PRIMARY: u16 = 1;

fn ensure(ok: bool, msg: &str) -> Result<()> {
    if !ok {
        return Err(io::Error::new(io::ErrorKind::InvalidData, msg.to_string()).into());
    }
    Ok(())
}

#[derive(Default, Debug, serde::Serialize, PartialEq, Eq)]
pub struct Inventory {
    pub records: u64,
    pub member_slots: u64,
    pub explicit_words: u64,
    pub hunks: u64,
    pub names: u64,
    pub spatial: u64,
    pub claims: u64,
    pub tables: usize,
    pub table_pages: usize,
    pub logical_sha256: String,
}

struct Sink<'a> {
    output: BufWriter<&'a mut File>,
    current: Option<(u32, Vec<u8>, usize)>,
    next: u32,
    count: u32,
}
impl Sink<'_> {
    fn push(&mut self, page: u32, data: &[u8]) -> Result<()> {
        ensure(
            page == self.count && data.len() == BYTES,
            "unexpected page sequence",
        )?;
        self.output.write_all(data)?;
        self.count += 1;
        Ok(())
    }
    fn flush_data(&mut self) -> Result<()> {
        if let Some((n, page, _)) = self.current.take() {
            self.push(n, &page)?
        }
        Ok(())
    }
    fn page(&mut self, data: &[u8]) -> Result<u32> {
        self.flush_data()?;
        let id = self.next;
        self.next += 1;
        self.push(id, data)?;
        Ok(id)
    }
    fn record(
        &mut self,
        r: RefNo,
        header: &[u8],
        members: &[u32],
        fields: &mut [u32],
        hunks: &[(usize, u32, u16, Vec<u32>)],
    ) -> Result<(u32, u32)> {
        let working = self
            .current
            .take()
            .unwrap_or_else(|| new_data_page(&mut self.next, WORDS));
        let mut c = BlockCursor {
            page_words: WORDS,
            ext: PRIMARY,
            working,
            done: Vec::new(),
            next: &mut self.next,
        };
        for (pos, hash, ty, payload) in hunks {
            let (page, packed) = c.place_block(3, &[*hash, u32::from(*ty)], 2, payload, r);
            fields[*pos] = page;
            fields[*pos + 1] = packed;
        }
        let width = header.len() / 4;
        if c.working.2 + width > WORDS {
            let (page, data, _) = std::mem::replace(&mut c.working, new_data_page(c.next, WORDS));
            c.done.push((page, data));
        }
        let (number, buf, offset) = &mut c.working;
        let page = *number;
        let at = *offset;
        buf[4 * at..4 * at + header.len()].copy_from_slice(header);
        *offset += width;
        let (mp, ma) = c.place_block(2, &[], 1, members, r);
        let (ep, ea) = c.place_block(1, &[], 1, fields, r);
        let data = if c.working.0 == page {
            &mut c.working.1
        } else {
            &mut c
                .done
                .iter_mut()
                .find(|v| v.0 == page)
                .ok_or("missing record header")?
                .1
        };
        for (i, v) in [ep, ea, mp, ma].into_iter().enumerate() {
            put_word(data, at + 6 + i, v)
        }
        self.current = Some(c.working);
        for (n, data) in c.done {
            self.push(n, &data)?
        }
        Ok((page, super::record::pack_offset(at as u32, PRIMARY)))
    }
}

fn word(buf: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(buf[4 * at..4 * at + 4].try_into().unwrap())
}
struct Walk<'a, 'b> {
    db: ReadOnlyEngine,
    visited: HashSet<u32>,
    last: u32,
    sink: Option<&'a mut Sink<'b>>,
    hash: Sha256,
    counts: Inventory,
    checking: bool,
}
impl Walk<'_, '_> {
    fn feed(&mut self, values: &[u32]) {
        self.hash.update((values.len() as u64).to_be_bytes());
        for v in values {
            self.hash.update(v.to_be_bytes())
        }
    }
    fn reencode(&mut self, r: RefNo, page: u32, packed: u32) -> Result<(u32, u32)> {
        ensure(
            packed & 8191 == 1 && (packed >> 13) > 0 && page > 1 && page <= self.last,
            "bad data address",
        )?;
        let view = self.db.read_element_direct(r, page, packed >> 12)?;
        let bytes = &view.raw_bytes;
        ensure(
            bytes.len() >= 44 && word(bytes, 1) == r.word0 && word(bytes, 2) == r.word1,
            "wrong indexed record",
        )?;
        let header_len = word(bytes, 0) as usize;
        ensure(
            (11..WORDS).contains(&header_len) && bytes.len() >= header_len * 4,
            "invalid implicit record length",
        )?;
        let header = &bytes[..header_len * 4];
        let mut members = vec![];
        let mut fields = vec![];
        let mut at = header_len * 4;
        while at < bytes.len() {
            let block = crate::record::block::block_at(bytes, at, r).ok_or("bad record tail")?;
            let payload = bytes.get(block.payload(at)).ok_or("short tail")?;
            let target = match block.kind {
                crate::record::block::BlockKind::Members => &mut members,
                crate::record::block::BlockKind::Explicit => &mut fields,
            };
            target.extend(
                payload
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .copied()
                    .map(u32::from_be_bytes),
            );
            at += block.total_bytes;
        }
        let fmt = word(header, 10);
        let m = (fmt & 0x3fff) as usize;
        let e = ((fmt >> 14) & 0x3fff) as usize;
        fn trim(data: &mut Vec<u32>, n: usize) -> Result<()> {
            ensure(n <= data.len(), "short member or explicit stream")?;
            if n == 0x3fff {
                while data.last() == Some(&0) {
                    data.pop();
                }
            } else {
                data.truncate(n);
            }
            Ok(())
        }
        trim(&mut members, m)?;
        trim(&mut fields, e)?;
        ensure(members.len().is_multiple_of(2), "odd member array")?;
        let mut chunks = Vec::new();
        self.hash.update(&header[..24]);
        self.hash.update(&header[40..]);
        let mut pos = 0;
        while pos < fields.len() {
            if fields[pos] == 0 && fields[pos..].iter().all(|x| *x == 0) {
                break;
            }
            let shape = *fields.get(pos + 1).ok_or("short field header")?;
            let end = pos + 2 + (shape & 0xffff) as usize;
            ensure(end <= fields.len(), "short field data")?;
            let code = (shape >> 16) as u16;
            if is_hunk_type(code >> 10) {
                let h = HunkRef::from_words(code, &fields[pos + 2..end]).ok_or("invalid hunk")?;
                ensure(
                    u64::from(h.words) <= u64::from(self.last) * WORDS as u64,
                    "oversized hunk",
                )?;
                let payload = read_hunk(self.db.pages_mut(), PRIMARY, r, &h)?;
                self.feed(&payload);
                chunks.push((pos + 3, fields[pos], h.hunk_type, payload));
                fields[pos + 3] = 0;
                fields[pos + 4] = 0;
            }
            pos = end;
        }
        self.counts.records += 1;
        self.counts.hunks += chunks.len() as u64;
        self.counts.member_slots += (members.len() / 2) as u64;
        self.counts.explicit_words += fields.len() as u64;
        self.feed(&members);
        self.feed(&fields);
        if let Some(sink) = self.sink.as_mut() {
            sink.record(r, header, &members, &mut fields, &chunks)
        } else {
            Ok((page, packed))
        }
    }
    fn tree(&mut self, pg: u32, table: u32, expected: Option<(u32, u32, u32)>) -> Result<u32> {
        ensure(
            pg > 1 && pg <= self.last && self.visited.insert(pg),
            "out-of-range or cyclic tree page",
        )?;
        let mut data = self.db.read_page(pg)?.to_vec();
        let level = word(&data, 2);
        let key = word(&data, 3);
        let value = word(&data, 4);
        ensure(
            word(&data, 0) == 5
                && word(&data, 1) == table
                && level <= 24
                && expected.is_none_or(|v| v == (level, key, value)),
            "unexpected tree page",
        )?;
        ensure(
            match table {
                INDEX | CLAIM => (key, value) == (2, 2),
                NAME => (key, value) == (u32::MAX, 2),
                SPATIAL => (key, value) == (4, 7),
                _ => matches!(key, 4 | 5 | 7) && value == 0,
            },
            "unsupported table format",
        )?;
        let stop = WORDS
            .checked_sub(word(&data, 6) as usize)
            .ok_or("bad tree page length")?;
        ensure(
            stop >= 7 && (level == 0 || stop > 7),
            "empty internal tree node",
        )?;
        self.hash.update(&data[..28]);
        let mut offset = 7;
        while offset < stop {
            let size = if key == u32::MAX {
                word(&data, offset) as usize + 1
            } else {
                key as usize
            };
            let at = offset + size;
            let end = at + if level == 0 { value as usize } else { 2 };
            ensure(size > 0 && end <= stop, "invalid tree slot width")?;
            self.hash.update(&data[offset * 4..at * 4]);
            if level != 0 {
                ensure(word(&data, at + 1) == 1, "non-primary tree child")?;
                let child = self.tree(word(&data, at), table, Some((level - 1, key, value)))?;
                put_word(&mut data, at, child);
            } else if table == INDEX {
                let r = RefNo::new(word(&data, offset), word(&data, offset + 1));
                let (p, address) = self
                    .reencode(r, word(&data, at), word(&data, at + 1))
                    .map_err(|err| format!("record {r}: {err}"))?;
                put_word(&mut data, at, p);
                put_word(&mut data, at + 1, address);
            } else if table == CLAIM {
                ensure(word(&data, at) == 0, "live claim on source")?;
                ensure(
                    !self.checking || word(&data, at + 1) == 2,
                    "claim points outside rebuilt session",
                )?;
                self.counts.claims += 1;
                if self.sink.is_some() {
                    put_word(&mut data, at + 1, 2);
                }
            } else {
                self.hash.update(&data[at * 4..end * 4]);
                if table == NAME {
                    self.counts.names += 1;
                }
                if table == SPATIAL {
                    self.counts.spatial += 1;
                }
            }
            offset = end;
        }
        data[stop * 4..].fill(0);
        self.counts.table_pages += 1;
        if let Some(sink) = self.sink.as_mut() {
            sink.page(&data)
        } else {
            Ok(pg)
        }
    }
}

fn id(n: u32) -> PageId {
    PageId::new(PRIMARY, n)
}

pub(super) fn pending(path: &Path) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("invalid DB path")?;
    let marker = path.with_file_name(format!(".{name}.e3dio-pending"));
    match marker.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => Err("pending recovery or inaccessible pending marker".into()),
    }
}

fn visit(
    path: &Path,
    output: Option<&mut File>,
    check_output: bool,
) -> Result<(u32, String, u32, Inventory)> {
    pending(path)?;
    let mut db = ReadOnlyEngine::open(path)?;
    let descriptor = db.descriptor().clone();
    let kind = descriptor.db_type_name().ok_or("missing type")?;
    ensure(
        matches!(kind.as_str(), "DESI" | "CATA" | "PADD" | "PROP" | "DICT"),
        "unsupported database kind",
    )?;
    let session = db.session().clone();
    ensure(
        descriptor.page_size_words == WORDS as u32
            && descriptor.ext_no == 1
            && db.extent_paths().len() == 1
            && session.page.ext == PRIMARY
            && session.end.ext == PRIMARY
            && session.index_root.ext == PRIMARY
            && session.claim.ext == PRIMARY,
        "only ordinary 2048-byte single extents are supported",
    )?;
    let mut head = db.read_page(0)?.to_vec();
    let bucket = db.read_page(1)?.to_vec();
    ensure(
        word(&head, 3) == 1
            && word(&head, 5) == 0
            && word(&head, 6) == u32::MAX
            && word(&head, 7) == 0
            && word(&head, 103) == 0
            && word(&bucket, 0) == 1
            && word(&bucket, 2) >= 2
            && word(&bucket, 2) < WORDS as u32
            && (word(&bucket, 2) - 2).is_multiple_of(3)
            && (5..=word(&bucket, 2) as usize)
                .step_by(3)
                .all(|i| word(&bucket, i) == 0)
            && session.end.page >= session.page.page
            && session.end.page < db.readable_page_count(),
        "not a complete master DB",
    )?;
    let text = db.text_format();
    let clock = SessionClock::now(session.zone_offset_seconds().unwrap_or(0));
    let mut sink = output.map(|f| Sink {
        output: BufWriter::with_capacity(1 << 20, f),
        current: None,
        next: 0,
        count: 0,
    });
    let first = super::session_page::build_first_session_page(
        BYTES,
        &NewSession {
            page: id(4),
            sesno: 1,
            end: id(4),
            index_root: id(2),
            claim_root: id(3),
            table_overrides: &[],
            table_additions: &[],
            base_sesno: 0,
            user: "e3dio",
            comment: "",
            clock,
            text,
        },
    )?;
    if check_output {
        ensure(
            db.readable_page_count() == session.page.page + 1
                && [94, 95, 96].iter().all(|i| word(&head, *i) == 0),
            "extra pages or unexpected counters",
        )?;
        let start = db.read_page(4)?;
        ensure(
            word(start, 0) == 3
                && word(start, 1) == u32::MAX
                && word(start, 2) == u32::MAX
                && word(start, 3) == 1
                && word(start, 5) == 4
                && word(start, 7) == 2
                && word(start, 9) == 3
                && word(start, 199) == 0
                && &start[503 * 4..505 * 4] == super::E3DIO_VERSION_TAG,
            "invalid initial session",
        )?;
        for (n, key) in [(2, INDEX), (3, CLAIM)] {
            let p = db.read_page(n)?;
            ensure(
                [5, key, 0, 2, 2, 0, 505]
                    .into_iter()
                    .enumerate()
                    .all(|(i, x)| word(p, i) == x)
                    && p[28..].iter().all(|v| *v == 0),
                "invalid empty index",
            )?;
        }
        ensure(
            session.sesno == 2
                && session.end == session.page
                && word(db.read_page(session.page.page)?, 1) == 4
                && &db.read_page(session.page.page)?[503 * 4..505 * 4] == super::E3DIO_VERSION_TAG,
            "not a rebuilt two-session snapshot",
        )?;
    }
    if let Some(s) = sink.as_mut() {
        s.page(&[0; BYTES])?;
        s.page(&bucket)?;
        for key in [INDEX, CLAIM] {
            let mut page = [0; BYTES];
            for (i, w) in [5, key, 0, 2, 2, 0, 505].into_iter().enumerate() {
                put_word(&mut page, i, w)
            }
            s.page(&page)?;
        }
        s.page(&first)?;
    }
    let mut visit = Walk {
        db,
        visited: HashSet::new(),
        last: session.end.page,
        sink: sink.as_mut(),
        hash: Sha256::new(),
        counts: Inventory::default(),
        checking: check_output,
    };
    let tables = visit.db.tables().to_vec();
    visit.hash.update(&bucket);
    let index_root = id(visit.tree(session.index_root.page, INDEX, None)?);
    let claim_root = id(visit.tree(session.claim.page, CLAIM, None)?);
    let mut entries = Vec::new();
    for t in tables {
        ensure(
            t.root.ext == PRIMARY
                && t.name_hash != INDEX
                && t.name_hash != CLAIM
                && !entries.iter().any(|(k, _)| *k == t.name_hash),
            "bad table entry",
        )?;
        entries.push((t.name_hash, id(visit.tree(t.root.page, t.name_hash, None)?)));
    }
    visit.counts.tables = entries.len();
    ensure(visit.counts.records > 0, "empty index")?;
    if let Some(s) = visit.sink {
        let target = id(s.next);
        let current = build_session_page(
            &first,
            id(4),
            &NewSession {
                page: target,
                sesno: 2,
                end: target,
                index_root,
                claim_root,
                table_overrides: &[],
                table_additions: &entries,
                base_sesno: 1,
                user: "e3dio",
                comment: "Current model rebuilt by e3d-io",
                clock,
                text,
            },
        )?;
        s.page(&current)?;
        s.output.flush()?;
        put_word(&mut head, 10, target.page);
        put_word(&mut head, 94, 0);
        put_word(&mut head, 95, 0);
        put_word(&mut head, 96, 0);
        s.output.seek(SeekFrom::Start(0))?;
        s.output.write_all(&head)?;
        s.output.flush()?;
        s.output.get_ref().sync_all()?;
    }
    for i in [10, 94, 95, 96] {
        put_word(&mut head, i, 0);
    }
    visit.hash.update(&head);
    visit.counts.logical_sha256 = format!("{:x}", visit.hash.finalize());
    Ok((descriptor.db_mark, kind, session.sesno, visit.counts))
}

fn checked(source: (u32, String, u32, Inventory), out: &Path) -> Result<serde_json::Value> {
    let (no, kind, ses, counts) = visit(out, None, true)?;
    ensure(
        no == source.0 && kind == source.1 && counts == source.3,
        "snapshot inventory or logical data changed",
    )?;
    Ok(
        serde_json::json!({"format":"e3d-snapshot/1","dbno":no,"kind":kind,"source_session":source.2,
 "output_session":ses,"inventory":counts,"history_preserved":false,"verified":true}),
    )
}

/// Open both complete physical files and compare their indexed contents, including formulas and spatial keys.
pub fn verify(source: &Path, out: &Path) -> Result<serde_json::Value> {
    ensure(
        source.canonicalize()? != out.canonicalize()?,
        "source equals output",
    )?;
    let before = fingerprint(source)?;
    let report = checked(visit(source, None, false)?, out)?;
    ensure(
        before == fingerprint(source)?,
        "source changed during comparison",
    )?;
    Ok(report)
}

pub(super) fn fingerprint(path: &Path) -> Result<[u8; 32]> {
    pending(path)?;
    ensure(
        path.symlink_metadata()?.is_file(),
        "expected a regular file",
    )?;
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    Ok(hash.finalize().into())
}

/// Write to a new sibling and publish without overwriting a pre-existing output.
pub fn rebuild(source: &Path, out: &Path) -> Result<serde_json::Value> {
    pending(out)?;
    ensure(!out.try_exists()?, "output already exists")?;
    let name = out
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("invalid output path")?;
    let tmp = out.with_file_name(format!(".{name}.{}.building", std::process::id()));
    let mut file = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
    let result = (|| {
        let initial = fingerprint(source)?;
        let src = visit(source, Some(&mut file), false)?;
        drop(file);
        let report = checked(src, &tmp)?;
        pending(source)?;
        pending(out)?;
        let final_state = fingerprint(source)?;
        ensure(initial == final_state, "source changed")?;
        std::fs::hard_link(&tmp, out)?;
        Ok(report)
    })();
    std::fs::remove_file(tmp)?;
    result
}
