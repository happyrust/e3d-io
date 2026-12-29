use super::{refused, Result};
use crate::write::StagedSession;
use crate::ReadOnlyEngine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

pub(super) fn require(ok: bool, why: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(refused(why))
    }
}
pub(in crate::write) fn hex(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
pub(crate) fn hash(path: &Path) -> Result<String> {
    hash_stream(&mut File::open(path)?, None).map(|(digest, _)| digest)
}

pub(in crate::write) fn hash_stream(
    input: &mut File,
    mut copy: Option<&mut File>,
) -> Result<(String, u64)> {
    let mut sha = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    let mut count = 0;
    loop {
        let n = match input.read(&mut buffer) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            n => n?,
        };
        if n == 0 {
            break;
        }
        sha.update(&buffer[..n]);
        if let Some(dest) = copy.as_deref_mut() {
            dest.write_all(&buffer[..n])?;
            #[cfg(all(test, windows))]
            if count == 0 {
                synced_for_test("copying", None);
            }
        }
        count += n as u64;
    }
    Ok((format!("{:x}", sha.finalize()), count))
}

pub(crate) fn operation_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "equipment-{n:x}-{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    )
}
pub(in crate::write) fn checked(path: &Path) -> Result<PathBuf> {
    let path = std::path::absolute(path)?;
    require(path.to_str().is_some(), "path must be UTF-8")?;
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return Err(refused("local drive required"));
        };
        require(
            matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)),
            "network paths refused",
        )?;
        for part in path.components() {
            if let Component::Normal(n) = part {
                require(
                    !n.to_string_lossy().contains(':'),
                    "alternate streams refused",
                )?;
            }
        }
    }
    for p in path.ancestors() {
        let m = fs::symlink_metadata(p)?;
        require(!m.is_symlink(), "symbolic links are not supported")?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            require(m.file_attributes() & 0x400 == 0, "reparse point in path")?;
        }
    }
    Ok(path.canonicalize()?)
}
pub(super) fn path_of(val: &Value) -> Result<PathBuf> {
    Ok(PathBuf::from(
        val.as_str().ok_or_else(|| refused("invalid path"))?,
    ))
}
pub(in crate::write) fn state_dir(dir: &Path) -> Result<PathBuf> {
    if !dir.try_exists()? {
        let dest = destination(dir)?;
        fs::create_dir(dest)?;
    }
    let result = checked(dir)?;
    require(result.is_dir(), "state root is not a directory")?;
    Ok(result)
}
pub(crate) fn destination(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let dir = checked(
        absolute
            .parent()
            .ok_or_else(|| refused("no parent directory"))?,
    )?;
    let name = absolute
        .file_name()
        .ok_or_else(|| refused("no file name"))?;
    require(
        !name.to_string_lossy().contains(':'),
        "alternate stream refused",
    )?;
    let out = dir.join(name);
    require(!out.try_exists()?, "destination already exists")?;
    Ok(out)
}
pub(in crate::write) fn pending(db: &Path) -> Result<PathBuf> {
    Ok(db.with_file_name(format!(
        ".{}.e3dio-pending",
        db.file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| refused("missing database name"))?
    )))
}
pub(in crate::write) fn reader(path: &Path) -> Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(1);
    }
    let f = opts.open(path)?;
    #[cfg(not(windows))]
    f.try_lock_shared().map_err(refused)?;
    Ok(f)
}
#[cfg(windows)]
pub(in crate::write) fn file_id(file: &File) -> Result<String> {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(f: std::os::windows::io::RawHandle, info: *mut u32) -> i32;
    }
    // BY_HANDLE_FILE_INFORMATION consists of thirteen DWORDs including three FILETIMEs.
    let mut words = [0u32; 13];
    // SAFETY: the live file owns the handle, and the array spans the complete output structure.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), words.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    require(words[10] == 1, "hard-linked database refused")?;
    Ok(format!(
        "{:08x}-{:08x}{:08x}",
        words[7], words[11], words[12]
    ))
}
#[cfg(unix)]
pub(in crate::write) fn file_id(file: &File) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata()?;
    require(m.nlink() == 1, "hard-linked database refused")?;
    Ok(format!("{}-{}", m.dev(), m.ino()))
}
#[cfg(not(any(unix, windows)))]
pub(in crate::write) fn file_id(_: &File) -> Result<String> {
    Err(refused("unsupported local file identity"))
}

