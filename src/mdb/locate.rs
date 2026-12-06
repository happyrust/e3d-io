//! 项目定位：项目码 → 库目录，只在调用方给的搜索根里按 `<code>000` 找（搬自 gen-model ADR-078 D2 的
//! `project_locator`）。
//!
//! core.dll 找一个库文件靠的是声明自带的项目码：`DB_DB::makeDirectoryName`（`0x590b4a0`）拼
//! `/%<PROJ>000%`，`%ACP000%` 由 E3D 的 evars 脚本设成某个目录。这里不解析那些脚本、不读环境变量：
//! 调用方把装着项目的目录（本地或 UNC）给成搜索根，这里只在根里按 `<code>000` 找。三种摆法：
//!
//! ```text
//! root\<code>000                      // NOMAIN：库目录直接摆在根下
//! root\<Project>\<code>000            // 标准：AvevaCatalogue\acp000
//! root\<Project>\<path2>\<code>000    // 多一层：E3D3.1-slyk-project\YCYK-E3D\acw000
//! ```
//!
//! 规则：
//!
//! - 目录名不区分大小写。`000` 前一位是数字的不算（`ams1000` 不是库目录）。
//! - 一个根里同码两处是冲突，这个根对该码不给答案，继续看下一个根。
//! - 跨根同码：先到的根赢，其余记进 `shadowed`。
//! - 根不可达（UNC 掉线、没权限、路径写错）：每个根在独立线程里扫、带超时，到点只让它自己缺席。
//!   掉线的 SMB 上 `read_dir` 可能挂 20–40 s，所以不在调用方线程里裸调。
//! - 三处摆法都没有就报 [`LocateFailure::NotFound`]，不猜。
//! - 只看目录名，不开任何库文件。
//!
//! 一个项目目录里见到 `<code>000` 以后，它其余的子目录（`amsdflts`、`amsmac`）不再往下看；第三层只为
//! 「多一层」摆法存在。`back`、`backup` 目录跳过。

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 单个搜索根的扫描超时。掉线 SMB 上 `read_dir` 实测能挂 20–40 s，到点按不可达处理。
pub const DEFAULT_ROOT_SCAN_TIMEOUT: Duration = Duration::from_secs(15);

/// 扫描时跳过的目录名（不区分大小写）：备份目录里常有整份项目的旧副本，认成项目只会制造同码冲突。
const SKIPPED_DIR_NAMES: [&str; 2] = ["back", "backup"];

/// 库目录名的后缀。
const DB_DIR_SUFFIX: &str = "000";

/// 一个搜索根里扫到的一个库目录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbDirHit {
    /// 小写项目码（`acp`）。
    pub code: String,
    /// 装着这个库目录的项目目录；NOMAIN 摆法下就是根本身。
    pub project_dir: PathBuf,
    /// `<code>000` 目录本身。
    pub db_dir: PathBuf,
}

/// 一个搜索根的扫描结论，无论成败都报出来。
#[derive(Debug, Clone)]
pub struct RootScan {
    pub root: PathBuf,
    /// 目录读得动。`false` 时 `problem` 有值、`hits` 为空。
    pub reachable: bool,
    pub problem: Option<String>,
    pub hits: Vec<DbDirHit>,
    /// 读不动、跳过了的子目录与原因。单个目录读不动不牵连整个根，但要说。
    pub skipped: Vec<String>,
    pub elapsed: Duration,
}

impl RootScan {
    /// 这个根里见到的项目码（小写、去重、排序）。
    pub fn codes_seen(&self) -> Vec<String> {
        let mut codes: Vec<String> = self.hits.iter().map(|hit| hit.code.clone()).collect();
        codes.sort();
        codes.dedup();
        codes
    }

    fn unreachable(root: PathBuf, problem: String, elapsed: Duration) -> Self {
        Self {
            root,
            reachable: false,
            problem: Some(problem),
            hits: Vec::new(),
            skipped: Vec::new(),
            elapsed,
        }
    }
}

