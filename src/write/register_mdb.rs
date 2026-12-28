//! Make one additional, independent MDB declaration on an offline copy of a project SYS.
use crate::mdb::{MdbDeclaration, SYS_MDB_WORLD};
use crate::record::template::TemplateProvider;
use crate::write::{RecordDraft, SessionRequest, SpatialPolicy, Transaction};
use crate::{ReadOnlyEngine, RefNo, SchemaPack};
use e3d_attlib::db1_hash;
use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn require(ok: bool, message: &str) -> Result<()> {
    if !ok {
        return Err(io::Error::new(io::ErrorKind::InvalidData, message.to_string()).into());
    }
    Ok(())
}

fn read_record(db: &mut ReadOnlyEngine, r: RefNo) -> Result<RecordDraft> {
    Ok(RecordDraft::from_record_bytes(
        &db.find_element(r)?.ok_or("missing SYS record")?.raw_bytes,
    )?)
}

fn declaration(pack: &SchemaPack, path: &Path, name: &str) -> Result<MdbDeclaration> {
    let decl = MdbDeclaration::read(pack, path, name)?.ok_or("unknown source MDB")?;
    require(
        decl.complete()
            && decl.named_matches == 1
            && decl.problems.is_empty()
            && decl.dbset_entries == 0,
        "expected one complete direct MDB",
    )?;
    Ok(decl)
}

fn registered(rec: &RecordDraft, field: &str) -> Result<Vec<RefNo>> {
    let (code, data) = rec
        .explicit_words(db1_hash(field))
        .ok_or("missing membership")?;
    require(
        code == 8 << 10 && !data.is_empty() && data.len() == 1 + 2 * data[0] as usize,
        "invalid membership array",
    )?;
    let refs: Vec<_> = data[1..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|x| RefNo::new(x[0], x[1]))
        .collect();
    let mut set = std::collections::HashSet::new();
    require(
        refs.iter().all(|r| r.is_valid() && set.insert(*r)),
        "null or repeated membership",
    )?;
    Ok(refs)
}

fn write_copy(
    source: &Path,
    path: &Path,
    pack: &SchemaPack,
    from: &str,
    to: &str,
) -> Result<Value> {
    let decl = declaration(pack, source, from)?;
    let mut db = ReadOnlyEngine::open(path)?;
    let session = db.session().sesno;
    require(
        db.descriptor().db_type_name().as_deref() == Some("SYST")
            && db.descriptor().db_mark == 8191
            && Some(session) == decl.sys_sesno,
        "not a pinned local SYST",
    )?;
    require(session < u32::MAX, "SYS session overflow")?;
    let before = MdbDeclaration::mdb_names(pack, path)?;
    require(
        !before.iter().any(|(_, n)| n.eq_ignore_ascii_case(to)) && db.find_by_name(to)?.is_none(),
        "target MDB name in use",
    )?;
    let parent = read_record(&mut db, SYS_MDB_WORLD)?;
    let origin = read_record(&mut db, decl.root)?;
    let current = registered(&origin, "CURD")?;
    let all = registered(&origin, "DBLS")?;
    require(
        origin.owner == SYS_MDB_WORLD
            && origin.noun_hash == db1_hash("MDB")
            && parent.noun_hash == db1_hash("MDBW")
            && parent.members().contains(&decl.root)
            && current.iter().all(|r| all.contains(r))
            && current.iter().eq(decl.databases.iter().map(|e| &e.element)),
        "inconsistent SYS declaration",
    )?;
    require(
        origin.members().iter().rev().eq(all.iter()),
        "inconsistent stored membership",
    )?;
    for r in &all {
        let rec = read_record(&mut db, *r)?;
        require(
            rec.noun_hash == db1_hash("DB"),
            "only direct DB members supported",
        )?;
    }
    let mut templates = TemplateProvider::open(pack.template("SYST")?, Some(db1_hash("SYST")))?;
    let mut tx = Transaction::open(path, &mut templates)?.with_spatial(SpatialPolicy::Off);
    let new = tx.insert(SYS_MDB_WORLD, db1_hash("MDB"), Some(to), |draft, _| {
        for name in ["DBLS", "CURD"] {
            let hash = db1_hash(name);
            if let Some((code, words)) = origin.explicit_words(hash) {
                draft.set_explicit_words(hash, code, words)
            }
        }
        for r in origin.members() {
            draft.push_member(*r)
        }
        Ok(())
    })?;
    let report = tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "Create independent MDB declaration",
        clock: None,
    })?;
    let reread = declaration(pack, path, to)?;
    let mut out = ReadOnlyEngine::open(path)?;
    let copy = read_record(&mut out, new)?;
    let after = MdbDeclaration::mdb_names(pack, path)?;
    require(
        after.len() == before.len() + 1
            && after.starts_with(&before)
            && after.last() == Some(&(new, to.to_string()))
            && reread.databases == decl.databases
            && reread.root == new
            && reread.sys_sesno == Some(session + 1)
            && out.find_by_name(to)? == Some(new)
            && copy.owner == SYS_MDB_WORLD
            && copy.members() == origin.members()
            && registered(&copy, "DBLS")? == all
            && registered(&copy, "CURD")? == current
            && read_record(&mut out, decl.root)?.content_eq(&origin),
        "new MDB failed persisted readback",
    )?;
    Ok(
        json!({"format":"e3d-mdb-copy/1","name":to,"from":from,"previous":session,
        "written":report.written.sesno,"element":new.to_string(),"current":current.len(),"registered":all.len()}),
    )
}

/// Register a flat MDB copied from an existing declaration. The input SYS is never opened for writing.
pub fn register(
    source: &Path,
    out: &Path,
    pack: &SchemaPack,
    from: &str,
    to: &str,
) -> Result<Value> {
    let valid = |name: &str| {
        name.strip_prefix('/').is_some_and(|s| {
            !s.is_empty()
                && s.len() <= 16
                && s.as_bytes()[0].is_ascii_uppercase()
                && s.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        })
    };
    require(
        valid(to) && valid(from) && !from.eq_ignore_ascii_case(to),
        "bad MDB name",
    )?;
    super::rebuild::pending(out)?;
    let fingerprint = super::rebuild::fingerprint(source)?;
    require(!out.try_exists()?, "output exists")?;
    let tmp = out.with_file_name(format!(".sys-{}.building", std::process::id()));
    let mut src = File::open(source)?;
    let mut dst = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
    let result = (|| {
        io::copy(&mut src, &mut dst)?;
        dst.sync_all()?;
        drop(dst);
        let result = write_copy(source, &tmp, pack, from, to)?;
        require(
            super::rebuild::fingerprint(source)? == fingerprint,
            "source SYS changed",
        )?;
        super::rebuild::pending(out)?;
        fs::hard_link(&tmp, out)?;
        Ok(result)
    })();
    fs::remove_file(&tmp)?;
    result
}
