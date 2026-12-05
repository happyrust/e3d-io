//! `DbElement` 句柄门面：对标 core.dll 之上的 `Aveva.Core.Database.DbElement` 读侧 API。
//!
//! 对标口径见 gen-model `docs/plans/2026-08-30-core-dll-api-alignment.md`（S1）。
//! 行为规格 = .NET 反射面（`.ida_scratch/e3d_dbelem_api.txt`），原生落点 = core.dll
//! （`0x5xxxxxx`）的 FORTRAN 读库家族：树导航 `idlib/IDQNXT·FORWAR`、typed getter
//! `getattlib/GAT*`、ref 工具 `dbreflib/NULREF·EQREF`。本文件不复刻它们的实现，
//! 只把本 crate 已有的原语（索引下降、记录解析、描述符抽取）收拢成同语义的句柄面。
//!
//! 几条语义边界，都是量出来的，不是设计出来的：
//!
//! * **`IsDeleted` 没有墓碑位。** dabacon 的删除判据是「活树键集不含它」——单时点
//!   只能回答 [`DbElement::exists`]；跨时点判删走 `index::diff`（矩阵 G 组）。
//! * **成员表保持文件原序**（G3 约束）：不排序、不去重。`build/NXTITM`
//!   （0x102547f5）就是这么遍历的，生成链的成员序敏感（BRAN 管路）。
//! * **名字没有原生索引。** dabacon 只有 refno 主索引，名字是一条存储属性
//!   （`getattlib/GATSTR` 读 NAME），所以 [`DbSet::find_named`] 是一次 Named 档
//!   全树扫——这是原生语义的成本。要反复按名查的调用方自建加速结构
//!   （gen-model 的 `direct_index` 就是），别在循环里调这条。
//! * **typed getter 按文件自报的形状投影**（[`DescriptorValue`]）。DB 读侧那套
//!   「schema 定形」（`NamedAttrMap`）是消费方语义，留在 gen-model 的
//!   `direct_attmap`，本 crate 不搬也不复制——一个形状两处权威必然分叉。
//!
//! 跨库：`RefNo` 自带库号（[`RefNo::dbno`]，core.dll `sub_5AEB6B0` 的位布局），
//! 引用跳转按它到 [`DbSet`] 池里找已开库。没注册的库**报错**，不猜；装了
//! [`DbFileResolver`] 的池子会先问一次 resolver（gen-model 拿 `CataDbLocator`
//! 实现它，就得到 `DirectStore::pin_from_locator` 同款的按需补开）。
//!
//! 用户属性（UDA）：模板只声明系统属性，`:HXYsize` 这类名字与元素上按键存的值之间
//! 那张表在 **MDB 的 DICT 库**里（`UKEY` / `OLDKEY` / `STUDNA` / `ELEL`，见
//! [`crate::uda_catalog`]）。消费方按 MDB 的 `CURD` 序读出字典、
//! [`DbSet::with_uda_catalog`] 挂上，本池的每个句柄就按同一张表答：
//! [`DbElement::attribute`] 认 `:名`（`Q :HXYsize` 那条路），
//! [`DbElement::uda_by_key`] 认键（目录表达式 `( :HXYsize[2] )` 存的是键，走这条），
//! 没挂字典就两条都答「不认识」——不猜名字，也不拿别的库的同名顶替。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};

use crate::attr_formula;
use crate::element_name::{self, ElementName};
use crate::engine::{ReadOnlyEngine, ResolveError, ScanTier};
use crate::error::E3dReaderError;
use crate::fast_hash::FxHashMap;
use crate::record::catalogue_eval::{AttributeNumber, ParamEnv};
use crate::record::catalogue_pml;
use crate::record::descriptor::{stored_expression_words, DescriptorValue, ElementExtraction};
use crate::record::element::ParsedElement;
use crate::record::template::TemplateProvider;
use crate::refno::RefNo;
use crate::uda_catalog::{self, UdaCatalog};

/// 开一个库所需的文件三元组：库文件、该库类型的模板文件、时点。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbFilePin {
    pub file: PathBuf,
    /// 该库类型的 `*vir.dat` 模板（`DESI` → `desvir.dat`）。见 [`template_file_for`]。
    pub template: PathBuf,
    /// 库类型（`DESI`/`CATA`/…）。给了就校验模板文件头的 `template_type`，
    /// 拿错模板（用 desvir 抽 CATA 库）读出来的是别人的 schema，宁可开库就报。
    pub db_type: Option<String>,
    /// `Some(n)` = 按会话 n 打开（copy-on-write 索引选哪棵树下降）；
    /// `None` = 开库那一刻解一次文件自报的最新，然后在本池生命周期内冻住——
    /// 与 gen-model `DirectStore` 对目录库的语义一致，**不是**「每次读最新」。
    pub sesno: Option<u32>,
}

/// E3D 的模板命名法：通常是库类型前三字母小写 + `vir.dat`。
///
/// Global DB 是安装格式里的唯一历史例外：文件头/模板类型自报 `GLOB`，但 AVEVA
/// 发布的文件名是 `glbvir.dat`，不是机械截断得到的 `glovir.dat`。其余类型仍派生，
/// 不维护一张会在新类型上静默退成 DESI 的不完整表。
pub fn template_file_for(template_dir: &Path, db_type: &str) -> Result<PathBuf, DbElementError> {
    let stem = if db_type.eq_ignore_ascii_case("GLOB") {
        "glb".to_string()
    } else {
        db_type.chars().take(3).collect::<String>().to_lowercase()
    };
    if stem.chars().count() != 3 {
        return Err(DbElementError::Open {
            file: template_dir.to_path_buf(),
            detail: format!("db_type {db_type:?} is too short to name a template file"),
        });
    }
    Ok(template_dir.join(format!("{stem}vir.dat")))
}

/// 池子没开过的库从哪来。
///
/// [`DbSet`] 遇到未注册的 dbno 时问一次；回 `None` 就地报
/// [`DbElementError::DbNotRegistered`]，不做第二次猜测。gen-model 侧用它的
/// 库定位器实现本 trait，即可复现 `DirectStore` 的跨库按需补开。
pub trait DbFileResolver: Send + Sync {
    fn resolve(&self, dbno: u32) -> Option<DbFilePin>;

    /// [`Self::resolve`] 给不出文件的这个库号，是不是**确知**不在这次会话的 MDB 里。
    ///
    /// 「给不出文件」有两种，后果相反，只有 resolver 分得清：
    ///
    /// - 库是 MDB 的成员，只是这边没读到（文件缺、目录没给全）——配置问题，调用方得报错，不能悄悄少画；
    /// - 库根本不在 MDB 里——E3D 自己也读不到它，指过去的引用在 E3D 里是 `Unknown Ref`，与指到索引里
    ///   没有的元素（[`DbElementError::NotFound`]）同一个结局。
    ///
    /// 只在**有依据**时答 `true`：手上有完整的成员清单（或者项目的库登记表），而这个号不在里面。分不清就答
    /// `false`——调用方把 `false` 当「不知道」，照旧报错。缺省实现就是「不知道」，所以没实现这个方法的
    /// resolver 行为与以前一字不差。
    ///
    /// 经 [`DbSet::outside_mdb`] 问，不直接调：池里已经开着的库不该再问 resolver。
    fn outside_mdb(&self, _dbno: u32) -> bool {
        false
    }
}

/// 门面的错误。每条都说清是哪个库/哪个元素/哪个属性，静默失效是大忌。
#[derive(Debug, thiserror::Error)]
pub enum DbElementError {
    #[error("db {dbno} 没注册进这个 DbSet，resolver 也给不出它的文件")]
    DbNotRegistered { dbno: u32 },
    #[error("{}: 文件自报 db {actual}，与要求的 db {expected} 不符", file.display())]
    DbNumberMismatch {
        file: PathBuf,
        expected: u32,
        actual: u32,
    },
    #[error("{}: 文件自报类型 {actual}，与要求的 {expected} 不符", file.display())]
    DbTypeMismatch {
        file: PathBuf,
        expected: String,
        actual: String,
    },
    #[error("db {dbno} 会话 {sesno} 的索引里没有 {refno}")]
    NotFound { refno: RefNo, dbno: u32, sesno: u32 },
    #[error("db {dbno}: {source}")]
    Io { dbno: u32, source: E3dReaderError },
    #[error("open {}: {detail}", file.display())]
    Open { file: PathBuf, detail: String },
    #[error("{refno}: 记录解析失败: {detail}")]
    Parse { refno: RefNo, detail: String },
    #[error("{refno}: {source}")]
    Extract { refno: RefNo, source: ResolveError },
    #[error("元素 {refno}（{noun}）的模板里没有属性 {name}")]
    UnknownAttribute {
        refno: RefNo,
        noun: String,
        name: String,
    },
    /// 按键读 UDA（[`DbElement::uda_by_key`]）答不上：池子没挂字典、字典里没有这个键、
    /// 或字典定义对这个 noun 无效（E3D：`User defined attribute :X not valid for element`）。
    /// 三种都不是「unset」——unset 是字典认这个键、元素上没存值。
    #[error("元素 {refno}（{noun}）的 UDA 键 0x{key:08X}：{detail}")]
    Uda {
        refno: RefNo,
        noun: String,
        key: u32,
        detail: String,
    },
    #[error("{refno} 的属性 {name} 是 {found}，不是 {wanted}")]
    TypeMismatch {
        refno: RefNo,
        name: String,
        found: String,
        wanted: &'static str,
    },
    #[error("从 {start} 上溯 owner 链在 {at} 转回头了，没到根")]
    OwnerCycle { start: RefNo, at: RefNo },
    /// E3D 现算的伪属性（`POS`/`ORI` 在电缆桥架件上、`DDES` 之类）没算出来。
    ///
    /// 与 [`DbElementError::UnknownAttribute`] 分开：属性在字典里**有**、只是
    /// 值不在记录里而要按别处的数据推——推不出来是数据关系断了（`POSREF`
    /// 指空、路径没有点），不是模板缺字段。Core 那头对应的是 `getAtt` 返回
    /// false 并往 `MR_Message` 里塞一条编号错误。
    #[error("元素 {refno}（{noun}）的伪属性 {name} 现算失败: {detail}")]
    PseudoAttribute {
        refno: RefNo,
        noun: String,
        name: String,
        detail: String,
    },
    #[error("DbSet 里的锁被另一个线程的 panic 毒化了")]
    Poisoned,
}

/// 一个库的打开态：引擎（已钉会话）+ 该库类型的模板 provider。
///
/// 与 gen-model `DirectStore` 的 `DbSession` 同构；文件身份守卫（FileReplaced）
/// 是水位/工程语义，留在消费方，这里不复制。
struct OpenDb {
    dbno: u32,
    engine: ReadOnlyEngine,
    provider: TemplateProvider,
    /// 实际钉住的会话号：`pin.sesno` 给了就是它，没给就是开库时解出的冻结点。
    pinned_sesno: u32,
    source: DbSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbSource {
    pub file: PathBuf,
    pub sesno: u32,
    pub len: u64,
    pub modified: Option<std::time::SystemTime>,
    pub created: Option<std::time::SystemTime>,
}

impl DbSource {
    pub fn is_current(&self) -> std::io::Result<bool> {
        let metadata = std::fs::metadata(&self.file)?;
        Ok(metadata.len() == self.len
            && metadata.modified().ok() == self.modified
            && metadata.created().ok() == self.created)
    }
}

#[derive(Debug, Clone)]
pub struct DbMetadata {
    pub dbnum: u32,
    pub db_type: String,
    pub source: DbSource,
    pub world: RefNo,
    pub extent_ref0s: Vec<u32>,
}

impl OpenDb {
    fn open(pin: &DbFilePin) -> Result<Self, DbElementError> {
        let fail = |detail: String| DbElementError::Open {
            file: pin.file.clone(),
            detail,
        };
        let metadata = std::fs::metadata(&pin.file).map_err(|error| fail(error.to_string()))?;
        let engine = match pin.sesno {
            Some(sesno) => ReadOnlyEngine::open_at(&pin.file, sesno),
            None => ReadOnlyEngine::open(&pin.file),
        }
        .map_err(|error| fail(format!("open at {:?}: {error}", pin.sesno)))?;

        let dbno = engine.descriptor().db_mark;
        let pinned_sesno = engine.session().sesno;
        let source = DbSource {
            file: pin.file.clone(),
            sesno: pinned_sesno,
            len: metadata.len(),
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
        };
        if !source
            .is_current()
            .map_err(|error| fail(error.to_string()))?
        {
            return Err(fail("source changed while opening frozen session".into()));
        }

        if let Some(expected) = pin.db_type.as_ref() {
            let actual = engine.descriptor().db_type_name().unwrap_or_default();
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(DbElementError::DbTypeMismatch {
                    file: pin.file.clone(),
                    expected: expected.clone(),
                    actual,
                });
            }
        }

