//! 一个 MDB 声明了哪些库：主项目 SYS 库里那只 MDB 元素的 `CURD`（搬自 gen-model
//! `data_interface::mdb_membership` 的 `read_declaration`；只读声明，不绑文件）。
//!
//! `CURD` 是权威清单，而且跨项目：AMS 的 `/ALL` 声明六个字典库，其中四个在别的项目里。靠扫项目
//! 目录挑库会两头都错（gen-model 第一次这么做时漏了 `/ALL` 声明的两个、多拿了一个没声明的），
//! 而且哪头错都不出声：字典库漏了的 UDA 读起来和没有值的 UDA 一模一样。
//!
//! `CURD` 的一项不一定是 `DB`，也可以是 `DBSET`：`openMDB` 先经 `DBL.DBF` / `DBSTL.DBSTF` 把它展开
//! （core.dll `CURRFU`）。[`expand_curd_dbsets`] 照做，库集不会被当成一条没有 `DBNO` 的声明。
//!
//! `PROJ` 是字符向量（`ACP`、`SCB`、`APS`），不是整数标志；空 = 声明它的项目自己的库。不要因为别的
//! 项目里有同号文件就换过去。
//!
//! SYS 库的结构是固定的（2026-09-12 对 E3D 2.1 与 3.1 两套安装的全部 14 个 `*sys` 库实测，0 例外）：
//! `WORL` 在 `24575/3`，MDB 世界 `MDBW`（名 `/*M`）在 [`SYS_MDB_WORLD`]，每个 MDB 元素都是它的直接成员。
//! 找一个 MDB = 读 `MDBW` 的成员表、逐个核 noun 与 `NAME`，不扫库。位置对不上就回落到按名全库扫描，
//! 并记一条问题。
//!
//! Global 项目的 MDB 在本地 SYS，`CURD` 指向的 `DB` 元素却在同目录的 GLB 库里：同目录的
//! SYS/COM/MIS/GLB 按文件头自报的库号登记，`DbSet` 按 refno 自带的库号惰性补开。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::db_element::{template_file_for, DbElementError, DbFilePin, DbFileResolver, DbSet};
use crate::meta::DbDescriptor;
use crate::record::descriptor::DescriptorValue;
use crate::refno::RefNo;
use crate::schema::SchemaPack;

/// SYS 库的 MDB 世界 `MDBW`（名 `/*M`）。`24575 = 8191 | 0x4000`：系统元素落在库的第 2 个 extent。
pub const SYS_MDB_WORLD: RefNo = RefNo::new(24575, 7);

/// 开 SYS 库要的 attlib 与模板从哪里来。
pub trait TemplateSource {
    fn attlib(&self) -> Result<PathBuf, String>;
    /// 一种库类型（`SYST`、`COMM`……）的 `*vir.dat`。
    fn template(&self, db_type: &str) -> Result<PathBuf, String>;
}

impl TemplateSource for SchemaPack {
    fn attlib(&self) -> Result<PathBuf, String> {
        SchemaPack::attlib(self).map_err(|error| error.to_string())
    }

    fn template(&self, db_type: &str) -> Result<PathBuf, String> {
        SchemaPack::template(self, db_type).map_err(|error| error.to_string())
    }
}

/// 没有清单的模板目录：`attlib.dat` 加按 E3D 命名法的 `<三字母>vir.dat`（[`template_file_for`]）。
#[derive(Debug, Clone)]
pub struct TemplateDir(pub PathBuf);

impl TemplateSource for TemplateDir {
    fn attlib(&self) -> Result<PathBuf, String> {
        let attlib = self.0.join("attlib.dat");
        if attlib.is_file() {
            Ok(attlib)
        } else {
            Err(format!("{} 不存在", attlib.display()))
        }
    }

    fn template(&self, db_type: &str) -> Result<PathBuf, String> {
        let template = template_file_for(&self.0, db_type).map_err(|error| error.to_string())?;
        if template.is_file() {
            Ok(template)
        } else {
            Err(format!("{} 不存在", template.display()))
        }
    }
}

/// 和 SYS 同目录、按文件头登记的项目元数据库类型（Global 的文件头自报 `GLOB`）。
const RUNTIME_SYS_TYPES: [&str; 5] = ["SYST", "COMM", "MISC", "GLB", "GLOB"];

/// 一个声明进 MDB 的库上取到的写权限证据。
///
/// E3D 声明面上没有显式「可写」位：`ACCESSDB` 只在收窄过访问的库上有值（AMS 整列缺席是常态），
/// `LREFO` 标 reference-only 声明。裁决按会话默认：声明进 MDB 的库可写，除非证据收窄它。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DbAccess {
    /// `ACCESSDB` 原文（`Read`/`Update`/`Multiwrite`，旧库可能 `Controlled`）。缺席不等于只读。
    pub access: Option<String>,
    /// `LREFO`：reference-only 声明。
    pub reference_only: bool,
    /// `CLAI` 原文。只留证据，不参与裁决：claim 是会话里的动态状态，不是文件面事实。
    pub claim: Option<String>,
}

impl DbAccess {
    /// 会话默认可写，`ACCESSDB=Read` 或 `LREFO` 收窄。`ACCESSDB` 的其余取值都可写。
    pub fn writable(&self) -> bool {
        if self.reference_only {
            return false;
        }
        match self.access.as_deref().map(str::trim) {
            Some(access) => !access.eq_ignore_ascii_case("read"),
            None => true,
        }
    }
}

