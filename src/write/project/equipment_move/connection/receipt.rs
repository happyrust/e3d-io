//! Decode immutable project/5 plans and cross-check the original intent,
//! publication order, participants and preview observations without any I/O
//! outside the supplied plan file.
use super::*;

pub(super) fn rows<'a>(value: &'a Value, key: &str) -> Result<&'a [Value]> {
    value[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| bad(format!("missing {key}")))
}

pub(super) fn participants(target: RefNo, impact: &Value) -> Result<Vec<u32>> {
    let primary = target.dbno();
    let pipe = refno(impact, "parent_pipe")?;
    let branches = rows(impact, "branches")?;
    let kind = string(impact, "kind")?;
    ensure(
        pipe.dbno() == primary && !branches.is_empty(),
        "invalid primary or empty branch set",
    )?;
    let mut seen = BTreeSet::from([pipe]);
    let mut peers = BTreeSet::new();
    match kind {
        "create_branch" => ensure(target == pipe && branches.len() == 1, "wrong PIPE target")?,
        "create_pipe" => ensure(seen.insert(target), "ZONE cannot be PIPE")?,
        "reconnect_nozzle" => {
            ensure(
                branches.len() == 1 && refno(&branches[0], "branch")? == target,
                "wrong reconnect target",
            )?;
            let old = refno(impact, "old_nozzle")?;
            let new = refno(impact, "new_nozzle")?;
            let head = impact["head"]
                .as_bool()
                .ok_or_else(|| bad("missing reconnect end"))?;
            let side = if head { "head" } else { "tail" };
            let fixed = if head { "tail" } else { "head" };
            let stationary = branches[0][fixed]
                .as_object()
                .map(|_| refno(&branches[0][fixed], "target"))
                .transpose()?;
            ensure(
                old != new
                    && refno(&branches[0][side], "target")? == new
                    && impact.get("fixed") == Some(&json!(stationary.map(|v| v.to_string())))
                    && !stationary.is_some_and(|r| r == old || r == new),
                "inconsistent port assignments",
            )?;
            peers.extend([old.dbno(), new.dbno()]);
        }
        _ => return Err(bad("unknown managed operation")),
    }
    for b in branches {
        let id = refno(b, "branch")?;
        ensure(
            id.dbno() == primary && seen.insert(id),
            "invalid or repeated BRAN",
        )?;
        for member in rows(b, "members")? {
            let m = match DesignTarget::parse(member.as_str().ok_or_else(|| bad("invalid member"))?)
                .map_err(bad)?
            {
                DesignTarget::RefNo(r) if r.is_valid() => r,
                _ => return Err(bad("invalid member")),
            };
            ensure(
                m.dbno() == primary && seen.insert(m),
                "foreign or repeated fitting",
            )?;
        }
        for side in ["head", "tail"] {
            let port = b.get(side).ok_or_else(|| bad("missing branch end"))?;
            if !port.is_null() && kind != "reconnect_nozzle" {
                peers.insert(refno(port, "target")?.dbno());
            }
        }
    }
    peers.remove(&primary);
    Ok(std::iter::once(primary).chain(peers).collect())
}

pub(super) fn operation(plan: &Value) -> Result<ProjectConnection> {
    let action: ProjectConnection = serde_json::from_value(plan["action"].clone()).map_err(bad)?;
    action.validate()?;
    ensure(
        plan["action"]["kind"] == plan["impact"]["kind"]
            && plan["action"] == serde_json::to_value(&action).map_err(bad)?,
        "inconsistent connection operation",
    )?;
    Ok(action)
}

pub(in crate::write::project::equipment_move) fn order(plan: &Value) -> Result<Vec<u32>> {
    let target = refno(plan, "target")?;
    let order = participants(target, &plan["impact"])?;
    let changes = rows(plan, "databases")?;
    ensure(order.len() == changes.len(), "wrong participant count")?;
    for (&dbno, row) in order.iter().zip(changes) {
        ensure(
            number(row, "dbno")? == dbno
                && number(row, "previous")?.checked_add(1) == Some(number(row, "written")?)
                && number(row, "append_pages")? > 0
                && row["spatial_changes"].is_array(),
            "invalid participant",
        )?;
    }
    Ok(order)
}

pub(in crate::write::project::equipment_move) fn load(path: &Path) -> Result<Value> {
    let bytes = fs::read(path)?;
    let expected = format!("connection-{}.json", storage::hex(&bytes));
    let plan = crate::write::parse_recovery_json(&bytes).map_err(bad)?;
    ensure(
        path.file_name() == Some(expected.as_ref())
            && plan["format"] == FORMAT
            && path
                .parent()
                .and_then(Path::file_name)
                .and_then(|n| n.to_str())
                == Some(string(&plan, "operation_id")?),
        "changed or renamed connection plan",
    )?;
    let meta = &plan["session"];
    ensure(
        session(string(meta, "user")?, string(meta, "comment")?)? == *meta
            && plan["dependencies"]["files"].is_object()
            && plan["dependencies"]["schema"].is_object()
            && plan["identities"].is_object()
            && plan["catalogue_inputs"].is_array()
            && plan["readback"].is_object(),
        "invalid connection metadata",
    )?;
    let op = operation(&plan)?;
    let expected = order(&plan)?;
    validate_receipt(&plan, &op, &expected)?;
    Ok(plan)
}

