//! Independent findings from a single pair of physical sessions.
use super::{json, Value};

#[derive(Default)]
struct PortMatches {
    old: bool,
    new: bool,
    fixed: bool,
}

#[derive(Default)]
pub(in crate::verify_recovery) struct Checks {
    pub(in crate::verify_recovery) history: bool,
    pub(in crate::verify_recovery) geometry: bool,
    pub(in crate::verify_recovery) references: bool,
    pub(in crate::verify_recovery) spatial: Option<usize>,
    pub(in crate::verify_recovery) fixed: bool,
    pub(in crate::verify_recovery) catalogue: Option<bool>,
    pub(in crate::verify_recovery) ports: Option<bool>,
    port_matches: PortMatches,
    pub(in crate::verify_recovery) third: bool,
    pub(in crate::verify_recovery) errors: Vec<Value>,
}

impl Checks {
    pub(in crate::verify_recovery) fn note(
        &mut self,
        name: &str,
        result: Result<(), String>,
    ) -> bool {
        match result {
            Ok(()) => true,
            Err(reason) => {
                self.errors.push(json!({"check":name,"reason":reason}));
                false
            }
        }
    }

    pub(in crate::verify_recovery) fn outcome(&self) -> Result<(), String> {
        if let Some(problem) = self.errors.first() {
            return Err(problem["reason"]
                .as_str()
                .unwrap_or("reconnect check failed")
                .to_owned());
        }
        Ok(())
    }

    pub(in crate::verify_recovery) fn as_json(
        &self,
        recorded: bool,
        spatial_recorded: bool,
        refs: bool,
        published: bool,
        mut fixed: Value,
    ) -> Value {
        let state = |ok: bool, available: bool| {
            if !available {
                "not_recorded"
            } else if ok {
                "matched"
            } else {
                "unconfirmed"
            }
        };
        let port_state = |ok| state(ok, self.ports.is_some());
        let fixed_state = if fixed["port_geometry"] == "not_applicable" {
            "not_applicable"
        } else {
            port_state(self.port_matches.fixed)
        };
        if !fixed.is_null() {
            fixed["port_geometry"] = json!(fixed_state);
        }
        json!({
            "port_geometry":port_state(self.ports==Some(true)),
            "ports":{"old":port_state(self.port_matches.old),
                     "new":port_state(self.port_matches.new),"fixed":fixed_state},
            "fixed_end":fixed,
            "references":state(refs, true),
            "history":state(self.history, recorded),
            "geometry":state(self.geometry, recorded),
            "spatial":state(self.spatial.is_some(), spatial_recorded),
            "spatial_changes":self.spatial,
            "catalogue":state(self.catalogue==Some(true),self.catalogue.is_some()),
            "publication":state(published, true),
            "issues":self.errors,
            "reason":self.errors.first().map(|v| &v["reason"]),
        })
    }
}

