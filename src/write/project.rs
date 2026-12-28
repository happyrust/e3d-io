//! Project-level write coordinator (`AMS` / MDB routing, hierarchy validation,
//! `SPEC` auto-selection, cross-DB `HREF`/`TREF` connection, and ordered
//! multi-DB commits after staging).

mod pipe;
mod equipment_move;
use equipment_move::ConnectionScope;
pub use equipment_move::{verify_project_connection, ProjectConnection, EquipmentMovePlan, ProjectChange, restore_project_backups, restore_project_copy, verify_equipment_move, verify_project_change};
mod outlet;
mod participants;
use participants::Participants;
#[cfg(all(test, windows))]
pub(super) mod connection_tests;
mod reconnect;
pub use reconnect::{ElbowRotation, NozzleEnd, ProjectReconnectReport, ReconnectChange, ReconnectSpec};
mod staged;
mod journal;
use journal::ProjectJournal;

/// Load a checksummed, ordered project journal without opening any recorded path.
pub fn read_journal(path: &std::path::Path) -> Result<Vec<serde_json::Value>, ProjectWriteError> {
    super::equipment::storage::read_log(path).map_err(|e| ProjectWriteError::Journal(e.to_string()))
}
use staged::StagedBranch;
pub use staged::{BranchRecovery, PendingPeer, RollbackFailure};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use e3d_attlib::db1_hash;

use crate::core_rules::RuleSet;
use crate::db_element::{DbElementError, DbSet};
use crate::mdb::{
    find_sys_file, locate_code, locate_project_folder, scan_roots, BoundDb, DeclarationError,
    DesignTarget, LocateFailure, MdbBinding, MdbDeclaration, ResolvedDesignTarget,
    TargetResolveError, DEFAULT_ROOT_SCAN_TIMEOUT, DESI_STYP,
};
use crate::record::descriptor::DescriptorValue;
use crate::record::template::{StorageLayout, TemplateLoadError, TemplateProvider};
use crate::refno::RefNo;
use crate::schema::{SchemaError, SchemaPack};
use crate::session::SessionSelector;
use crate::spatial::aabb::{ChainComposer, FrameOutcome, WorldFrame};
use crate::spatial::branch::catalogue::CatalogueSource;
use crate::spatial::branch::geometry::BranchGeometry;
use crate::spatial::branch::ElementPPoint;
use crate::spatial::state::ReadState;
use crate::spatial::{SpatialPolicy, SpatialReport};
use crate::{E3dReaderError, ReadOnlyEngine};

use super::batch::{
    apply_batch_checked, AppliedBatch, BatchApplyError, BatchOp, BatchPosition, BatchSpec,
    BatchTarget, ElementRef,
};
use super::dictionary::{Dictionary, DictionaryLoadError};
use super::hierarchy::{validate_parent_child, HierarchyError};
use super::merge::OnClash;
use super::spec_select::{select_head_tube, select_spco, SelectedSpco, SpecQuery, SpecSelectError};
use super::transaction::{MemberPosition, Transaction, TransactionCommit, TransactionError};
use super::{CommitReport, SessionRequest, StagedSession, WriteError};

/// The attributes E3D 3.1 copies from a PIPE to a BRAN created under it, besides `PSPE`
/// (live runs, docs/evidence/2026-12-08-n1-prototype-a-bran-under-pipe.md). `TPRESS` and
/// `PLANU` carry the same dictionary cascade flag and are not copied.
/// The four texts at the end are in the order E3D's new record holds them, seen on one PIPE;
/// it is neither that PIPE's own order nor the dictionary's.
const INHERITED_FROM_PIPE: [&str; 14] = [
    "ISPE", "TSPE", "TEMP", "PRES", "LNTP", "CCEN", "CCLA", "BUIL", "SHOP", "DELDSG", "DUTY",
    "INSC", "DSCO", "PTSP",
];

/// How cross-DB `HREF`/`TREF` connection handles a read-only, unbound,
/// compact, multi-extent, or locked peer database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PeerWritePolicy {
    /// Require both the branch DB and every peer `CREF` DB to be writable and
    /// stageable; if either fails, roll back and commit nothing.
    #[default]
    RequireBoth,
    /// If the peer DB cannot be written (read-only, `LREFO`, locked, etc.),
    /// still write `HREF`/`TREF` on the branch side and emit a notice.
    /// A failed rollback, an occupied CREF or an unreadable target is fatal.
    /// Without the peer lock, vacancy is only known at the last read.
    AllowOneWay,
}

/// Configuration for opening a [`ProjectContext`] and executing project writes.
#[derive(Debug, Clone)]
pub struct ProjectOpenConfig {
    pub roots: Vec<PathBuf>,
    pub project: String,
    pub mdb: String,
    pub schema: PathBuf,
    pub base_sesno: Option<u32>,
    pub on_clash: OnClash,
    pub spatial: SpatialPolicy,
    pub peer_policy: PeerWritePolicy,
    pub load_dictionary: bool,
}

impl ProjectOpenConfig {
    pub fn new(
        roots: Vec<PathBuf>,
        project: impl Into<String>,
        mdb: impl Into<String>,
        schema: impl Into<PathBuf>,
    ) -> Self {
        Self {
            roots,
            project: project.into(),
            mdb: mdb.into(),
            schema: schema.into(),
            base_sesno: None,
            on_clash: OnClash::Refuse,
            spatial: SpatialPolicy::Require,
            peer_policy: PeerWritePolicy::RequireBoth,
            load_dictionary: true,
        }
    }
}

/// World-space pose, bore, and connection type resolved from a peer element P point.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedConnectionPoint {
    pub target: RefNo,
    pub dbno: u32,
    pub noun: String,
    pub ppoint_number: i32,
    pub world_pos_mm: [f64; 3],
    pub world_dir: [f64; 3],
    pub bore_mm: f64,
    pub connection: Option<String>,
}

/// Specification for a `BRAN` head or tail end.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub enum BranchEndSpec {
    /// No explicit head/tail values set beyond template defaults.
    Unset,
    /// Caller supplies a finite pose in the owner frame, positive finite bore and
    /// optional connection code. The direction must have finite, nonzero length.
    Explicit {
        pos_mm: [f64; 3],
        dir: [f64; 3],
        bore_mm: f64,
        connection: Option<String>,
    },
    /// Automatically resolve world pose, bore, and `PCON` from `target`'s P point,
    /// set `HREF`/`TREF`, and optionally write `CREF = bran` on the peer element.
    ConnectTo {
        target: DesignTarget,
        ppoint: Option<i32>,
        write_peer_cref: bool,
    },
}

/// Specification for one member (`FTUB`, `ELBO`, …) inserted under the new `BRAN`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BranchMemberSpec {
    pub noun: String,
    pub name: Option<String>,
    pub pos_mm: [f64; 3],
    pub ori_deg: Option<[f64; 3]>,
    pub spec_query: Option<SpecQuery>,
    pub spre: Option<RefNo>,
    pub lstu: Option<RefNo>,
    pub arrive: Option<i32>,
    pub leave: Option<i32>,
    /// Additional member fields. Use `pos_mm` and `lstu` for position and tube
    /// selection. Explicit member fields and SPEC selection take exclusive ownership.
    pub extra_attrs: BTreeMap<String, String>,
}

impl BranchMemberSpec {
    pub fn new(noun: impl Into<String>, pos_mm: [f64; 3]) -> Self {
        Self {
            noun: noun.into(),
            name: None,
            pos_mm,
            ori_deg: None,
            spec_query: None,
            spre: None,
            lstu: None,
            arrive: None,
            leave: None,
            extra_attrs: BTreeMap::new(),
        }
    }
}

/// Declarative specification for creating a `BRAN` (and optional members) under a `PIPE`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BranchCreateSpec {
    pub name: Option<String>,
    pub pspe: Option<DesignTarget>,
    pub head: BranchEndSpec,
    pub tail: BranchEndSpec,
    pub hstu: Option<RefNo>,
    pub members: Vec<BranchMemberSpec>,
    /// Additional fields, including overrides of inherited PIPE values. Use the
    /// dedicated fields for PSPE, HSTU, connections and any configured end.
    pub extra_attrs: BTreeMap<String, String>,
}

impl Default for BranchCreateSpec {
    fn default() -> Self {
        Self {
            name: None,
            pspe: None,
            head: BranchEndSpec::Unset,
            tail: BranchEndSpec::Unset,
            hstu: None,
            members: Vec::new(),
            extra_attrs: BTreeMap::new(),
        }
    }
}

impl BranchCreateSpec {
    fn validate_geometry(&self) -> Result<(), ProjectWriteError> {
        use ProjectWriteError::InvalidGeometry;
        for (side, end) in [("head", &self.head), ("tail", &self.tail)] {
            if let BranchEndSpec::Explicit {
                pos_mm,
                dir,
                bore_mm,
                ..
            } = end
            {
                if !pos_mm.iter().all(|n| n.is_finite()) {
                    return Err(InvalidGeometry {
                        field: format!("{side}.pos"),
                        reason: "坐标必须是有限数",
                    });
                }
                // Match the direction used by the spatial walk, without changing stored values.
                if crate::spatial::aabb::normalize(*dir, 0.0).is_none() {
                    return Err(InvalidGeometry {
                        field: format!("{side}.dir"),
                        reason: "方向向量必须有非零的有限长度",
                    });
                }
                if !bore_mm.is_finite() || *bore_mm <= 0.0 {
                    return Err(InvalidGeometry {
                        field: format!("{side}.bore"),
                        reason: "孔径必须是有限正数",
                    });
                }
            }
        }
        for (i, member) in self.members.iter().enumerate() {
            for (key, values) in [("pos", Some(member.pos_mm)), ("ori", member.ori_deg)] {
                if values.is_some_and(|v| v.iter().any(|n| !n.is_finite())) {
                    return Err(InvalidGeometry {
                        field: format!("members[{i}].{key}"),
                        reason: "各分量必须是有限数",
                    });
                }
            }
        }
        Ok(())
    }

