mod files;
mod journal;
mod progress;
mod reconnect;
mod report;

use super::{
    db1_hash, fs, json, parse_refno, required, AttlibData, AttributeExtractionStatus,
    DescriptorValue, ElementExtraction, HashMap, ParsedElement, Path, PathBuf, ReadOnlyEngine,
    RefNo, SchemaPack, TemplateProvider, Value,
};
use e3d_io::engine::ResolveError;
use e3d_io::index::IndexCursor;
use e3d_io::session::SessionPage;
use files::CopyFiles;
use report::{Branch, Database, Peer};

pub(super) fn command(options: &HashMap<String, String>) -> Result<(), String> {
    let mut result = inspect(options).unwrap_or_else(|reason| {
        json!({
            "status":"indeterminate", "reason":reason, "replay_allowed":false
        })
    });
    // Successful inspection never authorizes replay, including partial reports.
    result["replay_allowed"] = json!(false);
    println!("{result:#}");
    if result["status"] == "verified" {
        Ok(())
    } else {
        Err("Recovery not verified. Preserve the copies and review the evidence before any further writes.".into())
    }
}

fn inspect(options: &HashMap<String, String>) -> Result<Value, String> {
    if let Some(journal) = options.get("journal") {
        if options.contains_key("root") {
            return journal::inspect(options, Path::new(journal));
        }
        if options.len() != 2 || !options.contains_key("db") {
            return Err("expected --db and --journal only".into());
        }
        return e3d_io::write::equipment::verify(
            Path::new(required(options, "db")?),
            Path::new(journal),
        )
        .map_err(|e| e.to_string());
    }
    let root = Path::new(required(options, "root")?);
    let path = required(options, "report")?;
    let text = fs::read_to_string(path).map_err(|e| format!("read report: {e}"))?;
    let report: Value = e3d_io::write::parse_recovery_json(text.trim_start_matches('\u{feff}').as_bytes())
        .map_err(|e| format!("invalid report: {e}"))?;
    let files = CopyFiles::scan(root)?;
    let mut failures = Vec::new();
    if let Some(recovery) = report.get("recovery") {
        for item in report::list(recovery, "rollback_failures")? {
            let dbno = report::number(item, "dbno")?;
            let mut row = json!({"dbno":dbno, "status":"indeterminate", "message":item["message"]});
            match files
                .locate(report::string(item, "path")?)
                .and_then(|path| {
                    row["path"] = json!(path);
                    files::open(&path, dbno)
                }) {
                Ok(db) => row["actual_sesno"] = json!(db.session().sesno),
                Err(e) => row["reason"] = json!(e),
            }
            failures.push(row);
        }
        if recovery["kind"] == "rollback_failed" {
            return Ok(json!({
                "status":"indeterminate", "kind":"rollback_failed", "cause":recovery["cause"],
                "rollback_failures":failures, "reason":"No final BRAN to verify. Inspect the listed databases."
            }));
        }
    }
    let schema = options
        .get("schema")
        .map(String::as_str)
        .unwrap_or_else(|| e3d_io::schema::default_schema_31());
    let pack = SchemaPack::open(schema).map_err(|e| e.to_string())?;
    let mut reader = Reader {
        files,
        attlib: pack.load_attlib().map_err(|e| e.to_string())?,
        templates: TemplateProvider::open(pack.template("DESI").map_err(|e| e.to_string())?, None)
            .map_err(|e| e.to_string())?,
    };
    if report["kind"] == "reconnect_nozzle" || report["recovery"]["operation"] == "reconnect_nozzle" {
        return reconnect::inspect(&mut reader, &report, failures, root, Path::new(schema));
    }
    let branch = report::branch(&report)?;
    let mut primary = json!({
        "dbno":branch.primary.dbno, "branch":branch.branch.to_string(),
        "parent_pipe":branch.parent.map(|r|r.to_string()), "expected_sesno":branch.primary.sesno,
    });
    if let Err(e) = reader.primary(&branch, &mut primary) {
        primary["status"] = json!("indeterminate");
        primary["reason"] = json!(e);
    }
    let peers: Vec<_> = branch
        .peers
        .iter()
        .map(|p| reader.peer(p, &branch))
        .collect();
    let one_way: Vec<_> = branch
        .one_way
        .iter()
        .map(|(target, reason)| {
            json!({
                "status": if reason.is_some() { "allowed_one_way" } else { "not_requested" },
                "target": target.to_string(), "dbno": target.dbno(), "reason": reason
            })
        })
        .collect();
    let verified = failures.is_empty()
        && primary["status"] == "matched"
        && primary["content_status"] == "matched"
        && peers
            .iter()
            .all(|p| p["status"] == "matched" && p["content_status"] == "matched");
    let status = if branch.kind == "journal_confirmation_uncertain" {
        "indeterminate"
    } else if verified {
        "verified"
    } else {
        "unverified"
    };
    Ok(json!({
        "kind":branch.kind, "status":status,
        "primary":primary, "peers":peers, "one_way_notices":one_way, "rollback_failures":failures,
    }))
}