impl Checks {
    pub(in crate::verify_recovery) fn check_ports(
        &mut self,
        root: &std::path::Path,
        schema: &std::path::Path,
        proof: &Value,
        branch: super::RefNo,
        roles: &super::Roles,
    ) {
        use e3d_io::spatial::SpatialError;
        use e3d_io::write::{
            ProjectContext, ProjectOpenConfig, ProjectWriteError, TransactionError,
        };
        self.catalogue = Some(false);
        self.third = false;
        self.port_matches = PortMatches::default();
        let mut check = "port_geometry";
        let attempt = (|| -> Result<bool, String> {
            if proof["format"] != "reconnect-ports/1"
                || proof["branch"] != branch.to_string()
                || proof["head"] != roles.head
            {
                return Err("wrong port evidence identity".into());
            }
            let root = root.canonicalize().map_err(|e| e.to_string())?;
            let project = proof["project"].as_str().ok_or("missing project")?;
            let mdb = proof["mdb"].as_str().ok_or("missing MDB")?;
            if project.is_empty()
                || !project
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                || mdb.is_empty()
            {
                return Err("invalid project identity".into());
            }
            let mut dirs = vec![root.clone()];
            while let Some(dir) = dirs.pop() {
                for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
                    let entry = entry.map_err(|e| e.to_string())?;
                    let meta = entry.metadata().map_err(|e| e.to_string())?;
                    if entry.file_type().map_err(|e| e.to_string())?.is_symlink() {
                        return Err("linked recovery input".into());
                    }
                    #[cfg(windows)]
                    {
                        use std::os::windows::fs::MetadataExt;
                        if meta.file_attributes() & 0x400 != 0 {
                            return Err("linked recovery input".into());
                        }
                    }
                    if meta.is_dir() {
                        dirs.push(entry.path());
                    }
                }
            }
            let cfg = ProjectOpenConfig::new(vec![root.clone()], project, mdb, schema);
            let ctx = ProjectContext::open(&cfg).map_err(|error| {
                if matches!(
                    &error,
                    ProjectWriteError::Transaction(TransactionError::Spatial(
                        SpatialError::Catalogue(_)
                    ))
                ) {
                    check = "catalogue";
                }
                error.to_string()
            })?;
            check = "catalogue";
            let _catalogues = ctx.guard_catalogue_files().map_err(|e| e.to_string())?;
            let reader = ctx.reconnect_port_reader().map_err(|e| e.to_string())?;
            if reader.catalogues() != &proof["catalogues"] {
                return Err("catalogue order, session or digest changed".into());
            }
            self.catalogue = Some(true);
            check = "port_geometry";
            let mut guards = Vec::new();
            for n in [Some(branch), Some(roles.old), Some(roles.new), roles.other]
                .into_iter()
                .flatten()
                .map(|r| r.dbno())
                .collect::<std::collections::BTreeSet<_>>()
            {
                let path = ctx
                    .binding
                    .bound_db(n)
                    .and_then(|b| b.path.as_ref())
                    .ok_or("unbound port database")?;
                let resolved = path.canonicalize().map_err(|e| e.to_string())?;
                if !resolved.starts_with(&root) {
                    return Err("port database outside recovery root".into());
                }
                let mut opts = std::fs::OpenOptions::new();
                opts.read(true);
                #[cfg(windows)]
                {
                    use std::os::windows::fs::OpenOptionsExt;
                    opts.share_mode(1);
                }
                let file = opts.open(path).map_err(|e| e.to_string())?;
                #[cfg(not(windows))]
                file.try_lock_shared().map_err(|e| e.to_string())?;
                let db = super::files::open(path, n)?;
                // The MDB opens DESI databases lazily. Pin the selected element under the guard.
                let target = [Some(branch), Some(roles.old), Some(roles.new), roles.other]
                    .into_iter()
                    .flatten()
                    .find(|id| id.dbno() == n)
                    .ok_or("missing port role")?;
                ctx.db_set
                    .element(target)
                    .extraction()
                    .map_err(|e| e.to_string())?;
                if ctx.db_set.pinned_sesno(n) != Some(db.session().sesno) {
                    return Err(format!(
                        "changed port database {n}: pinned {:?}, actual {}",
                        ctx.db_set.pinned_sesno(n),
                        db.session().sesno
                    ));
                }
                guards.push(file);
            }
            let actual = reader
                .read_roles(branch, roles.head, roles.old, roles.new, roles.other)
                .map_err(|e| e.to_string())?;
            let mut envelope = actual.envelope;
            let fixed_db_matches = envelope.get("read_only_fixed") == proof.get("read_only_fixed");
            let mut compare = |role: &str, result: Result<Value, ProjectWriteError>| {
                let expected = proof.get(role);
                let reason = match result {
                    Err(error) => error.to_string(),
                    Ok(_) if role == "fixed" && !fixed_db_matches => {
                        "read-only fixed database, session or digest changed".into()
                    }
                    Ok(point) if Some(&point) == expected => {
                        envelope[role] = point;
                        return true;
                    }
                    Ok(_) => format!("stored P points do not match branch {branch}"),
                };
                self.errors
                    .push(json!({"check":"port_geometry","role":role,"reason":reason}));
                false
            };
            self.port_matches = PortMatches {
                old: compare("old", actual.old),
                new: compare("new", actual.new),
                fixed: compare("fixed", actual.fixed),
            };
            let compatible = self.note(
                "port_geometry",
                actual.compatibility.map_err(|e| e.to_string()),
            );
            self.third = self.port_matches.fixed && envelope.get("read_only_fixed").is_some();
            if !self.port_matches.old || !self.port_matches.new || !self.port_matches.fixed {
                return Ok(false);
            }
            if &envelope != proof {
                return Err(format!("stored P points do not match branch {branch}"));
            }
            Ok(compatible)
        })();
        self.ports = Some(match attempt {
            Ok(matched) => matched,
            Err(reason) => self.note(check, Err(reason)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::{RefNo, Roles};
    use super::*;
    use std::path::Path;

    #[test]
    fn wrong_port_identity_reports_a_port_issue_before_opening_the_project() {
        let branch = RefNo::new(42, 1);
        let roles = Roles::new(true, RefNo::new(42, 2), RefNo::new(42, 3), None).unwrap();
        let proof = json!({"format":"reconnect-ports/1","branch":branch.to_string(),"head":false});
        let mut checks = Checks::default();
        checks.check_ports(Path::new(""), Path::new(""), &proof, branch, &roles);
        let report = checks.as_json(
            false,
            false,
            false,
            false,
            roles.fixed_evidence(false, None),
        );
        assert!(checks.outcome().is_err());
        assert_eq!(report["issues"][0]["check"], "port_geometry");
        assert_eq!(report["catalogue"], "unconfirmed");
        assert_eq!(report["fixed_end"]["port_geometry"], "not_applicable");
    }
}
