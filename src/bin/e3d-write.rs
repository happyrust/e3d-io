//! `e3d-write` — declarative batch & project-level CLI driving [`e3d_io::write`].
//!
//! ```text
//! e3d-write work --db <file> [--schema <dir>] [--allow-save] [--widen-compact] [--writer-wins] [--user <name>] [--comment <text>]
//! e3d-write apply --db <file> --ops <ops.json>
//!                 [--catalogue <file>...]
//!                 [--schema <dir>]
//!                 [--base <sesno>]
//!                 [--on-clash refuse|writer-wins]
//!                 [--spatial require|skip|off]
//!                 [--dry-run]
//!                 [--no-dictionary]
//!                 [--user <name>] [--comment <text>]
//!                 [--report <new-report.json>]
//! e3d-write load --db <file> --dump <stream.jsonl> [--catalogue <file>...]
//!                 [--schema <dir>] [--spatial require|skip|off]
//!                 [--renumber] [--dry-run] [--no-dictionary] [--user <name>] [--comment <text>]
//! e3d-write create --db <file> --dbno <n> [--type DESI] [--sub-type 0|1]
//!                 [--user <name>] [--creation-info <text>] [--utc-offset <+hh:mm>]
//!                 [--created-local <date> --created-utc <date>]
//!                 [--initial-local <date> --initial-utc <date>]
//!
//! e3d-write project-apply --root <dir>... --project <code|dir> --mdb <name>
//!                         --ops <ops.json> [--target <refno|/NAME>]
//!                         [--schema <dir>] [--base <sesno>]
//!                         [--on-clash refuse|writer-wins]
//!                         [--spatial require|skip|off]
//!                         [--journal <new-journal.jsonl>] [--peer-policy require-both|allow-one-way]
//!                         [--dry-run] [--no-dictionary]
//!                         [--user <name>] [--comment <text>]
//!                         [--report <new-report.json>]
//! ```

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{json, Map, Value};

use e3d_io::mdb::DesignTarget;
use e3d_io::page::PageSize;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::{SessionDate, SessionSelector};
use e3d_io::spatial::{CatalogueMountError, SpatialError, SpatialPolicy, SpatialReport};
use e3d_io::write::{
    apply_batch_into, attribute_source_ops, create_database, load_stream, AppliedBatch, AppliedOp,
    AppliedOpDetail, BatchParseError, BatchSpec, BranchCreateSpec, BranchEndSpec, BranchMemberSpec,
    CreateRequest, Dictionary, ElementStream, LoadOptions, MemberPosition, OnClash, OneWayPeerNotice,
    PeerCommitRecord, PeerWritePolicy, PendingPeer, ProjectBatchReport, ProjectBranchReport,
    NozzleEnd, ReconnectSpec, PipeCreateSpec, ProjectContext, ProjectOpenConfig,
    ProjectWriteError, RollbackFailure, SessionClock, SessionRequest, SpecAnswer, SpecQuery,
    Transaction, TransactionError,
};
use e3d_io::{ReadOnlyEngine, RefNo};

#[path = "e3d-write/report.rs"]
mod report;
#[path = "e3d-write/equipment_move.rs"]
mod equipment_move;
#[path = "e3d-write/project_connection.rs"]
mod project_connection;
#[path = "e3d-write/project_change.rs"]
mod project_change;
#[path = "e3d-write/project_restore.rs"]
mod project_restore;
#[path = "e3d-write/work.rs"]
mod work;
#[path = "e3d-write/equipment.rs"]
mod equipment;

use e3d_io::schema::default_schema_31;

const DEFAULT_USER: &str = "e3dio";
const APPLY_USAGE: &str = "usage: e3d-write apply --db <file> --ops <ops.json> [--widen-compact] [--catalogue <file>...] [--schema <dir>] [--base <sesno>] \
[--on-clash refuse|writer-wins] [--spatial require|skip|off] [--dry-run] [--no-dictionary] [--user <name>] [--comment <text>] [--report <new-report.json>]";
const PROJECT_USAGE: &str = "usage: e3d-write project-apply --root <dir>... --project <code|dir> --mdb <name> --ops <ops.json> \
[--target <refno|/NAME>] [--schema <dir>] [--base <sesno>] [--on-clash refuse|writer-wins] [--spatial require|skip|off] \
[--journal <new-journal.jsonl>] [--peer-policy require-both|allow-one-way] [--dry-run] [--no-dictionary] [--user <name>] [--comment <text>] [--report <new-report.json>]";
const USAGE: &str = "usage: e3d-write <apply|work|load|create|project-apply|equipment-preview|equipment-commit|equipment-snapshot|equipment-restore-copy|project-move-preview|project-move-commit|project-move-commit-multi|project-move-copy|project-connection-preview|project-connection-copy|project-connection-commit|project-change-preview|project-change-commit|project-change-copy|project-restore-copy> ...\n  project-connection-preview --root DIR --project CODE --mdb NAME --schema DIR --target ID --ops FILE --state-dir DIR\n  project-connection-copy --root DIR --plan FILE --output NEW_DIR\n  project-connection-commit --root DIR --plan FILE --in-place\n  project-restore-copy --root DIR --journal FILE --schema DIR --output NEW_DIR [--full-project]";

#[derive(Debug)]
enum Failure {
    Usage(String),
    Setup(String),
    Refused { op: Option<usize>, message: String },
}

impl Failure {
    fn exit_code(&self) -> ExitCode {
        match self {
            Failure::Usage(_) => ExitCode::from(2),
            Failure::Setup(_) | Failure::Refused { .. } => ExitCode::FAILURE,
        }
    }

    fn message(&self) -> &str {
        match self {
            Failure::Usage(message) | Failure::Setup(message) => message,
            Failure::Refused { message, .. } => message,
        }
    }
}

struct CommonArgs {
    ops: Option<PathBuf>,
    schema: Option<PathBuf>,
    base: Option<u32>,
    on_clash: OnClash,
    spatial: SpatialPolicy,
    dry_run: bool,
    dictionary: bool,
    user: Option<String>,
    comment: Option<String>,
    report: Option<PathBuf>,
}

impl Default for CommonArgs {
    fn default() -> Self {
        Self {
            ops: None,
            schema: None,
            base: None,
            on_clash: OnClash::Refuse,
            spatial: SpatialPolicy::Require,
            dry_run: false,
            dictionary: true,
            user: None,
            comment: None,
            report: None,
        }
    }
}

impl CommonArgs {
    fn try_parse(
        &mut self,
        flag: &str,
        args: &mut impl Iterator<Item = String>,
        usage: &str,
    ) -> Result<bool, Failure> {
        let mut next_value = |what: &str| {
            args.next()
                .ok_or_else(|| Failure::Usage(format!("{flag} wants {what}\n{usage}")))
        };
        match flag {
            "--ops" => self.ops = Some(PathBuf::from(next_value("an instruction file")?)),
            "--schema" => self.schema = Some(PathBuf::from(next_value("a schema directory")?)),
            "--base" => {
                let text = next_value("a session number")?;
                self.base = Some(text.parse::<u32>().map_err(|_| {
                    Failure::Usage(format!("--base {text}: not a session number\n{usage}"))
                })?);
            }
            "--on-clash" => {
                self.on_clash = match next_value("refuse or writer-wins")?.as_str() {
                    "refuse" => OnClash::Refuse,
                    "writer-wins" => OnClash::WriterWins,
                    other => {
                        return Err(Failure::Usage(format!(
                            "--on-clash {other}: refuse or writer-wins\n{usage}"
                        )))
                    }
                }
            }
            "--spatial" => {
                self.spatial = match next_value("require, skip or off")?.as_str() {
                    "require" => SpatialPolicy::Require,
                    "skip" => SpatialPolicy::Skip,
                    "off" => SpatialPolicy::Off,
                    other => {
                        return Err(Failure::Usage(format!(
                            "--spatial {other}: require, skip or off\n{usage}"
                        )))
                    }
                }
            }
            "--dry-run" => self.dry_run = true,
            "--no-dictionary" => self.dictionary = false,
            "--user" => self.user = Some(next_value("a user name")?),
            "--comment" => self.comment = Some(next_value("a session comment")?),
            "--report" => self.report = Some(PathBuf::from(next_value("a new report file")?)),
            _ => return Ok(false),
        }
        Ok(true)
    }
}

enum Command {
    Apply(Args),
    ProjectApply(ProjectArgs),
}

impl Command {
    fn report_path(&self) -> Option<&PathBuf> {
        match self {
            Command::Apply(a) => a.report.as_ref(),
            Command::ProjectApply(a) => a.report.as_ref(),
        }
    }
}

struct Args {
    widen_compact: bool,
    db: PathBuf,
    ops: PathBuf,
    catalogues: Vec<PathBuf>,
    schema: PathBuf,
    base: Option<u32>,
    on_clash: OnClash,
    spatial: SpatialPolicy,
    dry_run: bool,
    dictionary: bool,
    user: Option<String>,
    comment: Option<String>,
    report: Option<PathBuf>,
}

struct ProjectArgs {
    journal: Option<PathBuf>,
    roots: Vec<PathBuf>,
    project: String,
    mdb: String,
    target: Option<DesignTarget>,
    ops: PathBuf,
    schema: PathBuf,
    base: Option<u32>,
    on_clash: OnClash,
    spatial: SpatialPolicy,
    peer_policy: PeerWritePolicy,
    dry_run: bool,
    dictionary: bool,
    user: Option<String>,
    comment: Option<String>,
    report: Option<PathBuf>,
}

fn parse_command_from(input: impl IntoIterator<Item = String>) -> Result<Command, Failure> {
    let mut args = input.into_iter();
    match args.next().as_deref() {
        Some("apply") => parse_apply_args(&mut args).map(Command::Apply),
        Some("project-apply") => parse_project_args(&mut args).map(Command::ProjectApply),
        Some("--help" | "-h") | None => Err(Failure::Usage(format!(
            "{USAGE}\n{APPLY_USAGE}\n{PROJECT_USAGE}"
        ))),
        Some(other) => Err(Failure::Usage(format!(
            "unknown command {other:?}\n{USAGE}"
        ))),
    }
}

#[cfg(test)]
fn parse_args_from(input: impl IntoIterator<Item = String>) -> Result<Args, Failure> {
    match parse_command_from(input)? {
        Command::Apply(args) => Ok(args),
        Command::ProjectApply(_) => Err(Failure::Usage("expected apply command".to_string())),
    }
}

fn parse_apply_args(args: &mut impl Iterator<Item = String>) -> Result<Args, Failure> {
    let mut widen_compact = false;
    let mut db = None;
    let mut catalogues = Vec::new();
    let mut common = CommonArgs::default();
    while let Some(flag) = args.next() {
        if flag == "--widen-compact" {
            if widen_compact {
                return Err(Failure::Usage("duplicate --widen-compact".into()));
            }
            widen_compact = true;
            continue;
        }
        if common.try_parse(&flag, args, APPLY_USAGE)? {
            continue;
        }
        let mut value = |what: &str| {
            args.next()
                .ok_or_else(|| Failure::Usage(format!("{flag} wants {what}\n{APPLY_USAGE}")))
        };
        match flag.as_str() {
            "--db" => db = Some(PathBuf::from(value("a database file")?)),
            "--catalogue" => catalogues.push(PathBuf::from(value("a catalogue database file")?)),
            "--help" | "-h" => return Err(Failure::Usage(APPLY_USAGE.to_string())),
            other => {
                return Err(Failure::Usage(format!(
                    "unknown flag {other}\n{APPLY_USAGE}"
                )))
            }
        }
    }
    Ok(Args {
        widen_compact,
        db: db.ok_or_else(|| Failure::Usage(format!("--db is required\n{APPLY_USAGE}")))?,
        ops: common
            .ops
            .ok_or_else(|| Failure::Usage(format!("--ops is required\n{APPLY_USAGE}")))?,
        catalogues,
        schema: common.schema.unwrap_or_else(|| PathBuf::from(default_schema_31())),
        base: common.base,
        on_clash: common.on_clash,
        spatial: common.spatial,
        dry_run: common.dry_run,
        dictionary: common.dictionary,
        user: common.user,
        comment: common.comment,
        report: common.report,
    })
}

