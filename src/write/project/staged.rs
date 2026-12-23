//! A BRAN and its cross-database CREFs are staged together. A commit consumes
//! the session even on error: only sessions still pending may be rolled back.

use std::fmt;
use std::path::{Path, PathBuf};

use super::{
    CommitReport, OneWayPeerNotice, PeerCommitRecord, ProjectWriteError, RefNo,
    ResolvedConnectionPoint, StagedSession, TransactionError, WriteError,
};

/// Where a CREF was meant to be written. The staged number is not proof of a commit.
#[derive(Debug)]
pub struct PendingPeer {
    pub dbno: u32,
    pub path: PathBuf,
    pub targets: Vec<RefNo>,
    pub staged_sesno: u32,
    pub appended_sha256: String,
}

impl fmt::Display for PendingPeer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "库 {} 的 CREF 目标", self.dbno)?;
        for target in &self.targets {
            write!(f, " {target}")?;
        }
        Ok(())
    }
}

/// The error encountered while restoring one database after staging.
#[derive(Debug)]
pub struct RollbackFailure {
    pub dbno: u32,
    pub path: PathBuf,
    pub error: WriteError,
}

/// The actual BRAN after reminting, plus evidence for read-back after a commit error.
#[derive(Debug)]
pub struct BranchRecovery {
    pub branch: RefNo,
    pub parent_pipe: RefNo,
    /// ZONE and ordered BRAN members when the PIPE was also created in this commit.
    pub new_pipe: Option<(RefNo, Vec<super::PipeBranchReport>)>,
    pub reconnect: Option<super::ReconnectChange>,
    pub head_connection: Option<ResolvedConnectionPoint>,
    pub tail_connection: Option<ResolvedConnectionPoint>,
    pub primary_path: PathBuf,
    pub primary_appended_sha256: String,
    pub committed_peers: Vec<PeerCommitRecord>,
    pub failed_peer: Option<PendingPeer>,
    pub unattempted_peers: Vec<PendingPeer>,
    pub rollback_failures: Vec<RollbackFailure>,
    pub one_way_notices: Vec<OneWayPeerNotice>,
}

impl fmt::Display for BranchRecovery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let operation = if self.reconnect.is_some() {
            "reconnect_nozzle"
        } else if self.new_pipe.is_some() {
            "create_pipe"
        } else {
            "create_branch"
        };
        write!(f, "BRAN {}，请读回核对，勿重放 {operation}", self.branch)?;
        if let Some(peer) = &self.failed_peer {
            write!(f, "，待核实{peer}")?;
        }
        for peer in &self.unattempted_peers {
            write!(f, "，未尝试提交{peer}")?;
        }
        if !self.rollback_failures.is_empty() {
            write!(
                f,
                "，回滚失败：{}",
                describe_failures(&self.rollback_failures)
            )?;
        }
        Ok(())
    }
}

pub(super) fn describe_failures(failures: &[RollbackFailure]) -> String {
    failures
        .iter()
        .map(|failure| {
            format!(
                "库 {} ({}) {}",
                failure.dbno,
                failure.path.display(),
                failure.error
            )
        })
        .collect::<Vec<_>>()
        .join("，")
}

impl ProjectWriteError {
    // A failed stage returns no StagedSession. Include its failed undo in
    // the same list as any later failures while rolling back other files.
    pub(super) fn transaction_failed(dbno: u32, path: &Path, error: TransactionError) -> Self {
        match error {
            TransactionError::Write(WriteError::AppendRollback { append, rollback }) => {
                Self::Rollback {
                    cause: Some(Box::new(Self::Transaction((*append).into()))),
                    failures: vec![RollbackFailure {
                        dbno,
                        path: path.to_owned(),
                        error: *rollback,
                    }],
                }
            }
            other => Self::Transaction(other),
        }
    }
}

pub(super) struct StagedBranch {
    pub(super) primary_dbno: u32,
    pub(super) branch: RefNo,
    pub(super) journal: Option<super::ProjectJournal>,
    pub(super) write_cref: [bool; 2],
    pub(super) primary: StagedSession,
    pub(super) new_pipe: Option<(RefNo, Vec<super::PipeBranchReport>)>,
    pub(super) reconnect: Option<super::ReconnectChange>,
    pub(super) peers: Vec<(PendingPeer, StagedSession)>,
}

impl StagedBranch {
    pub(super) fn new(primary_dbno: u32, branch: RefNo, primary: StagedSession) -> Self {
        Self {
            primary_dbno,
            branch,
            primary,
            peers: Vec::new(),
            journal: None,
            write_cref: [false; 2],
            new_pipe: None,
            reconnect: None,
        }
    }

    pub(super) fn add_peer(&mut self, dbno: u32, targets: Vec<RefNo>, session: StagedSession) {
        let peer = PendingPeer {
            dbno,
            path: session.file.path().to_owned(),
            targets,
            staged_sesno: session.staged().sesno,
            appended_sha256: session.appended_sha256.clone(),
        };
        self.peers.push((peer, session));
    }

    pub(super) fn rollback<T>(
        self,
        outcome: Result<T, ProjectWriteError>,
    ) -> Result<T, ProjectWriteError> {
        let peers = self
            .peers
            .into_iter()
            .map(|(peer, session)| (peer.dbno, session));
        let failures = rollback_all(peers.chain([(self.primary_dbno, self.primary)]));
        with_failures(outcome, failures)
    }