/// Verify the same reminted hierarchy for committed reports and project/3 journals.
fn check_pipe_hierarchy(
    db: &mut InspectedDatabase,
    parent: RefNo,
    pipe: &ParsedElement,
    new_pipe: &report::PipeEvidence<'_>,
    attlib: &AttlibData,
    templates: &mut TemplateProvider,
    row: &mut Value,
) -> Result<(), String> {
    let zone = db.element(new_pipe.zone)?;
    let mut unique = std::collections::HashSet::from([new_pipe.zone, parent]);
    if new_pipe.zone == parent || new_pipe.branches.is_empty() ||
        !new_pipe.branches.iter().all(|b| unique.insert(b.id) && b.members.iter().all(|m| unique.insert(m.0))) {
        return Err("duplicate or empty new PIPE hierarchy".into());
    }
    // Each NEW BRAN prepends on disk, reversing request order.
    row["zone"] = json!(new_pipe.zone.to_string());
    row["branches_checked"] = json!(new_pipe.branches.len());
    row["members_checked"] = json!(new_pipe
        .branches
        .iter()
        .map(|r| r.members.len())
        .sum::<usize>());
    if pipe.noun_hash != db1_hash("PIPE")
        || zone.noun_hash != db1_hash("ZONE")
        || zone.members.iter().filter(|&&id| id == parent).count() != 1
        || pipe.owner != new_pipe.zone
        || !pipe.members.iter().rev().copied().eq(new_pipe.branches.iter().map(|r| r.id))
        || !db.inserted(parent)?
    {
        return Err("new PIPE hierarchy or branch order differs from evidence".into());
    }
    for input in &new_pipe.branches {
        let bran = db.element(input.id)?;

        if bran.owner != parent
            || bran.noun_hash != db1_hash("BRAN")
            || !bran.members.iter().copied().eq(input.members.iter().map(|m| m.0))
            || !db.inserted(input.id)?
        {
            return Err(format!("invalid BRAN {} or its member order", input.id));
        }
        let actual = db
            .engine
            .extract_element_with_descriptors(input.id, attlib, templates)
            .map_err(|e| e.to_string())?;
        if [reference(&actual, "HREF")?, reference(&actual, "TREF")?] != input.ends {
            return Err(format!("incorrect endpoints for {}", input.id));
        }
        for &(id, noun) in &input.members {
            let member = db.element(id)?;
            if member.owner != input.id
                || member.noun_hash != db1_hash(noun)
                || !db.inserted(id)?
            {
                return Err(format!("invalid new member {id}"));
            }
        }
    }
    Ok(())
}

/// The previous index and append boundary belong to the same open file as the digest.
/// When the session differs or the report predates digests, only show logical evidence.
struct InspectedDatabase {
    engine: ReadOnlyEngine,
    previous: Option<SessionPage>,
}

impl InspectedDatabase {
    fn inserted(&mut self, id: RefNo) -> Result<bool, String> {
        let prior = self.previous.as_ref().ok_or("missing previous index")?;
        let existed = IndexCursor::at_root(self.engine.pages_mut(), prior.index_root)
            .seek(id)
            .map_err(|e| e.to_string())?
            .found
            .is_some();
        Ok(!existed && self.written_in_session(id)? == Some(true))
    }