pub(in crate::write) fn space(dir: &Path, needed: u64) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn GetDiskFreeSpaceExW(
                dir: *const u16,
                avail: *mut u64,
                total: *mut u64,
                free: *mut u64,
            ) -> i32;
        }
        let parent = if dir.is_dir() {
            dir
        } else {
            dir.parent().ok_or_else(|| refused("invalid parent"))?
        };
        let name: Vec<_> = parent.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut avail = 0;
        // SAFETY: name is terminated and the single requested output is valid.
        if unsafe {
            GetDiskFreeSpaceExW(
                name.as_ptr(),
                &mut avail,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        require(
            avail >= needed,
            "not enough space for verified backup and staged pages",
        )?;
    }
    #[cfg(not(windows))]
    let _ = (dir, needed);
    Ok(())
}
pub(in crate::write) fn fingerprint(path: &Path, handle: &File) -> Result<Value> {
    fingerprint_into(path, handle, None)
}

fn fingerprint_into(path: &Path, handle: &File, copy: Option<&mut File>) -> Result<Value> {
    use std::io::Seek;
    crate::write::pages::ensure_single_extent(path).map_err(refused)?;
    let db = ReadOnlyEngine::open(path).map_err(refused)?;
    require(
        db.extent_paths().len() == 1,
        "database has more than one extent",
    )?;
    let d = db.descriptor();
    let s = db.session();
    require(
        d.db_type_name().as_deref() == Some("DESI")
            && d.ext_no == 1
            && s.end.ext == 1
            && s.page.ext == 1,
        "a single primary DESI extent is required",
    )?;
    let mut file = File::open(path)?;
    let id = file_id(handle)?;
    require(file_id(&file)? == id, "database identity changed")?;
    let size = d.page_size as usize;
    let len = file.metadata()?.len();
    require(
        (1024..=1048576).contains(&size) && len >= (s.end.page as u64 + 1) * size as u64,
        "invalid file or page length",
    )?;
    let mut page = vec![0u8; size];
    file.read_exact(&mut page)?;
    let p0 = hex(&page);
    file.read_exact(&mut page)?;
    let p1 = hex(&page);
    file.rewind()?;
    let (sha, count) = hash_stream(&mut file, copy)?;
    super::metrics::scanned(count);
    require(count == len, "short copy or growing source")?;
    require(file_id(&File::open(path)?)? == id, "file identity changed")?;
    Ok(
        json!({"path":path,"file_id":id,"dbno":d.db_mark,"extent":d.ext_no,"page_size":size,"bytes":len,
        "session":s.sesno,"page":s.page.page,"end":s.end.page,"page0":p0,"page1":p1,"sha256":sha}),
    )
}
pub(in crate::write) fn matches_copy(expected: &Value, result: &Value) -> Result<()> {
    require(
        [
            "sha256",
            "page0",
            "page1",
            "session",
            "page",
            "end",
            "dbno",
            "extent",
            "bytes",
            "page_size",
        ]
        .iter()
        .all(|&k| result[k] == expected[k]),
        "copy verification failed",
    )
}

/// Publish a verified copy without allowing a collision to replace the destination.
/// The source is rechecked under its original guard before the name becomes visible.
pub(in crate::write) fn publish_copy(
    src: &Path,
    guard: &File,
    out: &Path,
    expected: &Value,
    readonly: bool,
) -> Result<Value> {
    verified_copy(src, guard, out, readonly, |actual| {
        require(actual == expected, "source changed before copy")
    })
    .map(|(_, copy)| copy)
}

