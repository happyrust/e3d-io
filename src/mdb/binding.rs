//! 把 MDB 声明的库绑到文件（搬自 gen-model `data_interface::mdb_membership` 的 `bind_declared`、
//! `locate_declared` 与 `pick_within_project`，另加文件号与文件头核对）。
//!
//! 每条声明只在它 `PROJ` 指的项目里找（空 = 声明它的项目）。别的项目里同号的文件只记作影子，不顶替：
//! 库号只在一个项目内唯一，悄悄换一个就是绑到了别人的库。
//!
//! 文件名里的数是文件号（[`DeclaredDb::file_number`]，`FINO`，为 0 时等于库号），不一定是库号。一个项目里
//! `<代号><文件号>` 是 master，`<代号><文件号>_<NNNN>` 是 extract 层；extract 号最高的那份是工作文件，
//! master 只在没有 extract 时作答（gen-model ADR-028）。按后缀匹配是错的：`100_0001` 也是 `ams8100_0001` 的
//! 尾巴。
//!
//! 两套命名会撞号：TEST 项目的 `TES007`（文件头自报库号 7015）与 `tes0007_0001`（自报 7）都是文件号 7。
//! 所以挑之前先读候选文件的页 0：自报库号不是声明的库号就不绑，只进影子。头读不出来的候选按名字留着。
//! gen-model 按库号拼名、不看文件头，在 TEST 上会把库号 3 绑到 `TES003`（实为 7002）。
//!
//! 磁盘只在两处碰：每个库目录限时枚举一次；每条声明读它候选文件的头 64 字节。gen-model 曾经逐条声明重扫目录、
//! 逐文件 stat，一个 480 库的 MDB 在共享盘根上启动静默了几十分钟；掉线的 SMB 上单次 `read_dir` 也能挂住。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use super::declaration::{DeclaredDb, MdbDeclaration, TemplateSource};
use super::locate::{locate_code, RootScan, DEFAULT_ROOT_SCAN_TIMEOUT};
use crate::db_element::{template_file_for, DbElementError, DbFilePin, DbFileResolver, DbSet};
use crate::meta::DbDescriptor;
use crate::schema::SchemaPack;

/// 单个库目录的枚举限时，与搜索根扫描同值。
pub const DIR_SCAN_TIMEOUT: Duration = DEFAULT_ROOT_SCAN_TIMEOUT;

/// 绑定时一个库目录的枚举进度（[`MdbBinding::bind_located_observed`]）。掉线的共享盘上 `read_dir` 会挂住，
/// 开始一条、结论一条，才指得出停在哪个目录。
#[derive(Debug, Clone)]
pub enum DirScanEvent<'a> {
    Started {
        project: &'a str,
        dir: &'a Path,
    },
    Finished {
        project: &'a str,
        dir: &'a Path,
        /// 目录里的文件数。
        entries: usize,
        /// 其中文件名解得成库文件的数。
        db_files: usize,
        elapsed: Duration,
    },
    Failed {
        project: &'a str,
        dir: &'a Path,
        reason: &'a str,
    },
}

/// 一条声明绑到的文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundDb {
    pub declared: DeclaredDb,
    /// 绑到的文件；它的项目里没有对得上的文件（或项目没找到）时为 `None`。声明了却不在盘上是部署问题，
    /// 留着给人看。
    pub path: Option<PathBuf>,
    /// `path` 来自哪个项目（大写代号）。
    pub project: Option<String>,
    /// 同一个文件号的其他文件：本项目较低的 extract 层与 master、文件头自报别的库号的文件，加上别的项目里
    /// 同号的文件。
    pub shadowed: Vec<PathBuf>,
}

/// 参与绑定的一个项目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundProject {
    /// 大写代号。
    pub code: String,
    pub db_dirs: Vec<PathBuf>,
}

