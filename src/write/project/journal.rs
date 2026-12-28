//! Durable intent for a project write. The reader resolves basenames under
//! an explicit recovery root. It must never follow a path stored in a journal.
use super::{NozzleEnd, ProjectWriteError, ResolvedConnectionPoint, StagedBranch};
use crate::write::equipment::storage::{self, Journal};
use crate::{ReadOnlyEngine, RefNo};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(super) struct ProjectJournal {
    file: Journal,
    pub(super) path: PathBuf,
    pub(super) operation_id: String,
    before: BTreeMap<u32, String>,
    pub(super) reconnect_route: Option<Value>,
    pub(super) reconnect_ports: Option<Value>,
    kind: &'static str,
}

impl ProjectJournal {
    pub(super) fn begin(
        path: Option<&Path>,
        dry_run: bool,
        kind: &'static str,
        policy: super::PeerWritePolicy,
        primary: &Path,
        peers: &std::collections::BTreeMap<u32, (PathBuf, Vec<RefNo>)>,
    ) -> Result<Option<Self>, ProjectWriteError> {
        let Some(path) = path.filter(|_| !dry_run) else {
            return Ok(None);
        };
        let prepare = || -> Result<Self, String> {
            let p = storage::destination(path).map_err(|e| e.to_string())?;
            let mut file = Journal::create(&p).map_err(|e| e.to_string())?;
            let mut rows = vec![];
            let mut before = BTreeMap::new();
            for (path, targets) in std::iter::once((primary, &[][..]))
                .chain(peers.values().map(|(p, t)| (p.as_path(), t.as_slice())))
            {
                let db = ReadOnlyEngine::open(path).map_err(|e| e.to_string())?;
                let s = db.session();
                let hash = storage::hash(path).map_err(|e| e.to_string())?;
                if before
                    .insert(db.descriptor().db_mark, hash.clone())
                    .is_some()
                {
                    return Err("duplicate database in journal".into());
                }
                rows.push(json!({"path":path,"dbno":db.descriptor().db_mark,"previous":s.sesno,
                    "page":s.page.page,"end":s.end.page,"before_sha256":hash,"targets":targets.iter().map(ToString::to_string).collect::<Vec<_>>() }));
            }
            let policy = match policy {
                super::PeerWritePolicy::RequireBoth => "require-both",
                super::PeerWritePolicy::AllowOneWay => "allow-one-way",
            };
            let operation_id = storage::operation_id();
            let mut intent = json!({"format":"project/3","kind":kind,"peer_policy":policy,
                "operation_id":operation_id,"databases":rows});
            if kind == "reconnect_nozzle" {
                intent["reconnect_evidence"] = json!("reconnect/2");
            }
            file.record("project_prepared", intent).map_err(|e| e.to_string())?;
            Ok(Self {
                file,
                path: p,
                operation_id,
                before,
                reconnect_route: None,
                reconnect_ports: None,
                kind,
            })
        };
        prepare().map(Some).map_err(ProjectWriteError::Journal)
    }

    pub(super) fn record(&mut self, phase: &str, data: Value) -> Result<(), ProjectWriteError> {
        self.file.record(phase, data).map_err(|e| {
            ProjectWriteError::Journal(format!(
                "{}: {e}; inspect the databases, do not replay",
                self.path.display()
            ))
        })
    }