    // Resolve names exactly as Transaction::set does. A branch reference must come
    // from ConnectTo so the endpoint, peer request and recovery report agree.
    fn validate_extras(&self) -> Result<(), ProjectWriteError> {
        fn check(
            scope: &str,
            attrs: &BTreeMap<String, String>,
            fields: &[(&[&str], bool)],
        ) -> Result<(), ProjectWriteError> {
            check_extra_attr_keys(scope, attrs)?;
            for key in attrs.keys() {
                let hash = db1_hash(key);
                if fields.iter().any(|(names, reserved)| {
                    *reserved && names.iter().any(|name| db1_hash(name) == hash)
                }) {
                    return Err(ProjectWriteError::ConflictingExtraAttr {
                        scope: scope.to_owned(),
                        key: key.clone(),
                    });
                }
            }
            Ok(())
        }
        check(
            "extra_attrs",
            &self.extra_attrs,
            &[
                (&["HREF", "TREF", "PSPE", "HSTU"], true),
                (&["NAME"], self.name.is_some()),
                (
                    &["HPOS", "HDIR", "HBOR", "HCON", "LHEA"],
                    !matches!(self.head, BranchEndSpec::Unset),
                ),
                (
                    &["TPOS", "TDIR", "TBOR", "TCON", "LTAI"],
                    !matches!(self.tail, BranchEndSpec::Unset),
                ),
            ],
        )?;
        for (idx, m) in self.members.iter().enumerate() {
            check(
                &format!("members[{idx}].extra_attrs"),
                &m.extra_attrs,
                &[
                    (&["POS", "POSI", "LSTU"], true),
                    (&["NAME"], m.name.is_some()),
                    (&["ORI", "ORIL"], m.ori_deg.is_some()),
                    (&["SPRE"], m.spre.is_some() || m.spec_query.is_some()),
                    (&["ARRI"], m.arrive.is_some()),
                    (&["LEAV"], m.leave.is_some()),
                ],
            )?;
        }
        Ok(())
    }
}

/// Recorded when [`PeerWritePolicy::AllowOneWay`] skipped writing `CREF` on a peer DB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneWayPeerNotice {
    pub target: RefNo,
    pub dbno: u32,
    pub reason: String,
}

/// Committed peer database record produced during cross-DB `CREF` write-back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerCommitRecord {
    pub dbno: u32,
    pub path: PathBuf,
    pub targets: Vec<RefNo>,
    pub commit: CommitReport,
}

/// One named pipe under a ZONE and its first branch, published in one design session.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PipeCreateSpec {
    pub name: String,
    pub pspe: DesignTarget,
    pub branch: BranchCreateSpec,
}

#[derive(Debug, Clone)]
pub struct ProjectPipeReport {
    pub zone: RefNo,
    pub pipe: RefNo,
    pub branch: ProjectBranchReport,
    /// All BRANs in request order. The first also supplies the legacy report fields.
    pub branches: Vec<PipeBranchReport>,
}

#[derive(Debug, Clone)]
pub struct PipeBranchReport {
    pub branch: RefNo,
    pub members: Vec<(RefNo, String)>,
    pub head_connection: Option<ResolvedConnectionPoint>,
    pub tail_connection: Option<ResolvedConnectionPoint>,
    pub write_cref: [bool; 2],
    pub selected_hstu: Option<SelectedSpco>,
    pub selected_members: Vec<(usize, SelectedSpco)>,
}

#[derive(Default)]
struct Connections {
    pending_tees: HashMap<String, RefNo>,
    owners: HashMap<RefNo, RefNo>,
    writes: Participants,
    notices: Vec<OneWayPeerNotice>,
}

struct CreateDraft<'a> {
    transaction: Transaction<'a>,
    primary_path: PathBuf,
    protection: outlet::ConnectionGuards,
    zone: RefNo,
    parent_pipe: RefNo,
    pspe: Option<RefNo>,
    branches: Vec<PipeBranchReport>,
    connections: Connections,
}

struct BranchParent<'a> {
    pipe: RefNo,
    pspe: Option<RefNo>,
    inherited: &'a [(&'static str, DescriptorValue)],
    frame: WorldFrame,
    new_pipe: bool,
    policy: PeerWritePolicy,
}

/// Full structured report from [`ProjectContext::create_branch`].
#[derive(Debug, Clone)]
pub struct ProjectBranchReport {
    pub primary_dbno: u32,
    pub primary_path: PathBuf,
    pub parent_pipe: RefNo,
    pub branch: RefNo,
    pub members: Vec<(RefNo, String)>,
    pub pspe: Option<RefNo>,
    pub selected_hstu: Option<SelectedSpco>,
    pub selected_members: Vec<(usize, SelectedSpco)>,
    pub head_connection: Option<ResolvedConnectionPoint>,
    pub tail_connection: Option<ResolvedConnectionPoint>,
    pub catalogues_mounted: Vec<PathBuf>,
    pub primary_commit: Option<TransactionCommit>,
    pub staged_spatial: Option<SpatialReport>,
    pub peer_commits: Vec<PeerCommitRecord>,
    pub one_way_notices: Vec<OneWayPeerNotice>,
    pub dry_run: bool,
}

/// Full structured report from [`ProjectContext::apply_batch`].
#[derive(Debug, Clone)]
pub struct ProjectBatchReport {
    pub dbno: u32,
    pub path: PathBuf,
    pub applied: AppliedBatch,
    pub catalogues_mounted: Vec<PathBuf>,
    pub commit: Option<TransactionCommit>,
    pub staged_spatial: Option<SpatialReport>,
    pub dry_run: bool,
}

