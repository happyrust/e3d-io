//! Independent findings from a single pair of physical sessions.
use super::{json, Value};

#[derive(Default)]
pub(in crate::verify_recovery) struct Checks {
    pub(in crate::verify_recovery) history: bool,
    pub(in crate::verify_recovery) geometry: bool,
    pub(in crate::verify_recovery) references: bool,
    pub(in crate::verify_recovery) spatial: Option<usize>,
    pub(in crate::verify_recovery) fixed: bool,
    pub(in crate::verify_recovery) catalogue: Option<bool>,
    pub(in crate::verify_recovery) ports: Option<bool>,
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
        let state = |ok, available| {
            if !available {
                "not_recorded"
            } else if ok {
                "matched"
            } else {
                "unconfirmed"
            }
        };
        if let Some(verified) = self.ports {
            if fixed["port_geometry"] != "not_applicable" && !fixed.is_null() {
                fixed["port_geometry"] = json!(state(verified, true));
            }
        }
        json!({
            "port_geometry":state(self.ports==Some(true),self.ports.is_some()),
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
        use e3d_io::write::{ProjectContext, ProjectOpenConfig};
        self.catalogue = Some(false);
        self.ports = Some(false);
        let attempt = (|| -> Result<(), String> {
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
            let ctx = ProjectContext::open(&cfg).map_err(|e| e.to_string())?;
            let _catalogues = ctx.guard_catalogue_files().map_err(|e| e.to_string())?;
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
            let actual = ctx
                .read_reconnect_ports(branch, roles.head, roles.old, roles.new, roles.other)
                .map_err(|e| e.to_string())?;
            if actual["catalogues"] != proof["catalogues"] {
                return Err("catalogue order, session or digest changed".into());
            }
            self.catalogue = Some(true);
            if &actual != proof {
                return Err(format!("stored P points do not match branch {branch}"));
            }
            self.third = actual.get("read_only_fixed").is_some();
            Ok(())
        })();
        self.ports = Some(self.note(
            if self.catalogue == Some(true) {
                "port_geometry"
            } else {
                "catalogue"
            },
            attempt,
        ));
    }
}
