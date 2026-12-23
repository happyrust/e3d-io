//! Whole-page I/O on a dabacon file that is being appended to.
//!
//! `core.dll` addresses blocks 1-based (`FHDBWN`: `offset = (blk - 1) ×
//! page_bytes`, A9 of the write-path note); this crate's page numbers are the
//! 0-based ones the index and the session pages state, so a page lands at
//! `page_no × page_bytes` — the same arithmetic
//! [`PageId::byte_offset`](crate::page::PageId::byte_offset) uses on the read
//! side. Words are big-endian on disk, which is the caller's business: this
//! type moves bytes.
//!
//! A page written past the current end extends the file;
//! the pages between the old end and the new one, if any, are left to the
//! caller, who allocates page numbers contiguously and so never leaves a hole
//! (A7: "文件只在尾部增长、无洞").
//!
//! The session end can precede physical EOF. A rollback must restore the
//! bytes reused after that end as well as remove any newly appended bytes.

use std::collections::{btree_map::Entry, BTreeMap};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::page::PageSize;

use super::WriteError;

/// A read/write handle on one dabacon file.
#[derive(Debug)]
pub struct PageFile {
    path: PathBuf,
    file: File,
    size: PageSize,
    /// Only the Windows sentinel needs explicit release on drop.
    #[cfg(windows)]
    locked: bool,
    #[cfg(test)]
    pub(super) fail_next_sync: bool,
    #[cfg(test)]
    pub(super) short_write_at: Option<u32>,
}

/// Before-images for the part of a staged write that was already on disk.
/// Ordinary appends have an empty map. The final page may be incomplete.
#[derive(Debug)]
pub(super) struct AppendUndo {
    original_len: u64,
    overwritten: BTreeMap<u32, Vec<u8>>,
}

impl AppendUndo {
    /// Stream the pre-stage bytes while the staging handle is still locked.
    /// Some databases have a physical tail after the last logical page.
    pub(super) fn copy_original(&self, file: &PageFile, output: &mut impl Write) -> std::io::Result<()> {
        let mut input = file.handle().try_clone()?;
        let mut position = 0;
        for (page, bytes) in &self.overwritten {
            let start = u64::from(*page) * file.size.bytes() as u64;
            copy_range(&mut input, output, position, start)?;
            output.write_all(bytes)?;
            position = start + bytes.len() as u64;
        }
        copy_range(&mut input, output, position, self.original_len)
    }
}