    pub(super) fn stage(
        &mut self,
        b: &StagedBranch,
        parent: RefNo,
        head: Option<&ResolvedConnectionPoint>,
        tail: Option<&ResolvedConnectionPoint>,
        notices: &[super::OneWayPeerNotice],
    ) -> Result<(), ProjectWriteError> {
        let mut databases = Vec::new();
        let mut references = Vec::new();
        let mut requested = BTreeMap::new();
        let mut ends = |branch: RefNo,
                        h: Option<&ResolvedConnectionPoint>,
                        t: Option<&ResolvedConnectionPoint>,
                        write: [bool; 2]|
         -> Result<(), ProjectWriteError> {
            for ((key, point), reciprocal) in [("HREF", h), ("TREF", t)].into_iter().zip(write) {
                let mut link = json!({"refno":branch.to_string(), "attribute":key,
                    "target":point.map(|p|p.target.to_string())});
                if let Some(point) = point {
                    link["write_peer_cref"] = json!(reciprocal);
                    link["target_noun"] = json!(point.noun);
                    if reciprocal
                        && requested
                            .insert(point.target, branch)
                            .is_some_and(|id| id != branch)
                    {
                        return Err(ProjectWriteError::Journal(format!(
                            "ambiguous CREF for {}",
                            point.target
                        )));
                    }
                }
                references.push(link);
            }
            Ok(())
        };
        let kind = if let Some((_, rows)) = &b.new_pipe {
            for row in rows {
                ends(
                    row.branch,
                    row.head_connection.as_ref(),
                    row.tail_connection.as_ref(),
                    row.write_cref,
                )?;
            }
            "create_pipe"
        } else if let Some(change) = &b.reconnect {
            let (h, t) = match change.end {
                NozzleEnd::Head => (Some(change.new_nozzle), change.other_end),
                NozzleEnd::Tail => (change.other_end, Some(change.new_nozzle)),
            };
            for (id, key, target) in [
                (b.branch, "HREF", h),
                (b.branch, "TREF", t),
                (change.old_nozzle, "CREF", None),
                (change.new_nozzle, "CREF", Some(b.branch)),
            ] {
                references.push(json!({"refno":id.to_string(),"attribute":key,"target":target.map(|r| r.to_string())}));
            }
            "reconnect_nozzle"
        } else {
            ends(b.branch, head, tail, b.write_cref)?;
            "create_branch"
        };
        if self.kind != kind {
            return Err(ProjectWriteError::Journal(
                "staged operation differs from intent".into(),
            ));
        }
        for (target, owner) in requested {
            if !notices.iter().any(|n| n.target == target) {
                references.push(json!({"refno":target.to_string(),"attribute":"CREF","target":owner.to_string()}));
            }
        }
        for (number, session) in std::iter::once((b.primary_dbno, &b.primary))
            .chain(b.peers.iter().map(|(p, s)| (p.dbno, s)))
        {
            let mut hash = Sha256::new();
            session
                .undo
                .copy_original(&session.file, &mut hash)
                .map_err(|e| ProjectWriteError::Journal(e.to_string()))?;
            if self.before.get(&number) != Some(&format!("{:x}", hash.finalize())) {
                return Err(ProjectWriteError::Journal(format!(
                    "database {number} changed before staging"
                )));
            }
            let expected = storage::projected(session)
                .map_err(|e| ProjectWriteError::Journal(e.to_string()))?;
            let previous = session.previous();
            databases.push(
                json!({"dbno":number,"path":session.file.path(),"previous":previous.sesno,
                "page":previous.page.page,"end":previous.end.page,"expected":expected}),
            );
        }
        let mut data = json!({"kind":kind,"branch":b.branch.to_string(),"parent_pipe":parent.to_string(),
             "databases":databases,"references":references,
             "one_way":notices.iter().map(|n|json!({"dbno":n.dbno,"target":n.target.to_string(),"reason":n.reason})).collect::<Vec<_>>()});
        // The staged report contains final RefNos, including any reminted tee.
        if let Some((zone, rows)) = &b.new_pipe {
            let branches: Vec<_> = rows
                .iter()
                .map(|row| {
                    let members: Vec<_> = row
                        .members
                        .iter()
                        .map(|(id, noun)| json!({"refno": id.to_string(), "noun": noun}))
                        .collect();
                    json!({"branch":row.branch.to_string(), "members":members})
                })
                .collect();
            data["pipe"] =
                json!({"zone":zone.to_string(), "refno":parent.to_string(), "branches":branches});
        }
        if let Some(change) = &b.reconnect {
            data["reconnect"] = change.journal_evidence(b.primary.spatial());
            data["reconnect"]["ports"] = self.reconnect_ports.take().ok_or_else(||
                ProjectWriteError::Journal("missing port observations".into()))?;
            data["reconnect"]["route_before"] = self.reconnect_route.take().ok_or_else(|| {
                ProjectWriteError::Journal("missing reconnect route".into())
            })?;
        }
        self.record("project_staged", data)
    }
}