/// Errors raised by project-level MDB routing and write coordination.
#[derive(Debug, thiserror::Error)]
pub enum ProjectWriteError {
    #[error("equipment move stopped: {reason}; inspect journal {journal}, do not replay")]
    MoveUncertain { journal: PathBuf, reason: String },
    #[error("equipment move: {0}")]
    InvalidMove(String),
    #[error("project journal: {0}")]
    Journal(String),
    #[error("invalid pipe specification: {0}")]
    InvalidPipe(String),
    #[error("定位项目失败：{0}")]
    Locate(#[from] LocateFailure),
    #[error("目录 {dir} 中存在多个项目代号（{codes}），请显式传入项目代号")]
    AmbiguousProjectCode { dir: String, codes: String },
    #[error("在项目目录 {dirs:?} 下找不到 {code}sys 文件")]
    SysMissing { code: String, dirs: Vec<PathBuf> },
    #[error("读取 MDB 声明失败：{0}")]
    Declaration(#[from] DeclarationError),
    #[error("在 {sys} 中找不到名为 {mdb:?} 的 MDB（可用：{available}）")]
    MdbNotFound {
        sys: PathBuf,
        mdb: String,
        available: String,
    },
    #[error("绑定 MDB 文件失败：{0}")]
    Bind(#[from] crate::mdb::BindError),
    #[error(transparent)]
    Target(#[from] TargetResolveError),
    #[error("在当前 MDB 的目录库中找不到 SPEC {target}")]
    SpecNotFound { target: String },
    #[error("元素 {refno} 不是 SPEC，实际类型为 {noun}")]
    NotASpec { refno: RefNo, noun: String },
    #[error("计算父节点 {parent} 的世界坐标系失败：{detail}")]
    ParentFrame { parent: RefNo, detail: String },
    /// A database returned success, but recording its confirmation or the next
    /// attempt failed. Rollback was attempted only on peers not yet committed.
    #[error("主库 {primary_dbno} 已写入会话 {primary_sesno}，操作 {operation_id} 的库 {dbno} 日志记录 {phase} 失败：{detail}。{recovery}")]
    PublicationJournal {
        primary_dbno: u32,
        primary_sesno: u32,
        operation_id: Box<str>,
        journal: Box<Path>,
        phase: &'static str,
        dbno: u32,
        detail: String,
        recovery: Box<BranchRecovery>,
    },
    /// Read back the failed peer before repairing any missing CREF. Replaying
    /// create_branch would attempt to create another BRAN.
    #[error("多库部分提交：主库 {primary_dbno} 已写入会话 {primary_sesno}，已提交对端库 {committed_peers:?}，对端库 {failed_peer_dbno} 提交失败，需核实：{detail}。{recovery}")]
    PartialCommit {
        primary_dbno: u32,
        primary_sesno: u32,
        committed_peers: Vec<u32>,
        failed_peer_dbno: u32,
        detail: String,
        recovery: Box<BranchRecovery>,
    },
    #[error("主库 {primary_dbno} 的会话 {primary_sesno} 提交结果待核实：{source}。{recovery}")]
    PrimaryCommitUncertain {
        primary_dbno: u32,
        primary_sesno: u32,
        #[source]
        source: WriteError,
        recovery: Box<BranchRecovery>,
    },
    #[error("{}，回滚失败：{}", .cause.as_deref().map(ToString::to_string).unwrap_or_else(|| "dry-run".into()), staged::describe_failures(.failures))]
    Rollback {
        #[source]
        cause: Option<Box<ProjectWriteError>>,
        failures: Vec<RollbackFailure>,
    },
    #[error("库 {dbno}（{name}）为只读或 reference-only，禁止写入")]
    ReadOnlyDb { dbno: u32, name: String },
    #[error("库 {dbno}（{name}）未绑定到磁盘文件")]
    DbUnbound { dbno: u32, name: String },
    #[error("库 {dbno}（{}）包含 {extents} 个 extent，当前只支持单 extent（extent 1）写入", path.display())]
    MultiExtentUnsupported {
        dbno: u32,
        path: PathBuf,
        extents: usize,
    },
    #[error("元素 {refno}（{role}）为 compact 存储布局，当前项目写路径拒绝改写")]
    CompactRecordUnsupported { refno: RefNo, role: &'static str },
    #[error(transparent)]
    Hierarchy(#[from] HierarchyError),
    #[error(transparent)]
    SpecSelect(#[from] SpecSelectError),
    #[error("解析目标 {target} 的连接点 P{ppoint} 失败：{detail}")]
    ConnectionPoint {
        target: RefNo,
        ppoint: i32,
        detail: String,
    },
    #[error("跨库连接对端节点 {target}（库 {dbno}）不可写：{reason}")]
    PeerNotWritable {
        target: RefNo,
        dbno: u32,
        reason: String,
    },
    #[error("批量操作缺少可执行的设计库目标（请提供目标节点或至少一条带可解析属主的指令）")]
    NoBatchTarget,
    #[error("批量指令跨越了多个设计库（{first_dbno} 与 {other_dbno}），project-apply 单次仅支持写一个主设计库")]
    MultipleTargetDbs { first_dbno: u32, other_dbno: u32 },
    #[error("批量指令执行失败：{0}")]
    Batch(#[from] BatchApplyError),
    #[error("打开 schema 失败：{0}")]
    Schema(#[from] SchemaError),
    #[error("加载模板失败：{0}")]
    Template(#[from] TemplateLoadError),
    #[error("加载字典失败：{0}")]
    Dictionary(#[from] DictionaryLoadError),
    #[error("读写数据库要素失败：{0}")]
    DbElement(#[from] DbElementError),
    #[error("读取数据库失败：{0}")]
    Read(#[from] E3dReaderError),
    #[error("事务失败：{0}")]
    Transaction(#[from] TransactionError),
    #[error("写盘失败：{0}")]
    Write(#[from] WriteError),
    #[error("文件 I/O 失败：{0}")]
    Io(#[from] std::io::Error),
    #[error("{field} 无效，{reason}")]
    InvalidGeometry { field: String, reason: &'static str },
    #[error("{scope} 中的 {key:?} 与分支或成员的专用字段冲突，请用对应字段设置连接、选型或属性")]
    ConflictingExtraAttr { scope: String, key: String },
    #[error("{scope} 中属性键 {first:?} 与 {second:?} 大小写不同但指向同一属性，拒绝写入")]
    DuplicateExtraAttr {
        scope: String,
        first: String,
        second: String,
    },
}

/// Reject keys that differ only in case: they resolve to one attribute, so the stored value
/// would depend on map iteration order rather than on anything the caller chose.
pub fn check_extra_attr_keys(
    scope: &str,
    attrs: &BTreeMap<String, String>,
) -> Result<(), ProjectWriteError> {
    let mut seen: HashMap<u32, &str> = HashMap::new();
    for key in attrs.keys() {
        if let Some(first) = seen.insert(db1_hash(key), key) {
            return Err(ProjectWriteError::DuplicateExtraAttr {
                scope: scope.to_string(),
                first: first.to_string(),
                second: key.clone(),
            });
        }
    }
    Ok(())
}

/// Bound E3D project + MDB context ready for project-level read routing and writes.
pub struct ProjectContext {
    connection_inputs: BTreeMap<u32, super::integrity::DesignFile>,
    connection_catalogues: Vec<(u32, PathBuf, String)>,
    journal_path: Option<PathBuf>,
    pub schema: SchemaPack,
    pub location_code: String,
    pub mdb_name: String,
    pub binding: MdbBinding,
    pub db_set: Arc<DbSet>,
    pub catalogue: CatalogueSource,
    pub catalogue_paths: Vec<PathBuf>,
    pub dictionary: Option<Dictionary>,
}

impl ProjectContext {
    /// Reserve a fresh log on the first real branch, pipe or reconnection write.
    /// Dry runs do not create recovery records.
    pub fn with_journal(mut self, path: impl Into<PathBuf>) -> Self {
        self.journal_path = Some(path.into());
        self
    }

    /// Scan roots, locate the project, bind the requested MDB, open its `DbSet`,
    /// eagerly mount all MDB-declared `CATA` DBs, and load the schema dictionary.
    pub fn open(config: &ProjectOpenConfig) -> Result<Self, ProjectWriteError> {
        let schema = SchemaPack::open(&config.schema)?;
        let scans = scan_roots(&config.roots, DEFAULT_ROOT_SCAN_TIMEOUT);
        let location = locate_code(&scans, &config.project)
            .or_else(|_| locate_project_folder(&scans, &config.project))?;
        if location.code.contains('+') {
            return Err(ProjectWriteError::AmbiguousProjectCode {
                dir: location.project_dir.display().to_string(),
                codes: location.code,
            });
        }
        let sys = find_sys_file(&location.db_dirs, &location.code).ok_or_else(|| {
            ProjectWriteError::SysMissing {
                code: location.code.clone(),
                dirs: location.db_dirs.clone(),
            }
        })?;

        let declaration = match MdbDeclaration::read(&schema, &sys, &config.mdb)? {
            Some(decl) => decl,
            None => {
                let available = MdbDeclaration::mdb_names(&schema, &sys)
                    .map(|list| {
                        list.into_iter()
                            .map(|(_, name)| name)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_else(|_| "<unavailable>".to_string());
                return Err(ProjectWriteError::MdbNotFound {
                    sys,
                    mdb: config.mdb.clone(),
                    available,
                });
            }
        };

        let binding = MdbBinding::bind(&declaration, &location.code, &location.db_dirs, &scans)?;
        Self::from_binding(config, schema, location.code, binding)
    }

    fn from_binding(
        config: &ProjectOpenConfig,
        schema: SchemaPack,
        code: String,
        binding: MdbBinding,
    ) -> Result<Self, ProjectWriteError> {
        let connection_inputs = binding.design_databases().into_iter()
            .map(|(n, path)| (n, super::integrity::DesignFile::new(path)))
            .collect();
        let (db_set, _problems) = binding.open_db_set(&schema)?;

        let mut catalogue = CatalogueSource::new(&schema)
            .map_err(|e| ProjectWriteError::Transaction(TransactionError::Spatial(e.into())))?;
        let mut catalogue_paths = Vec::new();
        let mut connection_catalogues = Vec::new();
        for (dbno, path) in binding.catalogue_databases() {
            let file = std::fs::File::open(path)?;
            let identity = super::equipment::storage::file_id(&file)
                .map_err(|e| ProjectWriteError::InvalidPipe(e.to_string()))?;
            connection_catalogues.push((dbno,path.to_path_buf(),identity));
            catalogue
                .mount(path)
                .map_err(|e| ProjectWriteError::Transaction(TransactionError::Spatial(e.into())))?;
            catalogue_paths.push(path.to_path_buf());
        }

        let dictionary = if config.load_dictionary {
            Dictionary::from_pack(&schema)?
        } else {
            None
        };

        Ok(Self {
            schema,
            connection_inputs,
            connection_catalogues,
            journal_path: None,
            location_code: code,
            mdb_name: config.mdb.clone(),
            binding,
            db_set,
            catalogue,
            catalogue_paths,
            dictionary,
        })
    }

    /// Resolve a `RefNo` or `/NAME` element inside this MDB's `DESI` databases.
    pub fn resolve_target(
        &self,
        target: &DesignTarget,
    ) -> Result<ResolvedDesignTarget<'_>, ProjectWriteError> {
        Ok(self.binding.resolve_design_target(target)?)
    }

    /// Resolve a `SPEC` (`RefNo` or `/NAME`) across the MDB's mounted `CATA` databases.
    pub fn resolve_spec(&self, target: &DesignTarget) -> Result<RefNo, ProjectWriteError> {
        match target {
            DesignTarget::RefNo(refno) => {
                let el = self.db_set.element(*refno);
                if !el.exists()? {
                    return Err(ProjectWriteError::SpecNotFound {
                        target: target.to_string(),
                    });
                }
                let noun = el.element_type()?;
                if noun != "SPEC" {
                    return Err(ProjectWriteError::NotASpec {
                        refno: *refno,
                        noun,
                    });
                }
                Ok(*refno)
            }
            DesignTarget::Name(name) => {
                // E3D MDB resolves named SPECs by CURD order: the first declared CATA DB
                // wins when multiple catalogue DBs define the same spec name (e.g. /A1A in
                // AMS dbno 7000 shadows ACP dbno 7004).
                for (_dbno, path) in self.binding.catalogue_databases() {
                    let mut engine = ReadOnlyEngine::open(path)?;
                    if let Some(refno) = engine.find_by_name(name)? {
                        let el = self.db_set.element(refno);
                        if el.element_type().is_ok_and(|t| t == "SPEC") {
                            return Ok(refno);
                        }
                    }
                }
                Err(ProjectWriteError::SpecNotFound {
                    target: name.clone(),
                })
            }
        }
    }

    /// Evaluate world-space pose, bore, and `PCON` of `target`'s P point (`ppoint`, default 1).
    pub fn evaluate_connection_point(
        &self,
        target: &DesignTarget,
        ppoint: Option<i32>,
    ) -> Result<ResolvedConnectionPoint, ProjectWriteError> {
        let resolved = self.resolve_target(target)?;
        let path = resolved
            .db
            .path
            .as_deref()
            .ok_or_else(|| ProjectWriteError::DbUnbound {
                dbno: resolved.db.declared.dbno,
                name: resolved.db.declared.name.clone(),
            })?;
        let ppoint_number = ppoint.unwrap_or(1);
        let state = self.open_read_state(path, SessionSelector::Latest)?;
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(rules);
        let reader = BranchGeometry::new(rules, &self.catalogue, &composer)
            .with_templates(state.templates());
        self.connection_point_in(&reader, &state, resolved.refno, ppoint_number)
    }

    fn connection_point_in(
        &self,
        reader: &BranchGeometry<'_>,
        state: &ReadState,
        id: RefNo,
        ppoint_number: i32,
    ) -> Result<ResolvedConnectionPoint, ProjectWriteError> {
        let ep: ElementPPoint = reader
            .element_p_point(state, id, ppoint_number)
            .map_err(|e| ProjectWriteError::ConnectionPoint {
                target: id,
                ppoint: ppoint_number,
                detail: e.to_string(),
            })?;
        let noun = self.db_set.element(id).element_type()?;
        Ok(ResolvedConnectionPoint {
            target: id,
            dbno: id.dbno(),
            noun,
            ppoint_number,
            world_pos_mm: ep.point.position_mm,
            world_dir: ep.point.direction,
            bore_mm: ep.point.bore_mm,
            connection: ep.connection,
        })
    }

    /// Create a `BRAN` (with optional `SPEC` selection, cross-DB `HREF`/`TREF` auto-connection,
    /// and member components) under `parent` (`PIPE`), strictly validating hierarchy and
    /// staging all writable peers before committing the primary, then each peer in DB number order.
    pub fn create_branch(
        &self,
        parent: &DesignTarget,
        spec: &BranchCreateSpec,
        config: &ProjectOpenConfig,
        request: &SessionRequest<'_>,
        dry_run: bool,
    ) -> Result<ProjectBranchReport, ProjectWriteError> {
        self.create_branch_in(parent, spec, None, config, request, dry_run)
            .map(|(_, r, _)| r)
    }

    /// Resolve the ZONE using the MDB and stage PIPE, BRAN, members and all requested CREFs together.
    pub fn create_pipe(
        &self,
        zone: &DesignTarget,
        spec: &PipeCreateSpec,
        config: &ProjectOpenConfig,
        request: &SessionRequest<'_>,
        dry_run: bool,
    ) -> Result<ProjectPipeReport, ProjectWriteError> {
        self.create_pipe_with_branches(zone, spec, &[], config, request, dry_run)
    }

    /// Add further branches in the same transaction. A later branch can
    /// refer to a named TEE on an earlier branch via its third port.
    pub fn create_pipe_with_branches(
        &self,
        zone: &DesignTarget,
        spec: &PipeCreateSpec,
        additional: &[BranchCreateSpec],
        config: &ProjectOpenConfig,
        request: &SessionRequest<'_>,
        dry_run: bool,
    ) -> Result<ProjectPipeReport, ProjectWriteError> {
        let (zone, branch, branches) = self.create_branch_in(
            zone,
            &spec.branch,
            Some((spec, additional)),
            config,
            request,
            dry_run,
        )?;
        Ok(ProjectPipeReport {
            zone,
            pipe: branch.parent_pipe,
            branch,
            branches,
        })
    }

    fn prepare_creation<'a>(
        &'a self,
        parent: &DesignTarget,
        spec: &BranchCreateSpec,
        new_pipe: Option<(&PipeCreateSpec, &[BranchCreateSpec])>,
        config: &ProjectOpenConfig,
        primary_templates: &'a mut TemplateProvider,
        managed: Option<ConnectionScope<'_>>,
    ) -> Result<CreateDraft<'a>, ProjectWriteError> {
        let pipe = new_pipe.map(|(p, _)| p);
        let additional = new_pipe.map_or(&[][..], |(_, b)| b);
        for branch in std::iter::once(spec).chain(additional) {
            branch.validate_extras()?;
            branch.validate_geometry()?;
            if pipe.is_some() {
                if branch.pspe.is_some() {
                    return Err(ProjectWriteError::InvalidPipe(
                        "specify PSPE on the pipe only".into(),
                    ));
                }
                if matches!(branch.head, BranchEndSpec::Unset)
                    || matches!(branch.tail, BranchEndSpec::Unset)
                {
                    return Err(ProjectWriteError::InvalidPipe(
                        "both branch ends are required".into(),
                    ));
                }
            }
            for m in &branch.members {
                validate_parent_child("BRAN", &m.noun)?;
            }
        }
        if let Some(pipe) = pipe {
            let mut names = HashSet::new();
            for label in std::iter::once(&pipe.name).chain(
                std::iter::once(spec).chain(additional).flat_map(|b| {
                    b.name
                        .iter()
                        .chain(b.members.iter().filter_map(|m| m.name.as_ref()))
                }),
            ) {
                if !label.starts_with('/')
                    || label.trim_matches('/').is_empty()
                    || label.chars().any(char::is_whitespace)
                    || !names.insert(label.to_ascii_uppercase())
                {
                    return Err(ProjectWriteError::InvalidPipe(format!(
                        "invalid or repeated element name: {label}"
                    )));
                }
            }
            for member in std::iter::once(spec)
                .chain(additional)
                .flat_map(|b| &b.members)
            {
                if member
                    .extra_attrs
                    .keys()
                    .any(|k| db1_hash(k) == db1_hash("CREF"))
                {
                    return Err(ProjectWriteError::InvalidPipe(
                        "CREF must come from a connection".into(),
                    ));
                }
            }
        }
        let resolved_parent = self.resolve_target(parent)?;
        let parent_refno = resolved_parent.refno;
        let primary_db = resolved_parent.db;
        let primary_path = self.validate_writable_single_extent(primary_db)?;

        let parent_el = self.db_set.element(parent_refno);
        let parent_noun = parent_el.element_type()?;
        if let Some(new_pipe) = pipe {
            validate_parent_child(&parent_noun, "PIPE")?;
            if !new_pipe.name.starts_with('/') || new_pipe.name.trim_matches('/').is_empty() {
                return Err(ProjectWriteError::InvalidPipe(
                    "expected a named /PIPE".into(),
                ));
            }
        } else {
            validate_parent_child(&parent_noun, "BRAN")?;
        }
        let primary_selector = config
            .base_sesno
            .map(SessionSelector::Exact)
            .unwrap_or(SessionSelector::Latest);
        let needs_parent_frame = pipe.is_some()
            || matches!(spec.head, BranchEndSpec::ConnectTo { .. })
            || matches!(spec.tail, BranchEndSpec::ConnectTo { .. });
        let parent_frame = if needs_parent_frame {
            self.connection_frame(&primary_path, parent_refno, primary_selector)?
        } else {
            WorldFrame::WORLD
        };

        let pspe = match pipe.map(|p| &p.pspe).or(spec.pspe.as_ref()) {
            Some(target) => Some(self.resolve_spec(target)?),
            None => match parent_el.attribute("PSPE")? {
                Some(DescriptorValue::RefNo(r)) if r.is_valid() => Some(r),
                _ => None,
            },
        };

        // E3D seeds a new BRAN from its owner PIPE: it copies these attributes when the PIPE
        // holds them (docs/evidence/2026-12-08-n1-prototype-a-bran-under-pipe.md). PSPE is above.
        let mut inherited: Vec<(&'static str, DescriptorValue)> = Vec::new();
        for name in INHERITED_FROM_PIPE.into_iter().filter(|_| pipe.is_none()) {
            match parent_el.attribute(name)? {
                Some(DescriptorValue::RefNo(r)) if !r.is_valid() => {}
                Some(value) => inherited.push((name, value)),
                None => {}
            }
        }

        let mut primary_tx = self.open_transaction(
            managed.map_or(&primary_path, |scope| scope.primary),
            primary_selector,
            primary_templates,
            config,
        )?;

        if primary_tx.layout_of(parent_refno)? == StorageLayout::Compact {
            return Err(ProjectWriteError::CompactRecordUnsupported {
                refno: parent_refno,
                role: if pipe.is_some() {
                    "parent ZONE"
                } else {
                    "parent PIPE"
                },
            });
        }

        let zone = parent_refno;
        let parent_refno = if let Some(new_pipe) = pipe {
            let id = primary_tx.insert(zone, db1_hash("PIPE"), None, |_, _| Ok(()))?;
            primary_tx.reorder(id, MemberPosition::First)?;
            primary_tx.set_value(
                id,
                "PSPE",
                &DescriptorValue::RefNo(pspe.expect("resolved pipe spec")),
            )?;
            primary_tx.set(id, "NAME", &new_pipe.name)?;
            id
        } else {
            parent_refno
        };

        let parent = BranchParent {
            pipe: parent_refno,
            pspe,
            inherited: &inherited,
            frame: parent_frame,
            new_pipe: pipe.is_some(),
            policy: config.peer_policy,
        };
        let mut connections = Connections::default();
        let mut branches = Vec::with_capacity(1 + additional.len());
        for input in std::iter::once(spec).chain(additional) {
            branches.push(self.append_branch(&mut primary_tx, &parent, input, &mut connections)?);
        }
        let owners = &connections.owners;
        let pending_tees = &connections.pending_tees;
        let targets = owners
            .keys()
            .copied()
            .filter(|target| !pending_tees.values().any(|pending| pending == target));
        let protection = self.protect_connections(
            (primary_db.declared.dbno, &primary_path),
            &connections.writes.peers,
            targets,
            None,
            config.peer_policy,
            managed,
        )?;
        if !owners.is_empty() {
            if self.connection_frame(&primary_path, zone, SessionSelector::Latest)? != parent.frame {
                return Err(ProjectWriteError::InvalidPipe(format!(
                    "parent frame changed for {zone}"
                )));
            }
            self.verify_new_connections(&branches, owners, pending_tees, config)?;
        }
        Ok(CreateDraft {
            transaction: primary_tx, primary_path,
            protection,
            zone,
            parent_pipe: parent_refno,
            pspe,
            branches,
            connections,
        })
    }

    fn create_branch_in(
        &self,
        parent: &DesignTarget,
        spec: &BranchCreateSpec,
        new_pipe: Option<(&PipeCreateSpec, &[BranchCreateSpec])>,
        config: &ProjectOpenConfig,
        request: &SessionRequest<'_>,
        dry_run: bool,
    ) -> Result<(RefNo, ProjectBranchReport, Vec<PipeBranchReport>), ProjectWriteError> {
        let pipe = new_pipe.map(|(p, _)| p);
        let desvir = self.schema.template("DESI")?;
        let mut primary_templates = TemplateProvider::open(&desvir, None)?;
        let CreateDraft {
            transaction: primary_tx, primary_path, mut protection, zone, parent_pipe: parent_refno,
            pspe, mut branches, connections,
        } = self.prepare_creation(parent, spec, new_pipe, config, &mut primary_templates, None)?;
        let primary_dbno = primary_tx.dbno();
        let Connections {
            owners,
            writes: Participants { local, peers: cross_db_peers_by_db },
            notices: mut one_way_notices,
            pending_tees,
        } = connections;
        let local_crefs: Vec<_> = local.into_iter().map(|id| (id, "CREF")).collect();
        let base_sesno = primary_tx.base_sesno();
        let journal = ProjectJournal::begin(
            self.journal_path.as_deref(),
            dry_run,
            if pipe.is_some() { "create_pipe" } else { "create_branch" },
            config.peer_policy,
            &primary_path,
            &cross_db_peers_by_db,
        )?;
        let (primary_staged, reminted) = primary_tx
            .stage_connection(request, &local_crefs, protection.writer(primary_dbno)?)
            .map_err(|err| {
                ProjectWriteError::transaction_failed(primary_dbno, &primary_path, err)
            })?;
        let parent_refno = if pipe.is_some() {
            remap_refno(parent_refno, &reminted)
        } else {
            parent_refno
        };
        for row in &mut branches {
            row.branch = remap_refno(row.branch, &reminted);
            for (member, _) in &mut row.members {
                *member = remap_refno(*member, &reminted);
            }
            for point in [&mut row.head_connection, &mut row.tail_connection]
                .into_iter()
                .flatten()
            {
                if pending_tees.values().any(|id| *id == point.target) {
                    point.target = remap_refno(point.target, &reminted);
                }
            }
        }
        let first = &branches[0];
        let mut staged = StagedBranch::new(primary_dbno, first.branch, primary_staged);
        staged.journal = journal;
        staged.write_cref = first.write_cref;
        if pipe.is_some() {
            staged.new_pipe = Some((zone, branches.clone()));
        }
        for (peer_dbno, (peer_path, targets)) in cross_db_peers_by_db {
            let peer_res = (|| -> Result<StagedSession, ProjectWriteError> {
                let mut peer_templates = TemplateProvider::open(&desvir, None)?;
                let mut peer_tx = self.open_transaction_with_spatial(
                    &peer_path,
                    SessionSelector::Latest,
                    &mut peer_templates,
                    config,
                    SpatialPolicy::Off,
                )?;
                for &t in &targets {
                    if peer_tx.layout_of(t)? == StorageLayout::Compact {
                        return Err(ProjectWriteError::CompactRecordUnsupported {
                            refno: t,
                            role: "peer target",
                        });
                    }
                    let owner = remap_refno(owners[&t], &reminted);
                    peer_tx.set_value(t, "CREF", &DescriptorValue::RefNo(owner))?;
                }
                let crefs: Vec<_> = targets.iter().map(|&target| (target, "CREF")).collect();
                peer_tx
                    .stage_connection(request, &crefs, protection.writer(peer_dbno)?)
                    .map(|(staged, _)| staged)
                    .map_err(|err| {
                        ProjectWriteError::transaction_failed(peer_dbno, &peer_path, err)
                    })
            })();

            match peer_res {
                Ok(staged_peer) => {
                    staged.add_peer(peer_dbno, targets, staged_peer);
                }
                Err(err) => {
                    if config.peer_policy == PeerWritePolicy::RequireBoth
                        || matches!(
                            err,
                            ProjectWriteError::Rollback { .. }
                                | ProjectWriteError::Transaction(
                                    TransactionError::ReferenceOccupied { .. }
                                )
                        )
                    {
                        return staged.rollback(Err(err));
                    }
                    if let Err(check) = self.check_peer_vacancy(&peer_path, &targets) {
                        return staged.rollback(Err(check));
                    }
                    for target in targets {
                        one_way_notices.push(OneWayPeerNotice {
                            target,
                            dbno: peer_dbno,
                            reason: err.to_string(),
                        });
                    }
                }
            }
        }

        #[cfg(all(test, windows))]
        connection_tests::pause("checked");
        let spatial = staged.primary.spatial().clone();
        let (primary_commit, staged_spatial, peer_commits) = if dry_run {
            staged.rollback(Ok(()))?;
            (None, Some(spatial), Vec::new())
        } else {
            let (report, peers) = staged.commit(
                parent_refno,
                first.head_connection.as_ref(),
                first.tail_connection.as_ref(),
                &one_way_notices,
            )?;
            let previous = report.previous.sesno;
            let commit = TransactionCommit {
                report,
                base_sesno,
                merged_onto: (previous != base_sesno).then_some(previous),
                reminted,
                retried_after_move: false,
                spatial,
            };
            (Some(commit), None, peers)
        };

        let report = ProjectBranchReport {
            primary_dbno,
            primary_path,
            parent_pipe: parent_refno,
            branch: first.branch,
            members: first.members.clone(),
            pspe,
            selected_hstu: first.selected_hstu.clone(),
            selected_members: first.selected_members.clone(),
            head_connection: first.head_connection.clone(),
            tail_connection: first.tail_connection.clone(),
            catalogues_mounted: self.catalogue_paths.clone(),
            primary_commit,
            staged_spatial,
            peer_commits,
            one_way_notices,
            dry_run,
        };
        Ok((zone, report, branches))
    }

    fn append_branch(
        &self,
        primary_tx: &mut Transaction<'_>,
        parent: &BranchParent<'_>,
        spec: &BranchCreateSpec,
        connections: &mut Connections,
    ) -> Result<PipeBranchReport, ProjectWriteError> {
        let BranchParent {
            pipe: parent_refno,
            pspe,
            inherited,
            ..
        } = *parent;
        let mut peer_requests: Vec<(RefNo, u32, PathBuf)> = Vec::new();
        let one_way_notices = &mut connections.notices;

        let head_outcome =
            self.resolve_pipe_end(primary_tx, &spec.head, parent, &connections.pending_tees)?;
        let head_conn = head_outcome.connection;
        if let Some(req_peer) = head_outcome.peer_request {
            peer_requests.push(req_peer);
        }
        if let Some(notice) = head_outcome.one_way_notice {
            one_way_notices.push(notice);
        }
        let head_values = head_outcome.attrs;

        let tail_outcome =
            self.resolve_pipe_end(primary_tx, &spec.tail, parent, &connections.pending_tees)?;
        let tail_conn = tail_outcome.connection;
        if let Some(req_peer) = tail_outcome.peer_request {
            peer_requests.push(req_peer);
        }
        if let Some(notice) = tail_outcome.one_way_notice {
            one_way_notices.push(notice);
        }
        let tail_values = tail_outcome.attrs;
        // A shared head and tail need one reciprocal CREF, even if both request it.
        peer_requests.dedup_by_key(|(target, _, _)| *target);
        one_way_notices.dedup_by_key(|notice| notice.target);

        let (hstu, selected_hstu) = if let Some(explicit) = spec.hstu {
            if parent.new_pipe {
                let expected = select_head_tube(
                    &self.db_set,
                    pspe.expect("resolved spec"),
                    head_values.as_ref().expect("required head").bore_mm,
                )?;
                if explicit != expected.spco {
                    return Err(ProjectWriteError::InvalidPipe(format!(
                        "HSTU {explicit} conflicts with the head bore or pipe spec"
                    )));
                }
            }
            (Some(explicit), None)
        } else if let (Some(spec_ref), Some(end)) = (pspe, head_values.as_ref()) {
            let selected = select_head_tube(&self.db_set, spec_ref, end.bore_mm)?;
            (Some(selected.spco), Some(selected))
        } else {
            (None, None)
        };

        let mut resolved_members = Vec::with_capacity(spec.members.len());
        let mut selected_members = Vec::new();
        for (idx, member) in spec.members.iter().enumerate() {
            if parent.new_pipe {
                if member.spre.is_some() == member.spec_query.is_some() {
                    return Err(ProjectWriteError::InvalidPipe(format!(
                        "members[{idx}]: specify exactly one of spre or spec_query"
                    )));
                }
                if member.spec_query.as_ref().is_some_and(|q| {
                    !q.component_type.eq_ignore_ascii_case(&member.noun)
                        || q.bores_mm.is_empty()
                        || q.bores_mm.iter().any(|v| !v.is_finite() || *v <= 0.0)
                }) {
                    return Err(ProjectWriteError::InvalidPipe(format!(
                        "members[{idx}]: incompatible spec_query"
                    )));
                }
            }
            let (spre, selected) = if let Some(explicit) = member.spre {
                if parent.new_pipe
                    && !super::spec_select::component_of_spec(
                        &self.db_set,
                        pspe.expect("resolved spec"),
                        explicit,
                        &member.noun,
                    )?
                {
                    return Err(ProjectWriteError::InvalidPipe(format!(
                        "members[{idx}]: SPRE {explicit} is not a {} in this spec",
                        member.noun
                    )));
                }
                (Some(explicit), None)
            } else if let Some(query) = &member.spec_query {
                let spec_ref = pspe.ok_or_else(|| ProjectWriteError::SpecNotFound {
                    target: "<未设置 PIPE/BRAN PSPE>".to_string(),
                })?;
                let sel = select_spco(&self.db_set, spec_ref, query)?;
                (Some(sel.spco), Some(sel))
            } else {
                (None, None)
            };
            if let Some(sel) = selected {
                selected_members.push((idx, sel));
            }
            let lstu = if parent.new_pipe {
                None // the actual leave P point and its successor decide this
            } else if let Some(explicit) = member.lstu {
                Some(explicit)
            } else if let (Some(spec_ref), Some(query)) = (pspe, &member.spec_query) {
                let leave_bore = if member.noun.eq_ignore_ascii_case("REDU")
                    || query.component_type.eq_ignore_ascii_case("REDU")
                {
                    query.bores_mm.last().copied()
                } else {
                    query.bores_mm.first().copied()
                };
                if let Some(bore) = leave_bore {
                    Some(select_head_tube(&self.db_set, spec_ref, bore)?.spco)
                } else {
                    hstu
                }
            } else {
                hstu
            };
            resolved_members.push((member, spre, lstu));
        }

        let bran_noun = db1_hash("BRAN");
        let bran_refno = primary_tx.insert(parent_refno, bran_noun, None, |_, _| Ok(()))?;
        // E3D's NEW BRAN at a PIPE puts the branch first in the member list.
        primary_tx.reorder(bran_refno, MemberPosition::First)?;

        if let Some(spec_ref) = pspe {
            primary_tx.set_value(bran_refno, "PSPE", &DescriptorValue::RefNo(spec_ref))?;
        }
        // E3D names the branch after it has copied the PIPE's attributes.
        for (name, value) in inherited {
            primary_tx.set_value(bran_refno, name, value)?;
        }
        if let Some(name) = spec.name.as_deref() {
            primary_tx.set(bran_refno, "NAME", name)?;
        }
        if let Some(hstu_ref) = hstu {
            primary_tx.set_value(bran_refno, "HSTU", &DescriptorValue::RefNo(hstu_ref))?;
        }
        if let Some(head) = &head_values {
            Self::write_branch_end(primary_tx, bran_refno, true, head)?;
        }
        if let Some(tail) = &tail_values {
            Self::write_branch_end(primary_tx, bran_refno, false, tail)?;
        }
        for (k, v) in &spec.extra_attrs {
            primary_tx.set(bran_refno, k, v)?;
        }

        let deldsg_override = spec
            .extra_attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("DELDSG"))
            .map(|(_, v)| v.as_str());
        let deldsg_inherited = inherited
            .iter()
            .find(|(name, _)| *name == "DELDSG")
            .map(|(_, value)| value);
        let mut created_members = Vec::with_capacity(resolved_members.len());
        for (member, spre, lstu) in &resolved_members {
            let m_noun = db1_hash(&member.noun);
            let m_ref = primary_tx.insert(bran_refno, m_noun, None, |_, _| Ok(()))?;
            if let Some(raw) = deldsg_override {
                match primary_tx.set(m_ref, "DELDSG", raw) {
                    Ok(()) | Err(TransactionError::UnknownAttribute { .. }) => {}
                    Err(e) => return Err(e.into()),
                }
            } else if let Some(deldsg) = deldsg_inherited {
                match primary_tx.set_value(m_ref, "DELDSG", deldsg) {
                    Ok(()) | Err(TransactionError::UnknownAttribute { .. }) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            if let Some(name) = member.name.as_deref() {
                primary_tx.set(m_ref, "NAME", name)?;
            }
            primary_tx.set_value(
                m_ref,
                "POS",
                &DescriptorValue::RealArray(member.pos_mm.to_vec()),
            )?;
            primary_tx.set_value(m_ref, "POSI", &DescriptorValue::Bool(true))?;
            if let Some(ori) = member.ori_deg {
                primary_tx.set_value(m_ref, "ORI", &DescriptorValue::RealArray(ori.to_vec()))?;
                primary_tx.set_value(m_ref, "ORIL", &DescriptorValue::Bool(true))?;
            }
            if let Some(s) = spre {
                primary_tx.set_value(m_ref, "SPRE", &DescriptorValue::RefNo(*s))?;
            }
            if let Some(l) = lstu {
                primary_tx.set_value(m_ref, "LSTU", &DescriptorValue::RefNo(*l))?;
            }
            if let Some(a) = member.arrive {
                primary_tx.set_value(m_ref, "ARRI", &DescriptorValue::Int(a))?;
            }
            if let Some(l) = member.leave {
                primary_tx.set_value(m_ref, "LEAV", &DescriptorValue::Int(l))?;
            }
            for (k, v) in &member.extra_attrs {
                primary_tx.set(m_ref, k, v)?;
            }
            created_members.push((m_ref, member.noun.clone()));
        }

        if parent.new_pipe {
            let spans = primary_tx.inspect_pending(|state| {
                pipe::route(
                    state,
                    &self.catalogue,
                    &parent.frame,
                    (head_values.as_ref().unwrap(), tail_values.as_ref().unwrap()),
                    created_members.iter().zip(&spec.members).map(|((id, _), m)| (*id, m.arrive, m.leave)),
                )
            })?;
            let spec_id = pspe.expect("resolved pipe spec");
            for (i, ((id, _), member)) in created_members.iter().zip(&spec.members).enumerate() {
                let selected = match spans[i + 1] {
                    Some(tube) => select_head_tube(&self.db_set, spec_id, tube.bore)?.spco,
                    None => RefNo::new(0, 0),
                };
                if member.lstu.is_some_and(|value| value != selected) {
                    return Err(ProjectWriteError::InvalidPipe(format!(
                        "members[{i}]: LSTU conflicts with outlet"
                    )));
                }
                primary_tx.set_value(*id, "LSTU", &DescriptorValue::RefNo(selected))?;
            }
        }
        let write_cref = [&spec.head, &spec.tail].map(|e| {
            matches!(
                e,
                BranchEndSpec::ConnectTo {
                    write_peer_cref: true,
                    ..
                }
            )
        });
        for (point, reciprocal) in [head_conn.as_ref(), tail_conn.as_ref()].into_iter().zip(write_cref) {
            // Standalone create_branch permits a deliberate one-way reference.
            let Some(point) = point.filter(|_| parent.new_pipe || reciprocal) else {
                continue;
            };
            let owner = connections.owners.entry(point.target).or_insert(bran_refno);
            if *owner != bran_refno {
                return Err(ProjectWriteError::InvalidPipe(format!(
                    "multiple BRANs connect to {}",
                    point.target
                )));
            }
        }
        for (target, dbno, path) in peer_requests {
            if connections.pending_tees.values().any(|id| *id == target) {
                primary_tx.set_value(target, "CREF", &DescriptorValue::RefNo(bran_refno))?;
                continue;
            }
            if dbno == primary_tx.dbno() {
                if primary_tx.layout_of(target)? == StorageLayout::Compact {
                    match parent.policy {
                        PeerWritePolicy::RequireBoth => {
                            return Err(ProjectWriteError::CompactRecordUnsupported {
                                refno: target,
                                role: "peer target",
                            });
                        }
                        PeerWritePolicy::AllowOneWay => {
                            one_way_notices.push(OneWayPeerNotice {
                                target,
                                dbno,
                                reason: format!(
                                    "元素 {target}（peer target）为 compact 存储布局，禁止改写"
                                ),
                            });
                            continue;
                        }
                    }
                }
                let can_write_cref = self.db_set.element(target).has_attribute("CREF")?;
                if !can_write_cref {
                    match parent.policy {
                        PeerWritePolicy::RequireBoth => {
                            return Err(ProjectWriteError::PeerNotWritable {
                                target,
                                dbno,
                                reason: format!("对端节点 {target} 没有 CREF 属性"),
                            });
                        }
                        PeerWritePolicy::AllowOneWay => {
                            one_way_notices.push(OneWayPeerNotice {
                                target,
                                dbno,
                                reason: format!("对端节点 {target} 没有 CREF 属性"),
                            });
                            continue;
                        }
                    }
                }
                primary_tx.set_value(target, "CREF", &DescriptorValue::RefNo(bran_refno))?;
                primary_tx.preserve_existing_spamap(target);
            }
            connections.writes.add(primary_tx.dbno(), target, dbno, path)?;
        }

        for (m, (id, _)) in spec.members.iter().zip(&created_members) {
            if m.noun.eq_ignore_ascii_case("TEE") && m.arrive != Some(3) && m.leave != Some(3) {
                if let Some(name) = &m.name {
                    connections
                        .pending_tees
                        .insert(name.to_ascii_uppercase(), *id);
                }
            }
        }
        Ok(PipeBranchReport {
            branch: bran_refno,
            members: created_members,
            selected_hstu,
            selected_members,
            head_connection: head_conn,
            tail_connection: tail_conn,
            write_cref,
        })
    }

    fn resolve_pipe_end(
        &self,
        tx: &mut Transaction<'_>,
        end: &BranchEndSpec,
        parent: &BranchParent<'_>,
        tees: &HashMap<String, RefNo>,
    ) -> Result<ResolvedEndOutcome, ProjectWriteError> {
        if let BranchEndSpec::ConnectTo {
            target: DesignTarget::Name(name),
            ppoint,
            write_peer_cref,
        } = end
        {
            if let Some(&target) = tees.get(&name.to_ascii_uppercase()) {
                if *ppoint != Some(3) || !write_peer_cref {
                    return Err(ProjectWriteError::InvalidPipe(
                        "pending TEE requires P3 and reciprocal CREF".into(),
                    ));
                }
                let composer = ChainComposer::new(RuleSet::confirmed());
                let geometry =
                    BranchGeometry::new(RuleSet::confirmed(), &self.catalogue, &composer);
                let ep = tx.inspect_pending(|state| {
                    geometry
                        .element_p_point(state, target, 3)
                        .map_err(|e| ProjectWriteError::InvalidPipe(format!("{name} P3: {e}")))
                })?;
                let point = ep.point;
                let attrs = ResolvedEndAttrs {
                    pos_mm: parent.frame.inverse_point(point.position_mm),
                    dir: parent.frame.inverse_dir(point.direction),
                    bore_mm: point.bore_mm,
                    connection: ep.connection.clone(),
                    href_or_tref: Some(target),
                };
                let cp = ResolvedConnectionPoint {
                    target,
                    dbno: tx.dbno(),
                    noun: "TEE".into(),
                    ppoint_number: 3,
                    world_pos_mm: point.position_mm,
                    world_dir: point.direction,
                    bore_mm: point.bore_mm,
                    connection: ep.connection,
                };
                return Ok(ResolvedEndOutcome {
                    attrs: Some(attrs),
                    connection: Some(cp),
                    peer_request: Some((target, tx.dbno(), PathBuf::new())),
                    one_way_notice: None,
                });
            }
        }
        self.resolve_end_values(end, parent)
    }

    /// Execute a declarative [`BatchSpec`] against a single writable `DESI` DB
    /// resolved via `target_hint`, validating hierarchy on every `insert` and `move` op.
    pub fn apply_batch(
        &self,
        target_hint: Option<&DesignTarget>,
        batch: &BatchSpec,
        config: &ProjectOpenConfig,
        request: &SessionRequest<'_>,
        dry_run: bool,
    ) -> Result<ProjectBatchReport, ProjectWriteError> {
        let mut target_dbno: Option<u32> = None;
        if let Some(hint) = target_hint {
            let resolved = self.resolve_target(hint)?;
            target_dbno = Some(resolved.db.declared.dbno);
        }

        // A name introduced by this batch can shadow a name in another database.
        // It is never a routing hint, even if a later operation releases it.
        let mut batch_defined_names = HashSet::new();
        for op in &batch.ops {
            for r in batch_op_element_refs(op) {
                match r {
                    ElementRef::RefNo(refno) => {
                        let resolved = self.resolve_target(&DesignTarget::RefNo(*refno))?;
                        record_dbno(&mut target_dbno, resolved.db.declared.dbno)?;
                    }
                    ElementRef::Name(name)
                        if name != "/*" && !batch_defined_names.contains(name.as_str()) =>
                    {
                        match self
                            .binding
                            .resolve_design_target(&DesignTarget::Name(name.clone()))
                        {
                            Ok(resolved) => {
                                record_dbno(&mut target_dbno, resolved.db.declared.dbno)?
                            }
                            // A name in a pinned base may already have changed in the latest session.
                            Err(TargetResolveError::NotFound { problems, .. })
                                if config.base_sesno.is_some() && problems.is_empty() => {}
                            Err(error) => return Err(error.into()),
                        }
                    }
                    ElementRef::Name(_) | ElementRef::Id(_) => {}
                }
            }
            if let Some(name) = batch_assigned_name(op) {
                batch_defined_names.insert(name);
            }
        }

        let dbno = target_dbno.ok_or(ProjectWriteError::NoBatchTarget)?;
        let bound = self
            .binding
            .bound_db(dbno)
            .ok_or(TargetResolveError::DbNotInMdb {
                refno: RefNo::new(0, 0),
                dbno,
            })?;
        if bound.declared.styp != Some(DESI_STYP) {
            return Err(TargetResolveError::NotDesignDb {
                refno: RefNo::new(0, 0),
                dbno,
                styp: bound.declared.styp,
            }
            .into());
        }
        let db_path = self.validate_writable_single_extent(bound)?;
        let selector = config
            .base_sesno
            .map(SessionSelector::Exact)
            .unwrap_or(SessionSelector::Latest);
        let desvir = self.schema.template("DESI")?;
        let mut templates = TemplateProvider::open(&desvir, None)?;
        let mut tx = self.open_transaction(&db_path, selector, &mut templates, config)?;
        tx.batch_checks.bind_project(&self.binding);
        let mut applied = AppliedBatch::default();
        apply_batch_checked(
            &mut tx,
            &batch.ops,
            &mut applied,
            Self::validate_batch_target,
        )?;

        let failed = |err| ProjectWriteError::transaction_failed(dbno, &db_path, err);
        if dry_run {
            let (staged, reminted) = tx.stage_reporting(request).map_err(failed)?;
            applied.apply_reminting(&reminted);
            let spatial = staged.spatial().clone();
            staged
                .rollback()
                .map_err(|error| ProjectWriteError::Rollback {
                    cause: None,
                    failures: vec![RollbackFailure {
                        dbno,
                        path: db_path.clone(),
                        error,
                    }],
                })?;
            return Ok(ProjectBatchReport {
                dbno,
                path: db_path,
                applied,
                catalogues_mounted: self.catalogue_paths.clone(),
                commit: None,
                staged_spatial: Some(spatial),
                dry_run: true,
            });
        }

        let commit = tx.commit_reporting(request).map_err(failed)?;
        applied.apply_reminting(&commit.reminted);
        Ok(ProjectBatchReport {
            dbno,
            path: db_path,
            applied,
            catalogues_mounted: self.catalogue_paths.clone(),
            commit: Some(commit),
            staged_spatial: None,
            dry_run: false,
        })
    }

    fn check_peer_vacancy(&self, path: &Path, targets: &[RefNo]) -> Result<(), ProjectWriteError> {
        super::pages::ensure_no_pending(path).map_err(ProjectWriteError::Io)?;
        let mut engine = ReadOnlyEngine::open(path)?;
        let mut templates = TemplateProvider::open(self.schema.template("DESI")?, None)?;
        for &target in targets {
            Transaction::require_vacant_reference(&mut engine, &mut templates, target, "CREF")?;
        }
        Ok(())
    }

    fn validate_writable_single_extent(&self, db: &BoundDb) -> Result<PathBuf, ProjectWriteError> {
        if !db.declared.access.writable() {
            return Err(ProjectWriteError::ReadOnlyDb {
                dbno: db.declared.dbno,
                name: db.declared.name.clone(),
            });
        }
        let path = db
            .path
            .clone()
            .ok_or_else(|| ProjectWriteError::DbUnbound {
                dbno: db.declared.dbno,
                name: db.declared.name.clone(),
            })?;
        let engine = ReadOnlyEngine::open(&path)?;
        let extents = engine.extent_paths().len();
        if extents > 1 {
            return Err(ProjectWriteError::MultiExtentUnsupported {
                dbno: db.declared.dbno,
                path,
                extents,
            });
        }
        Ok(path)
    }

    fn open_read_state(
        &self,
        path: &Path,
        selector: SessionSelector,
    ) -> Result<ReadState, ProjectWriteError> {
        let attlib_path = self.schema.attlib()?;
        let attlib = e3d_attlib::AttlibData::parse_file(&attlib_path).map_err(|e| {
            ProjectWriteError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                e.to_string(),
            ))
        })?;
        let desvir = self.schema.template("DESI")?;
        let templates = TemplateProvider::open(&desvir, None)?;
        Ok(ReadState::open(path, selector, attlib, templates)?)
    }

    fn open_transaction<'a>(
        &'a self,
        path: &Path,
        selector: SessionSelector,
        templates: &'a mut TemplateProvider,
        config: &ProjectOpenConfig,
    ) -> Result<Transaction<'a>, ProjectWriteError> {
        self.open_transaction_with_spatial(path, selector, templates, config, config.spatial)
    }

    fn open_transaction_with_spatial<'a>(
        &'a self,
        path: &Path,
        selector: SessionSelector,
        templates: &'a mut TemplateProvider,
        config: &ProjectOpenConfig,
        spatial: SpatialPolicy,
    ) -> Result<Transaction<'a>, ProjectWriteError> {
        let mut tx = Transaction::open_at(path, selector, templates)?
            .with_on_clash(config.on_clash)
            .with_spatial(spatial);
        if let Some(dict) = &self.dictionary {
            tx = tx.with_dictionary(dict);
        }
        for cat in &self.catalogue_paths {
            tx.mount_catalogue(cat, &self.schema)?;
        }
        Ok(tx)
    }

    fn resolve_end_values(
        &self,
        end: &BranchEndSpec,
        parent: &BranchParent<'_>,
    ) -> Result<ResolvedEndOutcome, ProjectWriteError> {
        match end {
            BranchEndSpec::Unset => Ok(ResolvedEndOutcome::default()),
            BranchEndSpec::Explicit {
                pos_mm,
                dir,
                bore_mm,
                connection,
            } => Ok(ResolvedEndOutcome {
                attrs: Some(ResolvedEndAttrs {
                    pos_mm: *pos_mm,
                    dir: *dir,
                    bore_mm: *bore_mm,
                    connection: connection.clone(),
                    href_or_tref: None,
                }),
                ..Default::default()
            }),
            BranchEndSpec::ConnectTo {
                target,
                ppoint,
                write_peer_cref,
            } => {
                let cp = self.branch_connection(target, ppoint.unwrap_or(1))?;
                let local_pos = parent.frame.inverse_point(cp.world_pos_mm);
                let local_dir = parent.frame.inverse_dir(cp.world_dir);
                let mut peer_request = None;
                let mut one_way_notice = None;
                let peer_bound = self
                    .binding
                    .bound_db(cp.dbno)
                    .ok_or(TargetResolveError::DbNotInMdb {
                        refno: cp.target,
                        dbno: cp.dbno,
                    })?;
                if *write_peer_cref
                    || (parent.new_pipe && self.db_set.element(cp.target).has_attribute("CREF")?)
                {
                    let path = peer_bound.path.as_deref().ok_or_else(|| ProjectWriteError::DbUnbound {
                        dbno: cp.dbno,
                        name: peer_bound.declared.name.clone(),
                    })?;
                    self.check_peer_vacancy(path, &[cp.target])?;
                }
                if *write_peer_cref {
                    match self.validate_writable_single_extent(peer_bound) {
                        Ok(peer_path) => {
                            peer_request = Some((cp.target, cp.dbno, peer_path));
                        }
                        Err(err) => match parent.policy {
                            PeerWritePolicy::RequireBoth => {
                                return Err(ProjectWriteError::PeerNotWritable {
                                    target: cp.target,
                                    dbno: cp.dbno,
                                    reason: err.to_string(),
                                });
                            }
                            PeerWritePolicy::AllowOneWay => {
                                one_way_notice = Some(OneWayPeerNotice {
                                    target: cp.target,
                                    dbno: cp.dbno,
                                    reason: err.to_string(),
                                });
                            }
                        },
                    }
                }
                let attrs = ResolvedEndAttrs {
                    pos_mm: local_pos,
                    dir: local_dir,
                    bore_mm: cp.bore_mm,
                    connection: cp.connection.clone(),
                    href_or_tref: Some(cp.target),
                };
                Ok(ResolvedEndOutcome {
                    attrs: Some(attrs),
                    connection: Some(cp),
                    peer_request,
                    one_way_notice,
                })
            }
        }
    }

    fn validate_batch_target(
        tx: &mut Transaction<'_>,
        target: BatchTarget<'_>,
    ) -> Result<(), ProjectWriteError> {
        let check_layout = |tx: &mut Transaction<'_>,
                            refno: RefNo,
                            role: &'static str|
         -> Result<(), ProjectWriteError> {
            if tx.layout_of(refno)? == StorageLayout::Compact {
                return Err(ProjectWriteError::CompactRecordUnsupported { refno, role });
            }
            Ok(())
        };
        let check_owner =
            |tx: &mut Transaction<'_>, refno: RefNo, role| -> Result<(), ProjectWriteError> {
                if let Some(owner) = tx.owner_of(refno)?.filter(|o| o.is_valid()) {
                    check_layout(tx, owner, role)?;
                }
                Ok(())
            };

        match target {
            BatchTarget::Insert { owner, noun } => {
                validate_parent_child(&crate::db_element::noun_name(tx.noun_of(owner)?), noun)?;
                check_layout(tx, owner, "batch insert owner")
            }
            BatchTarget::Move { target, owner } => {
                validate_parent_child(
                    &crate::db_element::noun_name(tx.noun_of(owner)?),
                    &crate::db_element::noun_name(tx.noun_of(target)?),
                )?;
                check_layout(tx, target, "batch move target")?;
                check_owner(tx, target, "batch move old owner")?;
                check_layout(tx, owner, "batch move new owner")
            }
            BatchTarget::Set(r) => check_layout(tx, r, "batch set target"),
            BatchTarget::Rename(r) => check_layout(tx, r, "batch rename target"),
            BatchTarget::Delete(r) => {
                check_layout(tx, r, "batch delete target")?;
                check_owner(tx, r, "batch delete owner")
            }
            BatchTarget::Reorder(r) => {
                check_layout(tx, r, "batch reorder target")?;
                check_owner(tx, r, "batch reorder owner")
            }
            BatchTarget::Group(r) => check_layout(tx, r, "batch group target"),
        }
    }

    fn write_branch_end(
        tx: &mut Transaction<'_>,
        bran: RefNo,
        is_head: bool,
        end: &ResolvedEndAttrs,
    ) -> Result<(), TransactionError> {
        let (pos_attr, dir_attr, bor_attr, con_attr, flag_attr, ref_attr) = if is_head {
            ("HPOS", "HDIR", "HBOR", "HCON", "LHEA", "HREF")
        } else {
            ("TPOS", "TDIR", "TBOR", "TCON", "LTAI", "TREF")
        };
        tx.set_value(
            bran,
            pos_attr,
            &DescriptorValue::RealArray(end.pos_mm.to_vec()),
        )?;
        tx.set_value(
            bran,
            dir_attr,
            &DescriptorValue::RealArray(end.dir.to_vec()),
        )?;
        tx.set_value(bran, bor_attr, &DescriptorValue::Real(end.bore_mm))?;
        tx.set_value(bran, flag_attr, &DescriptorValue::Bool(true))?;
        if let Some(code) = &end.connection {
            let upper = code.trim().to_ascii_uppercase();
            if !upper.is_empty() {
                tx.set_value(
                    bran,
                    con_attr,
                    &DescriptorValue::Word {
                        raw: db1_hash(&upper),
                        text: Some(upper),
                    },
                )?;
            }
        }
        if let Some(peer) = end.href_or_tref {
            tx.set_value(bran, ref_attr, &DescriptorValue::RefNo(peer))?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct ResolvedEndOutcome {
    attrs: Option<ResolvedEndAttrs>,
    connection: Option<ResolvedConnectionPoint>,
    peer_request: Option<(RefNo, u32, PathBuf)>,
    one_way_notice: Option<OneWayPeerNotice>,
}

struct ResolvedEndAttrs {
    pos_mm: [f64; 3],
    dir: [f64; 3],
    bore_mm: f64,
    connection: Option<String>,
    href_or_tref: Option<RefNo>,
}

fn remap_refno(refno: RefNo, reminted: &[(RefNo, RefNo)]) -> RefNo {
    reminted
        .iter()
        .find(|(given, _)| *given == refno)
        .map(|(_, written)| *written)
        .unwrap_or(refno)
}

fn record_dbno(slot: &mut Option<u32>, dbno: u32) -> Result<(), ProjectWriteError> {
    match *slot {
        None => {
            *slot = Some(dbno);
            Ok(())
        }
        Some(first) if first == dbno => Ok(()),
        Some(first) => Err(ProjectWriteError::MultipleTargetDbs {
            first_dbno: first,
            other_dbno: dbno,
        }),
    }
}

fn batch_assigned_name(op: &BatchOp) -> Option<&str> {
    let (name, attrs) = match op {
        BatchOp::Rename { name, .. } => return Some(name),
        BatchOp::Insert { name, attrs, .. } => (name.as_deref(), attrs),
        BatchOp::Set { attrs, .. } => (None, attrs),
        _ => return None,
    };
    let name_hash = db1_hash("NAME");
    match attrs
        .iter()
        .rev()
        .find(|attr| db1_hash(&attr.name) == name_hash)
    {
        Some(attr) => {
            let text = attr.text.trim();
            (!text.eq_ignore_ascii_case("unset")).then(|| super::value::unquote(text))
        }
        None => name,
    }
}

fn batch_op_element_refs(op: &BatchOp) -> impl Iterator<Item = &ElementRef> {
    let (first, second, position) = match op {
        BatchOp::Insert { owner, at, .. } => (owner, None, at.as_ref()),
        BatchOp::Set { refno, .. } | BatchOp::Rename { refno, .. } | BatchOp::Delete { refno } => {
            (refno, None, None)
        }
        BatchOp::Move {
            refno, owner, at, ..
        } => (refno, Some(owner), Some(at)),
        BatchOp::Reorder { refno, at } => (refno, None, Some(at)),
        BatchOp::Reference { group, member, at } => (group, Some(member), Some(at)),
        BatchOp::Unreference { group, member } => (group, Some(member), None),
    };
    let anchor = match position {
        Some(BatchPosition::Before(r) | BatchPosition::After(r)) => Some(r),
        _ => None,
    };
    std::iter::once(first).chain(second).chain(anchor)
}