/// 扫全部搜索根。每个根一个线程、共用一个截止时刻；超时的根按不可达处理，线程自行收尾。
pub fn scan_roots(roots: &[PathBuf], timeout: Duration) -> Vec<RootScan> {
    let receivers: Vec<_> = roots
        .iter()
        .map(|root| {
            let (sender, receiver) = mpsc::channel();
            let root = root.clone();
            std::thread::Builder::new()
                .name(format!("project-locator {}", root.display()))
                .spawn(move || {
                    let started = Instant::now();
                    let outcome = scan_root_blocking(&root);
                    // 接收方已经放弃（超时）时这里发不出去，忽略即可。
                    let _ = sender.send((outcome, started.elapsed()));
                })
                .map(|_| receiver)
                .map_err(|error| error.to_string())
        })
        .collect();

    let deadline = Instant::now() + timeout;
    roots
        .iter()
        .zip(receivers)
        .map(|(root, receiver)| {
            let receiver = match receiver {
                Ok(receiver) => receiver,
                Err(error) => {
                    return RootScan::unreachable(
                        root.clone(),
                        format!("起不了扫描线程: {error}"),
                        Duration::ZERO,
                    )
                }
            };
            match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok((Ok((hits, skipped)), elapsed)) => RootScan {
                    root: root.clone(),
                    reachable: true,
                    problem: None,
                    hits,
                    skipped,
                    elapsed,
                },
                Ok((Err(error), elapsed)) => RootScan::unreachable(
                    root.clone(),
                    format!("目录不可读（共享盘掉线、路径写错或没有权限）: {error}"),
                    elapsed,
                ),
                Err(_) => RootScan::unreachable(
                    root.clone(),
                    format!("扫描 {} s 未答，按不可达处理", timeout.as_secs()),
                    timeout,
                ),
            }
        })
        .collect()
}

/// 一个根里扫到的库目录，加上读不动、跳过的子目录。
type Scanned = (Vec<DbDirHit>, Vec<String>);

/// 阻塞地扫一个根（见模块头的三种摆法与「见到库目录就不再往下」的规则）。
fn scan_root_blocking(root: &Path) -> io::Result<Scanned> {
    if !std::fs::metadata(root)?.is_dir() {
        return Err(io::Error::other("不是目录"));
    }
    let mut hits = Vec::new();
    let mut skipped = Vec::new();
    if ends_with_db_suffix(root) {
        // 共享盘上把库目录本身单独共享出来（`\\host\share\ams000`）是常见做法：根就是库目录，也是项目目录。
        push_hit(&mut hits, root, root);
        return Ok((hits, skipped));
    }
    let mut pending = Vec::new();
    for level1 in subdirs(root, &mut skipped)? {
        if ends_with_db_suffix(&level1) {
            push_hit(&mut hits, root, &level1);
            continue;
        }
        if !is_skipped(&level1) {
            pending.push(level1);
        }
    }
    if pending.len() <= 1 {
        for level1 in pending {
            let (local_hits, local_skipped) = scan_level1_dir(&level1);
            hits.extend(local_hits);
            skipped.extend(local_skipped);
        }
    } else {
        let next = AtomicUsize::new(0);
        let workers = pending.len().min(8);
        type Level1Batch = Vec<(usize, Vec<DbDirHit>, Vec<String>)>;
        let worker_results: Vec<Level1Batch> =
            std::thread::scope(|scope| {
                let mut handles = Vec::with_capacity(workers);
                for _ in 0..workers {
                    handles.push(scope.spawn(|| {
                        let mut out = Vec::new();
                        loop {
                            let idx = next.fetch_add(1, Ordering::Relaxed);
                            if idx >= pending.len() {
                                break;
                            }
                            let (local_hits, local_skipped) = scan_level1_dir(&pending[idx]);
                            out.push((idx, local_hits, local_skipped));
                        }
                        out
                    }));
                }
                handles
                    .into_iter()
                    .map(|handle| handle.join().unwrap_or_default())
                    .collect()
            });
        let mut ordered: Vec<_> = worker_results.into_iter().flatten().collect();
        ordered.sort_by_key(|(idx, _, _)| *idx);
        for (_, local_hits, local_skipped) in ordered {
            hits.extend(local_hits);
            skipped.extend(local_skipped);
        }
    }
    // `read_dir` 的顺序不是契约；排好序，先到先赢的判定才可复现。
    hits.sort_by(|left, right| left.db_dir.cmp(&right.db_dir));
    Ok((hits, skipped))
}