        let expected_type = pin.db_type.as_deref().map(e3d_attlib::db1_hash);
        let provider = TemplateProvider::open(&pin.template, expected_type)
            .map_err(|error| fail(format!("open template {}: {error}", pin.template.display())))?;

        Ok(Self {
            dbno,
            engine,
            provider,
            pinned_sesno,
            source,
        })
    }
}

/// 按 dbno 池化的已开库集合，[`DbElement`] 句柄的宿主。
///
/// 对标 `MDB.GetDB(n)` 那一层的机制（矩阵 I 组）；MDB 的成员清单语义
/// （SYS 库 `CURD`）是 S4 的活，不在这里冒充。
///
/// 并发姿势与 `DirectStore` 相同：池表锁与会话锁分离，拿到 `Arc` 就放掉表锁，
/// 任何路径不得在持有会话锁时写池表。
struct DbSlot {
    db: Mutex<OpenDb>,
    templates: RwLock<HashMap<u32, Option<Arc<crate::record::template::NounTemplate>>>>,
}

impl DbSlot {
    fn new(opened: OpenDb) -> Self {
        Self {
            db: Mutex::new(opened),
            templates: RwLock::new(HashMap::new()),
        }
    }

    fn template_for(
        &self,
        refno: RefNo,
        noun_hash: u32,
    ) -> Result<Arc<crate::record::template::NounTemplate>, DbElementError> {
        if let Some(entry) = self
            .templates
            .read()
            .map_err(|_| DbElementError::Poisoned)?
            .get(&noun_hash)
            .cloned()
        {
            return entry.ok_or(DbElementError::Extract {
                refno,
                source: ResolveError::TemplateMissing(noun_hash),
            });
        }
        let loaded = {
            let mut db = self.db.lock().map_err(|_| DbElementError::Poisoned)?;
            db.provider
                .template_for(noun_hash)
                .map_err(|source| DbElementError::Extract {
                    refno,
                    source: ResolveError::TemplateLoad(source),
                })?
                .cloned()
                .map(Arc::new)
        };
        self.templates
            .write()
            .map_err(|_| DbElementError::Poisoned)?
            .entry(noun_hash)
            .or_insert_with(|| loaded.clone());
        loaded.ok_or(DbElementError::Extract {
            refno,
            source: ResolveError::TemplateMissing(noun_hash),
        })
    }
}

static NEXT_DBSET_ID: AtomicU64 = AtomicU64::new(1);

fn next_dbset_id() -> u64 {
    NEXT_DBSET_ID.fetch_add(1, Ordering::Relaxed)
}

pub struct DbSet {
    set_id: u64,
    cache_epoch: AtomicU64,
    attlib: Arc<e3d_attlib::AttlibData>,
    dbs: RwLock<HashMap<u32, Arc<DbSlot>>>,
    resolver: Option<Box<dyn DbFileResolver>>,
    element_cache: Option<RwLock<DbElementCaches>>,
    /// 池级元素缓存最多装多少个元素（全池、跨库合计；0 = 不限）。见 [`DbSet::with_element_cache_limit`]。
    element_cache_limit: usize,
    /// 全池已缓存的 `parsed` 条数（抽取总跟在解析后面，所以它就是元素数），与
    /// [`DbSet::cached_element_count`] 同一个数，只是不用逐库拿锁去数。
    element_cache_entries: AtomicUsize,
    opening: Mutex<HashMap<u32, Arc<Mutex<()>>>>,
    uda: Option<Arc<UdaCatalog>>,
}

const ELEMENT_CACHE_SHARDS: usize = 64;

#[repr(align(128))]
struct CacheShard(RwLock<ElementCache>);

impl Default for CacheShard {
    fn default() -> Self {
        Self(RwLock::new(ElementCache::default()))
    }
}

struct ShardedElementCache {
    shards: [CacheShard; ELEMENT_CACHE_SHARDS],
}

impl Default for ShardedElementCache {
    fn default() -> Self {
        Self {
            shards: std::array::from_fn(|_| CacheShard::default()),
        }
    }
}

impl ShardedElementCache {
    #[inline]
    fn shard(&self, refno: RefNo) -> &RwLock<ElementCache> {
        let idx = (((refno.word1.wrapping_mul(2_654_435_761)) >> 26) as usize)
            & (ELEMENT_CACHE_SHARDS - 1);
        &self.shards[idx].0
    }
}

type DbElementCaches = FxHashMap<u32, Arc<ShardedElementCache>>;

#[derive(Clone)]
struct TlsDbCacheEntry {
    set_id: u64,
    epoch: u64,
    dbno: u32,
    cache: Weak<ShardedElementCache>,
}

struct TlsDbCacheRing {
    slots: [Option<TlsDbCacheEntry>; 8],
    next_evict: usize,
}

impl Default for TlsDbCacheRing {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
            next_evict: 0,
        }
    }
}

const TLS_ELEM_SLOTS: usize = 512;

#[derive(Clone)]
struct TlsParsedSlot {
    set_id: u64,
    epoch: u64,
    refno: RefNo,
    val: Weak<ParsedElement>,
}

#[derive(Clone)]
struct TlsExtractSlot {
    set_id: u64,
    epoch: u64,
    refno: RefNo,
    val: Weak<ElementExtraction>,
}

struct TlsElemCache {
    parsed: Box<[Option<TlsParsedSlot>; TLS_ELEM_SLOTS]>,
    extraction: Box<[Option<TlsExtractSlot>; TLS_ELEM_SLOTS]>,
}

impl Default for TlsElemCache {
    fn default() -> Self {
        Self {
            parsed: Box::new(std::array::from_fn(|_| None)),
            extraction: Box::new(std::array::from_fn(|_| None)),
        }
    }
}

#[inline]
fn tls_elem_slot_idx(refno: RefNo) -> usize {
    ((((refno.word1.wrapping_mul(2_654_435_761)) >> 16) ^ refno.word0) as usize)
        & (TLS_ELEM_SLOTS - 1)
}

thread_local! {
    static TLS_DB_CACHE: RefCell<TlsDbCacheRing> = RefCell::new(TlsDbCacheRing::default());
    static TLS_ELEM_CACHE: RefCell<TlsElemCache> = RefCell::new(TlsElemCache::default());
}

/// 池级元素缓存（默认关，见 [`DbSet::with_element_cache`]）。
///
/// 两张表分开：只导航（owner / members / 类型）的路径永远碰不到 `extraction`，
/// 合成一张就得为每个只读类型的元素也留一份描述符抽取。
#[derive(Default)]
struct ElementCache {
    parsed: FxHashMap<RefNo, Arc<ParsedElement>>,
    extraction: FxHashMap<RefNo, Arc<ElementExtraction>>,
}

/// A snapshot of the pool-level element cache ([`DbSet::element_cache_stats`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ElementCacheStats {
    /// Parsed records held (the number the entry cap counts).
    pub parsed_entries: usize,
    /// Descriptor extractions held (a subset of the parsed keys).
    pub extraction_entries: usize,
    /// Approximate bytes behind both tables; see the method for what is counted.
    pub approx_bytes: usize,
    /// The entry cap in force (`0` = unbounded, also when the cache is off).
    pub limit: usize,
}

impl std::fmt::Debug for DbSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let dbnos = self.db_numbers();
        f.debug_struct("DbSet")
            .field("dbs", &dbnos)
            .field("has_resolver", &self.resolver.is_some())
            .finish_non_exhaustive()
    }
}

impl DbSet {
    pub fn new(attlib: Arc<e3d_attlib::AttlibData>) -> Self {
        Self {
            set_id: next_dbset_id(),
            cache_epoch: AtomicU64::new(0),
            attlib,
            dbs: RwLock::new(HashMap::new()),
            resolver: None,
            element_cache: None,
            element_cache_limit: 0,
            element_cache_entries: AtomicUsize::new(0),
            opening: Mutex::new(HashMap::new()),
            uda: None,
        }
    }

    /// 本池的唯一标识，供上游按会话隔离衍生缓存。
    pub fn cache_id(&self) -> u64 {
        self.set_id
    }

    /// 本池元素缓存清理/换库的单调版本号。
    pub fn cache_epoch(&self) -> u64 {
        self.cache_epoch.load(Ordering::Acquire)
    }

    /// 本池共享的属性字典。
    pub fn attlib(&self) -> &Arc<e3d_attlib::AttlibData> {
        &self.attlib
    }

    /// 挂上字典库的 UDA 定义，让 `:NAME` 这种项目属性也能按名字读。
    ///
    /// 默认不挂：系统属性来自 `attlib.dat` 与该库的 `*vir.dat`，项目属性不在那儿
    /// ——UDA 的值是按 `UKEY` 存在元素显式流里的裸哈希，没有这张表就只有键没有名字，
    /// [`DbElement::attribute`] 问 `:HXYsize` 只会得到 `UnknownAttribute`。
    ///
    /// 挂不挂由调用方决定，而不是池子自己去找字典库：一来名单是 MDB 的事
    /// （SYS 库 `CURD`，跨项目，`AvevaMarineSample /ALL` 声明的六个字典库有四个
    /// 在别的项目底下，扫目录猜会错），二来**挂上就会改变几何**——目录表达式里
    /// `( :HXYsize[2] )` 这一类在挂之前求不出值、挂上之后求得出，管身该不该长出来
    /// 是消费方的判断，不是格式库的。
    pub fn with_uda_catalog(mut self, catalog: Arc<UdaCatalog>) -> Self {
        self.uda = Some(catalog);
        self
    }

    /// 本池挂着的 UDA 字典（[`DbSet::with_uda_catalog`]），没挂是 `None`。
    ///
    /// 渲染目录表达式时拿它把 `:0x17EF4B61` 这样的键印回名字
    /// （[`crate::record::catalogue_pml::render_with_dictionary`]）。
    pub fn uda_catalog(&self) -> Option<&Arc<UdaCatalog>> {
        self.uda.as_ref()
    }

