//! 一个 MDB 的 WORLD：按 CURD 序的设计库、按名字找元素、SITE 根表。
//!
//! E3D 的 WORLD 是 MDB 里各设计库 WORL 成员按 CURD 序接起来的。无名 SITE 显示成 `SITE n of WORLD`，n 是它在
//! 这串成员里第几个 SITE（从 1 数），一个库单独数不出来。按名字找元素也按这个顺序一个库一个库问名字索引
//! （不扫元素），全部命中都给：同名元素在不同库里并不少见（AMS `/ALL` 的 `/MDS/HANGERS` 在三个库里），
//! 取舍留给调用方。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::binding::{descriptor, MdbBinding};
use crate::db_element::{DbElementError, DbSet};
use crate::refno::RefNo;
use crate::ReadOnlyEngine;

/// 设计库的 `STYP`。
pub const DESI_STYP: i64 = 1;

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
    /// 绑上了文件的设计库：(库号, 文件)，CURD 序。
    pub fn design_databases(&self) -> Vec<(u32, &Path)> {
        self.databases
            .iter()
            .filter(|database| database.declared.styp == Some(DESI_STYP))
            .filter_map(|database| Some((database.declared.dbno, database.path.as_deref()?)))
            .collect()
    }

    /// 存的 NAME 恰好是 `name`（带 `/`）的元素，按 CURD 序逐个设计库查名字索引，每个库至多一个。
    /// 打不开、查不了的库进第二项：那时「只命中一个」不等于「没有重名」。
    pub fn find_named(&self, name: &str) -> (Vec<RefNo>, Vec<String>) {
        let mut hits = Vec::new();
        let mut problems = Vec::new();
        for (dbno, path) in self.design_databases() {
            match ReadOnlyEngine::open(path).and_then(|mut engine| engine.find_by_name(name)) {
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

    /// 在已打开的 `DbSet` 中按 CURD 序逐个设计库查名字索引，避免每次查询重新开库。
    pub fn find_named_in_set(&self, set: &Arc<DbSet>, name: &str) -> (Vec<RefNo>, Vec<String>) {
        let mut hits = Vec::new();
        let mut problems = Vec::new();
        for (dbno, path) in self.design_databases() {
            match set.find_named(dbno, name) {
                Ok(found) => hits.extend(found),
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
        let mut roots = Vec::new();
        for (dbno, path) in self.design_databases() {
            let world = descriptor(path)
                .ok_or_else(|| WorldError::Header {
                    path: path.to_path_buf(),
                })?
                .world_refno();
            for refno in set.element(world).member_refnos()? {
                let member = set.element(refno);
                if member.element_type()? != "SITE" {
                    continue;
                }
                roots.push(SiteRoot {
                    ordinal: roots.len() + 1,
                    dbno,
                    site: refno,
                    name: member.stored_name()?,
                });
            }
        }
        Ok(roots)
    }
}
