//! Geometry and connectivity of an equipment translation in an explicitly bound MDB.
use super::*;
use crate::spatial::aabb::{normalize, vec_add_scaled, vec_len, vec_sub};
use reconnect::{close, elbow_offsets, require_wide};
use std::collections::BTreeSet;

pub(super) struct Impact {
    pub equipment: RefNo,
    pub owner: RefNo,
    pub local: [f64; 3],
    pub world: [f64; 3],
    pub members: BTreeSet<RefNo>,
    pub subes: Vec<RefNo>,
    pub nozzles: BTreeMap<RefNo, Option<RefNo>>,
    pub ends: BTreeMap<RefNo, (RefNo, usize)>,
}

impl Impact {
    pub fn order(&self) -> Vec<u32> {
        let primary = self.equipment.dbno();
        let peers: BTreeSet<_> = self
            .ends
            .keys()
            .map(|id| id.dbno())
            .filter(|n| *n != primary)
            .collect();
        std::iter::once(primary).chain(peers).collect()
    }
}

fn frame(ctx: &ProjectContext, id: RefNo) -> Result<WorldFrame> {
    let bound = ctx
        .binding
        .bound_db(id.dbno())
        .ok_or_else(|| bad("unbound owner"))?;
    let path = bound
        .path
        .as_deref()
        .ok_or_else(|| bad("missing owner database"))?;
    let state = ctx.open_read_state(path, SessionSelector::Latest)?;
    match ChainComposer::new(RuleSet::confirmed()).world_frame(&state, id) {
        Ok(FrameOutcome::Frame(x)) => Ok(x),
        _ => Err(bad(format!("cannot resolve world frame of {id}"))),
    }
}

pub(super) fn discover(
    ctx: &ProjectContext,
    target: &DesignTarget,
    published: &Published<'_>,
) -> Result<Impact> {
    let resolved = ctx.resolve_target(target)?;
    let equipment = resolved.refno;
    ctx.validate_writable_single_extent(resolved.db)?;
    let obj = ctx.db_set.element(equipment);
    ensure(obj.element_type()? == "EQUI", "move target must be EQUI")?;
    let parent = obj.owner()?.ok_or_else(|| bad("equipment has no owner"))?;
    ensure(
        parent.element_type()? == "ZONE"
            && parent
                .member_refnos()?
                .iter()
                .filter(|&&v| v == equipment)
                .count()
                == 1,
        "inconsistent equipment owner",
    )?;
    let owner = parent.refno();
    let local = obj
        .get_position("POS")?
        .ok_or_else(|| bad("missing equipment POS"))?;
    let world = frame(ctx, owner)?.point(local);
    let mut nozzles = BTreeMap::new();
    let mut members = BTreeSet::new();
    let mut subes = Vec::new();
    let mut stack = vec![equipment];
    while let Some(id) = stack.pop() {
        ensure(
            id.dbno() == equipment.dbno() && members.insert(id),
            format!("cycle or foreign child {id}"),
        )?;
        let el = ctx.db_set.element(id);
        let noun = el.element_type()?;
        ensure(
            matches!(
                noun.as_str(),
                "EQUI"
                    | "SUBE"
                    | "NOZZ"
                    | "BOX"
                    | "CYLI"
                    | "CONE"
                    | "DISH"
                    | "SNOU"
                    | "PYRA"
                    | "CTOR"
                    | "RTOR"
                    | "NBOX"
                    | "NCYL"
                    | "NCON"
                    | "NPYR"
            ),
            format!("unqualified equipment member {id} ({noun})"),
        )?;
        ensure(
            id == equipment || noun != "EQUI",
            "nested EQUI not supported",
        )?;
        if noun == "SUBE" {
            subes.push(id);
        }
        if noun == "NOZZ" {
            ensure(el.has_attribute("CREF")?, format!("missing CREF on {id}"))?;
            nozzles.insert(id, el.get_ref("CREF")?);
        }
        for child in el.member_refnos()? {
            ensure(
                ctx.db_set
                    .element(child)
                    .owner()?
                    .is_some_and(|o| o.refno() == id),
                format!("invalid owner of {child}"),
            )?;
            stack.push(child);
        }
    }
    let mut ends = BTreeMap::new();
    let mut found = BTreeSet::new();
    use crate::write::integrity::{
        visit_connections,
        ConnectionAttribute::{Head, Tail},
    };
    ctx.visit_design_databases(published, |db, reader, templates| {
        let n = db.declared.dbno;
        let mut inbound = BTreeSet::new();
        let indexed = ["HREF", "TREF"].map(|k| reader.reference_table(db1_hash(k)).is_some());
        for (i, name) in ["HREF", "TREF"].iter().enumerate() {
            for &nozzle in nozzles.keys() {
                for id in reader.referrers_of(db1_hash(name), nozzle)? {
                    ensure(
                        inbound.insert((id, nozzle, i)),
                        "duplicate reverse reference",
                    )?;
                }
            }
        }
        // Reverse tables are stored in the referring database and can be absent.
        // Walk live BRAN headers independently, including unreciprocated links.
        let mut links = Vec::new();
        visit_connections(reader, templates, &[Head, Tail], |id, attr, nozzle| {
            if nozzles.contains_key(&nozzle) {
                links.push((id, attr, nozzle));
            }
            Ok(())
        })?;
        for (id, attr, nozzle) in links {
            let index = usize::from(attr == Tail);
            let key = attr.name();
            ensure(
                nozzles[&nozzle] == Some(id),
                format!("one-way or conflicting {id}.{key} -> {nozzle}"),
            )?;
            ensure(
                found.insert(nozzle) && ends.insert(id, (nozzle, index)).is_none(),
                format!("duplicate or both ends of {id} on moving equipment"),
            )?;
            let indexed_link = inbound.remove(&(id, nozzle, index));
            ensure(
                !indexed[index] || indexed_link,
                format!("missing reverse table link {id}.{key}"),
            )?;
            ctx.validate_writable_single_extent(db)?;
        }
        ensure(
            inbound.is_empty(),
            format!("unconfirmed reverse links in DESI {n}: {inbound:?}"),
        )?;
        Ok(())
    })?;
    for (id, back) in &nozzles {
        ensure(
            back.is_some() == found.contains(id),
            format!("unresolved CREF on nozzle {id}: {back:?}"),
        )?;
    }
    Ok(Impact {
        equipment,
        owner,
        local,
        world,
        members,
        subes,
        nozzles,
        ends,
    })
}

