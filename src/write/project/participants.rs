use super::{BTreeMap, PathBuf, ProjectWriteError, RefNo};

/// CREFs in the branch database travel with its transaction, never as a peer.
#[derive(Default)]
pub(super) struct Participants {
    pub(super) local: Vec<RefNo>,
    pub(super) peers: BTreeMap<u32, (PathBuf, Vec<RefNo>)>,
}

impl Participants {
    pub(super) fn add(
        &mut self,
        primary: u32,
        target: RefNo,
        dbno: u32,
        path: PathBuf,
    ) -> Result<(), ProjectWriteError> {
        if target.dbno() != dbno {
            return Err(ProjectWriteError::InvalidPipe(format!(
                "wrong DESI for {target}"
            )));
        }
        if dbno == primary {
            self.local.push(target);
        } else {
            let (p, targets) = self
                .peers
                .entry(dbno)
                .or_insert_with(|| (path.clone(), vec![]));
            if *p != path {
                return Err(ProjectWriteError::InvalidPipe(format!(
                    "different files for DESI {dbno}"
                )));
            }
            targets.push(target);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_targets_are_never_submitted_as_peers() {
        for (old, new) in [
            (8000, 8000),
            (8000, 7997),
            (7997, 8000),
            (7997, 7997),
            (7997, 7999),
        ] {
            let mut set = Participants::default();
            for (db, id) in [(old, 1), (new, 2)] {
                set.add(8000, RefNo::new(db, id), db, db.to_string().into())
                    .unwrap();
            }
            assert!(!set.peers.contains_key(&8000));
            assert_eq!(
                set.local.len(),
                usize::from(old == 8000) + usize::from(new == 8000)
            );
            assert_eq!(
                set.peers.values().map(|(_, v)| v.len()).sum::<usize>() + set.local.len(),
                2
            );
            if old == new && old != 8000 {
                assert_eq!(set.peers.len(), 1);
            }
        }
    }
}
