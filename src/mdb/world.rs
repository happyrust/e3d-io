//! 一个 MDB 的 WORLD：按 CURD 序的设计库、按名字找元素、SITE 根表。
//!
//! E3D 的 WORLD 是 MDB 里各设计库 WORL 成员按 CURD 序接起来的。无名 SITE 显示成 `SITE n of WORLD`，n 是它在
//! 这串成员里第几个 SITE（从 1 数），一个库单独数不出来。按名字找元素也按这个顺序一个库一个库问名字索引
//! （不扫元素），全部命中都给：同名元素在不同库里并不少见（AMS `/ALL` 的 `/MDS/HANGERS` 在三个库里），
//! 取舍留给调用方。

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::binding::{BoundDb, MdbBinding};
use super::io_pool::run_bounded_indexed;
use crate::db_element::{DbElementError, DbSet};
use crate::refno::RefNo;
use crate::schema::{SchemaError, SchemaPack};
use crate::uda_catalog::UdaCatalog;
use crate::ReadOnlyEngine;

/// 设计库的 `STYP`。
pub const DESI_STYP: i64 = 1;
/// 目录库的 `STYP`。
pub const CATA_STYP: i64 = 2;
/// 字典库的 `STYP`。
pub const DICT_STYP: i64 = 8;

/// 按名称或 `RefNo` 定位的设计节点目标。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub enum DesignTarget {
    RefNo(RefNo),
    Name(String),
}

impl DesignTarget {
    /// 解析 `=w0/w1`、`w0/w1` 或 `/NAME`。
    pub fn parse(text: &str) -> Result<Self, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("目标节点不能为空".to_string());
        }
        if trimmed.starts_with('/') {
            return Ok(Self::Name(trimmed.to_string()));
        }
        let body = trimmed.strip_prefix('=').unwrap_or(trimmed);
        if let Some((w0, w1)) = body.split_once('/') {
            if let (Ok(word0), Ok(word1)) = (w0.trim().parse::<u32>(), w1.trim().parse::<u32>()) {
                return Ok(Self::RefNo(RefNo::new(word0, word1)));
            }
        }
        Err(format!(
            "{trimmed:?} 不是合法的设计节点目标：请写 =word0/word1、word0/word1 或 /NAME"
        ))
    }
}

impl fmt::Display for DesignTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RefNo(refno) => write!(f, "={refno}"),
            Self::Name(name) => f.write_str(name),
        }
    }
}

/// 在已绑定 MDB 中唯一解析出的设计节点及其所属数据库。
#[derive(Debug, Clone)]
pub struct ResolvedDesignTarget<'a> {
    pub refno: RefNo,
    pub db: &'a BoundDb,
}

/// 按 [`DesignTarget`] 在 MDB 中定位设计节点时的错误。
#[derive(Debug, thiserror::Error)]
pub enum TargetResolveError {
    #[error("在当前 MDB 中找不到设计节点 {target}{}", format_problems(.problems))]
    NotFound { target: String, problems: Vec<String> },
    #[error("设计节点名称 {name:?} 在多个库中重名命中：{hits:?}{}", format_problems(.problems))]
    AmbiguousName {
        name: String,
        hits: Vec<RefNo>,
        problems: Vec<String>,
    },
    #[error("节点 {refno} 所属库号 {dbno} 未在当前 MDB 中声明")]
    DbNotInMdb { refno: RefNo, dbno: u32 },
    #[error("节点 {refno} 所属库号 {dbno} 不是 DESI 设计库（STYP = {styp:?}）")]
    NotDesignDb {
        refno: RefNo,
        dbno: u32,
        styp: Option<i64>,
    },
    #[error("节点 {refno} 所属库号 {dbno} 已在 MDB 声明但未绑定到磁盘文件")]
    DbUnbound { refno: RefNo, dbno: u32 },
    #[error("读取库 {dbno}（{}）失败：{detail}", path.display())]
    DbReadError {
        dbno: u32,
        path: PathBuf,
        detail: String,
    },
}

fn format_problems(problems: &[String]) -> String {
    if problems.is_empty() {
        String::new()
    } else {
        format!("（附带诊断：{}）", problems.join("；"))
    }
}

/// MDB 的 WORLD 下的一个 SITE。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteRoot {
    /// 在 MDB 的 WORLD 里是第几个 SITE（从 1 数）：无名 SITE 的 `SITE n of WORLD` 里的 n。
    pub ordinal: usize,
    pub dbno: u32,
    pub site: RefNo,
    /// 存的 NAME；无名是 `None`。
    pub name: Option<String>,
}