/// Persist the ownership edges and local frame of every member, including
/// nozzles with no CREF. Exclude only the positions explicitly moved.
fn unchanged_poses(
    ctx: &ProjectContext,
    members: impl IntoIterator<Item = RefNo>,
    moved: &BTreeSet<RefNo>,
) -> Result<Value> {
    let mut rows = Vec::new();
    for id in members {
        let el = ctx.db_set.element(id);
        let pos = if moved.contains(&id) || !el.has_attribute("POS")? {
            None
        } else {
            el.get_position("POS")?
        };
        let ori = if el.has_attribute("ORI")? {
            el.get_orientation("ORI")?
        } else {
            None
        };
        let spec = if el.has_attribute("SPRE")? {
            el.get_ref("SPRE")?
        } else {
            None
        };
        let cref = if el.has_attribute("CREF")? {
            el.get_ref("CREF")?
        } else {
            None
        };
        ensure(
            pos.into_iter().chain(ori).flatten().all(f64::is_finite),
            "invalid pose",
        )?;
        let children: Vec<_> = el
            .member_refnos()?
            .iter()
            .map(ToString::to_string)
            .collect();
        rows.push(
            json!({"refno":id.to_string(),"owner":el.owner()?.map(|o|o.refno().to_string()),
          "type":el.element_type()?,"members":children,"pos_mm":pos,"ori_deg":ori,
          "spre":spec.map(|k|k.to_string()),"cref":cref.map(|k|k.to_string())}),
        );
    }
    Ok(json!(rows))
}

fn fixed_end(end: &ResolvedEndAttrs) -> Value {
    json!({"pos_mm":end.pos_mm,"direction":end.dir,"bore_mm":end.bore_mm,
        "connection":end.connection,"peer":end.href_or_tref.map(|k|k.to_string())})
}

fn span_lengths(tubes: &[Option<pipe::Tube>]) -> Vec<Option<f64>> {
    tubes
        .iter()
        .map(|t| t.map(|q| vec_len(vec_sub(q.end, q.start))))
        .collect()
}