/// `CURD`（DBSET 展开后）的一项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredDb {
    /// 在展开后的清单里的位置。重复 `UKEY` 时位置靠前的赢，所以清单不排序。
    pub curd_index: usize,
    /// SYS 里的 `DB` 元素。
    pub element: RefNo,
    /// 直接列在 `CURD` 里是 `None`；经 DBSET 带进来的是那条链，只作诊断。
    pub via: Option<String>,
    pub dbno: u32,
    /// 文件号：库文件名里的那个数。`FINO` 非零时是它，为零或缺席时等于 `DBNO`。两者不同是常事：TEST 项目
    /// `/工艺` 的 54 个库里有 15 个（`*MASTER/HVACCATA` 库号 7002、文件 `TES003`）。
    pub file_number: u32,
    /// `STYP`（1 DESI、2 CATA、8 DICT……）。缺失或不是整数时为 `None`，并记一条问题。
    pub styp: Option<i64>,
    /// `PROJ` 拼出的项目代号（大写）。`None` = 声明它的项目自己的库。
    pub project_code: Option<String>,
    /// SYS 元素的名字，如 `*MASTER/DICT`。
    pub name: String,
    pub access: DbAccess,
}

/// SYS 库里登记的一只库：一只 `DB` 元素。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredDb {
    /// `DBNO`。读不出（没有这个属性，或者存的不是数）是 `None`，登记表因此不完整。
    pub dbno: Option<u32>,
    /// 外项目代号（`PROJ`）；主项目自己的库是 `None`。
    pub project: Option<String>,
    /// 库名（`*SAMPLE/PPROJCATA`），只进说明。
    pub name: String,
}

/// 一份 SYS 库的库登记表：项目里有哪些库。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SysDbRegistry {
    /// 全部 `DB` 元素，扫描序。
    pub dbs: Vec<RegisteredDb>,
    /// 扫到了却读不出类型的元素数：它们当中可能有 `DB`，登记表因此不完整。
    pub unreadable: usize,
}

impl SysDbRegistry {
    /// 登记过的库号全集。只有登记表完整时才返回 `Some`。
    pub fn numbers(&self) -> Option<BTreeSet<u32>> {
        if self.unreadable > 0 {
            return None;
        }
        self.dbs.iter().map(|db| db.dbno).collect()
    }
}

/// 扫描一份 SYS 库里登记的全部 `DB` 元素（库号、`PROJ`、库名），复用与 `MdbDeclaration` 相同的解码规则。
pub fn read_sys_db_registry(
    sys_file: &Path,
    attlib: Arc<e3d_attlib::AttlibData>,
    template_dir: &Path,
) -> Result<SysDbRegistry, String> {
    let set = Arc::new(DbSet::new(attlib));
    let template =
        template_file_for(template_dir, "SYST").map_err(|error| format!("SYST 模板: {error}"))?;
    let dbno = set
        .add_db(DbFilePin {
            file: sys_file.to_path_buf(),
            template,
            db_type: Some("SYST".into()),
            sesno: None,
        })
        .map_err(|error| format!("开库: {error}"))?;
    let mut engine = match set.pinned_sesno(dbno) {
        Some(sesno) => crate::ReadOnlyEngine::open_at(sys_file, sesno),
        None => crate::ReadOnlyEngine::open(sys_file),
    }
    .map_err(|error| format!("开库: {error}"))?;
    let mut registry = SysDbRegistry::default();
    for scanned in engine
        .scan_elements(crate::engine::ScanTier::Header)
        .map_err(|error| format!("扫元素: {error}"))?
    {
        let scanned = scanned.map_err(|error| format!("扫元素: {error}"))?;
        let element = set.element(scanned.refno);
        match element.element_type() {
            Ok(noun) if noun == "DB" => {}
            Ok(_) => continue,
            Err(_) => {
                registry.unreadable += 1;
                continue;
            }
        }
        let project = element
            .attribute("PROJ")
            .ok()
            .flatten()
            .as_ref()
            .and_then(|proj| decode_project_code(Some(proj)).ok().flatten());
        let dbno = element
            .attribute("DBNO")
            .ok()
            .flatten()
            .as_ref()
            .and_then(integer)
            .and_then(|value| u32::try_from(value).ok())
            .filter(|dbno| *dbno != 0);
        let name = element.stored_name().ok().flatten().unwrap_or_default();
        registry.dbs.push(RegisteredDb {
            dbno,
            project,
            name,
        });
    }
    Ok(registry)
}

/// 一个 MDB 的声明：它在 SYS 里的元素、`CURD` 展开后的库，以及读的时候碰到的问题。
#[derive(Debug, Clone)]
pub struct MdbDeclaration {
    pub sys: PathBuf,
    /// SYS 库钉住的会话（打开时的最新会话）。
    pub sys_sesno: Option<u32>,
    pub mdb: String,
    /// 选中的 MDB 元素。同名的不止一个时取 `CURD` 最长的：目录 SYS 也声明 `/ALL`，`CURD` 常常几乎是空的，
    /// 任选一个会惄悄收窄范围。
    pub root: RefNo,
    /// 名字对得上的 MDB 元素个数。
    pub named_matches: usize,
    /// 原始 `CURD` 条数（DBSET 展开前）。
    pub curd_entries: usize,
    /// 原始 `CURD` 里是 `DBSET` 的条数。
    pub dbset_entries: usize,
    /// `CURD` 顺序。
    pub databases: Vec<DeclaredDb>,
    /// 没能落成 `databases` 的声明数：元素不在索引里、属性读不出、`DBNO` 解不出，或者 DBSET 展开时
    /// 跳过了成员。非零时 `databases` 不是 MDB 的全部成员，「某个库号不在清单里」也就不等于「它不在
    /// MDB 里」。
    pub undecoded: usize,
    /// 要给人看的问题。不只进日志：不少部署关着日志，那样一行也看不到。
    pub problems: Vec<String>,
}

