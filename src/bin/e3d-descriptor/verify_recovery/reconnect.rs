mod checks;
mod spatial;
pub(super) use checks::Checks;

use super::*;
use e3d_io::write::ReconnectChange;
use report::{list, number, string};
use std::collections::BTreeSet;

fn id(data: &Value, key: &str) -> Result<RefNo, String> {
    let id = parse_refno(string(data, key)?)?;
    if !id.is_valid() {
        return Err(format!("invalid {key}"));
    }
    Ok(id)
}
fn optional(data: &Value, key: &str) -> Result<Option<RefNo>, String> {
    match data.get(key) {
        Some(Value::Null) => Ok(None),
        Some(_) => id(data, key).map(Some),
        None => Err(format!("missing {key}")),
    }
}
fn position(data: &Value, key: &str) -> Result<[f64; 3], String> {
    serde_json::from_value(data[key].clone()).map_err(|_| format!("invalid {key}"))
}
fn actual_position(element: &ElementExtraction, key: &str) -> Result<[f64; 3], String> {
    match element.find_attribute(key).and_then(|a| a.value.as_ref()) {
        Some(DescriptorValue::RealArray(v)) if v.len() == 3 => Ok([v[0], v[1], v[2]]),
        _ => Err(format!("invalid {key} on {}", element.refno)),
    }
}
fn matches_pos(a: [f64; 3], b: [f64; 3]) -> bool {
    a.into_iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

// Use the same Euclidean tolerance as the writer in the PIPE frame.
fn matches_dir(a: [f64; 3], b: [f64; 3]) -> bool {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f64>()
        .sqrt()
        < 1e-6
}

struct Rotation {
    old_dir: [f64; 3],
    new_dir: [f64; 3],
    old_ori: [f64; 3],
    new_ori: [f64; 3],
}
/// The changed end, the original nozzle and its replacement have the same
/// meaning in both recovery formats.
pub(super) struct Roles {
    head: bool,
    old: RefNo,
    new: RefNo,
    other: Option<RefNo>,
}

impl Roles {
    fn new(head: bool, old: RefNo, new: RefNo, other: Option<RefNo>) -> Result<Self, String> {
        if old == new || other == Some(old) || other == Some(new) {
            return Err("invalid nozzle identities".into());
        }
        Ok(Self {
            head,
            old,
            new,
            other,
        })
    }

    pub(super) fn from_links(
        branch: RefNo,
        href: Option<RefNo>,
        tref: Option<RefNo>,
        reverse: &std::collections::BTreeMap<RefNo, Option<RefNo>>,
    ) -> Result<Self, String> {
        if reverse.len() != 2 {
            return Err("expected old and new nozzle CREFs".into());
        }
        let old = reverse
            .iter()
            .find_map(|(&id, t)| t.is_none().then_some(id))
            .ok_or("missing old nozzle")?;
        let new = reverse
            .iter()
            .find_map(|(&id, t)| (*t == Some(branch)).then_some(id))
            .ok_or("missing new nozzle")?;
        let head = href == Some(new);
        if !head && tref != Some(new) {
            return Err("new nozzle is not a branch endpoint".into());
        }
        Self::new(head, old, new, if head { tref } else { href })
    }

    pub(super) fn before(&self, key: &str) -> Option<RefNo> {
        if (key == "HREF") == self.head {
            Some(self.old)
        } else {
            self.other
        }
    }

    pub(super) fn check_fixed_branch(
        &self,
        before: &ElementExtraction,
        after: &ElementExtraction,
    ) -> Result<(), String> {
        let fields = if self.head {
            ["TPOS", "TDIR", "TBOR", "TCON"]
        } else {
            ["HPOS", "HDIR", "HBOR", "HCON"]
        };
        for field in fields {
            let old = before.find_attribute(field).and_then(|a| a.value.as_ref());
            let new = after.find_attribute(field).and_then(|a| a.value.as_ref());
            if old != new || (old.is_none() && !field.ends_with("CON")) {
                return Err(format!("fixed branch endpoint changed or missing {field}"));
            }
        }
        Ok(())
    }

    pub(super) fn fixed_target(&self) -> Option<RefNo> {
        self.other
    }

    pub(super) fn check_fixed_target(
        &self,
        branch: RefNo,
        before: &ElementExtraction,
        after: &ElementExtraction,
    ) -> Result<(), String> {
        if Some(before.refno) != self.other
            || before.refno != after.refno
            || before.noun_hash != after.noun_hash
            || before.owner != after.owner
            || reference(before, "CREF")? != Some(branch)
            || reference(after, "CREF")? != Some(branch)
        {
            return Err(format!(
                "incorrect fixed endpoint CREF for {}",
                before.refno
            ));
        }
        Ok(())
    }

    pub(super) fn fixed_confirmed(&self, target: Option<bool>) -> bool {
        self.other.is_none() || target == Some(true)
    }

    pub(super) fn fixed_evidence(&self, branch_ok: bool, target_ok: Option<bool>) -> Value {
        let reverse = match (self.other, target_ok) {
            (None, _) => "not_applicable",
            (Some(_), None) => "not_recorded",
            (Some(_), Some(true)) => "matched",
            (Some(_), Some(false)) => "unconfirmed",
        };
        json!({
            "end": if self.head { "tail" } else { "head" },
            "target": self.other.map(|id| id.to_string()),
            "branch_attributes": if branch_ok { "unchanged" } else { "unconfirmed" },
            "reverse_reference": reverse,
            "port_geometry": if self.other.is_some() { "not_recorded" } else { "not_applicable" }
        })
    }

    pub(super) fn original_cref(&self, id: RefNo, branch: RefNo) -> Option<RefNo> {
        (id == self.old).then_some(branch)
    }
}

enum SpatialProof<'a> {
    Report(&'a Value),
    Journal(&'a Value),
}

struct Change {
    branch: RefNo,
    pipe: RefNo,
    roles: Roles,
    old_pos: [f64; 3],
    new_pos: [f64; 3],
    moved: Option<(RefNo, [f64; 3])>,
    adjacent: Option<(RefNo, [f64; 3])>,
    rotation: Option<Rotation>,
}

impl Change {
    fn parse(d: &Value) -> Result<Self, String> {
        let branch = id(d, "branch")?;
        let pipe = id(d, "parent_pipe")?;
        let old = id(d, "old_nozzle")?;
        let new = id(d, "new_nozzle")?;
        let other = optional(d, "other_end")?;
        let head = match string(d, "end")? {
            "head" => true,
            "tail" => false,
            _ => return Err("invalid end".into()),
        };
        let moved = match optional(d, "moved_member")? {
            Some(m) if m.dbno() == branch.dbno() => Some((m, position(d, "member_position_mm")?)),
            None if d.get("member_position_mm") == Some(&Value::Null) => None,
            _ => return Err("inconsistent moved elbow evidence".into()),
        };
        let adjacent = match d.get("adjacent_move") {
            None | Some(Value::Null) => None,
            Some(item) if moved.is_some() => {
                Some((id(item, "refno")?, position(item, "position_mm")?))
            }
            _ => return Err("a second elbow requires the terminal move".into()),
        };
        let rotation = match d.get("rotation") {
            None | Some(Value::Null) => None,
            Some(r) if moved.is_some() => Some(Rotation {
                old_dir: position(r, "old_direction")?,
                new_dir: position(r, "new_direction")?,
                old_ori: position(r, "old_orientation_deg")?,
                new_ori: position(r, "orientation_deg")?,
            }),
            _ => return Err("rotation requires terminal elbow".into()),
        };
        let roles = Roles::new(head, old, new, other)?;
        if pipe.dbno() != branch.dbno() || branch.dbno() != number(d, "primary_dbno")? {
            return Err("invalid nozzle or branch identities".into());
        }
        Ok(Self {
            branch,
            pipe,
            roles,
            moved,
            adjacent,
            rotation,
            old_pos: position(d, "old_position_mm")?,
            new_pos: position(d, "new_position_mm")?,
        })
    }

    fn inspect(
        &self,
        reader: &mut Reader,
        info: &Database<'_>,
        row: &mut Value,
        report: Option<&Value>,
        checks: &mut Checks,
    ) -> Result<(), String> {
        if info.appended_sha256.is_none() {
            return Err("missing staged digest".into());
        }
        let mut db = reader.database(info, row)?;
        if row["session_status"] != "matched" || row["content_status"] != "matched" {
            return Err("expected session and appended data not confirmed".into());
        }
        let previous = db.previous.as_ref().ok_or("missing prior session")?;
        if let Some(report) = report {
            checks.note(
                "history",
                report::check_history(&report["commit"], db.engine.session(), previous),
            );
        }
        self.readback(
            &mut db,
            info.dbno,
            row,
            &reader.attlib,
            &mut reader.templates,
            report.map(SpatialProof::Report),
            checks,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn readback(
        &self,
        db: &mut super::InspectedDatabase,
        dbno: u32,
        row: &mut Value,
        attlib: &crate::AttlibData,
        templates: &mut crate::TemplateProvider,
        spatial_proof: Option<SpatialProof<'_>>,
        checks: &mut Checks,
    ) -> Result<(), String> {
        let previous = db.previous.clone().ok_or("missing prior session")?;
        let mut prior = ReadOnlyEngine::open_at(
            string(row, "path")?,
            e3d_io::session::SessionSelector::Exact(previous.sesno),
        )
        .map_err(|e| e.to_string())?;
        if prior.session().page != previous.page {
            return Err("incorrect prior session".into());
        }
        let mut extract = |engine: &mut ReadOnlyEngine, r: RefNo| {
            engine
                .extract_element_with_descriptors(r, attlib, templates)
                .map_err(|e| e.to_string())
        };
        if dbno == self.branch.dbno() {
            let before = extract(&mut prior, self.branch)?;
            let after = extract(&mut db.engine, self.branch)?;
            let (changed, other, pos) = if self.roles.head {
                ("HREF", "TREF", "HPOS")
            } else {
                ("TREF", "HREF", "TPOS")
            };
            row["actual_parent_pipe"] = json!(after.owner.to_string());
            row["href"] = json!(reference(&after, "HREF")?.map(|r| r.to_string()));
            row["tref"] = json!(reference(&after, "TREF")?.map(|r| r.to_string()));
            let p = db.element(self.pipe)?;
            let b = db.element(self.branch)?;
            let old_branch = prior
                .find_element(self.branch)
                .map_err(|e| e.to_string())?
                .ok_or("missing prior BRAN")?;
            let old_branch = ParsedElement::parse_as(&old_branch.raw_bytes, prior.text_format())?;
            let identity_ok = p.noun_hash == db1_hash("PIPE")
                && p.members.contains(&self.branch)
                && b.members == old_branch.members
                && before.noun_hash == db1_hash("BRAN")
                && after.noun_hash == before.noun_hash
                && before.owner == self.pipe
                && after.owner == self.pipe
                && db.written_in_session(self.branch)? == Some(true);
            let links = (|| -> Result<(), String> {
                if !identity_ok
                    || reference(&before, changed)? != self.roles.before(changed)
                    || reference(&after, changed)? != Some(self.roles.new)
                    || reference(&before, other)? != self.roles.before(other)
                    || reference(&after, other)? != self.roles.other
                {
                    return Err(format!("branch reference mismatch for {}", self.branch));
                }
                Ok(())
            })();
            checks.references = checks.note("references", links);
            checks.fixed = checks.note("fixed_end", self.roles.check_fixed_branch(&before, &after));
            let dir = if self.roles.head { "HDIR" } else { "TDIR" };
            let history = (|| -> Result<(), String> {
                if !identity_ok {
                    return Err("branch identity or membership differs from history".into());
                }
                let mut baseline = Vec::with_capacity(b.members.len() + 1);
                let mut stored = ReconnectChange::stored_route_fields(&before, true)?;
                let current = ReconnectChange::stored_route_fields(&after, true)?;
                baseline.push(stored.clone());
                stored[pos] = current[pos].clone();
                stored[dir] = current[dir].clone();
                if stored != current {
                    return Err("changed branch bore, connection or tube specification".into());
                }
                for &member in &b.members {
                    let old = extract(&mut prior, member)?;
                    let new = extract(&mut db.engine, member)?;
                    let mut expected = ReconnectChange::stored_route_fields(&old, false)?;
                    let actual = ReconnectChange::stored_route_fields(&new, false)?;
                    baseline.push(expected.clone());
                    if [self.moved, self.adjacent]
                        .into_iter()
                        .flatten()
                        .any(|(id, _)| id == member)
                    {
                        expected["POS"] = actual["POS"].clone();
                    }
                    if self.rotation.is_some() && self.moved.is_some_and(|(id, _)| id == member) {
                        expected["ORI"] = actual["ORI"].clone();
                    }
                    if old.owner != self.branch || expected != actual {
                        return Err(format!(
                            "member pose, ports or specification changed for {member}"
                        ));
                    }
                }
                if let Some(SpatialProof::Journal(proof)) = &spatial_proof {
                    if proof["route_before"] != Value::Array(baseline) {
                        return Err("staged route differs from the previous session".into());
                    }
                }
                Ok(())
            })();
            checks.history = checks.note("history", history)
                && !checks.errors.iter().any(|e| e["check"] == "history");
            if checks.history {
                row["route_history"] = json!("matched");
            }
            let geometry = (|| -> Result<(), String> {
                if !identity_ok
                    || !matches_pos(actual_position(&before, pos)?, self.old_pos)
                    || !matches_pos(actual_position(&after, pos)?, self.new_pos)
                {
                    return Err(format!("branch endpoint mismatch for {}", self.branch));
                }
                let was = actual_position(&before, dir)?;
                let now = actual_position(&after, dir)?;
                if let Some(r) = &self.rotation {
                    if !matches_dir(was, r.old_dir)
                        || !matches_dir(now, r.new_dir)
                        || matches_dir(was, now)
                    {
                        return Err("wrong changed nozzle direction".into());
                    }
                } else if !matches_dir(was, now) {
                    return Err("unreported nozzle direction change".into());
                }
                for (n, movement) in [self.moved, self.adjacent].into_iter().enumerate() {
                    let actual = if self.roles.head {
                        b.members.get(n)
                    } else {
                        b.members.iter().rev().nth(n)
                    }
                    .copied();
                    let Some(member) = actual else {
                        if movement.is_some() {
                            return Err("missing end elbow".into());
                        }
                        continue;
                    };
                    if movement.is_none() && db.written_in_session(member)? != Some(true) {
                        continue;
                    }
                    let old = extract(&mut prior, member)?;
                    let new = extract(&mut db.engine, member)?;
                    let Some((id, expected)) = movement else {
                        if old.find_attribute("ORI").map(|a| &a.value)
                            != new.find_attribute("ORI").map(|a| &a.value)
                            || old.find_attribute("POS").map(|a| &a.value)
                                != new.find_attribute("POS").map(|a| &a.value)
                        {
                            return Err("unreported elbow movement".into());
                        }
                        continue;
                    };
                    if id != member
                        || db.written_in_session(member)? != Some(true)
                        || old.noun_hash != db1_hash("ELBO")
                        || new.noun_hash != old.noun_hash
                        || old.owner != self.branch
                        || new.owner != self.branch
                        || !matches_pos(actual_position(&new, "POS")?, expected)
                    {
                        return Err("wrong elbow, position or orientation".into());
                    }
                    let origin = actual_position(&old, "POS")?;
                    if let Some(turn) = self.rotation.as_ref().filter(|_| n == 0) {
                        let old_ori = actual_position(&old, "ORI")?;
                        let new_ori = actual_position(&new, "ORI")?;
                        if !matches_pos(old_ori, turn.old_ori)
                            || !matches_pos(new_ori, turn.new_ori)
                            || matches_pos(old_ori, new_ori)
                        {
                            return Err("incorrect terminal elbow rotation".into());
                        }
                        let offset: [f64; 3] =
                            std::array::from_fn(|i| expected[i] - self.new_pos[i]);
                        let span: f64 = now.iter().zip(offset).map(|(a, b)| a * b).sum();
                        if span <= 0.0
                            || !offset
                                .iter()
                                .zip(now)
                                .all(|(a, b)| (*a - b * span).abs() < 0.01)
                        {
                            return Err("new nozzle is not aligned with the elbow".into());
                        }
                        row["rotation"] = json!({
                            "old_direction": was, "new_direction": now,
                            "old_orientation_deg": old_ori, "orientation_deg": new_ori
                        });
                        row["moved_member"] = json!(member.to_string());
                        continue;
                    }
                    if old.find_attribute("ORI").map(|a| &a.value)
                        != new.find_attribute("ORI").map(|a| &a.value)
                    {
                        return Err("unexpected elbow rotation".into());
                    }
                    if n == 0 {
                        // A change in the length of the terminal tube can only
                        // contribute displacement along the branch end direction.
                        let axis = actual_position(
                            &before,
                            if self.roles.head { "HDIR" } else { "TDIR" },
                        )?;
                        let residual: [f64; 3] = std::array::from_fn(|i| {
                            self.new_pos[i] - self.old_pos[i] - (expected[i] - origin[i])
                        });
                        let axial: f64 = axis.iter().zip(residual).map(|(a, d)| a * d).sum();
                        if !matches_pos(residual, axis.map(|a| a * axial)) {
                            return Err("terminal displacement mismatch".into());
                        }
                        row["moved_member"] = json!(member.to_string());
                    } else {
                        row["adjacent_move"] =
                            json!({"refno":member.to_string(),"position_mm":expected});
                    }
                }
                Ok(())
            })();
            checks.geometry = checks.note("geometry", geometry) && checks.fixed;
            row["written_in_session"] = json!(identity_ok);
            if let Some(proof) = spatial_proof {
                let spatial = (|| -> Result<(), String> {
                    let count = match proof {
                        SpatialProof::Report(report) => spatial::verify(
                            report,
                            string(row, "path")?,
                            prior.session(),
                            db.engine.session(),
                            self.branch,
                            &b.members,
                        )?,
                        SpatialProof::Journal(proof) => spatial::verify_journal(
                            &proof["spatial_changes"],
                            string(row, "path")?,
                            prior.session(),
                            db.engine.session(),
                            self.branch,
                            &b.members,
                        )?,
                    };
                    row["spatial_changes"] = json!(count);
                    checks.spatial = Some(count);
                    Ok(())
                })();
                checks.note("spatial", spatial);
            }
        }
        if let Some(id) = self.roles.other.filter(|id| id.dbno() == dbno) {
            let before = extract(&mut prior, id)?;
            let after = extract(&mut db.engine, id)?;
            let link = self.roles.check_fixed_target(self.branch, &before, &after);
            row["fixed_reference"] = json!(link.is_ok());
            link?;
        }
        let mut targets = vec![];
        for nozzle in [self.roles.old, self.roles.new]
            .into_iter()
            .filter(|r| r.dbno() == dbno)
        {
            let previous = extract(&mut prior, nozzle)?;
            let current = extract(&mut db.engine, nozzle)?;
            let was = reference(&previous, "CREF")?;
            let now = reference(&current, "CREF")?;
            let expected = (nozzle == self.roles.new).then_some(self.branch);
            if previous.noun_hash != db1_hash("NOZZ")
                || current.noun_hash != previous.noun_hash
                || current.owner != previous.owner
                || was != self.roles.original_cref(nozzle, self.branch)
                || now != expected
                || db.written_in_session(nozzle)? != Some(true)
            {
                return Err(format!("incorrect CREF transition for {nozzle}"));
            }
            targets.push(json!({"target":nozzle.to_string(),"previous_cref":was.map(|r|r.to_string()),"actual_cref":now.map(|r|r.to_string()),"status":"matched"}));
        }
        row["targets"] = json!(targets);
        row["references_checked"] = json!(dbno != self.branch.dbno() || checks.references);
        if dbno == self.branch.dbno() {
            checks.outcome()?;
        }
        Ok(())
    }
}

fn decode_coordinates(value: &mut Value) -> Result<(), String> {
    match value {
        Value::Array(vector) => {
            if vector.len() != 3 {
                return Err("invalid coordinate vector in reconnect journal".into());
            }
            for item in vector {
                let text = item.as_str().ok_or("missing reconnect coordinate")?;
                let x: f64 = text.parse().map_err(|_| "invalid reconnect coordinate")?;
                if !x.is_finite() || x.to_string() != text {
                    return Err("invalid reconnect coordinate".into());
                }
                *item = json!(x);
            }
        }
        Value::Object(fields) => {
            for item in fields.values_mut() {
                decode_coordinates(item)?;
            }
        }
        _ => (),
    }
    Ok(())
}

pub(super) fn inspect_journal(
    staged: &Value,
    roles: &Roles,
    primary: &mut super::InspectedDatabase,
    path: &std::path::Path,
    attlib: &crate::AttlibData,
    templates: &mut crate::TemplateProvider,
    checks: &mut Checks,
) -> Result<(), String> {
    let proof = &staged["reconnect"];
    if !matches!(
        proof["format"].as_str(),
        Some("reconnect/1" | "reconnect/2")
    ) {
        return Err("missing reconnect evidence".into());
    }
    let mut fields = proof["change"].clone();
    decode_coordinates(&mut fields)?;
    if !fields.is_object() {
        return Err("missing reconnect fields".into());
    }
    let branch = id(staged, "branch")?;
    fields["primary_dbno"] = json!(branch.dbno());
    fields["branch"] = staged["branch"].clone();
    fields["parent_pipe"] = staged["parent_pipe"].clone();
    let change = Change::parse(&fields)?;
    if change.roles.head != roles.head
        || change.roles.old != roles.old
        || change.roles.new != roles.new
        || change.roles.other != roles.other
    {
        return Err("reconnect geometry conflicts with staged references".into());
    }
    let mut row = json!({"path":path});
    change.readback(
        primary,
        branch.dbno(),
        &mut row,
        attlib,
        templates,
        Some(SpatialProof::Journal(proof)),
        checks,
    )
}

pub(super) fn inspect(
    reader: &mut Reader,
    report: &Value,
    failures: Vec<Value>,
    root: &Path,
    schema: &Path,
) -> Result<Value, String> {
    if report["dry_run"] != false
        || report["peer_policy"] != "require-both"
        || report["kind"] != "reconnect_nozzle"
    {
        return Err("expected a reciprocal reconnect report".into());
    }
    let mut peers = vec![];
    let (data, kind, sesno, complete) = if let Some(d) = report.get("recovery") {
        if d["operation"] != "reconnect_nozzle"
            || !report["error"]["message"].is_string()
            || !report["commit"].is_null()
        {
            return Err("inconsistent reconnect recovery report".into());
        }
        let kind = report::recovery_peers(d, &mut peers)?;
        (d, kind, number(d, "primary_sesno")?, None)
    } else {
        if report.get("error") != Some(&Value::Null) {
            return Err("error without recovery".into());
        }
        for item in list(report, "peer_commits")? {
            peers.push(report::peer(item, "committed")?);
        }
        let c = &report["commit"];
        (
            report,
            "reconnect_nozzle",
            number(&c["written"], "sesno")?,
            Some(report),
        )
    };
    if !list(data, "one_way_notices")?.is_empty() {
        return Err("one-way reconnection is unsupported".into());
    }
    let change = Change::parse(data)?;
    let primary = Database {
        dbno: change.branch.dbno(),
        path: string(data, "primary_path")?,
        sesno,
        previous_sesno: None,
        appended_sha256: report::digest(data, "primary_appended_sha256")?,
    };
    let mut required: BTreeSet<_> = [change.roles.old, change.roles.new]
        .into_iter()
        .filter(|r| r.dbno() != primary.dbno)
        .collect();
    let mut last = 0;
    for p in &peers {
        if p.database.dbno <= last
            || !p.targets.iter().all(|t| required.remove(t))
            || (p.phase == "committed"
                && p.database.previous_sesno != p.database.sesno.checked_sub(1))
        {
            return Err("invalid reconnect peer evidence".into());
        }
        last = p.database.dbno;
    }
    if !required.is_empty() {
        return Err("missing reconnect peers".into());
    }
    let mut checks = Checks::default();
    let mut inspect = |d: &Database<'_>, phase: &str, c: Option<&Value>| {
        let mut row = json!({"dbno":d.dbno,"expected_sesno":d.sesno,"phase":phase});
        if let Err(reason) = change.inspect(reader, d, &mut row, c, &mut checks) {
            row["status"] = json!("indeterminate");
            row["reason"] = json!(reason);
        } else {
            row["status"] = json!("matched");
        }
        row
    };
    let primary = inspect(&primary, "primary", complete);
    let rows: Vec<_> = peers
        .iter()
        .map(|p| inspect(&p.database, p.phase, None))
        .collect();
    let confirmed = kind != "journal_confirmation_uncertain";
    let ok = confirmed && failures.is_empty()
        && primary["status"] == "matched"
        && rows
            .iter()
            .all(|p| p["status"] == "matched" && p["phase"] != "unattempted");
    if data.get("reconnect_evidence").is_some() != data.get("reconnect_ports").is_some()
        || data
            .get("reconnect_evidence")
            .is_some_and(|v| v != "reconnect/2")
    {
        checks.note(
            "port_geometry",
            Err("invalid port evidence declaration".into()),
        );
        checks.ports = Some(false);
    } else if let Some(proof) = data.get("reconnect_ports") {
        checks.check_ports(root, schema, proof, change.branch, &change.roles);
    }
    let target_ok = change.roles.fixed_target().and_then(|id| {
        std::iter::once(&primary)
            .chain(rows.iter())
            .find(|row| row["dbno"] == id.dbno())
            .map(|row| row["fixed_reference"] == true)
    });
    let target_ok = target_ok.or_else(|| checks.third.then_some(true));
    let ok = ok && checks.errors.is_empty() && change.roles.fixed_confirmed(target_ok);
    let fixed = change.roles.fixed_evidence(checks.fixed, target_ok);
    let all = || std::iter::once(&primary).chain(rows.iter());
    let references = change.roles.fixed_confirmed(target_ok)
        && all().all(|row| row["references_checked"] == true);
    let publication = confirmed && failures.is_empty()
        && all().all(|row| {
            row["session_status"] == "matched"
                && row["content_status"] == "matched"
                && row["phase"] != "unattempted"
        });
    let summary = checks.as_json(true, complete.is_some(), references, publication, fixed);
    Ok(
        json!({"status":if ok{"verified"}else{"indeterminate"},"kind":kind,"operation":"reconnect_nozzle",
        "branch":change.branch.to_string(),"primary":primary,"peers":rows,"rollback_failures":failures,
        "replay_allowed":false, "reconnect_checks":summary}),
    )
}

#[cfg(test)]
mod tests {
    use super::matches_dir;

    #[test]
    fn direction_tolerance_applies_to_the_whole_vector() {
        let z = [0., 0., 1.];
        assert!(matches_dir(z, [6e-7, 6e-7, 1.]));
        assert!(!matches_dir(z, [8e-7, 8e-7, 1.]));
    }
}
