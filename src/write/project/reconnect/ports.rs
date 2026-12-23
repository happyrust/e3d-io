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

impl ProjectContext {
    pub(super) fn port_record(
        &self,
        branch: RefNo,
        head: bool,
        old: &ResolvedConnectionPoint,
        new: &ResolvedConnectionPoint,
        fixed: Option<&ResolvedConnectionPoint>,
    ) -> Result<Value, ProjectWriteError> {
        let mut mounts = Vec::new();
        for mount in self.catalogue.mounts() {
            mounts.push(json!({"dbno":mount.dbno,"session":mount.sesno,
                "sha256":storage::hash(&mount.path).map_err(|e| invalid(e.to_string()))?}));
        }
        let mut record = json!({"format":"reconnect-ports/1","project":self.location_code,
            "mdb":self.mdb_name, "branch":branch.to_string(),"head":head,
            "old":observation(old),"new":observation(new),"fixed":fixed.map(observation),
            "catalogues":mounts});
        if let Some(point) = fixed {
            let n = point.target.dbno();
            if ![branch.dbno(), old.target.dbno(), new.target.dbno()].contains(&n) {
                let path = self
                    .binding
                    .bound_db(n)
                    .and_then(|b| b.path.as_ref())
                    .ok_or_else(|| invalid("missing read-only fixed database"))?;
                record["read_only_fixed"] = json!({"dbno":n,"session":self.db_set.pinned_sesno(n),
                    "sha256":storage::hash(path).map_err(|e| invalid(e.to_string()))?});
            }
        }
        Ok(record)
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
        let element = self.db_set.element(branch);
        let pipe = element.owner()?.ok_or_else(|| invalid("missing PIPE"))?;
        if element.element_type()? != "BRAN" || pipe.element_type()? != "PIPE" {
            return Err(invalid("invalid recovery branch or PIPE"));
        }
        let path = self
            .binding
            .bound_db(branch.dbno())
            .and_then(|b| b.path.as_ref())
            .ok_or_else(|| invalid("missing recovery BRAN database"))?;
        let frame = self.connection_frame(path, pipe.refno(), SessionSelector::Latest)?;
        let moved = self.existing_end(branch, head)?;
        let still = self.existing_end(branch, !head)?;
        if still.href_or_tref != fixed {
            return Err(invalid("wrong fixed target"));
        }
        let old_point = self.evaluate_connection_point(&DesignTarget::RefNo(old), Some(1))?;
        let new_point = self.checked_nozzle_endpoint(&frame, &moved, new)?;
        let fixed_point = self.check_fixed_endpoint(branch, &frame, &still)?;
        if old_point.noun != "NOZZ"
            || old_point.connection != new_point.connection
            || (old_point.bore_mm - new_point.bore_mm).abs() >= 0.001
        {
            return Err(invalid("old and new nozzle ports are incompatible"));
        }
        self.port_record(branch, head, &old_point, &new_point, fixed_point.as_ref())
    }
}