fn parse_project_args(args: &mut impl Iterator<Item = String>) -> Result<ProjectArgs, Failure> {
    let mut journal=None;
    let mut roots = Vec::new();
    let mut project = None;
    let mut mdb = None;
    let mut target = None;
    let mut peer_policy = PeerWritePolicy::RequireBoth;
    let mut common = CommonArgs::default();
    while let Some(flag) = args.next() {
        if common.try_parse(&flag, args, PROJECT_USAGE)? {
            continue;
        }
        let mut value = |what: &str| {
            args.next()
                .ok_or_else(|| Failure::Usage(format!("{flag} wants {what}\n{PROJECT_USAGE}")))
        };
        match flag.as_str() {
            "--journal" if journal.is_none()=>journal=Some(PathBuf::from(value("a new journal file")?)),
            "--root" => roots.push(PathBuf::from(value("a search root directory")?)),
            "--project" => project = Some(value("a project code or directory name")?),
            "--mdb" => mdb = Some(value("an MDB name")?),
            "--target" => {
                let text = value("a RefNo or /NAME")?;
                target = Some(
                    DesignTarget::parse(&text)
                        .map_err(|e| Failure::Usage(format!("--target {text}: {e}\n{PROJECT_USAGE}")))?,
                );
            }
            "--peer-policy" => {
                peer_policy = match value("require-both or allow-one-way")?.as_str() {
                    "require-both" => PeerWritePolicy::RequireBoth,
                    "allow-one-way" => PeerWritePolicy::AllowOneWay,
                    other => {
                        return Err(Failure::Usage(format!(
                            "--peer-policy {other}: require-both or allow-one-way\n{PROJECT_USAGE}"
                        )))
                    }
                }
            }
            "--help" | "-h" => return Err(Failure::Usage(PROJECT_USAGE.to_string())),
            other => {
                return Err(Failure::Usage(format!(
                    "unknown flag {other}\n{PROJECT_USAGE}"
                )))
            }
        }
    }
    if roots.is_empty() {
        return Err(Failure::Usage(format!(
            "at least one --root is required\n{PROJECT_USAGE}"
        )));
    }
    Ok(ProjectArgs {
        journal,
        roots,
        project: project
            .ok_or_else(|| Failure::Usage(format!("--project is required\n{PROJECT_USAGE}")))?,
        mdb: mdb.ok_or_else(|| Failure::Usage(format!("--mdb is required\n{PROJECT_USAGE}")))?,
        target,
        ops: common
            .ops
            .ok_or_else(|| Failure::Usage(format!("--ops is required\n{PROJECT_USAGE}")))?,
        schema: common.schema.unwrap_or_else(|| PathBuf::from(default_schema_31())),
        base: common.base,
        on_clash: common.on_clash,
        spatial: common.spatial,
        peer_policy,
        dry_run: common.dry_run,
        dictionary: common.dictionary,
        user: common.user,
        comment: common.comment,
        report: common.report,
    })
}

fn refno_json(refno: RefNo) -> Value {
    Value::String(refno.to_string())
}

fn position_json(at: &MemberPosition) -> Value {
    match at {
        MemberPosition::Last => json!("last"),
        MemberPosition::First => json!("first"),
        MemberPosition::After(anchor) => json!({ "after": anchor.to_string() }),
        MemberPosition::Before(anchor) => json!({ "before": anchor.to_string() }),
    }
}

fn applied_op_json(op: &AppliedOp) -> Value {
    let mut entry = Map::new();
    entry.insert("index".into(), json!(op.index));
    entry.insert("op".into(), json!(op.kind()));
    match &op.detail {
        AppliedOpDetail::Insert {
            id,
            owner,
            noun,
            name,
            attrs,
            at,
            aabb,
            given,
            refno,
            taken_in_latest,
        } => {
            if let Some(aabb) = aabb {
                entry.insert("aabb".into(), json!(aabb));
            }
            if let Some(at) = at {
                entry.insert("at".into(), position_json(at));
            }
            if let Some(id) = id {
                entry.insert("id".into(), json!(id));
            }
            entry.insert("noun".into(), json!(noun));
            entry.insert("owner".into(), refno_json(*owner));
            if let Some(name) = name {
                entry.insert("name".into(), json!(name));
            }
            entry.insert("attrs".into(), json!(attrs));
            entry.insert("given".into(), refno_json(*given));
            entry.insert("refno".into(), refno_json(*refno));
            if let Some(taken) = taken_in_latest {
                entry.insert("taken_in_latest".into(), json!(taken));
            }
        }
        AppliedOpDetail::Set { refno, attrs, aabb } => {
            if let Some(aabb) = aabb {
                entry.insert("aabb".into(), json!(aabb));
            }
            entry.insert("refno".into(), refno_json(*refno));
            entry.insert("attrs".into(), json!(attrs));
        }
        AppliedOpDetail::Rename { refno, name } => {
            entry.insert("refno".into(), refno_json(*refno));
            entry.insert("name".into(), json!(name));
        }
        AppliedOpDetail::Delete { refno } => {
            entry.insert("refno".into(), refno_json(*refno));
        }
        AppliedOpDetail::Move {
            refno,
            owner,
            at,
            aabb,
        } => {
            if let Some(aabb) = aabb {
                entry.insert("aabb".into(), json!(aabb));
            }
            entry.insert("refno".into(), refno_json(*refno));
            entry.insert("owner".into(), refno_json(*owner));
            entry.insert("at".into(), position_json(at));
        }
        AppliedOpDetail::Reorder { refno, at } => {
            entry.insert("refno".into(), refno_json(*refno));
            entry.insert("at".into(), position_json(at));
        }
        AppliedOpDetail::Reference { group, member, at } => {
            entry.insert("group".into(), refno_json(*group));
            entry.insert("member".into(), refno_json(*member));
            entry.insert("at".into(), position_json(at));
        }
        AppliedOpDetail::Unreference { group, member } => {
            entry.insert("group".into(), refno_json(*group));
            entry.insert("member".into(), refno_json(*member));
        }
    }
    Value::Object(entry)
}

struct Run {
    report: Map<String, Value>,
    applied: AppliedBatch,
    lines: Vec<String>,
}

impl Run {
    fn say(&mut self, line: impl Into<String>) {
        self.lines.push(line.into());
    }

    fn format_applied_op(op: &AppliedOp) -> String {
        let index = op.index;
        match &op.detail {
            AppliedOpDetail::Insert {
                id,
                owner,
                noun,
                name,
                given,
                ..
            } => format!(
                "  #{index} insert {noun} under {owner} -> {given}{}{}",
                name.as_deref().map_or(String::new(), |n| format!(" {n}")),
                id.as_deref().map_or(String::new(), |i| format!(" [@{i}]"))
            ),
            AppliedOpDetail::Set { refno, attrs, .. } => {
                format!("  #{index} set {refno} {}", attrs.join(", "))
            }
            AppliedOpDetail::Rename { refno, name } => {
                format!("  #{index} rename {refno} {name}")
            }
            AppliedOpDetail::Delete { refno } => format!("  #{index} delete {refno}"),
            AppliedOpDetail::Move {
                refno, owner, at, ..
            } => format!(
                "  #{index} move {refno} under {owner} at {}",
                position_json(at)
            ),
            AppliedOpDetail::Reorder { refno, at } => {
                format!("  #{index} reorder {refno} at {}", position_json(at))
            }
            AppliedOpDetail::Reference { group, member, at } => format!(
                "  #{index} reference {member} in {group} at {}",
                position_json(at)
            ),
            AppliedOpDetail::Unreference { group, member } => {
                format!("  #{index} unreference {member} from {group}")
            }
        }
    }