fn scan_level1_dir(level1: &Path) -> (Vec<DbDirHit>, Vec<String>) {
    let mut hits = Vec::new();
    let mut skipped = Vec::new();
    let level2_dirs = match subdirs(level1, &mut skipped) {
        Ok(dirs) => dirs,
        Err(error) => {
            skipped.push(format!("{}: {error}", level1.display()));
            return (hits, skipped);
        }
    };
    let mut found_here = false;
    let mut deeper = Vec::new();
    for level2 in level2_dirs {
        if ends_with_db_suffix(&level2) {
            push_hit(&mut hits, level1, &level2);
            found_here = true;
        } else if !is_skipped(&level2) {
            deeper.push(level2);
        }
    }
    if found_here {
        // 这是一个项目目录：它其余的子目录是 `amsdflts`、`amsmac` 那些，不是更多项目。
        return (hits, skipped);
    }
    for level2 in deeper {
        let level3_dirs = match subdirs(&level2, &mut skipped) {
            Ok(dirs) => dirs,
            Err(error) => {
                skipped.push(format!("{}: {error}", level2.display()));
                continue;
            }
        };
        for level3 in level3_dirs {
            if ends_with_db_suffix(&level3) {
                push_hit(&mut hits, &level2, &level3);
            }
        }
    }
    (hits, skipped)
}

fn push_hit(hits: &mut Vec<DbDirHit>, project_dir: &Path, db_dir: &Path) {
    if let Some(code) = code_of(db_dir) {
        hits.push(DbDirHit {
            code,
            project_dir: project_dir.to_path_buf(),
            db_dir: db_dir.to_path_buf(),
        });
    }
}

/// 列出目录下的子目录。单个条目读不动只跳过并记进 `skipped`；`read_dir` 本身失败才算这个目录失败。
fn subdirs(dir: &Path, skipped: &mut Vec<String>) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                skipped.push(format!("{} 下的一项: {error}", dir.display()));
                continue;
            }
        };
        let path = entry.path();
        // 目录联接（junction）与目录符号链接在 `file_type()` 里报 symlink，不报 dir；现场把项目目录挂成联接
        // 指到别的卷是常见摆法，跟到目标再判一次，断链的自然落空。
        let is_dir = match entry.file_type() {
            Ok(kind) => kind.is_dir() || (kind.is_symlink() && path.is_dir()),
            Err(_) => path.is_dir(),
        };
        if is_dir {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// `ams000` 是库目录，`ams1000` 不是：项目代号不以数字收尾，`000` 前面紧挨着的字符是数字时判否。
fn ends_with_db_suffix(path: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    let name = name.to_string_lossy();
    let Some(prefix) = name.strip_suffix(DB_DIR_SUFFIX) else {
        return false;
    };
    !prefix.ends_with(|ch: char| ch.is_ascii_digit())
}

/// `acp000` → `acp`。调用前已经过 [`ends_with_db_suffix`]。
fn code_of(db_dir: &Path) -> Option<String> {
    let name = db_dir.file_name()?.to_str()?;
    let code = name.strip_suffix(DB_DIR_SUFFIX)?;
    if code.is_empty() {
        return None;
    }
    Some(code.to_ascii_lowercase())
}

fn is_skipped(dir: &Path) -> bool {
    dir.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            SKIPPED_DIR_NAMES
                .iter()
                .any(|skipped| name.eq_ignore_ascii_case(skipped))
        })
}