    fn element(&mut self, id: RefNo) -> Result<ParsedElement, String> {
        let view = self
            .engine
            .find_element(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("missing {id}"))?;
        ParsedElement::parse_as(&view.raw_bytes, self.engine.text_format())
    }

    fn written_in_session(&mut self, id: RefNo) -> Result<Option<bool>, String> {
        let Some(prior) = &self.previous else {
            return Ok(None);
        };
        let current = self.engine.session().page.page;
        let record = self
            .engine
            .search_index(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("missing index entry for {id}"))?;
        Ok(Some(
            (prior.end.page + 1..current).contains(&record.entry.page_no),
        ))
    }
}

struct Reader {
    files: CopyFiles,
    attlib: AttlibData,
    templates: TemplateProvider,
}

impl Reader {
    fn database(&self, db: &Database<'_>, row: &mut Value) -> Result<InspectedDatabase, String> {
        let path = self.files.locate(db.path)?;
        row["path"] = json!(path);
        let mut engine = files::open(&path, db.dbno)?;
        row["actual_page"] = json!(engine.session().page.page);
        let actual = engine.session().sesno;
        row["actual_sesno"] = json!(actual);
        row["session_status"] = json!(match actual.cmp(&db.sesno) {
            std::cmp::Ordering::Equal => "matched",
            std::cmp::Ordering::Less => "behind",
            std::cmp::Ordering::Greater => "advanced",
        });
        row["content_status"] = json!("not_recorded");
        let mut previous = None;
        if let Some(expected) = db.appended_sha256 {
            row["expected_sha256"] = json!(expected);
            row["content_status"] = json!("not_checked");
            if actual == db.sesno {
                let (digest, prior) = appended_sha256(&mut engine)?;
                row["previous_sesno"] = json!(prior.sesno);
                if let Some(sesno) = db.previous_sesno {
                    row["expected_previous_sesno"] = json!(sesno);
                    if prior.sesno != sesno {
                        row["session_status"] = json!("previous_mismatch");
                    }
                }
                previous = Some(prior);
                row["actual_sha256"] = json!(digest);
                if digest.eq_ignore_ascii_case(expected) {
                    row["content_status"] = json!("matched");
                } else {
                    row["content_status"] = json!("mismatch");
                    row["session_status"] = json!("content_mismatch");
                }
            }
        }
        Ok(InspectedDatabase { engine, previous })
    }