/// 读声明失败：每种都说清是哪个文件、哪个元素。
#[derive(Debug, thiserror::Error)]
pub enum DeclarationError {
    #[error("模板：{0}")]
    Template(String),
    #[error("读 {path} 的文件头: {source}")]
    Header {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path} 不是能打开的 E3D 库文件（头两页不对或库类型反哈希不出）")]
    NotADatabase { path: PathBuf },
    #[error("扫描 SYS 所在目录 {dir}: {source}")]
    Directory {
        dir: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(
        "SYS {sys} 同目录有两个自报库号 {dbno} 的元数据库：{first} / {second}，不按文件名或遍历顺序任选"
    )]
    DuplicateSibling {
        sys: PathBuf,
        dbno: u32,
        first: PathBuf,
        second: PathBuf,
    },
    #[error("SYS {sys}: {source}")]
    Db {
        sys: PathBuf,
        #[source]
        source: DbElementError,
    },
    #[error("SYS {sys} 有 {named} 个名为 {mdb} 的 MDB 元素，没有一个可用：{reasons}")]
    NoUsableMdb {
        sys: PathBuf,
        mdb: String,
        named: usize,
        reasons: String,
    },
    #[error("SYS {sys} 的 DB 元素 {element} 的 PROJ 不是项目代号：{reason}")]
    ProjectCode {
        sys: PathBuf,
        element: RefNo,
        reason: String,
    },
    #[error(
        "SYS {sys} 的 MDB {mdb}（{root}）CURD 有 {curd_entries} 条，没有一条解出库：{problems}"
    )]
    NothingDecoded {
        sys: PathBuf,
        mdb: String,
        root: RefNo,
        curd_entries: usize,
        problems: String,
    },
}

impl MdbDeclaration {
    /// `databases` 是不是 MDB 声明的全部成员。
    pub fn complete(&self) -> bool {
        self.undecoded == 0
    }

    /// `sys` 里全部 MDB 的元素与名字（`MDBW` 成员序）。拿不准 MDB 名时先问它。
    pub fn mdb_names(
        templates: &impl TemplateSource,
        sys: &Path,
    ) -> Result<Vec<(RefNo, String)>, DeclarationError> {
        let db_error = |source| DeclarationError::Db {
            sys: sys.to_path_buf(),
            source,
        };
        let sys_db = SysDb::open(templates, sys, &mut Vec::new())?;
        let mdbw = sys_db.set.element(SYS_MDB_WORLD);
        let mdb_noun = e3d_attlib::db1_hash("MDB");
        let mut out = Vec::new();
        for refno in mdbw.member_refnos().map_err(db_error)? {
            let member = sys_db.set.element(refno);
            if member.noun_hash().map_err(db_error)? != mdb_noun {
                continue;
            }
            let name = member.get_string("NAME").map_err(db_error)?;
            out.push((refno, name.unwrap_or_default()));
        }
        Ok(out)
    }