/// 数 SITE 根失败。
#[derive(Debug, thiserror::Error)]
pub enum WorldError {
    #[error("{path} 的页 0 读不出，找不到它的 WORL")]
    Header { path: PathBuf },
    #[error(transparent)]
    Db(#[from] DbElementError),
}

impl MdbBinding {
    fn databases_of_styp(&self, styp: i64) -> Vec<(u32, &Path)> {
        self.databases
            .iter()
            .filter(|database| database.declared.styp == Some(styp))
            .filter_map(|database| Some((database.declared.dbno, database.path.as_deref()?)))
            .collect()
    }

    /// 绑上了文件的设计库：(库号, 文件)，CURD 序。
    pub fn design_databases(&self) -> Vec<(u32, &Path)> {
        self.databases_of_styp(DESI_STYP)
    }

    /// 绑上了文件的目录库：(库号, 文件)，CURD 序。
    pub fn catalogue_databases(&self) -> Vec<(u32, &Path)> {
        self.databases_of_styp(CATA_STYP)
    }

    /// 按库号查找当前 MDB 声明中最早命中的绑定条目（CURD 序）。
    pub fn bound_db(&self, dbno: u32) -> Option<&BoundDb> {
        self.databases
            .iter()
            .find(|database| database.declared.dbno == dbno)
    }

    /// 按 `RefNo` 或 `/NAME` 在当前 MDB 的 `DESI` 设计库中唯一解析目标节点。
    pub fn resolve_design_target(
        &self,
        target: &DesignTarget,
    ) -> Result<ResolvedDesignTarget<'_>, TargetResolveError> {
        match target {
            DesignTarget::RefNo(refno) => {
                let dbno = refno.dbno();
                let Some(db) = self.bound_db(dbno) else {
                    return Err(TargetResolveError::DbNotInMdb {
                        refno: *refno,
                        dbno,
                    });
                };
                if db.declared.styp != Some(DESI_STYP) {
                    return Err(TargetResolveError::NotDesignDb {
                        refno: *refno,
                        dbno,
                        styp: db.declared.styp,
                    });
                }
                let Some(path) = db.path.as_deref() else {
                    return Err(TargetResolveError::DbUnbound {
                        refno: *refno,
                        dbno,
                    });
                };
                let mut engine = ReadOnlyEngine::open(path).map_err(|error| {
                    TargetResolveError::DbReadError {
                        dbno,
                        path: path.to_path_buf(),
                        detail: error.to_string(),
                    }
                })?;
                match engine.search_index(*refno) {
                    Ok(Some(_)) => Ok(ResolvedDesignTarget { refno: *refno, db }),
                    Ok(None) => Err(TargetResolveError::NotFound {
                        target: target.to_string(),
                        problems: Vec::new(),
                    }),
                    Err(error) => Err(TargetResolveError::DbReadError {
                        dbno,
                        path: path.to_path_buf(),
                        detail: error.to_string(),
                    }),
                }
            }
            DesignTarget::Name(name) => {
                let (hits, problems) = self.find_named(name);
                if hits.len() > 1 {
                    return Err(TargetResolveError::AmbiguousName {
                        name: name.clone(),
                        hits,
                        problems,
                    });
                }
                if hits.is_empty() {
                    return Err(TargetResolveError::NotFound {
                        target: name.clone(),
                        problems,
                    });
                }
                if !problems.is_empty() {
                    let hit = hits[0];
                    let path = self
                        .bound_db(hit.dbno())
                        .and_then(|db| db.path.clone())
                        .unwrap_or_default();
                    return Err(TargetResolveError::DbReadError {
                        dbno: hit.dbno(),
                        path,
                        detail: format!(
                            "存在未能读取的设计库，无法确认名称 {name:?} 全局唯一：{}",
                            problems.join("；")
                        ),
                    });
                }
                let refno = hits[0];
                let db = self.bound_db(refno.dbno()).ok_or(TargetResolveError::DbNotInMdb {
                    refno,
                    dbno: refno.dbno(),
                })?;
                Ok(ResolvedDesignTarget { refno, db })
            }
        }
    }

    /// 绑上了文件的字典库：(库号, 文件)，CURD 序。
    pub fn dictionary_databases(&self) -> Vec<(u32, &Path)> {
        self.databases_of_styp(DICT_STYP)
    }

