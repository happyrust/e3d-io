//! Validate the complete set of files before making a project recovery claim.
//! An incomplete or advanced copy is never identified by a matching number alone.
use super::{
    db1_hash, files, json, parse_refno, reference, report, required, CopyFiles, HashMap,
    InspectedDatabase, Path, ReadOnlyEngine, SchemaPack, TemplateProvider, Value,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn inspect(options: &HashMap<String, String>, journal: &Path) -> Result<Value, String> {
    if options
        .keys()
        .any(|s| !matches!(s.as_str(), "root" | "journal" | "schema"))
    {
        return Err("unexpected project journal option".into());
    }
    let records = e3d_io::write::project::read_journal(journal).map_err(|e| e.to_string())?;
    let first = &records[0]["data"];
    if first["format"] == "project/5" {
        return e3d_io::write::project::verify_project_connection(
            Path::new(required(options, "root")?), journal, Path::new(required(options, "schema")?),
        ).map_err(|e|e.to_string());
    }
    if first["format"] == "project/4" {
        return e3d_io::write::project::verify_project_change(
            Path::new(required(options, "root")?),
            journal,
            Path::new(required(options, "schema")?),
        )
        .map_err(|e| e.to_string());
    }
    if first["format"] == "move-equipment/1" {
        return e3d_io::write::project::verify_equipment_move(
            Path::new(required(options, "root")?),
            journal,
            options.get("schema").map(Path::new),
        )
        .map_err(|e| e.to_string());
    }
    let legacy = first["format"] == "project/1";
    let v3 = first["format"] == "project/3";
    if v3
        && !matches!(
            first["kind"].as_str(),
            Some("create_pipe" | "create_branch" | "reconnect_nozzle")
        )
    {
        return Err("missing or invalid project operation".into());
    }
    if records[0]["phase"] != "project_prepared"
        || (!legacy && !v3 && first["format"] != "project/2")
        || report::string(first, "operation_id")?.trim().is_empty()
    {
        return Err("invalid project intent".into());
    }
    let allow_one_way = match first.get("peer_policy").and_then(Value::as_str) {
        Some("allow-one-way") if !legacy => true,
        Some("require-both") if !legacy => false,
        None if legacy => false,
        _ => return Err("unknown or missing project peer policy".into()),
    };
    let root = Path::new(required(options, "root")?);
    let files = CopyFiles::scan(root)?;
    let staged = records
        .get(1)
        .filter(|r| r["phase"] == "project_staged")
        .map(|r| &r["data"]);
    if records.len() > 1 && staged.is_none() {
        return Err("missing staged database identities".into());
    }
    if let Some(info) = staged {
        if v3
            && (info["kind"] != first["kind"]
                || (info["kind"] == "create_pipe") != info.get("pipe").is_some())
        {
            return Err("staged operation or PIPE evidence conflicts with project intent".into());
        }
        if !matches!(
            info["kind"].as_str(),
            Some("create_branch" | "create_pipe" | "reconnect_nozzle")
        ) {
            return Err("unknown staged operation".into());
        }
        if !legacy && !report::list(info, "one_way")?.is_empty() && !allow_one_way {
            return Err("one-way notice violates require-both".into());
        }
    }
    let mut rows = vec![];
    let mut seen = std::collections::BTreeSet::new();
    let mut engines = std::collections::HashMap::new();
    let mut locks = vec![];
    let dbs = report::list(staged.unwrap_or(first), "databases")?;
    if dbs.is_empty() {
        return Err("empty database set".into());
    }
    let intent = report::list(first, "databases")?;
    if intent.is_empty() {
        return Err("missing initial databases".into());
    }
    let mut planned = std::collections::BTreeMap::new();
    let mut intended = BTreeSet::new();
    let mut previous_peer = 0;
    for (i, entry) in intent.iter().enumerate() {
        let n = report::number(entry, "dbno")?;
        if planned.insert(n, entry).is_some() || (i > 0 && n <= previous_peer) {
            return Err("duplicate or unordered database intent".into());
        }
        if i > 0 {
            previous_peer = n;
        }
        let hash = report::digest(entry, "before_sha256")?;
        if legacy == hash.is_some() {
            return Err("journal version and preimage disagree".into());
        }
        report::string(entry, "path")?;
        report::number(entry, "previous")?;
        report::number(entry, "page")?;
        report::number(entry, "end")?;
        let targets = report::list(entry, "targets")?;
        if (i == 0) != targets.is_empty() {
            return Err("invalid database target list".into());
        }
        for value in targets {
            let id = parse_refno(value.as_str().ok_or("invalid intended target")?)?;
            if !id.is_valid() || id.dbno() != n || !intended.insert(id) {
                return Err("duplicate or foreign intended target".into());
            }
        }
    }
    let mut prior_peer = 0;
    for (idx, row) in dbs.iter().enumerate() {
        let n = report::number(row, "dbno")?;
        let original = planned.get(&n).ok_or("unexpected staged database")?;
        if !seen.insert(n)
            || (idx > 0 && n <= prior_peer)
            || original["path"] != row["path"]
            || (idx == 0 && intent[0]["dbno"] != n)
        {
            return Err("wrong database order or identity".into());
        }
        if idx > 0 {
            prior_peer = n;
        }
        if let Some(info) = staged {
            if report::string(info, "kind")? == "reconnect_nozzle" && allow_one_way {
                return Err("reconnection must be reciprocal".into());
            }
            if !row["expected"].is_object()
                || report::digest(&row["expected"], "sha256")?.is_none()
                || report::digest(&row["expected"], "appended_sha256")?.is_none()
            {
                return Err("missing expected database hashes".into());
            }
        }
        let path = files.locate(report::string(row, "path")?)?;
        let mut opt = std::fs::OpenOptions::new();
        opt.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            opt.share_mode(1);
        }
        let mut reader = opt.open(&path).map_err(|e| e.to_string())?;
        #[cfg(not(windows))]
        reader.try_lock_shared().map_err(|e| e.to_string())?;
        let mut db = files::open(&path, n)?;
        let actual = db.session().sesno;
        let expected = &row["expected"];
        let previous = report::number(row, "previous")?;
        let mut prior_session = None;
        let mut state = "indeterminate";
        let mut h = Sha256::new();
        std::io::copy(&mut reader, &mut h).map_err(|e| e.to_string())?;
        let hash = format!("{:x}", h.finalize());
        if actual == previous
            && db.session().page.page == report::number(row, "page")?
            && db.session().end.page == report::number(row, "end")?
        {
            // Matching LSPGNO and session boundaries cannot rule out a changed
            // page 1, a different project, or an incomplete append.
            if !legacy
                && original["before_sha256"] == hash
                && ["previous", "page", "end"]
                    .iter()
                    .all(|&k| original[k] == row[k])
            {
                state = "not_published";
            }
        } else if staged.is_some()
            && Some(actual) == previous.checked_add(1)
            && actual == report::number(expected, "session")?
        {
            let (appended, prior) = super::appended_sha256(&mut db)?;
            let size = db.descriptor().page_size as usize;
            use std::io::{Read, Seek};
            reader.rewind().map_err(|e| e.to_string())?;
            let mut bytes = vec![0; size];
            reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
            let page0 = format!("{:x}", Sha256::digest(&bytes));
            reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
            let page1 = format!("{:x}", Sha256::digest(&bytes));
            if expected["sha256"] == hash
                && expected["page0"] == page0
                && expected["page1"] == page1
                && expected["bytes"] == reader.metadata().map_err(|e| e.to_string())?.len()
                && ["previous", "page", "end"]
                    .iter()
                    .all(|&k| original[k] == row[k])
                && expected["appended_sha256"] == appended
                && prior.sesno == previous
                && db.session().page.page == report::number(expected, "page")?
                && db.session().end.page == report::number(expected, "end")?
                && prior.page.page == report::number(row, "page")?
                && prior.end.page == report::number(row, "end")?
            {
                state = "published";
                prior_session = Some(prior);
            }
        }
        rows.push(
            json!({"dbno":n,"actual":actual,"state":state,"previous":previous,
            "actual_sha256":hash,"before_sha256":original["before_sha256"]}),
        );
        locks.push(reader);
        engines.insert(
            n,
            InspectedDatabase {
                engine: db,
                previous: prior_session,
            },
        );
    }
    let mut omitted = Vec::new();
    let mut acknowledged = BTreeSet::new();
    if let Some(info) = staged {
        let notices = if legacy {
            &[][..]
        } else {
            report::list(info, "one_way")?
        };

        for notice in notices {
            let target = parse_refno(report::string(notice, "target")?)?;
            let n = report::number(notice, "dbno")?;
            if target.dbno() != n
                || (seen.contains(&n) && n != report::number(&intent[0], "dbno")?)
                || !report::list(info, "references")?.iter().any(|r| {
                    r["target"] == target.to_string()
                        && matches!(r["attribute"].as_str(), Some("HREF" | "TREF"))
                })
                || !acknowledged.insert(target)
                || report::string(notice, "reason")?.trim().is_empty()
            {
                return Err("invalid one-way notice".into());
            }
        }
        for (n, db) in &planned {
            if seen.contains(n) {
                continue;
            }
            let targets = report::list(db, "targets")?;
            if targets.is_empty()
                || targets.iter().any(|id| {
                    !id.as_str().is_some_and(|v| {
                        parse_refno(v).is_ok_and(|r| r.dbno() == *n && acknowledged.contains(&r))
                    })
                })
            {
                return Err("unaccounted database omitted during staging".into());
            }
        }
        omitted = notices.to_vec();
        for notice in &mut omitted {
            notice["status"] = json!("allowed_one_way");
        }
    }
    let status = super::progress::reconcile(&records, &mut rows)?;
    let primary_published = rows[0]["state"] == "published";
    let mut connections = vec![];
    let mut ref_fields = BTreeSet::new();
    let mut matched = true;
    let mut fixed_end = Value::Null;
    let mut checks = super::reconnect::Checks::default();
    let mut details_confirmed = true;
    let mut references_confirmed = true;
    let version = first.get("reconnect_evidence");
    if let Some(v) = version {
        if !v3 || first["kind"] != "reconnect_nozzle" || !matches!(v.as_str(), Some("reconnect/1" | "reconnect/2")) {
            return Err("unexpected reconnect evidence version".into());
        }
    }
    if staged.is_some_and(|s| s.get("reconnect").is_some() != version.is_some()) {
        return Err("missing or unannounced reconnect evidence".into());
    }
    let mut hierarchy = json!({"status": "not_applicable"});
    if let Some(info) = staged {
        let pack = SchemaPack::open(
            options
                .get("schema")
                .map(String::as_str)
                .unwrap_or_else(|| e3d_io::schema::default_schema_31()),
        )
        .map_err(|e| e.to_string())?;
        let mut templates =
            TemplateProvider::open(pack.template("DESI").map_err(|e| e.to_string())?, None)
                .map_err(|e| e.to_string())?;
        let attlib = pack.load_attlib().map_err(|e| e.to_string())?;
        let branch = parse_refno(report::string(info, "branch")?)?;
        let parent = parse_refno(report::string(info, "parent_pipe")?)?;
        if branch.dbno() != report::number(&intent[0], "dbno")? || branch.dbno() != parent.dbno() {
            return Err("invalid journal branch or parent database".into());
        }
        let kind = report::string(info, "kind")?;
        let reconnect = kind == "reconnect_nozzle";
        let mut branches = Vec::new();
        let mut requested = BTreeMap::new();
        let mut reverse = BTreeMap::new();
        let mut nouns = BTreeMap::new();
        let mut endpoints = BTreeMap::new();
        let links = report::list(info, "references")?;
        if links.len() < 2 {
            return Err("no endpoint evidence".into());
        }
        for link in links {
            let id = parse_refno(report::string(link, "refno")?)?;
            let key = report::string(link, "attribute")?;
            if !id.is_valid()
                || !ref_fields.insert((id, key))
                || !matches!(key, "HREF" | "TREF" | "CREF")
                || (key != "CREF" && id.dbno() != branch.dbno())
                || !link.get("target").is_some_and(|val| {
                    val.is_null()
                        || val
                            .as_str()
                            .is_some_and(|s| parse_refno(s).is_ok_and(|id| id.is_valid()))
                })
            {
                return Err("invalid endpoint".into());
            }
            let target = link["target"].as_str().map(parse_refno).transpose()?;
            if key == "CREF" {
                if id.dbno() != branch.dbno() && !intended.contains(&id) {
                    return Err("unplanned external reverse reference".into());
                }
                reverse.insert(id, target);
            } else {
                if key == "HREF" {
                    branches.push(id);
                }
                endpoints.insert((id, key), target);
                if let Some(t) = target.filter(|_| !reconnect) {
                    let required = if legacy {
                        true
                    } else {
                        let noun = report::string(link, "target_noun")?;
                        if nouns.insert(t, noun).is_some_and(|other| other != noun) {
                            return Err("inconsistent endpoint noun".into());
                        }
                        link["write_peer_cref"]
                            .as_bool()
                            .ok_or("missing CREF request")?
                    };
                    let (owner, write) = requested.entry(t).or_insert((id, false));
                    if required {
                        if *write && *owner != id {
                            return Err("ambiguous peer request".into());
                        }
                        *owner = id;
                        *write = true;
                    }
                }
            }
            let db = engines
                .get_mut(&id.dbno())
                .ok_or("missing connection database")?;
            let published = db.previous.is_some();
            let actual =
                match db
                    .engine
                    .extract_element_with_descriptors(id, &attlib, &mut templates)
                {
                    Ok(obj) => {
                        if published {
                            matched &= db.written_in_session(id)? == Some(true);
                            if key == "CREF" {
                                if reconnect {
                                    matched &= obj.noun_hash == db1_hash("NOZZ");
                                }
                            } else {
                                matched &= obj.owner == parent && obj.noun_hash == db1_hash("BRAN");
                            }
                        }
                        json!(reference(&obj, key)?.map(|r| r.to_string()))
                    }
                    Err(e) if !published => json!({"unpublished":e.to_string()}),
                    Err(e) => return Err(e.to_string()),
                };
            if published {
                matched &= actual == link["target"];
            }
            connections.push(json!({"refno":id.to_string(),"attribute":key,"expected":link["target"],"actual":actual}));
        }
        if !ref_fields.contains(&(branch, "HREF"))
            || !ref_fields.contains(&(branch, "TREF"))
            || ref_fields.iter().any(|(id, key)| {
                *key != "CREF"
                    && !(ref_fields.contains(&(*id, "HREF")) && ref_fields.contains(&(*id, "TREF")))
            })
        {
            return Err("missing direction in branch journal".into());
        }
        if branches.first() != Some(&branch) || (kind != "create_pipe" && branches.len() != 1) {
            return Err("unexpected branch set".into());
        }
        if intended
            .iter()
            .any(|id| !reverse.contains_key(id) && !acknowledged.contains(id))
        {
            return Err("missing planned reverse reference".into());
        }
        if reconnect {
            let roles = super::reconnect::Roles::from_links(
                branch,
                endpoints[&(branch, "HREF")],
                endpoints[&(branch, "TREF")],
                &reverse,
            )?;
            let mut branch_ok = false;
            let mut target_ok = None;
            if primary_published {
                let original = planned[&branch.dbno()];
                let path = files.locate(report::string(original, "path")?)?;
                let mut prior =
                    ReadOnlyEngine::open_at(path, report::number(original, "previous")?)
                        .map_err(|e| e.to_string())?;
                let previous = prior
                    .extract_element_with_descriptors(branch, &attlib, &mut templates)
                    .map_err(|e| e.to_string())?;
                for &(_, key) in endpoints.keys() {
                    matched &= reference(&previous, key)? == roles.before(key);
                }
                let current = engines
                    .get_mut(&branch.dbno())
                    .ok_or("missing primary")?
                    .engine
                    .extract_element_with_descriptors(branch, &attlib, &mut templates)
                    .map_err(|e| e.to_string())?;
                branch_ok = roles.check_fixed_branch(&previous, &current).is_ok();
                details_confirmed &= branch_ok;
            }
            if let Some(id) = roles.fixed_target() {
                if let Some(db) = engines.get_mut(&id.dbno()) {
                    target_ok = Some(false);
                    if let Some(prior) = &db.previous {
                        let path = files.locate(report::string(planned[&id.dbno()], "path")?)?;
                        let mut old = ReadOnlyEngine::open_at(path, prior.sesno)
                            .map_err(|e| e.to_string())?;
                        let before = old
                            .extract_element_with_descriptors(id, &attlib, &mut templates)
                            .map_err(|e| e.to_string())?;
                        let after = db
                            .engine
                            .extract_element_with_descriptors(id, &attlib, &mut templates)
                            .map_err(|e| e.to_string())?;
                        let ok = roles.check_fixed_target(branch, &before, &after).is_ok();
                        target_ok = Some(ok);
                        matched &= ok;
                    }
                }
            }
            if let Some(declared) = version {
                let proof = &info["reconnect"];
                if proof["format"] != *declared || (declared == "reconnect/2") != proof.get("ports").is_some() {
                    checks.note("reconnect", Err("inconsistent port evidence version".into()));
                    details_confirmed = false;
                } else if declared == "reconnect/2" && status == "verified" {
                    checks.check_ports(root, Path::new(options.get("schema").map(String::as_str)
                        .unwrap_or_else(|| e3d_io::schema::default_schema_31())), &proof["ports"],branch,&roles);
                    if checks.third && target_ok.is_none(){target_ok=Some(true);}
                    details_confirmed &= checks.errors.is_empty();
                }
            }
            if status == "verified" {
                matched &= roles.fixed_confirmed(target_ok);
            }
            fixed_end = roles.fixed_evidence(branch_ok, target_ok);
            if version.is_some() && primary_published {
                let path = files.locate(report::string(planned[&branch.dbno()], "path")?)?;
                let db = engines.get_mut(&branch.dbno()).ok_or("missing primary")?;
                if let Err(reason) = super::reconnect::inspect_journal(
                    info, &roles, db, &path, &attlib, &mut templates, &mut checks,
                ) {
                    if checks.errors.is_empty() {
                        checks.note("reconnect", Err(reason));
                    }
                    details_confirmed = false;
                }
            }
            for &id in reverse.keys() {
                let row = planned[&id.dbno()];
                let path = files.locate(report::string(row, "path")?)?;
                let mut prior = ReadOnlyEngine::open_at(path, report::number(row, "previous")?)
                    .map_err(|e| e.to_string())?;
                let previous = prior
                    .extract_element_with_descriptors(id, &attlib, &mut templates)
                    .map_err(|e| e.to_string())?;
                matched &= previous.noun_hash == db1_hash("NOZZ")
                    && reference(&previous, "CREF")? == roles.original_cref(id, branch);
            }
            references_confirmed = matched && status == "verified";
            matched &= details_confirmed;
        } else {
            for (&target, &(owner, write)) in &requested {
                if !write {
                    if reverse.contains_key(&target)
                        || acknowledged.contains(&target)
                        || intended.contains(&target)
                    {
                        return Err("unrequested reverse reference".into());
                    }
                    omitted.push(json!({"status":"not_requested","dbno":target.dbno(),"target":target.to_string()}));
                } else if acknowledged.contains(&target) {
                    if reverse.contains_key(&target) {
                        return Err("conflicting one-way notice".into());
                    }
                } else if reverse.get(&target) != Some(&Some(owner)) {
                    return Err(format!(
                        "missing or incorrect reverse reference for {target}"
                    ));
                }
            }
            if reverse.keys().any(|id| !requested.contains_key(id)) {
                return Err("unbound reverse reference".into());
            }
            for (target, noun) in nouns {
                if reverse.contains_key(&target) {
                    let db = engines
                        .get_mut(&target.dbno())
                        .ok_or("missing target database")?;
                    if db.previous.is_some() && db.element(target)?.noun_hash != db1_hash(noun) {
                        return Err("endpoint noun mismatch".into());
                    }
                }
            }
        }
        let evidence = if kind == "create_pipe" && v3 {
            let p = &info["pipe"];
            let dbno = branch.dbno();
            let zone = report::reference(&p["zone"], dbno)?;
            if report::reference(&p["refno"], dbno)? != parent || zone == parent {
                return Err("inconsistent PIPE or ZONE identity".into());
            }
            let mut ordered = Vec::new();
            for row in report::list(p, "branches")? {
                let id = report::reference(&row["branch"], dbno)?;
                if branches.get(ordered.len()) != Some(&id) {
                    return Err("PIPE branch order differs from endpoint evidence".into());
                }
                ordered.push(report::PipeBranch {
                    id,
                    ends: [endpoints[&(id, "HREF")], endpoints[&(id, "TREF")]],
                    members: report::pipe_members(row, dbno)?,
                });
            }
            if ordered.len() != branches.len() {
                return Err("incomplete PIPE branch order".into());
            }
            hierarchy = json!({"status":"unpublished"});
            Some(report::PipeEvidence {
                zone,
                branches: ordered,
            })
        } else {
            if kind == "create_pipe" {
                hierarchy = json!({"status":"legacy_limited"});
            }
            None
        };
        if primary_published {
            let main = engines.get_mut(&branch.dbno()).ok_or("missing primary")?;
            let pipe = main.element(parent)?;
            matched &= pipe.noun_hash == db1_hash("PIPE");
            if let Some(evidence) = evidence {
                super::check_pipe_hierarchy(
                    main,
                    parent,
                    &pipe,
                    &evidence,
                    &attlib,
                    &mut templates,
                    &mut hierarchy,
                )?;
                hierarchy["status"] = json!("matched");
            } else if kind == "create_pipe" {
                // The journal lists BRANs in request order. NEW BRAN prepends
                // each child, so the stored sequence must be its exact reverse.
                if !pipe.members.iter().rev().eq(&branches) {
                    return Err("new PIPE branch order differs from journal".into());
                }
                matched &= main.inserted(parent)?;
                for id in branches {
                    matched &= main.inserted(id)?;
                }
            } else {
                matched &= !main.inserted(parent)?
                    && pipe.members.contains(&branch)
                    && main.inserted(branch)? != reconnect;
            }
        }
    }
    drop(locks);
    let mut result = json!({"status":if !matched {"indeterminate"}else{status},
     "operation_id":first["operation_id"],"journal_format":first["format"],"hierarchy":hierarchy,"one_way":omitted,"databases":rows,"connections":connections,"replay_allowed":false});
    if first["kind"] == "reconnect_nozzle"
        || staged.is_some_and(|s| s["kind"] == "reconnect_nozzle")
    {
        result["reconnect_checks"] = checks.as_json(version.is_some(), version.is_some(),
            staged.is_some() && references_confirmed, status == "verified", fixed_end);
    }
    Ok(result)
}