    /// 打开**池级**元素缓存：同一个 refno 的记录解析与描述符抽取全池只做一次。
    ///
    /// 默认关，因为内存形状该由消费方决定（句柄级 `OnceLock` 是格式库的下限承诺）。
    /// 打开它换来的是「跨句柄」那部分重复——[`DbSet::element`] 每次都造新句柄，于是
    /// owner 链上溯与目录链走查（`SPRE→SPCO→CATR→SCOM→GMRE`）会把同一批祖先和同一批
    /// 目录件反复查索引、反复解析。
    ///
    /// 实测（ams8000，e3d-model `gen_ams`，2026-09-04）：6088 个元素跑出 88 万次记录解析
    /// 与 79 万次描述符抽取，**每元素真读 145 遍**，合计 5.9s，占生成总时间 88%；
    /// 句柄级 `OnceLock` 只挡下其中 24%。
    ///
    /// 代价默认是无界：缓存条目随实际读到的元素数增长，不淘汰。生成一棵子树是有界的，
    /// 长驻进程按库全量读则不是——那种场景自己建一个短命 `DbSet`，或者用
    /// [`DbSet::with_element_cache_limit`] 给它一个元素数上限。
    ///
    /// 缓存的正确性挂在**会话钉死**上：[`DbSet::add_db`] 换库会连同该库的缓存条目一起丢，
    /// 因为换了时点再用旧解析读到的就是上一个时点的树。
    pub fn with_element_cache(mut self) -> Self {
        self.element_cache = Some(RwLock::new(FxHashMap::default()));
        self
    }

    /// 打开池级元素缓存，并给它一个**元素数**上限（全池、跨库合计；`0` = 不限，等同于
    /// [`DbSet::with_element_cache`]）。
    ///
    /// 满了**整张清**：再装第 `max_entries + 1` 个元素时先把全池缓存清空、再装它，下一次读
    /// 从文件重来。不做 LRU——按访问序簿记要在每次命中的读路径上写一笔，而这张缓存的命中率
    /// 是每元素上百次；「满则清」零簿记，代价只是清空之后那一小段重新变冷。正在读的句柄
    /// 手里的 `Arc` 不受影响。计数只数 `parsed`（抽取总跟在解析后面，
    /// 与 [`DbSet::cached_element_count`] 同一口径）。
    pub fn with_element_cache_limit(mut self, max_entries: usize) -> Self {
        self.element_cache = Some(RwLock::new(FxHashMap::default()));
        self.element_cache_limit = max_entries;
        self
    }

    /// 池级元素缓存的元素数上限（0 = 不限 / 没开缓存）。
    pub fn element_cache_limit(&self) -> usize {
        self.element_cache_limit
    }

    pub fn with_resolver(
        attlib: Arc<e3d_attlib::AttlibData>,
        resolver: Box<dyn DbFileResolver>,
    ) -> Self {
        Self {
            set_id: next_dbset_id(),
            cache_epoch: AtomicU64::new(0),
            attlib,
            dbs: RwLock::new(HashMap::new()),
            resolver: Some(resolver),
            element_cache: None,
            element_cache_limit: 0,
            element_cache_entries: AtomicUsize::new(0),
            opening: Mutex::new(HashMap::new()),
            uda: None,
        }
    }

    /// 从 `attlib.dat` 文件直接建池。
    pub fn with_attlib_file(attlib_path: impl AsRef<Path>) -> Result<Self, DbElementError> {
        let attlib_path = attlib_path.as_ref();
        let attlib = e3d_attlib::AttlibData::parse_file(attlib_path).map_err(|error| {
            DbElementError::Open {
                file: attlib_path.to_path_buf(),
                detail: format!("parse attlib: {error}"),
            }
        })?;
        Ok(Self::new(Arc::new(attlib)))
    }

    /// Parse an attribute library and attach an on-demand cross-database resolver.
    ///
    /// Production model generation uses this instead of preloading every catalogue
    /// file.  The resolver owns project/MDB selection, including same-dbnum files
    /// from different projects; `DbSet` only freezes the selected file on first use.
    pub fn with_attlib_file_and_resolver(
        attlib_path: impl AsRef<Path>,
        resolver: Box<dyn DbFileResolver>,
    ) -> Result<Self, DbElementError> {
        let attlib_path = attlib_path.as_ref();
        let attlib = e3d_attlib::AttlibData::parse_file(attlib_path).map_err(|error| {
            DbElementError::Open {
                file: attlib_path.to_path_buf(),
                detail: format!("parse attlib: {error}"),
            }
        })?;
        Ok(Self::with_resolver(Arc::new(attlib), resolver))
    }

    /// 开一个库并按**文件自报**的库号（描述符 `db_mark`）登记。
    ///
    /// 同号重复登记以最后一次为准并丢掉旧会话——换了时点还接着用旧引擎，
    /// 读到的就是上一个时点的树。
    pub fn add_db(&self, pin: DbFilePin) -> Result<u32, DbElementError> {
        let opened = OpenDb::open(&pin)?;
        let dbno = opened.dbno;
        self.dbs
            .write()
            .map_err(|_| DbElementError::Poisoned)?
            .insert(dbno, Arc::new(DbSlot::new(opened)));
        self.cache_epoch.fetch_add(1, Ordering::Release);
        // 换库 = 换时点，该库此前解析出来的记录全部作废。少了这一步，池级缓存会
        // 把上一个会话的树一直喂下去，而且两边都不报错。
        self.forget_cached_db(dbno);
        Ok(dbno)
    }

    fn forget_cached_db(&self, dbno: u32) {
        let Some(cache) = self.element_cache.as_ref() else {
            return;
        };
        let Ok(mut cache) = cache.write() else {
            return;
        };
        if let Some(forgotten) = cache.remove(&dbno) {
            let parsed: usize = forgotten
                .shards
                .iter()
                .filter_map(|shard| shard.0.read().ok())
                .map(|cache| cache.parsed.len())
                .sum();
            self.cache_epoch.fetch_add(1, Ordering::Release);
            // 饱和减：`store_parsed` 在锁外并发加，计数本就是近似的，减到负数才是真错。
            let mut current = self.element_cache_entries.load(Ordering::Acquire);
            while let Err(actual) = self.element_cache_entries.compare_exchange_weak(
                current,
                current.saturating_sub(parsed),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                current = actual;
            }
        }
    }

    /// 满则清（[`DbSet::with_element_cache_limit`]）：全池缓存整张清空、计数归零。
    /// 别的线程手里已拿到的 `Arc<RwLock<ElementCache>>` 仍可读写，只是从此不在池表里。
    fn clear_element_cache(&self) {
        let Some(cache) = self.element_cache.as_ref() else {
            return;
        };
        if let Ok(mut cache) = cache.write() {
            cache.clear();
        }
        self.cache_epoch.fetch_add(1, Ordering::Release);
        self.element_cache_entries.store(0, Ordering::Release);
    }

    /// Create the next immutable MDB view, preserving unaffected open sessions
    /// and their caches by Arc. Existing callers retain this view and its pins.
    /// No database opens, element scans, or per-element cache copies occur here.
    pub fn fork_without(
        &self,
        changed: &HashSet<u32>,
        resolver: Box<dyn DbFileResolver>,
    ) -> Result<Self, DbElementError> {
        let dbs: HashMap<_, _> = self
            .dbs
            .read()
            .map_err(|_| DbElementError::Poisoned)?
            .iter()
            .filter(|(dbno, _)| !changed.contains(dbno))
            .map(|(dbno, slot)| (*dbno, slot.clone()))
            .collect();
        let element_cache = self
            .element_cache
            .as_ref()
            .map(|cache| {
                let retained: DbElementCaches = cache
                    .read()
                    .map_err(|_| DbElementError::Poisoned)?
                    .iter()
                    .filter(|(dbno, _)| dbs.contains_key(dbno))
                    .map(|(dbno, entries)| (*dbno, entries.clone()))
                    .collect();
                Ok::<_, DbElementError>(RwLock::new(retained))
            })
            .transpose()?;
        // 留下来的那几库的缓存条目跟着过来，计数按它们现在的样子重数一遍。
        let retained_entries = element_cache
            .as_ref()
            .and_then(|cache| cache.read().ok())
            .map(|databases| {
                databases
                    .values()
                    .flat_map(|db_cache| db_cache.shards.iter())
                    .filter_map(|shard| shard.0.read().ok())
                    .map(|cache| cache.parsed.len())
                    .sum()
            })
            .unwrap_or(0);
        Ok(Self {
            set_id: next_dbset_id(),
            cache_epoch: AtomicU64::new(0),
            attlib: self.attlib.clone(),
            dbs: RwLock::new(dbs),
            resolver: Some(resolver),
            element_cache,
            element_cache_limit: self.element_cache_limit,
            element_cache_entries: AtomicUsize::new(retained_entries),
            opening: Mutex::new(HashMap::new()),
            // 字典库有自己的生命周期（DICT 存盘才换），不随 DESI 换代作废。
            uda: self.uda.clone(),
        })
    }

    pub fn cached_element_count(&self) -> usize {
        self.element_cache
            .as_ref()
            .and_then(|cache| cache.read().ok())
            .map(|databases| {
                databases
                    .values()
                    .flat_map(|db_cache| db_cache.shards.iter())
                    .filter_map(|shard| shard.0.read().ok())
                    // Extraction always parses first, so parsed is the key union.
                    .map(|cache| cache.parsed.len())
                    .sum()
            })
            .unwrap_or_default()
    }

    /// What the pool-level element cache holds right now, with an **approximate**
    /// byte footprint — computed by walking every cached entry when asked, never
    /// stored anywhere. Per entry: the `Arc` block, the map slot and key, the
    /// inline struct and its heap payload ([`ParsedElement::approx_heap_bytes`] /
    /// [`ElementExtraction::approx_heap_bytes`]). Lengths, not capacities: the
    /// number is for a health page to relate to RSS, not an allocator audit.
    /// Walks each database's cache under its read lock, so it costs O(entries);
    /// call it at observation rate, not per element.
    pub fn element_cache_stats(&self) -> ElementCacheStats {
        // A `HashMap<RefNo, Arc<T>>` slot: key + pointer + control byte, rounded.
        const SLOT: usize = std::mem::size_of::<RefNo>() + std::mem::size_of::<usize>() + 8;
        // `Arc<T>` allocation header: strong + weak counts.
        const ARC: usize = 2 * std::mem::size_of::<usize>();
        let mut stats = ElementCacheStats {
            limit: self.element_cache_limit,
            ..ElementCacheStats::default()
        };
        let Some(databases) = self
            .element_cache
            .as_ref()
            .and_then(|cache| cache.read().ok())
        else {
            return stats;
        };
        for cache in databases
            .values()
            .flat_map(|db_cache| db_cache.shards.iter())
            .filter_map(|shard| shard.0.read().ok())
        {
            stats.parsed_entries += cache.parsed.len();
            stats.extraction_entries += cache.extraction.len();
            stats.approx_bytes += cache
                .parsed
                .values()
                .map(|parsed| {
                    SLOT + ARC + std::mem::size_of::<ParsedElement>() + parsed.approx_heap_bytes()
                })
                .sum::<usize>();
            stats.approx_bytes += cache
                .extraction
                .values()
                .map(|extraction| {
                    SLOT + ARC
                        + std::mem::size_of::<ElementExtraction>()
                        + extraction.approx_heap_bytes()
                })
                .sum::<usize>();
        }
        stats
    }

    fn cache_of_slow(&self, dbno: u32) -> Option<Arc<ShardedElementCache>> {
        let caches = self.element_cache.as_ref()?;
        if let Some(cache) = caches.read().ok()?.get(&dbno) {
            return Some(cache.clone());
        }
        Some(caches.write().ok()?.entry(dbno).or_default().clone())
    }