/// 一个 MDB 声明绑到文件以后的样子。
#[derive(Debug, Clone)]
pub struct MdbBinding {
    /// 声明它的项目（大写代号）。
    pub declaring: String,
    /// 声明它的项目在前，其余是 `PROJ` 点到、找得到的项目。
    pub projects: Vec<BoundProject>,
    /// 与 `MdbDeclaration::databases` 同序。
    pub databases: Vec<BoundDb>,
    /// 找不到的项目、枚举不动的目录、候选文件全是别的库的声明。「读不动」与「里面没有」在下游都长成
    /// 「声明了没文件」，所以要说。
    pub problems: Vec<String>,
    /// 枚举过的目录数：每个目录只枚举一次。
    pub dirs_scanned: usize,
    /// 枚举到的文件条目总数。
    pub entries: usize,
    /// 声明是不是读全了（[`MdbDeclaration::complete`]）。不全时不能断言某个库号不在 MDB 里。
    pub declaration_complete: bool,
    pub(crate) descriptors: HashMap<PathBuf, DbDescriptor>,
}

/// 绑好的 MDB 当 [`DbFileResolver`] 用：库号 → 绑上的文件与它类型的模板，会话钉最新。
#[derive(Debug, Clone, Default)]
pub struct MdbResolver {
    pins: BTreeMap<u32, DbFilePin>,
    declared: BTreeSet<u32>,
    complete: bool,
}

impl MdbResolver {
    /// 能给出文件的库号。
    pub fn dbnos(&self) -> impl Iterator<Item = u32> + '_ {
        self.pins.keys().copied()
    }
}

impl DbFileResolver for MdbResolver {
    fn resolve(&self, dbno: u32) -> Option<DbFilePin> {
        self.pins.get(&dbno).cloned()
    }

    /// 声明读全了、这个号又不在里面，才答「不在 MDB 里」。声明了却没绑上的库答 `false`：那是部署问题，
    /// 调用方要报错，不能当成 E3D 自己也读不到的引用。
    fn outside_mdb(&self, dbno: u32) -> bool {
        self.complete && !self.declared.contains(&dbno)
    }
}

/// 绑定失败。
#[derive(Debug, thiserror::Error)]
pub enum BindError {
    #[error("库号 {dbno}（PROJ {code:?}）在 {projects:?} 里都能绑上，不任选一个")]
    Ambiguous {
        dbno: u32,
        code: Option<String>,
        projects: Vec<String>,
    },
}

impl MdbBinding {
    /// 把 `declaration` 的库绑到文件。`declaring` 是声明它的项目代号，`own_dirs` 是那个项目的库目录；
    /// 声明里 `PROJ` 点到的其他项目在 `scans` 里按代号找（[`locate_code`]），找不到的只记问题，它的库留着不绑。
    pub fn bind(
        declaration: &MdbDeclaration,
        declaring: &str,
        own_dirs: &[PathBuf],
        scans: &[RootScan],
    ) -> Result<Self, BindError> {
        let declaring = declaring.trim().to_ascii_uppercase();
        let mut problems = Vec::new();
        let mut projects = vec![BoundProject {
            code: declaring.clone(),
            db_dirs: own_dirs.to_vec(),
        }];
        let foreign: BTreeSet<String> = declaration
            .databases
            .iter()
            .filter_map(|database| database.project_code.clone())
            .filter(|code| !code.eq_ignore_ascii_case(&declaring))
            .collect();
        for code in foreign {
            match locate_code(scans, &code) {
                Ok(location) => {
                    problems.extend(location.problems);
                    projects.push(BoundProject {
                        code,
                        db_dirs: location.db_dirs,
                    });
                }
                Err(failure) => problems.push(format!(
                    "项目 {code} 找不到，它声明里的库不会绑上：{failure}"
                )),
            }
        }
        let mut binding = Self::bind_located(
            &declaration.databases,
            &declaring,
            projects,
            declaration.complete(),
        )?;
        problems.append(&mut binding.problems);
        binding.problems = problems;
        Ok(binding)
    }