/// Copy the exact stream being fingerprinted, then independently read both
/// files. Run the caller's pre-publication check while the temporary file is
/// still private. No destination is exposed on a stale plan or failed check.
pub(super) fn verified_copy(
    src: &Path,
    guard: &File,
    out: &Path,
    readonly: bool,
    check: impl FnOnce(&Value) -> Result<()>,
) -> Result<(Value, Value)> {
    let temp = out.with_file_name(format!(".{}.copy", operation_id()));
    space(out, guard.metadata()?.len())?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // GENERIC_READ | GENERIC_WRITE | DELETE, FILE_SHARE_READ. Only this
        // handle may rename or discard the private file while it is checked.
        options.access_mode(0xc0010000).share_mode(1);
    }
    let mut file = options.open(&temp)?;
    #[cfg(windows)]
    let mut original_permissions = None;
    let result = (|| -> Result<(Value, Value)> {
        let copying = super::metrics::time("copy");
        let source = fingerprint_into(src, guard, Some(&mut file))?;
        drop(copying);
        {
            let _timer = super::metrics::time("sync");
            file.sync_all()?;
        }
        // The destination is still held open without write/delete sharing.
        // The two independent reads can overlap, even on a small edit.
        let (mut result, current) = std::thread::scope(|scope| -> Result<_> {
            let worker = std::thread::Builder::new().spawn_scoped(scope, || {
                let start = std::time::Instant::now();
                let value = fingerprint(&temp, &file);
                (value, start.elapsed())
            })?;
            let timer = super::metrics::time("source_recheck");
            let current = fingerprint(src, guard);
            drop(timer);
            let (result, elapsed) = worker
                .join()
                .map_err(|_| refused("copy read-back worker failed"))?;
            let result = result?;
            super::metrics::record("copy_readback", elapsed);
            super::metrics::scanned(file.metadata()?.len());
            Ok((result, current?))
        })?;
        matches_copy(&source, &result)?;
        require(current == source, "source changed during copy")?;
        check(&source)?;
        if readonly {
            let mut perms = file.metadata()?.permissions();
            #[cfg(windows)]
            {
                original_permissions = Some(perms.clone());
            }
            perms.set_readonly(true);
            file.set_permissions(perms)?;
            file.sync_all()?;
        }
        #[cfg(windows)]
        copy_handle::publish(&file, out)?;
        #[cfg(not(windows))]
        {
            require(owned_copy(&file, &temp), "temporary file changed")?;
            fs::hard_link(&temp, out)?;
            fs::remove_file(&temp)?;
        }
        result["path"] = json!(out);
        Ok((source, result))
    })();
    if result.is_err() {
        #[cfg(windows)]
        {
            if let Some(perms) = original_permissions {
                file.set_permissions(perms)?;
            }
            copy_handle::discard(&file)?;
        }
        #[cfg(not(windows))]
        if owned_copy(&file, &temp) {
            fs::remove_file(&temp)?;
        }
    }
    let result = result?;
    sync_dir(out)?;
    Ok(result)
}

#[cfg(not(windows))]
fn owned_copy(handle: &File, temp: &Path) -> bool {
    !temp.is_symlink()
        && file_id(handle).is_ok_and(|id| {
            File::open(temp)
                .ok()
                .and_then(|f| file_id(&f).ok())
                .as_ref()
                == Some(&id)
        })
}

#[cfg(windows)]
pub(in crate::write) fn discard_owned(file: &File) -> io::Result<()> {
    copy_handle::discard(file)
}