    /// 读 `sys` 里名为 `mdb`（带 `/`，如 `/ALL`）的 MDB 声明。
    ///
    /// `Ok(None)`：这个 SYS 里没有叫这个名字的 MDB，调用方可以接着问下一个候选 SYS。名字对得上却没有一个可用、
    /// `CURD` 非空却一条也解不出、`PROJ` 不是代号，都是错误。单条声明读不出只计入 `undecoded` 并记问题。
    pub fn read(
        templates: &impl TemplateSource,
        sys: &Path,
        mdb: &str,
    ) -> Result<Option<Self>, DeclarationError> {
        let db_error = |source| DeclarationError::Db {
            sys: sys.to_path_buf(),
            source,
        };
        let mut problems = Vec::new();
        let sys_db = SysDb::open(templates, sys, &mut problems)?;

        let named = sys_db.mdbs_named(mdb, &mut problems).map_err(db_error)?;
        let named_matches = named.len();
        let mut rejected = Vec::new();
        let mut best: Option<(RefNo, Vec<RefNo>)> = None;
        for refno in named {
            match sys_db.mdb_curd(refno, mdb) {
                Ok(curd) => {
                    if best
                        .as_ref()
                        .is_none_or(|(_, held)| curd.len() > held.len())
                    {
                        best = Some((refno, curd));
                    }
                }
                Err(reason) => rejected.push(format!("{refno}: {reason}")),
            }
        }
        let Some((root, curd)) = best else {
            if named_matches > 0 {
                return Err(DeclarationError::NoUsableMdb {
                    sys: sys.to_path_buf(),
                    mdb: mdb.to_string(),
                    named: named_matches,
                    reasons: rejected.join("；"),
                });
            }
            return Ok(None);
        };
        problems.extend(
            rejected
                .into_iter()
                .map(|reason| format!("同名 MDB 元素不可用，已跳过：{reason}")),
        );

        let expansion = expand_curd_dbsets(&sys_db, &curd).map_err(db_error)?;
        problems.extend(expansion.problems);
        let mut databases = Vec::with_capacity(expansion.entries.len());
        let mut skipped = 0usize;
        for (curd_index, entry) in expansion.entries.into_iter().enumerate() {
            let element = entry.refno;
            let origin = entry.via.clone().unwrap_or_else(|| "CURD".to_string());
            let fields = match sys_db.db_fields(element) {
                Ok(Some(fields)) => fields,
                Ok(None) => {
                    skipped += 1;
                    problems.push(format!(
                        "[{curd_index}] {element}（来自 {origin}）不在 SYS 最新会话的索引里，跳过"
                    ));
                    continue;
                }
                Err(error) => {
                    skipped += 1;
                    problems.push(format!(
                        "[{curd_index}] {element}（来自 {origin}）属性读不出，跳过：{error}"
                    ));
                    continue;
                }
            };
            let Some(dbno) = fields.dbno else {
                skipped += 1;
                problems.push(format!(
                    "[{curd_index}] {element}（来自 {origin}）的 DBNO 缺失、不是整数或超出 u32，跳过"
                ));
                continue;
            };
            if fields.styp.is_none() {
                problems.push(format!(
                    "[{curd_index}] {element} 库号 {dbno} 的 STYP 缺失或不是整数"
                ));
            }
            let project_code = decode_project_code(fields.proj.as_ref()).map_err(|reason| {
                DeclarationError::ProjectCode {
                    sys: sys.to_path_buf(),
                    element,
                    reason,
                }
            })?;
            databases.push(DeclaredDb {
                curd_index,
                element,
                via: entry.via,
                dbno,
                file_number: fields.fino.filter(|fino| *fino != 0).unwrap_or(dbno),
                styp: fields.styp,
                project_code,
                name: fields.name,
                access: fields.access,
            });
        }
        if !curd.is_empty() && databases.is_empty() {
            return Err(DeclarationError::NothingDecoded {
                sys: sys.to_path_buf(),
                mdb: mdb.to_string(),
                root,
                curd_entries: curd.len(),
                problems: problems.join("；"),
            });
        }
        Ok(Some(Self {
            sys: sys.to_path_buf(),
            sys_sesno: sys_db.set.pinned_sesno(sys_db.dbno),
            mdb: mdb.to_string(),
            root,
            named_matches,
            curd_entries: curd.len(),
            dbset_entries: expansion.dbset_entries,
            databases,
            undecoded: skipped + expansion.lost,
            problems,
        }))
    }
}

/// 一个 SYS 库文件，钉在最新会话上。
struct SysDb {
    set: Arc<DbSet>,
    dbno: u32,
}

/// 一个 `DB` 声明元素上读到的字段，还没裁决。
struct DbFields {
    dbno: Option<u32>,
    fino: Option<u32>,
    styp: Option<i64>,
    proj: Option<DescriptorValue>,
    name: String,
    access: DbAccess,
}

impl SysDb {
    fn open(
        templates: &impl TemplateSource,
        sys: &Path,
        problems: &mut Vec<String>,
    ) -> Result<Self, DeclarationError> {
        let db_error = |source| DeclarationError::Db {
            sys: sys.to_path_buf(),
            source,
        };
        let not_a_database = || DeclarationError::NotADatabase {
            path: sys.to_path_buf(),
        };
        let descriptor = DbDescriptor::probe_file(sys)
            .map_err(|source| DeclarationError::Header {
                path: sys.to_path_buf(),
                source,
            })?
            .ok_or_else(not_a_database)?;
        let db_type = descriptor
            .db_type_name()
            .map(|name| name.to_string())
            .ok_or_else(not_a_database)?;
        let resolver = SiblingResolver::discover(templates, sys, problems)?;
        let set = Arc::new(
            DbSet::with_attlib_file_and_resolver(
                templates.attlib().map_err(DeclarationError::Template)?,
                Box::new(resolver),
            )
            .map_err(db_error)?,
        );
        let dbno = set
            .add_db(DbFilePin {
                file: sys.to_path_buf(),
                template: templates
                    .template(&db_type)
                    .map_err(DeclarationError::Template)?,
                db_type: Some(db_type),
                sesno: None,
            })
            .map_err(db_error)?;
        Ok(Self { set, dbno })
    }

    /// 存的 `NAME` 恰好是 `name` 的 MDB 元素，经 `MDBW` 的成员表找（见模块头）。
    fn mdbs_named(
        &self,
        name: &str,
        problems: &mut Vec<String>,
    ) -> Result<Vec<RefNo>, DbElementError> {
        let mdbw = self.set.element(SYS_MDB_WORLD);
        let in_place = mdbw.exists()? && mdbw.noun_hash()? == e3d_attlib::db1_hash("MDBW");
        if !in_place {
            problems.push(format!(
                "库 {} 的 {SYS_MDB_WORLD} 不是 MDBW（SYS 结构假设被打破），改按名全库扫描找 {name}",
                self.dbno
            ));
            return self.set.find_named(self.dbno, name);
        }
        let mdb_noun = e3d_attlib::db1_hash("MDB");
        let mut out = Vec::new();
        for refno in mdbw.member_refnos()? {
            let member = self.set.element(refno);
            if member.noun_hash()? != mdb_noun {
                continue;
            }
            if member.get_string("NAME")?.as_deref() == Some(name) {
                out.push(refno);
            }
        }
        Ok(out)
    }