    /// [`Self::bind`] 的后半：项目已经定位好，只绑文件。调用方自己定位、自己缓存项目目录时用。
    ///
    /// `declaring` 是 `projects` 里声明项目那一项的 `code`，比较不分大小写。`PROJ` 非空的声明按文件名里的代号选，
    /// 所以 `code` 写代号还是写项目目录名都行。
    pub fn bind_located(
        databases: &[DeclaredDb],
        declaring: &str,
        projects: Vec<BoundProject>,
        declaration_complete: bool,
    ) -> Result<Self, BindError> {
        Self::bind_located_observed(
            databases,
            declaring,
            projects,
            declaration_complete,
            &mut |_| {},
        )
    }

    /// [`Self::bind_located`]，每个库目录枚举前后各报一次进度（[`DirScanEvent`]）。
    pub fn bind_located_observed(
        databases: &[DeclaredDb],
        declaring: &str,
        projects: Vec<BoundProject>,
        declaration_complete: bool,
        observer: &mut dyn FnMut(&DirScanEvent<'_>),
    ) -> Result<Self, BindError> {
        let mut problems = Vec::new();
        let inventories: Vec<(String, DirInventory)> = projects
            .iter()
            .map(|project| {
                (
                    project.code.clone(),
                    DirInventory::from_dirs(
                        &project.code,
                        &project.db_dirs,
                        DIR_SCAN_TIMEOUT,
                        &mut *observer,
                    ),
                )
            })
            .collect();
        let mut dirs_scanned = 0;
        let mut entries = 0;
        for (code, inventory) in &inventories {
            dirs_scanned += inventory.dirs_scanned;
            entries += inventory.entries;
            problems.extend(
                inventory
                    .problems
                    .iter()
                    .map(|problem| format!("项目 {code}：{problem}")),
            );
        }

        let candidates: Vec<PathBuf> = {
            let file_numbers: HashSet<u32> = databases
                .iter()
                .map(|declared| declared.file_number)
                .collect();
            let mut seen = HashSet::new();
            let mut paths = Vec::new();
            for (_, inventory) in &inventories {
                for number in &file_numbers {
                    if let Some(entries) = inventory.by_number.get(number) {
                        for (_, path) in entries {
                            if seen.insert(path.clone()) {
                                paths.push(path.clone());
                            }
                        }
                    }
                }
            }
            paths
        };
        let descriptors = probe_descriptors_concurrent(&candidates);
        let header_lookup =
            |path: &Path| -> Option<u32> { descriptors.get(path).map(|desc| desc.db_mark) };

        let mut bound = Vec::with_capacity(databases.len());
        for declared in databases {
            let found = locate_declared(&inventories, declaring, declared, &header_lookup)?;
            let (path, project) = match found.located {
                Some((project, path)) => (Some(path), Some(project)),
                None => {
                    if !found.shadowed.is_empty() {
                        problems.push(format!(
                            "库号 {}（{}，文件号 {}）没绑上：同号的文件都在别的项目里，或文件头自报别的库号（{}）",
                            declared.dbno,
                            declared.name,
                            declared.file_number,
                            found
                                .shadowed
                                .iter()
                                .map(|path| path.display().to_string())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                    (None, None)
                }
            };
            bound.push(BoundDb {
                declared: declared.clone(),
                path,
                project,
                shadowed: found.shadowed,
            });
        }
        Ok(Self {
            declaring: declaring.to_string(),
            projects,
            databases: bound,
            problems,
            dirs_scanned,
            entries,
            declaration_complete,
            descriptors,
        })
    }

    /// 返回绑定阶段已缓存的文件页 0 自报库号；仅在绑定未缓存时才回退读取文件头时，由调用方按需兜底。
    pub fn cached_database_mark(&self, path: &Path) -> Option<u32> {
        self.descriptors
            .get(path)
            .map(|descriptor| descriptor.db_mark)
    }

    pub(crate) fn descriptor_for(&self, path: &Path) -> Option<DbDescriptor> {
        self.descriptors
            .get(path)
            .cloned()
            .or_else(|| descriptor(path))
    }

    /// 拿去开库的 resolver。模板按每个文件头自报的库类型选：schema 包登记了的用它登记的，没登记的在包的
    /// 二进制目录里按 E3D 的命名法找（[`template_file_for`]）。类型读不出或找不到模板的库不进表，原因在第二项。
    pub fn resolver(&self, schema: &SchemaPack) -> (MdbResolver, Vec<String>) {
        self.resolver_with(schema)
    }

    /// 以任意 [`TemplateSource`] 构造开库用的 resolver，按每个文件头自报的库类型挑选模板。
    pub fn resolver_with(&self, templates: &dyn TemplateSource) -> (MdbResolver, Vec<String>) {
        let mut problems = Vec::new();
        let binaries = templates
            .attlib()
            .ok()
            .and_then(|attlib| attlib.parent().map(Path::to_path_buf));
        let mut resolver = MdbResolver {
            declared: self
                .databases
                .iter()
                .map(|database| database.declared.dbno)
                .collect(),
            complete: self.declaration_complete,
            ..MdbResolver::default()
        };
        for database in &self.databases {
            let Some(path) = &database.path else {
                continue;
            };
            let Some(db_type) = self
                .descriptor_for(path)
                .and_then(|descriptor| descriptor.db_type_name().map(|name| name.to_string()))
            else {
                problems.push(format!(
                    "{} 的文件头读不出库类型，库号 {} 不进 resolver",
                    path.display(),
                    database.declared.dbno
                ));
                continue;
            };
            let template = templates.template(&db_type).ok().or_else(|| {
                binaries
                    .as_deref()
                    .and_then(|dir| template_file_for(dir, &db_type).ok())
                    .filter(|template| template.is_file())
            });
            let Some(template) = template else {
                problems.push(format!(
                    "库号 {} 的类型 {db_type} 在 schema 包里没有模板，不进 resolver",
                    database.declared.dbno
                ));
                continue;
            };
            resolver.pins.insert(
                database.declared.dbno,
                DbFilePin {
                    file: path.clone(),
                    template,
                    db_type: Some(db_type),
                    sesno: None,
                },
            );
        }
        (resolver, problems)
    }

    /// 用给定 schema 包的 `attlib.dat` 与模板直接打开此 MDB 对应的 [`DbSet`]，并返回 resolver 未纳入的库诊断。
    pub fn open_db_set(&self, schema: &SchemaPack) -> Result<(Arc<DbSet>, Vec<String>), DbElementError> {
        let attlib_path = schema.attlib().map_err(|error| DbElementError::Open {
            file: schema.root().to_path_buf(),
            detail: error.to_string(),
        })?;
        let (resolver, problems) = self.resolver(schema);
        let set = DbSet::with_attlib_file_and_resolver(&attlib_path, Box::new(resolver))?;
        Ok((Arc::new(set), problems))
    }

    /// 声明了却没绑上文件的库数。
    pub fn unbound(&self) -> usize {
        self.databases
            .iter()
            .filter(|database| database.path.is_none())
            .count()
    }
}

/// 并发预读候选项文件的页 0 描述符；读不出来的留空，保持原有顺序不干扰调用方语义。
fn probe_descriptors_concurrent(paths: &[PathBuf]) -> HashMap<PathBuf, DbDescriptor> {
    if paths.len() <= 1 {
        let mut out = HashMap::with_capacity(paths.len());
        for path in paths {
            if let Some(desc) = descriptor(path) {
                out.insert(path.clone(), desc);
            }
        }
        return out;
    }
    let next = AtomicUsize::new(0);
    let workers = paths.len().min(16);
    let batches: Vec<Vec<(PathBuf, DbDescriptor)>> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            handles.push(scope.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let idx = next.fetch_add(1, Ordering::Relaxed);
                    if idx >= paths.len() {
                        break;
                    }
                    let path = &paths[idx];
                    if let Some(desc) = descriptor(path) {
                        local.push((path.clone(), desc));
                    }
                }
                local
            }));
        }
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap_or_default())
            .collect()
    });
    let mut out = HashMap::with_capacity(paths.len());
    for batch in batches {
        for (path, desc) in batch {
            out.insert(path, desc);
        }
    }
    out
}

