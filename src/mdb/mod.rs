//! 一个 E3D 项目由哪些库组成（MDB 成员表，`db_element` 模块头说的 S4）。
//!
//! 从 gen-model 的 `data_interface` 搬下来：在调用方给的搜索根里找项目目录（[`locate`]），读主项目 SYS 库里
//! MDB 的 `CURD`（[`declaration`]），把声明的库绑到文件（[`binding`]），再从绑好的 MDB 看它的 WORLD
//! （[`world`]）。只看目录名与库文件，不读 E3D 的环境变量脚本，也不起 E3D。

pub mod binding;
pub mod declaration;
mod io_pool;
pub mod locate;
pub mod world;

pub use binding::{
    BindError, BoundDb, BoundProject, DirScanEvent, MdbBinding, MdbResolver, DIR_SCAN_TIMEOUT,
};
pub use declaration::{
    read_sys_db_registry, DbAccess, DeclarationError, DeclaredDb, MdbDeclaration, RegisteredDb,
    SysDbRegistry, TemplateDir, TemplateSource, SYS_MDB_WORLD,
};
pub use locate::{
    database_mark, find_sys_file, locate_code, locate_project_folder, project_code_of_dir,
    scan_roots, DbDirHit, LocateFailure, ProjectLocation, RootScan, DEFAULT_ROOT_SCAN_TIMEOUT,
};
pub use world::{
    DesignTarget, ResolvedDesignTarget, SiteRoot, TargetResolveError, WorldError, CATA_STYP,
    DESI_STYP,
};
