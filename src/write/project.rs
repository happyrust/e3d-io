//! Project-level write coordinator (`AMS` / MDB routing, hierarchy validation,
//! `SPEC` auto-selection, cross-DB `HREF`/`TREF` connection, and two-phase
//! multi-DB staging/commit).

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
use crate::{ReadOnlyEngine, E3dReaderError};

use super::batch::{
    apply_batch_into, AppliedBatch, BatchApplyError, BatchOp, BatchSpec, ElementRef,
};
use super::dictionary::{Dictionary, DictionaryLoadError};
use super::hierarchy::{validate_parent_child, HierarchyError};
use super::merge::OnClash;
use super::spec_select::{
    select_head_tube, select_spco, SelectedSpco, SpecQuery, SpecSelectError,
};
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
#[derive(Debug, Clone)]
pub enum BranchEndSpec {
    /// No explicit head/tail values set beyond template defaults.
    Unset,
    /// Caller supplies explicit pose (in owner frame), bore, and optional connection code.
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
#[derive(Debug, Clone)]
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
#[derive(Debug, Clone)]
pub struct BranchCreateSpec {
    pub name: Option<String>,
    pub pspe: Option<DesignTarget>,
    pub head: BranchEndSpec,
    pub tail: BranchEndSpec,
    pub hstu: Option<RefNo>,
    pub members: Vec<BranchMemberSpec>,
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
    /// 多库提交不是原子的：主库先落盘，对端随后逐个提交，任一后续提交失败就停在这里。
    /// 已落盘的库不会回滚，字段给人工修复用：主库号与会话号、已提交的对端库、失败库与原因。
    /// `project-apply` 的 ops 由调用方持有，按这些信息对失败的库单独重放即可收敛
    /// （docs/evidence/2026-12-15-partial-commit-not-atomic.md）。
    #[error("双库提交发生部分提交：主库 {primary_dbno} 已写入会话 {primary_sesno}，已提交对端库 {committed_peers:?}，对端库 {failed_peer_dbno} 提交失败：{detail}")]
    PartialCommit {
        primary_dbno: u32,
        primary_sesno: u32,
        committed_peers: Vec<u32>,
        failed_peer_dbno: u32,
        detail: String,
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
        let (db_set, _problems) = binding.open_db_set(&schema)?;

        let mut catalogue = CatalogueSource::new(&schema)
            .map_err(|e| ProjectWriteError::Transaction(TransactionError::Spatial(e.into())))?;
        let mut catalogue_paths = Vec::new();
        for (_dbno, path) in binding.catalogue_databases() {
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
            location_code: location.code,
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
        let composer = ChainComposer::new(&rules);
        let reader = BranchGeometry::new(&rules, &self.catalogue, &composer)
            .with_templates(state.templates());
        let ep: ElementPPoint = reader
            .element_p_point(&state, resolved.refno, ppoint_number)
            .map_err(|e| ProjectWriteError::ConnectionPoint {
                target: resolved.refno,
                ppoint: ppoint_number,
                detail: e.to_string(),
            })?;
        let noun = self.db_set.element(resolved.refno).element_type()?;
        Ok(ResolvedConnectionPoint {
            target: resolved.refno,
            dbno: resolved.db.declared.dbno,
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
    /// coordinating two-phase multi-DB staging/commit when peer `CREF` lies in another DB.
    pub fn create_branch(
        &self,
        parent: &DesignTarget,
        spec: &BranchCreateSpec,
        config: &ProjectOpenConfig,
        request: &SessionRequest<'_>,
        dry_run: bool,
    ) -> Result<ProjectBranchReport, ProjectWriteError> {
        check_extra_attr_keys("extra_attrs", &spec.extra_attrs)?;
        for (idx, member) in spec.members.iter().enumerate() {
            check_extra_attr_keys(&format!("members[{idx}].extra_attrs"), &member.extra_attrs)?;
        }
        let resolved_parent = self.resolve_target(parent)?;
        let parent_refno = resolved_parent.refno;
        let primary_db = resolved_parent.db;
        let primary_path = self.validate_writable_single_extent(primary_db)?;

        let parent_el = self.db_set.element(parent_refno);
        let parent_noun = parent_el.element_type()?;
        validate_parent_child(&parent_noun, "BRAN")?;
        for m in &spec.members {
            validate_parent_child("BRAN", &m.noun)?;
        }

        let primary_selector = config
            .base_sesno
            .map(SessionSelector::Exact)
            .unwrap_or(SessionSelector::Latest);
        let needs_parent_frame = matches!(spec.head, BranchEndSpec::ConnectTo { .. })
            || matches!(spec.tail, BranchEndSpec::ConnectTo { .. });
        let parent_frame = if needs_parent_frame {
            let primary_state = self.open_read_state(&primary_path, primary_selector)?;
            let rules = RuleSet::confirmed();
            let composer = ChainComposer::new(&rules);
            match composer.world_frame(&primary_state, parent_refno) {
                Ok(FrameOutcome::Frame(frame)) => frame,
                Ok(FrameOutcome::NoWorld) => {
                    return Err(ProjectWriteError::ParentFrame {
                        parent: parent_refno,
                        detail: "祖先链未连接到 WORL".to_string(),
                    });
                }
                Ok(FrameOutcome::NeedsUnconfirmed(pending)) => {
                    return Err(ProjectWriteError::ParentFrame {
                        parent: parent_refno,
                        detail: format!("存在未坐实几何规则 {pending:?}"),
                    });
                }
                Err(e) => {
                    return Err(ProjectWriteError::ParentFrame {
                        parent: parent_refno,
                        detail: e.to_string(),
                    });
                }
            }
        } else {
            WorldFrame::WORLD
        };

        let pspe = match &spec.pspe {
            Some(target) => Some(self.resolve_spec(target)?),
            None => match parent_el.attribute("PSPE")? {
                Some(DescriptorValue::RefNo(r)) if r.is_valid() => Some(r),
                _ => None,
            },
        };

        // E3D seeds a new BRAN from its owner PIPE: it copies these attributes when the PIPE
        // holds them (docs/evidence/2026-12-08-n1-prototype-a-bran-under-pipe.md). PSPE is above.
        let mut inherited: Vec<(&str, DescriptorValue)> = Vec::new();
        for name in INHERITED_FROM_PIPE {
            match parent_el.attribute(name)? {
                Some(DescriptorValue::RefNo(r)) if !r.is_valid() => {}
                Some(value) => inherited.push((name, value)),
                None => {}
            }
        }

        let mut peer_requests: Vec<(RefNo, u32, PathBuf)> = Vec::new();
        let mut one_way_notices: Vec<OneWayPeerNotice> = Vec::new();

        let head_outcome =
            self.resolve_end_values(&spec.head, &parent_frame, config.peer_policy)?;
        let head_conn = head_outcome.connection;
        if let Some(req_peer) = head_outcome.peer_request {
            peer_requests.push(req_peer);
        }
        if let Some(notice) = head_outcome.one_way_notice {
            one_way_notices.push(notice);
        }
        let head_values = head_outcome.attrs;

        let tail_outcome =
            self.resolve_end_values(&spec.tail, &parent_frame, config.peer_policy)?;
        let tail_conn = tail_outcome.connection;
        if let Some(req_peer) = tail_outcome.peer_request {
            peer_requests.push(req_peer);
        }
        if let Some(notice) = tail_outcome.one_way_notice {
            one_way_notices.push(notice);
        }
        let tail_values = tail_outcome.attrs;

        let (hstu, selected_hstu) = if let Some(explicit) = spec.hstu {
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
            let (spre, selected) = if let Some(explicit) = member.spre {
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
            let lstu = if let Some(explicit) = member.lstu {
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

        let desvir = self.schema.template("DESI")?;
        let mut primary_templates = TemplateProvider::open(&desvir, None)?;
        let mut primary_tx = self.open_transaction(
            &primary_path,
            primary_selector,
            &mut primary_templates,
            config,
        )?;

        if primary_tx.layout_of(parent_refno)? == StorageLayout::Compact {
            return Err(ProjectWriteError::CompactRecordUnsupported {
                refno: parent_refno,
                role: "parent PIPE",
            });
        }

        let bran_noun = db1_hash("BRAN");
        let bran_refno =
            primary_tx.insert(parent_refno, bran_noun, None, |_, _| Ok(()))?;
        // E3D's NEW BRAN at a PIPE puts the branch first in the member list.
        primary_tx.reorder(bran_refno, MemberPosition::First)?;

        if let Some(spec_ref) = pspe {
            primary_tx.set_value(bran_refno, "PSPE", &DescriptorValue::RefNo(spec_ref))?;
        }
        // E3D names the branch after it has copied the PIPE's attributes.
        for (name, value) in &inherited {
            primary_tx.set_value(bran_refno, name, value)?;
        }
        if let Some(name) = spec.name.as_deref() {
            primary_tx.set(bran_refno, "NAME", name)?;
        }
        if let Some(hstu_ref) = hstu {
            primary_tx.set_value(bran_refno, "HSTU", &DescriptorValue::RefNo(hstu_ref))?;
        }
        if let Some(head) = &head_values {
            Self::write_branch_end(&mut primary_tx, bran_refno, true, head)?;
        }
        if let Some(tail) = &tail_values {
            Self::write_branch_end(&mut primary_tx, bran_refno, false, tail)?;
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

        let mut cross_db_peers_by_db: BTreeMap<u32, (PathBuf, Vec<RefNo>)> = BTreeMap::new();
        for (target, dbno, path) in peer_requests {
            if dbno == primary_db.declared.dbno {
                if primary_tx.layout_of(target)? == StorageLayout::Compact {
                    match config.peer_policy {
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
                                reason: format!("元素 {target}（peer target）为 compact 存储布局，禁止改写"),
                            });
                            continue;
                        }
                    }
                }
                let can_write_cref = self.db_set.element(target).has_attribute("CREF")?;
                if !can_write_cref {
                    match config.peer_policy {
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
            } else {
                cross_db_peers_by_db
                    .entry(dbno)
                    .or_insert_with(|| (path, Vec::new()))
                    .1
                    .push(target);
            }
        }

        let base_sesno = primary_tx.base_sesno();
        let (primary_staged, reminted) = primary_tx.stage_reporting(request)?;
        let final_bran = remap_refno(bran_refno, &reminted);
        let final_members: Vec<(RefNo, String)> = created_members
            .into_iter()
            .map(|(r, n)| (remap_refno(r, &reminted), n))
            .collect();

        let mut staged_peers: Vec<(u32, PathBuf, Vec<RefNo>, StagedSession)> = Vec::new();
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
                    peer_tx.set_value(t, "CREF", &DescriptorValue::RefNo(final_bran))?;
                }
                Ok(peer_tx.stage(request)?)
            })();

            match peer_res {
                Ok(staged_peer) => {
                    staged_peers.push((peer_dbno, peer_path, targets, staged_peer));
                }
                Err(err) => match config.peer_policy {
                    PeerWritePolicy::RequireBoth => {
                        rollback_staged_peers(staged_peers);
                        let _ = primary_staged.rollback();
                        return Err(err);
                    }
                    PeerWritePolicy::AllowOneWay => {
                        for t in targets {
                            one_way_notices.push(OneWayPeerNotice {
                                target: t,
                                dbno: peer_dbno,
                                reason: err.to_string(),
                            });
                        }
                    }
                },
            }
        }

        if dry_run {
            let spatial = primary_staged.spatial().clone();
            rollback_staged_peers(staged_peers);
            primary_staged.rollback()?;
            return Ok(ProjectBranchReport {
                primary_dbno: primary_db.declared.dbno,
                primary_path,
                parent_pipe: parent_refno,
                branch: final_bran,
                members: final_members,
                pspe,
                selected_hstu,
                selected_members,
                head_connection: head_conn,
                tail_connection: tail_conn,
                catalogues_mounted: self.catalogue_paths.clone(),
                primary_commit: None,
                staged_spatial: Some(spatial),
                peer_commits: Vec::new(),
                one_way_notices,
                dry_run: true,
            });
        }

        let primary_previous = primary_staged.previous();
        let primary_spatial = primary_staged.spatial().clone();
        let primary_report = match primary_staged.commit() {
            Ok(report) => report,
            Err(err) => {
                rollback_staged_peers(staged_peers);
                return Err(err.into());
            }
        };
        let primary_sesno = primary_report.written.sesno;
        let primary_commit = TransactionCommit {
            report: primary_report,
            base_sesno,
            merged_onto: (primary_previous.sesno != base_sesno).then_some(primary_previous.sesno),
            reminted,
            retried_after_move: false,
            spatial: primary_spatial,
        };

        let mut peer_commits = Vec::with_capacity(staged_peers.len());
        let mut peer_iter = staged_peers.into_iter();
        while let Some((peer_dbno, peer_path, targets, staged_peer)) = peer_iter.next() {
            match staged_peer.commit() {
                Ok(report) => {
                    peer_commits.push(PeerCommitRecord {
                        dbno: peer_dbno,
                        path: peer_path,
                        targets,
                        commit: report,
                    });
                }
                Err(err) => {
                    for (_, _, _, remaining) in peer_iter {
                        let _ = remaining.rollback();
                    }
                    return Err(ProjectWriteError::PartialCommit {
                        primary_dbno: primary_db.declared.dbno,
                        primary_sesno,
                        committed_peers: peer_commits.iter().map(|p| p.dbno).collect(),
                        failed_peer_dbno: peer_dbno,
                        detail: err.to_string(),
                    });
                }
            }
        }

        Ok(ProjectBranchReport {
            primary_dbno: primary_db.declared.dbno,
            primary_path,
            parent_pipe: parent_refno,
            branch: final_bran,
            members: final_members,
            pspe,
            selected_hstu,
            selected_members,
            head_connection: head_conn,
            tail_connection: tail_conn,
            catalogues_mounted: self.catalogue_paths.clone(),
            primary_commit: Some(primary_commit),
            staged_spatial: None,
            peer_commits,
            one_way_notices,
            dry_run: false,
        })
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

        let mut batch_defined_names: HashSet<String> = HashSet::new();
        for op in &batch.ops {
            for r in batch_op_element_refs(op) {
                match r {
                    ElementRef::RefNo(refno) => {
                        let resolved = self.resolve_target(&DesignTarget::RefNo(*refno))?;
                        record_dbno(&mut target_dbno, resolved.db.declared.dbno)?;
                    }
                    ElementRef::Name(name) if name != "/*" => {
                        if !batch_defined_names.contains(name) {
                            if let Ok(resolved) =
                                self.resolve_target(&DesignTarget::Name(name.clone()))
                            {
                                record_dbno(&mut target_dbno, resolved.db.declared.dbno)?;
                            }
                        }
                    }
                    ElementRef::Name(_) | ElementRef::Id(_) => {}
                }
            }
            match op {
                BatchOp::Insert { name: Some(n), .. } | BatchOp::Rename { name: n, .. } => {
                    batch_defined_names.insert(n.clone());
                }
                _ => {}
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
        self.validate_batch_preconditions(&mut tx, &batch.ops)?;

        let mut applied = AppliedBatch::default();
        apply_batch_into(&mut tx, &batch.ops, &mut applied)?;

        if dry_run {
            let (staged, reminted) = tx.stage_reporting(request)?;
            applied.apply_reminting(&reminted);
            let spatial = staged.spatial().clone();
            staged.rollback()?;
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

        let commit = tx.commit_reporting(request)?;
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
        parent_frame: &WorldFrame,
        peer_policy: PeerWritePolicy,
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
                let cp = self.evaluate_connection_point(target, *ppoint)?;
                let local_pos = parent_frame.inverse_point(cp.world_pos_mm);
                let local_dir = parent_frame.inverse_dir(cp.world_dir);
                let mut peer_request = None;
                let mut one_way_notice = None;
                if *write_peer_cref {
                    let peer_bound = self
                        .binding
                        .bound_db(cp.dbno)
                        .ok_or(TargetResolveError::DbNotInMdb {
                            refno: cp.target,
                            dbno: cp.dbno,
                        })?;
                    match self.validate_writable_single_extent(peer_bound) {
                        Ok(peer_path) => {
                            peer_request = Some((cp.target, cp.dbno, peer_path));
                        }
                        Err(err) => match peer_policy {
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

    fn validate_batch_preconditions(
        &self,
        tx: &mut Transaction<'_>,
        ops: &[BatchOp],
    ) -> Result<(), ProjectWriteError> {
        let mut id_nouns: HashMap<String, String> = HashMap::new();
        let mut name_entries: HashMap<String, (String, Option<RefNo>)> = HashMap::new();
        let mut retired_names: HashSet<String> = HashSet::new();
        let mut moved_owners: HashMap<RefNo, Option<RefNo>> = HashMap::new();

        let check_layout = |tx: &mut Transaction<'_>,
                            refno: RefNo,
                            role: &'static str|
         -> Result<(), ProjectWriteError> {
            if tx.layout_of(refno)? == StorageLayout::Compact {
                return Err(ProjectWriteError::CompactRecordUnsupported { refno, role });
            }
            Ok(())
        };

        let resolve_existing = |tx: &mut Transaction<'_>,
                                el: &ElementRef,
                                name_entries: &HashMap<String, (String, Option<RefNo>)>,
                                retired_names: &HashSet<String>|
         -> Result<Option<RefNo>, ProjectWriteError> {
            match el {
                ElementRef::RefNo(r) => Ok(Some(*r)),
                ElementRef::Name(name) if name == "/*" => Ok(tx.world()?),
                ElementRef::Name(name) => {
                    if let Some((_, existing)) = name_entries.get(name) {
                        return Ok(*existing);
                    }
                    if retired_names.contains(name) {
                        return Err(TargetResolveError::NotFound {
                            target: name.clone(),
                            problems: Vec::new(),
                        }
                        .into());
                    }
                    match tx.find_by_name(name)? {
                        Some(refno) => Ok(Some(refno)),
                        None => {
                            let resolved =
                                self.resolve_target(&DesignTarget::Name(name.clone()))?;
                            Ok(Some(resolved.refno))
                        }
                    }
                }
                ElementRef::Id(_) => Ok(None),
            }
        };

        let resolve_noun = |tx: &mut Transaction<'_>,
                            el: &ElementRef,
                            id_nouns: &HashMap<String, String>,
                            name_entries: &HashMap<String, (String, Option<RefNo>)>,
                            retired_names: &HashSet<String>|
         -> Result<String, ProjectWriteError> {
            match el {
                ElementRef::Id(id) => id_nouns.get(id).cloned().ok_or_else(|| {
                    TargetResolveError::NotFound {
                        target: format!("@{id}"),
                        problems: Vec::new(),
                    }
                    .into()
                }),
                ElementRef::Name(name) if name == "/*" => Ok("WORL".to_string()),
                ElementRef::Name(name) => {
                    if let Some((noun, _)) = name_entries.get(name) {
                        return Ok(noun.clone());
                    }
                    if retired_names.contains(name) {
                        return Err(TargetResolveError::NotFound {
                            target: name.clone(),
                            problems: Vec::new(),
                        }
                        .into());
                    }
                    if let Some(refno) = tx.find_by_name(name)? {
                        let hash = tx.draft_noun(refno, "inspect noun")?;
                        return Ok(crate::db_element::noun_name(hash));
                    }
                    let resolved = self.resolve_target(&DesignTarget::Name(name.clone()))?;
                    Ok(self.db_set.element(resolved.refno).element_type()?)
                }
                ElementRef::RefNo(r) => {
                    let hash = tx.draft_noun(*r, "inspect noun")?;
                    Ok(crate::db_element::noun_name(hash))
                }
            }
        };

        let current_owner = |tx: &mut Transaction<'_>,
                             r: RefNo,
                             moved_owners: &HashMap<RefNo, Option<RefNo>>|
         -> Result<Option<RefNo>, ProjectWriteError> {
            if let Some(&owner_opt) = moved_owners.get(&r) {
                return Ok(owner_opt);
            }
            Ok(tx.owner_of(r)?.filter(|o| o.is_valid()))
        };

        for op in ops {
            match op {
                BatchOp::Insert {
                    id,
                    owner,
                    noun,
                    name,
                    ..
                } => {
                    let parent_noun =
                        resolve_noun(tx, owner, &id_nouns, &name_entries, &retired_names)?;
                    validate_parent_child(&parent_noun, noun)?;
                    if let Some(owner_ref) =
                        resolve_existing(tx, owner, &name_entries, &retired_names)?
                    {
                        if owner_ref.is_valid() {
                            check_layout(tx, owner_ref, "batch insert owner")?;
                        }
                    }
                    let upper_noun = noun.to_ascii_uppercase();
                    if let Some(id_name) = id {
                        id_nouns.insert(id_name.clone(), upper_noun.clone());
                    }
                    if let Some(n) = name {
                        retired_names.remove(n);
                        name_entries.insert(n.clone(), (upper_noun, None));
                    }
                }
                BatchOp::Set { refno, .. } => {
                    if let Some(r) = resolve_existing(tx, refno, &name_entries, &retired_names)? {
                        check_layout(tx, r, "batch set target")?;
                    }
                }
                BatchOp::Rename { refno, name } => {
                    let noun = resolve_noun(tx, refno, &id_nouns, &name_entries, &retired_names)?;
                    let existing = resolve_existing(tx, refno, &name_entries, &retired_names)?;
                    if let Some(r) = existing {
                        check_layout(tx, r, "batch rename target")?;
                    }
                    if let ElementRef::Name(old_name) = refno {
                        name_entries.remove(old_name);
                        retired_names.insert(old_name.clone());
                    }
                    retired_names.remove(name);
                    name_entries.insert(name.clone(), (noun, existing));
                }
                BatchOp::Delete { refno } => {
                    if let Some(r) = resolve_existing(tx, refno, &name_entries, &retired_names)? {
                        check_layout(tx, r, "batch delete target")?;
                        if let Some(owner) = current_owner(tx, r, &moved_owners)? {
                            check_layout(tx, owner, "batch delete owner")?;
                        }
                    }
                }
                BatchOp::Move { refno, owner, .. } => {
                    let moved_noun =
                        resolve_noun(tx, refno, &id_nouns, &name_entries, &retired_names)?;
                    let new_owner_noun =
                        resolve_noun(tx, owner, &id_nouns, &name_entries, &retired_names)?;
                    validate_parent_child(&new_owner_noun, &moved_noun)?;
                    let existing_r = resolve_existing(tx, refno, &name_entries, &retired_names)?;
                    let existing_owner =
                        resolve_existing(tx, owner, &name_entries, &retired_names)?;
                    if let Some(r) = existing_r {
                        check_layout(tx, r, "batch move target")?;
                        if let Some(old_owner) = current_owner(tx, r, &moved_owners)? {
                            check_layout(tx, old_owner, "batch move old owner")?;
                        }
                        moved_owners.insert(r, existing_owner);
                    }
                    if let Some(o) = existing_owner {
                        if o.is_valid() {
                            check_layout(tx, o, "batch move new owner")?;
                        }
                    }
                }
                BatchOp::Reorder { refno, .. } => {
                    if let Some(r) = resolve_existing(tx, refno, &name_entries, &retired_names)? {
                        check_layout(tx, r, "batch reorder target")?;
                        if let Some(owner) = current_owner(tx, r, &moved_owners)? {
                            check_layout(tx, owner, "batch reorder owner")?;
                        }
                    }
                }
                BatchOp::Reference { group, member, .. }
                | BatchOp::Unreference { group, member } => {
                    if let Some(g) = resolve_existing(tx, group, &name_entries, &retired_names)? {
                        check_layout(tx, g, "batch group target")?;
                    }
                    let _ = resolve_existing(tx, member, &name_entries, &retired_names)?;
                }
            }
        }
        Ok(())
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
        tx.set_value(bran, pos_attr, &DescriptorValue::RealArray(end.pos_mm.to_vec()))?;
        tx.set_value(bran, dir_attr, &DescriptorValue::RealArray(end.dir.to_vec()))?;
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

fn rollback_staged_peers(peers: Vec<(u32, PathBuf, Vec<RefNo>, StagedSession)>) {
    for (_, _, _, staged) in peers {
        let _ = staged.rollback();
    }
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

fn batch_op_element_refs(op: &BatchOp) -> Vec<&ElementRef> {
    match op {
        BatchOp::Insert { owner, .. } => vec![owner],
        BatchOp::Set { refno, .. } | BatchOp::Rename { refno, .. } | BatchOp::Delete { refno } => {
            vec![refno]
        }
        BatchOp::Move { refno, owner, .. } => vec![refno, owner],
        BatchOp::Reorder { refno, .. } => vec![refno],
        BatchOp::Reference { group, member, .. } | BatchOp::Unreference { group, member } => {
            vec![group, member]
        }
    }
}