    /// 一个同名候选的 `CURD`。`Err` 是它不可用的原因，调用方记下来继续看下一个候选。
    fn mdb_curd(&self, refno: RefNo, wanted: &str) -> Result<Vec<RefNo>, String> {
        let element = self.set.element(refno);
        if !element.exists().map_err(|error| error.to_string())? {
            return Err("元素不在最新会话的索引里".to_string());
        }
        let noun = element.element_type().map_err(|error| error.to_string())?;
        let name = element
            .get_string("NAME")
            .map_err(|error| error.to_string())?
            .unwrap_or_default();
        if noun.trim() != "MDB" || name.trim() != wanted {
            return Err(format!("类型或名字对不上：{noun:?} {name:?}"));
        }
        match element
            .attribute("CURD")
            .map_err(|error| error.to_string())?
        {
            Some(DescriptorValue::RefNoArray(items)) => Ok(items),
            Some(other) => Err(format!("CURD 不是引用数组：{}", value_kind(&other))),
            None => Err("没有解出 CURD".to_string()),
        }
    }

    /// 一个 `DB` 声明元素上的字段。`Ok(None)`：元素不在索引里。
    fn db_fields(&self, refno: RefNo) -> Result<Option<DbFields>, DbElementError> {
        let element = self.set.element(refno);
        if !element.exists()? {
            return Ok(None);
        }
        let optional = |name: &str| match element.attribute(name) {
            Err(DbElementError::UnknownAttribute { .. }) => Ok(None),
            other => other,
        };
        let dbno = optional("DBNO")?
            .as_ref()
            .and_then(integer)
            .and_then(|value| u32::try_from(value).ok());
        let fino = optional("FINO")?
            .as_ref()
            .and_then(integer)
            .and_then(|value| u32::try_from(value).ok());
        let styp = optional("STYP")?.as_ref().and_then(integer);
        let proj = element.attribute("PROJ")?;
        let name = element
            .get_string("NAME")
            .ok()
            .flatten()
            .unwrap_or_default()
            .trim()
            .to_string();
        let access = DbAccess {
            access: element.get_string("ACCESSDB").ok().flatten(),
            reference_only: element.get_bool("LREFO").ok().flatten() == Some(true),
            claim: element.get_string("CLAI").ok().flatten(),
        };
        Ok(Some(DbFields {
            dbno,
            fino,
            styp,
            proj,
            name,
            access,
        }))
    }
}