/// Freeze the OD from the catalogue walk and the two faces from the port solver.
/// The spatial reader walks from the tail, in the opposite order to pipe::route.
fn tube_geometry(
    ctx: &ProjectContext,
    branch: RefNo,
    members: &[RefNo],
    before: &[Option<pipe::Tube>],
    after: &[Option<pipe::Tube>],
    base: u32,
) -> Result<Value> {
    let path = ctx.binding.bound_db(branch.dbno()).and_then(|d| d.path.as_deref())
        .ok_or_else(|| bad("unbound BRAN"))?;
    let state = ctx.open_read_state(path, SessionSelector::Exact(base))?;
    let rules = crate::core_rules::RuleSet::confirmed();
    let composer = crate::spatial::aabb::ChainComposer::new(rules);
    let geometry = crate::spatial::branch::geometry::BranchGeometry::new(rules, &ctx.catalogue, &composer)
        .with_templates(state.templates());
    let segments = geometry.segments(&state, branch).map_err(bad)?;
    let mut result = Vec::new();
    for (i, (old, new)) in before.iter().zip(after).enumerate() {
        let (Some(old), Some(new)) = (old, new) else { continue };
        let owner = if i == 0 { branch } else { members[i - 1] };
        let segment = segments.iter().find(|s| s.element == owner)
            .ok_or_else(|| bad(format!("missing catalogue segment {owner}")))?;
        let spec = segment.spec.ok_or_else(|| bad(format!("unresolved tube {owner}")))?;
        let [end, start] = segment.ends_mm.ok_or_else(|| bad("missing tube faces"))?;
        let key = if i == 0 { "HSTU" } else { "LSTU" };
        ensure(segment.holds.is_ok() && spec.diameter_mm.is_finite() && spec.diameter_mm > 0.
            && ctx.db_set.element(owner).get_ref(key)? == Some(spec.spec)
            && close(old.start, start, 0.01) && close(old.end, end, 0.01),
            format!("tube {owner} disagrees with catalogue or connection points"))?;
        result.push(json!({"refno":owner.to_string(), "span":i,
            "spec":{"spec":spec.spec.to_string(), "diameter_mm":spec.diameter_mm,
                    "type_word":spec.type_word, "flags":spec.flags},
            "before_mm":[old.end, old.start], "after_mm":[new.end, new.start]}));
    }
    Ok(Value::Array(result))
}