    fn refused_spatial(
        &self,
        phase: &str,
        db_path: &std::path::Path,
        base_sesno: u32,
        error: TransactionError,
    ) -> Failure {
        let sources = attribute_source_ops(db_path, base_sesno, &error, &self.applied.ops);
        let mut detail = error.to_string();
        if let TransactionError::Spatial(e3d_io::spatial::SpatialError::MissingAabb(missing)) =
            &error
        {
            let formatted: Vec<String> = missing
                .iter()
                .map(|m| {
                    let reasons: Vec<String> =
                        m.reasons.iter().map(missing_reason_text).collect();
                    format!("{}: {}", m.refno, reasons.join("; "))
                })
                .collect();
            if !formatted.is_empty() {
                detail = format!("{detail} [{}]", formatted.join(", "));
            }
        }
        Failure::Refused {
            op: sources.last().copied(),
            message: format!(
                "{phase}: {detail}{}",
                if sources.is_empty() {
                    String::new()
                } else {
                    format!(
                        "; source ops: {}",
                        sources
                            .iter()
                            .map(|n| format!("op #{n}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            ),
        }
    }
}

fn spatial_policy_name(policy: SpatialPolicy) -> &'static str {
    match policy {
        SpatialPolicy::Require => "require",
        SpatialPolicy::Skip => "skip",
        SpatialPolicy::Off => "off",
    }
}

fn missing_reason_text(reason: &e3d_io::spatial::MissingReason) -> String {
    use e3d_io::spatial::MissingReason;
    match reason {
        MissingReason::NoCatalogue => "未挂目录".to_string(),
        MissingReason::CatalogueUnreachable { attr, value, cause } => {
            format!("目录不可达: {attr} = {value} ({cause})")
        }
        MissingReason::MemberBoxNeeded => "成员框须调用方给出".to_string(),
        MissingReason::Unconfirmed(rules) => format!("未坐实规则: {}", rules.join(", ")),
        MissingReason::Unevaluable { at, attr, text } => {
            if attr.is_empty() {
                format!("表达式无法求值: {at} ({text})")
            } else {
                format!("表达式无法求值: {at}.{attr} ({text})")
            }
        }
        other => format!("{other:?}"),
    }
}

fn spatial_report_json(report: &SpatialReport) -> Value {
    json!({
        "policy": spatial_policy_name(report.policy),
        "table": format!("{:?}", report.table),
        "pages": report.pages,
        "elements": report.elements.iter().map(|(r, e)| (r.to_string(), json!({
            "given": e.given_as.map(|v| v.to_string()),
            "aabb": format!("{:?}", e.aabb),
            "causes": e.causes.iter().map(|c| format!("{:?}", c)).collect::<Vec<_>>(),
            "registered": e.registered.iter().map(|v| json!({ "key": v.key, "value": v.value })).collect::<Vec<_>>(),
            "removed": e.removed.iter().map(|v| json!({ "key": v.key, "value": v.value })).collect::<Vec<_>>(),
        }))).collect::<Map<_, _>>(),
        "skipped": report.skipped.iter().map(|m| json!({ "refno": m.refno.to_string(), "given": m.given_as.map(|v| v.to_string()), "reasons": m.reasons.iter().map(missing_reason_text).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        "unused_aabb": report.unused_aabb.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "unreachable": report.unreachable.iter().map(|(r, a)| json!({ "refno": r.to_string(), "ancestor": a.to_string() })).collect::<Vec<_>>(),
    })
}

fn catalogues_report_json(report: &SpatialReport) -> Value {
    Value::Array(
        report
            .catalogues
            .iter()
            .map(|m| json!({ "path": m.path.to_string_lossy(), "sesno": m.sesno }))
            .collect(),
    )
}

fn branch_entries_report_json(report: &SpatialReport) -> Value {
    let mut list = Vec::new();
    for (r, elem) in &report.elements {
        let is_branch = report.branch_elements.contains(r)
            || elem
                .causes
                .iter()
                .any(|c| matches!(c, e3d_io::spatial::RecomputeCause::Branch { .. }));
        if !is_branch || (elem.registered.is_empty() && elem.removed.is_empty()) {
            continue;
        }
        let mut items: Vec<([u32; 4], u8, Value)> = Vec::new();
        for entry in &elem.removed {
            items.push((
                entry.key,
                0,
                json!({
                    "key": entry.key,
                    "value": entry.value,
                    "k": entry.k(),
                    "action": "remove",
                }),
            ));
        }
        for entry in &elem.registered {
            items.push((
                entry.key,
                1,
                json!({
                    "key": entry.key,
                    "value": entry.value,
                    "k": entry.k(),
                    "action": "register",
                }),
            ));
        }
        items.sort_by_key(|(key, order, _)| (*key, *order));
        list.push(json!({
            "refno": r.to_string(),
            "entries": items.into_iter().map(|(_, _, v)| v).collect::<Vec<_>>(),
        }));
    }
    Value::Array(list)
}

fn read_ops_spec(args: &Args) -> Result<BatchSpec, Failure> {
    let text = fs::read_to_string(&args.ops)
        .map_err(|e| Failure::Setup(format!("{}: {e}", args.ops.display())))?;
    BatchSpec::from_json_str(&text).map_err(|err| match &err {
        BatchParseError::InvalidJson(msg) => {
            Failure::Setup(format!("{}: not JSON: {msg}", args.ops.display()))
        }
        BatchParseError::InvalidRoot(_) | BatchParseError::DuplicateId { .. } => {
            Failure::Setup(err.to_string())
        }
        BatchParseError::OpField {
            op, is_aabb: true, ..
        } => Failure::Refused {
            op: Some(*op),
            message: err.to_string(),
        },
        BatchParseError::OpField { is_aabb: false, .. } => Failure::Setup(err.to_string()),
    })
}

fn mount_catalogues_into_tx(
    tx: &mut Transaction<'_>,
    db: &Path,
    schema: &Path,
    catalogues: &[PathBuf],
    setup: &dyn Fn(String) -> Failure,
) -> Result<Vec<(PathBuf, u32)>, Failure> {
    if catalogues.is_empty() {
        return Ok(Vec::new());
    }
    let schema_pack = e3d_io::schema::SchemaPack::open(schema)
        .map_err(|e| setup(format!("{}: {e}", schema.display())))?;
    let mut mounted = Vec::with_capacity(catalogues.len());
    for cat_path in catalogues {
        let before_len = tx.catalogues().len();
        let sesno = match tx.mount_catalogue(cat_path, &schema_pack) {
            Err(TransactionError::Spatial(SpatialError::Catalogue(
                CatalogueMountError::SameAsDesign { .. },
            ))) => {
                return Err(setup(format!(
                    "duplicate catalogue path {}: points to the same file as --db {}",
                    cat_path.display(),
                    db.display()
                )));
            }
            Err(e) => {
                return Err(setup(format!("catalogue {}: {e}", cat_path.display())));
            }
            Ok(mount) => mount.sesno,
        };
        if tx.catalogues().len() == before_len {
            return Err(setup(format!(
                "duplicate --catalogue path: {}",
                cat_path.display()
            )));
        }
        mounted.push((cat_path.clone(), sesno));
    }
    Ok(mounted)
}

fn run(args: &Args, out: &mut Run) -> Result<(), Failure> {
    let setup = |message: String| Failure::Setup(message);
    let db = args.db.to_string_lossy().into_owned();
    out.report.insert("database".into(), json!(db));
    out.report
        .insert("ops_file".into(), json!(args.ops.to_string_lossy()));
    out.report.insert("dry_run".into(), json!(args.dry_run));
    out.report.insert("catalogues".into(), json!([]));
    out.report.insert("branch_entries".into(), json!([]));

    let spec = read_ops_spec(args)?;
    let user = args
        .user
        .clone()
        .or(spec.user)
        .unwrap_or_else(|| DEFAULT_USER.to_string());
    let comment = args.comment.clone().or(spec.comment).unwrap_or_else(|| {
        args.ops
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "e3d-write apply".to_string())
    });
    out.report.insert("user".into(), json!(user));
    out.report.insert("comment".into(), json!(comment));

    let desvir = args.schema.join("binaries").join("desvir.dat");
    let dictionary_path = args.schema.join("catalog").join("noun_attr_fields.json");
    let mut provider = TemplateProvider::open(&desvir, None)
        .map_err(|e| setup(format!("{}: {e}", desvir.display())))?;
    let dictionary = if args.dictionary && dictionary_path.is_file() {
        Some(
            Dictionary::read(&dictionary_path)
                .map_err(|e| setup(format!("{}: {e}", dictionary_path.display())))?,
        )
    } else {
        None
    };

    let selector = match args.base {
        Some(sesno) => SessionSelector::Exact(sesno),
        None => SessionSelector::Latest,
    };
    let opened_at = args.base.map_or("the newest session".to_string(), |sesno| {
        format!("session {sesno}")
    });
    let mut tx = Transaction::open_at(&args.db, selector, &mut provider)
        .map_err(|e| setup(format!("{db}: opening a transaction at {opened_at}: {e}")))?
        .with_on_clash(args.on_clash)
        .with_spatial(args.spatial);
    if args.widen_compact {
        if dictionary.is_none() || args.spatial != SpatialPolicy::Require {
            return Err(Failure::Usage(
                "--widen-compact requires a dictionary and --spatial require".into(),
            ));
        }
        let pack = e3d_io::schema::SchemaPack::open(&args.schema)
            .map_err(|e| setup(format!("schema: {e}")))?;
        if pack.version().id != "e3d31" {
            return Err(Failure::Usage("--widen-compact requires E3D 3.1".into()));
        }
        let source = ReadOnlyEngine::open(&args.db)
            .map_err(|e| setup(format!("database: {e}")))?;
        if source.extent_paths().len() != 1 || source.descriptor().db_type_name().as_deref() != Some("DESI") {
            return Err(Failure::Usage("--widen-compact requires one local DESI extent".into()));
        }
        tx = tx.with_compact_widening();
        out.report.insert("widen_compact".into(), json!(true));
    }
    if let Some(dictionary) = &dictionary {
        tx = tx.with_dictionary(dictionary);
    }

    let mut latest_engine = if args.base.is_some() {
        Some(ReadOnlyEngine::open(&args.db).map_err(|e| setup(format!("{db}: {e}")))?)
    } else {
        None
    };
    let latest_before = latest_engine
        .as_ref()
        .map_or_else(|| tx.base_sesno(), |engine| engine.session().sesno);

    if !args.catalogues.is_empty() {
        for (cat_path, sesno) in
            mount_catalogues_into_tx(&mut tx, &args.db, &args.schema, &args.catalogues, &setup)?
        {
            out.say(format!(
                "  catalogue        : {} (sesno {})",
                cat_path.display(),
                sesno
            ));
        }
        out.report.insert(
            "catalogues".into(),
            Value::Array(
                tx.catalogues()
                    .iter()
                    .map(|m| json!({ "path": m.path.to_string_lossy(), "sesno": m.sesno }))
                    .collect(),
            ),
        );
    }

    let base = tx.base_sesno();
    out.report.insert("primary_dbno".into(), json!(tx.dbno()));
    out.report.insert("base_sesno".into(), json!(base));
    out.report
        .insert("latest_before".into(), json!(latest_before));
    out.report.insert(
        "dictionary".into(),
        dictionary.as_ref().map_or(Value::Null, |d| json!(d.len())),
    );
    out.report.insert(
        "on_clash".into(),
        json!(match args.on_clash {
            OnClash::Refuse => "refuse",
            OnClash::WriterWins => "writer-wins",
        }),
    );
    out.report.insert(
        "spatial_policy".into(),
        json!(spatial_policy_name(args.spatial)),
    );

    out.say(format!(
        "e3d-write apply: {} instruction(s) from {} onto {db}",
        spec.ops.len(),
        args.ops.display()
    ));
    out.say(format!(
        "  base session     : {base}{}",
        if latest_before == base {
            String::new()
        } else {
            format!(" (the newest is {latest_before}: the commit is a merge)")
        }
    ));
    out.say(match &dictionary {
        Some(dictionary) => format!(
            "  dictionary       : {} attributes from {}",
            dictionary.len(),
            dictionary_path.display()
        ),
        None if args.dictionary => format!(
            "  dictionary       : none ({} is not there)",
            dictionary_path.display()
        ),
        None => "  dictionary       : none (--no-dictionary)".to_string(),
    });

    let apply_result = apply_batch_into(&mut tx, &spec.ops, &mut out.applied);
    out.lines
        .extend(out.applied.ops.iter().map(Run::format_applied_op));
    if let Err(err) = apply_result {
        return Err(Failure::Refused {
            op: Some(err.op),
            message: err.to_string(),
        });
    }

    if latest_before != base && !out.applied.inserts.is_empty() {
        let engine = latest_engine
            .as_mut()
            .expect("opened latest engine when base != latest_before");
        let checks = out
            .applied
            .mark_taken_in_latest(engine)
            .map_err(|e| setup(format!("{db}: {e}")))?;
        for (index, given, taken) in checks {
            if taken {
                out.say(format!(
                    "  #{index}: {given} is taken in session {latest_before}; the commit re-mints it"
                ));
            }
        }
    }
    drop(latest_engine);

    let request = SessionRequest {
        user: &user,
        comment: &comment,
        clock: None,
    };
    if args.dry_run {
        let staged = tx
            .stage(&request)
            .map_err(|e| out.refused_spatial("staging", &args.db, base, e))?;
        let (previous, summary) = (staged.previous(), staged.staged());
        let pages = summary.end.page.saturating_sub(previous.end.page);
        let spatial = spatial_report_json(staged.spatial());
        let cats_json = catalogues_report_json(staged.spatial());
        let branch_json = branch_entries_report_json(staged.spatial());
        for &r in &staged.spatial().unused_branch_owners {
            out.say(format!(
                "  unused aabb      : {r} (Branch_Owner 没有 k = 0 条目)"
            ));
        }
        staged.rollback().map_err(|e| Failure::Refused {
            op: None,
            message: format!("rolling the staged pages back: {e}"),
        })?;
        out.report.insert(
            "staged".into(),
            json!({ "sesno": summary.sesno, "previous_sesno": previous.sesno, "pages": pages, "rolled_back": true }),
        );
        out.report.insert("catalogues".into(), cats_json);
        out.report.insert("branch_entries".into(), branch_json);
        out.report.insert("spatial".into(), spatial);
        out.report.insert("commit".into(), Value::Null);
        out.say(format!(
            "  dry run          : session {} would follow {} on {pages} page(s); staged and rolled back, nothing committed",
            summary.sesno, previous.sesno
        ));
        return Ok(());
    }

    let commit = tx
        .commit_reporting(&request)
        .map_err(|e| out.refused_spatial("commit", &args.db, base, e))?;
    out.applied.apply_reminting(&commit.reminted);

    for &r in &commit.spatial.unused_branch_owners {
        out.say(format!(
            "  unused aabb      : {r} (Branch_Owner 没有 k = 0 条目)"
        ));
    }
    out.report.insert("staged".into(), Value::Null);
    out.report
        .insert("catalogues".into(), catalogues_report_json(&commit.spatial));
    out.report.insert(
        "branch_entries".into(),
        branch_entries_report_json(&commit.spatial),
    );
    out.report
        .insert("spatial".into(), spatial_report_json(&commit.spatial));
    out.report.insert("commit".into(), commit_json(&commit));
    out.say(format!(
        "wrote session {} to {db}",
        commit.report.written.sesno
    ));
    out.say(format!(
        "  previous session : {}",
        commit.report.previous.sesno
    ));
    if let Some(onto) = commit.merged_onto {
        out.say(format!(
            "  merged onto      : {onto} (base {})",
            commit.base_sesno
        ));
    }
    for (given, written) in &commit.reminted {
        out.say(format!("  re-minted        : {given} -> {written}"));
    }
    if commit.retried_after_move {
        out.say("  retried on Moved : yes");
    }
    out.say(format!(
        "  appended pages   : {}",
        commit.report.appended_pages.len()
    ));
    Ok(())
}

const CREATE_USAGE: &str = "usage: e3d-write create --db <file> --dbno <1..262143> [--type DESI] [--sub-type 0|1] [--user <name>] \
[--creation-info <text>] [--utc-offset <+hh:mm>] [--created-local <date>] [--created-utc <date>] [--initial-local <date>] [--initial-utc <date>]
  <date> is yyyy-mm-ddThh:mm:ss[.mmm]. A clock not given is now, its local side --utc-offset (default +00:00) east of UTC;
  the initial-elements clock defaults to the created one. --user defaults to the operating-system user, --creation-info
  to ADMIN's banner shape with this machine's user and host and \"with e3d-io <version>\".";

/// `e3d-write create`: write a new DESI database through [`create_database`].
fn create_main(input: impl IntoIterator<Item = String>) -> ExitCode {
    match run_create(input) {
        Ok(lines) => {
            print_lines(lines);
            ExitCode::SUCCESS
        }
        Err(failure) => {
            eprintln!("e3d-write: {}", failure.message());
            failure.exit_code()
        }
    }
}

fn run_create(input: impl IntoIterator<Item = String>) -> Result<Vec<String>, Failure> {
    let usage = |message: String| Failure::Usage(format!("{message}\n{CREATE_USAGE}"));
    let mut args = input.into_iter();
    let mut db = None;
    let mut dbno = None;
    let mut db_type = "DESI".to_string();
    let mut sub_type = 0;
    let mut user = None;
    let mut creation_info = None;
    let mut utc_offset = 0i64;
    let mut clocks: [Option<SessionDate>; 4] = [None; 4];
    while let Some(flag) = args.next() {
        if matches!(flag.as_str(), "--help" | "-h") {
            return Err(Failure::Usage(CREATE_USAGE.to_string()));
        }
        let value = args.next().ok_or_else(|| usage(format!("{flag} wants a value")))?;
        let number = |what: &str| value.parse::<u32>().map_err(|_| usage(format!("{flag} {value}: not {what}")));
        match flag.as_str() {
            "--db" => db = Some(PathBuf::from(&value)),
            "--dbno" => dbno = Some(number("a database number")?),
            "--type" => db_type = value,
            "--sub-type" => sub_type = number("0 or 1")?,
            "--user" => user = Some(value),
            "--creation-info" => creation_info = Some(value),
            "--utc-offset" => {
                utc_offset = parse_utc_offset(&value)
                    .ok_or_else(|| usage(format!("--utc-offset {value}: not +hh:mm or -hh:mm")))?
            }
            "--created-local" | "--created-utc" | "--initial-local" | "--initial-utc" => {
                let slot = ["--created-local", "--created-utc", "--initial-local", "--initial-utc"]
                    .iter()
                    .position(|f| *f == flag)
                    .expect("one of the four");
                clocks[slot] = Some(
                    parse_date(&value).ok_or_else(|| usage(format!("{flag} {value}: not yyyy-mm-ddThh:mm:ss[.mmm]")))?,
                );
            }
            other => return Err(usage(format!("unknown flag {other}"))),
        }
    }
    let db = db.ok_or_else(|| usage("--db is required".to_string()))?;
    let dbno = dbno.ok_or_else(|| usage("--dbno is required".to_string()))?;
    let pair = |local: Option<SessionDate>, utc: Option<SessionDate>, name: &str| match (local, utc) {
        (Some(local), Some(utc)) => Ok(Some(SessionClock::fixed(local, utc))),
        (None, None) => Ok(None),
        _ => Err(usage(format!("--{name}-local and --{name}-utc go together"))),
    };
    let created = pair(clocks[0], clocks[1], "created")?.unwrap_or_else(|| SessionClock::now(utc_offset));
    let initial_elements = pair(clocks[2], clocks[3], "initial")?.unwrap_or(created);
    let user = user.unwrap_or_else(|| machine_env(&["USERNAME", "USER"], DEFAULT_USER));
    let creation_info = creation_info.unwrap_or_else(|| default_creation_info(&user, created.local));

    let request = CreateRequest {
        db_type: &db_type,
        dbno,
        page_size: PageSize::from_header_words(512).expect("512 words is a page size"),
        format: 1,
        sub_type,
        user: &user,
        creation_info: &creation_info,
        created,
        initial_elements,
    };
    let made = create_database(&db, &request).map_err(|e| Failure::Setup(e.to_string()))?;
    Ok(vec![
        format!("created {}: {db_type} database {dbno}, {} pages, sessions 1 and 2", db.display(), made.pages),
        format!("  WORL /*         : {}", made.world),
        format!("  MNUM /**        : {}", made.mnum),
        format!("  creation info   : {creation_info}"),
    ])
}

/// The first of `names` the environment sets, else `fallback`.
fn machine_env(names: &[&str], fallback: &str) -> String {
    names
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| fallback.to_string())
}

/// ADMIN's `CRINFO` shape (`UINFO`), with this program in place of the
/// Administration banner: `dpc at 02:16:34 on Fri, 28 Aug 2026 using
/// WINDOWS-NT 0.0 on HOST with e3d-io 0.9.5`.
fn default_creation_info(user: &str, local: SessionDate) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let weekday = DAYS[(local.unix_seconds_as_utc().div_euclid(86_400) + 4).rem_euclid(7) as usize];
    let month = MONTHS[(local.month.clamp(1, 12) - 1) as usize];
    let os = if cfg!(windows) { "WINDOWS-NT 0.0".to_string() } else { std::env::consts::OS.to_uppercase() };
    let host = machine_env(&["COMPUTERNAME", "HOSTNAME"], "localhost");
    format!(
        "{user} at {:02}:{:02}:{:02} on {weekday}, {:<2} {month} {} using {os} on {host} with e3d-io {}",
        local.hour,
        local.minute,
        local.second,
        local.day,
        local.year,
        env!("CARGO_PKG_VERSION")
    )
}

/// `yyyy-mm-ddThh:mm:ss[.mmm]`.
fn parse_date(text: &str) -> Option<SessionDate> {
    let (date, time) = text.split_once('T')?;
    let mut ymd = date.split('-').map(|p| p.parse::<u32>().ok());
    let (year, month, day) = (ymd.next()??, ymd.next()??, ymd.next()??);
    let (hms, millisecond) = match time.split_once('.') {
        Some((hms, ms)) if ms.len() == 3 => (hms, ms.parse::<u32>().ok()?),
        Some(_) => return None,
        None => (time, 0),
    };
    let mut parts = hms.split(':').map(|p| p.parse::<u32>().ok());
    let (hour, minute, second) = (parts.next()??, parts.next()??, parts.next()??);
    let valid = ymd.next().is_none()
        && parts.next().is_none()
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60;
    valid.then_some(SessionDate { year, month, day, hour, minute, second, millisecond })
}

/// `+hh:mm` or `-hh:mm`, in seconds.
fn parse_utc_offset(text: &str) -> Option<i64> {
    let sign: i64 = match text.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let (hours, minutes) = text[1..].split_once(':')?;
    if hours.is_empty()
        || minutes.is_empty()
        || !hours.bytes().all(|b| b.is_ascii_digit())
        || !minutes.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let hours = hours.parse::<u32>().ok()?;
    let minutes = minutes.parse::<u32>().ok()?;
    (hours <= 14 && minutes < 60)
        .then_some(sign * (i64::from(hours) * 3600 + i64::from(minutes) * 60))
}

const LOAD_USAGE: &str = "usage: e3d-write load --db <file> --dump <stream.jsonl> [--catalogue <file>...] [--schema <dir>] [--spatial require|skip|off] \
[--renumber] [--dry-run] [--no-dictionary] [--user <name>] [--comment <text>]
  Loads an element stream (docs/dump-format.md) as one session. Any refused line leaves the database as it was.";

/// `e3d-write load`: one element stream as one session.
fn load_main(input: impl IntoIterator<Item = String>) -> ExitCode {
    match run_load(input) {
        Ok(lines) => {
            print_lines(lines);
            ExitCode::SUCCESS
        }
        Err(failure) => {
            eprintln!("e3d-write: {}", failure.message());
            failure.exit_code()
        }
    }
}

fn run_load(input: impl IntoIterator<Item = String>) -> Result<Vec<String>, Failure> {
    let usage = |message: String| Failure::Usage(format!("{message}\n{LOAD_USAGE}"));
    let mut args = input.into_iter();
    let (mut db, mut dump, mut schema) = (None, None, PathBuf::from(default_schema_31()));
    let mut catalogues: Vec<PathBuf> = Vec::new();
    let (mut spatial, mut renumber, mut dry_run, mut use_dictionary) = (SpatialPolicy::Require, false, false, true);
    let (mut user, mut comment) = (None, None);
    while let Some(flag) = args.next() {
        let mut value = |what: &str| args.next().ok_or_else(|| usage(format!("{flag} wants {what}")));
        match flag.as_str() {
            "--help" | "-h" => return Err(Failure::Usage(LOAD_USAGE.to_string())),
            "--db" => db = Some(PathBuf::from(value("a database file")?)),
            "--dump" => dump = Some(PathBuf::from(value("a stream file")?)),
            "--catalogue" => catalogues.push(PathBuf::from(value("a catalogue database file")?)),
            "--schema" => schema = PathBuf::from(value("a schema directory")?),
            "--spatial" => {
                spatial = match value("require, skip or off")?.as_str() {
                    "require" => SpatialPolicy::Require,
                    "skip" => SpatialPolicy::Skip,
                    "off" => SpatialPolicy::Off,
                    other => return Err(usage(format!("--spatial {other}: require, skip or off"))),
                }
            }
            "--renumber" => renumber = true,
            "--dry-run" => dry_run = true,
            "--no-dictionary" => use_dictionary = false,
            "--user" => user = Some(value("a user name")?),
            "--comment" => comment = Some(value("a session comment")?),
            other => return Err(usage(format!("unknown flag {other}"))),
        }
    }
    let db = db.ok_or_else(|| usage("--db is required".to_string()))?;
    let dump = dump.ok_or_else(|| usage("--dump is required".to_string()))?;
    let setup = |message: String| Failure::Setup(message);
    let text = fs::read_to_string(&dump).map_err(|e| setup(format!("{}: {e}", dump.display())))?;
    let stream = ElementStream::parse(&text).map_err(|e| Failure::Refused { op: None, message: format!("{}: {e}", dump.display()) })?;
    drop(text);

    let db_type = ReadOnlyEngine::open(&db)
        .map_err(|e| setup(format!("{}: {e}", db.display())))?
        .descriptor()
        .db_type_name();
    if db_type.as_deref() != Some("DESI") {
        return Err(setup(format!("{}: a {} database; only DESI databases are loaded", db.display(), db_type.as_deref().unwrap_or("?"))));
    }
    let desvir = schema.join("binaries").join("desvir.dat");
    let dictionary_path = schema.join("catalog").join("noun_attr_fields.json");
    let mut provider = TemplateProvider::open(&desvir, None).map_err(|e| setup(format!("{}: {e}", desvir.display())))?;
    let dictionary = if use_dictionary && dictionary_path.is_file() {
        Some(Dictionary::read(&dictionary_path).map_err(|e| setup(format!("{}: {e}", dictionary_path.display())))?)
    } else {
        None
    };
    let started = std::time::Instant::now();
    let mut tx = Transaction::open(&db, &mut provider)
        .map_err(|e| setup(format!("{}: opening a transaction: {e}", db.display())))?
        .with_spatial(spatial);
    let _ = mount_catalogues_into_tx(&mut tx, &db, &schema, &catalogues, &setup)?;
    if let Some(dictionary) = &dictionary {
        tx = tx.with_dictionary(dictionary);
    }
    let loaded = load_stream(&mut tx, &stream, &LoadOptions { renumber })
        .map_err(|e| Failure::Refused { op: None, message: format!("{}: {e}", dump.display()) })?;
    let header = stream.header.clone().unwrap_or_default();
    drop(stream);
    let user = user.or(header.user).unwrap_or_else(|| DEFAULT_USER.to_string());
    let file_name = dump.file_name().map_or_else(|| dump.display().to_string(), |n| n.to_string_lossy().into_owned());
    let comment = comment.or(header.comment).unwrap_or_else(|| format!("e3d-io load {file_name}"));
    let request = SessionRequest { user: &user, comment: &comment, clock: None };
    let staged_ms = started.elapsed().as_millis();
    let mut lines = vec![format!("e3d-write load: {} element(s) from {} onto {}", loaded.refnos.len(), dump.display(), db.display())];
    if dry_run {
        let staged = tx.stage(&request).map_err(|e| Failure::Refused { op: None, message: format!("staging: {e}") })?;
        let sesno = staged.staged().sesno;
        staged.rollback().map_err(|e| Failure::Refused { op: None, message: format!("rolling the staged pages back: {e}") })?;
        lines.push(format!("  dry run          : session {sesno} staged and rolled back, nothing committed"));
        return Ok(lines);
    }
    let commit = tx.commit_reporting(&request).map_err(|e| Failure::Refused { op: None, message: format!("commit: {e}") })?;
    lines.push(format!("wrote session {} to {}", commit.report.written.sesno, db.display()));
    lines.push(format!("  appended pages   : {}", commit.report.appended_pages.len()));
    lines.push(format!("  milliseconds     : {staged_ms} building, {} in all", started.elapsed().as_millis()));
    if !commit.reminted.is_empty() {
        lines.push(format!("  re-minted        : {} (the database moved on meanwhile)", commit.reminted.len()));
    }
    Ok(lines)
}

fn parse_refno_text(text: &str) -> Result<RefNo, String> {
    match DesignTarget::parse(text)? {
        DesignTarget::RefNo(refno) => Ok(refno),
        DesignTarget::Name(_) => Err(format!("{text:?} is not =w0/w1 or w0/w1")),
    }
}

fn parse_f64_vec<const N: usize>(val: &Value, field: &str) -> Result<[f64; N], Failure> {
    let arr = val
        .as_array()
        .ok_or_else(|| Failure::Setup(format!("{field} must be an array of {N} numbers")))?;
    if arr.len() != N {
        return Err(Failure::Setup(format!(
            "{field} wants {N} numbers, got {}",
            arr.len()
        )));
    }
    let mut out = [0.0; N];
    for (idx, item) in arr.iter().enumerate() {
        out[idx] = item
            .as_f64()
            .ok_or_else(|| Failure::Setup(format!("{field}[{idx}] must be a number")))?;
    }
    Ok(out)
}

fn parse_extra_attrs(
    val: Option<&Value>,
    field: &str,
) -> Result<BTreeMap<String, String>, Failure> {
    let mut out = BTreeMap::new();
    let mut seen: BTreeMap<u32, String> = BTreeMap::new();
    let Some(val) = val else {
        return Ok(out);
    };
    let obj = val
        .as_object()
        .ok_or_else(|| Failure::Setup(format!("{field} must be a JSON object")))?;
    for (k, v) in obj {
        let text = match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => {
                return Err(Failure::Setup(format!(
                    "{field}.{k}: value must be string, number, or boolean"
                )))
            }
        };
        if let Some(first) = seen.insert(e3d_attlib::db1_hash(k), k.clone()) {
            return Err(Failure::Setup(format!(
                "{field}: keys {first:?} and {k:?} differ only in case and name the same attribute"
            )));
        }
        out.insert(k.clone(), text);
    }
    Ok(out)
}

fn optional_str<'a>(
    obj: &'a Map<String, Value>,
    key: &str,
    ctx: &str,
) -> Result<Option<&'a str>, Failure> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(Failure::Setup(format!("{ctx}.{key} must be a string"))),
    }
}

