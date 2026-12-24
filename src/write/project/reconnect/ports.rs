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

/// Each endpoint can be checked even if another one cannot be resolved.
#[doc(hidden)]
pub struct ReconnectPortReadback {
    pub envelope: Value,
    pub old: Result<Value, ProjectWriteError>,
    pub new: Result<Value, ProjectWriteError>,
    pub fixed: Result<Value, ProjectWriteError>,
    pub compatibility: Result<(), ProjectWriteError>,
}

impl ReconnectPortReadback {
    fn into_record(mut self) -> Result<Value, ProjectWriteError> {
        self.envelope["old"] = self.old?;
        self.envelope["new"] = self.new?;
        self.envelope["fixed"] = self.fixed?;
        self.compatibility?;
        Ok(self.envelope)
    }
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
        let reader = self.reconnect_port_reader()?;
        let mut record = reader.envelope(branch, head);
        record["old"] = observation(old);
        record["new"] = observation(new);
        let fixed = reader.fixed_observation(&mut record, branch, old.target, new.target, fixed)?;
        record["fixed"] = fixed;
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
        self.reconnect_port_reader()?
            .read(branch, head, old, new, fixed)
    }
}

impl ReconnectPortReader<'_> {
    pub fn catalogues(&self) -> &Value {
        &self.catalogues
    }

    fn envelope(&self, branch: RefNo, head: bool) -> Value {
        let project = self.project;
        json!({"format":"reconnect-ports/1","project":project.location_code,
            "mdb":project.mdb_name, "branch":branch.to_string(),"head":head,
            "old":null,"new":null,"fixed":null,"catalogues":self.catalogues})
    }

    fn fixed_observation(
        &self,
        record: &mut Value,
        branch: RefNo,
        old: RefNo,
        new: RefNo,
        fixed: Option<&ResolvedConnectionPoint>,
    ) -> Result<Value, ProjectWriteError> {
        let project = self.project;
        if let Some(point) = fixed {
            let n = point.target.dbno();
            if ![branch.dbno(), old.dbno(), new.dbno()].contains(&n) {
                let path = project
                    .binding
                    .bound_db(n)
                    .and_then(|b| b.path.as_ref())
                    .ok_or_else(|| invalid("missing read-only fixed database"))?;
                record["read_only_fixed"] = json!({"dbno":n,"session":project.db_set.pinned_sesno(n),
                    "sha256":storage::hash(path).map_err(|e| invalid(e.to_string()))?});
            }
        }
        Ok(fixed.map(observation).unwrap_or(Value::Null))
    }

    fn verify_previous_port(
        &self,
        branch: RefNo,
        head: bool,
        old: RefNo,
        current: &ResolvedConnectionPoint,
    ) -> Result<(), ProjectWriteError> {
        let ctx = self.project;
        let previous = |id: RefNo| -> Result<_, ProjectWriteError> {
            let session = ctx
                .db_set
                .pinned_sesno(id.dbno())
                .and_then(|s| s.checked_sub(1))
                .filter(|s| *s != 0)
                .ok_or_else(|| invalid(format!("missing previous session for {id}")))?;
            let path = ctx
                .binding
                .bound_db(id.dbno())
                .and_then(|db| db.path.as_ref())
                .ok_or_else(|| invalid(format!("missing database for {id}")))?;
            Ok((path, session))
        };
        let (design, session) = previous(branch)?;
        let mut prior = ReadOnlyEngine::open_at(design, SessionSelector::Exact(session))?;
        let attlib = ctx
            .schema
            .load_attlib()
            .map_err(|e| invalid(e.to_string()))?;
        let mut templates = TemplateProvider::open(ctx.schema.template("DESI")?, None)?;
        let record = prior
            .extract_element_with_descriptors(branch, &attlib, &mut templates)
            .map_err(|e| invalid(e.to_string()))?;
        let value = |name: &str| record.find_attribute(name).and_then(|v| v.value.as_ref());
        let triple = |name: &str| match value(name) {
            Some(DescriptorValue::RealArray(v)) if v.len() == 3 => Ok([v[0], v[1], v[2]]),
            _ => Err(invalid(format!("missing previous {name} on {branch}"))),
        };
        let (pos, dir, bore, code, link) = if head {
            ("HPOS", "HDIR", "HBOR", "HCON", "HREF")
        } else {
            ("TPOS", "TDIR", "TBOR", "TCON", "TREF")
        };
        let end = ResolvedEndAttrs {
            pos_mm: triple(pos)?,
            dir: triple(dir)?,
            bore_mm: match value(bore) {
                Some(DescriptorValue::Real(v)) => *v,
                Some(DescriptorValue::Int(v)) => f64::from(*v),
                _ => return Err(invalid("missing prior bore")),
            },
            connection: match value(code) {
                Some(DescriptorValue::Word { text, .. }) => text.clone(),
                _ => None,
            },
            href_or_tref: match value(link) {
                Some(DescriptorValue::RefNo(id)) => Some(*id),
                _ => None,
            },
        };
        let frame = ctx.connection_frame(design, record.owner, SessionSelector::Exact(session))?;
        let (path, nozzle_session) = previous(old)?;
        let state = ctx.open_read_state(path, SessionSelector::Exact(nozzle_session))?;
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(rules);
        let geometry =
            BranchGeometry::new(rules, &ctx.catalogue, &composer).with_templates(state.templates());
        let original = ctx.connection_point_in(&geometry, &state, old, 1)?;
        if !end.matches_port(&frame, &original) || !end.matches_port(&frame, current) {
            return Err(invalid(format!(
                "previous branch {branch} is detached from nozzle {old} P1"
            )));
        }
        Ok(())
    }

    pub fn read(
        self,
        branch: RefNo,
        head: bool,
        old: RefNo,
        new: RefNo,
        fixed: Option<RefNo>,
    ) -> Result<Value, ProjectWriteError> {
        self.read_roles(branch, head, old, new, fixed)?.into_record()
    }

    #[doc(hidden)]
    pub fn read_roles(
        self,
        branch: RefNo,
        head: bool,
        old: RefNo,
        new: RefNo,
        fixed: Option<RefNo>,
    ) -> Result<ReconnectPortReadback, ProjectWriteError> {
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
        let old_point = project
            .evaluate_connection_point(&DesignTarget::RefNo(old), Some(1))
            .and_then(|point| {
                self.verify_previous_port(branch, head, old, &point)?;
                if point.noun != "NOZZ" {
                    return Err(invalid("old and new nozzle ports are incompatible"));
                }
                Ok(point)
            });
        let new_point = project
            .existing_end(branch, head)
            .and_then(|moved| project.checked_nozzle_endpoint(&frame, &moved, new));
        let mut envelope = self.envelope(branch, head);
        let fixed = project.existing_end(branch, !head).and_then(|still| {
            if still.href_or_tref != fixed {
                return Err(invalid("wrong fixed target"));
            }
            let point = project.check_fixed_endpoint(branch, &frame, &still)?;
            self.fixed_observation(&mut envelope, branch, old, new, point.as_ref())
        });
        let compatibility = match (&old_point, &new_point) {
            (Ok(a), Ok(b))
                if a.connection != b.connection || (a.bore_mm - b.bore_mm).abs() >= 0.001 =>
            {
                Err(invalid("old and new nozzle ports are incompatible"))
            }
            _ => Ok(()),
        };
        Ok(ReconnectPortReadback {
            envelope,
            old: old_point.map(|point| observation(&point)),
            new: new_point.map(|point| observation(&point)),
            fixed,
            compatibility,
        })
    }
}