    /// 按 MDB CURD 序并发读取所有已绑上的 DICT 字典库并按原序合并为一份 [`UdaCatalog`]。
    ///
    /// 缺 `DICT` 模板返回 [`SchemaError`]；单个字典库读不出记入第二项诊断继续合并其余字典。
    pub fn load_uda_catalog(
        &self,
        schema: &SchemaPack,
        attlib: &e3d_attlib::AttlibData,
    ) -> Result<(UdaCatalog, Vec<String>), SchemaError> {
        let dicvir = schema.template("DICT")?;
        let dbs = self.dictionary_databases();
        let outcomes = run_bounded_indexed(&dbs, 8, |&(dbno, path)| {
            (dbno, path, UdaCatalog::read(path, &dicvir, attlib))
        });
        let mut catalog = UdaCatalog::default();
        let mut problems = Vec::new();
        for (dbno, path, res) in outcomes {
            match res {
                Ok(one) => catalog.merge_in_order(one),
                Err(error) => problems.push(format!(
                    "字典库 {dbno}（{}）读不出 UDA：{error}",
                    path.display()
                )),
            }
        }
        Ok((catalog, problems))
    }

    /// 存的 NAME 恰好是 `name`（带 `/`）的元素，按 CURD 序逐个设计库查名字索引，每个库至多一个。
    /// 打不开、查不了的库进第二项：那时「只命中一个」不等于「没有重名」。
    pub fn find_named(&self, name: &str) -> (Vec<RefNo>, Vec<String>) {
        let dbs = self.design_databases();
        let outcomes = run_bounded_indexed(&dbs, 12, |&(dbno, path)| {
            let res = ReadOnlyEngine::open(path).and_then(|mut engine| engine.find_by_name(name));
            (dbno, path, res)
        });
        let mut hits = Vec::new();
        let mut problems = Vec::new();
        for (dbno, path, res) in outcomes {
            match res {
                Ok(Some(refno)) => hits.push(refno),
                Ok(None) => {}
                Err(error) => problems.push(format!(
                    "库 {dbno}（{}）查不了名字：{error}",
                    path.display()
                )),
            }
        }
        (hits, problems)
    }

    /// 在已打开的 `DbSet` 中按 CURD 序逐个设计库查 `NAME` B+树索引，避免每次查询重新开库。
    pub fn find_named_in_set(&self, set: &Arc<DbSet>, name: &str) -> (Vec<RefNo>, Vec<String>) {
        let dbs = self.design_databases();
        let outcomes = run_bounded_indexed(&dbs, 12, |&(dbno, path)| {
            let res = set.find_by_name(dbno, name);
            (dbno, path, res)
        });
        let mut hits = Vec::new();
        let mut problems = Vec::new();
        for (dbno, path, res) in outcomes {
            match res {
                Ok(Some(refno)) => hits.push(refno),
                Ok(None) => {}
                Err(error) => problems.push(format!(
                    "库 {dbno}（{}）查不了名字：{error}",
                    path.display()
                )),
            }
        }
        (hits, problems)
    }