    #[inline]
    fn with_db_cache<R>(&self, dbno: u32, f: impl FnOnce(&ShardedElementCache) -> R) -> Option<R> {
        self.element_cache.as_ref()?;
        let epoch = self.cache_epoch.load(Ordering::Acquire);
        let set_id = self.set_id;
        let mut f = Some(f);
        let out = TLS_DB_CACHE.with(|cell| {
            let ring = cell.borrow();
            for slot in ring.slots.iter().flatten() {
                if slot.set_id == set_id && slot.epoch == epoch && slot.dbno == dbno {
                    if let Some(cache) = slot.cache.upgrade() {
                        return f.take().map(|cb| cb(&cache));
                    }
                }
            }
            None
        });
        if let Some(res) = out {
            return Some(res);
        }
        let cache = self.cache_of_slow(dbno)?;
        TLS_DB_CACHE.with(|cell| {
            let mut ring = cell.borrow_mut();
            let entry = TlsDbCacheEntry {
                set_id,
                epoch,
                dbno,
                cache: Arc::downgrade(&cache),
            };
            if let Some(existing) = ring
                .slots
                .iter_mut()
                .find_map(|s| s.as_mut().filter(|e| e.set_id == set_id && e.dbno == dbno))
            {
                *existing = entry;
            } else {
                let idx = ring.next_evict;
                ring.next_evict = (idx + 1) & 7;
                ring.slots[idx] = Some(entry);
            }
        });
        f.take().map(|cb| cb(&cache))
    }

    fn cached_parsed(&self, refno: RefNo) -> Option<Arc<ParsedElement>> {
        self.element_cache.as_ref()?;
        let epoch = self.cache_epoch.load(Ordering::Acquire);
        let set_id = self.set_id;
        let idx = tls_elem_slot_idx(refno);
        let l1_hit = TLS_ELEM_CACHE.with(|cell| {
            let cache = cell.borrow();
            cache.parsed[idx].as_ref().and_then(|slot| {
                if slot.set_id == set_id && slot.epoch == epoch && slot.refno == refno {
                    slot.val.upgrade()
                } else {
                    None
                }
            })
        });
        if let Some(hit) = l1_hit {
            return Some(hit);
        }
        let shared = self.with_db_cache(refno.dbno(), |cache| {
            cache
                .shard(refno)
                .read()
                .ok()?
                .parsed
                .get(&refno)
                .cloned()
        })??;
        TLS_ELEM_CACHE.with(|cell| {
            cell.borrow_mut().parsed[idx] = Some(TlsParsedSlot {
                set_id,
                epoch,
                refno,
                val: Arc::downgrade(&shared),
            });
        });
        Some(shared)
    }

    fn store_parsed(&self, refno: RefNo, parsed: Arc<ParsedElement>) {
        // 满则清：装第 limit + 1 个之前先整张清（[`DbSet::with_element_cache_limit`]）。
        // 计数是近似的（并发装入时可能多一两条），上限本来就是内存量级的旋钮，不求逐条精确。
        if self.element_cache_limit > 0
            && self.element_cache_entries.load(Ordering::Acquire) >= self.element_cache_limit
        {
            self.clear_element_cache();
        }
        let epoch = self.cache_epoch.load(Ordering::Acquire);
        let set_id = self.set_id;
        let idx = tls_elem_slot_idx(refno);
        let weak = Arc::downgrade(&parsed);
        self.with_db_cache(refno.dbno(), |cache| {
            if let Ok(mut guard) = cache.shard(refno).write() {
                if guard.parsed.insert(refno, parsed).is_none() {
                    self.element_cache_entries.fetch_add(1, Ordering::AcqRel);
                }
            }
        });
        TLS_ELEM_CACHE.with(|cell| {
            cell.borrow_mut().parsed[idx] = Some(TlsParsedSlot {
                set_id,
                epoch,
                refno,
                val: weak,
            });
        });
    }

    fn cached_extraction(&self, refno: RefNo) -> Option<Arc<ElementExtraction>> {
        self.element_cache.as_ref()?;
        let epoch = self.cache_epoch.load(Ordering::Acquire);
        let set_id = self.set_id;
        let idx = tls_elem_slot_idx(refno);
        let l1_hit = TLS_ELEM_CACHE.with(|cell| {
            let cache = cell.borrow();
            cache.extraction[idx].as_ref().and_then(|slot| {
                if slot.set_id == set_id && slot.epoch == epoch && slot.refno == refno {
                    slot.val.upgrade()
                } else {
                    None
                }
            })
        });
        if let Some(hit) = l1_hit {
            return Some(hit);
        }
        let shared = self.with_db_cache(refno.dbno(), |cache| {
            cache
                .shard(refno)
                .read()
                .ok()?
                .extraction
                .get(&refno)
                .cloned()
        })??;
        TLS_ELEM_CACHE.with(|cell| {
            cell.borrow_mut().extraction[idx] = Some(TlsExtractSlot {
                set_id,
                epoch,
                refno,
                val: Arc::downgrade(&shared),
            });
        });
        Some(shared)
    }

    fn store_extraction(&self, refno: RefNo, extraction: Arc<ElementExtraction>) {
        let epoch = self.cache_epoch.load(Ordering::Acquire);
        let set_id = self.set_id;
        let idx = tls_elem_slot_idx(refno);
        let weak = Arc::downgrade(&extraction);
        self.with_db_cache(refno.dbno(), |cache| {
            if let Ok(mut guard) = cache.shard(refno).write() {
                guard.extraction.insert(refno, extraction);
            }
        });
        TLS_ELEM_CACHE.with(|cell| {
            cell.borrow_mut().extraction[idx] = Some(TlsExtractSlot {
                set_id,
                epoch,
                refno,
                val: weak,
            });
        });
    }

    /// 已注册的库号，无序。
    pub fn db_numbers(&self) -> Vec<u32> {
        self.dbs
            .read()
            .map(|map| map.keys().copied().collect())
            .unwrap_or_default()
    }

    /// `dbno` 是不是**确知**不在这次会话的 MDB 里（[`DbFileResolver::outside_mdb`]）。
    ///
    /// 给读到 [`DbElementError::DbNotRegistered`] 的调用方用，回答「这条错误是配置没给全，还是 E3D 自己也
    /// 读不到这本库」：`true` = 后者，指过去的引用按悬空处理；`false` = 不知道，照旧当错误。
    ///
    /// 池里已经开着的库直接答 `false`、不问 resolver（开得出来就谈不上读不到）；没装 resolver 的池一律
    /// `false`。不开库、不做 I/O，答案只取决于 resolver 建好时手上的清单，所以同一个池问多少遍都一样——
    /// 全量生成与增量重建问的是同一个池，判据也就只有一份。
    pub fn outside_mdb(&self, dbno: u32) -> bool {
        let Some(resolver) = self.resolver.as_ref() else {
            return false;
        };
        // 锁中毒时答不了「开没开」，按「不知道」走。
        let open = self
            .dbs
            .read()
            .map(|dbs| dbs.contains_key(&dbno))
            .unwrap_or(true);
        !open && resolver.outside_mdb(dbno)
    }

    /// Already-open source identities, without resolving or opening anything.
    pub fn opened_sources(&self) -> Result<Vec<(u32, DbSource)>, DbElementError> {
        let slots: Vec<_> = self
            .dbs
            .read()
            .map_err(|_| DbElementError::Poisoned)?
            .iter()
            .map(|(dbnum, slot)| (*dbnum, slot.clone()))
            .collect();
        slots
            .into_iter()
            .map(|(dbnum, slot)| {
                let source = slot
                    .db
                    .lock()
                    .map_err(|_| DbElementError::Poisoned)?
                    .source
                    .clone();
                Ok((dbnum, source))
            })
            .collect()
    }

    /// Metadata from the same frozen engine used for element reads.
    pub fn metadata(&self, dbnum: u32) -> Result<DbMetadata, DbElementError> {
        self.with_db(dbnum, |db| {
            Ok(DbMetadata {
                dbnum,
                db_type: db.engine.descriptor().db_type_name().unwrap_or_default(),
                source: db.source.clone(),
                world: db.engine.descriptor().world_refno(),
                extent_ref0s: db.engine.file_info().extent_refs(db.engine.descriptor()),
            })
        })
    }

    /// 实际钉住的会话号。对拍时要把它跟每条比对记在一起：时点差不是读错。
    pub fn pinned_sesno(&self, dbno: u32) -> Option<u32> {
        let slot = self.dbs.read().ok()?.get(&dbno)?.clone();
        let sesno = slot.db.lock().ok()?.pinned_sesno;
        Some(sesno)
    }

    /// 一个**已注册**库的类型名（`DESI` / `CATA` / …），读自文件描述符自报的 db1 类型字。
    ///
    /// 只看池里已经开着的库，**不问 resolver**——这是「已经读过的元素属于哪类库」的
    /// 回答（e3d-model 靠它把一次生成读到的元素分成设计侧与目录侧），不是开库的入口。
    /// 没注册、描述符的类型字解不出 db1 名，都回 `None`。
    pub fn db_type(&self, dbno: u32) -> Option<String> {
        let slot = self.dbs.read().ok()?.get(&dbno)?.clone();
        let db = slot.db.lock().ok()?;
        db.engine.descriptor().db_type_name()
    }

    /// 造一个惰性句柄。不做 I/O；库是否注册、元素是否存在，都等第一次读时再说。
    pub fn element(self: &Arc<Self>, refno: RefNo) -> DbElement {
        DbElement {
            set: self.clone(),
            refno,
            parsed: OnceLock::new(),
            extraction: OnceLock::new(),
        }
    }

    /// 这个 refno 在它所属库的选定会话里有没有被索引。
    ///
    /// 这就是单时点能回答的全部「存在性」：dabacon 没有墓碑位，「被删过」是
    /// 两个时点的键集差（矩阵 G 组），不是一个元素身上的标志。
    pub fn element_exists(&self, refno: RefNo) -> Result<bool, DbElementError> {
        let dbno = refno.dbno();
        self.with_db(dbno, |db| {
            db.engine
                .search_index(refno)
                .map(|found| found.is_some())
                .map_err(|source| DbElementError::Io { dbno, source })
        })
    }

    /// 按存储的 NAME 精确匹配走 `NAME` B+树索引找元素，至多返回一个。
    pub fn find_by_name(&self, dbno: u32, name: &str) -> Result<Option<RefNo>, DbElementError> {
        self.with_db(dbno, |db| {
            db.engine
                .find_by_name(name)
                .map_err(|source| DbElementError::Io { dbno, source })
        })
    }

    /// 按存储的 NAME 精确匹配找元素，重名不折叠，原序返回。
    ///
    /// **一次 Named 档全树扫**——原生语义就没有 name 索引（见模块头）。
    /// 匹配的是文件里存的原文（含 `/` 前缀就得带 `/` 来查）；
    /// 归一化是消费方约定，不在格式库里私设。
    pub fn find_named(&self, dbno: u32, name: &str) -> Result<Vec<RefNo>, DbElementError> {
        self.with_db(dbno, |db| {
            let io = |source| DbElementError::Io { dbno, source };
            let mut out = Vec::new();
            for item in db.engine.scan_elements(ScanTier::Named).map_err(io)? {
                let element = item.map_err(io)?;
                if element.name.as_deref() == Some(name) {
                    out.push(element.refno);
                }
            }
            Ok(out)
        })
    }

    fn db_slot(&self, dbno: u32) -> Result<Arc<DbSlot>, DbElementError> {
        if let Some(hit) = self
            .dbs
            .read()
            .map_err(|_| DbElementError::Poisoned)?
            .get(&dbno)
        {
            return Ok(hit.clone());
        }
        let opening = self
            .opening
            .lock()
            .map_err(|_| DbElementError::Poisoned)?
            .entry(dbno)
            .or_default()
            .clone();
        let _flight = opening.lock().map_err(|_| DbElementError::Poisoned)?;
        if let Some(hit) = self
            .dbs
            .read()
            .map_err(|_| DbElementError::Poisoned)?
            .get(&dbno)
        {
            return Ok(hit.clone());
        }
        let pin = self
            .resolver
            .as_ref()
            .and_then(|resolver| resolver.resolve(dbno))
            .ok_or(DbElementError::DbNotRegistered { dbno })?;
        // Only this dbnum's first-open lock spans I/O. Unrelated dbnums open
        // independently; concurrent callers of this dbnum reuse the result.
        let opened = OpenDb::open(&pin)?;
        if opened.dbno != dbno {
            return Err(DbElementError::DbNumberMismatch {
                file: pin.file,
                expected: dbno,
                actual: opened.dbno,
            });
        }
        let fresh = Arc::new(DbSlot::new(opened));
        let mut map = self.dbs.write().map_err(|_| DbElementError::Poisoned)?;
        Ok(map.entry(dbno).or_insert(fresh).clone())
    }

