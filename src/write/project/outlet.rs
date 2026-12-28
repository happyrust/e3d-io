use super::*;
use crate::write::PageFile;
use std::collections::BTreeSet;
use std::fs::File;

fn invalid(reason: impl Into<String>) -> ProjectWriteError {
    ProjectWriteError::InvalidPipe(reason.into())
}

/// Own every successfully acquired lock through journal sync and failure cleanup.
/// Staging consumes a duplicate I/O handle, never this operation's sentinel.
pub(super) struct ConnectionGuards {
    writers: BTreeMap<u32, PageFile>,
    unavailable: BTreeMap<u32, TransactionError>,
    readers: Vec<File>,
}

impl ConnectionGuards {
    pub(super) fn writer(&mut self, dbno: u32) -> Result<PageFile, TransactionError> {
        if let Some(error) = self.unavailable.remove(&dbno) {
            return Err(error);
        }
        self.writers
            .get(&dbno)
            .ok_or_else(|| TransactionError::Integrity {
                detail: format!("missing guarded participant {dbno}"),
            })?
            .connection_io()
            .map_err(Into::into)
    }
}

#[derive(Clone, Copy)]
pub(super) struct ReconnectTargets {
    pub branch: RefNo,
    pub old: RefNo,
    pub fixed: Option<RefNo>,
}

impl ProjectContext {
    /// Keep mounted catalogues read-protected for connection staging and verification.
    #[doc(hidden)]
    pub fn guard_catalogue_files(&self) -> Result<Vec<File>, ProjectWriteError> {
        use crate::write::equipment::storage;
        let mounts = self.catalogue.mounts();
        if mounts.len() != self.connection_catalogues.len() {
            return Err(invalid("changed catalogue mount set"));
        }
        let mut files=Vec::new();
        for (mount, (number, path, identity)) in mounts.iter().zip(&self.connection_catalogues) {
            let mut options=std::fs::OpenOptions::new();
            options.read(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(1);
            }
            let file=options.open(path)?;
            #[cfg(not(windows))]
            file.try_lock_shared().map_err(|e| invalid(e.to_string()))?;
            let mut db=ReadOnlyEngine::open(path)?;
            if mount.dbno != *number || mount.path != *path || db.descriptor().db_mark != *number
                || db.session().sesno != mount.sesno
                || storage::file_id(&file).map_err(|e|invalid(e.to_string()))? != *identity
                || storage::file_id(db.pages_mut().reader().primary_file()).map_err(|e|invalid(e.to_string()))? != *identity {
                return Err(invalid(format!("catalogue identity or session changed for {number}")));
            }
            files.push(file);
        }
        Ok(files)
    }