/// 同一个项目目录的 key：先尽量落到真实路径上（吃掉联接、8.3 短名、大小写），拿不到就退回字面量。
/// 只用在已经扫到、确知可达的目录上；对掉线的 UNC 路径 `canonicalize` 会阻塞。
fn path_identity(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut text = resolved.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        text = text.to_ascii_lowercase();
        if let Some(rest) = text.strip_prefix("//?/unc/") {
            text = format!("//{rest}");
        } else if let Some(rest) = text.strip_prefix("//?/") {
            text = rest.to_string();
        }
    }
    while text.len() > 1 && text.ends_with('/') {
        text.pop();
    }
    text
}

/// 文件页 0 自报的库号。
pub fn database_mark(path: &Path) -> Result<u32, String> {
    crate::meta::DbDescriptor::read_file(path)
        .map(|descriptor| descriptor.db_mark)
        .map_err(|error| error.to_string())
}

/// 在库目录列表中寻找 `<代号>sys`（文件名不区分大小写）。
pub fn find_sys_file(dirs: &[PathBuf], code: &str) -> Option<PathBuf> {
    let lower = code.to_ascii_lowercase();
    let wanted_lower = format!("{lower}sys");
    let wanted_orig = format!("{code}sys");
    for dir in dirs {
        let candidate = dir.join(&wanted_lower);
        if candidate.is_file() {
            return Some(candidate);
        }
        if wanted_orig != wanted_lower {
            let candidate = dir.join(&wanted_orig);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    dirs.iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten())
        .find_map(|entry| {
            let matched = entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(&wanted_lower));
            if !matched {
                return None;
            }
            let path = entry.path();
            path.is_file().then_some(path)
        })
}

/// 定位成功：这个项目码（或项目目录）在哪个根、哪个目录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectLocation {
    /// 大写项目码；按目录名定位时是该目录下见到的码，多个时以 `+` 连。
    pub code: String,
    /// 赢的那个根在 `scans` 里的下标。
    pub root_index: usize,
    pub project_dir: PathBuf,
    /// 这个项目目录下的库目录（按目录名定位时含全部码）。
    pub db_dirs: Vec<PathBuf>,
    /// 后面的根里同码、同名的副本：只记不选。
    pub shadowed: Vec<PathBuf>,
    /// 前面的根里因为同码两处而放弃的那些，给人看。
    pub problems: Vec<String>,
}

/// 定位失败的每一种原因都说清找过哪里，不存在「找不到就凑一个」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocateFailure {
    /// 可达的根都看过了、都没有。`unreachable` 非空时它可能在那里，但这里不猜。
    NotFound {
        searched: Vec<PathBuf>,
        unreachable: Vec<PathBuf>,
    },
    /// 每一处命中都在冲突里（同一个根下两处），没有一个根给得出答案。
    Conflict {
        conflicts: Vec<(PathBuf, Vec<PathBuf>)>,
    },
}