fn copy_range(input: &mut File, output: &mut impl Write, start: u64, end: u64) -> std::io::Result<()> {
    let len = end.checked_sub(start).ok_or(std::io::ErrorKind::InvalidData)?;
    input.seek(SeekFrom::Start(start))?;
    if std::io::copy(&mut input.take(len), output)? != len {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

/// A gap ends the reader's automatic extent discovery. For writes also
/// reject a later sibling left behind after an intermediate volume was lost.
pub(super) fn ensure_single_extent(path: &Path) -> Result<(), WriteError> {
    let Some(primary) = crate::page::io::extent_path(path, 1) else {
        return Ok(());
    };
    let Some((stem, number)) = path.file_name().and_then(|s| s.to_str())
        .and_then(|s| s.rsplit_once('_')) else { return Ok(()) };
    let unsupported = |ext| WriteError::MultiExtent { path: path.to_owned(), ext };
    if primary != path {
        return Err(unsupported(number.parse().unwrap_or(u32::MAX)));
    }
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let io = |e| WriteError::io(path, e);
    for entry in std::fs::read_dir(parent).map_err(io)? {
        let name = entry.map_err(io)?.file_name();
        let Some((other, suffix)) = name.to_str().and_then(|s| s.rsplit_once('_')) else {
            continue;
        };
        let same = if cfg!(windows) { stem.eq_ignore_ascii_case(other) } else { stem == other };
        if !same || suffix.len() < number.len() || !suffix.bytes().all(|c| c.is_ascii_digit()) {
            continue;
        }
        // A numeric sibling outside PageId's range or an alias using
        // additional leading zeroes cannot certify a single-volume database.
        let ext = suffix.parse::<u32>().unwrap_or(u32::MAX);
        if ext != 1 || suffix != number {
            return Err(unsupported(ext));
        }
    }
    Ok(())
}

/// Do not follow a marker symlink, even if it is dangling. A recovered
/// file must be explicitly released by the responsible recovery procedure.
pub(super) fn ensure_no_pending(path: &Path) -> std::io::Result<()> {
    let canonical = std::fs::canonicalize(path)?;
    // A sibling marker cannot guard a second hard-link name.
    #[cfg(any(windows, unix))]
    {
        let handle = std::fs::File::open(&canonical)?;
        super::equipment::storage::file_id(&handle)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    for db in [path, canonical.as_path()] {
        let marker = super::equipment::storage::pending(db)
            .map_err(std::io::Error::other)?;
        match std::fs::symlink_metadata(&marker) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
            Ok(_) => return Err(std::io::Error::other(format!(
                "unresolved equipment operation at {}; verify recovery before writing",
                marker.display()
            ))),
        }
    }
    Ok(())
}

impl PageFile {
    /// Open for reading and writing. The page size comes from page 0's
    /// `PGSIZE` word (+0x34), read here so that every later call agrees with
    /// the file about where a page starts.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, WriteError> {
        Self::open_with(path.as_ref(), OpenOptions::new().read(true).write(true))
    }

    // Branch publication uses the database sentinel. Allow existing byte-range
    // locks to report actual I/O failures, but deny path replacement on Windows.
    pub(super) fn connection_writer(path: &Path) -> Result<Self, WriteError> {
        let mut options = OpenOptions::new();
        options.read(true).write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(3); // FILE_SHARE_READ | FILE_SHARE_WRITE
        }
        let mut file = Self::open_with(path, &options)?;
        file.lock_for_write()?;
        Ok(file)
    }

    /// The caller retains the original sentinel handle for the entire operation.
    /// A failed stage, commit or rollback can drop this I/O handle independently.
    pub(super) fn connection_io(&self) -> Result<Self, WriteError> {
        let file = self.file.try_clone().map_err(|e| WriteError::io(&self.path, e))?;
        Ok(Self {
            file,
            path: self.path.clone(),
            size: self.size,
            #[cfg(windows)]
            locked: false,
            #[cfg(test)]
            fail_next_sync: false,
            #[cfg(test)]
            short_write_at: None,
        })
    }

    // Hold the writer guard from the source fingerprint through read-back.
    // A second read handle is allowed, but a replacement or second writer is not.
    pub(super) fn guarded(path: &Path) -> Result<Self, WriteError> {
        let mut options = OpenOptions::new();
        options.read(true).write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1); // FILE_SHARE_READ
        }
        let mut file = Self::open_with(path, &options)?;
        file.lock_for_write()?;
        Ok(file)
    }

    pub(super) fn handle(&self) -> &File {
        &self.file
    }

    fn open_with(path: &Path, options: &OpenOptions) -> Result<Self, WriteError> {
        let path = path.to_owned();
        let mut file = options.open(&path)
            .map_err(|source| WriteError::io(&path, source))?;
        let mut head = [0u8; 0x38];
        file.seek(SeekFrom::Start(0))
            .and_then(|_| file.read_exact(&mut head))
            .map_err(|source| WriteError::io(&path, source))?;
        let words = u32::from_be_bytes(head[0x34..0x38].try_into().expect("four bytes"));
        let size = PageSize::from_header_words(words).map_err(|source| WriteError::PageSize {
            path: path.clone(),
            words,
            detail: source.to_string(),
        })?;
        Ok(Self {
            path,
            file,
            size,
            #[cfg(windows)]
            locked: false,
            #[cfg(test)]
            fail_next_sync: false,
            #[cfg(test)]
            short_write_at: None,
        })
    }

    /// Acquire the write lock without waiting. Windows uses the same one-byte
    /// QXMO sentinel as E3D. Elsewhere writers cooperate using the standard
    /// whole-file lock. It is released when the owning file handle is dropped.
    /// Contention returns WriteError::Locked before any pages are changed.
    pub fn lock_for_write(&mut self) -> Result<(), WriteError> {
        self.acquire_write_lock()?;
        // The device/move flows create their own marker *after* acquiring
        // this handle. Staging through the same handle must not reacquire it.
        if let Err(source) = ensure_no_pending(&self.path) {
            #[cfg(windows)]
            {
                sentinel::unlock(&self.file);
                self.locked = false;
            }
            #[cfg(not(windows))]
            self.file.unlock().map_err(|e| WriteError::io(&self.path, e))?;
            return Err(WriteError::io(&self.path, source));
        }
        Ok(())
    }

    fn acquire_write_lock(&mut self) -> Result<(), WriteError> {
        #[cfg(windows)]
        {
            if sentinel::try_lock_exclusive(&self.file) {
                self.locked = true;
                Ok(())
            } else {
                Err(WriteError::Locked { path: self.path.clone() })
            }
        }
        #[cfg(not(windows))]
        match self.file.try_lock() {
            Ok(()) => Ok(()),
            Err(std::fs::TryLockError::WouldBlock) => Err(WriteError::Locked { path: self.path.clone() }),
            Err(std::fs::TryLockError::Error(source)) => Err(WriteError::io(&self.path, source)),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn page_size(&self) -> PageSize {
        self.size
    }

    /// Whole pages the file holds right now, by its length.
    pub fn physical_page_count(&self) -> Result<u32, WriteError> {
        Ok((self.len_bytes()? / self.size.bytes() as u64) as u32)
    }

    fn len_bytes(&self) -> Result<u64, WriteError> {
        self.file
            .metadata()
            .map(|metadata| metadata.len())
            .map_err(|source| WriteError::io(&self.path, source))
    }

    /// One page, exactly `page_size` bytes.
    pub fn read_page(&mut self, page_no: u32) -> Result<Vec<u8>, WriteError> {
        self.read_page_prefix(page_no, self.size.bytes())
    }

    fn read_page_prefix(&mut self, page_no: u32, len: usize) -> Result<Vec<u8>, WriteError> {
        let mut page = vec![0u8; len];
        let offset = u64::from(page_no) * self.size.bytes() as u64;
        self.file
            .seek(SeekFrom::Start(offset))
            .and_then(|_| self.file.read_exact(&mut page))
            .map_err(|source| WriteError::io_page(&self.path, page_no, source))?;
        Ok(page)
    }

    /// Write one page at `page_no`, extending the file when it lies past the
    /// end. The buffer must be exactly one page.
    pub fn write_page(&mut self, page_no: u32, page: &[u8]) -> Result<(), WriteError> {
        if page.len() != self.size.bytes() {
            return Err(WriteError::PageLength {
                page_no,
                len: page.len(),
                want: self.size.bytes(),
            });
        }
        self.write_page_prefix(page_no, page)
    }

    fn write_page_prefix(&mut self, page_no: u32, page: &[u8]) -> Result<(), WriteError> {
        let offset = u64::from(page_no) * self.size.bytes() as u64;
        #[cfg(test)]
        if self.short_write_at == Some(page_no) {
            self.short_write_at = None;
            self.file.seek(SeekFrom::Start(offset))
                .and_then(|_| self.file.write_all(&page[..page.len() / 2]))
                .map_err(|e| WriteError::io_page(&self.path, page_no, e))?;
            return Err(WriteError::io_page(&self.path, page_no, std::io::ErrorKind::WriteZero.into()));
        }
        self.file
            .seek(SeekFrom::Start(offset))
            .and_then(|_| self.file.write_all(page))
            .map_err(|source| WriteError::io_page(&self.path, page_no, source))
    }

    /// Flush staged pages, any bucket-table update, and finally page 0
    /// separately to preserve publication order.
    pub fn sync(&mut self) -> Result<(), WriteError> {
        let _timer = super::equipment::metrics::time("sync");
        #[cfg(test)]
        if std::mem::take(&mut self.fail_next_sync) {
            return Err(WriteError::io(&self.path, std::io::Error::other("injected sync failure")));
        }
        self.file
            .sync_all()
            .map_err(|source| WriteError::io(&self.path, source))
    }

    /// 把文件截回 `len_bytes` 并同步。截断在持锁的这个句柄上做：先放锁再截，
    /// 别的写入者可能在两步之间追加，它的页会被一起截掉。
    pub fn truncate(&mut self, len_bytes: u64) -> Result<(), WriteError> {
        let truncated = self.file
            .set_len(len_bytes)
            .map_err(|source| WriteError::io(&self.path, source));
        // Even a failed truncate may follow successful before-image writes.
        truncated.and(self.sync())
    }

    /// Write and sync the pages, returning the exact previous length. On
    /// failure, restore any bytes overwritten before the physical end too.
    /// Truncation alone only undoes a successful append starting at EOF.
    pub fn append_pages(&mut self, pages: &[(u32, Vec<u8>)]) -> Result<u64, WriteError> {
        self.stage_pages(pages).map(|undo| undo.original_len)
    }

    pub(super) fn stage_pages(
        &mut self,
        pages: &[(u32, Vec<u8>)],
    ) -> Result<AppendUndo, WriteError> {
        self.stage_pages_with_space(pages, |path, needed| {
            let canonical = std::fs::canonicalize(path)?;
            super::equipment::storage::space(&canonical, needed)
                .map_err(|e| std::io::Error::other(e.to_string()))
        })
    }

    fn stage_pages_with_space(
        &mut self,
        pages: &[(u32, Vec<u8>)],
        check: impl FnOnce(&Path, u64) -> std::io::Result<()>,
    ) -> Result<AppendUndo, WriteError> {
        let original_len = self.len_bytes()?;
        // A preallocated tail needs no additional file length. Count gaps
        // once and use the furthest page even for unsorted writes.
        if let Some(last) = pages.iter().map(|(n, _)| *n).max() {
            let end = (u64::from(last) + 1) * self.size.bytes() as u64;
            if end > original_len {
                check(&self.path, end - original_len).map_err(|e| WriteError::io(&self.path, e))?;
            }
        }
        let mut undo = AppendUndo {
            original_len,
            overwritten: BTreeMap::new(),
        };
        let size = self.size.bytes() as u64;
        let write = (|| {
            // Keep overwrites on the per-page path so the first preimage
            // (including any short tail) is captured before it can change.
            const MAX_WRITE_BYTES: usize = 256 * 1024;
            let limit = MAX_WRITE_BYTES / self.size.bytes();
            let mut block = Vec::new();
            let mut pending = pages;
            while let Some((page_no, page)) = pending.first() {
                let offset = u64::from(*page_no) * size;
                if offset < undo.original_len {
                    // Only the first write to this page sees its original bytes.
                    if let Entry::Vacant(slot) = undo.overwritten.entry(*page_no) {
                        let len = (undo.original_len - offset).min(size) as usize;
                        slot.insert(self.read_page_prefix(*page_no, len)?);
                    }
                } else {
                    // Only coalesce consecutive, full new pages in caller order.
                    // Gaps, repeated pages and length errors end the run.
                    let count = pending.iter().take(limit).enumerate()
                        .take_while(|(i, (n, bytes))| {
                            page_no.checked_add(*i as u32) == Some(*n)
                                && bytes.len() == self.size.bytes()
                        })
                        .count();
                    if count > 1 {
                        block.clear();
                        block.reserve(count * self.size.bytes());
                        for (_, bytes) in &pending[..count] {
                            block.extend_from_slice(bytes);
                        }
                        self.write_page_prefix(*page_no, &block)?;
                        pending = &pending[count..];
                        continue;
                    }
                }
                self.write_page(*page_no, page)?;
                pending = &pending[1..];
            }
            self.sync()
        })();
        if let Err(append) = write {
            // No StagedSession will reach the caller to handle this rollback.
            return match self.restore_pages(undo) {
                Ok(()) => Err(append),
                Err(rollback) => Err(WriteError::AppendRollback {
                    append: Box::new(append),
                    rollback: Box::new(rollback),
                }),
            };
        }
        Ok(undo)
    }

    pub(super) fn restore_pages(&mut self, undo: AppendUndo) -> Result<(), WriteError> {
        // Result::and evaluates each step eagerly and retains this file's
        // first error, including when later writes, truncation or sync fail.
        let mut result = Ok(());
        for (page_no, bytes) in undo.overwritten {
            result = result.and(self.write_page_prefix(page_no, &bytes));
        }
        result.and(self.truncate(undo.original_len))
    }
}

/// Big-endian word helpers shared by the page builders.
pub(crate) fn be_word(page: &[u8], byte_offset: usize) -> u32 {
    u32::from_be_bytes(
        page[byte_offset..byte_offset + 4]
            .try_into()
            .expect("slice is exactly four bytes"),
    )
}

pub(crate) fn put_be_word(page: &mut [u8], byte_offset: usize, word: u32) {
    page[byte_offset..byte_offset + 4].copy_from_slice(&word.to_be_bytes());
}

#[cfg(windows)]
impl Drop for PageFile {
    fn drop(&mut self) {
        if self.locked {
            sentinel::unlock(&self.file);
        }
    }
}

/// `core.dll`'s write-mode sentinel lock, by hand — two `extern "system"`
/// declarations, no crate (Q5). `core.dll` (`FHSWIT`, `0x5B90720`) takes an exclusive
/// `LockFileEx` on one byte at `0x7FFFFFF2FFFFFFFF` when a database enters `QXMO`
/// write mode and drops it with `UnlockFileEx` on the way out (`0x7FFFFFF6FFFFFFFF`
/// is only `FHLOCK (BRIEF)` at `0x5B8F880`); locking `0x7FFFFFF2FFFFFFFF` is how
/// this crate and E3D exclude each other.
#[cfg(windows)]
mod sentinel {
    use std::fs::File;
    use std::os::windows::io::{AsRawHandle, RawHandle};

    /// The byte `core.dll` holds across `QXMO`/`QSRE` (`fh_switch_file_mode_impl`).
    /// Beyond any real file length — Windows locks a range past end-of-file fine,
    /// and the point is the marker, not the byte.
    pub const LOCK_OFFSET: u64 = 0x7FFF_FFF2_FFFF_FFFF;
    const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x0000_0001;
    const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: RawHandle,
    }

    extern "system" {
        fn LockFileEx(
            file: RawHandle,
            flags: u32,
            reserved: u32,
            bytes_low: u32,
            bytes_high: u32,
            overlapped: *mut Overlapped,
        ) -> i32;
        fn UnlockFileEx(
            file: RawHandle,
            reserved: u32,
            bytes_low: u32,
            bytes_high: u32,
            overlapped: *mut Overlapped,
        ) -> i32;
    }

    fn overlapped() -> Overlapped {
        Overlapped {
            internal: 0,
            internal_high: 0,
            offset: LOCK_OFFSET as u32,
            offset_high: (LOCK_OFFSET >> 32) as u32,
            h_event: std::ptr::null_mut(),
        }
    }

    /// Try to take the exclusive one-byte lock without waiting. `true` if it was
    /// taken, `false` if another handle already holds it.
    pub fn try_lock_exclusive(file: &File) -> bool {
        let mut ov = overlapped();
        // SAFETY: `file`'s handle outlives the call; `ov` is a valid, owned
        // OVERLAPPED for the duration; one byte is locked, none read or written.
        let ok = unsafe {
            LockFileEx(
                file.as_raw_handle(),
                LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                0,
                1,
                0,
                &mut ov,
            )
        };
        ok != 0
    }

    /// Release the one-byte lock. Errors are ignored: the handle is closing, and
    /// a lock on a handle is dropped when the handle is anyway.
    pub fn unlock(file: &File) {
        let mut ov = overlapped();
        // SAFETY: as `try_lock_exclusive`.
        unsafe {
            UnlockFileEx(file.as_raw_handle(), 0, 1, 0, &mut ov);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A minimal file whose page-0 `PGSIZE` word (+0x34) is 512, enough for
    /// [`PageFile::open`].
    fn one_page_file() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("lock_probe");
        let mut page = vec![0u8; 2048];
        page[0x34..0x38].copy_from_slice(&512u32.to_be_bytes());
        let mut file = File::create(&path).expect("create");
        file.write_all(&page).expect("write");
        file.sync_all().expect("sync");
        (dir, path)
    }

    #[test]
    fn the_write_lock_is_exclusive_and_released_on_drop() {
        let (_dir, path) = one_page_file();

        let mut first = PageFile::open(&path).expect("open first");
        first.lock_for_write().expect("first takes the lock");

        // A second handle cannot take it while the first holds it.
        let mut second = PageFile::open(&path).expect("open second");
        assert!(
            matches!(second.lock_for_write(), Err(WriteError::Locked { .. })),
            "the file admits one writer at a time"
        );

        // Dropping the first releases it; the second can then take it.
        drop(first);
        second.lock_for_write().expect("the lock is free once the first handle drops");
    }

    #[test]
    fn connection_io_failure_does_not_release_the_operation_lock() {
        let (_dir, path) = one_page_file();
        let guard = PageFile::connection_writer(&path).unwrap();
        let mut io = guard.connection_io().unwrap();
        io.fail_next_sync = true;
        assert!(io.sync().is_err());
        drop(io);
        let mut other = PageFile::open(&path).unwrap();
        assert!(matches!(other.lock_for_write(), Err(WriteError::Locked { .. })));
        drop(guard);
        other.lock_for_write().unwrap();
    }

    #[test]
    fn truncate_gives_appended_pages_back_without_releasing_the_lock() {
        let (_dir, path) = one_page_file();
        let mut first = PageFile::open(&path).expect("open first");
        first.lock_for_write().expect("first takes the lock");
        first.write_page(1, &[0u8; 2048]).expect("append page 1");

        first.truncate(2048).expect("truncate back to one page");
        assert_eq!(std::fs::metadata(&path).expect("metadata").len(), 2048);
        let mut second = PageFile::open(&path).expect("open second");
        assert!(
            matches!(second.lock_for_write(), Err(WriteError::Locked { .. })),
            "the truncating handle still holds the lock"
        );
    }

    #[test]
    fn contiguous_runs_preserve_gaps_repeated_pages_and_partial_tail_on_rollback() {
        let (_dir, path) = one_page_file();
        let mut original = std::fs::read(&path).unwrap();
        original.extend([0x7a; 17]);
        std::fs::write(&path, &original).unwrap();
        let mut file = PageFile::open(&path).unwrap();
        file.lock_for_write().unwrap();
        let mut pages: Vec<_> = (1..=300).map(|n| (n, vec![n as u8; 2048])).collect();
        pages.extend([(302, vec![4; 2048]), (303, vec![5; 2048]), (299, vec![8; 2048])]);
        let undo = file.stage_pages(&pages).unwrap();
        let mut expected = original.clone();
        expected.resize(304 * 2048, 0);
        for (n, page) in &pages {
            let start = *n as usize * 2048;
            expected[start..start + 2048].copy_from_slice(page);
        }
        assert!(std::fs::read(&path).unwrap() == expected);
        let mut reconstructed = Vec::new();
        undo.copy_original(&file, &mut reconstructed).unwrap();
        assert_eq!(reconstructed, original);
        file.restore_pages(undo).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);

        file.fail_next_sync = true;
        assert!(matches!(file.stage_pages(&pages), Err(WriteError::Io { .. })));
        assert_eq!(std::fs::read(&path).unwrap(), original);
        pages.push((300, vec![0; 17]));
        assert!(matches!(
            file.stage_pages(&pages),
            Err(WriteError::PageLength { page_no: 300, .. })
        ));
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn admission_checks_all_numbered_volumes_including_a_gap() {
        let (dir, path) = one_page_file();
        let db = dir.path().join("plant_0001");
        std::fs::rename(path, &db).unwrap();
        let original = std::fs::read(&db).unwrap();
        std::fs::write(dir.path().join("unrelated_0002"), b"other").unwrap();
        ensure_single_extent(&db).unwrap();
        let third = dir.path().join("plant_0003");
        std::fs::write(&third, b"orphan").unwrap();
        assert!(matches!(ensure_single_extent(&db), Err(WriteError::MultiExtent { ext: 3, .. })));
        assert!(matches!(ensure_single_extent(&third), Err(WriteError::MultiExtent { ext: 3, .. })));
        assert_eq!(std::fs::read(&db).unwrap(), original);
        assert_eq!(std::fs::read(third).unwrap(), b"orphan");
    }

    #[test]
    fn no_space_refuses_the_entire_batch_before_the_first_overwrite() {
        let (_dir, path) = one_page_file();
        let mut file = PageFile::open(&path).unwrap();
        file.lock_for_write().unwrap();
        let original = std::fs::read(&path).unwrap();
        let pages = [(0, vec![8; 2048]), (3, vec![9; 2048]), (1, vec![6; 2048])];
        let error = file.stage_pages_with_space(&pages, |_, needed| {
            assert_eq!(needed, 3 * 2048);
            Err(std::io::ErrorKind::StorageFull.into())
        }).unwrap_err();
        assert!(matches!(error, WriteError::Io { source, .. }
            if source.kind() == std::io::ErrorKind::StorageFull));
        assert_eq!(std::fs::read(path).unwrap(), original);
    }

    #[test]
    fn short_write_restores_partial_tail_and_discards_incomplete_new_pages() {
        for failed_page in [1, 2] {
            let (_dir, path) = one_page_file();
            let mut original = std::fs::read(&path).unwrap();
            original.extend_from_slice(&[17; 173]);
            std::fs::write(&path, &original).unwrap();
            let mut file = PageFile::open(&path).unwrap();
            file.lock_for_write().unwrap();
            file.short_write_at = Some(failed_page);
            let pages = [(1, vec![11; 2048]), (2, vec![12; 2048]), (3, vec![13; 2048])];
            let err = file.append_pages(&pages).unwrap_err();
            assert!(matches!(err, WriteError::IoPage { page_no, source, .. }
                if page_no == failed_page && source.kind() == std::io::ErrorKind::WriteZero));
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }

    #[test]
    fn failed_append_restores_overwritten_pages_and_partial_tail() {
        let (_dir, path) = one_page_file();
        let mut original = std::fs::read(&path).unwrap();
        original.extend(vec![0xab; 2048 + 17]);
        std::fs::write(&path, &original).unwrap();
        let mut file = PageFile::open(&path).unwrap();
        file.lock_for_write().unwrap();

        // Not all writes are ordered. A repeated page must restore its first image.
        let result = file.append_pages(&[
            (2, vec![2; 2048]),
            (1, vec![1; 2048]),
            (2, vec![3; 2048]),
            (3, vec![4; 2048]),
            (4, vec![0; 16]),
        ]);
        assert!(matches!(result, Err(WriteError::PageLength { page_no: 4, .. })));
        let after = std::fs::read(&path).unwrap();
        assert_eq!(after.len(), original.len());
        assert!(after == original, "the pre-existing tail changed");
    }

    #[test]
    fn append_sync_failure_restores_original_bytes_and_reports_failed_cleanup() {
        let (_dir, path) = one_page_file();
        let mut file = PageFile::open(&path).unwrap();
        file.lock_for_write().unwrap();
        let before = std::fs::read(&path).unwrap();
        file.fail_next_sync = true;
        let error = file.append_pages(&[(0, vec![1; 2048]), (1, vec![2; 2048])]).unwrap_err();
        assert!(matches!(error, WriteError::Io { .. }));
        assert_eq!(std::fs::read(&path).unwrap(), before);

        file.fail_next_sync = true;
        let error = file.append_pages(&[(1, vec![1; 2048]), (2, vec![2; 16])]).unwrap_err();
        let WriteError::AppendRollback { append, rollback } = error else { panic!("{error}") };
        assert!(matches!(*append, WriteError::PageLength { page_no: 2, .. }));
        assert!(matches!(*rollback, WriteError::Io { .. }));
    }

    #[test]
    fn a_failed_append_gives_back_the_pages_it_wrote() {
        let (_dir, path) = one_page_file();
        let mut file = PageFile::open(&path).expect("open");
        file.lock_for_write().expect("lock");
        let page = vec![0u8; 2048];

        // 第二页长度不对：第一页已经写到盘上，第二页才失败。
        let failed = file.append_pages(&[(1, page.clone()), (2, vec![0u8; 16])]);
        assert!(matches!(failed, Err(WriteError::PageLength { page_no: 2, .. })), "{failed:?}");
        assert_eq!(std::fs::metadata(&path).expect("metadata").len(), 2048, "page 1 was given back");

        assert_eq!(file.append_pages(&[(1, page)]).expect("append"), 2048, "the length before the append");
        assert_eq!(std::fs::metadata(&path).expect("metadata").len(), 4096);
    }
}