    pub(super) fn protect_connections(
        &self,
        primary: (u32, &Path),
        peers: &BTreeMap<u32, (PathBuf, Vec<RefNo>)>,
        targets: impl IntoIterator<Item = RefNo>,
        reconnect: Option<ReconnectTargets>,
        policy: PeerWritePolicy,
        managed: Option<ConnectionScope<'_>>,
    ) -> Result<ConnectionGuards, ProjectWriteError> {
        let targets: BTreeSet<_> = targets.into_iter().collect();

        let mut reciprocal = BTreeSet::new();
        let mut candidates = BTreeMap::new();
        if !targets.is_empty() {
            for (n, path) in self.binding.design_databases() {
                let input = self
                    .connection_inputs
                    .get(&n)
                    .filter(|f| f.matches_path(path))
                    .ok_or_else(|| invalid(format!("changed DESI binding {n}")))?;
                if candidates.insert(n, input).is_some() {
                    return Err(invalid(format!("duplicate DESI {n}")));
                }
            }
            if candidates.len() != self.connection_inputs.len() {
                return Err(invalid("design database coverage changed"));
            }
            for n in targets.iter().map(|id| id.dbno()).chain([primary.0]) {
                if !candidates.contains_key(&n) {
                    return Err(invalid(format!("missing DESI {n} for connection")));
                }
            }
        }
        #[cfg(all(test, windows))]
        super::connection_tests::pause("before_lock");
        // Acquire writers in DBNO order. Publication is independently primary first.
        let mut paths: BTreeMap<_, _> = peers
            .iter()
            .map(|(&n, (path, _))| (n, path.as_path()))
            .collect();
        if paths.insert(primary.0, primary.1).is_some() {
            return Err(invalid("duplicate primary in connection write set"));
        }
        let mut guards = ConnectionGuards {
            writers: BTreeMap::new(),
            unavailable: BTreeMap::new(),
            readers: Vec::new(),
        };
        if !targets.is_empty() && managed.is_none() {
            guards.readers.extend(self.guard_catalogue_files()?);
        }
        for (n, path) in paths {
            if let Some(scope) = managed {
                scope.file(n, path)?;
                continue;
            }
            match PageFile::connection_writer(path) {
                Ok(file) => {
                    guards.writers.insert(n, file);
                }
                Err(error) if n != primary.0 && policy == PeerWritePolicy::AllowOneWay => {
                    guards.unavailable.insert(n, error.into());
                }
                Err(error) => {
                    return Err(ProjectWriteError::transaction_failed(n, path, error.into()))
                }
            };
        }
        if targets.is_empty() {
            return Ok(guards);
        }
        let mut templates = TemplateProvider::open(self.schema.template("DESI")?, None)?;
        let branches = BTreeSet::new();
        for (number, input) in candidates {
            let mut db = if let Some(scope) = managed {
                input.open_participant(number, scope.handle(number)?)?
            } else {
                match guards.writers.get(&number) {
                    Some(file) => input.open_participant(number, file.handle())?,
                    // Keep the explicit one-way fallback's last-readable-snapshot semantics.
                    None if guards.unavailable.contains_key(&number) => input.open_unlocked(number)?,
                    None => {
                        let (db, guard) = input.open(number)?;
                        guards.readers.push(guard);
                        db
                    }
                }
            };
            if let Some(ReconnectTargets { branch, old, fixed }) = reconnect {
                use crate::write::integrity::{
                    visit_connections,
                    ConnectionAttribute::{Head, Reverse, Tail},
                };
                visit_connections(
                    &mut db,
                    &mut templates,
                    &[Head, Tail, Reverse],
                    |source, attr, dest| {
                        let invalid = |detail| TransactionError::Integrity { detail };
                        if attr == Reverse && dest == branch {
                            if (source != old && Some(source) != fixed)
                                || !reciprocal.insert(source)
                            {
                                return Err(invalid(format!(
                                    "unexpected {source}.CREF -> {branch}"
                                )));
                            }
                        } else if attr != Reverse && source != branch && targets.contains(&dest) {
                            return Err(invalid(format!(
                                "connected object {dest} has an incoming {source}.{}",
                                attr.name()
                            )));
                        }
                        Ok(())
                    },
                )?;
            } else {
                crate::write::integrity::check_incoming_connections(
                    &mut db,
                    &mut templates,
                    &targets,
                    &branches,
                )?;
            }
            if reconnect.is_some()
                && targets.iter().any(|id| id.dbno() == number)
                && self.db_set.pinned_sesno(number) != Some(db.session().sesno)
            {
                return Err(invalid(format!(
                    "database {number} changed since it was opened"
                )));
            }
        }
        if let Some(ReconnectTargets { old, fixed, .. }) = reconnect {
            for id in std::iter::once(old).chain(fixed) {
                if !reciprocal.contains(&id) {
                    return Err(invalid(format!("unconfirmed CREF for {id}")));
                }
            }
        }
        Ok(guards)
    }

    pub(super) fn connection_frame(
        &self,
        path: &Path,
        parent_refno: RefNo,
        selector: SessionSelector,
    ) -> Result<WorldFrame, ProjectWriteError> {
        let primary_state = self.open_read_state(path, selector)?;
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(rules);
        match composer.world_frame(&primary_state, parent_refno) {
            Ok(FrameOutcome::Frame(frame)) => Ok(frame),
            Ok(FrameOutcome::NoWorld) => Err(ProjectWriteError::ParentFrame {
                parent: parent_refno,
                detail: "祖先链未连接到 WORL".to_string(),
            }),
            Ok(FrameOutcome::NeedsUnconfirmed(pending)) => Err(ProjectWriteError::ParentFrame {
                parent: parent_refno,
                detail: format!("存在未坐实几何规则 {pending:?}"),
            }),
            Err(e) => Err(ProjectWriteError::ParentFrame {
                parent: parent_refno,
                detail: e.to_string(),
            }),
        }
    }