    fn with_db<R>(
        &self,
        dbno: u32,
        run: impl FnOnce(&mut OpenDb) -> Result<R, DbElementError>,
    ) -> Result<R, DbElementError> {
        let slot = self.db_slot(dbno)?;
        let mut db = slot.db.lock().map_err(|_| DbElementError::Poisoned)?;
        run(&mut db)
    }
}

/// 一个元素的惰性只读句柄：`(refno, Arc<DbSet>)`，记录与描述符抽取各缓存一次。
///
/// 句柄创建零成本；第一次身份/导航问询读一次记录，第一次属性问询多一次
/// 描述符抽取。缓存挂在句柄上是**下限承诺**：格式库不替消费方决定内存形状。
///
/// 池级那一层是可选的（[`DbSet::with_element_cache`]，默认关）。2026-09-04 之前
/// 这里写的是「池级无界缓存是消费方的取舍，格式库不做」——实测推翻了「消费方能自己
/// 补上」这个前提：跨句柄的重复发生在 `owner()` / `get_element()` 内部，消费方拿不到
/// 那个位置。于是改成「默认关、要就开」，开关的证据与代价记在那个函数上。
pub struct DbElement {
    set: Arc<DbSet>,
    refno: RefNo,
    parsed: OnceLock<Arc<ParsedElement>>,
    extraction: OnceLock<Arc<ElementExtraction>>,
}

impl std::fmt::Debug for DbElement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DbElement")
            .field("refno", &self.refno)
            .field("loaded", &self.parsed.get().is_some())
            .finish()
    }
}

/// 名字表里找一条属性，顺带把这一次记进 [`crate::read_stats`]。
///
/// 查表本身在 [`ElementExtraction::find_attribute`]；这里只是两处调用点共用的
/// 计数入口——`extraction()` 之后的这半程曾经和记录解析一样贵，得留着量。
fn find_attribute<'a>(
    extraction: &'a ElementExtraction,
    name: &str,
) -> Option<&'a crate::record::descriptor::ExtractedAttribute> {
    crate::read_stats::note_attr_lookup();
    extraction.find_attribute(name)
}

impl Clone for DbElement {
    fn clone(&self) -> Self {
        let fresh = Self {
            set: self.set.clone(),
            refno: self.refno,
            parsed: OnceLock::new(),
            extraction: OnceLock::new(),
        };
        if let Some(hit) = self.parsed.get() {
            let _ = fresh.parsed.set(hit.clone());
        }
        if let Some(hit) = self.extraction.get() {
            let _ = fresh.extraction.set(hit.clone());
        }
        fresh
    }
}

impl DbElement {
    // ---- A. 身份 ------------------------------------------------------

    /// 这枚句柄所属的池：跨库解引用与按需开库都从它走。
    pub fn db_set(&self) -> &Arc<DbSet> {
        &self.set
    }

    pub fn refno(&self) -> RefNo {
        self.refno
    }

    /// 库号，从 refno 自身的位布局解出（core.dll `sub_5AEB6B0`），不查表。
    pub fn db_no(&self) -> u32 {
        self.refno.dbno()
    }

    /// ref 本身是不是一个合法引用（`dbreflib/NULREF` 语义）。
    /// 不做 I/O；「合法但不存在」由 [`Self::exists`] 回答。
    pub fn is_null(&self) -> bool {
        !self.refno.is_valid()
    }

    /// 选定会话的索引里有没有它。见 [`DbSet::element_exists`] 的删除语义说明。
    pub fn exists(&self) -> Result<bool, DbElementError> {
        if self.is_null() {
            return Ok(false);
        }
        self.set.element_exists(self.refno)
    }

    /// 元素类型名（noun 反哈希）；反不出名字给十六进制，不编一个。
    pub fn element_type(&self) -> Result<String, DbElementError> {
        let noun_hash = self.noun_hash()?;
        Ok(noun_name(noun_hash))
    }

    pub fn noun_hash(&self) -> Result<u32, DbElementError> {
        Ok(self.parsed()?.noun_hash)
    }

    /// 文件里存的 NAME 原文；多数元素没存，位置显示名是渲染不是存储事实。
    pub fn stored_name(&self) -> Result<Option<String>, DbElementError> {
        let parsed = self.parsed()?;
        Ok(element_name::stored_name(&parsed))
    }

    /// E3D 给这个元素显示的名字，短 / 全两种形态一起给（[`crate::element_name`]）。
    ///
    /// 存了 NAME 就是它；没存就按位置拼：`short` 是模型树一行里的 `SITE 2`、`BEND 3`，
    /// `full` 是 `FLNM` 整条 `BEND 3 of BRANCH /C-IY-1R330-B`（WORLD 不进名字）。
    /// 无名时要读属主链、并沿属主成员表数一次同名词序号——整批兄弟要名字用
    /// [`Self::member_names`]，那两样东西整批是共用的。
    pub fn display_name(&self) -> Result<ElementName, DbElementError> {
        element_name::element_name(self)
    }

    /// 全部成员连同各自的显示名，文件原序（成员语义同 [`Self::members`]）。
    ///
    /// 列模型树的一层就调这条：每个成员一次记录读（列树本来要读它的 noun 与 NAME），
    /// 属主那条尾巴只算一次，同名词序号一趟数完；全员有名字时连属主链都不读。
    pub fn member_names(&self) -> Result<Vec<(DbElement, ElementName)>, DbElementError> {
        element_name::member_names(self)
    }

    /// 自己是不是 `ancestor` 的后代：owner 链上溯逐级比对。
    ///
    /// 跨库 owner（实测语料 6 库 588k 元素为零例，但那是语料不是格式保证）
    /// 会走池子照常跳；目标库没注册就报错，不静默当「不是后代」。
    pub fn is_descendant_of(&self, ancestor: &DbElement) -> Result<bool, DbElementError> {
        let mut visited: Vec<RefNo> = vec![self.refno];
        let mut cursor = self.owner()?;
        while let Some(element) = cursor {
            if element.refno == ancestor.refno {
                return Ok(true);
            }
            if visited.contains(&element.refno) {
                return Err(DbElementError::OwnerCycle {
                    start: self.refno,
                    at: element.refno,
                });
            }
            visited.push(element.refno);
            cursor = element.owner()?;
        }
        Ok(false)
    }

    // ---- B. 导航（NXTITM 游标语义，成员原序） --------------------------

    /// owner 句柄；记录头 owner 读作非法 ref（WORLD 的 owner 是 0）时给 `None`。
    pub fn owner(&self) -> Result<Option<DbElement>, DbElementError> {
        let owner = self.parsed()?.owner;
        if !owner.is_valid() {
            return Ok(None);
        }
        Ok(Some(self.set.element(owner)))
    }

    /// 成员游标：文件原序，不排序不去重（G3），一次一个（`build/NXTITM` 的姿势）。
    pub fn members(&self) -> Result<MemberCursor, DbElementError> {
        Ok(MemberCursor {
            set: self.set.clone(),
            parsed: self.parsed()?,
            next: 0,
        })
    }

    /// 成员 refno 原序裸表——对拍比序列就比它，别经过句柄再拆回去。
    pub fn member_refnos(&self) -> Result<Vec<RefNo>, DbElementError> {
        Ok(self.parsed()?.members.clone())
    }

    pub fn member_count(&self) -> Result<usize, DbElementError> {
        Ok(self.parsed()?.members.len())
    }

    /// 第 `index` 个成员，**从 1 起数**（PDMS 惯例）。0 或越界给 `None`。
    pub fn member(&self, index: usize) -> Result<Option<DbElement>, DbElementError> {
        if index == 0 {
            return Ok(None);
        }
        let parsed = self.parsed()?;
        Ok(parsed
            .members
            .get(index - 1)
            .map(|refno| self.set.element(*refno)))
    }

    pub fn first_member(&self) -> Result<Option<DbElement>, DbElementError> {
        let parsed = self.parsed()?;
        Ok(parsed.members.first().map(|refno| self.set.element(*refno)))
    }

    pub fn last_member(&self) -> Result<Option<DbElement>, DbElementError> {
        let parsed = self.parsed()?;
        Ok(parsed.members.last().map(|refno| self.set.element(*refno)))
    }

    /// 同 owner 成员表里排我后面的那个（`Next()`）。我不在 owner 的成员表里
    /// 是数据不一致，报错不猜。
    pub fn next(&self) -> Result<Option<DbElement>, DbElementError> {
        self.sibling(1)
    }

    /// 同 owner 成员表里排我前面的那个（`Previous()`）。
    pub fn previous(&self) -> Result<Option<DbElement>, DbElementError> {
        self.sibling(-1)
    }

    fn sibling(&self, step: isize) -> Result<Option<DbElement>, DbElementError> {
        let Some(owner) = self.owner()? else {
            return Ok(None);
        };
        let siblings = owner.parsed()?;
        let Some(position) = siblings
            .members
            .iter()
            .position(|refno| *refno == self.refno)
        else {
            return Err(DbElementError::NotFound {
                refno: self.refno,
                dbno: owner.db_no(),
                sesno: self.set.pinned_sesno(owner.db_no()).unwrap_or_default(),
            });
        };
        let target = position as isize + step;
        if target < 0 {
            return Ok(None);
        }
        Ok(siblings
            .members
            .get(target as usize)
            .map(|refno| self.set.element(*refno)))
    }

    /// 成员里 noun 等于 `noun` 的那些（`Members(type)`），原序。
    /// noun 名按 PDMS 惯例大写（`db1_hash` 对大小写敏感）。
    pub fn members_of_type(&self, noun: &str) -> Result<Vec<DbElement>, DbElementError> {
        let wanted = e3d_attlib::db1_hash(noun);
        let mut out = Vec::new();
        for member in self.members()? {
            if member.noun_hash()? == wanted {
                out.push(member);
            }
        }
        Ok(out)
    }

    // ---- C. typed getter（按文件自报形状投影） --------------------------

    /// 模板声明的全部属性名，描述符序。
    pub fn attribute_names(&self) -> Result<Vec<String>, DbElementError> {
        Ok(self
            .extraction()?
            .attributes
            .iter()
            .map(|attribute| attribute.name.clone())
            .collect())
    }

    /// 这个 noun 的模板认不认识该属性（`IsAttributeValid` 的键集判定）。
    pub fn has_attribute(&self, name: &str) -> Result<bool, DbElementError> {
        Ok(self.extraction()?.find_attribute(name).is_some())
    }

    /// 一个属性的文件自报值。
    ///
    /// `Ok(None)` = 属性在模板里但**逻辑 unset**（E3D 的 unset 与 0/空串/Nulref
    /// 都不是一回事）或本记录没解出值；属性根本不在模板里 = `Err(UnknownAttribute)`
    /// ——.NET 面对无效属性名就是抛异常，静默 `None` 会把拼错的名字养成静默失效。
    pub fn attribute(&self, name: &str) -> Result<Option<DescriptorValue>, DbElementError> {
        let extraction = self.extraction()?;
        let Some(attribute) = find_attribute(&extraction, name) else {
            return Err(DbElementError::UnknownAttribute {
                refno: self.refno,
                noun: noun_name(extraction.noun_hash),
                name: name.to_string(),
            });
        };
        Ok(match &attribute.value {
            None | Some(DescriptorValue::Unset) => None,
            Some(value) => Some(value.clone()),
        })
    }