fn optional_bool(
    obj: &Map<String, Value>,
    key: &str,
    ctx: &str,
) -> Result<Option<bool>, Failure> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(Failure::Setup(format!("{ctx}.{key} must be a boolean"))),
    }
}

fn optional_i32(obj: &Map<String, Value>, key: &str, ctx: &str) -> Result<Option<i32>, Failure> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => {
            let v = n
                .as_i64()
                .ok_or_else(|| Failure::Setup(format!("{ctx}.{key} must be an integer")))?;
            let out = i32::try_from(v)
                .map_err(|_| Failure::Setup(format!("{ctx}.{key}: {v} out of i32 range")))?;
            Ok(Some(out))
        }
        Some(_) => Err(Failure::Setup(format!("{ctx}.{key} must be an integer"))),
    }
}

fn parse_branch_end(val: Option<&Value>, role: &str) -> Result<BranchEndSpec, Failure> {
    let Some(val) = val else {
        return Ok(BranchEndSpec::Unset);
    };
    if val.is_null() {
        return Ok(BranchEndSpec::Unset);
    }
    let obj = val
        .as_object()
        .ok_or_else(|| Failure::Setup(format!("{role} must be a JSON object")))?;
    let mode = optional_str(obj, "mode", role)?.unwrap_or("explicit");
    match mode {
        "unset" => Ok(BranchEndSpec::Unset),
        "explicit" => {
            let pos = obj
                .get("pos")
                .or_else(|| obj.get("pos_mm"))
                .ok_or_else(|| Failure::Setup(format!("{role}.pos is required")))?;
            let dir = obj
                .get("dir")
                .ok_or_else(|| Failure::Setup(format!("{role}.dir is required")))?;
            let bore_mm = obj
                .get("bore")
                .or_else(|| obj.get("bore_mm"))
                .and_then(Value::as_f64)
                .filter(|b| b.is_finite() && *b > 0.0)
                .ok_or_else(|| {
                    Failure::Setup(format!("{role}.bore (positive finite number) is required"))
                })?;
            let connection = match (obj.get("connection"), obj.get("con")) {
                (Some(v), _) if !v.is_null() => Some(
                    v.as_str()
                        .ok_or_else(|| Failure::Setup(format!("{role}.connection must be a string")))?
                        .to_string(),
                ),
                (_, Some(v)) if !v.is_null() => Some(
                    v.as_str()
                        .ok_or_else(|| Failure::Setup(format!("{role}.con must be a string")))?
                        .to_string(),
                ),
                _ => None,
            };
            Ok(BranchEndSpec::Explicit {
                pos_mm: parse_f64_vec::<3>(pos, &format!("{role}.pos"))?,
                dir: parse_f64_vec::<3>(dir, &format!("{role}.dir"))?,
                bore_mm,
                connection,
            })
        }
        "connect_to" => {
            let target_str = optional_str(obj, "target", role)?
                .ok_or_else(|| Failure::Setup(format!("{role}.target is required")))?;
            let target = DesignTarget::parse(target_str)
                .map_err(|e| Failure::Setup(format!("{role}.target: {e}")))?;
            let ppoint = optional_i32(obj, "ppoint", role)?;
            let write_peer_cref = optional_bool(obj, "write_peer_cref", role)?.unwrap_or(true);
            Ok(BranchEndSpec::ConnectTo {
                target,
                ppoint,
                write_peer_cref,
            })
        }
        other => Err(Failure::Setup(format!(
            "{role}.mode {other:?}: expected unset, explicit, or connect_to"
        ))),
    }
}