/// 文件页 0 的描述符；读不出或解不出是 `None`。
pub(super) fn descriptor(path: &Path) -> Option<DbDescriptor> {
    DbDescriptor::read_file(path).ok()
}

/// 库文件名 `<代号><文件号>` 或 `<代号><文件号>_<NNNN>`。
#[derive(Debug, Clone, PartialEq, Eq)]
struct DbFileName {
    prefix: String,
    number: u32,
    extract: Option<u32>,
}

/// 解析库文件名。`sys`/`com`/`mis`/`glb` 是项目管理库，不是带号的库。
fn parse_db_file_name(name: &str) -> Option<DbFileName> {
    let bytes = name.as_bytes();
    if bytes.len() <= 3 || !bytes[..3].iter().all(u8::is_ascii_alphabetic) {
        return None;
    }
    let rest = &name[3..];
    if matches!(
        rest.to_ascii_lowercase().as_str(),
        "sys" | "com" | "mis" | "glb"
    ) {
        return None;
    }
    let (number, extract) = match rest.split_once('_') {
        Some((number, sequence)) => {
            if sequence.len() != 4 || !sequence.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            (number, Some(sequence.parse::<u32>().ok()?))
        }
        None => (rest, None),
    };
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(DbFileName {
        prefix: name[..3].to_string(),
        number: number.parse().ok()?,
        extract,
    })
}