    /// 本元素所在池挂着的 UDA 字典。没挂是 `None`。
    pub fn uda_catalog(&self) -> Option<&UdaCatalog> {
        self.set.uda.as_deref()
    }

    /// 一个 UDA 的文件自报值，**按键**读——目录表达式 `( :HXYsize[2] )` 存的不是名字，
    /// 是目录写下时 `HXYsize` 的 `UKEY`（[`crate::record::catalogue_pml`] 模块头）。
    ///
    /// 键先经本池的字典（[`DbSet::with_uda_catalog`]）认成一条定义（`UKEY` 或
    /// `OLDKEY` 都算），值再按那条定义从本元素的显式流取（当前键、旧键都翻），
    /// 没存值就是字典默认值——与 [`DbElement::attribute`] 走 `:名` 读到的同一个值。
    ///
    /// `Ok(None)` = 字典认这个键、对本 noun 有效、元素上就是 unset。答不上的三种情形
    /// 都是 `Err(`[`DbElementError::Uda`]`)`：没挂字典、字典里没有这个键、定义对本 noun
    /// 无效（E3D 对 TAPE 问 `:HXYsize` 报 `not valid for element`）。不猜：一个别的库
    /// 恰好同名的定义、或者拿键去猜名字，都不是这个键的值。
    pub fn uda_by_key(&self, key: u32) -> Result<Option<DescriptorValue>, DbElementError> {
        let parsed = if self.set.uda.is_some() {
            Some(self.parsed()?)
        } else {
            None
        };
        let noun_hash = parsed.as_ref().map(|p| p.noun_hash);
        attr_formula::resolve_uda_value(
            self.set.uda.as_deref(),
            noun_hash,
            key,
            "DbSet 没挂 UDA 字典（MDB 的 DICT 库要先经 with_uda_catalog 接进来）",
            || self.element_type().unwrap_or_else(|_| "?".to_string()),
            |attr_key| {
                parsed.as_ref().and_then(|p| {
                    p.explicit_attributes
                        .iter()
                        .find(|a| a.hash == attr_key)
                        .map(|a| uda_catalog::explicit_value(&a.value))
                })
            },
        )
        .map_err(|(noun, detail)| DbElementError::Uda {
            refno: self.refno,
            noun,
            key,
            detail,
        })
    }

    /// 文本值：`Text` 原文，或字值（`Word`）的反哈希文本。
    pub fn get_string(&self, name: &str) -> Result<Option<String>, DbElementError> {
        self.borrow_attribute(name, |value| match value {
            None => Ok(None),
            Some(value) => match string_projection(value) {
                Some(projected) => Ok(projected),
                None => Err(DbElementError::TypeMismatch {
                    refno: self.refno,
                    name: name.to_ascii_uppercase(),
                    found: shape_of(value),
                    wanted: "Text/Word",
                }),
            },
        })
    }

    pub fn get_integer(&self, name: &str) -> Result<Option<i32>, DbElementError> {
        self.project(name, "Int", |value| match value {
            DescriptorValue::Int(int) => Some(*int),
            _ => None,
        })
    }

    /// `Real` 直取；`Int` 无损加宽成 `f64`（`GATRE` 读整型槽也是给实数）。
    pub fn get_double(&self, name: &str) -> Result<Option<f64>, DbElementError> {
        self.project(name, "Real/Int", |value| match value {
            DescriptorValue::Real(real) => Some(*real),
            DescriptorValue::Int(int) => Some(f64::from(*int)),
            _ => None,
        })
    }

    /// 把一个属性读成数，两种目录表达式当场求值。
    ///
    /// 目录几何存的常常不是数而是公式。实测 ams8000 路由构件走到的 118 个 P 点，
    /// `PDIS` 里 33 个是显式流里的 PML 正文、25 个是五词元组，只有 0 个是直存的数。
    /// [`DbElement::get_double`] 碰上这些会报 `TypeMismatch`——但那不是类型错，
    /// 是还没求值。
    ///
    /// 求值顺序与 [`crate::record::descriptor::extract_attribute`] 一致：
    /// **显式流里的正文压过槽位**。`BLTP.Bthkness` 这种根本没有隐式槽位的属性
    /// 照样带公式，先看槽位就会漏掉它。
    ///
    /// 属性不在模板里仍然是 `Err`（与 [`DbElement::attribute`] 同口径）；
    /// 求不出来是 [`AttributeNumber`] 的一个分支，带着原因，不是错误。
    ///
    /// PML 正文走 [`catalogue_pml::evaluate_words`]——`pplib/YPARUN` 的读法，形状够简单的
    /// 程序先过 `EXFAST` 快路，实例没有的参数在那里读成 0。直接调全量求值器的读者用
    /// [`DbElement::get_number_full`]。
    pub fn get_number(
        &self,
        name: &str,
        env: &dyn ParamEnv,
    ) -> Result<AttributeNumber, DbElementError> {
        self.number_by(name, env, catalogue_pml::evaluate_words)
    }

    /// [`DbElement::get_number`]，但 PML 正文直接交全量求值器
    /// （[`catalogue_pml::evaluate_words_full`]）：实例没有的参数是错，不是 0。
    ///
    /// 给那些不经 `pplib/YPARUN`、自己调 `exprlib/EXEVRD` 的读者用——设计表 `DATA` 行的
    /// `PPRO` / `DPRO` 就是（Core3D `desgetattlib/GATCPR`，`0x1001A448`）。元组形没有
    /// 快路 / 全量之分，两个入口读法相同。
    pub fn get_number_full(
        &self,
        name: &str,
        env: &dyn ParamEnv,
    ) -> Result<AttributeNumber, DbElementError> {
        self.number_by(name, env, catalogue_pml::evaluate_words_full)
    }

    fn number_by(
        &self,
        name: &str,
        env: &dyn ParamEnv,
        evaluate_program: fn(&[i32], &dyn ParamEnv) -> Option<f64>,
    ) -> Result<AttributeNumber, DbElementError> {
        let extraction = self.extraction()?;
        let Some(attribute) = find_attribute(&extraction, name) else {
            return Err(DbElementError::UnknownAttribute {
                refno: self.refno,
                noun: noun_name(extraction.noun_hash),
                name: name.to_string(),
            });
        };

        let parsed_guard;
        let explicit_words = match &attribute.value {
            Some(DescriptorValue::Text(_)) | None => {
                parsed_guard = self.parsed()?;
                stored_expression_words(&parsed_guard, attribute.hash)
            }
            _ => None,
        };
        Ok(attr_formula::evaluate_numeric_attribute(
            explicit_words,
            attribute.value.as_ref(),
            env,
            self.set.uda.as_deref(),
            evaluate_program,
        ))
    }

    #[inline]
    fn borrow_attribute<R>(
        &self,
        name: &str,
        f: impl FnOnce(Option<&DescriptorValue>) -> Result<R, DbElementError>,
    ) -> Result<R, DbElementError> {
        let extraction = self.extraction()?;
        let Some(attribute) = find_attribute(&extraction, name) else {
            return Err(DbElementError::UnknownAttribute {
                refno: self.refno,
                noun: noun_name(extraction.noun_hash),
                name: name.to_string(),
            });
        };
        match &attribute.value {
            None | Some(DescriptorValue::Unset) => f(None),
            Some(value) => f(Some(value)),
        }
    }

    #[inline]
    fn try_borrow_attribute<R>(
        &self,
        name: &str,
        f: impl FnOnce(&DescriptorValue) -> Result<Option<R>, DbElementError>,
    ) -> Result<Option<R>, DbElementError> {
        let extraction = self.extraction()?;
        let Some(attribute) = find_attribute(&extraction, name) else {
            return Ok(None);
        };
        match &attribute.value {
            None | Some(DescriptorValue::Unset) => Ok(None),
            Some(value) => f(value),
        }
    }

    /// 可选位置读取：属性不在模板里直接返回 `Ok(None)`，避免构造 `UnknownAttribute` 字符串错误。
    pub fn try_get_position(&self, name: &str) -> Result<Option<[f64; 3]>, DbElementError> {
        self.try_borrow_attribute(name, |value| match value {
            DescriptorValue::RealArray(items) if items.len() == 3 => {
                Ok(Some([items[0], items[1], items[2]]))
            }
            other => Err(DbElementError::TypeMismatch {
                refno: self.refno,
                name: name.to_ascii_uppercase(),
                found: shape_of(other),
                wanted: "RealArray[3]",
            }),
        })
    }

    /// 可选整型读取：属性不在模板里返回 `Ok(None)`。
    pub fn try_get_integer(&self, name: &str) -> Result<Option<i32>, DbElementError> {
        self.try_borrow_attribute(name, |value| match value {
            DescriptorValue::Int(int) => Ok(Some(*int)),
            other => Err(DbElementError::TypeMismatch {
                refno: self.refno,
                name: name.to_ascii_uppercase(),
                found: shape_of(other),
                wanted: "Int",
            }),
        })
    }

    /// 可选 `Word` 原始码字读取：属性不在模板里返回 `Ok(None)`。
    pub fn try_get_word_raw(&self, name: &str) -> Result<Option<u32>, DbElementError> {
        self.try_borrow_attribute(name, |value| match value {
            DescriptorValue::Word { raw, .. } => Ok(Some(*raw)),
            other => Err(DbElementError::TypeMismatch {
                refno: self.refno,
                name: name.to_ascii_uppercase(),
                found: shape_of(other),
                wanted: "Word",
            }),
        })
    }

    /// 可选引用读取：属性不在模板里或 Nulref 均返回 `Ok(None)`。
    pub fn try_get_ref(&self, name: &str) -> Result<Option<RefNo>, DbElementError> {
        self.try_borrow_attribute(name, |value| match value {
            DescriptorValue::RefNo(refno) => Ok(Some(*refno).filter(RefNo::is_valid)),
            other => Err(DbElementError::TypeMismatch {
                refno: self.refno,
                name: name.to_ascii_uppercase(),
                found: shape_of(other),
                wanted: "RefNo",
            }),
        })
    }

    /// 可选引用跳转：属性不在模板里或 Nulref 均返回 `Ok(None)`。
    pub fn try_get_element(&self, name: &str) -> Result<Option<DbElement>, DbElementError> {
        Ok(self.try_get_ref(name)?.map(|refno| self.set.element(refno)))
    }

    /// 零克隆读取 `RealArray` / `IntArray` 指定槽位的数值。
    ///
    /// 属性不存在时返回 `Err(UnknownAttribute)`；未设值时返回 `Ok(None)`；
    /// 有效数组越界时按 E3D 习惯回落 `Ok(Some(0.0))`。
    pub fn try_get_param_array_at(
        &self,
        name: &str,
        slot: usize,
        allow_int_array: bool,
    ) -> Result<Option<f64>, DbElementError> {
        let extraction = self.extraction()?;
        let Some(attribute) = find_attribute(&extraction, name) else {
            return Err(DbElementError::UnknownAttribute {
                refno: self.refno,
                noun: noun_name(extraction.noun_hash),
                name: name.to_string(),
            });
        };
        match &attribute.value {
            None | Some(DescriptorValue::Unset) => Ok(None),
            Some(DescriptorValue::RealArray(items)) => {
                Ok(Some(items.get(slot).copied().unwrap_or(0.0)))
            }
            Some(DescriptorValue::IntArray(items)) if allow_int_array => {
                Ok(Some(items.get(slot).map_or(0.0, |v| f64::from(*v))))
            }
            Some(other) => Err(DbElementError::TypeMismatch {
                refno: self.refno,
                name: name.to_ascii_uppercase(),
                found: shape_of(other),
                wanted: if allow_int_array {
                    "RealArray/IntArray"
                } else {
                    "RealArray"
                },
            }),
        }
    }

