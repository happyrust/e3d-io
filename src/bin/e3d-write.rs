//! `e3d-write` — declarative batch CLI driving [`e3d_io::write::batch`] and [`Transaction`].
//!
//! ```text
//! e3d-write apply --db <file> --ops <ops.json>
//!                 [--catalogue <file>...]
//!                 [--schema <dir>]
//!                 [--base <sesno>]
//!                 [--on-clash refuse|writer-wins]
//!                 [--spatial require|skip|off]
//!                 [--dry-run]
//!                 [--no-dictionary]
//!                 [--user <name>] [--comment <text>]
//!                 [--report <report.json>]
//! e3d-write load --db <file> --dump <stream.jsonl> [--catalogue <file>...]
//!                 [--schema <dir>] [--spatial require|skip|off]
//!                 [--renumber] [--dry-run] [--no-dictionary] [--user <name>] [--comment <text>]
//! e3d-write create --db <file> --dbno <n> [--type DESI] [--sub-type 0|1]
//!                 [--user <name>] [--creation-info <text>] [--utc-offset <+hh:mm>]
//!                 [--created-local <date> --created-utc <date>]
//!                 [--initial-local <date> --initial-utc <date>]
//! ```

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{json, Map, Value};

use e3d_io::page::PageSize;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::{SessionDate, SessionSelector};
use e3d_io::spatial::{CatalogueMountError, SpatialError, SpatialPolicy, SpatialReport};
use e3d_io::write::{
    apply_batch_into, attribute_source_ops, create_database, load_stream, AppliedBatch, AppliedOp, AppliedOpDetail,
    BatchParseError, BatchSpec, CreateRequest, Dictionary, ElementStream, LoadOptions, MemberPosition, OnClash, SessionClock, SessionRequest,
    Transaction, TransactionError,
};
use e3d_io::{ReadOnlyEngine, RefNo};

const DEFAULT_SCHEMA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31");
const DEFAULT_USER: &str = "e3dio";
const USAGE: &str = "usage: e3d-write create ... | e3d-write load ... (see --help on each), or e3d-write apply --db <file> --ops <ops.json> [--catalogue <file>...] [--schema <dir>] [--base <sesno>] \
[--on-clash refuse|writer-wins] [--spatial require|skip|off] [--dry-run] [--no-dictionary] [--user <name>] [--comment <text>] [--report <report.json>]";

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

