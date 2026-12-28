use super::{parse_refno, RefNo, Value};

pub struct Database<'a> {
    pub dbno: u32,
    pub path: &'a str,
    pub sesno: u32,
    pub previous_sesno: Option<u32>,
    pub appended_sha256: Option<&'a str>,
}

pub struct Peer<'a> {
    pub database: Database<'a>,
    pub phase: &'static str,
    pub targets: Vec<RefNo>,
}

pub struct PipeEvidence<'a> {
    pub zone: RefNo,
    pub branches: Vec<PipeBranch<'a>>,
}

pub struct PipeBranch<'a> {
    pub id: RefNo,
    pub ends: [Option<RefNo>; 2],
    pub members: Vec<(RefNo, &'a str)>,
}

pub struct Branch<'a> {
    pub pipe: Option<PipeEvidence<'a>>,
    pub kind: &'static str,
    pub primary: Database<'a>,
    pub branch: RefNo,
    pub parent: Option<RefNo>,
    pub session_page: Option<u32>,
    pub commit: Option<&'a Value>,
    pub target_branches: std::collections::BTreeMap<RefNo, RefNo>,
    pub target_nouns: std::collections::BTreeMap<RefNo, &'a str>,
    pub ends: Option<[Option<RefNo>; 2]>,
    pub peers: Vec<Peer<'a>>,
    pub one_way: Vec<(RefNo, Option<&'a str>)>,
}

pub fn number(item: &Value, key: &str) -> Result<u32, String> {
    item[key]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n != 0)
        .ok_or_else(|| format!("missing or invalid {key}"))
}

pub fn string<'a>(item: &'a Value, key: &str) -> Result<&'a str, String> {
    item[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("missing or invalid {key}"))
}

pub fn list<'a>(item: &'a Value, key: &str) -> Result<&'a [Value], String> {
    item[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("missing or invalid {key}"))
}

pub(super) fn reference(value: &Value, dbno: u32) -> Result<RefNo, String> {
    let id = parse_refno(value.as_str().ok_or("expected a RefNo string")?)?;
    if !id.is_valid() || id.dbno() != dbno {
        return Err(format!("invalid RefNo {id} for database {dbno}"));
    }
    Ok(id)
}

fn connection(item: &Value, key: &str) -> Result<Option<RefNo>, String> {
    match item.get(key) {
        Some(Value::Null) => Ok(None),
        Some(end) => reference(&end["target"], number(end, "dbno")?).map(Some),
        None => Err(format!("missing {key}")),
    }
}

pub(super) fn digest<'a>(item: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    if item.get(key).is_none() {
        return Ok(None);
    }
    let hash = string(item, key)?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid {key}"));
    }
    Ok(Some(hash))
}

pub(super) fn peer<'a>(item: &'a Value, phase: &'static str) -> Result<Peer<'a>, String> {
    let dbno = number(item, "dbno")?;
    let targets = list(item, "targets")?
        .iter()
        .map(|target| reference(target, dbno))
        .collect::<Result<Vec<_>, _>>()?;
    if targets.is_empty() {
        return Err(format!("no targets for peer {dbno}"));
    }
    let sesno = number(
        item,
        if phase == "committed" {
            "written_sesno"
        } else {
            "staged_sesno"
        },
    )?;
    Ok(Peer {
        database: Database {
            dbno,
            path: string(item, "path")?,
            sesno,
            previous_sesno: item
                .get("previous_sesno")
                .map(|_| number(item, "previous_sesno"))
                .transpose()?,
            appended_sha256: digest(item, "appended_sha256")?,
        },
        phase,
        targets,
    })
}

/// The fallback JSON deliberately omits the long page list. Older summaries
/// have only a session number or a pair of session page numbers.
pub fn check_history(
    commit: &Value,
    current: &super::SessionPage,
    prior: &super::SessionPage,
) -> Result<(), String> {
    let written = &commit["written"];
    let detailed = written.get("end").is_some() || commit["previous"].get("end").is_some();
    if detailed
        && (number(written, "end")? != current.end.page
            || number(written, "page")? != current.page.page
            || number(&commit["previous"], "end")? != prior.end.page)
    {
        return Err("commit session boundaries differ from the database".into());
    }
    if let Some(previous) = commit.get("previous") {
        if number(previous, "sesno")? != prior.sesno || number(previous, "page")? != prior.page.page
        {
            return Err("commit.previous does not identify the previous session".into());
        }
    }
    if let Some(pages) = commit.get("appended_pages") {
        let pages = pages.as_array().ok_or("invalid appended_pages")?;
        if pages
            .iter()
            .map(Value::as_u64)
            .ne((prior.end.page + 1..=current.end.page).map(|n| Some(u64::from(n))))
        {
            return Err("appended_pages differs from the committed page range".into());
        }
    }
    if commit.get("base_sesno").is_some() || commit.get("merged_onto").is_some() {
        let base = number(commit, "base_sesno")?;
        let merged = commit.get("merged_onto").ok_or("missing merged_onto")?;
        if current.tail.as_ref().map(|tail| tail.base_sesno) != Some(base)
            || base > prior.sesno
            || (base == prior.sesno && !merged.is_null())
            || (base != prior.sesno && number(commit, "merged_onto")? != prior.sesno)
        {
            return Err("merge history differs from the previous session".into());
        }
    }
    Ok(())
}

