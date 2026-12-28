use super::*;
mod evidence;
mod ports;
mod previous;
mod rotation;
use crate::spatial::aabb::{cross, dot, normalize, rotate_vec, vec_add_scaled, vec_len, vec_sub};
pub use rotation::ElbowRotation;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub enum NozzleEnd {
    Head,
    Tail,
}

/// Replace one existing reciprocal NOZZ connection. Old and new are P1.
/// The previous identity is mandatory so delayed requests cannot disconnect a different nozzle.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReconnectSpec {
    pub end: NozzleEnd,
    pub expected_old: DesignTarget,
    pub new: DesignTarget,
}

#[derive(Clone, Debug)]
pub struct ReconnectChange {
    pub end: NozzleEnd,
    pub old_nozzle: RefNo,
    pub new_nozzle: RefNo,
    pub other_end: Option<RefNo>,
    pub old_position_mm: [f64; 3],
    pub new_position_mm: [f64; 3],
    pub moved_member: Option<RefNo>,
    pub member_position_mm: Option<[f64; 3]>,
    /// Second elbow from the changed end, in the same PIPE frame as the first.
    pub adjacent_move: Option<(RefNo, [f64; 3])>,
    pub rotation: Option<ElbowRotation>,
}

#[derive(Debug)]
pub struct ProjectReconnectReport {
    pub primary_dbno: u32,
    pub primary_path: PathBuf,
    pub parent_pipe: RefNo,
    pub branch: RefNo,
    pub change: ReconnectChange,
    pub primary_commit: Option<TransactionCommit>,
    pub staged_spatial: Option<SpatialReport>,
    pub peer_commits: Vec<PeerCommitRecord>,
}

pub(super) struct ReconnectDraft<'a> {
    pub(super) transaction: Transaction<'a>,
    pub(super) protection: super::outlet::ConnectionGuards,
    pub(super) primary_path: PathBuf,
    pub(super) branch: RefNo,
    pub(super) parent_pipe: RefNo,
    pub(super) change: ReconnectChange,
    pub(super) port_record: serde_json::Value,
    pub(super) peers: BTreeMap<u32, (PathBuf, Vec<RefNo>)>,
    pub(super) members: Vec<RefNo>,
}