// A plan file name is a checksum, not an authorization. Reject contradictory
// receipts before opening a writer, including during read-only recovery.
pub(super) fn validate_receipt(plan: &Value, op: &ProjectConnection, order: &[u32]) -> Result<()> {
    let impact = &plan["impact"];
    let branches = rows(impact, "branches")?;
    let results = rows(&plan["readback"], "branches")?;
    let pipe = refno(impact, "parent_pipe")?;
    ensure(
        refno(&plan["readback"]["pipe"], "refno")? == pipe
            && branches.len() == results.len()
            && plan["readback"]["pipe"]["noun"] == "PIPE",
        "invalid PIPE readback",
    )?;
    let files = plan["dependencies"]["files"]
        .as_object()
        .ok_or_else(|| bad("missing inputs"))?;
    let bytes = files.values().try_fold(0u64, |sum, row| {
        sum.checked_add(
            row["bytes"]
                .as_u64()
                .ok_or_else(|| bad("missing file length"))?,
        )
        .ok_or_else(|| bad("copy length overflow"))
    })?;
    ensure(plan["copy_bytes"] == bytes, "wrong project size")?;
    for &n in order {
        string(&plan["identities"], &n.to_string())?;
    }
    for row in rows(plan, "catalogue_inputs")? {
        let rel = string(row, "relative")?;
        string(row, "file_id")?;
        ensure(
            number(row, "session")? > 0
                && string(row, "sha256")? == string(&plan["dependencies"]["files"][rel], "sha256")?,
            "catalogue is not a frozen input",
        )?;
    }
    let specs: Vec<_> = match op {
        ProjectConnection::CreatePipe { spec, additional } => {
            ensure(
                plan["readback"]["pipe"]["name"] == spec.name,
                "wrong PIPE name",
            )?;
            std::iter::once(&spec.branch).chain(additional).collect()
        }
        ProjectConnection::CreateBranch { spec } => vec![spec.as_ref()],
        ProjectConnection::ReconnectNozzle { spec } => {
            let head = spec.end == NozzleEnd::Head;
            let change = &impact["change"];
            let ports = &impact["ports"];
            let matches = |target: &DesignTarget, id| match target {
                DesignTarget::RefNo(r) => *r == id,
                DesignTarget::Name(_) => true, // re-resolved under the MDB guards
            };
            ensure(
                impact["head"] == head
                    && change["end"] == if head { "head" } else { "tail" }
                    && change["old_nozzle"] == impact["old_nozzle"]
                    && change["new_nozzle"] == impact["new_nozzle"]
                    && change["other_end"] == impact["fixed"]
                    && matches(&spec.expected_old, refno(impact, "old_nozzle")?)
                    && matches(&spec.new, refno(impact, "new_nozzle")?)
                    && ports["head"] == head
                    && ports["branch"] == plan["target"]
                    && ports["old"]["refno"] == impact["old_nozzle"]
                    && ports["new"]["refno"] == impact["new_nozzle"]
                    && ports["fixed"]["refno"] == impact["fixed"]
                    && ports == &plan["readback"]["ports"],
                "contradictory reconnect operation or ports",
            )?;
            Vec::new()
        }
    };
    ensure(
        specs.is_empty() || specs.len() == branches.len(),
        "wrong number of created branches",
    )?;
    let mut claimed = BTreeSet::new();
    for (i, (b, result)) in branches.iter().zip(results).enumerate() {
        let members = rows(b, "members")?;
        let records = rows(result, "records")?;
        ensure(
            records.len() == members.len() + 1
                && rows(result, "spans")?.len() == members.len() + 1
                && records[0]["identity"]["noun"] == "BRAN"
                && records[0]["fields"]["owner"] == impact["parent_pipe"],
            "invalid BRAN readback",
        )?;
        for (r, id) in records
            .iter()
            .zip(std::iter::once(&b["branch"]).chain(members))
        {
            ensure(
                r["identity"]["refno"] == *id && r["fields"]["refno"] == *id,
                "invalid route identity",
            )?;
        }
        for key in ["head", "tail"] {
            if !b[key].is_null() {
                ensure(
                    claimed.insert(refno(&b[key], "target")?),
                    "an outlet is used more than once",
                )?;
            }
        }
        if let Some(spec) = specs.get(i) {
            ensure(
                spec.members.len() == members.len()
                    && result["pspe"] == impact["pspe"]
                    && spec
                        .name
                        .as_ref()
                        .is_none_or(|name| records[0]["identity"]["name"] == *name),
                "unexpected created branch, spec or member count",
            )?;
            for (member, record) in spec.members.iter().zip(&records[1..]) {
                ensure(
                    record["fields"]["owner"] == b["branch"]
                        && member
                            .name
                            .as_ref()
                            .is_none_or(|name| record["identity"]["name"] == *name)
                        && db1_hash(&member.noun) == number(&record["fields"], "noun")?,
                    "unexpected member identity",
                )?;
            }
            for (end, key) in [(&spec.head, "head"), (&spec.tail, "tail")] {
                let port = &b[key];
                if let BranchEndSpec::ConnectTo { target, ppoint, .. } = end {
                    let id = refno(port, "target")?;
                    ensure(
                        !matches!(target, DesignTarget::RefNo(r) if *r != id)
                            && ppoint.is_none_or(|n| port["point"] == n),
                        "wrong outlet reference or P point",
                    )?;
                } else {
                    ensure(port.is_null(), "unexpected link on explicit end")?;
                }
            }
        }
    }
    Ok(())
}