    fn primary(&mut self, expected: &Branch<'_>, row: &mut Value) -> Result<(), String> {
        let mut db = self.database(&expected.primary, row)?;
        let engine = &mut db.engine;
        if let Some(page) = expected.session_page {
            row["expected_page"] = json!(page);
            if engine.session().sesno == expected.primary.sesno
                && engine.session().page.page != page
            {
                row["session_status"] = json!("page_mismatch");
            }
        }
        if let (Some(commit), Some(previous)) = (expected.commit, db.previous.as_ref()) {
            if let Err(reason) = report::check_history(commit, engine.session(), previous) {
                row["session_status"] = json!("history_mismatch");
                return Err(reason);
            }
        }
        let branch = match engine.extract_element_with_descriptors(
            expected.branch,
            &self.attlib,
            &mut self.templates,
        ) {
            Ok(element) => element,
            Err(ResolveError::ElementNotFound(_)) => {
                row["status"] = json!("missing");
                row["reason"] = json!("BRAN is absent from the latest session");
                return Ok(());
            }
            Err(e) => return Err(e.to_string()),
        };
        if branch.noun_hash != db1_hash("BRAN") {
            row["status"] = json!("conflict");
            row["reason"] = json!("reported branch resolves to a different noun");
            return Ok(());
        }
        row["actual_parent_pipe"] = json!(branch.owner.to_string());
        let href = reference(&branch, "HREF")?;
        let tref = reference(&branch, "TREF")?;
        row["href"] = json!(href.map(|id| id.to_string()));
        row["tref"] = json!(tref.map(|id| id.to_string()));
        let parent = expected
            .parent
            .ok_or("report lacks parent_pipe, cannot verify the owner")?;
        if branch.owner != parent {
            row["status"] = json!("conflict");
            row["reason"] = json!("BRAN owner differs from parent_pipe");
            return Ok(());
        }
        let Some(pipe) = engine.find_element(parent).map_err(|e| e.to_string())? else {
            row["status"] = json!("missing");
            row["reason"] = json!("parent PIPE is absent");
            return Ok(());
        };
        let pipe = ParsedElement::parse_as(&pipe.raw_bytes, engine.text_format())?;
        if pipe.noun_hash != db1_hash("PIPE") || !pipe.members.contains(&expected.branch) {
            row["status"] = json!("conflict");
            row["reason"] = json!("parent is not a PIPE containing this BRAN");
            return Ok(());
        }
        if let Some(prior) = &db.previous {
            let existed = IndexCursor::at_root(engine.pages_mut(), prior.index_root)
                .seek(expected.branch)
                .map_err(|e| format!("previous BRAN index: {e}"))?
                .found
                .is_some();
            row["previously_indexed"] = json!(existed);
            let written = db.written_in_session(expected.branch)?;
            row["written_in_session"] = json!(written);
            if existed || written != Some(true) {
                row["status"] = json!("conflict");
                row["reason"] = json!("BRAN was not inserted by the reported session");
                return Ok(());
            }
        }
        if let Some(new_pipe) = &expected.pipe {
            check_pipe_hierarchy(&mut db, parent, &pipe, new_pipe, &self.attlib, &mut self.templates, row)?;
        }
        let actual = [href, tref];
        let targets: Vec<_> = expected
            .peers
            .iter()
            .flat_map(|p| p.targets.iter().copied())
            .chain(expected.one_way.iter().map(|(t, _)| *t))
            .collect();
        let ends = expected
            .ends
            .ok_or("report lacks head_connection and tail_connection, cannot verify HREF/TREF")?;
        row["expected_href"] = json!(ends[0].map(|id| id.to_string()));
        row["expected_tref"] = json!(ends[1].map(|id| id.to_string()));
        if actual != ends {
            row["status"] = json!(if ends
                .iter()
                .zip(actual)
                .any(|(a, b)| a.is_some() && b.is_none())
            {
                "missing"
            } else {
                "conflict"
            });
            row["reason"] = json!("HREF or TREF differs from the report");
            return Ok(());
        }
        if targets
            .iter()
            .any(|t| !expected.target_branches.contains_key(t))
        {
            row["status"] = json!(if actual.contains(&None) {
                "missing"
            } else {
                "conflict"
            });
            row["reason"] = json!("HREF/TREF do not cover the reported targets");
            return Ok(());
        }
        let mut local = Vec::new();
        let mut unreported = Vec::new();
        for target in expected
            .target_branches
            .keys()
            .copied()
            .filter(|id| !targets.contains(id))
        {
            if target.dbno() == expected.primary.dbno {
                local.push(self.target(&mut db, target, expected));
            } else {
                unreported.push(target.to_string());
            }
        }
        let local_matches = local.iter().all(|r| r["status"] == "matched");
        row["local_targets"] = json!(local);
        if !unreported.is_empty() {
            row["unreported_targets"] = json!(unreported);
            return Err("no peer report or one-way notice for these targets".into());
        }
        if !local_matches {
            return Err("same-database CREF not verified".into());
        }
        if row["session_status"] != "matched" {
            return Err("latest primary session or its contents differ from the report".into());
        }
        row["status"] = json!("matched");
        Ok(())
    }

    fn peer(&mut self, peer: &Peer<'_>, branch: &Branch<'_>) -> Value {
        let mut row = json!({
            "dbno":peer.database.dbno, "phase":peer.phase, "expected_sesno":peer.database.sesno,
        });
        let mut engine = self.database(&peer.database, &mut row);
        let targets: Vec<_> = peer
            .targets
            .iter()
            .map(|&id| match &mut engine {
                Ok(engine) => self.target(engine, id, branch),
                Err(e) => json!({"target":id.to_string(),"status":"indeterminate","reason":e}),
            })
            .collect();
        if let Err(e) = engine {
            row["reason"] = json!(e);
        }
        let matched = row["session_status"] == "matched"
            && peer.phase != "unattempted"
            && targets.iter().all(|t| t["status"] == "matched");
        row["status"] = json!(if matched { "matched" } else { "unverified" });
        row["targets"] = json!(targets);
        row
    }

