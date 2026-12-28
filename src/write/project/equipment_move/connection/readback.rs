//! Independent on-disk checks, also used on the private preview databases.
use super::*;
use crate::index::SpamapEntry;
use crate::{record::element::ParsedElement, write::attr::checked_reference};

fn entries(path: &Path, sesno: u32, objects: &BTreeSet<RefNo>) -> Result<BTreeSet<SpamapEntry>> {
    let mut db = DbView::open_at(path, SessionSelector::Exact(sesno))?;
    let mut result = BTreeSet::new();
    if let SpamapRead::Table { table, .. } = read_spamap(&mut db).map_err(bad)? {
        for item in table
            .entries()
            .iter()
            .filter(|x| objects.contains(&x.refno()))
        {
            ensure(result.insert(*item), "duplicate SPAMAP entry")?;
        }
    }
    Ok(result)
}

fn spatial(path: &Path, row: &Value, objects: &BTreeSet<RefNo>) -> Result<Value> {
    let before = entries(path, number(row, "previous")?, objects)?;
    let after = entries(path, number(row, "written")?, objects)?;
    let changes: BTreeSet<_> = before
        .difference(&after)
        .map(|v| ("remove", *v))
        .chain(after.difference(&before).map(|v| ("register", *v)))
        .collect();
    let mut expected = BTreeSet::new();
    for item in rows(row, "spatial_changes")? {
        let entry = SpamapEntry {
            key: serde_json::from_value(item["key"].clone()).map_err(bad)?,
            value: serde_json::from_value(item["value"].clone()).map_err(bad)?,
        };
        ensure(
            entry.refno() == refno(item, "refno")?
                && expected.insert((string(item, "action")?, entry)),
            "invalid spatial change",
        )?;
    }
    ensure(
        expected == changes,
        "SPAMAP changes differ from stored history",
    )?;
    Ok(json!(after
        .iter()
        .map(|x| json!([x.key, x.value]))
        .collect::<Vec<_>>()))
}

fn names(ctx: &ProjectContext, id: RefNo) -> Result<Value> {
    let obj = ctx.db_set.element(id);
    Ok(json!({"refno":id.to_string(),"name":obj.stored_name()?,"noun":obj.element_type()?}))
}