/// 一个项目若干库目录的一次性快照：文件号 → (extract 号, 文件)。
#[derive(Debug, Default)]
struct DirInventory {
    /// 无后缀 master 的 extract 是 `None`。一个文件号可能有好几份文件，全留着交给 [`pick_within_project`]。
    by_number: BTreeMap<u32, Vec<(Option<u32>, PathBuf)>>,
    problems: Vec<String>,
    dirs_scanned: usize,
    entries: usize,
}

impl DirInventory {
    /// 逐个目录各枚举一遍，前后各报一次进度。单个目录失败只让它自己缺席并记问题。
    fn from_dirs(
        project: &str,
        dirs: &[PathBuf],
        timeout: Duration,
        observer: &mut dyn FnMut(&DirScanEvent<'_>),
    ) -> Self {
        let mut inventory = Self::default();
        for dir in dirs {
            observer(&DirScanEvent::Started { project, dir });
            let started = Instant::now();
            match scan_db_dir(dir, timeout) {
                Ok(paths) => {
                    let entries = paths.len();
                    let mut db_files = 0;
                    inventory.dirs_scanned += 1;
                    inventory.entries += entries;
                    for path in paths {
                        let Some(parsed) = path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .and_then(parse_db_file_name)
                        else {
                            continue;
                        };
                        db_files += 1;
                        inventory
                            .by_number
                            .entry(parsed.number)
                            .or_default()
                            .push((parsed.extract, path));
                    }
                    observer(&DirScanEvent::Finished {
                        project,
                        dir,
                        entries,
                        db_files,
                        elapsed: started.elapsed(),
                    });
                }
                Err(error) => {
                    observer(&DirScanEvent::Failed {
                        project,
                        dir,
                        reason: &error,
                    });
                    inventory
                        .problems
                        .push(format!("库目录 {} 枚举失败：{error}", dir.display()));
                }
            }
        }
        inventory
    }
}

/// 在工作线程里枚举一个库目录下的文件，调用方等到截止；超时按目录不可达处理，线程自行收尾。
/// 判文件用枚举自带的 `file_type()`（共享盘上不再多一次往返），读不到才退回 `is_file()`。
fn scan_db_dir(dir: &Path, timeout: Duration) -> Result<Vec<PathBuf>, String> {
    let (sender, receiver) = mpsc::channel();
    let owned = dir.to_path_buf();
    std::thread::Builder::new()
        .name(format!("mdb-bind-scan {}", dir.display()))
        .spawn(move || {
            let result = match std::fs::read_dir(&owned) {
                Ok(entries) => Ok(entries
                    .filter_map(Result::ok)
                    .filter(|entry| {
                        entry
                            .file_type()
                            .map(|kind| kind.is_file())
                            .unwrap_or_else(|_| entry.path().is_file())
                    })
                    .map(|entry| entry.path())
                    .collect::<Vec<PathBuf>>()),
                Err(error) => Err(error.to_string()),
            };
            let _ = sender.send(result);
        })
        .map_err(|error| format!("起不了枚举线程: {error}"))?;
    match receiver.recv_timeout(timeout) {
        Ok(result) => result,
        Err(_) => Err(format!("{} s 未答，按目录不可达处理", timeout.as_secs())),
    }
}

/// 一条声明在全部项目里找到的结果。
struct Found {
    /// (项目, 文件)。
    located: Option<(String, PathBuf)>,
    shadowed: Vec<PathBuf>,
}

/// 只在声明的项目里绑。`PROJ` 为空时取声明它的项目；否则取文件名代号等于 `PROJ` 的那份。别处同号的文件
/// 只进影子。两个项目都能答是错误。
fn locate_declared(
    projects: &[(String, DirInventory)],
    declaring: &str,
    declared: &DeclaredDb,
    header: &dyn Fn(&Path) -> Option<u32>,
) -> Result<Found, BindError> {
    let code = declared.project_code.as_deref();
    let mut matches = Vec::new();
    let mut shadowed = Vec::new();
    for (project, inventory) in projects {
        let (winner, rest) =
            pick_within_project(inventory, declared.file_number, declared.dbno, header);
        let Some(path) = winner else {
            shadowed.extend(rest);
            continue;
        };
        let selected = match code {
            None => project.eq_ignore_ascii_case(declaring),
            Some(code) => path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(parse_db_file_name)
                .is_some_and(|file| file.prefix.eq_ignore_ascii_case(code)),
        };
        if selected {
            matches.push((project.clone(), path, rest));
        } else {
            shadowed.push(path);
            shadowed.extend(rest);
        }
    }
    if matches.len() > 1 {
        return Err(BindError::Ambiguous {
            dbno: declared.dbno,
            code: code.map(str::to_string),
            projects: matches.into_iter().map(|(project, _, _)| project).collect(),
        });
    }
    Ok(match matches.pop() {
        Some((project, path, mut rest)) => {
            rest.extend(shadowed);
            Found {
                located: Some((project, path)),
                shadowed: rest,
            }
        }
        None => Found {
            located: None,
            shadowed,
        },
    })
}

/// 一个项目里一个文件号的文件。文件头自报别的库号的先剔掉；余下的 extract 号最高的是工作文件，
/// master 只在没有 extract 时作答。没挑中的（含剔掉的）全进第二项。先排序再挑，结果与枚举顺序无关。
fn pick_within_project(
    inventory: &DirInventory,
    file_number: u32,
    dbno: u32,
    header: &dyn Fn(&Path) -> Option<u32>,
) -> (Option<PathBuf>, Vec<PathBuf>) {
    let mut masters: Vec<PathBuf> = Vec::new();
    let mut leaves: Vec<(u32, PathBuf)> = Vec::new();
    let mut foreign: Vec<PathBuf> = Vec::new();
    for (extract, path) in inventory.by_number.get(&file_number).into_iter().flatten() {
        if header(path).is_some_and(|stated| stated != dbno) {
            foreign.push(path.clone());
            continue;
        }
        match extract {
            Some(number) => leaves.push((*number, path.clone())),
            None => masters.push(path.clone()),
        }
    }
    leaves.sort();
    masters.sort();
    foreign.sort();

    let mut rest: Vec<PathBuf> = Vec::new();
    let winner = match leaves.last().map(|(extract, _)| *extract) {
        Some(top) => {
            let (working, older): (Vec<_>, Vec<_>) =
                leaves.into_iter().partition(|(extract, _)| *extract == top);
            let mut working = working.into_iter().map(|(_, path)| path);
            let winner = working.next();
            rest.extend(working);
            rest.extend(older.into_iter().map(|(_, path)| path));
            rest.extend(masters);
            winner
        }
        None => {
            let mut masters = masters.into_iter();
            let winner = masters.next();
            rest.extend(masters);
            winner
        }
    };
    rest.extend(foreign);
    (winner, rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdb::DbAccess;
    use crate::refno::RefNo;

    fn files(dir: &Path, names: &[&str]) {
        std::fs::create_dir_all(dir).unwrap();
        for name in names {
            std::fs::write(dir.join(name), b"").unwrap();
        }
    }

    fn inventory(dir: &Path) -> DirInventory {
        DirInventory::from_dirs("TEST", &[dir.to_path_buf()], DIR_SCAN_TIMEOUT, &mut |_| {})
    }

    #[test]
    fn every_directory_reports_its_start_and_its_outcome() {
        let root = tempfile::tempdir().unwrap();
        files(root.path(), &["ams7999_0001", "notes.txt"]);
        let missing = root.path().join("missing");
        let mut events = Vec::new();
        DirInventory::from_dirs(
            "AMS",
            &[root.path().to_path_buf(), missing.clone()],
            DIR_SCAN_TIMEOUT,
            &mut |event| {
                events.push(match event {
                    DirScanEvent::Started { dir, .. } => format!("start {}", dir.display()),
                    DirScanEvent::Finished {
                        dir,
                        entries,
                        db_files,
                        ..
                    } => format!("done {} {entries} {db_files}", dir.display()),
                    DirScanEvent::Failed { dir, .. } => format!("fail {}", dir.display()),
                })
            },
        );
        assert_eq!(
            events,
            [
                format!("start {}", root.path().display()),
                format!("done {} 2 1", root.path().display()),
                format!("start {}", missing.display()),
                format!("fail {}", missing.display()),
            ]
        );
    }

    fn declared(dbno: u32, file_number: u32, project_code: Option<&str>) -> DeclaredDb {
        DeclaredDb {
            curd_index: 0,
            element: RefNo::new(24575, 1),
            via: None,
            dbno,
            file_number,
            styp: Some(1),
            project_code: project_code.map(str::to_string),
            name: String::new(),
            access: DbAccess::default(),
        }
    }

    fn no_header(_: &Path) -> Option<u32> {
        None
    }

    #[test]
    fn file_names_are_a_code_a_number_and_an_optional_extract() {
        let parsed = parse_db_file_name("ams7999_0001").unwrap();
        assert_eq!(
            (parsed.prefix.as_str(), parsed.number, parsed.extract),
            ("ams", 7999, Some(1))
        );
        assert_eq!(parse_db_file_name("ams7999").unwrap().extract, None);
        assert_eq!(parse_db_file_name("TES007").unwrap().number, 7);
        assert!(parse_db_file_name("amssys").is_none());
        assert!(parse_db_file_name("ams7999_01").is_none());
        assert!(parse_db_file_name("ams7999_0001.bak").is_none());
        assert!(parse_db_file_name("ams").is_none());
    }

    #[test]
    fn the_highest_extract_wins_and_the_master_only_answers_alone() {
        let root = tempfile::tempdir().unwrap();
        files(
            root.path(),
            &[
                "ams100",
                "ams100_0001",
                "ams100_0003",
                "ams8100_0001",
                "ams200",
            ],
        );
        let inventory = inventory(root.path());
        let (winner, rest) = pick_within_project(&inventory, 100, 100, &no_header);
        assert_eq!(winner, Some(root.path().join("ams100_0003")));
        assert_eq!(
            rest,
            vec![root.path().join("ams100_0001"), root.path().join("ams100")]
        );
        assert_eq!(
            pick_within_project(&inventory, 200, 200, &no_header).0,
            Some(root.path().join("ams200"))
        );
        assert_eq!(
            pick_within_project(&inventory, 300, 300, &no_header),
            (None, Vec::new())
        );
    }

    #[test]
    fn a_file_whose_header_states_another_database_is_never_bound() {
        let root = tempfile::tempdir().unwrap();
        files(root.path(), &["TES007", "tes0007_0001", "TES503"]);
        let inventory = inventory(root.path());
        let header = |path: &Path| match path.file_name()?.to_str()? {
            "TES007" => Some(7015),
            "tes0007_0001" => Some(7),
            "TES503" => Some(3),
            _ => None,
        };
        let projects = vec![("TES".to_string(), inventory)];

        let templates =
            locate_declared(&projects, "TES", &declared(7015, 7, None), &header).unwrap();
        assert_eq!(
            templates.located,
            Some(("TES".to_string(), root.path().join("TES007")))
        );
        assert_eq!(templates.shadowed, vec![root.path().join("tes0007_0001")]);

        let styles = locate_declared(&projects, "TES", &declared(7, 7, None), &header).unwrap();
        assert_eq!(
            styles.located,
            Some(("TES".to_string(), root.path().join("tes0007_0001")))
        );

        let pipes = locate_declared(&projects, "TES", &declared(3, 503, None), &header).unwrap();
        assert_eq!(
            pipes.located,
            Some(("TES".to_string(), root.path().join("TES503")))
        );

        let stray = locate_declared(&projects, "TES", &declared(8, 7, None), &header).unwrap();
        assert_eq!(stray.located, None);
        assert_eq!(stray.shadowed.len(), 2);
    }

    #[test]
    fn a_declaration_binds_only_in_its_own_project() {
        let root = tempfile::tempdir().unwrap();
        let ams = root.path().join("ams000");
        let acp = root.path().join("acp000");
        files(&ams, &["ams7006_0001", "ams5100_0001"]);
        files(&acp, &["acp7006_0001"]);
        let projects = vec![
            ("AMS".to_string(), inventory(&ams)),
            ("ACP".to_string(), inventory(&acp)),
        ];

        let foreign = locate_declared(
            &projects,
            "AMS",
            &declared(7006, 7006, Some("ACP")),
            &no_header,
        )
        .unwrap();
        assert_eq!(
            foreign.located,
            Some(("ACP".to_string(), acp.join("acp7006_0001")))
        );
        assert_eq!(foreign.shadowed, vec![ams.join("ams7006_0001")]);

        let own =
            locate_declared(&projects, "AMS", &declared(7006, 7006, None), &no_header).unwrap();
        assert_eq!(
            own.located,
            Some(("AMS".to_string(), ams.join("ams7006_0001")))
        );
        assert_eq!(own.shadowed, vec![acp.join("acp7006_0001")]);

        let elsewhere = locate_declared(
            &projects,
            "AMS",
            &declared(7006, 7006, Some("SCB")),
            &no_header,
        )
        .unwrap();
        assert_eq!(elsewhere.located, None);
        let missing =
            locate_declared(&projects, "AMS", &declared(9999, 9999, None), &no_header).unwrap();
        assert_eq!(missing.located, None);
    }

    #[test]
    fn two_projects_answering_one_declaration_is_an_error() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("one");
        let second = root.path().join("two");
        files(&first, &["acp7006_0001"]);
        files(&second, &["acp7006_0001"]);
        let projects = vec![
            ("ONE".to_string(), inventory(&first)),
            ("TWO".to_string(), inventory(&second)),
        ];
        assert!(matches!(
            locate_declared(
                &projects,
                "AMS",
                &declared(7006, 7006, Some("ACP")),
                &no_header
            ),
            Err(BindError::Ambiguous { dbno: 7006, .. })
        ));
    }

    #[test]
    fn an_unreadable_directory_is_a_problem_not_an_error() {
        let root = tempfile::tempdir().unwrap();
        let inventory = inventory(&root.path().join("missing"));
        assert_eq!(inventory.dirs_scanned, 0);
        assert_eq!(inventory.problems.len(), 1);
    }
}