fn parse_spec_query(val: &Value, idx: usize) -> Result<SpecQuery, Failure> {
    let obj = val
        .as_object()
        .ok_or_else(|| Failure::Setup(format!("members[{idx}].spec_query must be an object")))?;
    let component_type = obj
        .get("type")
        .or_else(|| obj.get("component_type"))
        .and_then(Value::as_str)
        .ok_or_else(|| Failure::Setup(format!("members[{idx}].spec_query.type is required")))?;
    let mut bores_mm = Vec::new();
    match obj.get("bores").or_else(|| obj.get("bores_mm")) {
        Some(Value::Array(arr)) => {
            if arr.is_empty() {
                return Err(Failure::Setup(format!(
                    "members[{idx}].spec_query.bores must be a non-empty array"
                )));
            }
            for (bidx, v) in arr.iter().enumerate() {
                let bore = v
                    .as_f64()
                    .filter(|b| b.is_finite() && *b > 0.0)
                    .ok_or_else(|| {
                        Failure::Setup(format!(
                            "members[{idx}].spec_query.bores[{bidx}] must be a positive number"
                        ))
                    })?;
                bores_mm.push(bore);
            }
        }
        None | Some(Value::Null) => match obj.get("bore").or_else(|| obj.get("bore_mm")) {
            Some(Value::Number(n)) => {
                let bore = n
                    .as_f64()
                    .filter(|b| b.is_finite() && *b > 0.0)
                    .ok_or_else(|| {
                        Failure::Setup(format!(
                            "members[{idx}].spec_query.bore must be a positive number"
                        ))
                    })?;
                bores_mm.push(bore);
            }
            None | Some(Value::Null) => {
                return Err(Failure::Setup(format!(
                    "members[{idx}].spec_query.bore or bores is required"
                )));
            }
            Some(_) => {
                return Err(Failure::Setup(format!(
                    "members[{idx}].spec_query.bore must be a positive number"
                )));
            }
        },
        Some(_) => {
            return Err(Failure::Setup(format!(
                "members[{idx}].spec_query.bores must be an array of positive numbers"
            )));
        }
    }
    let mut answers = BTreeMap::new();
    match obj.get("answers") {
        None | Some(Value::Null) => {}
        Some(Value::Object(map)) => {
            for (k, v) in map {
                let ans = match v {
                    Value::String(s) => SpecAnswer::Text(s.clone()),
                    Value::Number(n) => SpecAnswer::Number(
                        n.as_f64()
                            .filter(|x| x.is_finite())
                            .ok_or_else(|| Failure::Setup(format!("invalid answer number for {k}")))?,
                    ),
                    Value::Bool(b) => SpecAnswer::Bool(*b),
                    _ => {
                        return Err(Failure::Setup(format!(
                            "members[{idx}].spec_query.answers.{k}: must be string, number, or bool"
                        )))
                    }
                };
                answers.insert(k.trim().to_ascii_uppercase(), ans);
            }
        }
        Some(_) => {
            return Err(Failure::Setup(format!(
                "members[{idx}].spec_query.answers must be an object"
            )));
        }
    }
    Ok(SpecQuery {
        component_type: component_type.to_string(),
        bores_mm,
        answers,
    })
}

fn parse_branch_members(val: Option<&Value>) -> Result<Vec<BranchMemberSpec>, Failure> {
    let Some(val) = val else {
        return Ok(Vec::new());
    };
    let arr = val
        .as_array()
        .ok_or_else(|| Failure::Setup("members must be an array".to_string()))?;
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let mctx = format!("members[{idx}]");
        let obj = item
            .as_object()
            .ok_or_else(|| Failure::Setup(format!("{mctx} must be an object")))?;
        let noun = optional_str(obj, "noun", &mctx)?
            .ok_or_else(|| Failure::Setup(format!("{mctx}.noun is required")))?;
        let pos_val = obj
            .get("pos")
            .or_else(|| obj.get("pos_mm"))
            .ok_or_else(|| Failure::Setup(format!("{mctx}.pos is required")))?;
        let mut member = BranchMemberSpec::new(
            noun,
            parse_f64_vec::<3>(pos_val, &format!("{mctx}.pos"))?,
        );
        member.name = optional_str(obj, "name", &mctx)?.map(str::to_string);
        if let Some(ori) = obj.get("ori").or_else(|| obj.get("ori_deg")) {
            if !ori.is_null() {
                member.ori_deg = Some(parse_f64_vec::<3>(ori, &format!("{mctx}.ori"))?);
            }
        }
        if let Some(sq) = obj.get("spec_query") {
            if !sq.is_null() {
                member.spec_query = Some(parse_spec_query(sq, idx)?);
            }
        }
        if let Some(s) = optional_str(obj, "spre", &mctx)? {
            member.spre = Some(
                parse_refno_text(s)
                    .map_err(|e| Failure::Setup(format!("{mctx}.spre: {e}")))?,
            );
        }
        if let Some(l) = optional_str(obj, "lstu", &mctx)? {
            member.lstu = Some(
                parse_refno_text(l)
                    .map_err(|e| Failure::Setup(format!("{mctx}.lstu: {e}")))?,
            );
        }
        member.arrive = optional_i32(obj, "arrive", &mctx)?;
        member.leave = optional_i32(obj, "leave", &mctx)?;
        member.extra_attrs =
            parse_extra_attrs(obj.get("extra_attrs"), &format!("{mctx}.extra_attrs"))?;
        out.push(member);
    }
    Ok(out)
}

enum ProjectPayload {
    Reconnect {
        target: DesignTarget,
        spec: ReconnectSpec,
        user: Option<String>,
        comment: Option<String>,
    },
    CreatePipe {
        zone: DesignTarget,
        spec: Box<PipeCreateSpec>,
        additional: Vec<BranchCreateSpec>,
        user: Option<String>,
        comment: Option<String>,
    },
    CreateBranch {
        parent: DesignTarget,
        spec: Box<BranchCreateSpec>,
        user: Option<String>,
        comment: Option<String>,
    },
    Batch {
        batch: BatchSpec,
    },
}

