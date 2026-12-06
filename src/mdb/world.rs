//! 一个 MDB 的 WORLD：按 CURD 序的设计库、按名字找元素、SITE 根表。
//!
//! E3D 的 WORLD 是 MDB 里各设计库 WORL 成员按 CURD 序接起来的。无名 SITE 显示成 `SITE n of WORLD`，n 是它在
//! 这串成员里第几个 SITE（从 1 数），一个库单独数不出来。按名字找元素也按这个顺序一个库一个库问名字索引
//! （不扫元素），全部命中都给：同名元素在不同库里并不少见（AMS `/ALL` 的 `/MDS/HANGERS` 在三个库里），
//! 取舍留给调用方。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use super::binding::MdbBinding;
use crate::db_element::{DbElementError, DbSet};
use crate::refno::RefNo;
use crate::schema::{SchemaError, SchemaPack};
use crate::uda_catalog::UdaCatalog;
use crate::ReadOnlyEngine;

/// 设计库的 `STYP`。
pub const DESI_STYP: i64 = 1;
/// 字典库的 `STYP`。
pub const DICT_STYP: i64 = 8;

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

    /// 绑上了文件的字典库：(库号, 文件)，CURD 序。
    pub fn dictionary_databases(&self) -> Vec<(u32, &Path)> {
        self.databases_of_styp(DICT_STYP)
    }

    /// 按 MDB CURD 序读取所有已绑上的 DICT 字典库并依次合并为一份 [`UdaCatalog`]。
    ///
    /// 缺 `DICT` 模板返回 [`SchemaError`]；单个字典库读不出记入第二项诊断继续合并其余字典。
    pub fn load_uda_catalog(
        &self,
        schema: &SchemaPack,
        attlib: &e3d_attlib::AttlibData,
    ) -> Result<(UdaCatalog, Vec<String>), SchemaError> {
        let dicvir = schema.template("DICT")?;
        let mut catalog = UdaCatalog::default();
        let mut problems = Vec::new();
        for (dbno, path) in self.dictionary_databases() {
            match UdaCatalog::read(path, &dicvir, attlib) {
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

fn run_bounded_indexed<T: Sync, R: Send, F: Fn(&T) -> R + Sync>(
    items: &[T],
    max_threads: usize,
    f: F,
) -> Vec<R> {
    if items.len() <= 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let workers = items.len().min(max_threads.max(1));
    let batches: Vec<Vec<(usize, R)>> = std::thread::scope(|scope| {
        let f_ref = &f;
        let next_ref = &next;
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            handles.push(scope.spawn(move || {
                let mut out = Vec::new();
                loop {
                    let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                    if idx >= items.len() {
                        break;
                    }
                    out.push((idx, f_ref(&items[idx])));
                }
                out
            }));
        }
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap_or_default())
            .collect()
    });
    let mut ordered: Vec<(usize, R)> = batches.into_iter().flatten().collect();
    ordered.sort_by_key(|(idx, _)| *idx);
    ordered.into_iter().map(|(_, item)| item).collect()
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
}