fn branch_move(
    ctx: &ProjectContext,
    tx: &mut Transaction<'_>,
    id: RefNo,
    nozzle: RefNo,
    index: usize,
    delta: [f64; 3],
) -> Result<Value> {
    let el = ctx.db_set.element(id);
    let parent = el.owner()?.ok_or_else(|| bad("missing branch owner"))?;
    let pipe_id = parent.refno();
    ensure(
        parent.element_type()? == "PIPE"
            && parent.member_refnos()?.iter().filter(|&&v| v == id).count() == 1,
        format!("inconsistent pipe {pipe_id}"),
    )?;
    require_wide(tx, id, "moving branch")?;
    let frame = frame(ctx, pipe_id)?;
    let mut ends = [ctx.existing_end(id, true)?, ctx.existing_end(id, false)?];
    require_wide(tx, pipe_id, "pipe owner")?;
    let point = ctx.checked_nozzle_endpoint(&frame, &ends[index], nozzle)?;
    let other = &ends[1 - index];
    if let Some(fixed) = other.href_or_tref {
        let obj = ctx.db_set.element(fixed);
        ensure(
            obj.element_type()? == "NOZZ" && obj.get_ref("CREF")? == Some(id),
            format!("unconfirmed fixed end {fixed}"),
        )?;
        ctx.checked_nozzle_endpoint(&frame, other, fixed)?;
    }
    let ids = el.member_refnos()?;
    let mut ports = Vec::new();
    let mut unique = BTreeSet::new();
    for &member in &ids {
        ensure(
            unique.insert(member) && tx.owner_of(member)? == Some(id),
            format!("invalid member {member}"),
        )?;
        require_wide(tx, member, "branch member")?;
        let item = ctx.db_set.element(member);
        ports.push((member, item.get_integer("ARRI")?, item.get_integer("LEAV")?));
    }
    let route = |tx: &mut Transaction<'_>, e: &[ResolvedEndAttrs; 2]| {
        tx.inspect_pending(|state| {
            pipe::route(
                state,
                &ctx.catalogue,
                &frame,
                (&e[0], &e[1]),
                ports.iter().copied(),
            )
        })
    };
    let before = route(tx, &ends)?;
    let start = ends[index].pos_mm;
    let displacement = frame.inverse_dir(delta);
    let next = vec_add_scaled(start, displacement, 1.);
    let world = vec_add_scaled(point.world_pos_mm, delta, 1.);
    ensure(
        close(frame.point(next), world, 0.01),
        "shifted endpoint disagrees with nozzle",
    )?;
    ends[index].pos_mm = next;
    tx.set_value(
        id,
        if index == 0 { "HPOS" } else { "TPOS" },
        &DescriptorValue::RealArray(next.to_vec()),
    )?;
    let mut elbows = Vec::new();
    let mut moved = BTreeSet::new();
    let straight = route(tx, &ends);
    if !straight
        .as_ref()
        .is_ok_and(|s| pipe::same_selection(&before, s))
    {
        let mut axes =
            vec![normalize(ends[index].dir, 1e-9).ok_or_else(|| bad("zero endpoint direction"))?];
        let mut movable = Vec::new();
        for i in 0..ports.len().min(2) {
            let (member, arrive, leave) = ports[if index == 0 { i } else { ports.len() - 1 - i }];
            let part = ctx.db_set.element(member);
            if part.element_type()? != "ELBO" || part.get_ref("CREF")?.is_some() {
                break;
            }
            let port = ctx.evaluate_connection_point(
                &DesignTarget::RefNo(member),
                if index == 0 { leave } else { arrive },
            )?;
            axes.push(
                normalize(frame.inverse_dir(port.world_dir), 1e-9)
                    .ok_or_else(|| bad("invalid elbow axis"))?,
            );
            movable.push(member);
        }
        let (first, second) = elbow_offsets(displacement, &axes)?;
        for (member, shift) in movable
            .into_iter()
            .zip(std::iter::once(first).chain(second))
        {
            if vec_len(shift) < 1e-9 {
                continue;
            }
            require_wide(tx, member, "moving elbow")?;
            let old = ctx
                .db_set
                .element(member)
                .get_position("POS")?
                .ok_or_else(|| bad("missing elbow position"))?;
            let new = vec_add_scaled(old, shift, 1.);
            tx.set_value(member, "POS", &DescriptorValue::RealArray(new.to_vec()))?;
            moved.insert(member);
            elbows.push(json!({"refno":member.to_string(),"from_mm":old,"to_mm":new}));
        }
    }
    let after = route(tx, &ends)?;
    ensure(
        pipe::same_selection(&before, &after),
        "would change tube selection",
    )?;
    let mut selections = Vec::new();
    for (i, (a, b)) in before.iter().zip(&after).enumerate() {
        let (Some(a), Some(b)) = (a, b) else { continue };
        let (owner, key) = if i == 0 {
            (id, "HSTU")
        } else {
            (ids[i - 1], "LSTU")
        };
        let tube = ctx
            .db_set
            .element(owner)
            .get_ref(key)?
            .ok_or_else(|| bad(format!("no {key} at {owner}")))?;
        selections.push(json!({"span":i,"tube":tube.to_string()}));
        if close(a.start, b.start, 1e-6) && close(a.end, b.end, 1e-6) {
            continue;
        }
        let name = ctx
            .db_set
            .element(tube)
            .stored_name()?
            .ok_or_else(|| bad("unknown tube name"))?;
        ensure(
            name == "/UAC1/CPP00124:P,65" && (b.bore - 65.).abs() < 0.001,
            format!("span {i} has no qualified length rule for {name}"),
        )?;
        ensure(
            vec_len(vec_sub(b.end, b.start)) > 100.0 + 1e-6,
            format!("span {i} requires > 100 mm for {name}"),
        )?;
    }
    let dimensions = tube_geometry(ctx, id, &ids, &before, &after, tx.base_sesno())?;
    let frames = unchanged_poses(ctx, ids.iter().copied(), &moved)?;
    Ok(
        json!({"unchanged":frames,"fixed":fixed_end(&ends[1-index]),"branch":id.to_string(),"pipe":pipe_id.to_string(),"nozzle":nozzle.to_string(),
        "end":if index==0{"head"}else{"tail"},"before_mm":start,"after_mm":next,
        "world_before_mm":point.world_pos_mm,"world_after_mm":world,
        "direction":point.world_dir,"bore_mm":point.bore_mm,"connection":point.connection,
        "opposite":ends[1-index].href_or_tref.map(|r|r.to_string()),"elbows":elbows,
        "members":ids.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "tube_geometry":dimensions,"spans_before_mm":span_lengths(&before),"spans_after_mm":span_lengths(&after),"selection":selections}),
    )
}

