//! Publication for new offline snapshots and SYS copies. A successful link is irreversible.
use super::{ensure, Result};
use crate::write::{equipment::storage, pages};
use serde_json::Value;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

fn pending(path: &Path) -> Result<()> {
    match storage::pending(path)?.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => Err("pending recovery or inaccessible pending marker".into()),
    }
}

// storage::file_id deliberately rejects multiple links for writers. A read-only
// source and a published file whose staging link still exists can have aliases.
#[cfg(windows)]
fn identity(file: &File) -> Result<[u64; 3]> {
    use std::os::windows::io::{AsRawHandle, RawHandle};
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandleEx(h: RawHandle, class: i32, info: *mut u64, size: u32)
            -> i32;
    }
    let mut id = [0; 3];
    // SAFETY: FileIdInfo (18) writes a 64-bit volume serial and a 128-bit file ID.
    if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), 18, id.as_mut_ptr(), 24) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(id)
}

#[cfg(unix)]
fn identity(file: &File) -> Result<[u64; 3]> {
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata()?;
    Ok([m.dev(), m.ino(), 0])
}

#[cfg(not(any(unix, windows)))]
fn identity(_: &File) -> Result<[u64; 3]> {
    Err("unsupported local file identity".into())
}

#[derive(PartialEq, Eq)]
pub(in crate::write) struct Stamp {
    id: [u64; 3],
    pub(super) len: u64,
    hash: String,
}

fn regular(path: &Path) -> Result<()> {
    pending(path)?;
    pages::ensure_single_extent(path)?;
    ensure(storage::checked(path)?.is_file(), "expected a regular file")
}

impl Stamp {
    fn read(path: &Path, owner: &File) -> Result<Self> {
        regular(path)?;
        let id = identity(owner)?;
        let mut file = File::open(path)?;
        ensure(identity(&file)? == id, "database identity changed")?;
        let len = file.metadata()?.len();
        let (hash, count) = storage::hash_stream(&mut file, None)?;
        ensure(
            count == len && file.metadata()?.len() == len,
            "database length changed",
        )?;
        regular(path)?;
        ensure(
            identity(&File::open(path)?)? == id,
            "database replaced while hashing",
        )?;
        Ok(Self { id, len, hash })
    }

    pub(in crate::write) fn check_handle(&self, file: &File) -> Result<()> {
        ensure(
            identity(file)? == self.id,
            "database replaced while opening",
        )
    }

    fn confirm(&self, path: &Path, owner: &File) -> Result<()> {
        ensure(
            *self == Self::read(path, owner)?,
            "database identity, length or content changed",
        )
    }
}

pub(in crate::write) struct Input<'a> {
    pub path: &'a Path,
    file: File,
    pub(super) stamp: Stamp,
}

impl<'a> Input<'a> {
    pub(super) fn open(path: &'a Path) -> Result<Self> {
        regular(path)?;
        let file = storage::reader(path)?;
        let stamp = Stamp::read(path, &file)?;
        Ok(Self { path, file, stamp })
    }

    pub(super) fn distinct(&self, other: &Self) -> Result<()> {
        ensure(self.stamp.id != other.stamp.id, "source equals output")
    }

    pub(super) fn confirm(&self) -> Result<()> {
        self.stamp.confirm(self.path, &self.file)
    }

    pub(in crate::write) fn copy_to(&self, stage: &mut Stage<'_>) -> Result<()> {
        let count = io::copy(&mut &self.file, stage.file)?;
        stage.file.sync_all()?;
        let copy = Stamp::read(stage.path, stage.file)?;
        ensure(
            count == self.stamp.len && copy.len == count && copy.hash == self.stamp.hash,
            "SYS copy differs from source",
        )
    }
}

pub(in crate::write) struct Stage<'a> {
    pub path: &'a Path,
    pub file: &'a mut File,
}

pub(in crate::write) struct Ready {
    stamp: Stamp,
    report: Value,
}

impl Stage<'_> {
    pub(in crate::write) fn validate(
        &self,
        check: impl FnOnce(&Stamp) -> Result<Value>,
    ) -> Result<Ready> {
        self.file.sync_all()?;
        let stamp = Stamp::read(self.path, self.file)?;
        let report = check(&stamp)?;
        Ok(Ready { stamp, report })
    }
}

#[derive(Debug, thiserror::Error)]
enum PublishError {
    #[error("{cause}; not published; temporary cleanup failed for {temp}: {cleanup}")]
    NotPublished {
        #[source]
        cause: Box<dyn std::error::Error>,
        temp: PathBuf,
        cleanup: Box<dyn std::error::Error>,
    },
    #[error("destination published and verified at {out}; temporary cleanup failed for {temp}: {cleanup}; do not replay")]
    Published {
        out: PathBuf,
        temp: PathBuf,
        #[source]
        cleanup: Box<dyn std::error::Error>,
    },
    #[error("publication unconfirmed after linking {out}: {cause}{cleanup}; do not replay")]
    Unconfirmed {
        out: PathBuf,
        #[source]
        cause: Box<dyn std::error::Error>,
        cleanup: String,
    },
}