pub(super) fn capture(ctx: &ProjectContext, plan: &Value) -> Result<Value> {
    let impact = &plan["impact"];
    let pipe_id = refno(impact, "parent_pipe")?;
    let pipe = ctx.db_set.element(pipe_id);
    let target = refno(plan, "target")?;
    ensure(
        pipe.element_type()? == "PIPE",
        "expected PIPE after publication",
    )?;
    let current = pipe.member_refnos()?;
    let kind = string(impact, "kind")?;
    let requested = operation(plan)?;
    let expected = rows(impact, "branches")?;
    let ids = expected
        .iter()
        .map(|b| refno(b, "branch"))
        .collect::<Result<Vec<_>>>()?;
    if kind == "create_pipe" {
        let zone = ctx.db_set.element(target);
        ensure(
            zone.element_type()? == "ZONE"
                && zone.member_refnos()?.first() == Some(&pipe_id)
                && pipe.owner()?.is_some_and(|o| o.refno() == target)
                && current.iter().rev().eq(&ids),
            "unexpected ZONE or new PIPE membership",
        )?;
    } else if kind == "create_branch" {
        ensure(
            current.first() == ids.first(),
            "created BRAN not first under PIPE",
        )?;
    }
    let path = ctx
        .binding
        .bound_db(pipe_id.dbno())
        .and_then(|d| d.path.as_deref())
        .ok_or_else(|| bad("missing primary"))?;
    let state = ctx.open_read_state(path, SessionSelector::Latest)?;
    let frame = ctx.connection_frame(path, pipe_id, SessionSelector::Latest)?;
    let mut objects = BTreeSet::new();
    let mut facts = Vec::new();
    let mut ports = Value::Null;
    if let ProjectConnection::ReconnectNozzle { spec } = &requested {
        let old = refno(impact, "old_nozzle")?;
        let new = refno(impact, "new_nozzle")?;
        ensure(
            ctx.resolve_target(&spec.expected_old)?.refno == old
                && ctx.resolve_target(&spec.new)?.refno == new,
            "nozzle names no longer resolve to the reviewed targets",
        )?;
        let fixed = if impact["fixed"].is_null() {
            None
        } else {
            Some(refno(impact, "fixed")?)
        };
        ensure(
            ctx.db_set.element(old).get_ref("CREF")?.is_none()
                && ctx.db_set.element(new).get_ref("CREF")? == Some(target),
            "old or new CREF does not match reconnect",
        )?;
        ports = ctx.read_reconnect_ports(
            target,
            impact["head"].as_bool().ok_or_else(|| bad("missing end"))?,
            old,
            new,
            fixed,
        )?;
        ensure(ports == impact["ports"], "old, new or fixed port changed")?;
    }
    for (index, (b, id)) in expected.iter().zip(ids).enumerate() {
        let br = ctx.db_set.element(id);
        ensure(
            br.element_type()? == "BRAN"
                && br.owner()?.is_some_and(|o| o.refno() == pipe_id)
                && current.iter().filter(|v| **v == id).count() == 1,
            "wrong BRAN owner or membership",
        )?;
        let members = br.member_refnos()?;
        ensure(
            b["members"] == json!(members.iter().map(ToString::to_string).collect::<Vec<_>>()),
            "fitting order changed",
        )?;
        let mut geometry = Vec::new();
        let mut fields = Vec::new();
        for r in std::iter::once(id).chain(members.iter().copied()) {
            ensure(objects.insert(r), "repeated route member")?;
            let el = ctx.db_set.element(r);
            if r != id {
                ensure(
                    el.owner()?.is_some_and(|o| o.refno() == id),
                    "fitting has wrong owner",
                )?;
                geometry.push((r, el.get_integer("ARRI")?, el.get_integer("LEAV")?));
            }
            let value = el.extraction()?;
            fields.push(json!({"identity":names(ctx,r)?,"fields":ReconnectChange::stored_route_fields(&value,r==id).map_err(bad)?}));
        }
        let spec = match &requested {
            ProjectConnection::CreateBranch { spec } => Some(spec.as_ref()),
            ProjectConnection::CreatePipe { spec, additional } => Some(if index == 0 {
                &spec.branch
            } else {
                additional
                    .get(index - 1)
                    .ok_or_else(|| bad("missing requested branch"))?
            }),
            ProjectConnection::ReconnectNozzle { .. } => None,
        };
        if let Some(spec) = spec {
            for (side, end) in [("head", &spec.head), ("tail", &spec.tail)] {
                if let BranchEndSpec::ConnectTo { target, .. } = end {
                    ensure(
                        ctx.resolve_target(target)?.refno == refno(&b[side], "target")?,
                        "outlet name no longer resolves to the reviewed target",
                    )?;
                }
            }
        }
        let ends = [ctx.existing_end(id, true)?, ctx.existing_end(id, false)?];
        for (key, end) in ["head", "tail"].into_iter().zip(&ends) {
            let port = &b[key];
            if port.is_null() {
                ensure(end.href_or_tref.is_none(), "unrequested connection")?;
            } else {
                let peer = refno(port, "target")?;
                ensure(
                    end.href_or_tref == Some(peer)
                        && ctx.db_set.element(peer).get_ref("CREF")? == Some(id),
                    "missing reciprocal connection",
                )?;
                let n = number(port, "point")?.try_into().map_err(bad)?;
                let actual = ctx.branch_connection(&DesignTarget::RefNo(peer), n)?;
                ensure(
                    end.matches_port(&frame, &actual) && point(&actual) == *port,
                    "BRAN and P point do not coincide",
                )?;
            }
        }
        let spans = pipe::route(
            &state,
            &ctx.catalogue,
            &frame,
            (&ends[0], &ends[1]),
            geometry.into_iter(),
        )?;
        let spans: Vec<_> = spans
            .iter()
            .map(|s| {
                s.map(|t| {
                    json!({"bore":t.bore.to_string(),
            "start":t.start.map(|v|v.to_string()),"end":t.end.map(|v|v.to_string())})
                })
            })
            .collect();
        facts.push(json!({"records":fields,"spans":spans,"pspe":br.get_ref("PSPE")?.map(|r|r.to_string())}));
    }
    let changes = rows(plan, "databases")?;
    let primary = changes
        .first()
        .ok_or_else(|| bad("empty connection write"))?;
    Ok(
        json!({"pipe":names(ctx,pipe_id)?,"branches":facts,"ports":ports,
              "spatial":spatial(path,primary,&objects)?}),
    )
}