pub(super) fn apply(
    ctx: &ProjectContext,
    impact: &Impact,
    delta: [f64; 3],
    tx: &mut Transaction<'_>,
) -> Result<Value> {
    let mut equipment = Value::Null;
    if tx.dbno() == impact.equipment.dbno() {
        let shift = frame(ctx, impact.owner)?.inverse_dir(delta);
        let to = vec_add_scaled(impact.local, shift, 1.);
        let world = vec_add_scaled(impact.world, delta, 1.);
        for &id in &impact.members {
            require_wide(tx, id, "equipment subtree")?;
        }
        tx.set_value(
            impact.equipment,
            "POS",
            &DescriptorValue::RealArray(to.to_vec()),
        )?;
        let frames = unchanged_poses(
            ctx,
            impact.members.iter().copied(),
            &BTreeSet::from([impact.equipment]),
        )?;
        equipment = json!({"unchanged":frames,"refno":impact.equipment.to_string(),"owner":impact.owner.to_string(),
            "before_mm":impact.local,"after_mm":to,"world_before_mm":impact.world,"world_after_mm":world,
            "members":impact.members.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "nozzles":impact.nozzles.iter().map(|(id,back)|json!({"refno":id.to_string(),"cref":back.map(|x|x.to_string())})).collect::<Vec<_>>()});
    }
    let mut branches = Vec::new();
    for (&id, &(nozzle, end)) in &impact.ends {
        if id.dbno() == tx.dbno() {
            branches.push(
                branch_move(ctx, tx, id, nozzle, end, delta)
                    .map_err(|e| bad(format!("branch {id} nozzle {nozzle}: {e}")))?,
            );
        }
    }
    Ok(json!({"equipment":equipment,"branches":branches}))
}