// Both files stay pinned while we hash them concurrently.
fn confirm_pair(source: &Input<'_>, output: &Stamp, path: &Path, file: &File) -> Result<()> {
    if source.stamp.len < 1024 * 1024 {
        source.confirm()?;
        return output.confirm(path, file);
    }
    std::thread::scope(|scope| {
        let input = std::thread::Builder::new()
            .spawn_scoped(scope, || source.confirm().map_err(|e| e.to_string()))?;
        let check = output.confirm(path, file);
        input.join().map_err(|_| "input check failed")??;
        check
    })
}

fn discard(file: File, path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        let _ = path;
        storage::discard_owned(&file)?;
    }
    #[cfg(not(windows))]
    {
        ensure(
            path.symlink_metadata()?.is_file() && identity(&file)? == identity(&File::open(path)?)?,
            "temporary path replaced; refusing to unlink",
        )?;
        fs::remove_file(path)?;
    }
    Ok(())
}

fn finish(
    source: &Input<'_>,
    out: &Path,
    temp: &Path,
    linked: Result<Ready>,
    cleanup: Result<()>,
) -> Result<Value> {
    let ready = match linked {
        Ok(ready) => ready,
        Err(cause) => {
            return Err(match cleanup {
                Ok(()) => cause,
                Err(cleanup) => PublishError::NotPublished {
                    cause,
                    temp: temp.into(),
                    cleanup,
                }
                .into(),
            })
        }
    };
    let confirm = || -> Result<()> {
        #[cfg(unix)]
        File::open(out.parent().ok_or("missing output directory")?)?.sync_all()?;
        regular(out)?;
        let file = storage::reader(out)?;
        if cleanup.is_ok() {
            storage::file_id(&file)?;
        }
        confirm_pair(source, &ready.stamp, out, &file)
    };
    if let Err(cause) = confirm() {
        let cleanup = match cleanup {
            Ok(()) => String::new(),
            Err(e) => format!("; temporary cleanup failed for {}: {e}", temp.display()),
        };
        return Err(PublishError::Unconfirmed {
            out: out.into(),
            cause,
            cleanup,
        }
        .into());
    }
    if let Err(cleanup) = cleanup {
        return Err(PublishError::Published {
            out: out.into(),
            temp: temp.into(),
            cleanup,
        }
        .into());
    }
    Ok(ready.report)
}