    fn target(
        &mut self,
        db: &mut InspectedDatabase,
        target: RefNo,
        expected: &Branch<'_>,
    ) -> Value {
        let branch = expected
            .target_branches
            .get(&target)
            .copied()
            .unwrap_or(expected.branch);
        let mut row = json!({"target":target.to_string(),"expected_cref":branch.to_string()});
        let result = match db.engine.extract_element_with_descriptors(
            target,
            &self.attlib,
            &mut self.templates,
        ) {
            Ok(element) => {
                if let Some(&noun) = expected.target_nouns.get(&target) {
                    let actual = super::db1_dehash(element.noun_hash)
                        .unwrap_or_else(|| format!("0x{:08X}", element.noun_hash));
                    row["expected_noun"] = json!(noun);
                    row["actual_noun"] = json!(actual);
                    if actual != noun {
                        row["status"] = json!("conflict");
                        row["reason"] = json!("target noun differs from the reported connection");
                        return row;
                    }
                }
                reference(&element, "CREF")
            }
            Err(ResolveError::ElementNotFound(_)) => {
                row["status"] = json!("missing");
                row["reason"] = json!("target is absent");
                return row;
            }
            Err(e) => Err(e.to_string()),
        };
        match result {
            Ok(cref) => {
                row["actual_cref"] = json!(cref.map(|id| id.to_string()));
                match db.written_in_session(target) {
                    Ok(Some(written)) => {
                        row["written_in_session"] = json!(written);
                        if !written && cref == Some(branch) {
                            row["status"] = json!("unverified");
                            row["reason"] = json!(
                                "CREF matches but this session did not write the target record"
                            );
                            return row;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        row["status"] = json!("indeterminate");
                        row["reason"] = json!(e);
                        return row;
                    }
                }
                row["status"] = json!(match cref {
                    None => "missing",
                    Some(id) if id == branch => "matched",
                    Some(_) => "conflict",
                });
            }
            Err(e) => {
                row["status"] = json!("indeterminate");
                row["reason"] = json!(e);
            }
        }
        row
    }
}

fn appended_sha256(engine: &mut ReadOnlyEngine) -> Result<(String, SessionPage), String> {
    use e3d_io::page::PageId;
    use sha2::{Digest, Sha256};
    let current = engine.session();
    let end = current.end;
    let previous = current.previous.ok_or("no previous session")?;
    if previous.ext != PageId::PRIMARY
        || end != current.page
        || end.ext != PageId::PRIMARY
        || previous.page >= end.page
        || end.page >= engine.readable_page_count()
    {
        return Err("invalid session boundaries".into());
    }
    let format = engine.text_format();
    let bytes = engine.read_page(previous.page).map_err(|e| e.to_string())?;
    let prior = SessionPage::parse_as(previous, bytes, format).map_err(|e| e.to_string())?;
    if prior.sesno.checked_add(1) != Some(engine.session().sesno) {
        return Err("nonconsecutive committed sessions".into());
    }
    if prior.end.ext != PageId::PRIMARY
        || prior.end.page < previous.page
        || prior.end.page >= end.page
    {
        return Err("invalid previous end page".into());
    }
    let mut digest = Sha256::new();
    for page in prior.end.page + 1..=end.page {
        digest.update(engine.read_page(page).map_err(|e| e.to_string())?);
    }
    Ok((format!("{:x}", digest.finalize()), prior))
}

fn reference(element: &ElementExtraction, name: &str) -> Result<Option<RefNo>, String> {
    let attr = element
        .find_attribute(name)
        .ok_or_else(|| format!("{} has no {name}", element.refno))?;
    match &attr.value {
        Some(DescriptorValue::RefNo(id)) if id.is_valid() => Ok(Some(*id)),
        Some(DescriptorValue::RefNo(RefNo { word0: 0, word1: 0 }) | DescriptorValue::Unset) => {
            Ok(None)
        }
        None if matches!(
            attr.status,
            AttributeExtractionStatus::NonImplicit | AttributeExtractionStatus::DefaultRequired
        ) =>
        {
            Ok(None)
        }
        _ => Err(format!(
            "could not decode {} {name}: {:?}",
            element.refno, attr.status
        )),
    }
}