    /// 零克隆读取 `RealArray` / `IntArray` 指定槽位的数值。
    pub fn try_get_indexed_number(&self, name: &str, slot: usize) -> Option<f64> {
        let extraction = self.extraction().ok()?;
        let attribute = find_attribute(&extraction, name)?;
        match attribute.value.as_ref()? {
            DescriptorValue::RealArray(items) => items.get(slot).copied(),
            DescriptorValue::IntArray(items) => items.get(slot).map(|v| f64::from(*v)),
            _ => None,
        }
    }

    /// 零克隆读取单位数组指定槽位的原始 `u32` 码字。
    pub fn try_get_indexed_u32(&self, name: &str, slot: usize) -> Option<u32> {
        let extraction = self.extraction().ok()?;
        let attribute = find_attribute(&extraction, name)?;
        match attribute.value.as_ref()? {
            DescriptorValue::RawWords(words) | DescriptorValue::WordArray(words) => {
                words.get(slot).copied()
            }
            DescriptorValue::IntArray(words) => words.get(slot).map(|w| *w as u32),
            DescriptorValue::Word { raw, .. } if slot == 0 => Some(*raw),
            _ => None,
        }
    }

    /// 零克隆读取实数或整型标量（保留 `UnknownAttribute` 返回 `Ok(None)` 语义的快路）。
    pub fn try_get_stored_real(&self, name: &str) -> Result<Option<f64>, DbElementError> {
        self.try_borrow_attribute(name, |value| match value {
            DescriptorValue::Real(v) => Ok(Some(*v)),
            DescriptorValue::Int(v) => Ok(Some(f64::from(*v))),
            _ => Ok(None),
        })
    }

    /// 零克隆读取整数 / Word 码字。
    pub fn try_get_whole_number(&self, name: &str) -> Option<i32> {
        let extraction = self.extraction().ok()?;
        let attribute = find_attribute(&extraction, name)?;
        match attribute.value.as_ref()? {
            DescriptorValue::Int(v) => Some(*v),
            DescriptorValue::Word { raw, .. } => i32::try_from(*raw).ok(),
            _ => None,
        }
    }

    /// 零克隆读取文本或词反哈希文本。
    pub fn try_get_word_or_text(&self, name: &str) -> Option<String> {
        let extraction = self.extraction().ok()?;
        let attribute = find_attribute(&extraction, name)?;
        match attribute.value.as_ref()? {
            DescriptorValue::Word {
                text: Some(value), ..
            } => Some(value.clone()),
            DescriptorValue::Text(value) => Some(value.clone()),
            _ => None,
        }
    }

    /// 零克隆检查属性是否为 `Word`/`Int` 编号（用于热路径避免 `attribute()` 克隆）。
    pub fn try_get_point_number(&self, name: &str) -> Result<Option<u32>, DbElementError> {
        self.try_borrow_attribute(name, |value| match value {
            DescriptorValue::Word { raw, .. } => Ok(Some(*raw)),
            DescriptorValue::Int(v) => Ok(u32::try_from(*v).ok()),
            _ => Ok(None),
        })
    }

    pub fn get_bool(&self, name: &str) -> Result<Option<bool>, DbElementError> {
        self.project(name, "Bool", |value| match value {
            DescriptorValue::Bool(flag) => Some(*flag),
            _ => None,
        })
    }

    /// 引用值。文件里存的 Nulref（非法 ref）归一成 `None`——`NULREF` 判空语义。
    pub fn get_ref(&self, name: &str) -> Result<Option<RefNo>, DbElementError> {
        let raw = self.project(name, "RefNo", |value| match value {
            DescriptorValue::RefNo(refno) => Some(*refno),
            _ => None,
        })?;
        Ok(raw.filter(RefNo::is_valid))
    }

    pub fn get_integer_array(&self, name: &str) -> Result<Option<Vec<i32>>, DbElementError> {
        self.project(name, "IntArray", |value| match value {
            DescriptorValue::IntArray(items) => Some(items.clone()),
            _ => None,
        })
    }

    pub fn get_double_array(&self, name: &str) -> Result<Option<Vec<f64>>, DbElementError> {
        self.project(name, "RealArray", |value| match value {
            DescriptorValue::RealArray(items) => Some(items.clone()),
            _ => None,
        })
    }

    pub fn get_ref_array(&self, name: &str) -> Result<Option<Vec<RefNo>>, DbElementError> {
        self.project(name, "RefNoArray", |value| match value {
            DescriptorValue::RefNoArray(items) => Some(items.clone()),
            _ => None,
        })
    }

    /// 位置：三个双精度，文件存的单位（mm），不做单位换算。
    pub fn get_position(&self, name: &str) -> Result<Option<[f64; 3]>, DbElementError> {
        self.triple(name)
    }

    /// 方向：与位置同形。方向规格串（`axis_spec`）是另一种存储，不在这条上。
    pub fn get_direction(&self, name: &str) -> Result<Option<[f64; 3]>, DbElementError> {
        self.triple(name)
    }

    /// 姿态角三元组（文件存的度）。要 Y/Z 轴向量拿它去喂
    /// [`crate::record::orientation::axes`]，这里不替调用方选表示。
    pub fn get_orientation(&self, name: &str) -> Result<Option<[f64; 3]>, DbElementError> {
        self.triple(name)
    }

    fn triple(&self, name: &str) -> Result<Option<[f64; 3]>, DbElementError> {
        self.borrow_attribute(name, |value| match value {
            None => Ok(None),
            Some(DescriptorValue::RealArray(items)) if items.len() == 3 => {
                Ok(Some([items[0], items[1], items[2]]))
            }
            Some(other) => Err(DbElementError::TypeMismatch {
                refno: self.refno,
                name: name.to_ascii_uppercase(),
                found: shape_of(other),
                wanted: "RealArray[3]",
            }),
        })
    }

    fn project<T>(
        &self,
        name: &str,
        wanted: &'static str,
        take: impl Fn(&DescriptorValue) -> Option<T>,
    ) -> Result<Option<T>, DbElementError> {
        self.borrow_attribute(name, |value| match value {
            None => Ok(None),
            Some(value) => match take(value) {
                Some(projected) => Ok(Some(projected)),
                None => Err(DbElementError::TypeMismatch {
                    refno: self.refno,
                    name: name.to_ascii_uppercase(),
                    found: shape_of(value),
                    wanted,
                }),
            },
        })
    }

    // ---- D. 引用跳转（跨库走池） ---------------------------------------

    /// 引用属性 → 目标元素句柄。目标在别的库照常给句柄，第一次读它时
    /// 才要求那个库已注册（或 resolver 供得出）。Nulref 给 `None`。
    pub fn get_element(&self, name: &str) -> Result<Option<DbElement>, DbElementError> {
        Ok(self.get_ref(name)?.map(|refno| self.set.element(refno)))
    }

    /// 引用数组 → 句柄数组，原序；数组里的 Nulref 占位原样跳过。
    pub fn get_element_array(&self, name: &str) -> Result<Vec<DbElement>, DbElementError> {
        Ok(self
            .get_ref_array(name)?
            .unwrap_or_default()
            .into_iter()
            .filter(RefNo::is_valid)
            .map(|refno| self.set.element(refno))
            .collect())
    }

    // ---- 底层出口：整条记录 / 整张抽取，给要全量的消费方 ----------------

    pub fn parsed(&self) -> Result<Arc<ParsedElement>, DbElementError> {
        // 「读了哪些元素」的记录点：只记**读成功**的——命中缓存也是一次读（记录器要的是读过的
        // 集合，不是花过 I/O 的集合），但索引里没有的 refno（悬空引用）不是一个元素。
        let parsed = self.parsed_uncounted();
        if parsed.is_ok() {
            crate::read_stats::note_element_read(self.refno);
        }
        parsed
    }

    fn parsed_uncounted(&self) -> Result<Arc<ParsedElement>, DbElementError> {
        if let Some(hit) = self.parsed.get() {
            crate::read_stats::note_parse_hit();
            return Ok(hit.clone());
        }
        if let Some(shared) = self.set.cached_parsed(self.refno) {
            crate::read_stats::note_parse_shared_hit();
            return Ok(self.parsed.get_or_init(|| shared).clone());
        }
        let refno = self.refno;
        let dbno = self.db_no();
        let started = std::time::Instant::now();
        enum RawOrCached {
            Cached(Arc<ParsedElement>),
            Raw(Vec<u8>, crate::record::text::TextFormat),
        }
        let fetched = self.set.with_db(dbno, |db| {
            // Double-check：等锁期间若其他线程刚缓存好，直接复用避免重复寻址与读页。
            if let Some(shared) = self.set.cached_parsed(refno) {
                return Ok(RawOrCached::Cached(shared));
            }
            let sesno = db.pinned_sesno;
            let view = db
                .engine
                .find_element(refno)
                .map_err(|source| DbElementError::Io { dbno, source })?
                .ok_or(DbElementError::NotFound { refno, dbno, sesno })?;
            let text_format = db.engine.text_format();
            Ok(RawOrCached::Raw(view.raw_bytes, text_format))
        })?;
        let mut parsed = match fetched {
            RawOrCached::Cached(shared) => {
                crate::read_stats::note_parse_shared_hit();
                return Ok(self.parsed.get_or_init(|| shared).clone());
            }
            RawOrCached::Raw(raw_bytes, text_format) => {
                ParsedElement::parse_as(&raw_bytes, text_format)
                    .map_err(|detail| DbElementError::Parse { refno, detail })?
            }
        };
        // 仅当记录显式流实际携带外部 hunk（类型 20–23）时才短暂重入库锁读取外置页。
        if crate::record::hunk::has_hunks(&parsed) {
            self.set.with_db(dbno, |db| {
                db.engine
                    .resolve_hunks(&mut parsed)
                    .map_err(|source| DbElementError::Extract {
                        refno,
                        source: ResolveError::Hunk(source),
                    })
            })?;
        }
        crate::read_stats::note_parse_miss(started.elapsed());
        let parsed = self.parsed.get_or_init(|| Arc::new(parsed)).clone();
        self.set.store_parsed(self.refno, parsed.clone());
        Ok(parsed)
    }

    pub fn extraction(&self) -> Result<Arc<ElementExtraction>, DbElementError> {
        // 池级抽取缓存命中时不再经过 `parsed()`，所以这里也要记一次（同一 refno 记两次无害，
        // 记录器按集合去重）；同样只记读成功的。
        let extraction = self.extraction_uncounted();
        if extraction.is_ok() {
            crate::read_stats::note_element_read(self.refno);
        }
        extraction
    }

    fn extraction_uncounted(&self) -> Result<Arc<ElementExtraction>, DbElementError> {
        if let Some(hit) = self.extraction.get() {
            crate::read_stats::note_extract_hit();
            return Ok(hit.clone());
        }
        if let Some(shared) = self.set.cached_extraction(self.refno) {
            crate::read_stats::note_extract_shared_hit();
            return Ok(self.extraction.get_or_init(|| shared).clone());
        }
        let parsed = self.parsed()?;
        let refno = self.refno;
        let dbno = self.db_no();
        let attlib = self.set.attlib.clone();
        let slot = self.set.db_slot(dbno)?;
        let started = std::time::Instant::now();
        let extraction = (|| -> Result<ElementExtraction, DbElementError> {
            let template = slot.template_for(refno, parsed.noun_hash)?;
            crate::engine::extract_parsed_element_with_descriptors(
                refno,
                &parsed,
                &attlib,
                &template,
            )
            .map_err(|source| DbElementError::Extract { refno, source })
        })();
        crate::read_stats::note_extract_miss(started.elapsed());
        let mut extraction = extraction?;
        if let Some(catalog) = self.set.uda.as_ref() {
            catalog.materialize_for_element(&mut extraction, &parsed.explicit_attributes);
        }
        let extraction = self.extraction.get_or_init(|| Arc::new(extraction)).clone();
        self.set.store_extraction(self.refno, extraction.clone());
        Ok(extraction)
    }
}

