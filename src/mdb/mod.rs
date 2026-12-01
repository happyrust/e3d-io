//! 一个 E3D 项目由哪些库组成（MDB 成员表，`db_element` 模块头说的 S4）。
//!
//! 从 gen-model 的 `data_interface` 搬下来，分两步：先在调用方给的搜索根里找项目目录（[`locate`]），
//! 再读主项目 SYS 库里 MDB 的 `CURD`，把声明的库绑到文件（待搬）。只看目录名与库文件，不读 E3D 的
//! 环境变量脚本，也不起 E3D。

pub mod locate;

pub use locate::{
    locate_code, locate_project_folder, scan_roots, DbDirHit, LocateFailure, ProjectLocation,
    RootScan, DEFAULT_ROOT_SCAN_TIMEOUT,
};