pub(super) fn pipe_members(data: &Value, dbno: u32) -> Result<Vec<(RefNo, &str)>, String> {
    list(data, "members")?.iter().map(|m| {
        Ok((reference(&m["refno"], dbno)?, string(m, "noun")?))
    }).collect()
}

/// Journal IO between two commits can fail before the next peer is attempted.
/// Only a failed peer commit supplies an actual failed database.
pub(super) fn recovery_peers<'a>(
    recovery: &'a Value,
    peers: &mut Vec<Peer<'a>>,
) -> Result<&'static str, String> {
    let committed = list(recovery, "committed_peers")?;
    let unattempted = list(recovery, "unattempted_peers")?;
    let failed = recovery.get("failed_peer").ok_or("missing failed_peer")?;
    let kind = string(recovery, "kind")?;
    if kind == "journal_confirmation_uncertain"
        || recovery.get("journal_phase").is_some()
        || recovery.get("journal_dbno").is_some()
    {
        string(recovery, "operation_id")?;
        string(recovery, "journal")?;
        let dbno = number(recovery, "journal_dbno")?;
        let logged = match string(recovery, "journal_phase")? {
            "published" => match committed.last() {
                Some(last) => number(last, "dbno")?,
                None => number(recovery, "primary_dbno")?,
            },
            "publishing" => number(unattempted.first().ok_or("missing unattempted peer")?, "dbno")?,
            _ => return Err("invalid journal failure phase".into()),
        };
        if dbno != logged
            || !failed.is_null()
            || recovery["replay_allowed"] != false
            || !matches!(kind, "partial_commit" | "journal_confirmation_uncertain")
        {
            return Err("inconsistent journal failure evidence".into());
        }
    }
    let kind = match kind {
        "journal_confirmation_uncertain"
            if recovery["primary_status"] == "committed"
                && unattempted.is_empty()
                && list(recovery, "rollback_failures")?.is_empty() =>
        {
            "journal_confirmation_uncertain"
        }
        "partial_commit" if recovery["primary_status"] == "committed" => {
            if failed.is_null() && unattempted.is_empty() {
                return Err("partial commit has no failed or unattempted peer".into());
            }
            "partial_commit"
        }
        "primary_commit_uncertain" if recovery["primary_status"] == "verify" => {
            if !committed.is_empty() || !failed.is_null() {
                return Err("primary commit uncertainty precludes attempted peers".into());
            }
            "primary_commit_uncertain"
        }
        other => return Err(format!("unsupported recovery or primary status for {other}")),
    };
    for item in committed {
        peers.push(peer(item, "committed")?);
    }
    if !failed.is_null() {
        peers.push(peer(failed, "failed")?);
    }
    for item in unattempted {
        peers.push(peer(item, "unattempted")?);
    }
    Ok(kind)
}

