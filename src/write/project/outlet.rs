use super::*;

fn invalid(reason: impl Into<String>) -> ProjectWriteError {
    ProjectWriteError::InvalidPipe(reason.into())
}

impl ProjectContext {
    pub(super) fn check_incoming_endpoints(
        &self,
        targets: impl IntoIterator<Item = RefNo>,
        allowed_branch: Option<RefNo>,
    ) -> Result<(), ProjectWriteError> {
        use std::collections::BTreeSet;
        let targets: BTreeSet<_> = targets.into_iter().collect();
        if targets.is_empty() {
            return Ok(());
        }
        let mut templates = TemplateProvider::open(self.schema.template("DESI")?, None)?;
        let branches = BTreeSet::new();
        for (number, path) in self.binding.design_databases() {
            let mut db = ReadOnlyEngine::open(path)?;
            if db.descriptor().db_mark != number {
                return Err(invalid(format!("unexpected design database {number}")));
            }
            crate::write::integrity::check_incoming_connections(
                &mut db,
                &mut templates,
                &targets,
                &branches,
                allowed_branch,
            )?;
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