impl fmt::Display for LocateFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound {
                searched,
                unreachable,
            } => {
                if searched.is_empty() {
                    write!(f, "没有一个搜索根可达")?;
                } else {
                    write!(
                        f,
                        "在 {} 个可达的搜索根里都没有（找过：{}）",
                        searched.len(),
                        join_paths(searched)
                    )?;
                }
                if !unreachable.is_empty() {
                    write!(
                        f,
                        "；另有 {} 个根不可达（{}），它可能在那里",
                        unreachable.len(),
                        join_paths(unreachable)
                    )?;
                }
                Ok(())
            }
            Self::Conflict { conflicts } => {
                write!(f, "同一个搜索根里出现两处，无法取舍：")?;
                for (index, (root, dirs)) in conflicts.iter().enumerate() {
                    if index > 0 {
                        write!(f, "；")?;
                    }
                    write!(f, "{} 下 {}", root.display(), join_paths(dirs))?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for LocateFailure {}

fn join_paths(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// 按项目码定位：先到的根赢，同根两处冲突不选，其余记影子。
pub fn locate_code(scans: &[RootScan], code: &str) -> Result<ProjectLocation, LocateFailure> {
    let wanted = code.trim().to_ascii_lowercase();
    locate_by(scans, &wanted.to_ascii_uppercase(), |hit| {
        hit.code == wanted
    })
}

/// 按项目目录名定位（`AvevaMarineSample`）：匹配 `project_dir` 的最后一段，不区分大小写。
pub fn locate_project_folder(
    scans: &[RootScan],
    folder: &str,
) -> Result<ProjectLocation, LocateFailure> {
    let wanted = folder.trim();
    let mut location = locate_by(scans, "", |hit| {
        hit.project_dir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
    })?;
    let mut codes: Vec<String> = location
        .db_dirs
        .iter()
        .filter_map(|dir| code_of(dir))
        .map(|code| code.to_ascii_uppercase())
        .collect();
    codes.sort();
    codes.dedup();
    location.code = codes.join("+");
    Ok(location)
}

fn locate_by(
    scans: &[RootScan],
    code: &str,
    matches: impl Fn(&DbDirHit) -> bool,
) -> Result<ProjectLocation, LocateFailure> {
    let mut winner: Option<ProjectLocation> = None;
    let mut shadowed = Vec::new();
    let mut conflicts: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for (index, scan) in scans.iter().enumerate() {
        let hits: Vec<&DbDirHit> = scan.hits.iter().filter(|hit| matches(hit)).collect();
        if hits.is_empty() {
            continue;
        }
        // 同一个根里落在不同项目目录下是冲突（备份副本、拷来拷去的旧项目）。
        let mut by_project_dir: BTreeMap<String, Vec<&DbDirHit>> = BTreeMap::new();
        for hit in &hits {
            by_project_dir
                .entry(path_identity(&hit.project_dir))
                .or_default()
                .push(hit);
        }
        if by_project_dir.len() > 1 {
            conflicts.push((
                scan.root.clone(),
                hits.iter().map(|hit| hit.db_dir.clone()).collect(),
            ));
            continue;
        }
        let db_dirs: Vec<PathBuf> = hits.iter().map(|hit| hit.db_dir.clone()).collect();
        match winner {
            None => {
                winner = Some(ProjectLocation {
                    code: code.to_string(),
                    root_index: index,
                    project_dir: hits[0].project_dir.clone(),
                    db_dirs,
                    shadowed: Vec::new(),
                    problems: Vec::new(),
                });
            }
            Some(_) => shadowed.extend(db_dirs),
        }
    }
    match winner {
        Some(mut location) => {
            location.shadowed = shadowed;
            location.problems = conflicts
                .iter()
                .map(|(root, dirs)| {
                    format!(
                        "搜索根 {} 下同码出现两处（{}），该根对它不给答案，已改用后面的根",
                        root.display(),
                        join_paths(dirs)
                    )
                })
                .collect();
            Ok(location)
        }
        None if !conflicts.is_empty() => Err(LocateFailure::Conflict { conflicts }),
        None => Err(LocateFailure::NotFound {
            searched: scans
                .iter()
                .filter(|scan| scan.reachable)
                .map(|scan| scan.root.clone())
                .collect(),
            unreachable: scans
                .iter()
                .filter(|scan| !scan.reachable)
                .map(|scan| scan.root.clone())
                .collect(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(root: &Path, relative: &[&str]) {
        for path in relative {
            std::fs::create_dir_all(root.join(path)).unwrap();
        }
    }

    fn scan(roots: &[&Path]) -> Vec<RootScan> {
        let roots: Vec<PathBuf> = roots.iter().map(|root| root.to_path_buf()).collect();
        scan_roots(&roots, DEFAULT_ROOT_SCAN_TIMEOUT)
    }

    #[test]
    fn the_three_layouts_are_found_and_a_project_folder_is_not_searched_further() {
        let root = tempfile::tempdir().unwrap();
        dirs(
            root.path(),
            &[
                "ams000",
                "AvevaCatalogue/ACP000",
                "AvevaCatalogue/acpdflts/zzz000",
                "slyk/YCYK-E3D/acw000",
            ],
        );
        let scans = scan(&[root.path()]);
        assert!(scans[0].reachable);
        assert_eq!(scans[0].codes_seen(), vec!["acp", "acw", "ams"]);
        let acp = locate_code(&scans, "acp").unwrap();
        assert_eq!(acp.code, "ACP");
        assert_eq!(acp.project_dir, root.path().join("AvevaCatalogue"));
        assert_eq!(acp.db_dirs, vec![root.path().join("AvevaCatalogue/ACP000")]);
        assert_eq!(locate_code(&scans, "AMS").unwrap().project_dir, root.path());
        assert_eq!(
            locate_code(&scans, "acw").unwrap().project_dir,
            root.path().join("slyk/YCYK-E3D")
        );
    }

    #[test]
    fn a_digit_before_the_suffix_and_backup_folders_are_not_projects() {
        let root = tempfile::tempdir().unwrap();
        dirs(
            root.path(),
            &["Proj/ams1000", "backup/Old/acp000", "Proj2/back/scb000"],
        );
        let scans = scan(&[root.path()]);
        assert!(scans[0].hits.is_empty(), "{:?}", scans[0].hits);
        assert!(matches!(
            locate_code(&scans, "acp"),
            Err(LocateFailure::NotFound { .. })
        ));
    }

    #[test]
    fn the_first_root_wins_and_a_conflicting_root_is_passed_over() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let third = tempfile::tempdir().unwrap();
        dirs(first.path(), &["A/acp000", "B/acp000"]);
        dirs(second.path(), &["C/acp000"]);
        dirs(third.path(), &["D/acp000"]);
        let scans = scan(&[first.path(), second.path(), third.path()]);
        let located = locate_code(&scans, "acp").unwrap();
        assert_eq!(located.root_index, 1);
        assert_eq!(located.project_dir, second.path().join("C"));
        assert_eq!(located.shadowed, vec![third.path().join("D/acp000")]);
        assert_eq!(located.problems.len(), 1);
        assert!(matches!(
            locate_code(&scans[..1], "acp"),
            Err(LocateFailure::Conflict { .. })
        ));
    }

    #[test]
    fn a_root_that_is_itself_a_db_dir_and_an_unreachable_root() {
        let root = tempfile::tempdir().unwrap();
        dirs(root.path(), &["ams000"]);
        let missing = root.path().join("missing");
        let scans = scan(&[&root.path().join("ams000"), &missing]);
        assert_eq!(
            locate_code(&scans, "ams").unwrap().project_dir,
            root.path().join("ams000")
        );
        assert!(!scans[1].reachable);
        match locate_code(&scans, "scb") {
            Err(LocateFailure::NotFound { unreachable, .. }) => {
                assert_eq!(unreachable, vec![missing])
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_project_folder_is_located_by_its_name() {
        let root = tempfile::tempdir().unwrap();
        dirs(root.path(), &["AvevaMarineSample/ams000"]);
        let scans = scan(&[root.path()]);
        let located = locate_project_folder(&scans, "avevamarinesample").unwrap();
        assert_eq!(located.code, "AMS");
        assert_eq!(located.project_dir, root.path().join("AvevaMarineSample"));
    }

    #[test]
    fn find_sys_file_matches_case_insensitively_and_skips_directory_with_same_name() {
        let dir_only = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir_only.path().join("zdjsys")).unwrap();
        let real_dir = tempfile::tempdir().unwrap();
        let mixed = real_dir.path().join("ZdjSys");
        std::fs::write(&mixed, b"sys").unwrap();

        let found = find_sys_file(
            &[dir_only.path().to_path_buf(), real_dir.path().to_path_buf()],
            "ZDJ",
        )
        .expect("should find sys file");
        assert_eq!(found.parent(), Some(real_dir.path()));
        assert!(found
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("zdjsys")));
        assert_eq!(std::fs::read(&found).unwrap(), b"sys");
    }
}