#[cfg(windows)]
mod copy_handle {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io;
    use std::mem::{offset_of, size_of};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, RawHandle};
    use std::path::Path;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetFileInformationByHandle(
            file: RawHandle,
            class: i32,
            data: *const c_void,
            size: u32,
        ) -> i32;
    }

    pub(super) fn discard(file: &File) -> io::Result<()> {
        let delete = 1u8;
        // SAFETY: FileDispositionInfo is a single BOOLEAN. This handle is
        // still open and refers only to the file we created, never a path.
        if unsafe {
            SetFileInformationByHandle(file.as_raw_handle(), 4, (&delete as *const u8).cast(), 1)
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    #[repr(C)]
    struct RenameInfo {
        flags: u32,
        root: RawHandle,
        length: u32,
        name: [u16; 1],
    }

    pub(super) fn publish(file: &File, out: &Path) -> io::Result<()> {
        let name: Vec<u16> = out.as_os_str().encode_wide().collect();
        let bytes = std::mem::size_of_val(name.as_slice());
        let size = u32::try_from(size_of::<RenameInfo>() + bytes)
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        let mut buffer = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        let ptr = buffer.as_mut_ptr().cast::<RenameInfo>();
        // SAFETY: the allocation is pointer-aligned and covers the variable
        // FILE_RENAME_INFO including its UTF-16 tail. Zero flags prohibit
        // replacement and a null root selects the absolute destination.
        let ok = unsafe {
            (*ptr).length = bytes as u32;
            let tail = ptr
                .cast::<u8>()
                .add(offset_of!(RenameInfo, name))
                .cast::<u16>();
            std::ptr::copy_nonoverlapping(name.as_ptr(), tail, name.len());
            SetFileInformationByHandle(file.as_raw_handle(), 3, ptr.cast(), size)
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

fn sync_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(path.parent().ok_or_else(|| refused("no parent"))?)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
pub(in crate::write) fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(data)?;
    file.sync_all()?;
    sync_dir(path)
}
/// A clean or rolled-back file can lack a marker. Any surviving marker must
/// belong to this operation, including on an already published participant.
pub(in crate::write) fn pending_marker(
    path: &Path,
    journal: &Path,
    op: &str,
) -> Result<Option<File>> {
    use std::io::Read;
    let marker = pending(path)?;
    match fs::symlink_metadata(&marker) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
        Ok(meta) => require(meta.is_file(), "invalid pending marker")?,
    }
    require(checked(&marker)? == marker, "unexpected marker path")?;
    let mut guard = reader(&marker)?;
    file_id(&guard)?;
    let body = serde_json::to_vec(&json!({"operation_id":op,"journal":journal}))?;
    let mut bytes = vec![0; body.len()];
    guard.read_exact(&mut bytes)?;
    require(
        guard.metadata()?.len() == body.len() as u64 && bytes == body,
        "pending marker belongs to another operation",
    )?;
    Ok(Some(guard))
}

/// Keep the exact marker we created alive until verified publication.
/// On error or process exit it stays on disk for read-only recovery.
pub(in crate::write) struct PendingMarker {
    path: PathBuf,
    handle: File,
    body: Vec<u8>,
}

impl PendingMarker {
    pub(in crate::write) fn create(db: &Path, body: &[u8]) -> Result<Self> {
        let path = pending(db)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // GENERIC_READ | GENERIC_WRITE | DELETE. No writer, rename or
            // replacement can intervene between readback and handle removal.
            options.access_mode(0xc0010000).share_mode(1);
        }
        let mut handle = options.open(&path)?;
        handle.write_all(body)?;
        handle.sync_all()?;
        sync_dir(&path)?;
        let marker = Self {
            path,
            handle,
            body: body.to_vec(),
        };
        marker.confirm(db)?;
        Ok(marker)
    }

    pub(in crate::write) fn confirm(&self, db: &Path) -> Result<()> {
        require(
            self.path == pending(db)?,
            "pending marker belongs to another database",
        )?;
        self.check_file()
    }

    fn check_file(&self) -> Result<()> {
        require(
            fs::symlink_metadata(&self.path)?.is_file(),
            "invalid pending marker",
        )?;
        let mut reader = File::open(&self.path)?;
        require(
            file_id(&reader)? == file_id(&self.handle)?,
            "pending marker was replaced",
        )?;
        let mut bytes = vec![0; self.body.len()];
        reader.read_exact(&mut bytes)?;
        require(
            reader.metadata()?.len() == bytes.len() as u64 && bytes == self.body,
            "pending marker contents changed",
        )
    }

    pub(in crate::write) fn finish(self) -> Result<()> {
        self.check_file()?;
        #[cfg(windows)]
        discard_owned(&self.handle)?;
        #[cfg(not(windows))]
        fs::remove_file(&self.path)?;
        drop(self.handle);
        sync_dir(&self.path)
    }
}

pub(crate) fn projected(stage: &StagedSession) -> Result<Value> {
    let mut f = File::open(stage.file.path())?;
    let mut page = vec![0; stage.page0.len()];
    f.read_exact(&mut page)?;
    f.read_exact(&mut page)?;
    let page1 = stage.page1.as_deref().unwrap_or(&page);
    let mut h = Sha256::new();
    h.update(&stage.page0);
    h.update(page1);
    let rest = io::copy(&mut f, &mut h)?;
    super::metrics::scanned(rest + 2 * page.len() as u64);
    Ok(
        json!({"sha256":format!("{:x}",h.finalize()),"session":stage.written.sesno,"page":stage.written.page.page,
        "end":stage.written.end.page,"page0":hex(&stage.page0),"page1":hex(page1),
        "bytes":f.metadata()?.len(),"appended_sha256":stage.appended_sha256}),
    )
}
pub(in crate::write) fn matches_published(
    source: &Value,
    expected: &Value,
    actual: &Value,
) -> Result<()> {
    require(
        ["path", "file_id", "dbno", "extent", "page_size"]
            .iter()
            .all(|&k| actual[k] == source[k])
            && [
                "session", "page", "end", "page0", "page1", "bytes", "sha256",
            ]
            .iter()
            .all(|&k| actual[k] == expected[k])
            && expected["session"].as_u64()
                == source["session"].as_u64().and_then(|s| s.checked_add(1)),
        "published database differs from staged version",
    )
}

#[cfg(all(test, windows))]
type SyncObserver = Box<dyn Fn(&str, Option<u32>)>;

#[cfg(all(test, windows))]
std::thread_local! {
    static SYNC_OBSERVER: std::cell::RefCell<Option<SyncObserver>> = const { std::cell::RefCell::new(None) };
}

#[cfg(all(test, windows))]
pub(in crate::write) fn on_sync_for_test(observer: impl Fn(&str, Option<u32>) + 'static) {
    SYNC_OBSERVER.with(|hook| hook.replace(Some(Box::new(observer))));
}

#[cfg(all(test, windows))]
pub(in crate::write) fn synced_for_test(phase: &str, dbno: Option<u32>) {
    SYNC_OBSERVER.with(|hook| {
        if let Some(f) = hook.borrow().as_ref() {
            f(phase, dbno);
        }
    });
}

pub(crate) struct Journal {
    file: File,
    previous: String,
    seq: u64,
}
impl Journal {
    pub(crate) fn create(path: &Path) -> Result<Self> {
        let file = OpenOptions::new().write(true).create_new(true).open(path)?;
        sync_dir(path)?;
        Ok(Self {
            file,
            previous: String::new(),
            seq: 0,
        })
    }
    pub(crate) fn record(&mut self, phase: &str, data: Value) -> Result<()> {
        let item = json!({"sequence":self.seq,"previous":self.previous,"phase":phase,"data":data});
        let payload = serde_json::to_vec(&item)?;
        let digest = hex(&payload);
        let mut line = serde_json::to_vec(&json!({"item":item,"digest":digest}))?;
        line.push(b'\n');
        #[cfg(all(test, windows))]
        if phase == "publishing" {
            let (head, tail) = line.split_at(line.len() / 2);
            self.file.write_all(head)?;
            self.file.sync_all()?;
            synced_for_test(
                "journal_tail",
                item["data"]["dbno"]
                    .as_u64()
                    .and_then(|n| n.try_into().ok()),
            );
            self.file.write_all(tail)?;
        } else {
            self.file.write_all(&line)?;
        }
        #[cfg(not(all(test, windows)))]
        self.file.write_all(&line)?;
        self.file.sync_all()?;
        #[cfg(all(test, windows))]
        synced_for_test(
            phase,
            item["data"]["dbno"]
                .as_u64()
                .and_then(|n| n.try_into().ok()),
        );
        self.previous = digest;
        self.seq += 1;
        Ok(())
    }
}
pub(crate) fn read_log(path: &Path) -> Result<Vec<Value>> {
    let mut prev = String::new();
    let mut input = File::open(path)?;
    use std::io::{Seek, SeekFrom};
    input.seek(SeekFrom::End(-1))?;
    let mut last = [0];
    input.read_exact(&mut last)?;
    require(last == *b"\n", "incomplete journal tail")?;
    input.rewind()?;
    let mut rows = Vec::new();
    for line in io::BufReader::new(input).split(b'\n') {
        let row = crate::write::parse_recovery_json(&line?)?;
        let item = &row["item"];
        let digest = hex(&serde_json::to_vec(item)?);
        require(
            item["previous"] == prev && item["sequence"] == rows.len() && row["digest"] == digest,
            "broken journal record",
        )?;
        rows.push(item.clone());
        prev = digest;
    }
    require(!rows.is_empty(), "empty journal")?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checksummed_journal_must_not_have_two_interpretations() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.jsonl");
        let mut writer = Journal::create(&path).unwrap();
        writer.record("prepared", json!({"operation_id":"ours",
            "databases":[{"dbno":7997,"session":532}]})).unwrap();
        drop(writer);
        let original = fs::read_to_string(&path).unwrap();
        let good = read_log(&path).unwrap();
        for (key, wrong) in [
            ("item", "{}"),
            ("digest", r#""unrelated""#),
            ("sequence", "7"),
            ("operation_id", r#""other""#),
            ("dbno", "8000"),
            ("session", "531"),
        ] {
            let field = format!("\"{key}\":");
            let ambiguous = original.replacen(&field, &format!("{field}{wrong},{field}"), 1);
            assert_ne!(ambiguous, original);
            fs::write(&path, &ambiguous).unwrap();
            assert!(read_log(&path).is_err(), "accepted duplicate {key}");
            assert_eq!(fs::read_to_string(&path).unwrap(), ambiguous);
        }
        fs::write(&path, original.replace('{', "{ ")).unwrap();
        assert_eq!(read_log(&path).unwrap(), good);
    }

    #[test]
    fn pending_marker_is_bound_to_its_database_and_kept_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("design");
        let path = pending(&db).unwrap();
        let m = PendingMarker::create(&db, b"owned").unwrap();
        assert!(m.confirm(&dir.path().join("other")).is_err());
        assert!(PendingMarker::create(&db, b"other").is_err());
        #[cfg(windows)]
        {
            assert!(fs::write(&path, b"other").is_err());
            assert!(fs::rename(&path, dir.path().join("other")).is_err());
            assert!(fs::remove_file(&path).is_err());
        }
        drop(m);
        assert_eq!(fs::read(&path).unwrap(), b"owned");
        let other = dir.path().join("verified");
        PendingMarker::create(&other, b"done")
            .unwrap()
            .finish()
            .unwrap();
        assert!(!pending(&other).unwrap().exists());
        assert_eq!(fs::read(path).unwrap(), b"owned");
    }

    #[test]
    fn a_modified_pending_marker_cannot_authorize_publication_or_cleanup() {
        use std::io::{Seek, SeekFrom};
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("design");
        let mut marker = PendingMarker::create(&db, b"owned").unwrap();
        marker.handle.seek(SeekFrom::Start(0)).unwrap();
        marker.handle.write_all(b"other").unwrap();
        marker.handle.sync_all().unwrap();
        assert!(marker.confirm(&db).is_err());
        assert!(marker.finish().is_err());
        assert_eq!(fs::read(pending(&db).unwrap()).unwrap(), b"other");
    }

    #[test]
    fn failed_copies_leave_no_partial_files_or_replaced_destinations() {
        let root = tempfile::tempdir().unwrap();
        let src = checked(Path::new("tests/fixtures/create/aps0101_0001")).unwrap();
        let guard = reader(&src).unwrap();
        let original = fingerprint(&src, &guard).unwrap();
        let out = destination(&root.path().join("existing.db")).unwrap();
        for key in ["bytes", "page1", "file_id"] {
            let mut bad = original.clone();
            bad[key] = if key == "bytes" {
                json!(1)
            } else {
                json!("changed")
            };
            assert!(
                publish_copy(&src, &guard, &out, &bad, true).is_err(),
                "{key}"
            );
            assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0, "{key}");
        }
        fs::write(&out, b"other publisher").unwrap();
        for readonly in [true, false] {
            assert!(publish_copy(&src, &guard, &out, &original, readonly).is_err());
            assert_eq!(fs::read(&out).unwrap(), b"other publisher");
            assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
        }
        assert_eq!(fingerprint(&src, &guard).unwrap(), original);
    }
}