    /// MDB 的 WORLD 下的全部 SITE：CURD 序、每个库按成员表原序，`ordinal` 从 1 连续数。`set` 要能打开这些
    /// 设计库（[`MdbBinding::resolver`] 给的 resolver 就行）。按基本类型 `SITE` 认，基于 SITE 的自定义类型不算。
    pub fn site_roots(&self, set: &Arc<DbSet>) -> Result<Vec<SiteRoot>, WorldError> {
        type SiteEntries = Vec<(u32, RefNo, Option<String>)>;
        let dbs = self.design_databases();
        let per_db: Vec<Result<SiteEntries, WorldError>> =
            run_bounded_indexed(&dbs, 12, |&(dbno, path)| {
                let world = self
                    .descriptor_for(path)
                    .ok_or_else(|| WorldError::Header {
                        path: path.to_path_buf(),
                    })?
                    .world_refno();
                let mut local = Vec::new();
                for refno in set.element(world).member_refnos()? {
                    let member = set.element(refno);
                    if member.element_type()? != "SITE" {
                        continue;
                    }
                    local.push((dbno, refno, member.stored_name()?));
                }
                Ok(local)
            });
        let mut roots = Vec::new();
        for db_res in per_db {
            for (dbno, site, name) in db_res? {
                roots.push(SiteRoot {
                    ordinal: roots.len() + 1,
                    dbno,
                    site,
                    name,
                });
            }
        }
        Ok(roots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdb::binding::BoundDb;
    use crate::mdb::declaration::{DbAccess, DeclaredDb};

    fn declared_with(dbno: u32, styp: i64) -> DeclaredDb {
        DeclaredDb {
            curd_index: dbno as usize,
            element: RefNo::new(24_575, dbno),
            via: None,
            dbno,
            file_number: dbno,
            name: format!("DB-{dbno}"),
            styp: Some(styp),
            project_code: None,
            access: DbAccess::default(),
        }
    }

    #[test]
    fn separates_design_and_dictionary_databases_in_curd_order() {
        let binding = MdbBinding {
            declaring: "APS".into(),
            projects: Vec::new(),
            databases: vec![
                BoundDb {
                    declared: declared_with(250164, DESI_STYP),
                    path: Some(PathBuf::from("aps250164_0001")),
                    project: Some("APS".into()),
                    shadowed: Vec::new(),
                },
                BoundDb {
                    declared: declared_with(7006, DICT_STYP),
                    path: Some(PathBuf::from("acp7006_0001")),
                    project: Some("ACP".into()),
                    shadowed: Vec::new(),
                },
                BoundDb {
                    declared: declared_with(7007, DICT_STYP),
                    path: None,
                    project: None,
                    shadowed: Vec::new(),
                },
                BoundDb {
                    declared: declared_with(250172, DESI_STYP),
                    path: Some(PathBuf::from("aps250172_0001")),
                    project: Some("APS".into()),
                    shadowed: Vec::new(),
                },
            ],
            problems: Vec::new(),
            dirs_scanned: 0,
            entries: 0,
            declaration_complete: true,
            descriptors: std::collections::HashMap::new(),
        };
        assert_eq!(
            binding.design_databases(),
            vec![
                (250164, Path::new("aps250164_0001")),
                (250172, Path::new("aps250172_0001")),
            ]
        );
        assert_eq!(
            binding.dictionary_databases(),
            vec![(7006, Path::new("acp7006_0001"))]
        );
    }

    #[test]
    fn resolves_catalogue_dbs_bound_db_and_target_errors() {
        let binding = MdbBinding {
            declaring: "AMS".into(),
            projects: Vec::new(),
            databases: vec![
                BoundDb {
                    declared: declared_with(5052, CATA_STYP),
                    path: Some(PathBuf::from("ams5052_0001")),
                    project: Some("AMS".into()),
                    shadowed: Vec::new(),
                },
                BoundDb {
                    declared: declared_with(8000, DESI_STYP),
                    path: None,
                    project: None,
                    shadowed: Vec::new(),
                },
            ],
            problems: Vec::new(),
            dirs_scanned: 0,
            entries: 0,
            declaration_complete: true,
            descriptors: std::collections::HashMap::new(),
        };
        assert_eq!(
            binding.catalogue_databases(),
            vec![(5052, Path::new("ams5052_0001"))]
        );
        assert_eq!(
            binding.bound_db(5052).map(|b| b.declared.dbno),
            Some(5052)
        );
        assert!(binding.bound_db(9999).is_none());

        assert_eq!(
            DesignTarget::parse("=24384/2516"),
            Ok(DesignTarget::RefNo(RefNo::new(24384, 2516)))
        );
        assert_eq!(
            DesignTarget::parse("24384/2516"),
            Ok(DesignTarget::RefNo(RefNo::new(24384, 2516)))
        );
        assert_eq!(
            DesignTarget::parse("/1RX-3070"),
            Ok(DesignTarget::Name("/1RX-3070".to_string()))
        );
        assert!(DesignTarget::parse("bad-target").is_err());

        assert!(matches!(
            binding.resolve_design_target(&DesignTarget::RefNo(RefNo::new(24384, 1))),
            Err(TargetResolveError::DbUnbound { dbno: 8000, .. })
        ));
        assert!(matches!(
            binding.resolve_design_target(&DesignTarget::RefNo(RefNo::new(13244, 1))),
            Err(TargetResolveError::NotDesignDb {
                dbno: 5052,
                styp: Some(2),
                ..
            })
        ));
        assert!(matches!(
            binding.resolve_design_target(&DesignTarget::RefNo(RefNo::new(15192, 1))),
            Err(TargetResolveError::DbNotInMdb { dbno: 7000, .. })
        ));
    }
}