pub(super) fn update_nozzles(tx: &mut Transaction<'_>, targets: &[RefNo], old: RefNo, branch: RefNo) -> Result<(), ProjectWriteError> {
    for &id in targets {
        require_wide(tx, id, "nozzle")?;
        let owner = if id == old { RefNo::new(0, 0) } else { branch };
        tx.set_value(id, "CREF", &DescriptorValue::RefNo(owner))?;
        tx.preserve_existing_spamap(id);
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> ProjectWriteError {
    ProjectWriteError::InvalidPipe(message.into())
}

pub(super) fn close(a: [f64; 3], b: [f64; 3], tolerance: f64) -> bool {
    vec_len(vec_sub(a, b)) < tolerance
}

// Distribute the endpoint displacement over the straight spans, starting
// at the changed nozzle. Orientations and fitting take-outs stay fixed.
// If d = a*u + b*v + c*w, the first elbow shifts by b*v + c*w,
// the second by c*w. The rest of the branch does not move.
pub(super) fn elbow_offsets(
    delta: [f64; 3],
    axes: &[[f64; 3]],
) -> Result<([f64; 3], Option<[f64; 3]>), ProjectWriteError> {
    let [u, v, ..] = axes else {
        return Err(invalid("no terminal elbow"));
    };
    let (u, v) = (*u, *v);
    let uv = dot(u, v);
    let det = 1.0 - uv * uv;
    if det <= 1e-10 {
        return Err(invalid("terminal span axes are nearly parallel"));
    }
    let b = (dot(delta, v) - uv * dot(delta, u)) / det;
    let along = vec_add_scaled([0.0; 3], v, b);
    let residual = vec_sub(delta, along);
    if vec_len(vec_add_scaled(residual, u, -dot(residual, u))) < 1e-6 {
        // Preserve exact input coordinates for a pure translation.
        return Ok((
            if close(delta, along, 1e-7) {
                delta
            } else {
                along
            },
            None,
        ));
    }
    let w = *axes
        .get(2)
        .ok_or_else(|| invalid("offset requires two free end elbows"))?;
    let normal = cross(u, v);
    let volume = dot(normal, w);
    if volume.abs() < 1e-6 {
        return Err(invalid("offset outside the plane of the available spans"));
    }
    let second = vec_add_scaled([0.; 3], w, dot(normal, delta) / volume);
    let first = vec_add_scaled(delta, u, -dot(cross(v, w), delta) / volume);
    if first.iter().chain(&second).any(|x| !x.is_finite()) {
        return Err(invalid("non-finite elbow displacement"));
    }
    Ok((first, Some(second)))
}

pub(super) fn require_wide(
    tx: &mut Transaction<'_>,
    id: RefNo,
    role: &'static str,
) -> Result<(), ProjectWriteError> {
    if tx.layout_of(id)? == StorageLayout::Compact {
        return Err(ProjectWriteError::CompactRecordUnsupported { refno: id, role });
    }
    Ok(())
}

impl ResolvedEndAttrs {
    pub(super) fn matches_port(&self, frame: &WorldFrame, point: &ResolvedConnectionPoint) -> bool {
        self.href_or_tref == Some(point.target)
            && close(frame.point(self.pos_mm), point.world_pos_mm, 0.01)
            && close(self.dir, frame.inverse_dir(point.world_dir), 1e-6)
            && point.bore_mm > 0.0
            && (self.bore_mm - point.bore_mm).abs() <= 0.001
            && point
                .connection
                .as_ref()
                .is_some_and(|s| !s.trim().is_empty())
            && self.connection == point.connection
    }
}

impl ProjectContext {
    // Subtracting two large world positions can lose significant bits. For
    // sibling nozzles with the same P1 offset, rotate the local displacement
    // once. Check it against the evaluated P points to cover variable take-outs.
    fn nozzle_displacement(
        &self,
        old: RefNo,
        new: RefNo,
        frame: &WorldFrame,
        delta: [f64; 3],
    ) -> Result<[f64; 3], ProjectWriteError> {
        if old.dbno() != new.dbno() {
            return Ok(delta);
        }
        let a = self.db_set.element(old);
        let b = self.db_set.element(new);
        let (Some(owner), Some(other)) = (a.owner()?, b.owner()?) else {
            return Ok(delta);
        };
        if owner.refno() != other.refno() {
            return Ok(delta);
        }
        let (Some(pos_a), Some(pos_b)) = (a.get_position("POS")?, b.get_position("POS")?) else {
            return Ok(delta);
        };
        let resolved = self.resolve_target(&DesignTarget::RefNo(old))?;
        let path = resolved
            .db
            .path
            .as_deref()
            .ok_or_else(|| invalid("unbound nozzle database"))?;
        let state = self.open_read_state(path, SessionSelector::Latest)?;
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(rules);
        let Ok(FrameOutcome::Frame(owner_frame)) = composer.world_frame(&state, owner.refno())
        else {
            return Ok(delta);
        };
        let local = frame.inverse_dir(rotate_vec(&owner_frame.rotation, vec_sub(pos_b, pos_a)));
        Ok(if close(local, delta, 1e-9) {
            local
        } else {
            delta
        })
    }

    pub(super) fn existing_end(
        &self,
        branch: RefNo,
        head: bool,
    ) -> Result<ResolvedEndAttrs, ProjectWriteError> {
        let (pos, dir, bore, con, reference) = if head {
            ("HPOS", "HDIR", "HBOR", "HCON", "HREF")
        } else {
            ("TPOS", "TDIR", "TBOR", "TCON", "TREF")
        };
        let el = self.db_set.element(branch);
        let missing = |name: &str| invalid(format!("missing {name} on {branch}"));
        let connection = match el.attribute(con)? {
            Some(DescriptorValue::Word { text, .. }) => text,
            _ => None,
        };
        Ok(ResolvedEndAttrs {
            pos_mm: el.get_position(pos)?.ok_or_else(|| missing(pos))?,
            dir: el.get_direction(dir)?.ok_or_else(|| missing(dir))?,
            bore_mm: el.get_double(bore)?.ok_or_else(|| missing(bore))?,
            connection,
            href_or_tref: el.get_ref(reference)?,
        })
    }

    pub(super) fn checked_nozzle_endpoint(
        &self,
        frame: &WorldFrame,
        end: &ResolvedEndAttrs,
        id: RefNo,
    ) -> Result<ResolvedConnectionPoint, ProjectWriteError> {
        let point = self.evaluate_connection_point(&DesignTarget::RefNo(id), Some(1))?;
        if point.noun != "NOZZ" || !end.matches_port(frame, &point) {
            return Err(invalid(format!("incompatible endpoint on nozzle {id}")));
        }
        Ok(point)
    }

    fn check_fixed_endpoint(
        &self,
        branch: RefNo,
        frame: &WorldFrame,
        end: &ResolvedEndAttrs,
    ) -> Result<Option<ResolvedConnectionPoint>, ProjectWriteError> {
        let Some(id) = end.href_or_tref else {
            return Ok(None);
        };
        let fixed = self.db_set.element(id);
        let noun = fixed.element_type()?;
        if !fixed.has_attribute("CREF")? || fixed.get_ref("CREF")? != Some(branch) {
            return Err(invalid(format!(
                "unchanged {noun} {id} has unexpected CREF for branch {branch}"
            )));
        }
        if noun == "NOZZ" {
            return self.checked_nozzle_endpoint(frame, end, id).map(Some);
        }
        let ports = self.fitting_outlets(id, Some(branch))?;
        let mut matches = ports.into_iter().filter(|p| end.matches_port(frame, p));
        let matched = matches.next();
        if matched.is_none() || matches.next().is_some() {
            return Err(invalid(format!("no unique matching outlet on fixed {noun} {id}")));
        }
        Ok(matched)
    }

    /// Reconnect a BRAN end without changing bore or connection type.
    /// Keep fittings fixed when possible. A changed direction rotates the
    /// terminal elbow about its inner port axis. Up to two free elbows may move.
    /// All affected sessions must still match the snapshots used to validate the route.
    pub fn reconnect_nozzle(
        &self,
        target: &DesignTarget,
        spec: &ReconnectSpec,
        config: &ProjectOpenConfig,
        request: &SessionRequest<'_>,
        dry_run: bool,
    ) -> Result<ProjectReconnectReport, ProjectWriteError> {
        self.reconnect_with_ports(target, spec, config, request, dry_run).map(|(report, _)|report)
    }

    fn check_connection_snapshot(&self, number: u32, sesno: u32) -> Result<(), ProjectWriteError> {
        if self.db_set.pinned_sesno(number) != Some(sesno) {
            return Err(invalid(format!("database {number} changed since it was opened")));
        }
        Ok(())
    }

    pub(super) fn prepare_reconnect<'a>(
        &'a self, target: &DesignTarget, spec: &ReconnectSpec, config: &ProjectOpenConfig,
        provider: &'a mut TemplateProvider, managed: Option<ConnectionScope<'_>>,
    ) -> Result<ReconnectDraft<'a>, ProjectWriteError> {
        if config.peer_policy != PeerWritePolicy::RequireBoth
            || !matches!(config.spatial, SpatialPolicy::Require)
        {
            return Err(invalid(
                "reconnection requires reciprocal writes and spatial validation",
            ));
        }
        let resolved = self.resolve_target(target)?;
        let branch = resolved.refno;
        let dbno = resolved.db.declared.dbno;
        let primary_path = self.validate_writable_single_extent(resolved.db)?;
        let el = self.db_set.element(branch);
        if el.element_type()? != "BRAN" {
            return Err(invalid("expected a BRAN target"));
        }
        let pipe = el.owner()?.ok_or_else(|| invalid("BRAN has no owner"))?;
        if pipe.element_type()? != "PIPE" || !pipe.member_refnos()?.contains(&branch) {
            return Err(invalid("inconsistent PIPE membership"));
        }
        let parent_pipe = pipe.refno();
        let head = spec.end == NozzleEnd::Head;
        let (ref_attr, pos_attr) = if head {
            ("HREF", "HPOS")
        } else {
            ("TREF", "TPOS")
        };
        let old = self.resolve_target(&spec.expected_old)?;
        let new = self.resolve_target(&spec.new)?;
        let (old_id, new_id) = (old.refno, new.refno);
        let mut ends = [
            self.existing_end(branch, true)?,
            self.existing_end(branch, false)?,
        ];
        let index = usize::from(!head);
        let other_end = ends[1 - index].href_or_tref;
        if ends[index].href_or_tref != Some(old_id)
            || old_id == new_id
            || other_end == Some(old_id)
            || other_end == Some(new_id)
        {
            return Err(invalid("stale, unchanged or shared endpoint"));
        }
        let mut writes = Participants::default();
        for (nozzle, expected) in [(&old, Some(branch)), (&new, None)] {
            let id = nozzle.refno;
            let path = self.validate_writable_single_extent(nozzle.db)?;
            let obj = self.db_set.element(id);
            if obj.element_type()? != "NOZZ"
                || !obj.has_attribute("CREF")?
                || obj.get_ref("CREF")? != expected
            {
                return Err(invalid(format!(
                    "NOZZ {id} has unexpected CREF or is occupied"
                )));
            }
            writes.add(dbno, id, nozzle.db.declared.dbno, path)?;
        }
        let Participants { local, peers } = writes;
        let protection = self.protect_connections(
            (dbno, &primary_path),
            &peers,
            [Some(old_id), Some(new_id), other_end].into_iter().flatten(),
            Some(super::outlet::ReconnectTargets {
                branch, old: old_id, fixed: other_end,
            }),
            config.peer_policy,
            managed,
        )?;
        let mut tx = self.open_transaction(
            managed.map_or(&primary_path, |scope| scope.primary),
            SessionSelector::Latest,
            provider,
            config,
        )?;
        let base = tx.base_sesno();
        self.check_connection_snapshot(dbno, base)?;
        if config.base_sesno.is_some_and(|n| n != base) {
            return Err(invalid("reconnect requires the current primary session"));
        }
        require_wide(&mut tx, branch, "branch")?;
        let frame = {
            let state = self.open_read_state(&primary_path, SessionSelector::Exact(base))?;
            let rules = RuleSet::confirmed();
            let composer = ChainComposer::new(rules);
            match composer.world_frame(&state, parent_pipe) {
                Ok(FrameOutcome::Frame(frame)) => frame,
                _ => return Err(invalid("could not resolve PIPE world frame")),
            }
        };
        let fixed_point = self.check_fixed_endpoint(branch, &frame, &ends[1 - index])?;
        let original = &ends[index];
        let from = self.checked_nozzle_endpoint(&frame, original, old_id)?;
        let to = self.evaluate_connection_point(&DesignTarget::RefNo(new_id), Some(1))?;
        if from.connection != to.connection
            || !((from.bore_mm - to.bore_mm).abs() < 0.001
                && (original.bore_mm - from.bore_mm).abs() < 0.001)
        {
            return Err(invalid(
                "incompatible existing endpoint or new nozzle bore/connection",
            ));
        }
        let old_direction = original.dir;
        let new_direction = frame.inverse_dir(to.world_dir);
        let rotate = !close(old_direction, new_direction, 1e-6);
        let old_pos = original.pos_mm;
        let new_pos = frame.inverse_point(to.world_pos_mm);
        let ids = el.member_refnos()?;
        let mut ports = Vec::with_capacity(ids.len());
        for &id in &ids {
            let part = self.db_set.element(id);
            if tx.owner_of(id)? != Some(branch) {
                return Err(invalid("inconsistent fitting owner"));
            }
            ports.push((id, part.get_integer("ARRI")?, part.get_integer("LEAV")?));
        }
        let route = |tx: &mut Transaction<'_>, values: &[ResolvedEndAttrs; 2]| {
            tx.inspect_pending(|state| {
                pipe::route(
                    state,
                    &self.catalogue,
                    &frame,
                    (&values[0], &values[1]),
                    ports.iter().copied(),
                )
            })
        };
        let spans = route(&mut tx, &ends)?;
        if rotate {
            ends[index].dir = new_direction;
            tx.set_value(
                branch,
                if head { "HDIR" } else { "TDIR" },
                &DescriptorValue::RealArray(new_direction.to_vec()),
            )?;
        }
        ends[index].pos_mm = new_pos;
        tx.set_value(branch, ref_attr, &DescriptorValue::RefNo(new_id))?;
        tx.set_value(
            branch,
            pos_attr,
            &DescriptorValue::RealArray(new_pos.to_vec()),
        )?;
        let mut change = ReconnectChange {
            end: spec.end,
            old_nozzle: old_id,
            new_nozzle: new_id,
            other_end,
            old_position_mm: old_pos,
            new_position_mm: new_pos,
            moved_member: None,
            member_position_mm: None,
            adjacent_move: None,
            rotation: None,
        };
        if rotate
            || !route(&mut tx, &ends).is_ok_and(|result| pipe::same_selection(&spans, &result))
        {
            let at = |n: usize| {
                if head {
                    ports.get(n)
                } else {
                    ports.iter().rev().nth(n)
                }
            };
            let mut axes =
                vec![normalize(ends[index].dir, 1e-9)
                    .ok_or_else(|| invalid("invalid end direction"))?];
            for n in 0..2 {
                let Some(&(id, arrive, leave)) = at(n) else {
                    break;
                };
                let part = self.db_set.element(id);
                if part.element_type()? != "ELBO" || part.get_ref("CREF")?.is_some() {
                    break;
                }
                let point = self.evaluate_connection_point(
                    &DesignTarget::RefNo(id),
                    if head { leave } else { arrive },
                )?;
                let axis = normalize(frame.inverse_dir(point.world_dir), 1e-9)
                    .ok_or_else(|| invalid("invalid internal port direction"))?;
                axes.push(axis);
            }
            let position = |n: usize| -> Result<[f64; 3], ProjectWriteError> {
                let id = at(n).ok_or_else(|| invalid("missing terminal elbow"))?.0;
                self.db_set
                    .element(id)
                    .get_position("POS")?
                    .ok_or_else(|| invalid("missing elbow position"))
            };
            let (first, second) = if rotate {
                let inner = *axes
                    .get(1)
                    .ok_or_else(|| invalid("direction change requires a free terminal elbow"))?;
                let id = at(0).ok_or_else(|| invalid("missing terminal elbow"))?.0;
                require_wide(&mut tx, id, "terminal elbow")?;
                let ori = self
                    .db_set
                    .element(id)
                    .get_orientation("ORI")?
                    .ok_or_else(|| invalid("missing elbow orientation"))?;
                let mut rotation = ElbowRotation::new(old_direction, new_direction, inner, ori)?;
                let adjacent = match axes.get(2) {
                    Some(&w) => Some((position(1)?, w)),
                    None => None,
                };
                let mut positions =
                    rotation::centres(new_pos, new_direction, inner, position(0)?, adjacent)?;
                if let Some(previous) = base.checked_sub(1).and_then(|n| {
                    self.open_read_state(&primary_path, SessionSelector::Exact(n))
                        .ok()
                }) {
                    previous::restore_precision(
                        &previous,
                        branch,
                        &ids,
                        &change,
                        &mut rotation,
                        &mut positions,
                    );
                }
                tx.set_value(
                    id,
                    "ORI",
                    &DescriptorValue::RealArray(rotation.orientation_deg.to_vec()),
                )?;
                change.rotation = Some(rotation);
                positions
            } else {
                let delta =
                    self.nozzle_displacement(old_id, new_id, &frame, vec_sub(new_pos, old_pos))?;
                let (a, b) = elbow_offsets(delta, &axes)?;
                let first = vec_add_scaled(position(0)?, a, 1.);
                let second = match b {
                    Some(v) => Some(vec_add_scaled(position(1)?, v, 1.)),
                    None => None,
                };
                (first, second)
            };
            for (n, pos) in std::iter::once(first).chain(second).enumerate() {
                let id = at(n).ok_or_else(|| invalid("missing elbow"))?.0;
                require_wide(&mut tx, id, "end elbow")?;
                tx.set_value(id, "POS", &DescriptorValue::RealArray(pos.to_vec()))?;
                if n == 0 {
                    change.moved_member = Some(id);
                    change.member_position_mm = Some(pos);
                } else {
                    change.adjacent_move = Some((id, pos));
                }
            }
            let adjusted = route(&mut tx, &ends)?;
            if !pipe::same_selection(&spans, &adjusted) {
                return Err(invalid("reconnect would alter tube selection"));
            }
            if rotate {
                rotation::check_tubes(&spans, &adjusted, |i| {
                    let (owner, attr) = if i == 0 {
                        (branch, "HSTU")
                    } else {
                        (ids[i - 1], "LSTU")
                    };
                    let tube = self
                        .db_set
                        .element(owner)
                        .get_ref(attr)?
                        .ok_or_else(|| invalid(format!("span {i}: missing {attr}")))?;
                    self.db_set
                        .element(tube)
                        .stored_name()?
                        .ok_or_else(|| invalid(format!("span {i}: unknown tube selection")))
                })?;
            }
        }
        update_nozzles(&mut tx, &local, old_id, branch)?;
        let port_record = self.port_record(branch, head, &from, &to, fixed_point.as_ref())?;
        Ok(ReconnectDraft {
            transaction: tx, protection, primary_path, branch, parent_pipe,
            change, port_record, peers, members: ids,
        })
    }

    /// Return the captured port evidence to the CLI without changing the Rust report type.
    #[doc(hidden)]
    pub fn reconnect_with_ports(
        &self,
        target: &DesignTarget,
        spec: &ReconnectSpec,
        config: &ProjectOpenConfig,
        request: &SessionRequest<'_>,
        dry_run: bool,
    ) -> Result<(ProjectReconnectReport, serde_json::Value), ProjectWriteError> {
        let template = self.schema.template("DESI")?;
        let mut provider = TemplateProvider::open(&template, None)?;
        let ReconnectDraft {
            transaction: tx, mut protection, primary_path, branch, parent_pipe,
            change, port_record, peers, members: ids,
        } = self.prepare_reconnect(target, spec, config, &mut provider, None)?;
        let dbno = tx.dbno();
        let base = tx.base_sesno();
        let mut journal = super::ProjectJournal::begin(
            self.journal_path.as_deref(),
            dry_run,
            "reconnect_nozzle",
            config.peer_policy,
            &primary_path,
            &peers,
        )?;
        if let Some(log) = &mut journal {
            let mut route = Vec::with_capacity(ids.len() + 1);
            for id in std::iter::once(branch).chain(ids.iter().copied()) {
                let object = self.db_set.element(id).extraction()?;
                route.push(ReconnectChange::stored_route_fields(&object, id == branch)
                    .map_err(ProjectWriteError::Journal)?);
            }
            log.reconnect_route = Some(serde_json::Value::Array(route));
            log.reconnect_ports = Some(port_record.clone());
        }
        let (first, _) = tx
            .stage_connection(request, &[], protection.writer(dbno)?)
            .map_err(|e| ProjectWriteError::transaction_failed(dbno, &primary_path, e))?;
        let mut staged = StagedBranch::new(dbno, branch, first);
        staged.journal = journal;
        staged.reconnect = Some(change.clone());
        if staged.primary.previous().sesno != base {
            return staged.rollback(Err(invalid("branch changed during staging")));
        }
        for (number, (path, targets)) in peers {
            let staged_peer = (|| -> Result<StagedSession, ProjectWriteError> {
                let mut provider = TemplateProvider::open(&template, None)?;
                let mut tx = self.open_transaction_with_spatial(
                    &path,
                    SessionSelector::Latest,
                    &mut provider,
                    config,
                    SpatialPolicy::Off,
                )?;
                self.check_connection_snapshot(number, tx.base_sesno())?;
                update_nozzles(&mut tx, &targets, change.old_nozzle, branch)?;
                tx.stage_connection(request, &[], protection.writer(number)?)
                    .map(|(session, _)| session)
                    .map_err(|e| ProjectWriteError::transaction_failed(number, &path, e))
            })();
            match staged_peer {
                Ok(peer) => {
                    let result = self.check_connection_snapshot(number, peer.previous().sesno);
                    staged.add_peer(number, targets, peer);
                    if let Err(e) = result {
                        return staged.rollback(Err(e));
                    }
                }
                Err(e) => return staged.rollback(Err(e)),
            }
        }
        #[cfg(all(test, windows))]
        super::connection_tests::pause("checked");
        let spatial = staged.primary.spatial().clone();
        let (primary_commit, staged_spatial, peer_commits) = if dry_run {
            staged.rollback(Ok(()))?;
            (None, Some(spatial), vec![])
        } else {
            let (report, records) = staged.commit(parent_pipe, None, None, &[])?;
            (
                Some(TransactionCommit {
                    report,
                    base_sesno: base,
                    merged_onto: None,
                    reminted: vec![],
                    retried_after_move: false,
                    spatial,
                }),
                None,
                records,
            )
        };
        Ok((ProjectReconnectReport {
            primary_dbno: dbno,
            primary_path,
            parent_pipe,
            branch,
            change,
            primary_commit,
            staged_spatial,
            peer_commits,
        }, port_record))
    }
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;

    fn outlet() -> (WorldFrame, ResolvedEndAttrs, ResolvedConnectionPoint) {
        let tee = RefNo::new(24384, 42);
        let frame = WorldFrame {
            rotation: [[0., -1., 0.], [1., 0., 0.], [0., 0., 1.]],
            origin_mm: [1000., 2000., 3000.],
        };
        let end = ResolvedEndAttrs {
            pos_mm: [50., 20., 76.],
            dir: [1., 0., 0.],
            bore_mm: 65.,
            connection: Some("BWD".into()),
            href_or_tref: Some(tee),
        };
        let point = ResolvedConnectionPoint {
            target: tee,
            dbno: 8000,
            noun: "TEE".into(),
            ppoint_number: 3,
            world_pos_mm: [980., 2050., 3076.],
            world_dir: [0., 1., 0.],
            bore_mm: 65.,
            connection: Some("BWD".into()),
        };
        (frame, end, point)
    }

    #[test]
    fn rotated_pipe_matches_the_world_port_but_not_an_axial_gap() {
        let (frame, end, mut point) = outlet();
        assert!(end.matches_port(&frame, &point));
        point.world_pos_mm[1] += 25.;
        assert!(!end.matches_port(&frame, &point));
    }

    #[test]
    fn coincident_ports_must_match_identity_direction_bore_and_connection() {
        let (frame, end, point) = outlet();
        for wrong in [
            ResolvedConnectionPoint {
                target: RefNo::new(24384, 43),
                ..point.clone()
            },
            ResolvedConnectionPoint {
                world_dir: [0., -1., 0.],
                ..point.clone()
            },
            ResolvedConnectionPoint {
                bore_mm: 80.,
                ..point.clone()
            },
            ResolvedConnectionPoint {
                connection: Some("FBD".into()),
                ..point.clone()
            },
            ResolvedConnectionPoint {
                connection: None,
                ..point
            },
        ] {
            assert!(!end.matches_port(&frame, &wrong), "{wrong:?}");
        }
    }

    #[test]
    fn two_elbows_follow_nested_rotations_and_return_to_their_origins() {
        for angle in [15_f64, 30., 45., 90.] {
            let (s, c) = angle.to_radians().sin_cos();
            let (a, b) = 25_f64.to_radians().sin_cos();
            let rotated = |[x, y, z]: [f64; 3]| {
                let (y, z) = (b * y - a * z, a * y + b * z);
                [c * x - s * y, s * x + c * y, z]
            };
            let axes = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(rotated);
            for delta in [[10., 25., -50.], [-10., -25., 50.]] {
                let (first, second) = elbow_offsets(rotated(delta), &axes).unwrap();
                assert!(close(first, rotated([0., delta[1], delta[2]]), 1e-8));
                assert!(close(second.unwrap(), rotated([0., 0., delta[2]]), 1e-8));
            }
        }
        assert!(elbow_offsets([1., 2., 3.], &[[1., 0., 0.]; 3]).is_err());
    }

    #[test]
    fn out_of_plane_offset_requires_a_second_elbow() {
        let axes = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let delta = [10., 25., -50.];
        assert!(elbow_offsets(delta, &axes[..2]).is_err());
        let (first, second) = elbow_offsets(delta, &axes).unwrap();
        assert_eq!(first, [0., 25., -50.]);
        assert_eq!(second, Some([0., 0., -50.]));
    }
}