    // Recompute geometry after taking the guards. An unrelated new session
    // need not prevent rebasing an older create or reminting its new members.
    pub(super) fn verify_new_connections(
        &self,
        branches: &[PipeBranchReport],
        owners: &HashMap<RefNo, RefNo>,
        pending_tees: &HashMap<String, RefNo>,
        config: &ProjectOpenConfig,
    ) -> Result<(), ProjectWriteError> {
        let mut refreshed = None;
        for point in branches
            .iter()
            .flat_map(|b| b.head_connection.iter().chain(&b.tail_connection))
        {
            let id = point.target;
            if !owners.contains_key(&id) || pending_tees.values().any(|pending| *pending == id) {
                continue;
            }
            // Reopen once so an old DbSet cannot supply stale fitting ownership or attributes.
            let current = match &refreshed {
                Some(current) => current,
                None => refreshed.insert(Self::open(config)?),
            };
            let db = current.resolve_target(&DesignTarget::RefNo(id))?.db;
            let path = db
                .path
                .as_deref()
                .ok_or_else(|| invalid(format!("unbound peer {id}")))?;
            if !self
                .connection_inputs
                .get(&point.dbno)
                .is_some_and(|f| f.matches_path(path))
            {
                return Err(invalid(format!("binding changed for {id}")));
            }
            if current.branch_connection(&DesignTarget::RefNo(id), point.ppoint_number)? != *point {
                return Err(invalid(format!("connection point changed for {id}")));
            }
            if current.db_set.element(id).has_attribute("CREF")? {
                current.check_peer_vacancy(path, &[id])?;
            }
        }
        Ok(())
    }

    pub(super) fn branch_connection(
        &self,
        target: &DesignTarget,
        number: i32,
    ) -> Result<ResolvedConnectionPoint, ProjectWriteError> {
        let id = self.resolve_target(target)?.refno;
        let peer = self.db_set.element(id);
        if peer.element_type()? == "NOZZ" || !peer.has_attribute("ARRI")? {
            return self.evaluate_connection_point(&DesignTarget::RefNo(id), Some(number));
        }
        self.fitting_outlets(id, None)?
            .into_iter()
            .find(|port| port.ppoint_number == number)
            .ok_or_else(|| {
                invalid(format!(
                    "P{number} is not an available branch outlet on {id}"
                ))
            })
    }

    pub(super) fn fitting_outlets(
        &self,
        id: RefNo,
        connecting_branch: Option<RefNo>,
    ) -> Result<Vec<ResolvedConnectionPoint>, ProjectWriteError> {
        let fitting = self.db_set.element(id);
        let owner = fitting
            .owner()?
            .ok_or_else(|| invalid(format!("missing owner of {id}")))?;
        if Some(owner.refno()) == connecting_branch
            || owner.element_type()? != "BRAN"
            || owner
                .member_refnos()?
                .iter()
                .filter(|&&member| member == id)
                .count()
                != 1
        {
            return Err(invalid(format!("invalid branch fitting owner for {id}")));
        }
        let (Some(arrive), Some(leave)) =
            (fitting.get_integer("ARRI")?, fitting.get_integer("LEAV")?)
        else {
            return Err(invalid(format!("missing ARRI or LEAV on {id}")));
        };
        let resolved = self.resolve_target(&DesignTarget::RefNo(id))?;
        let path = resolved
            .db
            .path
            .as_deref()
            .ok_or_else(|| invalid(format!("unbound fitting {id}")))?;
        let state = self.open_read_state(path, SessionSelector::Latest)?;
        if self.db_set.pinned_sesno(id.dbno()) != Some(state.sesno()) {
            return Err(invalid(format!(
                "database for {id} changed since it was opened"
            )));
        }
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(rules);
        let geometry = BranchGeometry::new(rules, &self.catalogue, &composer)
            .with_templates(state.templates());
        let points = geometry
            .p_points(&state, id)
            .map_err(|e| invalid(format!("invalid ports on {id}: {e}")))?;
        let mut numbers = std::collections::BTreeSet::new();
        for point in points {
            if point.number > 0 && !numbers.insert(point.number) {
                return Err(invalid(format!("ambiguous P{} on {id}", point.number)));
            }
        }
        if !numbers.remove(&arrive) || !numbers.remove(&leave) {
            return Err(invalid(format!("invalid ARRI or LEAV on {id}")));
        }
        numbers
            .into_iter()
            .map(|n| self.connection_point_in(&geometry, &state, id, n))
            .collect()
    }
}