pub(in crate::write::project::equipment_move) fn check_old(
    plan: &Value,
    dir: &Path,
    schema: &Path,
) -> Result<()> {
    let impact = &plan["impact"];
    let target = refno(plan, "target")?;
    let mut inputs = BTreeMap::new();
    for n in order(plan)? {
        inputs.insert(n, ReadOnlyEngine::open(dir.join(format!("backup-{n}.db")))?);
    }
    let mut load = |id: RefNo| -> Result<ParsedElement> {
        let db = inputs
            .get_mut(&id.dbno())
            .ok_or_else(|| bad("missing participant"))?;
        let record = db
            .find_element(id)?
            .ok_or_else(|| bad("missing object in backup"))?;
        ParsedElement::parse_as(&record.raw_bytes, db.text_format()).map_err(bad)
    };
    let object = load(target)?;
    let mut provider = TemplateProvider::open(schema.join("binaries/desvir.dat"), None)?;
    let mut link = |id: RefNo, attr: &str| -> Result<Option<RefNo>> {
        let record = load(id)?;
        let template = provider
            .template_for(record.noun_hash)?
            .ok_or_else(|| bad("missing link descriptor"))?;
        checked_reference(&record, template, db1_hash(attr)).map_err(bad)
    };
    let kind = string(impact, "kind")?;
    if kind == "reconnect_nozzle" {
        let old = refno(impact, "old_nozzle")?;
        let new = refno(impact, "new_nozzle")?;
        let (side, other) = if impact["head"] == true {
            ("HREF", "TREF")
        } else {
            ("TREF", "HREF")
        };
        let fixed = link(target, other)?;
        ensure(
            impact["fixed"] == json!(fixed.map(|id| id.to_string())),
            "backup fixed endpoint changed",
        )?;
        let participants = order(plan)?;
        if let Some(id) = fixed.filter(|id| participants.contains(&id.dbno())) {
            ensure(link(id, "CREF")? == Some(target), "wrong fixed backup CREF")?;
        }
        ensure(
            object.noun_hash == db1_hash("BRAN")
                && object.owner == refno(impact, "parent_pipe")?
                && link(target, side)? == Some(old)
                && link(old, "CREF")? == Some(target)
                && link(new, "CREF")?.is_none(),
            "wrong backup reconnect references",
        )?;
        let pack = SchemaPack::open(schema)?;
        let attlib = pack.load_attlib().map_err(bad)?;
        let engine = inputs
            .get_mut(&target.dbno())
            .ok_or_else(|| bad("missing primary backup"))?;
        let mut before = Vec::new();
        let members = rows(&impact["branches"][0], "members")?;
        for id in
            std::iter::once(Ok(target)).chain(members.iter().map(|m| refno(&json!({"id":m}), "id")))
        {
            let id = id?;
            let el = engine
                .extract_element_with_descriptors(id, &attlib, &mut provider)
                .map_err(bad)?;
            before.push(ReconnectChange::stored_route_fields(&el, id == target).map_err(bad)?);
        }
        ensure(
            impact["route_before"] == json!(before),
            "wrong backup route",
        )?;
    } else {
        ensure(
            object.noun_hash
                == db1_hash(if kind == "create_pipe" {
                    "ZONE"
                } else {
                    "PIPE"
                }),
            "wrong original connection target",
        )?;
        let mut new = HashSet::new();
        for b in rows(impact, "branches")? {
            for member in rows(b, "members")? {
                new.insert(member);
            }
        }
        for b in rows(impact, "branches")? {
            for key in ["head", "tail"] {
                if !b[key].is_null() && !new.contains(&b[key]["target"]) {
                    ensure(
                        link(refno(&b[key], "target")?, "CREF")?.is_none(),
                        "occupied original connection",
                    )?;
                }
            }
        }
    }
    Ok(())
}