// Only the new operation has a closed field set. Keep legacy create_branch parsing intact.
fn check_pipe_fields(row: &Map<String, Value>) -> Result<(), Failure> {
    fn fields(map: &Map<String, Value>, scope: &str, groups: &[&str]) -> Result<(), Failure> {
        let mut seen = std::collections::HashSet::new();
        for key in map.keys() {
            let group = groups.iter().find(|g| g.split('|').any(|k| k == key))
                .ok_or_else(|| Failure::Setup(format!("unexpected {scope} field {key}")))?;
            if !seen.insert(*group) {
                return Err(Failure::Setup(format!("{scope} has multiple values for {group}")));
            }
        }
        Ok(())
    }
    for side in ["head", "tail"] {
        if let Some(end) = row.get(side).and_then(Value::as_object) {
            let allowed: &[&str] = if end.get("mode").and_then(Value::as_str) == Some("connect_to") {
                &["mode", "target", "ppoint", "write_peer_cref"]
            } else {
                &["mode", "pos|pos_mm", "dir", "bore|bore_mm", "connection|con"]
            };
            fields(end,side,allowed)?;
        }
    }
    if let Some(members) = row.get("members").and_then(Value::as_array) {
        for member in members.iter().filter_map(Value::as_object) {
            fields(member,"member",&["noun","name","pos|pos_mm","ori|ori_deg","spre","lstu","arrive","leave","spec_query","extra_attrs"])?;
            if let Some(spec) = member.get("spec_query").and_then(Value::as_object) {
                fields(spec,"spec_query",&["type|component_type","bore|bore_mm|bores|bores_mm","answers"])?;
                if let Some(answers) = spec.get("answers").and_then(Value::as_object) {
                    let mut keys = std::collections::HashSet::new();
                    for key in answers.keys() {
                        let normal=key.trim().to_ascii_uppercase();
                        if matches!(normal.as_str(), ""|"TYPE"|"PBOR") || !keys.insert(normal) {
                            return Err(Failure::Setup(format!("invalid or duplicate answer {key}")));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn read_project_payload(args: &ProjectArgs) -> Result<ProjectPayload, Failure> {
    let raw = fs::read_to_string(&args.ops)
        .map_err(|e| Failure::Setup(format!("{}: {e}", args.ops.display())))?;
    let trimmed = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let root: Value = serde_json::from_str(trimmed)
        .map_err(|e| Failure::Setup(format!("{}: not JSON: {e}", args.ops.display())))?;
    parse_project_payload(&root, trimmed, args.target.as_ref(), &args.ops)
}

fn parse_project_payload(
    root: &Value,
    trimmed: &str,
    target: Option<&DesignTarget>,
    ops: &Path,
) -> Result<ProjectPayload, Failure> {
    if root.is_array() {
        let batch = BatchSpec::from_json_str(trimmed).map_err(|e| Failure::Setup(e.to_string()))?;
        return Ok(ProjectPayload::Batch { batch });
    }
    let obj = root.as_object().ok_or_else(|| {
        Failure::Setup(format!(
            "{}: root must be a JSON object or array",
            ops.display()
        ))
    })?;
    let kind = optional_str(obj, "kind", "ops")?;
    if kind == Some("batch") || (kind.is_none() && obj.contains_key("ops")) {
        let batch = BatchSpec::from_project_batch_json_str(trimmed)
            .map_err(|e| Failure::Setup(e.to_string()))?;
        return Ok(ProjectPayload::Batch { batch });
    }
    if kind == Some("reconnect_nozzle") {
        for key in obj.keys() {
            if !matches!(key.as_str(), "kind" | "end" | "expected_old" | "new" | "user" | "comment") {
                return Err(Failure::Setup(format!("unexpected reconnect_nozzle field {key}")));
            }
        }
        let target = target.cloned().ok_or_else(|| Failure::Usage("reconnect_nozzle requires --target BRAN".into()))?;
        let nozzle = |key| {
            let id = optional_str(obj, key, "ops")?
                .ok_or_else(|| Failure::Setup(format!("ops.{key} is required")))?;
            DesignTarget::parse(id).map_err(Failure::Setup)
        };
        let end = match optional_str(obj, "end", "ops")? {
            Some("head") => NozzleEnd::Head,
            Some("tail") => NozzleEnd::Tail,
            _ => return Err(Failure::Setup("ops.end must be head or tail".into())),
        };
        return Ok(ProjectPayload::Reconnect {
            target, spec: ReconnectSpec { end, expected_old: nozzle("expected_old")?, new: nozzle("new")? },
            user: optional_str(obj, "user", "ops")?.map(str::to_string),
            comment: optional_str(obj, "comment", "ops")?.map(str::to_string),
        });
    }
    if !matches!(kind, None | Some("create_branch" | "create_pipe")) {
        return Err(Failure::Setup(format!(
            "unsupported manifest kind {kind:?}; expected \"create_pipe\", \"create_branch\", \"reconnect_nozzle\" or \"batch\""
        )));
    }
    let parent = match target {
        Some(t) => t.clone(),
        None => match optional_str(obj, "parent", "ops")? {
            Some(s) => DesignTarget::parse(s)
                .map_err(|e| Failure::Setup(format!("ops.parent: {e}")))?,
            None => {
                return Err(Failure::Usage(format!(
                    "--target or ops.parent is required for create_branch or create_pipe\n{PROJECT_USAGE}"
                )))
            }
        },
    };
    if kind == Some("create_pipe") {
        let branches = match (obj.get("branch"), obj.get("branches")) {
            (Some(one), None) => std::slice::from_ref(one),
            (None, Some(Value::Array(rows))) if !rows.is_empty() => rows.as_slice(),
            _ => return Err(Failure::Setup("create_pipe requires either branch or a nonempty branches array".into())),
        };
        let mut branches = branches.iter().enumerate().map(|(i, input)| {
            let row = input.as_object().ok_or_else(|| Failure::Setup(format!("branches[{i}] must be an object")))?;
            for key in row.keys() {
                if !matches!(key.as_str(), "name" | "head" | "tail" | "members" | "extra_attrs" | "hstu") {
                    return Err(Failure::Setup(format!("unexpected branches[{i}] field {key}")));
                }
            }
            check_pipe_fields(row)?;
            parse_branch_spec(row)
        });
        for key in obj.keys() {
            if !matches!(key.as_str(), "kind" | "name" | "pspe" | "parent" | "branch" | "branches" | "user" | "comment") {
                return Err(Failure::Setup(format!("unexpected create_pipe field {key}")));
            }
        }
        let name = optional_str(obj, "name", "ops")?.ok_or_else(|| Failure::Setup("pipe name is required".into()))?;
        let pspe = optional_str(obj, "pspe", "ops")?.ok_or_else(|| Failure::Setup("pipe pspe is required".into()))?;
        let spec = PipeCreateSpec {
            name: name.into(),
            pspe: DesignTarget::parse(pspe).map_err(Failure::Setup)?,
            branch: branches.next().expect("nonempty branches")?,
        };
        return Ok(ProjectPayload::CreatePipe {
            zone: parent,
            spec: Box::new(spec),
            additional: branches.collect::<Result<_, _>>()?,
            user: optional_str(obj, "user", "ops")?.map(str::to_string),
            comment: optional_str(obj, "comment", "ops")?.map(str::to_string),
        });
    }
    let spec = parse_branch_spec(obj)?;
    Ok(ProjectPayload::CreateBranch {
        parent,
        spec: Box::new(spec),
        user: optional_str(obj, "user", "ops")?.map(str::to_string),
        comment: optional_str(obj, "comment", "ops")?.map(str::to_string),
    })
}

fn parse_branch_spec(obj: &Map<String, Value>) -> Result<BranchCreateSpec, Failure> {
    let pspe = match optional_str(obj, "pspe", "ops")? {
        Some(s) => Some(DesignTarget::parse(s).map_err(|e| Failure::Setup(format!("pspe: {e}")))?),
        None => None,
    };
    let hstu = match optional_str(obj, "hstu", "ops")? {
        Some(s) => Some(parse_refno_text(s).map_err(|e| Failure::Setup(format!("hstu: {e}")))?),
        None => None,
    };
    Ok(BranchCreateSpec {
        name: optional_str(obj, "name", "ops")?.map(str::to_string),
        pspe,
        head: parse_branch_end(obj.get("head"), "head")?,
        tail: parse_branch_end(obj.get("tail"), "tail")?,
        hstu,
        members: parse_branch_members(obj.get("members"))?,
        extra_attrs: parse_extra_attrs(obj.get("extra_attrs"), "extra_attrs")?,
    })
}

fn commit_json(commit: &e3d_io::write::TransactionCommit) -> Value {
    json!({
        "written": { "sesno": commit.report.written.sesno, "page": commit.report.written.page.page, "end": commit.report.written.end.page },
        "previous": { "sesno": commit.report.previous.sesno, "page": commit.report.previous.page.page, "end": commit.report.previous.end.page },
        "appended_pages": commit.report.appended_pages,
        "base_sesno": commit.base_sesno,
        "merged_onto": commit.merged_onto,
        "reminted": commit.reminted.iter().map(|(given, written)| json!({ "given": given.to_string(), "written": written.to_string() })).collect::<Vec<_>>(),
        "retried_after_move": commit.retried_after_move,
    })
}

fn conn_point_json(
    cp: &e3d_io::write::ResolvedConnectionPoint,
    end: &BranchEndSpec,
) -> Value {
    port_json(cp, matches!(end, BranchEndSpec::ConnectTo { write_peer_cref: true, .. }))
}

fn pipe_branches_json(branches: &[e3d_io::write::PipeBranchReport]) -> Value {
    Value::Array(branches.iter().map(|b| json!({
        "branch": b.branch.to_string(),
        "members": b.members.iter().map(|(id,n)| json!({"refno":id.to_string(), "noun":n})).collect::<Vec<_>>(),
        "head_connection": b.head_connection.as_ref().map(|p| port_json(p, b.write_cref[0])),
        "tail_connection": b.tail_connection.as_ref().map(|p| port_json(p, b.write_cref[1])),
        "selected_hstu": b.selected_hstu.as_ref().map(spco_json),
        "selected_members": b.selected_members.iter().map(|(i,s)| json!({"index": i, "selected": spco_json(s)})).collect::<Vec<_>>(),
    })).collect())
}

fn port_json(cp: &e3d_io::write::ResolvedConnectionPoint, write_cref: bool) -> Value {
    json!({
        "write_peer_cref": write_cref,
        "target": cp.target.to_string(),
        "dbno": cp.dbno,
        "noun": cp.noun,
        "ppoint": cp.ppoint_number,
        "world_pos_mm": cp.world_pos_mm,
        "world_dir": cp.world_dir,
        "bore_mm": cp.bore_mm,
        "connection": cp.connection,
    })
}

fn spco_json(spco: &e3d_io::write::SelectedSpco) -> Value {
    json!({
        "spco": spco.spco.to_string(),
        "name": spco.name,
        "catr": spco.catr.map(|r| r.to_string()),
        "detr": spco.detr.map(|r| r.to_string()),
    })
}

fn peer_policy_name(policy: PeerWritePolicy) -> &'static str {
    match policy {
        PeerWritePolicy::RequireBoth => "require-both",
        PeerWritePolicy::AllowOneWay => "allow-one-way",
    }
}

fn peer_commit_json(peer: &PeerCommitRecord) -> Value {
    json!({
        "dbno": peer.dbno,
        "path": peer.path.to_string_lossy(),
        "targets": peer.targets.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "written_sesno": peer.commit.written.sesno,
        "appended_sha256": peer.commit.appended_sha256,
        "previous_sesno": peer.commit.previous.sesno,
    })
}

fn one_way_json(notice: &OneWayPeerNotice) -> Value {
    json!({ "target": notice.target.to_string(), "dbno": notice.dbno, "reason": notice.reason })
}

fn pending_peer_json(peer: &PendingPeer) -> Value {
    json!({
        "dbno": peer.dbno,
        "path": peer.path.to_string_lossy(),
        "targets": peer.targets.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "staged_sesno": peer.staged_sesno,
        "appended_sha256": peer.appended_sha256,
    })
}

fn rollback_failure_json(failure: &RollbackFailure) -> Value {
    json!({
        "dbno": failure.dbno,
        "path": failure.path.to_string_lossy(),
        "message": failure.error.to_string(),
    })
}

fn recovery_json(error: &ProjectWriteError, spec: Option<&BranchCreateSpec>) -> Option<Value> {
    use ProjectWriteError::{PartialCommit, PrimaryCommitUncertain, PublicationJournal, Rollback};

    let (kind, status, dbno, sesno, detail, recovery) = match error {
        PartialCommit { primary_dbno, primary_sesno, detail, recovery, .. } => (
            "partial_commit", "committed", primary_dbno, primary_sesno, detail.clone(), recovery,
        ),
        PublicationJournal { primary_dbno, primary_sesno, detail, recovery, .. } => (
            if recovery.unattempted_peers.is_empty() {
                "journal_confirmation_uncertain"
            } else {
                "partial_commit"
            },
            "committed", primary_dbno, primary_sesno, detail.clone(), recovery,
        ),
        PrimaryCommitUncertain { primary_dbno, primary_sesno, source, recovery } => (
            "primary_commit_uncertain", "verify", primary_dbno, primary_sesno, source.to_string(), recovery,
        ),
        Rollback { cause, failures } => return Some(json!({
            "kind": "rollback_failed",
            "cause": cause.as_deref().map(ToString::to_string),
            "rollback_failures": failures.iter().map(rollback_failure_json).collect::<Vec<_>>(),
        })),
        _ => return None,
    };
    let mut data = json!({
        "kind": kind,
        "detail": detail,
        "branch": recovery.branch.to_string(),
        "parent_pipe": recovery.parent_pipe.to_string(),
        "head_connection": recovery.head_connection.as_ref().zip(spec).map(|(cp, s)| conn_point_json(cp, &s.head)),
        "tail_connection": recovery.tail_connection.as_ref().zip(spec).map(|(cp, s)| conn_point_json(cp, &s.tail)),
        "primary_dbno": dbno,
        "primary_sesno": sesno,
        "primary_path": recovery.primary_path.to_string_lossy(),
        "primary_status": status,
        "primary_appended_sha256": recovery.primary_appended_sha256,
        "committed_peers": recovery.committed_peers.iter().map(peer_commit_json).collect::<Vec<_>>(),
        "failed_peer": recovery.failed_peer.as_ref().map(pending_peer_json),
        "unattempted_peers": recovery.unattempted_peers.iter().map(pending_peer_json).collect::<Vec<_>>(),
        "rollback_failures": recovery.rollback_failures.iter().map(rollback_failure_json).collect::<Vec<_>>(),
        "one_way_notices": recovery.one_way_notices.iter().map(one_way_json).collect::<Vec<_>>(),
    });
    if let PublicationJournal { operation_id, journal, phase, dbno, .. } = error {
        data["operation_id"] = json!(operation_id);
        data["journal"] = json!(journal);
        data["journal_phase"] = json!(phase);
        data["journal_dbno"] = json!(dbno);
        data["replay_allowed"] = json!(false);
    }
    if let Some(change) = &recovery.reconnect {
        data["operation"] = json!("reconnect_nozzle");
        change.write_evidence(data.as_object_mut().unwrap());
    }
    if let Some((zone, branches)) = &recovery.new_pipe {
        data["operation"] = json!("create_pipe");
        data["zone"] = json!(zone.to_string());
        data["pipe"] = json!(recovery.parent_pipe.to_string());
        data["branches"] = pipe_branches_json(branches);
        data["members"] = data["branches"][0]["members"].clone();
    }
    Some(data)
}

fn project_failure(
    report: &mut Map<String, Value>,
    err: ProjectWriteError,
    spec: Option<&BranchCreateSpec>,
) -> Failure {
    if let Some(recovery) = recovery_json(&err, spec) {
        report.insert("recovery".into(), recovery);
    }
    Failure::Refused {
        op: match &err {
            ProjectWriteError::Batch(batch) => Some(batch.op),
            _ => None,
        },
        message: err.to_string(),
    }
}

fn populate_branch_report(
    report: &mut Map<String, Value>,
    r: &ProjectBranchReport,
    spec: &BranchCreateSpec,
) {
    report.insert("primary_dbno".into(), json!(r.primary_dbno));
    report.insert(
        "primary_path".into(),
        json!(r.primary_path.to_string_lossy()),
    );
    report.insert("parent_pipe".into(), json!(r.parent_pipe.to_string()));
    report.insert("branch".into(), json!(r.branch.to_string()));
    report.insert(
        "members".into(),
        Value::Array(
            r.members
                .iter()
                .map(|(refno, noun)| json!({ "refno": refno.to_string(), "noun": noun }))
                .collect(),
        ),
    );
    report.insert(
        "pspe".into(),
        r.pspe.map_or(Value::Null, |p| json!(p.to_string())),
    );
    report.insert(
        "selected_hstu".into(),
        r.selected_hstu.as_ref().map_or(Value::Null, spco_json),
    );
    report.insert(
        "selected_members".into(),
        Value::Array(
            r.selected_members
                .iter()
                .map(|(idx, s)| json!({ "index": idx, "selected": spco_json(s) }))
                .collect(),
        ),
    );
    report.insert(
        "head_connection".into(),
        r.head_connection
            .as_ref()
            .map_or(Value::Null, |cp| conn_point_json(cp, &spec.head)),
    );
    report.insert(
        "tail_connection".into(),
        r.tail_connection
            .as_ref()
            .map_or(Value::Null, |cp| conn_point_json(cp, &spec.tail)),
    );
    report.insert(
        "catalogues_mounted".into(),
        Value::Array(
            r.catalogues_mounted
                .iter()
                .map(|p| json!(p.to_string_lossy()))
                .collect(),
        ),
    );
    report.insert(
        "peer_commits".into(),
        Value::Array(r.peer_commits.iter().map(peer_commit_json).collect()),
    );
    report.insert(
        "one_way_notices".into(),
        Value::Array(r.one_way_notices.iter().map(one_way_json).collect()),
    );
    if let Some(commit) = &r.primary_commit {
        report.insert(
            "primary_appended_sha256".into(),
            json!(commit.report.appended_sha256),
        );
        report.insert("commit".into(), commit_json(commit));
        report.insert("spatial".into(), spatial_report_json(&commit.spatial));
        report.insert(
            "branch_entries".into(),
            branch_entries_report_json(&commit.spatial),
        );
    } else if let Some(spatial) = &r.staged_spatial {
        report.insert("commit".into(), Value::Null);
        report.insert("spatial".into(), spatial_report_json(spatial));
        report.insert("branch_entries".into(), branch_entries_report_json(spatial));
    }
}

fn populate_batch_report(
    report: &mut Map<String, Value>,
    r: &ProjectBatchReport,
    applied: &mut AppliedBatch,
) {
    report.insert("primary_dbno".into(), json!(r.dbno));
    report.insert("primary_path".into(), json!(r.path.to_string_lossy()));
    report.insert(
        "catalogues_mounted".into(),
        Value::Array(
            r.catalogues_mounted
                .iter()
                .map(|p| json!(p.to_string_lossy()))
                .collect(),
        ),
    );
    *applied = r.applied.clone();
    if let Some(commit) = &r.commit {
        report.insert("commit".into(), commit_json(commit));
        report.insert("spatial".into(), spatial_report_json(&commit.spatial));
        report.insert(
            "branch_entries".into(),
            branch_entries_report_json(&commit.spatial),
        );
    } else if let Some(spatial) = &r.staged_spatial {
        report.insert("commit".into(), Value::Null);
        report.insert("spatial".into(), spatial_report_json(spatial));
        report.insert("branch_entries".into(), branch_entries_report_json(spatial));
    }
}

fn run_project(args: &ProjectArgs, out: &mut Run) -> Result<(), Failure> {
    out.report.insert("project".into(), json!(args.project));
    out.report.insert("mdb".into(), json!(args.mdb));
    out.report
        .insert("ops_file".into(), json!(args.ops.to_string_lossy()));
    out.report.insert("dry_run".into(), json!(args.dry_run));
    out.report.insert(
        "peer_policy".into(),
        json!(peer_policy_name(args.peer_policy)),
    );
    out.report.insert(
        "spatial_policy".into(),
        json!(spatial_policy_name(args.spatial)),
    );

    let payload = read_project_payload(args)?;
    let (json_user, json_comment) = match &payload {
        ProjectPayload::Reconnect { user, comment, .. }
        | ProjectPayload::CreatePipe { user, comment, .. }
        | ProjectPayload::CreateBranch { user, comment, .. } => (user.clone(), comment.clone()),
        ProjectPayload::Batch { batch } => (batch.user.clone(), batch.comment.clone()),
    };
    let user = args
        .user
        .clone()
        .or(json_user)
        .unwrap_or_else(|| DEFAULT_USER.to_string());
    let comment = args.comment.clone().or(json_comment).unwrap_or_else(|| {
        args.ops
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "e3d-write project-apply".to_string())
    });
    out.report.insert("user".into(), json!(user));
    out.report.insert("comment".into(), json!(comment));

    let mut config = ProjectOpenConfig::new(
        args.roots.clone(),
        args.project.clone(),
        args.mdb.clone(),
        args.schema.clone(),
    );
    config.base_sesno = args.base;
    config.on_clash = args.on_clash;
    config.spatial = args.spatial;
    config.peer_policy = args.peer_policy;
    config.load_dictionary = args.dictionary;

    let mut ctx =
        ProjectContext::open(&config).map_err(|e| Failure::Setup(format!("open project: {e}")))?;
    if matches!(&payload,ProjectPayload::Batch {..}){
        if args.journal.is_some(){return Err(Failure::Usage("project journals require a branch, pipe or reconnect operation".into()))}
    }else if !args.dry_run{
        let path = args.journal.clone().unwrap_or_else(|| {
            // The report can be moved after collection. Never reuse the
            // previous log when a caller recycles its report name.
            let mut path = args.report.as_ref().unwrap_or(&args.ops).as_os_str().to_os_string();
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default().as_nanos();
            path.push(format!(".{}-{stamp:x}.journal.jsonl", std::process::id()));
            PathBuf::from(path)
        });
        out.report.insert("journal".into(), json!(path));
        ctx = ctx.with_journal(path);
    }
    let req = SessionRequest {
        user: &user,
        comment: &comment,
        clock: None,
    };

    match payload {
        ProjectPayload::Reconnect { target, spec, .. } => {
            out.report.insert("kind".into(), json!("reconnect_nozzle"));
            let (result, ports) = ctx.reconnect_with_ports(&target, &spec, &config, &req, args.dry_run)
                .map_err(|e| project_failure(&mut out.report, e, None))?;
            let data = &mut out.report;
            result.change.write_evidence(data);
            data.insert("reconnect_evidence".into(), json!("reconnect/2"));
            data.insert("reconnect_ports".into(), ports);
            data.insert("primary_dbno".into(), json!(result.primary_dbno));
            data.insert("primary_path".into(), json!(result.primary_path.to_string_lossy()));
            data.insert("branch".into(), json!(result.branch.to_string()));
            data.insert("parent_pipe".into(), json!(result.parent_pipe.to_string()));
            data.insert("peer_commits".into(), Value::Array(result.peer_commits.iter().map(peer_commit_json).collect()));
            data.insert("one_way_notices".into(), json!([]));
            data.insert("catalogues_mounted".into(), json!(ctx.catalogue_paths));
            data.insert("commit".into(), result.primary_commit.as_ref().map_or(Value::Null, commit_json));
            if let Some(c) = &result.primary_commit {
                data.insert("primary_appended_sha256".into(), json!(c.report.appended_sha256));
            }
            if let Some(spatial) = result.staged_spatial.as_ref().or_else(|| result.primary_commit.as_ref().map(|c| &c.spatial)) {
                data.insert("spatial".into(), spatial_report_json(spatial));
                data.insert("branch_entries".into(), branch_entries_report_json(spatial));
            }
            out.say(format!("e3d-write project-apply: {} BRAN {} {:?} {} -> {}",
                if args.dry_run { "dry-run" } else { "reconnected" }, result.branch,
                result.change.end, result.change.old_nozzle, result.change.new_nozzle));
        }
        ProjectPayload::CreatePipe { zone, spec, additional, .. } => {
            let report = ctx.create_pipe_with_branches(&zone, &spec, &additional, &config, &req, args.dry_run)
                .map_err(|e| project_failure(&mut out.report, e, Some(&spec.branch)))?;
            populate_branch_report(&mut out.report, &report.branch, &spec.branch);
            out.report.insert("kind".into(), json!("create_pipe"));
            out.report.insert("zone".into(), json!(report.zone.to_string()));
            out.report.insert("pipe".into(), json!(report.pipe.to_string()));
            out.report.insert("branches".into(), pipe_branches_json(&report.branches));
            out.say(format!("e3d-write project-apply: {} PIPE {} BRAN {} under ZONE {}",
                if args.dry_run { "dry-run" } else { "created" },
                report.pipe, report.branch.branch, report.zone));
        }
        ProjectPayload::CreateBranch { parent, spec, .. } => {
            let report = ctx
                .create_branch(&parent, &spec, &config, &req, args.dry_run)
                .map_err(|e| project_failure(&mut out.report, e, Some(&spec)))?;
            populate_branch_report(&mut out.report, &report, &spec);
            out.say(format!(
                "e3d-write project-apply: {} {} under PIPE {} (db {})",
                if report.dry_run { "dry-run" } else { "created" },
                report.branch,
                report.parent_pipe,
                report.primary_dbno
            ));
            out.say(format!("  primary path     : {}", report.primary_path.display()));
            if let Some(hstu) = &report.selected_hstu {
                out.say(format!("  selected HSTU    : {}", hstu.spco));
            }
            for peer in &report.peer_commits {
                out.say(format!(
                    "  peer commit      : db {} session {}",
                    peer.dbno, peer.commit.written.sesno
                ));
            }
            for notice in &report.one_way_notices {
                out.say(format!(
                    "  one-way notice   : {} (db {}): {}",
                    notice.target, notice.dbno, notice.reason
                ));
            }
            if let Some(commit) = &report.primary_commit {
                out.say(format!(
                    "wrote session {} to {}",
                    commit.report.written.sesno,
                    report.primary_path.display()
                ));
            }
        }
        ProjectPayload::Batch { batch } => {
            let report = ctx
                .apply_batch(args.target.as_ref(), &batch, &config, &req, args.dry_run)
                .map_err(|e| project_failure(&mut out.report, e, None))?;
            populate_batch_report(&mut out.report, &report, &mut out.applied);
            // The requested peer policy is process configuration. Ordinary
            // batches never issue a second database commit.
            out.report.insert("peer_policy_applied".into(), json!(false));
            out.say(format!(
                "e3d-write project-apply: batch {} instruction(s) on db {}",
                out.applied.ops.len(),
                report.dbno
            ));
            if let Some(commit) = &report.commit {
                out.say(format!(
                    "wrote session {} to {}",
                    commit.report.written.sesno,
                    report.path.display()
                ));
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    if std::env::args_os().skip(1).eq([std::ffi::OsStr::new("--version")]) {
        println!("{} {}", env!("CARGO_BIN_NAME"), env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let mut argv = std::env::args().skip(1).peekable();
    if argv.peek().map(String::as_str) == Some("work") {
        return work::command(argv.skip(1));
    }
    if argv.peek().map(String::as_str) == Some("project-restore-copy") {
        return project_restore::command(argv.skip(1));
    }
    if argv.peek().is_some_and(|s| s.starts_with("project-connection-")) {
        return project_connection::command(&argv.next().unwrap(), argv);
    }
    if argv.peek().is_some_and(|s| s.starts_with("project-change-")) {
        return project_change::command(&argv.next().unwrap(), argv);
    }
    if argv.peek().is_some_and(|s| s.starts_with("project-move-")) {
        return equipment_move::command(&argv.next().unwrap(), argv);
    }
    if argv.peek().is_some_and(|s| s.starts_with("equipment-")) {
        let cmd = argv.next().unwrap();
        return equipment::command(&cmd, argv);
    }
    if argv.peek().map(String::as_str) == Some("load") {
        return load_main(argv.skip(1));
    }
    if argv.peek().map(String::as_str) == Some("create") {
        return create_main(argv.skip(1));
    }
    let command = match parse_command_from(argv) {
        Ok(cmd) => cmd,
        Err(failure) => {
            eprintln!("e3d-write: {}", failure.message());
            return failure.exit_code();
        }
    };
    let mut out = Run {
        report: Map::new(),
        applied: AppliedBatch::default(),
        lines: Vec::new(),
    };
    let report_file = match command.report_path() {
        Some(path) => match report::create(path) {
            Ok(file) => Some((path, file)),
            Err(error) => {
                eprintln!(
                    "e3d-write: cannot create new report {}: {error}. No database write attempted.",
                    path.display()
                );
                return ExitCode::FAILURE;
            }
        },
        None => None,
    };
    let outcome = match &command {
        Command::Apply(args) => run(args, &mut out),
        Command::ProjectApply(args) => run_project(args, &mut out),
    };
    let mut report = out.report;
    report.insert(
        "ops".into(),
        Value::Array(out.applied.ops.iter().map(applied_op_json).collect()),
    );
    let mut code = match &outcome {
        Ok(()) => {
            report.insert("error".into(), Value::Null);
            ExitCode::SUCCESS
        }
        Err(failure) => {
            let op = match failure {
                Failure::Refused { op, .. } => *op,
                _ => None,
            };
            report.insert(
                "error".into(),
                json!({ "op": op, "message": failure.message() }),
            );
            failure.exit_code()
        }
    };
    if let Some((path, file)) = report_file {
        let report = Value::Object(report);
        match report::save(file, &report) {
            Ok(()) => out
                .lines
                .push(format!("  report           : {}", path.display())),
            Err(error) => {
                report::failure(std::io::stderr().lock(), path, error, report);
                if outcome.is_ok() {
                    code = ExitCode::FAILURE;
                }
            }
        }
    }
    if let Err(failure) = &outcome {
        let _ = writeln!(std::io::stderr().lock(), "e3d-write: {}", failure.message());
    }
    print_lines(out.lines);
    code
}

fn print_lines(lines: Vec<String>) {
    let mut stdout = std::io::stdout().lock();
    for line in lines {
        if writeln!(stdout, "{line}").is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    use e3d_io::write::{BranchRecovery, WriteError};

    fn peer(dbno: u32) -> PendingPeer {
        PendingPeer {
            dbno,
            path: PathBuf::from(format!("ams{dbno}")),
            targets: vec![RefNo::new(16384 + dbno, 57710)],
            staged_sesno: 12,
            appended_sha256: "a".repeat(64),
        }
    }

    fn recovery() -> Box<BranchRecovery> {
        Box::new(BranchRecovery {
            branch: RefNo::new(24383, 66459),
            parent_pipe: RefNo::new(24383, 66458),
            new_pipe: None,
            reconnect: None,
            head_connection: None,
            tail_connection: None,
            primary_path: "ams7999".into(),
            primary_appended_sha256: "b".repeat(64),
            committed_peers: vec![],
            failed_peer: None,
            unattempted_peers: vec![peer(7998)],
            rollback_failures: vec![],
            one_way_notices: vec![],
        })
    }

    fn failure_json(error: ProjectWriteError) -> Value {
        let message = error.to_string();
        let mut report = Map::new();
        let failure = project_failure(&mut report, error, None);
        assert_eq!(failure.message(), message);
        assert!(matches!(failure, Failure::Refused { op: None, .. }));
        assert_eq!(failure.exit_code(), ExitCode::FAILURE);
        Value::Object(report)
    }

    #[test]
    fn partial_commit_lists_the_actual_branch_and_every_pending_target() {
        let mut recovery = recovery();
        recovery.failed_peer = Some(peer(7997));
        let report = failure_json(ProjectWriteError::PartialCommit {
            primary_dbno: 7999,
            primary_sesno: 16,
            committed_peers: vec![],
            failed_peer_dbno: 7997,
            detail: "sync failed".into(),
            recovery,
        });
        let r = &report["recovery"];
        assert_eq!(r["kind"], "partial_commit");
        assert_eq!(r["detail"], "sync failed");
        assert_eq!(r["primary_status"], "committed");
        assert_eq!(r["primary_dbno"], 7999);
        assert_eq!(r["primary_sesno"], 16);
        assert_eq!(r["branch"], "24383/66459");
        assert_eq!(r["failed_peer"]["targets"], json!(["24381/57710"]));
        assert_eq!(r["failed_peer"]["staged_sesno"], 12);
        assert_eq!(r["unattempted_peers"][0]["dbno"], 7998);
        assert_eq!(r["unattempted_peers"][0]["targets"], json!(["24382/57710"]));
        assert_eq!(r["committed_peers"], json!([]));
    }

    #[test]
    fn journal_errors_preserve_the_operation_and_unattempted_peers() {
        for (phase, dbno, final_confirmation) in [
            ("published", 7999, false),
            ("publishing", 7998, false),
            ("published", 7999, true),
        ] {
            let mut recovery = recovery();
            if final_confirmation {
                recovery.unattempted_peers.clear();
            }
            let report = failure_json(ProjectWriteError::PublicationJournal {
                primary_dbno: 7999,
                primary_sesno: 16,
                operation_id: "operation-1".into(),
                journal: PathBuf::from("operation-1.jsonl").into_boxed_path(),
                phase,
                dbno,
                detail: "sync failed".into(),
                recovery,
            });
            let r = &report["recovery"];
            let expected = if final_confirmation {
                "journal_confirmation_uncertain"
            } else {
                "partial_commit"
            };
            assert_eq!(r["kind"], expected);
            assert_eq!(r["primary_status"], "committed");
            assert_eq!(r["operation_id"], "operation-1");
            assert_eq!(r["journal"], "operation-1.jsonl");
            assert_eq!(r["journal_phase"], phase);
            assert_eq!(r["journal_dbno"], dbno);
            assert_eq!(r["replay_allowed"], false);
            assert_eq!(r["failed_peer"], Value::Null);
            assert_eq!(
                r["unattempted_peers"].as_array().unwrap().is_empty(),
                final_confirmation
            );
        }
    }

    #[test]
    fn primary_io_error_does_not_claim_a_commit() {
        let report = failure_json(ProjectWriteError::PrimaryCommitUncertain {
            primary_dbno: 7999,
            primary_sesno: 16,
            source: WriteError::CommitUncertain {
                sesno: 16,
                source: Box::new(WriteError::Io {
                    path: "ams7999".into(),
                    source: std::io::Error::other("sync failed"),
                }),
            },
            recovery: recovery(),
        });
        let r = &report["recovery"];
        assert_eq!(r["kind"], "primary_commit_uncertain");
        assert_eq!(r["primary_status"], "verify");
        assert_eq!(r["failed_peer"], Value::Null);
        assert_eq!(r["unattempted_peers"][0]["dbno"], 7998);
    }

    #[test]
    fn rollback_failure_includes_the_original_refusal_and_file() {
        let report = failure_json(ProjectWriteError::Rollback {
            cause: Some(Box::new(ProjectWriteError::DbUnbound { dbno: 1, name: "missing".into() })),
            failures: vec![RollbackFailure {
                dbno: 7997,
                path: "ams7997".into(),
                error: WriteError::Moved { path: "ams7997".into(), expected: 8, found: 9 },
            }],
        });
        let r = &report["recovery"];
        assert_eq!(r["kind"], "rollback_failed");
        assert!(r["cause"].as_str().unwrap().contains("missing"));
        assert_eq!(r["rollback_failures"][0]["dbno"], 7997);
        assert_eq!(r["rollback_failures"][0]["path"], "ams7997");
        assert!(r["rollback_failures"][0]["message"].as_str().unwrap().contains("LSPGNO"));
    }
}

#[cfg(test)]
mod spatial_tests {
    use super::*;
    use proptest::prelude::*;

    fn args(extra: &[&str]) -> Result<Args, Failure> {
        parse_args_from(
            ["apply", "--db", "absent-db", "--ops", "absent-ops"]
                .into_iter()
                .chain(extra.iter().copied())
                .map(str::to_owned),
        )
    }

    #[test]
    fn policy_default_help_and_usage_errors() {
        assert_eq!(
            args(&[]).unwrap_or_else(|_| panic!("default")).spatial,
            SpatialPolicy::Require
        );
        assert!(APPLY_USAGE.contains("require|skip|off"));
        assert!(PROJECT_USAGE.contains("require-both|allow-one-way"));
        for extra in [vec!["--spatial"], vec!["--spatial", "unknown"]] {
            assert!(matches!(args(&extra), Err(Failure::Usage(_))));
        }
    }

    #[test]
    fn project_apply_cli_parsing_validates_flags() {
        let parsed = parse_command_from(
            [
                "project-apply",
                "--root",
                "r1",
                "--root",
                "r2",
                "--project",
                "AMS",
                "--mdb",
                "/ALL",
                "--target",
                "24383/66458",
                "--ops",
                "ops.json",
                "--peer-policy",
                "allow-one-way",
                "--dry-run",
            ]
            .into_iter()
            .map(str::to_owned),
        )
        .expect("project-apply parses");
        let Command::ProjectApply(pa) = parsed else {
            panic!("expected ProjectApply");
        };
        assert_eq!(pa.roots.len(), 2);
        assert_eq!(pa.project, "AMS");
        assert_eq!(pa.mdb, "/ALL");
        assert_eq!(
            pa.target,
            Some(DesignTarget::RefNo(RefNo::new(24383, 66458)))
        );
        assert_eq!(pa.peer_policy, PeerWritePolicy::AllowOneWay);
        assert!(pa.dry_run);

        let missing_root = parse_command_from(
            [
                "project-apply",
                "--project",
                "AMS",
                "--mdb",
                "/ALL",
                "--ops",
                "ops.json",
            ]
            .into_iter()
            .map(str::to_owned),
        );
        assert!(matches!(missing_root, Err(Failure::Usage(_))));
    }

    proptest! {
        #[test]
        fn policy_parsing_matches_only_the_three_values(text in "[a-z-]{0,16}") {
            let result = args(&["--spatial", &text]);
            prop_assert_eq!(result.is_ok(), matches!(text.as_str(), "require" | "skip" | "off"));
        }

        // Feature: write-path-phase-4-branch-spamap, Property 23: CLI `--catalogue` 校验（解析部分）
        #[test]
        fn catalogue_flag_combines_in_order_and_rejects_missing_value(
            cats in prop::collection::vec("[a-z0-9_./-]{1,20}", 0..=5),
            dry_run in any::<bool>(),
            policy_idx in 0usize..3,
            base_opt in prop::option::of(1u32..2000),
            writer_wins in any::<bool>(),
            dangling_catalogue in any::<bool>(),
        ) {
            let mut argv: Vec<String> = vec![
                "apply".into(),
                "--db".into(),
                "some-db".into(),
                "--ops".into(),
                "some-ops.json".into(),
            ];
            let policy_str = ["require", "skip", "off"][policy_idx];
            argv.push("--spatial".into());
            argv.push(policy_str.into());
            if dry_run {
                argv.push("--dry-run".into());
            }
            if let Some(b) = base_opt {
                argv.push("--base".into());
                argv.push(b.to_string());
            }
            argv.push("--on-clash".into());
            argv.push(if writer_wins { "writer-wins" } else { "refuse" }.into());
            for c in &cats {
                argv.push("--catalogue".into());
                argv.push(c.clone());
            }
            if dangling_catalogue {
                argv.push("--catalogue".into());
            }

            let parsed = parse_args_from(argv);
            if dangling_catalogue {
                prop_assert!(
                    matches!(parsed, Err(Failure::Usage(_))),
                    "expected Usage on dangling --catalogue"
                );
            } else {
                let parsed = parsed.expect("valid CLI flags parse");
                let expected_paths: Vec<PathBuf> = cats.iter().map(PathBuf::from).collect();
                prop_assert_eq!(parsed.catalogues, expected_paths);
                prop_assert_eq!(parsed.dry_run, dry_run);
                prop_assert_eq!(parsed.base, base_opt);
            }
        }
    }

    #[test]
    fn policy_values_and_aabb_types_are_explicit() {
        for (text, policy) in [
            ("require", SpatialPolicy::Require),
            ("skip", SpatialPolicy::Skip),
            ("off", SpatialPolicy::Off),
        ] {
            assert_eq!(
                args(&["--spatial", text])
                    .unwrap_or_else(|_| panic!("policy"))
                    .spatial,
                policy
            );
        }
        // JSON has no NaN/Infinity literal; overflowing exponent must fail too.
        for text in [
            "[NaN,0,0,1,1,1]",
            "[Infinity,0,0,1,1,1]",
            "[1e999,0,0,1,1,1]",
        ] {
            assert!(serde_json::from_str::<Value>(text).is_err());
        }
    }

    #[test]
    fn parse_utc_offset_rejects_internal_signs_and_overflow() {
        assert_eq!(parse_utc_offset("+08:00"), Some(8 * 3600));
        assert_eq!(parse_utc_offset("-05:30"), Some(-(5 * 3600 + 30 * 60)));
        assert_eq!(parse_utc_offset("+14:00"), Some(14 * 3600));
        assert_eq!(parse_utc_offset("+-100:00"), None);
        assert_eq!(parse_utc_offset("+08:-30"), None);
        assert_eq!(parse_utc_offset("+-9999999999999999:00"), None);
        assert_eq!(parse_utc_offset("+15:00"), None);
        assert_eq!(parse_utc_offset("+08:60"), None);
        assert_eq!(parse_utc_offset("+:00"), None);
    }
}