struct Args {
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

fn parse_args() -> Result<Args, Failure> {
    parse_args_from(std::env::args().skip(1))
}

fn parse_args_from(input: impl IntoIterator<Item = String>) -> Result<Args, Failure> {
    let mut args = input.into_iter();
    match args.next().as_deref() {
        Some("apply") => {}
        Some("--help" | "-h") | None => return Err(Failure::Usage(USAGE.to_string())),
        Some(other) => {
            return Err(Failure::Usage(format!(
                "unknown command {other:?}\n{USAGE}"
            )))
        }
    }
    let mut db = None;
    let mut ops = None;
    let mut catalogues = Vec::new();
    let mut schema = None;
    let mut base = None;
    let mut on_clash = OnClash::Refuse;
    let mut spatial = SpatialPolicy::Require;
    let mut dry_run = false;
    let mut dictionary = true;
    let mut user = None;
    let mut comment = None;
    let mut report = None;
    while let Some(flag) = args.next() {
        let mut value = |what: &str| {
            args.next()
                .ok_or_else(|| Failure::Usage(format!("{flag} wants {what}\n{USAGE}")))
        };
        match flag.as_str() {
            "--db" => db = Some(PathBuf::from(value("a database file")?)),
            "--ops" => ops = Some(PathBuf::from(value("an instruction file")?)),
            "--catalogue" => catalogues.push(PathBuf::from(value("a catalogue database file")?)),
            "--schema" => schema = Some(PathBuf::from(value("a schema directory")?)),
            "--base" => {
                let text = value("a session number")?;
                base = Some(text.parse::<u32>().map_err(|_| {
                    Failure::Usage(format!("--base {text}: not a session number\n{USAGE}"))
                })?);
            }
            "--on-clash" => {
                on_clash = match value("refuse or writer-wins")?.as_str() {
                    "refuse" => OnClash::Refuse,
                    "writer-wins" => OnClash::WriterWins,
                    other => {
                        return Err(Failure::Usage(format!(
                            "--on-clash {other}: refuse or writer-wins\n{USAGE}"
                        )))
                    }
                }
            }
            "--spatial" => {
                spatial = match value("require, skip or off")?.as_str() {
                    "require" => SpatialPolicy::Require,
                    "skip" => SpatialPolicy::Skip,
                    "off" => SpatialPolicy::Off,
                    other => {
                        return Err(Failure::Usage(format!(
                            "--spatial {other}: require, skip or off\n{USAGE}"
                        )))
                    }
                }
            }
            "--dry-run" => dry_run = true,
            "--no-dictionary" => dictionary = false,
            "--user" => user = Some(value("a user name")?),
            "--comment" => comment = Some(value("a session comment")?),
            "--report" => report = Some(PathBuf::from(value("a file to write")?)),
            other => return Err(Failure::Usage(format!("unknown flag {other}\n{USAGE}"))),
        }
    }
    Ok(Args {
        db: db.ok_or_else(|| Failure::Usage(format!("--db is required\n{USAGE}")))?,
        ops: ops.ok_or_else(|| Failure::Usage(format!("--ops is required\n{USAGE}")))?,
        catalogues,
        schema: schema.unwrap_or_else(|| PathBuf::from(DEFAULT_SCHEMA)),
        base,
        on_clash,
        spatial,
        dry_run,
        dictionary,
        user,
        comment,
        report,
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
    out.report.insert(
        "commit".into(),
        json!({
            "written": { "sesno": commit.report.written.sesno, "page": commit.report.written.page.page, "end": commit.report.written.end.page },
            "previous": { "sesno": commit.report.previous.sesno, "page": commit.report.previous.page.page, "end": commit.report.previous.end.page },
            "appended_pages": commit.report.appended_pages,
            "base_sesno": commit.base_sesno,
            "merged_onto": commit.merged_onto,
            "reminted": commit.reminted.iter().map(|(given, written)| json!({ "given": given.to_string(), "written": written.to_string() })).collect::<Vec<_>>(),
            "retried_after_move": commit.retried_after_move,
        }),
    );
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
            for line in lines {
                println!("{line}");
            }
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
            for line in lines {
                println!("{line}");
            }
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
    let (mut db, mut dump, mut schema) = (None, None, PathBuf::from(DEFAULT_SCHEMA));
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

fn main() -> ExitCode {
    let mut argv = std::env::args().skip(1).peekable();
    if argv.peek().map(String::as_str) == Some("load") {
        return load_main(argv.skip(1));
    }
    if argv.peek().map(String::as_str) == Some("create") {
        return create_main(argv.skip(1));
    }
    let args = match parse_args() {
        Ok(args) => args,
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
    let outcome = run(&args, &mut out);
    let mut report = out.report;
    report.insert(
        "ops".into(),
        Value::Array(out.applied.ops.iter().map(applied_op_json).collect()),
    );
    let code = match &outcome {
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
    let mut text = String::new();
    for line in &out.lines {
        let _ = writeln!(text, "{line}");
    }
    print!("{text}");
    if let Some(path) = &args.report {
        match serde_json::to_string_pretty(&Value::Object(report))
            .map_err(|e| e.to_string())
            .and_then(|json| fs::write(path, json + "\n").map_err(|e| e.to_string()))
        {
            Ok(()) => println!("  report           : {}", path.display()),
            Err(error) => {
                eprintln!("e3d-write: writing the report {}: {error}", path.display());
                if outcome.is_ok() {
                    return ExitCode::FAILURE;
                }
            }
        }
    }
    if let Err(failure) = &outcome {
        eprintln!("e3d-write: {}", failure.message());
    }
    code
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
        assert!(USAGE.contains("require|skip|off"));
        for extra in [vec!["--spatial"], vec!["--spatial", "unknown"]] {
            assert!(matches!(args(&extra), Err(Failure::Usage(_))));
        }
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