pub(in crate::write) fn publish(
    source: &Path,
    out: &Path,
    build: impl FnOnce(&Input<'_>, &mut Stage<'_>) -> Result<Ready>,
) -> Result<Value> {
    let out = storage::destination(out)?;
    pending(&out)?;
    pages::ensure_single_extent(&out)?;
    let source = Input::open(source)?;
    let temp = out.with_file_name(format!(".{}.building", storage::operation_id()));
    let mut options = OpenOptions::new();
    options.create_new(true).read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Keep DELETE access on the original link. The SYS transaction needs write sharing.
        options.access_mode(0xc0010000).share_mode(3);
    }
    let mut file = options.open(&temp)?;
    let linked = (|| {
        pending(&temp)?;
        let ready = build(
            &source,
            &mut Stage {
                path: &temp,
                file: &mut file,
            },
        )?;
        confirm_pair(&source, &ready.stamp, &temp, &file)?;
        storage::file_id(&file)?;
        pending(source.path)?;
        pending(&out)?;
        pages::ensure_single_extent(&out)?;
        fs::hard_link(&temp, &out)?;
        Ok(ready)
    })();
    finish(&source, &out, &temp, linked, discard(file, &temp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_bytes_on_a_different_file_are_not_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        fs::write(&path, b"original").unwrap();
        let file = File::open(&path).unwrap();
        let before = Stamp::read(&path, &file).unwrap();
        fs::rename(&path, dir.path().join("old")).unwrap();
        fs::write(&path, b"original").unwrap();
        assert!(before.confirm(&path, &file).is_err());
        assert!(before.confirm(&path, &File::open(&path).unwrap()).is_err());
    }

    #[test]
    fn modified_stage_and_racing_destination_are_not_published() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let out = dir.path().join("out");
        fs::write(&src, b"source").unwrap();
        for changed in [b"change".as_slice(), b"longer!"] {
            let result = publish(&src, &out, |source, stage| {
                source.copy_to(stage)?;
                stage.validate(|_| {
                    fs::write(stage.path, changed)?;
                    Ok(Value::Null)
                })
            });
            assert!(result.is_err());
            assert!(!out.exists());
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
        assert!(publish(&src, &out, |source, stage| {
            source.copy_to(stage)?;
            stage.validate(|_| {
                fs::write(&out, b"competitor")?;
                Ok(Value::Null)
            })
        })
        .is_err());
        assert_eq!(fs::read(out).unwrap(), b"competitor");
        assert_eq!(fs::read(src).unwrap(), b"source");
    }

    #[test]
    fn replacement_after_link_is_unconfirmed_even_when_cleanup_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("source");
        let temp = dir.path().join("temp");
        let out = dir.path().join("dest");
        fs::write(&src, b"source").unwrap();
        let source = Input::open(&src).unwrap();
        fs::write(&temp, b"output").unwrap();
        let stamp = Stamp::read(&temp, &File::open(&temp).unwrap()).unwrap();
        fs::hard_link(&temp, &out).unwrap();
        fs::remove_file(&temp).unwrap();
        fs::rename(&out, dir.path().join("moved")).unwrap();
        fs::write(&out, b"output").unwrap();
        let ready = Ready {
            stamp,
            report: Value::Null,
        };
        let err = finish(&source, &out, &temp, Ok(ready), Ok(())).unwrap_err();
        assert!(matches!(
            err.downcast_ref(),
            Some(PublishError::Unconfirmed { .. })
        ));
        assert_eq!(fs::read(&out).unwrap(), b"output");
        assert_eq!(fs::read(&src).unwrap(), b"source");
    }

    #[cfg(unix)]
    #[test]
    fn source_or_staging_path_replacement_does_not_remove_the_substitute() {
        for replace_source in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            let out = dir.path().join("dst");
            fs::write(&src, b"original").unwrap();
            let mut replaced = PathBuf::new();
            let result = publish(&src, &out, |source, stage| {
                source.copy_to(stage)?;
                stage.validate(|_| {
                    replaced = if replace_source {
                        src.clone()
                    } else {
                        stage.path.into()
                    };
                    fs::rename(&replaced, dir.path().join("moved"))?;
                    fs::write(&replaced, b"original")?;
                    Ok(Value::Null)
                })
            });
            assert!(result.is_err());
            assert!(!out.exists());
            assert_eq!(fs::read(&replaced).unwrap(), b"original");
            assert_eq!(fs::read(dir.path().join("moved")).unwrap(), b"original");
        }
    }

    #[test]
    fn cleanup_error_preserves_cause_and_link_state() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let out = dir.path().join("out");
        let temp = dir.path().join("temp");
        fs::write(&src, b"source").unwrap();
        let source = Input::open(&src).unwrap();
        let failed = || Err("blocked".into());
        let err = finish(&source, &out, &temp, Err("bad inventory".into()), failed()).unwrap_err();
        assert_eq!(err.source().unwrap().to_string(), "bad inventory");
        assert!(err.to_string().contains("blocked"));
        assert!(!out.exists());
        fs::write(&temp, b"new").unwrap();
        fs::hard_link(&temp, &out).unwrap();
        let ready = || {
            Ok(Ready {
                stamp: Stamp::read(&temp, &File::open(&temp).unwrap()).unwrap(),
                report: Value::Null,
            })
        };
        let err = finish(&source, &out, &temp, ready(), failed()).unwrap_err();
        assert!(matches!(
            err.downcast_ref(),
            Some(PublishError::Published { .. })
        ));
        assert_eq!(fs::read(&out).unwrap(), b"new");
        fs::rename(&out, dir.path().join("saved")).unwrap();
        fs::write(&out, b"new").unwrap();
        let err = finish(&source, &out, &temp, ready(), failed()).unwrap_err();
        assert!(matches!(
            err.downcast_ref(),
            Some(PublishError::Unconfirmed { .. })
        ));
        assert!(err.to_string().contains("blocked"));
        assert_eq!(fs::read(&out).unwrap(), b"new");
        assert_eq!(fs::read(&temp).unwrap(), b"new");
    }

    #[test]
    fn failed_stage_read_leaves_no_new_file_or_temporary_link() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let output = dir.path().join("output");
        fs::write(&source, b"input").unwrap();
        let err = publish(&source, &output, |input, stage| {
            input.copy_to(stage)?;
            stage.validate(|_| Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()))
        })
        .unwrap_err();
        assert_eq!(
            err.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert_eq!(fs::read(&source).unwrap(), b"input");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn renamed_destination_directory_is_not_confirmed_after_link() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let temp = dir.path().join("temp");
        let parent = dir.path().join("dest");
        let moved = dir.path().join("moved");
        let out = parent.join("output");
        fs::write(&source, b"input").unwrap();
        fs::write(&temp, b"data").unwrap();
        fs::create_dir(&parent).unwrap();
        let input = Input::open(&source).unwrap();
        let stamp = Stamp::read(&temp, &File::open(&temp).unwrap()).unwrap();
        fs::hard_link(&temp, &out).unwrap();
        fs::remove_file(&temp).unwrap();
        fs::rename(&parent, &moved).unwrap();
        fs::create_dir(&parent).unwrap();
        fs::write(&out, b"data").unwrap();
        let err = finish(
            &input,
            &out,
            &temp,
            Ok(Ready {
                stamp,
                report: Value::Null,
            }),
            Ok(()),
        )
        .unwrap_err();
        assert!(matches!(
            err.downcast_ref(),
            Some(PublishError::Unconfirmed { .. })
        ));
        assert_eq!(fs::read(&out).unwrap(), b"data");
        assert_eq!(fs::read(moved.join("output")).unwrap(), b"data");
    }
}
