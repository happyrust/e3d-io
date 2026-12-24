//! Evidence captured while the DESI writers and read-only dependencies are protected.
use super::*;
use crate::write::equipment::storage;
use serde_json::{json, Value};

fn observation(p: &ResolvedConnectionPoint) -> Value {
    json!({"refno":p.target.to_string(),"noun":p.noun,"point":p.ppoint_number,
           "world_mm":p.world_pos_mm.map(|v|v.to_string()),
           "direction":p.world_dir.map(|v|v.to_string()),
           "bore_mm":p.bore_mm.to_string(),"connection":p.connection})
}

/// Keep the ordered digest list tied to the project used to resolve the points.
#[doc(hidden)]
pub struct ReconnectPortReader<'a> {
    project: &'a ProjectContext,
    catalogues: Value,
}

impl ProjectContext {
    #[doc(hidden)]
    pub fn reconnect_port_reader(&self) -> Result<ReconnectPortReader<'_>, ProjectWriteError> {
        let mut mounts = Vec::new();
        for mount in self.catalogue.mounts() {
            mounts.push(json!({"dbno":mount.dbno,"session":mount.sesno,
                "sha256":storage::hash(&mount.path).map_err(|e| invalid(e.to_string()))?}));
        }
        Ok(ReconnectPortReader {
            project: self,
            catalogues: Value::Array(mounts),
        })
    }

    pub(super) fn port_record(
        &self,
        branch: RefNo,
        head: bool,
        old: &ResolvedConnectionPoint,
        new: &ResolvedConnectionPoint,
        fixed: Option<&ResolvedConnectionPoint>,
    ) -> Result<Value, ProjectWriteError> {
        self.reconnect_port_reader()?
            .record(branch, head, old, new, fixed)
    }

    /// Rebuild the observations from an explicitly opened recovery copy, never from stored paths.
    #[doc(hidden)]
    pub fn read_reconnect_ports(
        &self,
        branch: RefNo,
        head: bool,
        old: RefNo,
        new: RefNo,
        fixed: Option<RefNo>,
    ) -> Result<Value, ProjectWriteError> {
        self.reconnect_port_reader()?
            .read(branch, head, old, new, fixed)
    }
}

impl ReconnectPortReader<'_> {
    pub fn catalogues(&self) -> &Value {
        &self.catalogues
    }

    fn record(
        self,
        branch: RefNo,
        head: bool,
        old: &ResolvedConnectionPoint,
        new: &ResolvedConnectionPoint,
        fixed: Option<&ResolvedConnectionPoint>,
    ) -> Result<Value, ProjectWriteError> {
        let project = self.project;
        let mut record = json!({"format":"reconnect-ports/1","project":project.location_code,
            "mdb":project.mdb_name, "branch":branch.to_string(),"head":head,
            "old":observation(old),"new":observation(new),"fixed":fixed.map(observation),
            "catalogues":self.catalogues});
        if let Some(point) = fixed {
            let n = point.target.dbno();
            if ![branch.dbno(), old.target.dbno(), new.target.dbno()].contains(&n) {
                let path = project
                    .binding
                    .bound_db(n)
                    .and_then(|b| b.path.as_ref())
                    .ok_or_else(|| invalid("missing read-only fixed database"))?;
                record["read_only_fixed"] = json!({"dbno":n,"session":project.db_set.pinned_sesno(n),
                    "sha256":storage::hash(path).map_err(|e| invalid(e.to_string()))?});
            }
        }
        Ok(record)
    }

    pub fn read(
        self,
        branch: RefNo,
        head: bool,
        old: RefNo,
        new: RefNo,
        fixed: Option<RefNo>,
    ) -> Result<Value, ProjectWriteError> {
        let project = self.project;
        let element = project.db_set.element(branch);
        let pipe = element.owner()?.ok_or_else(|| invalid("missing PIPE"))?;
        if element.element_type()? != "BRAN" || pipe.element_type()? != "PIPE" {
            return Err(invalid("invalid recovery branch or PIPE"));
        }
        let path = project
            .binding
            .bound_db(branch.dbno())
            .and_then(|b| b.path.as_ref())
            .ok_or_else(|| invalid("missing recovery BRAN database"))?;
        let frame = project.connection_frame(path, pipe.refno(), SessionSelector::Latest)?;
        let moved = project.existing_end(branch, head)?;
        let still = project.existing_end(branch, !head)?;
        if still.href_or_tref != fixed {
            return Err(invalid("wrong fixed target"));
        }
        let old_point = project.evaluate_connection_point(&DesignTarget::RefNo(old), Some(1))?;
        let new_point = project.checked_nozzle_endpoint(&frame, &moved, new)?;
        let fixed_point = project.check_fixed_endpoint(branch, &frame, &still)?;
        if old_point.noun != "NOZZ"
            || old_point.connection != new_point.connection
            || (old_point.bore_mm - new_point.bore_mm).abs() >= 0.001
        {
            return Err(invalid("old and new nozzle ports are incompatible"));
        }
        self.record(branch, head, &old_point, &new_point, fixed_point.as_ref())
    }
}