pub(super) fn validate_published(
    ctx: &ProjectContext,
    plan: &Value,
    published: &Published<'_>,
) -> Result<()> {
    let target = refno(plan, "equipment")?;
    let current = discover(ctx, &DesignTarget::RefNo(target), published)?;
    let rows = plan["databases"]
        .as_array()
        .ok_or_else(|| bad("no change set"))?;
    let eq = &rows.first().ok_or_else(|| bad("no equipment change"))?["equipment"];
    ensure(
        current.owner == refno(eq, "owner")?
            && current.equipment == refno(eq, "refno")?
            && close(current.local, vector(eq, "after_mm")?, 1e-6)
            && close(current.world, vector(eq, "world_after_mm")?, 0.01),
        "equipment readback mismatch",
    )?;
    let nozzle_list: Vec<_> = current
        .nozzles
        .iter()
        .map(|(id, back)| json!({"refno":id.to_string(),"cref":back.map(|r|r.to_string())}))
        .collect();
    ensure(
        eq["nozzles"] == json!(nozzle_list)
            && eq["members"]
                == json!(current
                    .members
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()),
        "equipment tree changed",
    )?;
    let frames = unchanged_poses(
        ctx,
        current.members.iter().copied(),
        &BTreeSet::from([target]),
    )?;
    ensure(
        persistence::compare_rows(&frames, &eq["unchanged"]),
        "equipment pose or membership mismatch",
    )?;
    let mut seen = BTreeSet::new();
    for db in rows {
        for row in db["branches"]
            .as_array()
            .ok_or_else(|| bad("missing branches"))?
        {
            let id = refno(row, "branch")?;
            let &(nozzle, index) = current
                .ends
                .get(&id)
                .ok_or_else(|| bad(format!("missing connection {id}")))?;
            let branch = ctx.db_set.element(id);
            let owner = refno(row, "pipe")?;
            ensure(
                seen.insert(id)
                    && id.dbno() == number(db, "dbno")?
                    && nozzle == refno(row, "nozzle")?
                    && row["end"] == if index == 0 { "head" } else { "tail" }
                    && branch.owner()?.is_some_and(|o| o.refno() == owner),
                format!("unexpected connection {id}"),
            )?;
            let ends = [ctx.existing_end(id, true)?, ctx.existing_end(id, false)?];
            let frame = frame(ctx, owner)?;
            let cp = ctx.checked_nozzle_endpoint(&frame, &ends[index], nozzle)?;
            ensure(
                close(ends[index].pos_mm, vector(row, "after_mm")?, 0.01)
                    && close(cp.world_pos_mm, vector(row, "world_after_mm")?, 0.01)
                    && close(cp.world_dir, vector(row, "direction")?, 1e-6)
                    && row["opposite"]
                        == json!(ends[1 - index].href_or_tref.map(|r| r.to_string())),
                "end readback mismatch",
            )?;
            let stationary = &ends[1 - index];
            ensure(
                persistence::compare_rows(&fixed_end(stationary), &row["fixed"]),
                "fixed endpoint changed",
            )?;
            if let Some(id) = stationary.href_or_tref {
                ctx.checked_nozzle_endpoint(&frame, stationary, id)?;
            }
            let members = branch.member_refnos()?;
            let mut moved = BTreeSet::new();
            ensure(
                row["members"]
                    == json!(members.iter().map(ToString::to_string).collect::<Vec<_>>()),
                "member order changed",
            )?;
            for item in row["elbows"]
                .as_array()
                .ok_or_else(|| bad("missing elbows"))?
            {
                let rid = refno(item, "refno")?;
                let pos = ctx
                    .db_set
                    .element(rid)
                    .get_position("POS")?
                    .ok_or_else(|| bad("missing elbow position"))?;
                ensure(
                    members.contains(&rid)
                        && moved.insert(rid)
                        && close(pos, vector(item, "to_mm")?, 1e-6),
                    "elbow readback mismatch",
                )?;
            }
            let frames = unchanged_poses(ctx, members.iter().copied(), &moved)?;
            ensure(
                persistence::compare_rows(&frames, &row["unchanged"]),
                "branch poses or specification changed",
            )?;
            let mut ports = Vec::new();
            for member in members {
                let part = ctx.db_set.element(member);
                ports.push((member, part.get_integer("ARRI")?, part.get_integer("LEAV")?));
            }
            let path = ctx
                .binding
                .bound_db(id.dbno())
                .and_then(|b| b.path.as_deref())
                .ok_or_else(|| bad("unbound BRAN"))?;
            let state = ctx.open_read_state(path, SessionSelector::Latest)?;
            let spans = pipe::route(
                &state,
                &ctx.catalogue,
                &frame,
                (&ends[0], &ends[1]),
                ports.iter().copied(),
            )?;
            ensure(
                persistence::compare_rows(&json!(span_lengths(&spans)), &row["spans_after_mm"]),
                "pipe geometry changed",
            )?;
            if let Some(frozen) = row.get("tube_geometry") {
                let members: Vec<_> = ports.iter().map(|port| port.0).collect();
                let actual = tube_geometry(ctx, id, &members, &spans, &spans, state.sesno())?;
                let mut expected = frozen.clone();
                for tube in expected.as_array_mut().ok_or_else(|| bad("missing tube geometry"))? {
                    tube["before_mm"] = tube["after_mm"].clone();
                }
                ensure(persistence::compare_rows(&expected, &actual), "published tube geometry changed")?;
            }
            let mut selected = Vec::new();
            for (i, span) in spans.iter().enumerate() {
                if span.is_none() {
                    continue;
                }
                let (owner, key) = if i == 0 {
                    (id, "HSTU")
                } else {
                    (ports[i - 1].0, "LSTU")
                };
                let tube = ctx
                    .db_set
                    .element(owner)
                    .get_ref(key)?
                    .ok_or_else(|| bad("missing tube selection"))?;
                selected.push(json!({"span":i,"tube":tube.to_string()}));
            }
            ensure(
                row["selection"] == json!(selected)
                    && row["connection"] == json!(cp.connection)
                    && row["bore_mm"]
                        .as_f64()
                        .is_some_and(|v| (v - cp.bore_mm).abs() < 0.001),
                "selection or bore changed",
            )?;
        }
    }
    ensure(seen.len() == current.ends.len(), "incomplete branch set")
}