/// 成员游标：持有已解析的成员表（文件原序），一次交出一个句柄。
///
/// `build/NXTITM`（0x102547f5）的语义投影：`*a2==0` 取首、走到头给 `-1`——
/// 这里是 `Iterator`，走到头给 `None`。
pub struct MemberCursor {
    set: Arc<DbSet>,
    parsed: Arc<ParsedElement>,
    next: usize,
}

impl MemberCursor {
    /// 还剩几个，含即将交出的那个。
    pub fn remaining(&self) -> usize {
        self.parsed.members.len().saturating_sub(self.next)
    }
}

impl Iterator for MemberCursor {
    type Item = DbElement;

    fn next(&mut self) -> Option<Self::Item> {
        let refno = *self.parsed.members.get(self.next)?;
        self.next += 1;
        Some(DbElement {
            set: self.set.clone(),
            refno,
            parsed: OnceLock::new(),
            extraction: OnceLock::new(),
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.remaining();
        (remaining, Some(remaining))
    }
}

/// 短名词（`BRAN`）；反哈希不出（UDET 等）给十六进制，不编一个。
pub(crate) fn noun_name(noun_hash: u32) -> String {
    e3d_attlib::db1_dehash(noun_hash).unwrap_or_else(|| format!("0x{noun_hash:08X}"))
}

fn shape_of(value: &DescriptorValue) -> String {
    match value {
        DescriptorValue::Unset => "Unset".to_string(),
        DescriptorValue::Bool(_) => "Bool".to_string(),
        DescriptorValue::Int(_) => "Int".to_string(),
        DescriptorValue::Real(_) => "Real".to_string(),
        DescriptorValue::Text(_) => "Text".to_string(),
        DescriptorValue::RefNo(_) => "RefNo".to_string(),
        DescriptorValue::Word { .. } => "Word".to_string(),
        DescriptorValue::IntArray(items) => format!("IntArray[{}]", items.len()),
        DescriptorValue::RealArray(items) => format!("RealArray[{}]", items.len()),
        DescriptorValue::RefNoArray(items) => format!("RefNoArray[{}]", items.len()),
        DescriptorValue::WordArray(items) => format!("WordArray[{}]", items.len()),
        DescriptorValue::BoolArray(items) => format!("BoolArray[{}]", items.len()),
        DescriptorValue::TextList(items) => format!("TextList[{}]", items.len()),
        DescriptorValue::RawWords(items) => format!("RawWords[{}]", items.len()),
    }
}

/// A zero word is the physical empty/unset representation. E3D renders it as
/// `0`, `unset`, or an empty string depending on the attribute, so the typed
/// string projection must return `None`, rather than reporting a false type
/// mismatch just because there is no dictionary text.
fn string_projection(value: &DescriptorValue) -> Option<Option<String>> {
    match value {
        DescriptorValue::Text(text) => Some(Some(text.clone())),
        DescriptorValue::Word {
            text: Some(text), ..
        } => Some(Some(text.clone())),
        DescriptorValue::Word { raw: 0, text: None } => Some(None),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attr_formula::{explicit_body_shape, ExplicitBodyShape};

    /// aps250110 `/P_S_01/N1` 的 `HEIG` 规则正文：不是整段程序（首词 0 不是长度），也不是四词元组，
    /// 所以不算公式——`get_number` 要落到槽位读 180，`DDHEIGHT` 才有数。
    #[test]
    fn a_design_rule_body_is_not_a_formula() {
        let rule = [0, 2, 10, 1, 106, 2, 897510, 1, 1, 712463, 1601, 1701];
        assert!(matches!(
            explicit_body_shape(&rule),
            ExplicitBodyShape::NotAFormula
        ));
        // 去掉前两个词就是那段整程序，渲染得出来——说明前两个词是规则的包头，不是程序的一部分。
        assert!(catalogue_pml::is_program(&rule[2..]));
        assert_eq!(
            catalogue_pml::render(&rule[2..]).as_deref(),
            Some("( ATTRIB CDPR NHEI )")
        );
    }

    /// 目录公式的两种形状照旧被认出来：整段 PML 与 BS 型材库的四词元组（带 / 不带计数前缀）。
    #[test]
    fn programs_and_tuples_are_still_formulas() {
        // 同一只 NOZZ 目录颈段 `SCYL.PHEI = DDHEIGHT` 的元组，与 `0.5 TIMES PARAM 1` 那种。
        for tuple in [vec![40, 1, -5, 0], vec![20, 1, 1, 0], vec![4, 20, 1, 1, 0]] {
            assert!(
                matches!(explicit_body_shape(&tuple), ExplicitBodyShape::Tuple(_)),
                "{tuple:?}"
            );
        }
        // catalogue_pml 单测里的真程序：`( ATTRIB OPAR[2 ] + 20 )` 那族的形状（首词 = 整段长度）。
        let program = [
            28, 1, 101, 6, 0, 0, 1073742848, 0, 0, 106, 2, 886911, -1, -1, 0, 1601, 1701, 101, 9,
            1310720, 0, 1073742851, 0, 11, 1, 1, 0, 802,
        ];
        assert!(catalogue_pml::is_program(&program));
        assert!(matches!(
            explicit_body_shape(&program),
            ExplicitBodyShape::Program
        ));
    }

    #[test]
    fn zero_word_projects_as_unset_string() {
        assert_eq!(
            string_projection(&DescriptorValue::Word { raw: 0, text: None }),
            Some(None)
        );
        assert_eq!(
            string_projection(&DescriptorValue::Word {
                raw: 42,
                text: Some("TOP".into()),
            }),
            Some(Some("TOP".into()))
        );
        assert_eq!(
            string_projection(&DescriptorValue::Word {
                raw: 42,
                text: None,
            }),
            None,
            "a non-zero unresolved word remains an observable decode gap"
        );
    }

    /// 未注册且无 resolver 的库：报 `DbNotRegistered`，不猜、不开最新。
    #[test]
    fn an_unregistered_db_is_an_error_not_a_guess() {
        let set = Arc::new(DbSet::new(Arc::new(e3d_attlib::AttlibData::default())));
        let refno = RefNo::new(16_191, 42); // dbno 7999
        let element = set.element(refno);
        let error = element.parsed().unwrap_err();
        assert!(
            matches!(error, DbElementError::DbNotRegistered { dbno: 7999 }),
            "{error}"
        );
        // exists 同样不许静默说「不存在」。
        let error = element.exists().unwrap_err();
        assert!(
            matches!(error, DbElementError::DbNotRegistered { dbno: 7999 }),
            "{error}"
        );
    }

    /// resolver 说不认识 → 依旧 fail loud；resolver 给了文件但文件自报别的库号 →
    /// `DbNumberMismatch`，同号会话在别的文件里是另一件事。
    #[test]
    fn a_resolver_miss_still_fails_loud() {
        struct Nothing;
        impl DbFileResolver for Nothing {
            fn resolve(&self, _dbno: u32) -> Option<DbFilePin> {
                None
            }
        }
        let set = Arc::new(DbSet::with_resolver(
            Arc::new(e3d_attlib::AttlibData::default()),
            Box::new(Nothing),
        ));
        let error = set.element(RefNo::new(16_191, 42)).parsed().unwrap_err();
        assert!(
            matches!(error, DbElementError::DbNotRegistered { dbno: 7999 }),
            "{error}"
        );
        // 没实现 `outside_mdb` 的 resolver 就是「不知道」：调用方照旧把上面那条当错误。
        assert!(!set.outside_mdb(7999));
    }

    /// 「这本库在不在 MDB 里」只有 resolver 说了算，池只是转述：没装 resolver 的池不知道；resolver 说在外面的
    /// 才在外面，别的号照旧不知道。错误本身不变——读元素还是 `DbNotRegistered`，怎么处置由调用方拿这个答案去定。
    #[test]
    fn only_the_resolver_can_place_a_db_outside_the_mdb() {
        struct Outside(u32);
        impl DbFileResolver for Outside {
            fn resolve(&self, _dbno: u32) -> Option<DbFilePin> {
                None
            }
            fn outside_mdb(&self, dbno: u32) -> bool {
                dbno == self.0
            }
        }
        let bare = DbSet::new(Arc::new(e3d_attlib::AttlibData::default()));
        assert!(!bare.outside_mdb(4350));

        let set = Arc::new(DbSet::with_resolver(
            Arc::new(e3d_attlib::AttlibData::default()),
            Box::new(Outside(4350)),
        ));
        assert!(set.outside_mdb(4350));
        assert!(!set.outside_mdb(4360));
        // 20734 的低 13 位是 4350：指到那本库的引用，读起来仍是「库没注册」。
        let error = set
            .element(RefNo::new(20_734, 11_826))
            .parsed()
            .unwrap_err();
        assert!(
            matches!(error, DbElementError::DbNotRegistered { dbno: 4350 }),
            "{error}"
        );
    }

    /// 空引用句柄：`is_null` 真、`exists` 假（不去查根本不存在的库 0）。
    #[test]
    fn a_null_ref_is_null_and_does_not_exist() {
        let set = Arc::new(DbSet::new(Arc::new(e3d_attlib::AttlibData::default())));
        let element = set.element(RefNo::new(0, 0));
        assert!(element.is_null());
        assert!(!element.exists().unwrap());
    }

    /// 模板文件名从库类型派生；GLOB 保留 AVEVA 的历史文件名 glbvir.dat。
    #[test]
    fn a_template_file_is_named_after_the_db_type() {
        let dir = Path::new("dir");
        assert_eq!(
            template_file_for(dir, "DESI").unwrap(),
            dir.join("desvir.dat")
        );
        assert_eq!(
            template_file_for(dir, "CATA").unwrap(),
            dir.join("catvir.dat")
        );
        assert_eq!(
            template_file_for(dir, "GLOB").unwrap(),
            dir.join("glbvir.dat")
        );
        assert!(template_file_for(dir, "DI").is_err());
    }

    #[test]
    fn find_by_name_reports_unregistered_db() {
        let set = Arc::new(DbSet::new(Arc::new(e3d_attlib::AttlibData::default())));
        let error = set.find_by_name(7999, "/NO-SUCH").unwrap_err();
        assert!(
            matches!(error, DbElementError::DbNotRegistered { dbno: 7999 }),
            "{error}"
        );
    }

    #[test]
    fn tls_cache_drops_stale_weak_entries_and_overwrites_same_db_epoch() {
        let set = Arc::new(
            DbSet::new(Arc::new(e3d_attlib::AttlibData::default())).with_element_cache_limit(2),
        );
        let first_weak = {
            let first = set.cache_of_slow(7999).expect("cache enabled");
            set.with_db_cache(7999, |c| assert!(std::ptr::eq(c, &*first)));
            Arc::downgrade(&first)
        };
        assert_eq!(first_weak.strong_count(), 1);

        set.clear_element_cache();
        let second_weak = {
            let second = set.cache_of_slow(7999).expect("rebuilt cache");
            set.with_db_cache(7999, |c| assert!(std::ptr::eq(c, &*second)));
            Arc::downgrade(&second)
        };
        assert_eq!(
            first_weak.strong_count(),
            0,
            "TLS 槽位改弱引用并覆写后不应滞留旧 epoch 缓存"
        );
        assert_eq!(second_weak.strong_count(), 1);

        drop(set);
        assert_eq!(second_weak.strong_count(), 0);
    }
}