    pub(super) fn commit(
        mut self,
        parent_pipe: RefNo,
        head: Option<&ResolvedConnectionPoint>,
        tail: Option<&ResolvedConnectionPoint>,
        notices: &[OneWayPeerNotice],
    ) -> Result<(CommitReport, Vec<PeerCommitRecord>), ProjectWriteError> {
        let mut journal = self.journal.take();
        if let Some(log) = journal.as_mut() {
            if let Err(err) = log
                .stage(&self, parent_pipe, head, tail, notices)
                .and_then(|_| {
                    log.record("publishing", serde_json::json!({"dbno": self.primary_dbno}))
                })
            {
                return self.rollback(Err(err));
            }
        }
        let Self {
            journal: _,
            write_cref: _,
            primary_dbno,
            branch,
            primary,
            peers,
            new_pipe,
            reconnect,
        } = self;
        let primary_path = primary.file.path().to_owned();
        let primary_sesno = primary.staged().sesno;
        let primary_appended_sha256 = primary.appended_sha256.clone();
        let mut peers = peers.into_iter();
        let recover =
            |committed_peers,
             failed_peer,
             remaining: std::vec::IntoIter<(PendingPeer, StagedSession)>| {
                let mut unattempted_peers = Vec::with_capacity(remaining.len());
                let rollback_failures = rollback_all(remaining.map(|(peer, session)| {
                    let dbno = peer.dbno;
                    unattempted_peers.push(peer);
                    (dbno, session)
                }));
                Box::new(BranchRecovery {
                    branch,
                    parent_pipe,
                    new_pipe,
                    reconnect,
                    head_connection: head.cloned(),
                    tail_connection: tail.cloned(),
                    primary_path,
                    primary_appended_sha256,
                    committed_peers,
                    failed_peer,
                    unattempted_peers,
                    rollback_failures,
                    one_way_notices: notices.to_vec(),
                })
            };
        #[cfg(all(test, windows))]
        let primary = super::connection_tests::interruption::arm(primary, primary_dbno);
        let primary_report = match primary.commit() {
            Ok(report) => report,
            Err(source @ WriteError::CommitUncertain { .. }) => {
                return Err(ProjectWriteError::PrimaryCommitUncertain {
                    primary_dbno,
                    primary_sesno,
                    source,
                    recovery: recover(Vec::new(), None, peers),
                });
            }
            Err(err) => {
                let failures = rollback_all(peers.map(|(peer, session)| (peer.dbno, session)));
                return with_failures(Err(err.into()), failures);
            }
        };

        #[cfg(all(test, windows))]
        super::connection_tests::pause("primary");
        #[cfg(all(test, windows))]
        crate::write::equipment::storage::synced_for_test("committed", Some(primary_dbno));
        let mut committed = Vec::with_capacity(peers.len());
        let mut published = primary_dbno;
        while let Some((peer, session)) = peers.next() {
            if let Some(log) = journal.as_mut() {
                if let Err(e) = log
                    .record("published", serde_json::json!({"dbno":published}))
                    .and_then(|_| log.record("publishing", serde_json::json!({"dbno":peer.dbno})))
                {
                    let dbno = peer.dbno;
                    let pending = std::iter::once((peer, session))
                        .chain(peers)
                        .collect::<Vec<_>>()
                        .into_iter();
                    return Err(ProjectWriteError::PartialCommit {
                        primary_dbno,
                        primary_sesno,
                        committed_peers: committed
                            .iter()
                            .map(|p: &PeerCommitRecord| p.dbno)
                            .collect(),
                        failed_peer_dbno: dbno,
                        detail: e.to_string(),
                        recovery: recover(committed, None, pending),
                    });
                }
            }
            published = peer.dbno;
            #[cfg(all(test, windows))]
            let session = super::connection_tests::interruption::arm(session, peer.dbno);
            match session.commit() {
                Ok(commit) => {
                    #[cfg(all(test, windows))]
                    crate::write::equipment::storage::synced_for_test("committed", Some(peer.dbno));
                    committed.push(PeerCommitRecord {
                        dbno: peer.dbno,
                        path: peer.path,
                        targets: peer.targets,
                        commit,
                    });
                }
                Err(err) => {
                    return Err(ProjectWriteError::PartialCommit {
                        primary_dbno,
                        primary_sesno,
                        committed_peers: committed.iter().map(|p| p.dbno).collect(),
                        failed_peer_dbno: peer.dbno,
                        detail: err.to_string(),
                        recovery: recover(committed, Some(peer), peers),
                    });
                }
            }
        }
        if let Some(log) = journal.as_mut() {
            log.record("published", serde_json::json!({"dbno":published}))
                .map_err(|e| {
                    ProjectWriteError::Journal(format!(
                        "all database commits returned success, final log sync failed: {e}"
                    ))
                })?;
        }
        Ok((primary_report, committed))
    }
}

fn rollback_all(sessions: impl IntoIterator<Item = (u32, StagedSession)>) -> Vec<RollbackFailure> {
    let mut failures = Vec::new();
    for (dbno, session) in sessions {
        let path = session.file.path().to_owned();
        let result = session.rollback();
        #[cfg(all(test, windows))]
        super::connection_tests::pause("rollback");
        if let Err(error) = result {
            failures.push(RollbackFailure { dbno, path, error });
        }
    }
    failures
}

fn with_failures<T>(
    outcome: Result<T, ProjectWriteError>,
    failures: Vec<RollbackFailure>,
) -> Result<T, ProjectWriteError> {
    if failures.is_empty() {
        return outcome;
    }
    match outcome {
        Err(ProjectWriteError::Rollback {
            cause,
            failures: mut previous,
        }) => {
            previous.extend(failures);
            Err(ProjectWriteError::Rollback {
                cause,
                failures: previous,
            })
        }
        other => Err(ProjectWriteError::Rollback {
            cause: other.err().map(Box::new),
            failures,
        }),
    }
}

#[cfg(test)]
mod tests;