pub fn branch(report: &Value) -> Result<Branch<'_>, String> {
    if report["dry_run"] != false {
        return Err("a dry run does not publish a branch".into());
    }
    let mut peers = Vec::new();
    let (data, kind, sesno) = if let Some(recovery) = report.get("recovery") {
        if !report["error"]["message"].is_string() || !report["commit"].is_null() {
            return Err("recovery needs the original error and no successful commit".into());
        }
        let kind = recovery_peers(recovery, &mut peers)?;
        (recovery, kind, number(recovery, "primary_sesno")?)
    } else {
        if report.get("error") != Some(&Value::Null) || report["branch"].is_null() {
            return Err("expected a committed create_branch report or a recovery record".into());
        }
        for item in list(report, "peer_commits")? {
            peers.push(peer(item, "committed")?);
        }
        (
            report,
            "create_branch",
            number(&report["commit"]["written"], "sesno")?,
        )
    };
    let dbno = number(data, "primary_dbno")?;
    let branch = reference(&data["branch"], dbno)?;
    let ends = if data.get("head_connection").is_some() || data.get("tail_connection").is_some() {
        Some([
            connection(data, "head_connection")?,
            connection(data, "tail_connection")?,
        ])
    } else {
        None
    };
    let session_page = if kind == "create_branch" {
        let commit = &data["commit"];
        if let Some(reminted) = commit.get("reminted") {
            let mut given = false;
            let mut written = false;
            for pair in reminted.as_array().ok_or("invalid reminted list")? {
                given |= reference(&pair["given"], dbno)? == branch;
                written |= reference(&pair["written"], dbno)? == branch;
            }
            if given && !written {
                return Err(format!(
                    "branch {branch} was reminted and is not the final RefNo"
                ));
            }
        }
        let session = &commit["written"];
        session
            .get("page")
            .map(|_| number(session, "page"))
            .transpose()?
    } else {
        None
    };
    let parent = data
        .get("parent_pipe")
        .map(|r| reference(r, dbno))
        .transpose()?;
    let mut one_way = Vec::new();
    for item in list(data, "one_way_notices")? {
        let target = reference(&item["target"], number(item, "dbno")?)?;
        if report["peer_policy"] != "allow-one-way"
            || peers.iter().any(|p| p.targets.contains(&target))
        {
            return Err(format!("inconsistent one-way notice for {target}"));
        }
        one_way.push((target, Some(string(item, "reason")?)));
    }
    let mut target_nouns = std::collections::BTreeMap::new();
    let created_pipe = data["operation"] == "create_pipe" || data["kind"] == "create_pipe";
    let mut target_branches = std::collections::BTreeMap::new();
    let rows = if data.get("branches").is_some() {
        let rows = list(data, "branches")?;
        if !created_pipe
            || rows.is_empty()
            || ["branch", "members", "head_connection", "tail_connection"]
                .iter()
                .any(|&key| rows[0][key] != data[key])
        {
            return Err("inconsistent first pipe branch".into());
        }
        rows
    } else {
        std::slice::from_ref(data)
    };
    let mut pipe_branches = Vec::new();
    let mut requests = std::collections::BTreeMap::new();
    for data in rows {
        let id = reference(&data["branch"], dbno)?;
        let pair = if created_pipe {
            let pair = [
                connection(data, "head_connection")?,
                connection(data, "tail_connection")?,
            ];
            let members = pipe_members(data, dbno)?;
            pipe_branches.push(PipeBranch {
                id,
                ends: pair,
                members,
            });
            pair
        } else if let Some(pair) = ends {
            pair
        } else {
            continue;
        };
        for (key, target) in ["head_connection", "tail_connection"].into_iter().zip(pair) {
            if let Some(target) = target {
                if target_branches
                    .insert(target, id)
                    .is_some_and(|prior| prior != id)
                {
                    return Err(format!("ambiguous CREF owner for {target}"));
                }
            }
            let Some(target) = target else { continue };
            if data[key].get("noun").is_some() {
                let noun = string(&data[key], "noun")?;
                if target_nouns
                    .insert(target, noun)
                    .is_some_and(|old| old != noun)
                {
                    return Err(format!("conflicting nouns for {target}"));
                }
            }
            let requested = match data[key].get("write_peer_cref") {
                None => true,
                Some(Value::Bool(value)) => *value,
                _ => return Err(format!("invalid {key}.write_peer_cref")),
            };
            *requests.entry(target).or_insert(false) |= requested;
        }
    }
    if let Some(ends) = ends {
        // Earlier writers listed a shared head/tail twice. It is still a single
        // target, but duplicates for a single endpoint cannot come from that writer.
        for peer in &mut peers {
            if peer.targets.len() > 2 * rows.len() {
                return Err("more CREF targets than branch ends".into());
            }
            if let [a, b] = peer.targets.as_slice() {
                if a == b && ends != [Some(*a), Some(*b)] {
                    return Err(format!("unexpected duplicate CREF target {a}"));
                }
            }
            peer.targets.dedup();
        }
        for (target, requested) in requests {
            if requested {
                continue;
            }
            if peers.iter().any(|p| p.targets.contains(&target))
                || one_way.iter().any(|(id, _)| *id == target)
            {
                return Err(format!("conflicting CREF request for {target}"));
            }
            one_way.push((target, None));
        }
    }
    if peers.iter().any(|p| p.database.dbno == dbno)
        || peers
            .windows(2)
            .any(|p| p[0].database.dbno >= p[1].database.dbno)
    {
        return Err("expected distinct peer databases in commit order".into());
    }
    if !created_pipe && (data.get("pipe").is_some() || data.get("zone").is_some()) {
        return Err("missing create_pipe operation".into());
    }
    let pipe = if created_pipe {
        let id = reference(&data["pipe"], dbno)?;
        let zone = reference(&data["zone"], dbno)?;
        if parent != Some(id) || id == zone || id == branch || zone == branch {
            return Err("inconsistent PIPE/ZONE identity".into());
        }
        Some(PipeEvidence {
            zone,
            branches: pipe_branches,
        })
    } else {
        None
    };
    Ok(Branch {
        kind: if created_pipe && kind == "create_branch" {
            "create_pipe"
        } else {
            kind
        },
        pipe,
        primary: Database {
            dbno,
            path: string(data, "primary_path")?,
            sesno,
            previous_sesno: None,
            appended_sha256: digest(data, "primary_appended_sha256")?,
        },
        branch,
        session_page,
        commit: data.get("commit"),
        target_nouns,
        target_branches,
        parent,
        ends,
        peers,
        one_way,
    })
}