/// 整数字段的值。SYS 里的 `DBNO` 存成字值（`Word { raw: 7600 }`），不是 `Int`。
fn integer(value: &DescriptorValue) -> Option<i64> {
    match value {
        DescriptorValue::Int(number) => Some(i64::from(*number)),
        DescriptorValue::Word { raw, .. } => Some(i64::from(*raw)),
        DescriptorValue::Text(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn value_kind(value: &DescriptorValue) -> &'static str {
    match value {
        DescriptorValue::Unset => "Unset",
        DescriptorValue::Bool(_) => "Bool",
        DescriptorValue::Int(_) => "Int",
        DescriptorValue::Real(_) => "Real",
        DescriptorValue::Text(_) => "Text",
        DescriptorValue::RefNo(_) => "RefNo",
        DescriptorValue::Word { .. } => "Word",
        DescriptorValue::IntArray(_) => "IntArray",
        DescriptorValue::RealArray(_) => "RealArray",
        DescriptorValue::RefNoArray(_) => "RefNoArray",
        DescriptorValue::WordArray(_) => "WordArray",
        DescriptorValue::BoolArray(_) => "BoolArray",
        DescriptorValue::TextList(_) => "TextList",
        DescriptorValue::RawWords(_) => "RawWords",
    }
}

/// `PROJ` 的字符向量 → 大写项目代号。core.dll `DB_DB::setFromDbele`（`0x5912440`）把它当字符向量交给
/// `CHFRAN`，不是数字标志。空或 unset = 声明它的项目自己的库。
fn decode_project_code(value: Option<&DescriptorValue>) -> Result<Option<String>, String> {
    match value {
        None | Some(DescriptorValue::Unset) => Ok(None),
        Some(DescriptorValue::Text(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let valid =
                trimmed.len() == 3 && trimmed.bytes().all(|byte| byte.is_ascii_alphabetic());
            if !valid {
                return Err(format!("不是三个字母：{trimmed:?}"));
            }
            Ok(Some(trimmed.to_ascii_uppercase()))
        }
        Some(other) => {
            let words: Vec<u32> = match other {
                DescriptorValue::RawWords(words) | DescriptorValue::WordArray(words) => {
                    words.clone()
                }
                DescriptorValue::IntArray(words) => words.iter().map(|word| *word as u32).collect(),
                other => return Err(format!("不是字符向量：{}", value_kind(other))),
            };
            if words.is_empty() {
                return Ok(None);
            }
            let letters = words.len() == 3
                && words
                    .iter()
                    .all(|word| *word <= 127 && (*word as u8).is_ascii_alphabetic());
            if !letters {
                return Err(format!("不是三个字母：{words:?}"));
            }
            Ok(Some(
                words
                    .iter()
                    .map(|word| (*word as u8 as char).to_ascii_uppercase())
                    .collect(),
            ))
        }
    }
}

/// 展开 DBSET 要问 SYS 的几件事；单测用假的元素表顺着同一套走。
trait CurdElements {
    /// `Ok(None)`：元素不在索引里。
    fn element_type(&self, refno: RefNo) -> Result<Option<String>, DbElementError>;
    fn member_refnos(&self, refno: RefNo) -> Result<Vec<RefNo>, DbElementError>;
    /// `Ok(None)`：没有这个引用（未设、Nulref，或 noun 根本没有这个属性）。
    fn get_ref(&self, refno: RefNo, attribute: &str) -> Result<Option<RefNo>, DbElementError>;
    fn has_db_criteria(&self, refno: RefNo) -> Result<bool, DbElementError>;
}

impl CurdElements for SysDb {
    fn element_type(&self, refno: RefNo) -> Result<Option<String>, DbElementError> {
        let element = self.set.element(refno);
        if !element.exists()? {
            return Ok(None);
        }
        element.element_type().map(Some)
    }

    fn member_refnos(&self, refno: RefNo) -> Result<Vec<RefNo>, DbElementError> {
        self.set.element(refno).member_refnos()
    }

    fn get_ref(&self, refno: RefNo, attribute: &str) -> Result<Option<RefNo>, DbElementError> {
        match self.set.element(refno).get_ref(attribute) {
            Err(DbElementError::UnknownAttribute { .. }) => Ok(None),
            other => other,
        }
    }

    fn has_db_criteria(&self, refno: RefNo) -> Result<bool, DbElementError> {
        match self.set.element(refno).attribute("DBCRITERIA") {
            Ok(None) | Err(DbElementError::UnknownAttribute { .. }) => Ok(false),
            // 存的表达式是整数字数组；全零是模板默认值，不是条件。
            Ok(Some(DescriptorValue::IntArray(words))) => Ok(words.iter().any(|word| *word != 0)),
            Ok(Some(DescriptorValue::RawWords(words) | DescriptorValue::WordArray(words))) => {
                Ok(words.iter().any(|word| *word != 0))
            }
            Ok(Some(_)) => Ok(true),
            Err(error) => Err(error),
        }
    }
}

struct CurdEntry {
    refno: RefNo,
    /// 直接列在 `CURD` 里是 `None`；否则是带它进来的 DBSET 链。
    via: Option<String>,
}

#[derive(Default)]
struct CurdExpansion {
    entries: Vec<CurdEntry>,
    /// 原始 `CURD` 里是 DBSET 的条数。
    dbset_entries: usize,
    problems: Vec<String>,
    /// `problems` 里可能让清单少库的那几种各记一笔：带 `DBCRITERIA` 的 DBSET（E3D 还会按条件补库）、
    /// 没有 `DBF` 的 DBL、没有 `DBSTF` 的 DBSTL、类型不对或不在索引里的成员。同一个库出现两次只是重复，不算。
    lost: usize,
}

/// E3D 打开 MDB 时看到的 `CURD`：core.dll `CURRFU` 伪属性给的那份（E3D 2.1
/// `DB_PseudoCURRFULLonMDB::get` `0x105C06B0` 喂给 `DB_MDB::openMDB`）。
///
/// `DB` 项原样保留。`DBSET` 项换成它的 `DBL` 成员经 `DBF` 指向的库，经 `DBSTL.DBSTF` 嵌套的库集一并展开
/// （`DBSLIS` `0x105C03B0` / `0x105C0010`）。每个库集只进一次，环会停；每个库留在第一次出现的位置：E3D
/// 在一个库集里去重，`DB_DB::construct` 对重复项复用已经打开的 `DB_DB`，最后只有一份。
///
/// 既不是 `DB` 也不是 `DBSET` 的项（包括不在索引里的）原样留着，由逐库解码按各自的原因报。这里不重现
/// `DBCRITERIA`：E3D 还会把满足该表达式的库都拉进来（`sub_105BD020`），这里只报问题，不近似。
fn expand_curd_dbsets<E: CurdElements>(
    elements: &E,
    curd: &[RefNo],
) -> Result<CurdExpansion, DbElementError> {
    let mut out = CurdExpansion::default();
    let mut seen_dbs: BTreeSet<RefNo> = BTreeSet::new();
    let mut seen_dbsets: BTreeSet<RefNo> = BTreeSet::new();
    for (index, refno) in curd.iter().enumerate() {
        if elements.element_type(*refno)?.as_deref() == Some("DBSET") {
            out.dbset_entries += 1;
            let chain = format!("CURD[{index}] DBSET {refno}");
            expand_one_dbset(
                elements,
                *refno,
                &chain,
                &mut seen_dbs,
                &mut seen_dbsets,
                &mut out,
            )?;
            continue;
        }
        if seen_dbs.insert(*refno) {
            out.entries.push(CurdEntry {
                refno: *refno,
                via: None,
            });
        } else {
            out.problems.push(format!(
                "CURD[{index}] {refno} 在前面已经出现过（直接声明或经 DBSET），按第一次的位置留一份"
            ));
        }
    }
    Ok(out)
}

fn expand_one_dbset<E: CurdElements>(
    elements: &E,
    dbset: RefNo,
    chain: &str,
    seen_dbs: &mut BTreeSet<RefNo>,
    seen_dbsets: &mut BTreeSet<RefNo>,
    out: &mut CurdExpansion,
) -> Result<(), DbElementError> {
    if !seen_dbsets.insert(dbset) {
        return Ok(());
    }
    if elements.has_db_criteria(dbset)? {
        out.lost += 1;
        out.problems.push(format!(
            "{chain} 带 DBCRITERIA 动态条件；这里只展开 DBL/DBSTL 静态成员，E3D 还会把满足条件的库补进来，\
             这个 DBSET 可能少库"
        ));
    }
    for member in elements.member_refnos(dbset)? {
        // 下面四种「跳过」各算一笔 `lost`：跳过的那个成员本来可能带进一个库。
        match elements.element_type(member)?.as_deref() {
            Some("DBL") => match elements.get_ref(member, "DBF")? {
                Some(db) => {
                    if seen_dbs.insert(db) {
                        out.entries.push(CurdEntry {
                            refno: db,
                            via: Some(chain.to_string()),
                        });
                    }
                }
                None => {
                    out.lost += 1;
                    out.problems
                        .push(format!("{chain} 成员 DBL {member} 没有 DBF 引用，已跳过"));
                }
            },
            Some("DBSTL") => match elements.get_ref(member, "DBSTF")? {
                Some(nested) => {
                    let nested_chain = format!("{chain} > DBSET {nested}");
                    expand_one_dbset(elements, nested, &nested_chain, seen_dbs, seen_dbsets, out)?;
                }
                None => {
                    out.lost += 1;
                    out.problems.push(format!(
                        "{chain} 成员 DBSTL {member} 没有 DBSTF 引用，已跳过"
                    ));
                }
            },
            Some(other) => {
                out.lost += 1;
                out.problems.push(format!(
                    "{chain} 成员 {member} 类型 {other} 不是 DBL/DBSTL，已跳过"
                ));
            }
            None => {
                out.lost += 1;
                out.problems.push(format!(
                    "{chain} 成员 {member} 不在最新会话的索引里，已跳过"
                ));
            }
        }
    }
    Ok(())
}

/// 同目录的项目元数据库（SYS/COM/MIS/GLB），按文件头自报的库号登记。库号是安装数据，不是常量：
/// 按名字找到候选，库号、类型只信文件头。
struct SiblingResolver {
    by_dbno: BTreeMap<u32, DbFilePin>,
}

impl SiblingResolver {
    fn discover(
        templates: &impl TemplateSource,
        sys: &Path,
        problems: &mut Vec<String>,
    ) -> Result<Self, DeclarationError> {
        let dir = sys
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let paths = super::io_pool::read_dir_files_with_timeout(
            dir,
            super::binding::DIR_SCAN_TIMEOUT,
            "mdb-sibling-scan",
        )
        .map_err(|error| DeclarationError::Directory {
            dir: dir.to_path_buf(),
            source: std::io::Error::other(error),
        })?;
        let mut by_dbno: BTreeMap<u32, DbFilePin> = BTreeMap::new();
        for path in paths {
            let runtime_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(is_runtime_db_file_name);
            if !runtime_name {
                continue;
            }
            let descriptor = match DbDescriptor::probe_file(&path) {
                Ok(Some(descriptor)) => descriptor,
                Ok(None) => {
                    problems.push(format!(
                        "{} 名字像项目元数据库，但不是库文件，已跳过",
                        path.display()
                    ));
                    continue;
                }
                Err(error) => {
                    problems.push(format!("{} 文件头读不出，已跳过: {error}", path.display()));
                    continue;
                }
            };
            let db_type = descriptor.db_type_name().map(|name| name.to_string());
            let Some(db_type) = db_type.filter(|db_type| {
                RUNTIME_SYS_TYPES
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(db_type))
            }) else {
                problems.push(format!(
                    "{} 名字像项目元数据库，但文件自报的类型不是 {}，已跳过",
                    path.display(),
                    RUNTIME_SYS_TYPES.join("/")
                ));
                continue;
            };
            if descriptor.db_mark == 0 {
                problems.push(format!("{} 自报库号 0，已跳过", path.display()));
                continue;
            }
            let template = match templates.template(&db_type) {
                Ok(template) => template,
                Err(error) => {
                    problems.push(format!(
                        "{} 的类型 {db_type} 在 schema 里没有模板，已跳过: {error}",
                        path.display()
                    ));
                    continue;
                }
            };
            let pin = DbFilePin {
                file: path.clone(),
                template,
                db_type: Some(db_type),
                sesno: None,
            };
            if let Some(existing) = by_dbno.insert(descriptor.db_mark, pin) {
                return Err(DeclarationError::DuplicateSibling {
                    sys: sys.to_path_buf(),
                    dbno: descriptor.db_mark,
                    first: existing.file,
                    second: path,
                });
            }
        }
        Ok(Self { by_dbno })
    }
}

impl DbFileResolver for SiblingResolver {
    fn resolve(&self, dbno: u32) -> Option<DbFilePin> {
        self.by_dbno.get(&dbno).cloned()
    }
}

/// 三个字母的项目代号后跟 `sys`/`com`/`mis`/`glb`（`amssys`、`AMSCOM`）。
fn is_runtime_db_file_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 6
        && bytes[..3].iter().all(u8::is_ascii_alphabetic)
        && matches!(
            name[3..].to_ascii_lowercase().as_str(),
            "sys" | "com" | "mis" | "glb"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        nouns: BTreeMap<RefNo, &'static str>,
        members: BTreeMap<RefNo, Vec<RefNo>>,
        refs: Vec<(RefNo, &'static str, RefNo)>,
        criteria: BTreeSet<RefNo>,
    }

    impl Fake {
        fn element(&mut self, refno: RefNo, noun: &'static str) -> &mut Self {
            self.nouns.insert(refno, noun);
            self
        }

        fn link(
            &mut self,
            member: RefNo,
            noun: &'static str,
            attribute: &'static str,
            target: RefNo,
        ) {
            self.nouns.insert(member, noun);
            self.refs.push((member, attribute, target));
        }
    }

    impl CurdElements for Fake {
        fn element_type(&self, refno: RefNo) -> Result<Option<String>, DbElementError> {
            Ok(self.nouns.get(&refno).map(|noun| noun.to_string()))
        }

        fn member_refnos(&self, refno: RefNo) -> Result<Vec<RefNo>, DbElementError> {
            Ok(self.members.get(&refno).cloned().unwrap_or_default())
        }

        fn get_ref(&self, refno: RefNo, attribute: &str) -> Result<Option<RefNo>, DbElementError> {
            Ok(self
                .refs
                .iter()
                .find(|(from, name, _)| *from == refno && *name == attribute)
                .map(|(_, _, target)| *target))
        }

        fn has_db_criteria(&self, refno: RefNo) -> Result<bool, DbElementError> {
            Ok(self.criteria.contains(&refno))
        }
    }

    fn r(word1: u32) -> RefNo {
        RefNo::new(24575, word1)
    }

    #[test]
    fn a_dbset_unfolds_in_place_and_each_database_is_kept_once() {
        let mut sys = Fake::default();
        sys.element(r(1), "DB").element(r(3), "DB");
        sys.element(r(10), "DBSET").element(r(20), "DBSET");
        sys.element(r(2), "DB").element(r(4), "DB");
        sys.link(r(11), "DBL", "DBF", r(2));
        sys.link(r(12), "DBSTL", "DBSTF", r(20));
        sys.link(r(13), "DBL", "DBF", r(3));
        sys.link(r(21), "DBL", "DBF", r(4));
        sys.link(r(22), "DBSTL", "DBSTF", r(10));
        sys.members.insert(r(10), vec![r(11), r(12), r(13)]);
        sys.members.insert(r(20), vec![r(21), r(22)]);

        let expansion = expand_curd_dbsets(&sys, &[r(1), r(10), r(3), r(1)]).unwrap();
        let order: Vec<RefNo> = expansion.entries.iter().map(|entry| entry.refno).collect();
        assert_eq!(order, vec![r(1), r(2), r(4), r(3)]);
        assert_eq!(expansion.entries[0].via, None);
        assert_eq!(
            expansion.entries[2].via.as_deref(),
            Some("CURD[1] DBSET 24575/10 > DBSET 24575/20")
        );
        assert_eq!(expansion.dbset_entries, 1);
        assert_eq!(expansion.lost, 0);
        assert_eq!(expansion.problems.len(), 2, "{:?}", expansion.problems);
    }

    #[test]
    fn what_a_dbset_cannot_unfold_is_counted_as_lost() {
        let mut sys = Fake::default();
        sys.element(r(10), "DBSET");
        sys.criteria.insert(r(10));
        sys.element(r(11), "DBL")
            .element(r(12), "DBSTL")
            .element(r(13), "SITE");
        sys.members.insert(r(10), vec![r(11), r(12), r(13), r(14)]);

        let expansion = expand_curd_dbsets(&sys, &[r(10)]).unwrap();
        assert!(expansion.entries.is_empty());
        assert_eq!(expansion.lost, 5);
        assert_eq!(expansion.problems.len(), 5, "{:?}", expansion.problems);
    }

    #[test]
    fn proj_is_a_three_letter_character_vector() {
        let words = |codes: &[u32]| DescriptorValue::RawWords(codes.to_vec());
        assert_eq!(
            decode_project_code(Some(&words(&[90, 68, 74]))),
            Ok(Some("ZDJ".to_string()))
        );
        assert_eq!(
            decode_project_code(Some(&words(&[97, 99, 112]))),
            Ok(Some("ACP".to_string()))
        );
        assert_eq!(
            decode_project_code(Some(&DescriptorValue::Text(" ACP ".into()))),
            Ok(Some("ACP".to_string()))
        );
        assert_eq!(
            decode_project_code(Some(&DescriptorValue::Text("   ".into()))),
            Ok(None)
        );
        assert!(decode_project_code(Some(&DescriptorValue::Text("AB".into()))).is_err());
        assert_eq!(decode_project_code(Some(&words(&[]))), Ok(None));
        assert_eq!(decode_project_code(Some(&DescriptorValue::Unset)), Ok(None));
        assert_eq!(decode_project_code(None), Ok(None));
        assert!(decode_project_code(Some(&words(&[65, 66]))).is_err());
        assert!(decode_project_code(Some(&words(&[65, 66, 49]))).is_err());
        assert!(decode_project_code(Some(&DescriptorValue::Int(3))).is_err());
    }

    #[test]
    fn runtime_file_names_are_a_code_and_a_role() {
        assert!(is_runtime_db_file_name("amssys"));
        assert!(is_runtime_db_file_name("AMSCOM"));
        assert!(is_runtime_db_file_name("acpglb"));
        assert!(!is_runtime_db_file_name("ams7999_0001"));
        assert!(!is_runtime_db_file_name("amssys_0001"));
        assert!(!is_runtime_db_file_name("a1ssys"));
    }

    #[test]
    fn access_is_writable_unless_narrowed() {
        assert!(DbAccess::default().writable());
        let read = DbAccess {
            access: Some(" Read ".to_string()),
            ..DbAccess::default()
        };
        assert!(!read.writable());
        let reference = DbAccess {
            reference_only: true,
            ..DbAccess::default()
        };
        assert!(!reference.writable());
    }
}
