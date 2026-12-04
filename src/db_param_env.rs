//! 活元素背书的 [`ParamEnv`]：目录表达式求值时，`PARAM n` 与 `ATTRIB …` 到底问谁。
//!
//! [`crate::record::catalogue_eval`] 定了 trait 与测试用的 `MapParamEnv`，
//! 注释里也写着「真实生成路径要在活元素上实现 ParamEnv」——这里就是那一个。
//! 镜像 core.dll `catdblib/GATINS`（0x51b2e1e）：`GATINS(instance)` 钉住实例，
//! 之后 `GATPAR(n)`（`exppdms`，0x51b228f）与 `EXEV*`（`exprlib`）都对着它问。
//!
//! ## 实例是两个元素，不是一个
//!
//! 这一条是量出来的，不是设计出来的。拿 ams8000 全库 2612 个路由构件走目录链
//! （`SPRE → SPCO.CATR → SCOM.PTRE → PTSE`），数表达式里出现的名字各自在哪个
//! 元素身上有值：
//!
//! | 名字 | 设计构件 | 目录件 |
//! |---|---:|---:|
//! | `ANGL` | **166** | 0 |
//! | `RADI` | **152** | 0 |
//! | `DESP` | **162** | 0 |
//! | `PARA` | 0 | **214** |
//!
//! 两边不相交，活 E3D 的 noun 导出（`noun_layout.json`，1933 个 noun）也印证：
//! `PARA` 只声明在 `SPRFILE / PRIM / SCOMPONENT / JOINT / WDETAIL / SFITTING`
//! 六个目录 noun 上，`ANGL` / `RADI` / `DESP` 只声明在设计 noun 上。所以求值
//! 环境是「设计构件 + 目录件」这一对，缺一边就有一类名字答不上。
//!
//! ## `PARAM n` 是目录件的 `PARA[n]`，不是设计构件的 `DESP[n]`
//!
//! `GATPAR` 的说法是「实例的第 n 个设计参数」，字面读像 `DESP`。**实测把这个
//! 读法否掉了**：`PTAX.PBOR` 全库 115 处存的就是 `PARAM 1`，而 FTUB
//! `24384/24774` 的 `DESP = [0, 0, 1]`——按 `DESP[1]` 读出的通径是 0；它指向的
//! `SCOM /ACP1000-TFVL-50` 的 `PARA = [50, 30, 3000, 1.5, …]`，按 `PARA[1]`
//! 读出的是 50，与元件名里的 50 mm 对得上。取 `PARA`。
//!
//! 但元组操作数**自己带波段**：Core3D `pplib/DECARG`（0x103C12B8）把 1..50 交给
//! `PARA`、51..100 减 50 交给 `DESP`、101..200 减 100 交给 `IPAR`（再往上是
//! `APAR`/`ADES`/`OPAR`/`ODES`，见 [`crate::record::catalogue_expr::ParamArray`]）。
//! 所以 HVAC 目录 `/RFJFD-BODY.PXLE = [40, 1, 52, 0]` 是 `DESP 2`，问的是设计构件
//! ——ams7997 的 129 只 DAMP、43 只 MESH 此前全按 `PARAM 52` 去问一格长的 `PARA`，
//! 体箱整只丢掉。两条读法互不矛盾：`PARAM n` 仍是 `PARA[n]`，只是 52 不是 `PARAM`。

use std::cell::{Cell, RefCell};

use crate::db_element::{DbElement, DbElementError};
use crate::design_host::DesignHost;
use crate::record::catalogue_eval::{
    AttribRef, AttributeNumber, DirectionAngleSource, ParamArray, ParamEnv, ParameterLookup,
};
use crate::record::descriptor::DescriptorValue;
use crate::refno::RefNo;

/// 属性求值的递归深度上限。
///
/// 一个属性的公式可以再读另一个属性，那个属性也可以带公式。E3D 里这条链不长，
/// 但库里没有任何东西**禁止**它绕回自己；没有闸就是一次栈溢出。8 层比实测见过
/// 的最深的一条（2 层）宽出一大截，又远不到崩的程度。
const MAX_DEPTH: u32 = 8;

/// `ATTRIB RPRO <键>` 里那个 `RPRO`。
///
/// 它不是属性——`noun_layout.json` 的 1933 个 noun 里既没有叫 `RPRO` 的 noun，
/// 也没有任何 noun 声明过这个名字的属性。它是「按名字查设计表」的引子：
/// 目录件的 `DTRE` 指向一个 `DTSE`，`DTSE` 的每个 `DATA` 成员用 `DKEY` 做键，
/// `PURP` 说这个键的值从哪来。ams8000 上 `RPRO` 共出现 1723 次，键有五个：
/// `TLEN`（1529，设计件全是 `FTUB`）、`RADI`（138，全是 `BEND`）、`YB`、`WIDT`、
/// `HLEN`。
const DESIGN_PROPERTY: &str = "RPRO";

/// `ATTRIB DDES[n]`: the design element's `DESP` with the non-numeric entries
/// blanked.
///
/// Not an attribute either — no noun in `noun_layout.json` declares it — but a
/// pseudo-attribute Core3D computes on demand (`Core3D.dll` 0x10031CE0, the
/// `909175` branch): read `DESP` through `GATRAR`, then walk it with `GATPAR`
/// and zero every entry whose type is `WORD` (623723) or anything other than
/// `DIST` / `NONE`. HVAC `DESP` arrays interleave dimensions with words
/// (`UNIPAR` marks which is which), and the CADC HVAC catalogue reads the
/// connection sizes through this view: `/RFJFD-PA1.PBOR = ( ATTRIB DDES[2 ] +
/// ATTRIB DDES[3 ] )`, `PWID = ( ATTRIB DDES[2 ] )`.
const NUMERIC_DESIGN_PARAMS: &str = "DDES";
/// `ATTRIB CPAR[n]`：设计构件视角下的**目录参数**。
///
/// 也不是属性——1933 个 noun 里没有一个声明 `CPAR`——而是 Core3D 现算的伪属性
/// （`getattlib_des/DESPRE@0x10031CE0` 的 `886899` 支）：先在当前元素上 `DGETRA(PARA)`，
/// 读不到（设计 noun 没有 `PARA`）就 `catdblib/GATGOC@0x1035CFB0` 走 `SPRE →
/// [SPCO → CATR]* → 目录件`，在目录件上再读一次 `PARA`。所以它就是「先设计侧、后目录
/// 侧」地读 `PARA`——正好是 [`DbElementParamEnv::hosts`] 的顺序。
///
/// 语料：BS 型材库 `/BS-GMSS-ANG` 的 `SPVE.PX = ( - ATTRIB CPAR[5 ] )`、
/// `PY = ( ATTRIB CPAR[4 ] - ATTRIB CPAR[1 ] )`——GMSS 被一整族 SPRF 共用，顶点公式
/// 只能问「当前实例的目录件」，`ATTRIB PARA` 在这里语义相同但目录作者写的是 `CPAR`。
/// ams7324 有 1155 只 SCTN 因这一格答不上而退成中心线。
const CATALOGUE_PARAMS: &str = "CPAR";
/// `PARA`：目录件的参数数组，[`CATALOGUE_PARAMS`] 最终读的就是它。
const CATALOGUE_PARAM_ARRAY: &str = "PARA";
/// `ATTRIB OPAR[n]` / `ATTRIB ODES[n]`：**属主截面**的参数（`OPARAM n` / `ODESP n` 是同一对的
/// 元组写法）。见 [`DbElementParamEnv::related_element`]。
const OWNER_PARAMS: &str = "OPAR";
const OWNER_DESIGN_PARAMS: &str = "ODES";
/// `ATTRIB APAR[n]` / `ATTRIB ADES[n]`：**连接对象**（设计件 `CREF`）的参数。
const ATTACHED_PARAMS: &str = "APAR";
const ATTACHED_DESIGN_PARAMS: &str = "ADES";
/// `ATTRIB POD`：构件离开端那根管的外径，MDS 附件目录 `PLOD` 行的 `PPRO`（E3D 里打出来是
/// `( PL OD )`）。
///
/// 取设计件 `LSTU → [SPCO → CATR]* → SCOM` 的 `PARA[2]`（与隐式管断面同一口径）；支撑件
/// 没有 `LSTU`，经 [`COMPONENT_REFERENCE`] 去被支撑的构件上取。
///
/// **管取不到时答什么，看设计件是什么**——Core3D `getattlib_des/DESPRE`（`0x10031CE0`）里
/// 离开端外径（`LOD`）那一支：`pplib/XPLEAV`（`0x103BE774`）读设计件的 `LEAV` 得到离开 P 点的
/// 编号，`desgetattlib/GTPBOR`（`0x100178CA`）取这只 P 点的口径，再交 `pplib/PPOD`
/// （`0x103BEB30`）换成外径。目录里写的 `PL OD` 走的就是这一支，不是 E3D 自己那个也叫 `POD`、
/// 要另给 P 点号的属性：夹在桥架托盘上的支撑件 `Q POD` 是 0，`Q LOD` 与 `Q PROP PLOD` 是 150
/// （600 那一种规格三个量是 0 / 600 / 600）。
/// `PPOD` 按 noun 分支：
///
/// - **支撑件（`ANCI`）**：读 `COMPRE`；读不出、是空引用、去不了（悬空）、目标身上取不到管的
///   `PARA[2]`——四种都是**外径 = 口径**，即离开 P 点的 `PBOR`。APS 支撑区三处对得上：
///   夹在桥架托盘上的 `RACK-REST-150mm` / `-600mm`，E3D 里 `Q PROP PLOD` 是 150 / 600
///   （就是 `Q LBOR`）；`COMPRE` 清空或悬空的 `AN02-300mm`，E3D 导出的下沿按 300 摆
///   （目录件 `PARA = [300, 324, …]`，P 点口径是 `PARAM 1`）；`GT06-100mm` 清空后整件沿 −Z
///   挪 50，即 `0.5 × 100`。
/// - **管件**：自己的管取不到是 **0**。23705/289 `/MDS-Standards-ST59-PS`（`ATTA`）的 `LSTU`
///   落到 `/AAPA100VV`，它只在 acp7000 里，E3D 在 AMS 会话下打开的是 ams7000——导出的支架
///   Web/flange 按 `PLOD = 0` 摆（z 到 200，而按同行 `DPRO = PARA[2]` 的 273 会到 336.5）。
///
/// `PPOD` 另有三支没有接：`SSREFE` 与 `ANCI` 同一支、只是先上到属主再读 `COMPRE`；风管件
/// 外径 = 口径；到达点 / 别的 P 点去前一只 / `PCREF` 那头取。手上没有它们问 `POD` 的样本。
/// 没取到的每一次都留一笔 [`PipeOutsideDiameterMiss`]，不让它在结果里和「取到了」长得一样。
const PIPE_OUTSIDE_DIAMETER: &str = "POD";
/// 支撑件：`PPOD` 里管取不到时拿离开 P 点口径顶上的那一类。
const SUPPORT_ANCILLARY: &str = "ANCI";
/// 设计件离开 P 点的编号。
const LEAVE_POINT: &str = "LEAV";
/// 目录件的点集，点自己的编号与口径（`pplib/SAPPOI`，`0x103BAFC8`：进 `PTRE`，找 `NUMB`
/// 相等的那只点）。
const POINT_SET_REFERENCE: &str = "PTRE";
const POINT_NUMBER: &str = "NUMB";
const POINT_BORE: &str = "PBOR";
/// `ATTRIB LOHE`：属主面板那只环的高度，也就是板厚。
///
/// 也不是属性，是 Core3D 现算的伪属性（`getattlib_des/DESPRE@0x10031CE0` 的 `636105` 支）：
///
/// ```text
/// CLIMB(PANE)                     从当前元素起沿属主链找面板；找不到 → 201
/// DFINDI(FIRST, TYPE, PLOO)       面板名下第一只 PLOO；没有 → 201
/// DGETR(HEIG)                     读它的 HEIG
/// ```
///
/// `CLIMB`（core.dll `dbgenlib/CLIMB@0x53953CC`）每一级先 `DGETI(TYPE)`：当前元素的类型就是要找的
/// 那个就停，所以先比的是当前元素自己；不是，而要找的类型又可能是它的祖先
/// （`DB_Noun::isPossibleAncestor`），才 `CRETUR` 到属主接着比，否则报错。它比的 `TYPE` 是硬类型：
/// 内核的类型记录里 `TYPE` 与 `SOFTYPE` 是分开的两格（`sub_5AB6020`），元素自己的 noun 在
/// `SOFTYPE` 那一格（`DB_Element::setType@0x594DA20` 拿它建类型，`DB_Noun::hardType@0x58D9780`
/// 再从 noun 定义里取硬类型）。所以楼板、墙、找平层名下的开孔件 `CLIMB(PANE)` 停在它们身上，
/// 名单见 [`PANEL_HARD_NOUNS`]。
///
/// 语料：
///
/// - 面板开孔件 `/PEN/PFIT/PENH/FITT/RECT` 的正体只有一只 SBOX，`PZ = ( - ATTRIB LOHE )`——盒心
///   相对开孔件原点退一个板厚。这一格答不上时 `PZ` 求不出，整只 PFIT 没有形状，而 E3D 是画的：
///   ams251183 的 `PFIT 2013287727/2222` 挂在板厚 5 的面板上，E3D 导出的方框（166 × 91 × 100，
///   通孔 150 × 75）盒心在开孔件自己的 Z 上 −5 处。
/// - 楼板开孔件 `/HM-FIXI/TYPE-HR/SFIT` 给宿主开洞的 NSEX 高 `( ATTRIB RPRO PHEI )`，数据集里
///   `DKEY PHEI` 那一行是 `PPRO ( ATTRIB LOHE )`、`DPRO ( 0 )`。这一格答不上时按 `GATCPR` 的次序
///   退到 `DPRO`，刀高 0、建不出来，也不报错；E3D 导出的楼板上是切穿整厚的洞：aps250110 的
///   `PFIT 2013286654/1059` 挂在板厚 20 的 FLOOR `2013286654/1058` 上，洞 400 × 200、四角 R25
///   （e3d-model #80）。
const PANEL_LOOP_HEIGHT: &str = "LOHE";
/// 硬类型是 PANEL 的 noun：面板自己，和楼板、墙、找平层（E3D 3.1 的 noun 目录，
/// `schema/e3d31/catalog/noun_layout.json` 的 `hard` 字段，一共这四个）。[`PANEL_LOOP_HEIGHT`]
/// 找面板时认的是硬类型。AMS、APS 两个样例项目里读 `LOHE` 的件只挂在面板与楼板名下：墙名下的开孔件
/// （AMS 149 只）用的目录件不读它，找平层一只都没有（普查是 e3d-model 的 `panel_fitting_census`）。
const PANEL_HARD_NOUNS: [&str; 4] = ["PANE", "FLOOR", "GWALL", "SCREED"];
/// 面板名下画轮廓的那只环（硬类型是 PLOOP 的 noun 只有它自己）。
const PANEL_LOOP: &str = "PLOO";
/// `COMPRE`：设计件指向自己那个**构件元素**的引用，`ANCI`（支撑件）这类没有 `LSTU`
/// 的 noun 靠它接上目录件。
///
/// 两种形态（2026-11-10 在 `aps250104` / `aps250132` 上取证），**都支持**：
///
/// - **形态 A，目标自己有 `LSTU`**：`ANCI 2013286648/1256 → COMPRE = 2013286676/1759`，
///   那只 `ELBO` 自己有 `LSTU = 15192/235104`，再走 `[SPCO → CATR]*` 到 `SCOM`。
///   诊断里 `source` 是 `COMPRE.LSTU`。
/// - **形态 B，目标是 `BRAN`，外径挂在 `HSTU` 上**：`ANCI 2013286648/1016 →
///   COMPRE = 2013286676/1941` 是一只 `BRAN /300-A-42/B1`，它没有 `LSTU` /
///   `SPRE` / `PARA`，`HBOR` / `TBOR` 都是 300.0（公称口径，不是外径）。实测链路：
///
///   ```text
///   BRAN 2013286676/1941
///     HSTU = 15192/229429
///       → SPCO /A3B/PA300
///         → CATR 15192/228639
///           → SCOM /AAPA1A0WW  (GTYP = TUBE)
///             PARA = [300.0, 323.85, 533486.0]
///                             ↑ PARA[2] = 323.85 = DN300 外径
///   ```
///
///   `0.5 × 323.85 = 161.925`，与实测 `dz = 161.92` 对得上；另一例
///   `/PS-01-00217.4`（`COMPRE = 2013286676/1757`，`BRAN /100-A-18/B1`）的
///   `dz = 57.15` 要的正是 `PARA[2] = 114.3`。诊断里 `source` 是 `COMPRE.HSTU`。
///
/// 两形态都走 [`walk_to_component`]：`HSTU → SPCO → CATR → SCOM` 与 `LSTU` 那条同构，
/// 只是入口属性名不同。
///
/// 两形态都接不上的也有：目标是电缆桥架托盘（`ANCI 2013286648/629 → COMPRE =
/// 2013286726/53`，`CTRAY`，`LSTU` / `HSTU` 都没有），或者 `COMPRE` 是空的、指着的元素被删了。
/// 这时不是 0，见 [`PIPE_OUTSIDE_DIAMETER`]。
const COMPONENT_REFERENCE: &str = "COMPRE";
/// 管外径的合理上界（mm，与 `PARA` 的存储单位一致）。
///
/// `PARA[2]` 不总是尺寸。`aps250179` 的 `FTUB 2013286723/792` 走
/// `LSTU = 15213/258024 → SCOM /SW5/SL3/150/V`，它的
/// `PARA = [150, 726491, 150, 150, …]`——`726491` 落在「外径」这一格上，像是没解完的
/// refno 编码，而不是 726 米的管子。只判 `> 0` 会把它当成合法外径放过去。
///
/// 10 m：E3D 的管径规格顶到 DN3000（3238.5 mm）就封顶，桥架 / 风管这类方形件的
/// `PARA` 也只有几百到两千米，没有任何一个真实外径接近 10 m。定在这里能挡掉整类
/// 「未解析编码恰好落进实数格」的垃圾，又离真实规格差三倍以上，不会误伤。
const MAX_PIPE_OUTSIDE_DIAMETER: f64 = 10_000.0;
/// 找属主截面时沿 owner 链最多爬几层。FIXING 到 GENSEC 是三层（PLDATU、JLDATU），
/// 配件到 SCTN 是一两层；16 只是防环。
const MAX_OWNER_CLIMB: usize = 16;
/// 设计件 `SPRE` 到目录件最多跳几次（`SPCO`/`GPART`/`PRTELE` 跟 `CATR`、`TABITE` 跟 `PRTREF`）。
const MAX_COMPONENT_HOPS: usize = 8;
/// `UNIPAR`: the per-entry unit/type words that go with `DESP`.
const DESIGN_PARAM_UNITS: &str = "UNIPAR";
/// The `WORD` type word `UNIPAR` carries for a non-numeric `DESP` entry.
const WORD_TYPE: u32 = 623_723;
/// The `DIST` type word — the one numeric type `DDES` keeps besides `NONE`.
const DIST_TYPE: u32 = 939_199;
/// The `NONE` type word.
const NONE_TYPE: u32 = 640_481;

/// Core catalogue expressions use these design-dimension ids.
const DESIGN_RADIUS: i32 = 3;
/// `DDANGLE` 的设计维度编号。见 [`ParamEnv::design_dimension`] 的编号约定。
const DESIGN_ANGLE: i32 = 4;
/// `DDHEIGHT` 的设计维度编号（Core3D `pplib/DECARG` 的操作数 `-5` → 设计构件 `HEIG`）。
const DESIGN_HEIGHT: i32 = 5;

/// Core3D `sellib/ANFIND` (`0x103c8084`) expands numeric selection ranges by
/// 0.001 at each end before comparing `ANSW <= value <= MAXA`.
const SELECTION_RANGE_TOLERANCE: f64 = 0.001;

/// A catalogue selection is shallow in the real projects, but malformed data
/// must not be allowed to loop forever through nested `SELE` records.
const MAX_SELECTION_DEPTH: usize = 32;

/// `DATA.PURP` 的四种取值，说这一行的值该去哪儿取。
///
/// 名字与索引的对应是从 `/ACP1000-TFVL-DTSE` 上读出来的：`CTLF` 行
/// `PURP=DESP NUMB=6`，它的 `PPRO` 正好写着 `( ATTRIB DESP[6 ] )`；`APAR` 行
/// `PURP=DATA NUMB=1`，`PPRO` 写着 `( ATTRIB PARA[1 ] )`。两处自洽，`NUMB`
/// 就是下标。
mod purpose {
    /// 目录件的 `PARA[NUMB]`。
    pub const CATALOGUE_PARAM: &str = "DATA";
    /// 设计构件的 `DESP[NUMB]`。
    pub const DESIGN_PARAM: &str = "DESP";
    /// 设计构件上与 `DKEY` 同名的那个属性。
    pub const DESIGN_ATTRIBUTE: &str = "ATTR";
    /// 这一行自己带的 `PPRO` 公式。
    pub const EXPRESSION: &str = "EXPR";
}

/// 一个被实例化的构件：设计侧元素 + 它选中的目录件。
///
/// 两个都可以缺：只有目录件时能答 `PARAM n` 与 `ATTRIB PARA[i]`，只有设计构件
/// 时能答 `ATTRIB ANGL` 这类。答不上就是答不上，**不会拿另一边的同名属性顶替**
/// ——顶上去求出来的是另一个零件的尺寸，而几何照样出得来、报告照样是绿的。
pub struct DesignHostParamEnv<'d> {
    /// The design side. A `DbElement` (the committed session) for every public
    /// constructor, or a state adapter for the write side's end state
    /// ([`Self::with_design_host`]); both answer through `DesignHost`.
    design: Option<Box<dyn DesignHost<'d> + 'd>>,
    catalogue: Option<DbElement>,
    insulation: bool,
    /// 调用方现算好交进来的伪属性（[`Self::with_derived`]）。
    derived: Vec<(&'static str, f64)>,
    /// 给宿主开孔时被切的那只宿主（[`Self::with_host_section`]）。
    host_section: Option<DbElement>,
    depth: Cell<u32>,
    /// 表达式问过 `POD`、管却没取到时留下的那一笔（[`Self::pipe_outside_diameter_miss`]）。
    outside_diameter_miss: RefCell<Option<PipeOutsideDiameterMiss>>,
}

/// 设计侧是 `DbElement` 的 [`DesignHostParamEnv`]：0.5.0 发布的那个类型，名字也是它发布的那个。
/// 三个公开构造函数造出来的都是它。
///
/// 是别名而不是结构体本身：结构体带着设计侧宿主的生命周期（写侧的状态宿主是借来的），而下游把这个
/// 环境写在结构体字段和返回类型里，类型一旦带参数，那些写法都得改。
/// `tests/param_env_source_compat.rs` 钉着那几种写法。
pub type DbElementParamEnv = DesignHostParamEnv<'static>;

impl std::fmt::Debug for DesignHostParamEnv<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DbElementParamEnv")
            .field("design", &self.design.as_ref().map(|design| design.refno()))
            .field("catalogue", &self.catalogue.as_ref().map(DbElement::refno))
            .field(
                "host_section",
                &self.host_section.as_ref().map(DbElement::refno),
            )
            .finish()
    }
}

impl<'d> DesignHostParamEnv<'d> {
    /// 设计构件 + 目录件。
    pub fn new(design: Option<DbElement>, catalogue: Option<DbElement>) -> Self {
        Self::with_design_host(
            design.map(|element| Box::new(element) as Box<dyn DesignHost<'d> + 'd>),
            catalogue,
        )
    }

    /// 设计侧换成任意 [`DesignHost`]：写侧的本批结束状态与读侧的会话都从这条进来。
    ///
    /// 公开但 `#[doc(hidden)]`：`new`/`design_only`/`catalogue_only` 三个公开构造
    /// 签名不变，这条只给 [`crate::spatial::branch::design_host::StateDesignHost`]
    /// 与钉 Property 3 的集成测试用。
    #[doc(hidden)]
    pub fn with_design_host(
        design: Option<Box<dyn DesignHost<'d> + 'd>>,
        catalogue: Option<DbElement>,
    ) -> Self {
        Self {
            design,
            catalogue,
            insulation: true,
            derived: Vec::new(),
            host_section: None,
            depth: Cell::new(0),
            outside_diameter_miss: RefCell::new(None),
        }
    }

    /// Evaluate a narrow, uninsulated model: every positive `IPARAM n` is 0.
    pub fn without_insulation(mut self) -> Self {
        self.insulation = false;
        self
    }

    /// 一条由调用方现算的伪属性：`ATTRIB <name>`（不带下标、限定词、属主链）答这个值。
    ///
    /// 有些伪属性是 Core3D 按**世界几何**现算的——FIXING 的 `AANGYZ` / `AANGXZ`
    /// （`pllib/PATANG`）量的是连接对象的截面轴在 FIXING 标架里的转角，要 datum 的现算标架与
    /// SPINE 路径，读库这一层都没有。算得出来的一方把值交进来；没交的名字照旧按存储读。
    pub fn with_derived(mut self, name: &'static str, value: f64) -> Self {
        self.derived.push((name, value));
        self
    }

    /// 给宿主开孔时，`OPAR` / `ODES` 按 GTOREF 表爬不到属主截面，就改问被切的这只宿主。
    ///
    /// 只交给宿主开孔那一侧（e3d-model `catalogue_host_cuts`），正体不交：直墙 `STWALL` 名下的门
    /// `FITT` 往上爬不到 `SCTN`，门框正体的 `SEXT` 读 `ODES[1]` 照旧答不上、被跳过（E3D 导出的门
    /// 只有门扇，见 `fast_path_missing_parameter_is_zero`）；可同一只门目录件 `NGMR` 里的洞口
    /// `NSBO`（`PZLE = ( ATTRIB ODES[1 ] )`）在 E3D 里切穿了墙——ams1112 `/1RS-WF04-W-C-R4405`、
    /// ams7997 `/1RX-ARCHHB` 的直墙，E3D 基准的体积只对得上按宿主墙 `DESP` 求出的洞（e3d-model
    /// #59）。爬得到属主截面的（SCTN 上的 `FITT`、GENSEC 上的 `FIXING`）照旧用爬到的那只。
    pub fn with_host_section(mut self, host: DbElement) -> Self {
        self.host_section = Some(host);
        self
    }

    /// 只有设计构件的环境。`PARAM n` 与 `ATTRIB PARA[i]` 会答不上。
    pub fn design_only(design: DbElement) -> Self {
        Self::new(Some(design), None)
    }

    /// 只有目录件的环境。`ATTRIB ANGL` 这类设计侧的名字会答不上。
    pub fn catalogue_only(catalogue: DbElement) -> Self {
        Self::new(None, Some(catalogue))
    }

    /// Evaluate one catalogue design property (`ATTRIB RPRO <key>`).
    ///
    /// Geometry selection uses the same design-table values as profile
    /// expressions.  Exposing this narrow entry point keeps callers from
    /// reimplementing `DTRE -> DATA` selection and its `PPRO/PURP/DPRO`
    /// fallback rules.
    pub fn rpro(&self, key: &str) -> Option<f64> {
        self.design_property(key)
    }

    /// 查名字的顺序：先设计构件，再目录件。
    ///
    /// 实测两边名字集不相交（见模块头那张表），所以这个顺序在 ams8000 上**一次
    /// 都没被用到**——它是为将来某个两边都有的名字准备的。定成设计侧优先的理由：
    /// E3D 问的是实例本身，目录件是实例**指向**的东西，实例自己的值应当压过它。
    /// 这条没有实测背书，真碰上重名要重新取证。
    fn hosts(&self) -> impl Iterator<Item = &(dyn DesignHost<'d> + 'd)> {
        self.design.as_deref().into_iter().chain(
            self.catalogue
                .as_ref()
                .map(|element| element as &(dyn DesignHost<'d> + 'd)),
        )
    }

    /// 在深度预算内跑一段求值，超预算就当答不上。
    fn nested<T>(&self, run: impl FnOnce() -> Option<T>) -> Option<T> {
        if self.depth.get() >= MAX_DEPTH {
            return None;
        }
        self.depth.set(self.depth.get() + 1);
        let out = run();
        self.depth.set(self.depth.get() - 1);
        out
    }

    /// 一个名字在宿主上读成数，含它自己可能带的公式。
    fn number(&self, name: &str) -> Option<f64> {
        self.nested(|| {
            for host in self.hosts() {
                match host.number(name, self) {
                    Ok(AttributeNumber::Stored(value)) => return Some(value),
                    Ok(AttributeNumber::Evaluated { value, .. }) => return Some(value),
                    // 模板里没这个名字 / 逻辑 unset / 求不出：换下一个宿主。
                    _ => continue,
                }
            }
            None
        })
    }

    /// `ATTRIB DESP[n]`：设计构件的第 n 个设计参数，1 起；**只认存了的槽位**。
    ///
    /// 这就是 `exppdms/GATPAR`（core.dll `0x51B228F`）：`DGOTO(设计构件)` →
    /// `GATRAR(DESP)` 读元素自己的实数数组，`n > 个数`（空数组 = 0 个）或 `n ≤ 0`
    /// 都是 223 号错——全程没有一处读 `DTRE` / `DTSE` / `DPRO`。所以这里对未存
    /// 的槽位答 `None`，由求值器决定它是什么：
    /// [`crate::record::catalogue_pml::evaluate_words`] 照 `exppdms/EXFAST` 的
    /// 快路把它当 0 继续算，照全量求值器让整条公式失败。
    ///
    /// 两条原生对拍都落在这个读法上。ams7999 `/1RCV071VP` 在 ATT 中 `DESP=unset`，
    /// 原生 RVM 仍生成阀前后约 130/126 mm 的管段：它的 PTRE 是
    /// `DESP[1] + PARA[2] * 0.5`，只有常量 / ATTRIB / 四则，走快路，连接点距中心
    /// 115 mm = `0 + 230 * 0.5`——不是同行 `DPRO=230` 给的 345 mm。ams7999
    /// `/1WCC318VN` 同样 `DESP=unset`，PTCA 4–7 的
    /// `PX = ( 0.1 * ATTRIB PARA[13 ] * SIN ( ATTRIB DESP[1 ] ) )` 带函数、走不了
    /// 快路，E3D 日志 `unable to evaluate catalogue expression for attribute PX`
    /// 并按 0 画——同一目录的 `DTRE` 行明明声明了 `PURP=DESP NUMB=1 DPRO=( 0 )`，
    /// 也没有被拿来顶。此前这里按「DTRE 声明了就是 0」回落，对前者碰巧对，对后者
    /// 把 `PY = -52.5` 画到了 E3D 画成 0 的地方（`plant-model-5/outputs/
    /// rvm-check-20261010/ida/README.md` §③）。
    fn design_parameter(&self, index: i32) -> Option<f64> {
        self.stored_design_parameter(index)
    }

    /// Read an actually stored `DESP` slot. An absent one is `None` here; what
    /// that means is the caller's to say — 0 on the tuple path and the fast
    /// path, a failed formula on the full path (which is what hands an RPRO
    /// DATA row over to its `DPRO`, see [`Self::design_property_row`]).
    fn stored_design_parameter(&self, index: i32) -> Option<f64> {
        let slot = usize::try_from(index).ok()?.checked_sub(1)?;
        match self
            .design
            .as_ref()?
            .attribute(ParamArray::Desp.attribute())
        {
            Ok(Some(DescriptorValue::RealArray(items))) => items.get(slot).copied(),
            Ok(Some(DescriptorValue::IntArray(items))) => {
                items.get(slot).map(|value| f64::from(*value))
            }
            _ => None,
        }
    }

    /// `ATTRIB DDES[n]`：见 [`NUMERIC_DESIGN_PARAMS`]。
    ///
    /// 类型取 `UNIPAR[n]`；没有 `UNIPAR`、或它比 `DESP` 短，按 Core 的 `NONE` 读
    /// ——那正是 `GATPAR` 对没登记类型的槽位给出的答复，值原样保留。
    fn numeric_design_parameter(&self, index: i32) -> Option<f64> {
        let value = self.design_parameter(index)?;
        let slot = usize::try_from(index).ok()?.checked_sub(1)?;
        let unit = match self.design.as_ref()?.attribute(DESIGN_PARAM_UNITS) {
            Ok(Some(DescriptorValue::RawWords(words) | DescriptorValue::WordArray(words))) => {
                words.get(slot).copied().unwrap_or(NONE_TYPE)
            }
            Ok(Some(DescriptorValue::IntArray(words))) => words
                .get(slot)
                .map(|word| *word as u32)
                .unwrap_or(NONE_TYPE),
            _ => NONE_TYPE,
        };
        let numeric = unit != WORD_TYPE && (unit == DIST_TYPE || unit == NONE_TYPE);
        Some(if numeric { value } else { 0.0 })
    }

    /// 一个名字在宿主上读成数组，1 起下标。
    ///
    /// `PARA` 与 `DESP` 都是 `DOUBLE` 数组。下标越界给 `None`——`GATPAR` 越界是
    /// 223 号错，不是 0。
    fn indexed(&self, name: &str, index: i32) -> Option<f64> {
        let index = usize::try_from(index).ok()?.checked_sub(1)?;
        for host in self.hosts() {
            match host.attribute(name) {
                Ok(Some(DescriptorValue::RealArray(items))) => {
                    if let Some(value) = items.get(index) {
                        return Some(*value);
                    }
                }
                Ok(Some(DescriptorValue::IntArray(items))) => {
                    if let Some(value) = items.get(index) {
                        return Some(f64::from(*value));
                    }
                }
                _ => continue,
            }
        }
        None
    }

    /// Resolve the insulation `SCOM` selected by a design element's `ISPE`.
    ///
    /// Core3D's `sellib/SELIPC` registers the available selection answers and
    /// runs `SPSEAR`; `ANFIND` then compares each child record's inclusive
    /// `ANSW..MAXA` interval with a 0.001 tolerance.  The on-disk tree is:
    /// `SPEC -> SELE* -> SPCO -> CATR -> SCOM`.
    fn selected_insulation_component(
        &self,
        spec: &(dyn DesignHost<'d> + 'd),
    ) -> Result<Option<Box<dyn DesignHost<'d> + 'd>>, DbElementError> {
        let Some(mut cursor) = self.insulation_type_branch(spec)? else {
            return Ok(None);
        };

        for _ in 0..MAX_SELECTION_DEPTH {
            match readable_noun(cursor.as_ref())?.as_str() {
                "SPCO" => {
                    let Some(target) = cursor.reference("CATR")? else {
                        return Ok(None);
                    };
                    return Ok(cursor.host_for(target));
                }
                "SELE" => {
                    let Some(next) = self.select_range_child(cursor.as_ref())? else {
                        return Ok(None);
                    };
                    cursor = next;
                }
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    /// `ISPE` specs identify their top-level usage with textual `TANS=INSU`.
    /// Ignore `TEXT` documentation members.  A unique non-text child is the
    /// Core-compatible fallback for older specs without that label.
    fn insulation_type_branch(
        &self,
        spec: &(dyn DesignHost<'d> + 'd),
    ) -> Result<Option<Box<dyn DesignHost<'d> + 'd>>, DbElementError> {
        let mut candidates = Vec::new();
        for child in spec.members()? {
            let Some(host) = spec.host_for(child) else {
                continue;
            };
            if readable_noun(host.as_ref())? == "TEXT" {
                continue;
            }
            if word_or_text(host.as_ref(), "TANS").as_deref() == Some("INSU") {
                return Ok(Some(host));
            }
            candidates.push(host);
        }
        Ok((candidates.len() == 1).then(|| candidates.remove(0)))
    }

    fn select_range_child(
        &self,
        selection: &(dyn DesignHost<'d> + 'd),
    ) -> Result<Option<Box<dyn DesignHost<'d> + 'd>>, DbElementError> {
        let Some(question) = word_or_text(selection, "QUES") else {
            return Ok(None);
        };
        let answers = self.selection_answers(&question)?;
        if answers.is_empty() {
            return Ok(None);
        }

        for child in selection.members()? {
            let Some(host) = selection.host_for(child) else {
                continue;
            };
            if readable_noun(host.as_ref())? == "TEXT" {
                continue;
            }
            if word_or_text(host.as_ref(), "TANS").as_deref() == Some("ANY") {
                return Ok(Some(host));
            }
            let Some(minimum) = stored_real(host.as_ref(), "ANSW")? else {
                continue;
            };
            let maximum = stored_real(host.as_ref(), "MAXA")?.unwrap_or(minimum);
            if answers
                .iter()
                .any(|answer| selection_range_contains(minimum, maximum, *answer))
            {
                return Ok(Some(host));
            }
        }
        Ok(None)
    }

    /// Selection questions are answered by the design element and then its
    /// owner chain.  Core's unqualified PBOR path tries every registered bore;
    /// route containers expose those as HBOR/TBOR, so retain both candidates
    /// rather than guessing which end the catalogue author meant.
    fn selection_answers(&self, question: &str) -> Result<Vec<f64>, DbElementError> {
        let Some(root) = self.design.as_ref() else {
            return Ok(Vec::new());
        };
        let Some(mut cursor) = root.host_for(root.refno()) else {
            return Ok(Vec::new());
        };
        let names: &[&str] = if question == "PBOR" {
            &["PBOR", "HBOR", "TBOR"]
        } else {
            &[question]
        };
        let mut answers = Vec::new();
        for _ in 0..MAX_SELECTION_DEPTH {
            for name in names {
                if !cursor.has_attribute(name)? {
                    continue;
                }
                if let Some(value) = cursor.number(name, self)?.value() {
                    if value.is_finite()
                        && !answers
                            .iter()
                            .any(|seen: &f64| seen.to_bits() == value.to_bits())
                    {
                        answers.push(value);
                    }
                }
            }
            let Some(owner) = cursor.owner()? else {
                break;
            };
            let Some(next) = cursor.host_for(owner) else {
                break;
            };
            cursor = next;
        }
        Ok(answers)
    }

    /// `ATTRIB RPRO <键>`：在目录件的设计表里按名字查一个量。
    ///
    /// 先查零件表 `PTDTRE`，再查共用表 `DTRE`。同一键两边都有时零件表赢。
    /// 表是 `DTSE`，逐个 `DATA` 成员比 `DKEY`。命中的那行由 `PURP`
    /// 决定值从哪来，见 [`purpose`]。查不到、`PURP` 不认识、或值那一头是 unset
    /// 都返回 `None`——这张表本身就是「这个键的值在哪」的说明书，说明书没写的
    /// 地方不该由这里替它写。
    fn design_property(&self, key: &str) -> Option<f64> {
        self.nested(|| {
            let catalogue = self.catalogue.as_ref()?;
            let row = design_table_row(catalogue, key)?;
            self.design_property_row(&row, key)
        })
    }

    /// `PTYP DIST` cannot be the degrees `DPEVAN` asks for. A missing row or
    /// any other `PTYP` (including `ANGL`) is not this rejection.
    fn design_param_unit_is_distance(&self, index: usize) -> bool {
        let Some(slot) = index.checked_sub(1) else {
            return false;
        };
        let Some(design) = self.design.as_ref() else {
            return false;
        };
        match design.attribute(DESIGN_PARAM_UNITS) {
            Ok(Some(DescriptorValue::RawWords(words) | DescriptorValue::WordArray(words))) => {
                words.get(slot).copied() == Some(DIST_TYPE)
            }
            Ok(Some(DescriptorValue::IntArray(words))) => {
                words.get(slot).map(|word| *word as u32) == Some(DIST_TYPE)
            }
            Ok(Some(DescriptorValue::Word { raw, .. })) => slot == 0 && raw == DIST_TYPE,
            _ => false,
        }
    }

    fn design_property_ptype_is_distance(&self, key: &str) -> bool {
        let Some(catalogue) = self.catalogue.as_ref() else {
            return false;
        };
        let Some(row) = design_table_row(catalogue, key) else {
            return false;
        };
        word_or_text(&row, "PTYP").as_deref() == Some("DIST")
    }

    /// 设计表里命中的那一行怎么读成数。
    ///
    /// **`PPRO` 写了公式就用它；它求不出，取 `DPRO`。** 这是 Core3D
    /// `desgetattlib/GATCPR`（`0x1001A448`，`getattlib_cat/CATPRE` 的 `RPRO` 支调它）的次序：
    ///
    /// ```text
    /// DGETIA(-PPRO)                    这一行有没有 PPRO 的公式词
    ///   有 → DGOTO(设计件)，EXEVRD 求
    ///        出错且错误码不是 208 → 回到这一行 DGETIA(-DPRO)，有就 EXEVRD 再求一遍
    ///   无 → DGETIA(-DPRO)，EXEVRD 求
    /// ```
    ///
    /// `GATCPR` 调的是全量求值器 `EXEVRD`，**不经** `pplib/YPARUN` 的 `EXFAST` 快路。快路里
    /// 实例没有的参数读成 0 接着算（见 [`crate::record::catalogue_pml::evaluate_words`]）；
    /// 在这里那是错，于是轮到 `DPRO`。两处取证都落在这条上：
    ///
    /// - ams8000 桥架的 `CTLF` / `OUTA` / `OUTB` 行（`PPRO = ( ATTRIB DESP[n ] )`）：设计件
    ///   没存那一格 `DESP` 的，取同行的 `DPRO`（见 [`Self::row_default`]）。
    /// - 垫板 `/End_Pad_for_Angle_75x10` 挂在没有接梁（`CREF` 为空）的主关节上：`XOFF` /
    ///   `YOFF` 行 `PPRO = ( ATTRIB APAR[4 ] )` / `[5 ]`、`DPRO = ( 28.200001 )`，`MWID` 行
    ///   `PPRO = ( ( ATTRIB PARA[1 ] - ATTRIB APAR[1 ] ) * 0.5 )`、`DPRO = ( ATTRIB PARA[3 ] )`。
    ///   `APAR` 是连接对象的参数，这里没有；E3D 导出的垫板偏 (−28.2, +28.2)、边距 10，
    ///   三行都是 `DPRO` 的值。按快路把 `APAR[n]` 当 0 算出来的是偏 0、边距 37.5。
    ///
    /// 这一行的 `PPRO` 往往把 `PURP` + `NUMB` 指的东西直接写成公式：`RADI` 行是
    /// `PURP=DESP NUMB=1` 且 `PPRO = ( ATTRIB DESP[1 ] )`，键叫 `APAR` 的那一行是 `DATA` / `1`
    /// 且 `( ATTRIB PARA[1 ] )`。`PURP` 那条路（[`Self::design_property_source`]）只留给 `PPRO`
    /// **没有公式**的行（`HEIG` 行就是 `PURP=ATTR` 而 `PPRO` 空着），排在 `DPRO` 前面。
    /// `GATCPR` 里没有读 `PURP` 的地方——这一步是从样本归纳的，没有拿反编译核过。
    ///
    /// 没有对应分支的两处：`GATCPR` 先看这一行的 `RUSE`，不是 1 直接报 223；`PPRO` 求值的
    /// 错误码是 208 时不退 `DPRO`。前者在样例项目的回归语料里没有碰到过（走到的行 `RUSE`
    /// 都是 1），后者是哪种情形没有查明。
    fn design_property_row(&self, row: &DbElement, key: &str) -> Option<f64> {
        design_property_value(
            // `PPRO` 挂在这一行上，但要在**外层**环境里求：它写的 `PARA[1]` 是目录件
            // 的参数、`DESP[1]` 是设计构件的参数，都不是这一行自己的。
            self.row_formula(row, "PPRO"),
            || self.design_property_source(row, key),
            || self.row_default(row),
        )
    }

    /// `PURP` 指定的取值源。
    fn design_property_source(&self, row: &DbElement, key: &str) -> Option<f64> {
        match word_or_text(row, "PURP")?.as_str() {
            purpose::CATALOGUE_PARAM => self.param(whole_number(row, "NUMB")?),
            purpose::DESIGN_PARAM => self.design_parameter(whole_number(row, "NUMB")?),
            // `NUMB` 在这一类行上也有值（`HEIG` 行是 1），但它不是下标——`HEIG`
            // 在 `FTUB` 的属性表里排第 17 位。当排序用，取值只认名字。
            purpose::DESIGN_ATTRIBUTE => {
                let design = self.design.as_deref()?;
                self.nested(|| match design.number(key, self) {
                    Ok(number) => number.value(),
                    Err(_) => None,
                })
            }
            // 这一类行通常由 `PPRO` 定义，走不到这里。唯一已由真实
            // E3D/RVM 对拍钉住的空槽是 FTUB 的 TLEN：目录 BOARD 的
            // `PXLE := ATTRIB RPRO TLEN` 求得 1500，实例 HEIG 同为 1500。
            // Core 将它作为 FTUB 的派生 true length；这个映射必须同时受 noun
            // 和 key 约束，不能把所有 EXPR 空槽都猜成某个同名或邻近属性。
            purpose::EXPRESSION => self.ftub_true_length(key),
            _ => None,
        }
    }

    /// 行上的一个公式属性（`PPRO` / `DPRO`），在**外层**环境里用全量求值器求
    /// （`GATCPR` 对两者调的都是 `EXEVRD`，见 [`Self::design_property_row`]）。
    fn row_formula(&self, row: &DbElement, name: &str) -> RowFormula {
        self.nested(|| {
            Some(match row.get_number_full(name, self) {
                Ok(AttributeNumber::Stored(value) | AttributeNumber::Evaluated { value, .. }) => {
                    RowFormula::Value(value)
                }
                Ok(AttributeNumber::Unresolved { .. }) => RowFormula::Failed,
                Ok(AttributeNumber::Unset | AttributeNumber::NotNumeric) | Err(_) => {
                    RowFormula::Absent
                }
            })
        })
        // 深度闸关上了：这一格答不上。
        .unwrap_or(RowFormula::Failed)
    }

    /// `DPRO`：这一行的默认值，`PPRO` 的公式求不出、或 `PPRO` 没有公式而 `PURP` 指的
    /// 地方答不上时才用。
    ///
    /// 这一列不是猜的，是目录作者**专为「这台实例没给这个源」写的**。2026-08-31
    /// 在 ams8000 上把 PTCA 的 `PX`/`PY`/`PZ` 纳入普查后量出来的分界线严丝合缝：
    /// `CTLF` 行声明 `( ATTRIB DESP[6 ] )` 而 `DPRO=( 0 )`，7529 条引用里凡设计件
    /// `DESP` 长度 ≥ 6 的全求出、长度 0/3/5 的全卡住；`OUTA`/`OUTB`（声明
    /// `DESP[4]`/`DESP[5]`，`DPRO=( 1 )`，正负号旗）在长度 5/6 与 0/3 之间同样
    /// 一刀切。默认值本身可以是公式——`LENL`/`LENR` 行的
    /// `DPRO=( ATTRIB RPRO YA / 2 )` 还会再提 `RPRO`——所以与 `PPRO` 同一条求值
    /// 路、同一个深度闸。`DPRO` 自己也空或答不上，照旧 `None`。
    ///
    /// `DPRO` 只在 **RPRO DATA 行**上有发言权，不改变普通目录表达式的数值空槽语义。
    /// 2026-09-06 的原生 E3D RVM/ATT 对拍显示，ams7999 `/1RCV071VP` 未存的
    /// `DESP[1]/[2]` 在 PTRE 中按 0 求值（那条公式直接写 `ATTRIB DESP[1 ]`，走
    /// `YPARUN` 的快路），而不是取同行的 230/184；而 AMS 8000 桥架的 OUTA/OUTB 经
    /// `ATTRIB RPRO` 取值，必须回落到 DPRO=1。
    fn row_default(&self, row: &DbElement) -> Option<f64> {
        match self.row_formula(row, "DPRO") {
            RowFormula::Value(value) => Some(value),
            RowFormula::Absent | RowFormula::Failed => None,
        }
    }

    /// Core/E3D 的 FTUB 派生设计量 `RPRO TLEN`。
    ///
    /// 证据边界刻意很窄：只认设计实例 FTUB 的 TLEN，并读取该实例的 HEIG；
    /// 其它 noun、其它 EXPR 空槽继续返回 `None`。
    ///
    /// # 这个顶法是对的，1294 条独立对账
    ///
    /// 立这条时只有一个样本（目录 BOARD 的 `PXLE := ATTRIB RPRO TLEN` 求得 1500、
    /// 实例 `HEIG` 同为 1500），而另一种读法（把空槽当 `DPRO = (0)`）在几何上是
    /// **相反**的结论：元件零长、整段都是管身。两者只能靠真库分。
    ///
    /// 2026-08-31 用 `e3d-model/examples/tube_axis_check` 在 ams8000 上分开了。
    /// `FTUB` 的离开点整条来自这里顶出来的 `TLEN`，而它下一站的到达点来自**另一个
    /// 构件自己的 `POS` 加那个构件自己的目录 P 点**——两个毫不相干的来源。
    /// 1472 条以 `FTUB` 离开端起头的槽位里，**1294 条（87.9%）两端重合在 0.051mm
    /// 以内**。若 `TLEN` 该读成 0，这些离开点会全部退回到到达点上，零长比例是 0%。
    ///
    /// 对照组更能说明问题：`BEND`（走 `RPRO RADI`，不经这条分支）94.4%、
    /// `ELBO` 96.8%。`FTUB` 与它们同一个量级，说明 `TLEN` 没有把它往下拽——
    /// 剩下那 12% 的间隙是模型自己的几何，各 noun 都有，不是这条读法的锅。
    fn ftub_true_length(&self, key: &str) -> Option<f64> {
        if key != "TLEN" {
            return None;
        }
        let design = self.design.as_ref()?;
        if design.noun_name().as_deref() != Some("FTUB") {
            return None;
        }
        self.nested(|| match design.number("HEIG", self) {
            Ok(number) => number.value(),
            Err(_) => None,
        })
    }

    /// `ATTRIB <ref> <name>`：跟着引用跳一步，在目标身上读第二个名字。
    ///
    /// 目标自己成为新的设计侧宿主，目录件跟着走——跳过去读到的公式仍可能提
    /// `PARA[i]`，那还是原来那个目录件的。
    fn through_reference(&self, reference: &str, name: &str) -> Option<f64> {
        self.nested(|| {
            for host in self.hosts() {
                let Ok(Some(target)) = host.reference(reference) else {
                    continue;
                };
                let Some(next) = host.host_for(target) else {
                    continue;
                };
                let env = DesignHostParamEnv::with_design_host(Some(next), self.catalogue.clone());
                match env.design.as_deref()?.number(name, &env) {
                    Ok(AttributeNumber::Stored(value)) => return Some(value),
                    Ok(AttributeNumber::Evaluated { value, .. }) => return Some(value),
                    _ => continue,
                }
            }
            None
        })
    }

    /// `OPAR` / `ODES` / `APAR` / `ADES` 问的是**另一个元素**的参数，不是实例自己的。
    ///
    /// 照 Core3D `getattlib_des/DESPRE@0x10031CE0` 的 886911 / 909186 / 886897 / 909172 支：
    ///
    /// - `APAR` / `ADES`：设计件的 `CREF`（连接对象）。
    /// - `OPAR` / `ODES`：属主截面。设计件是 FIXING、它的属主是 `ENDATU` 时取那只 ENDATU 的
    ///   `OWNREF`；其余走 `desgetattlib/GTOREF@0x10018BC0` 的表——FIXING 沿 owner 链爬到
    ///   `GENSEC`，`SJOI` / `SCOJ` / `CMFI` / `FITT` / `SBFI` / `SNOD` 爬到 `SCTN`，`SUBJ` 取
    ///   `OWNER`；表外的 noun 没有属主截面。爬不到时，给宿主开孔的求值改问交进来的宿主
    ///   （[`Self::with_host_section`]）。
    ///
    /// 语料：aps250110 柱底板 SFIT `/F1_SQR_PFI_6H_003` 的负体 NSBO 写
    /// `PXLE = ( ATTRIB OPAR[2 ] )`、`PZLE = ( ATTRIB OPAR[1 ] )`，FIXING 挂在柱 GENSEC 的
    /// JLDATU → PLDATU 下；柱是 `/BS-UC305x305x137`，E3D TTY RVM 里那块 30 mm 刀正好切掉
    /// 柱底 309.2 × 320.5（型材 PARA[2] × PARA[1]）的整个截面。
    fn related_element(&self, array: ParamArray) -> Option<Box<dyn DesignHost<'d> + 'd>> {
        let design = self.design.as_deref()?;
        let target = match array {
            ParamArray::APar | ParamArray::ADes => design.reference("CREF").ok().flatten(),
            ParamArray::OPar | ParamArray::ODes => {
                let Some(section) = owning_section(design) else {
                    // 交进来的宿主是调用方手上的句柄，不经设计侧去换。
                    return self
                        .host_section
                        .clone()
                        .map(|host| Box::new(host) as Box<dyn DesignHost<'d> + 'd>);
                };
                Some(section)
            }
            ParamArray::Para | ParamArray::Desp | ParamArray::IPar => None,
        }?;
        design.host_for(target)
    }

    /// See [`PANEL_LOOP_HEIGHT`].
    ///
    /// 找不到面板、面板名下没有环，都是答不上（`DESPRE` 报 201）。环的 `HEIG` 没存也按答不上
    /// 算：`DESPRE` 在那里不看 `DGETR` 的错，交出去的是什么没有取证，不拿 0 顶。
    fn panel_loop_height(&self) -> Option<f64> {
        let panel = nearest_of_types(self.design.as_deref()?, &PANEL_HARD_NOUNS)?;
        let ring = panel
            .members()
            .ok()?
            .into_iter()
            .filter_map(|member| panel.host_for(member))
            .find(|member| member.noun_name().as_deref() == Some(PANEL_LOOP))?;
        stored_real(ring.as_ref(), "HEIG").ok().flatten()
    }

    /// 管的外径：[`Self::tube_component`] 落到的目录件的 `PARA[2]`。取不到是 `None`——
    /// `ATTRIB POD` 那一格拿什么顶，见 [`Self::outside_diameter_answer`]。
    ///
    /// 只有测试调用它。**不要给它加测试条件属性**（那个属性写出来会在这条注释之前形成
    /// 一个截断点）：读取集合的扫描器按「文件里第一次出现那个测试条件属性」截断
    /// （`output/gen_read_set.py` 与 `model_impact` 的护栏逐字照抄这条规则），一旦在
    /// 生产代码中间出现，文件后半截的读点（`CMPR`、`DKEY`）会被当成测试代码整段跳掉，
    /// 护栏随即报「名字变了」。要压制未使用告警请用 `cfg_attr` 那类不改变截断语义的写法。
    #[cfg_attr(not(test), allow(dead_code))]
    fn pipe_outside_diameter(&self) -> Option<f64> {
        self.tube_outside_diameter(self.design.as_deref()?)
            .ok()
            .map(|trace| trace.value)
    }

    /// `POD` 这一格现在怎么答——诊断用，不记账（记账的是表达式真问到的那一次，见
    /// [`Self::pipe_outside_diameter_miss`]）。
    ///
    /// 管取到了，给走的哪条链、落到哪个目录件、取的数；没取到，给断在哪一步、拿什么顶的。
    /// 设计件都没有时回 `None`——那是「不在实例上下文里」，不是「`POD` 取不到」。
    pub fn pipe_outside_diameter_diagnostic(&self) -> Option<PipeOutsideDiameterAnswer> {
        let design = self.design.as_deref()?;
        Some(match self.tube_outside_diameter(design) {
            Ok(trace) => PipeOutsideDiameterAnswer::Tube(trace),
            Err(broke_at) => PipeOutsideDiameterAnswer::Missed(self.stand_in(design, broke_at)),
        })
    }

    /// 这只件的表达式问过 `POD`、管却没取到时留下的那一笔：断在哪一步，拿什么顶的。
    ///
    /// 没问过、或者问到了，都是 `None`。同一只件问多少次都是同一个答案，只留一笔。
    pub fn pipe_outside_diameter_miss(&self) -> Option<PipeOutsideDiameterMiss> {
        self.outside_diameter_miss.borrow().clone()
    }

    /// `ATTRIB POD` 答的数（见 [`PIPE_OUTSIDE_DIAMETER`]）。管没取到就记一笔。
    fn outside_diameter_answer(&self) -> f64 {
        let Some(design) = self.design.as_deref() else {
            return 0.0;
        };
        match self.tube_outside_diameter(design) {
            Ok(trace) => trace.value,
            Err(broke_at) => {
                let miss = self.stand_in(design, broke_at);
                let value = miss.value;
                self.outside_diameter_miss.replace(Some(miss));
                value
            }
        }
    }

    /// 管没取到时拿什么顶：支撑件是离开 P 点的口径，别的是 0。
    ///
    /// 支撑件的离开点口径也答不上（没有 `LEAV`、目录件的点集里没有这只点、`PBOR` 求不出）时照旧
    /// 是 0：`GTPBOR` 在那里报错、`POD` 整格没有值，表达式怎么收场没有样本，不改原来的做法。
    fn stand_in(
        &self,
        design: &(dyn DesignHost<'_> + '_),
        broke_at: PipeOutsideDiameterBreak,
    ) -> PipeOutsideDiameterMiss {
        let leave_bore = (design.noun_name().as_deref() == Some(SUPPORT_ANCILLARY))
            .then(|| self.leave_point_bore(design))
            .flatten();
        match leave_bore {
            Some((point, bore)) => PipeOutsideDiameterMiss {
                broke_at,
                stand_in: PipeOutsideDiameterStandIn::LeaveBore { point },
                value: bore,
            },
            None => PipeOutsideDiameterMiss {
                broke_at,
                stand_in: PipeOutsideDiameterStandIn::Zero,
                value: 0.0,
            },
        }
    }

    /// 设计件离开 P 点的编号与口径：目录件点集里 `NUMB` 等于设计件 `LEAV` 的那只点的 `PBOR`，
    /// 在这只件的环境里求（`pplib/XSPPOI` → `SAPPOI`）。
    fn leave_point_bore(&self, design: &(dyn DesignHost<'_> + '_)) -> Option<(u32, f64)> {
        let number = whole_number(design, LEAVE_POINT)
            .and_then(|number| u32::try_from(number).ok())
            .filter(|number| *number > 0)?;
        let points = self
            .catalogue
            .as_ref()?
            .get_element(POINT_SET_REFERENCE)
            .ok()??;
        let point = points.members().ok()?.into_iter().find(|point| {
            whole_number(point, POINT_NUMBER).and_then(|found| u32::try_from(found).ok())
                == Some(number)
        })?;
        let bore = self.nested(|| point.get_number(POINT_BORE, self).ok()?.value())?;
        Some((number, bore))
    }

    /// 管的目录件与它的 `PARA[2]`，或者断在哪一步。
    fn tube_outside_diameter(
        &self,
        design: &(dyn DesignHost<'d> + 'd),
    ) -> Result<PipeOutsideDiameterTrace, PipeOutsideDiameterBreak> {
        let trace = self.tube_component(design)?;
        let component = trace.component.refno();
        let raw = real_array(trace.component.as_ref(), CATALOGUE_PARAM_ARRAY)
            .and_then(|items| items.get(1).copied());
        match raw {
            None => Err(PipeOutsideDiameterBreak::NoSecondParameter { component }),
            Some(raw) if !plausible_pipe_outside_diameter(raw) => {
                Err(PipeOutsideDiameterBreak::Implausible { component, raw })
            }
            Some(value) => Ok(PipeOutsideDiameterTrace {
                source: trace.source,
                via: trace.via,
                component,
                value,
            }),
        }
    }

    /// 设计件 → 管的目录件：`LSTU` 优先，`COMPRE` 回退；`COMPRE` 那一跳再按
    /// **形态 A（`LSTU`）→ 形态 B（`HSTU`）** 的顺序试。每一处接不上各有一个
    /// [`PipeOutsideDiameterBreak`]。
    ///
    /// `LSTU` 必须排在最前：形态 A 已经靠它修好的那批设计件，`COMPRE` 目标上也可能
    /// 同时挂着 `HSTU`，先试 `HSTU` 会换掉已通过的取值。两形态的链路见
    /// [`COMPONENT_REFERENCE`]。
    ///
    /// 设计件自己的 `LSTU` 走不到目录件时还要看 `COMPRE`；两头都没接上，报的是先断的那一处
    /// （`LSTU` 那条链），「什么引用都没有」只留给两格都没有的件。
    fn tube_component(
        &self,
        design: &(dyn DesignHost<'d> + 'd),
    ) -> Result<ComponentTrace<'d>, PipeOutsideDiameterBreak> {
        let own = match spec_reference(design, "LSTU") {
            Some(spec) => match walk_to_component(design, spec) {
                Some(component) => {
                    return Ok(ComponentTrace {
                        source: "LSTU",
                        via: "LSTU",
                        component,
                    });
                }
                None => Some(PipeOutsideDiameterBreak::ChainBroken {
                    holder: design.refno(),
                    attribute: "LSTU",
                    spec,
                }),
            },
            None => None,
        };
        let target_ref = match design.reference(COMPONENT_REFERENCE) {
            Ok(Some(target)) => target,
            Ok(None) => return Err(own.unwrap_or(PipeOutsideDiameterBreak::ReferenceNull)),
            Err(_) => return Err(own.unwrap_or(PipeOutsideDiameterBreak::NoReference)),
        };
        // 形态 A：目标元素自己有 `LSTU`（`ELBO` 这类）；形态 B：目标是没有 `LSTU` 的 `BRAN`，
        // 外径挂在 `HSTU` 上。
        //
        // 宿主换不到目标身上（状态只读一本库，目标在别的库里；或者目标悬空）时两种形态都无从试，
        // 断在哪一种由下面那一问来分。
        let target = design.host_for(target_ref);
        let mut broken = None;
        if let Some(target) = target.as_deref() {
            for attribute in ["LSTU", "HSTU"] {
                let Some(spec) = spec_reference(target, attribute) else {
                    continue;
                };
                match walk_to_component(target, spec) {
                    Some(component) => {
                        return Ok(ComponentTrace {
                            source: COMPONENT_REFERENCE,
                            via: attribute,
                            component,
                        });
                    }
                    None => {
                        broken.get_or_insert(PipeOutsideDiameterBreak::ChainBroken {
                            holder: target_ref,
                            attribute,
                            spec,
                        });
                    }
                }
            }
        }
        // 两格都没接上，才问目标还在不在：接上了的不多读这一次索引。
        Err(match design.element_exists(target_ref) {
            Ok(true) => broken.unwrap_or_else(|| PipeOutsideDiameterBreak::TargetHasNoTube {
                target: target_ref,
                noun: target
                    .as_deref()
                    .and_then(|target| target.noun_name())
                    .unwrap_or_default(),
            }),
            Ok(false) => PipeOutsideDiameterBreak::ReferenceDangling { target: target_ref },
            Err(_) => PipeOutsideDiameterBreak::ReferenceOutOfSession { target: target_ref },
        })
    }

    /// [`Self::related_element`] 那个元素的参数数组：`*PAR` 取 `PARA`，`*DES` 取 `DESP`。
    ///
    /// DESPRE 对它调 `GATRAR` / `GATPAR`——与 `PARAM n` 同一口实例参数：`PARA` 在设计件上
    /// 没有，就是它目录件的 `PARA`（`GATGOC` 那条 `SPRE → [SPCO → CATR]*`）。
    fn related_parameters(&self, array: ParamArray) -> Option<Vec<f64>> {
        let target = self.related_element(array)?;
        let target: &(dyn DesignHost<'d> + 'd) = &*target;
        match array {
            ParamArray::APar | ParamArray::OPar => {
                if let Some(items) = real_array(target, CATALOGUE_PARAM_ARRAY) {
                    return Some(items);
                }
                real_array(&*component_of(target)?, CATALOGUE_PARAM_ARRAY)
            }
            ParamArray::ADes | ParamArray::ODes => real_array(target, ParamArray::Desp.attribute()),
            ParamArray::Para | ParamArray::Desp | ParamArray::IPar => None,
        }
    }
}

/// `OPAR` 的属主截面（见 [`DbElementParamEnv::related_element`]）。
fn owning_section<'d>(design: &(dyn DesignHost<'d> + 'd)) -> Option<RefNo> {
    let noun = design.noun_name()?;
    if noun == "FIXING" {
        let owner = design.owner().ok()??;
        let owner = design.host_for(owner)?;
        if owner.noun_name()?.as_str() == "ENDATU" {
            return owner.reference("OWNREF").ok().flatten();
        }
    }
    let target = match noun.as_str() {
        "FIXING" => "GENSEC",
        "SJOI" | "SCOJ" | "CMFI" | "FITT" | "SBFI" | "SNOD" => "SCTN",
        "SUBJ" => return design.owner().ok().flatten(),
        _ => return None,
    };
    owner_of_type(design, target)
}

/// 沿属主链往上，第一只 `noun` 类型的属主（不含元素自己）。
fn owner_of_type<'d>(element: &(dyn DesignHost<'d> + 'd), noun: &str) -> Option<RefNo> {
    let mut cursor = element
        .owner()
        .ok()
        .flatten()
        .and_then(|refno| element.host_for(refno));
    for _ in 0..MAX_OWNER_CLIMB {
        let current = cursor?;
        if current.noun_name()?.as_str() == noun {
            return Some(current.refno());
        }
        cursor = current
            .owner()
            .ok()
            .flatten()
            .and_then(|refno| current.host_for(refno));
    }
    None
}

/// 元素自己、或者沿属主链往上，第一只 noun 在 `nouns` 里的——`CLIMB` 的次序：先比当前元素，
/// 再往属主走（见 [`PANEL_LOOP_HEIGHT`]）。`CLIMB` 在要找的类型不可能是当前类型的祖先时提前
/// 报错，这里一直爬到顶：库合乎 schema 时两者找到的是同一只，找不到时都是答不上。
fn nearest_of_types<'d>(
    element: &(dyn DesignHost<'d> + 'd),
    nouns: &[&str],
) -> Option<Box<dyn DesignHost<'d> + 'd>> {
    let mut current = element.host_for(element.refno())?;
    for _ in 0..=MAX_OWNER_CLIMB {
        if nouns.contains(&current.noun_name()?.as_str()) {
            return Some(current);
        }
        let owner = current.owner().ok()??;
        current = current.host_for(owner)?;
    }
    None
}

/// 设计件的目录件：`catdblib/GATGOC@0x1035CFB0` 从 `SPRE` 起跳，落在 `SPCO` / `GPART` /
/// `PRTELE` 上跟 `CATR`，落在 `TABITE` 上跟 `PRTREF`，落在别的 noun 上就是它。
fn component_of<'d>(design: &(dyn DesignHost<'d> + 'd)) -> Option<Box<dyn DesignHost<'d> + 'd>> {
    walk_to_component(design, spec_reference(design, "SPRE")?)
}

/// 元素上一格规格引用指着的元素；模板里没有这一格、读不出、是空引用都是 `None`。
fn spec_reference(element: &(dyn DesignHost<'_> + '_), name: &str) -> Option<RefNo> {
    element.reference(name).ok()?
}

/// 从规格引用 `spec` 落到的那个元素起，一路走到目录件。每一步都经 `from` 那一侧的宿主去换，
/// 换不到就是链断了。
///
/// noun 用的是库里的名字，最长六个字：表项是 `TABITE`（E3D 里打出来的全称是 `TABITEM`）。这一臂原来写的是
/// 全称，从没命中过——链走到表项就停在表项上，把它当成了目录件。
fn walk_to_component<'d>(
    from: &(dyn DesignHost<'d> + 'd),
    spec: RefNo,
) -> Option<Box<dyn DesignHost<'d> + 'd>> {
    let mut cursor = from.host_for(spec)?;
    for _ in 0..MAX_COMPONENT_HOPS {
        let via = match cursor.noun_name()?.as_str() {
            "SPCO" | "GPART" | "PRTELE" => "CATR",
            "TABITE" => "PRTREF",
            _ => return Some(cursor),
        };
        let next = cursor.reference(via).ok().flatten()?;
        cursor = cursor.host_for(next)?;
    }
    None
}

/// `POD` 的一个候选值是否像一根管子的外径（见 [`MAX_PIPE_OUTSIDE_DIAMETER`]）。
fn plausible_pipe_outside_diameter(value: f64) -> bool {
    value.is_finite() && value > 0.0 && value < MAX_PIPE_OUTSIDE_DIAMETER
}

/// [`DbElementParamEnv::tube_component`] 的结果：走的是哪一格、哪条属性、
/// 落到了哪个目录件。
///
/// `source` 与 `via` 分开记，是因为 `COMPRE` 那一跳有**两种形态**：形态 A 在目标
/// 元素自己的 `LSTU` 上接住（`source = "COMPRE"`、`via = "LSTU"`），形态 B 在目标的
/// `HSTU` 上接住（`source = "COMPRE"`、`via = "HSTU"`）。设计件自己就有 `LSTU` 时
/// `source = via = "LSTU"`。只用一个字段会把「形态 A 与形态 B」压成一档，诊断时
/// 分不出外径是从哪条属性读来的。
struct ComponentTrace<'d> {
    /// `"LSTU"` 或 `COMPONENT_REFERENCE`：设计件的哪一格接上的目录件。
    source: &'static str,
    /// `"LSTU"` 或 `"HSTU"`：真正落地的入口属性。见 [`COMPONENT_REFERENCE`]。
    via: &'static str,
    /// 目录件。
    component: Box<dyn DesignHost<'d> + 'd>,
}

/// 管的外径取到了：走的哪条链、落到哪个目录件、取的数。
///
/// 槽位是目录件的 `PARA[2]`：`pplib/CGETOD`（`0x103BF7AC`）与 `PPOD` 的支撑件那一支问的都是
/// `GATREA(…, TUBI, PARA, 2, 2)`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PipeOutsideDiameterTrace {
    /// `LSTU` 或 `COMPRE`：设计件的哪一格接上的目录件。
    pub source: &'static str,
    /// `LSTU` 或 `HSTU`：`COMPRE` 那一跳真正走的入口属性。设计件自己有 `LSTU` 时
    /// 与 `source` 同为 `"LSTU"`；`COMPRE` 的形态 A / 形态 B 靠它区分。
    pub via: &'static str,
    /// 目录件的 RefNo（`PARA` 是从它身上读的）。
    pub component: RefNo,
    /// 目录件的 `PARA[2]`，也就是 `POD` 答的数。
    pub value: f64,
}

/// 管的外径没取到时，链断在哪一步。
///
/// 每一种在 `POD` 的取值上都只是「没有」，原因却不同：有的 E3D 自己也取不到，有的是这里少接了
/// 一条链。分开记，结果上才看得出来。
#[derive(Debug, Clone, PartialEq)]
pub enum PipeOutsideDiameterBreak {
    /// 设计件上一格可走的引用都没有：没有 `LSTU`（或是空的），模板里也没有 `COMPRE`。
    NoReference,
    /// `COMPRE` 是空引用。
    ReferenceNull,
    /// `COMPRE` 指着的元素不在它那本库的索引里（悬空：被删了）。
    ReferenceDangling { target: RefNo },
    /// `COMPRE` 指着的元素所在的库读不了（不在这次打开的库里）。
    ReferenceOutOfSession { target: RefNo },
    /// `COMPRE` 的目标在，但它既没有 `LSTU` 也没有 `HSTU`（电缆桥架托盘就是）。
    TargetHasNoTube { target: RefNo, noun: String },
    /// 规格引用有，顺着它却走不到目录件（目录件在没打开的库里、`SPCO` 没有 `CATR` …）。
    /// `holder` 是带这格引用的元素：设计件自己，或 `COMPRE` 的目标。
    ChainBroken {
        holder: RefNo,
        attribute: &'static str,
        spec: RefNo,
    },
    /// 走到了目录件，它没有 `PARA[2]`。
    NoSecondParameter { component: RefNo },
    /// 目录件的 `PARA[2]` 不像外径：不大于 0，或不小于 `MAX_PIPE_OUTSIDE_DIAMETER`。
    Implausible { component: RefNo, raw: f64 },
}

/// 管的外径没取到时，`POD` 拿什么顶（见 `PIPE_OUTSIDE_DIAMETER`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipeOutsideDiameterStandIn {
    /// 按 0。
    Zero,
    /// 支撑件：设计件离开 P 点（这个编号）的口径。
    LeaveBore { point: u32 },
}

/// 管的外径没取到的一笔：断在哪一步、拿什么顶的、顶上去的数。
#[derive(Debug, Clone, PartialEq)]
pub struct PipeOutsideDiameterMiss {
    pub broke_at: PipeOutsideDiameterBreak,
    pub stand_in: PipeOutsideDiameterStandIn,
    /// `POD` 最后答的数。
    pub value: f64,
}

impl std::fmt::Display for PipeOutsideDiameterBreak {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoReference => write!(f, "设计件没有 LSTU，也没有 COMPRE"),
            Self::ReferenceNull => write!(f, "COMPRE 为空"),
            Self::ReferenceDangling { target } => {
                write!(f, "COMPRE 指着的 {target} 不存在（悬空）")
            }
            Self::ReferenceOutOfSession { target } => {
                write!(f, "COMPRE 指着的 {target} 所在的库没打开")
            }
            Self::TargetHasNoTube { target, noun } => {
                write!(f, "COMPRE 的目标 {target}（{noun}）没有 LSTU 也没有 HSTU")
            }
            Self::ChainBroken {
                holder,
                attribute,
                spec,
            } => write!(f, "{holder} 的 {attribute} {spec} 走不到目录件"),
            Self::NoSecondParameter { component } => {
                write!(f, "目录件 {component} 没有 PARA[2]")
            }
            Self::Implausible { component, raw } => {
                write!(f, "目录件 {component} 的 PARA[2] = {raw} 不像外径")
            }
        }
    }
}

/// 报告里的那一句：断在哪一步，拿什么顶的。
impl std::fmt::Display for PipeOutsideDiameterMiss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "管外径（POD）没取到：{}；", self.broke_at)?;
        match self.stand_in {
            PipeOutsideDiameterStandIn::Zero => write!(f, "按 0 求值"),
            PipeOutsideDiameterStandIn::LeaveBore { point } => {
                write!(f, "取离开点 P{point} 的口径 {}", self.value)
            }
        }
    }
}

/// [`DbElementParamEnv::pipe_outside_diameter_diagnostic`] 的结果。
#[derive(Debug, Clone, PartialEq)]
pub enum PipeOutsideDiameterAnswer {
    /// 管取到了。
    Tube(PipeOutsideDiameterTrace),
    /// 管没取到。
    Missed(PipeOutsideDiameterMiss),
}

/// 一个实数数组属性（整数数组按值转）。
fn real_array(element: &(dyn DesignHost<'_> + '_), name: &str) -> Option<Vec<f64>> {
    match element.attribute(name) {
        Ok(Some(DescriptorValue::RealArray(items))) => Some(items),
        Ok(Some(DescriptorValue::IntArray(items))) => {
            Some(items.into_iter().map(f64::from).collect())
        }
        _ => None,
    }
}

/// PML 写法 `ATTRIB OPAR[n]` 这四个名字各对应哪个元组波段。
fn related_array(name: &str) -> Option<ParamArray> {
    match name {
        OWNER_PARAMS => Some(ParamArray::OPar),
        OWNER_DESIGN_PARAMS => Some(ParamArray::ODes),
        ATTACHED_PARAMS => Some(ParamArray::APar),
        ATTACHED_DESIGN_PARAMS => Some(ParamArray::ADes),
        _ => None,
    }
}

/// 目录件上的特性量。
///
/// 本元素声明了这个属性，就在本元素上求。没有，就顺着 `CMPR` 到特性元素上求，
/// 求值环境里的目录件仍是本元素，所以公式里的 `ATTRIB RPRO` 读本元素的
/// `PTDTRE`，没有再读 `DTRE`。特性元素自己身上没有设计表。
impl DbElement {
    pub fn catalogue_property_number(&self, name: &str) -> Result<AttributeNumber, DbElementError> {
        let env = DbElementParamEnv::catalogue_only(self.clone());
        if self.has_attribute(name)? {
            return self.get_number(name, &env);
        }
        if self.has_attribute("CMPR")? {
            if let Some(property) = self.get_element("CMPR")? {
                return property.get_number(name, &env);
            }
        }
        self.get_number(name, &env)
    }
}

/// 设计表一行上的公式属性（`PPRO` / `DPRO`）求下来的三种结局。
#[derive(Debug, Clone, Copy, PartialEq)]
enum RowFormula {
    /// 这一格没有公式。
    Absent,
    /// 公式求出了数。
    Value(f64),
    /// 有公式，求不出。
    Failed,
}

/// `GATCPR` 的取值次序（见 [`DbElementParamEnv::design_property_row`]）：`PPRO` 求出了数就是它；
/// 有公式而求不出，直接取 `DPRO`；没有公式，先问 `PURP` 指的源，再取 `DPRO`。
fn design_property_value(
    stated: RowFormula,
    source: impl FnOnce() -> Option<f64>,
    default: impl FnOnce() -> Option<f64>,
) -> Option<f64> {
    match stated {
        RowFormula::Value(value) => Some(value),
        RowFormula::Failed => default(),
        RowFormula::Absent => source().or_else(default),
    }
}

/// 零件设计表优先于共用设计表。Core 的 `getPropertyRefFromCatalog` 沿
/// `PTDTRE` / `DTRE` 找 `DKEY`；同键时零件表覆盖共用表。
fn design_table_row(catalogue: &DbElement, key: &str) -> Option<DbElement> {
    for name in ["PTDTRE", "DTRE"] {
        let Some(table) = catalogue.get_element(name).ok().flatten() else {
            continue;
        };
        let Ok(rows) = table.members() else {
            continue;
        };
        for row in rows {
            if word_or_text(&row, "DKEY").as_deref() == Some(key) {
                return Some(row);
            }
        }
    }
    None
}

/// 元素的 noun。读不出是错，不是「不是要找的那一类」：保温选件链逐个成员问它，读不出的成员若被留作候选，
/// 链会停在它身上，`IPARAM` 就成了 0（见 `DbElementParamEnv::iparam` 的约定）。
fn readable_noun(element: &(dyn DesignHost<'_> + '_)) -> Result<String, DbElementError> {
    element.noun_name().ok_or_else(|| DbElementError::Parse {
        refno: element.refno(),
        detail: "noun 读不出".to_string(),
    })
}

/// Selection metadata mixes WORD questions (`QUES=TEMP` / `PTYP` / `PURP`)
/// with textual answers (`TANS=INSU`). Read either representation without
/// applying expression evaluation to catalogue control records.
fn word_or_text(element: &(dyn DesignHost<'_> + '_), name: &str) -> Option<String> {
    match element.attribute(name) {
        Ok(Some(DescriptorValue::Word {
            text: Some(value), ..
        })) => Some(value),
        Ok(Some(DescriptorValue::Text(value))) => Some(value),
        _ => None,
    }
}

fn stored_real(
    element: &(dyn DesignHost<'_> + '_),
    name: &str,
) -> Result<Option<f64>, DbElementError> {
    Ok(match element.attribute(name)? {
        Some(DescriptorValue::Real(value)) => Some(value),
        Some(DescriptorValue::Int(value)) => Some(f64::from(value)),
        _ => None,
    })
}

fn selection_range_contains(minimum: f64, maximum: f64, answer: f64) -> bool {
    answer >= minimum - SELECTION_RANGE_TOLERANCE && answer <= maximum + SELECTION_RANGE_TOLERANCE
}

/// 一个整数属性，不管它存成 word 还是 int。
fn whole_number(element: &(dyn DesignHost<'_> + '_), name: &str) -> Option<i32> {
    match element.attribute(name) {
        Ok(Some(DescriptorValue::Int(value))) => Some(value),
        Ok(Some(DescriptorValue::Word { raw, .. })) => i32::try_from(raw).ok(),
        _ => None,
    }
}

impl ParamEnv for DesignHostParamEnv<'_> {
    /// `PARAM n` —— 目录件的 `PARA[n]`，1 起。见模块头的取证。
    ///
    /// **下标越过 `PARA` 的长度是 0，不是「答不上」。** Core3D `pplib/DECARG`
    /// (`Core3D.dll` 0x103C12B8) 的 `PARAM` 波段（操作数 1..=50）用 `GATPAR` 取这一格，
    /// 只要它置了错号就把操作数当场折成 0 接着算：越界那号（223）额外发条消息，
    /// 「这一格没有」那号（202）连消息都不发，两条路的**值都是 0**——公式不作废，
    /// 图元也不丢。`IPARAM` 早就按同一个做法读（`exppdms/GTGETP`，见 [`Self::iparam`]）。
    ///
    /// SLYK 的 `/Y42X-16C-FBP/GMSE_001` 正落在这条上：`SDSH 16596/17611` 的 `PHEI`
    /// 写着 `PARAM 9`，而那只 SCOM 的 `PARA` 只有 8 格。E3D 求出 0，于是走 CRCATI
    /// 碟臂（`0x10345ACC` case 702883/908861）`PHEI = 0` 那一路，出的是
    /// `gm_CreateCylinder(PDIA/2, 1.0)` 的 1 mm 圆盘；80 根严尺子的基准里 116 只阀门
    /// 各有这么一条 `Cylinder r=50 h=1`，我们这里答 `None` 时整只 SDSH 连同那块几何
    /// 一起没了。
    ///
    /// 只折「`PARA` 读得出来、下标落在它之后」这一种。没有目录件、`PARA` 读不出来
    /// 仍是 `None`：那是问不到，不是问到了零个——模块头第一条说的就是这个分别。
    /// `ATTRIB PARA[i]` 那条 PML 路不在此列，它没有同样的取证。
    fn param(&self, n: i32) -> Option<f64> {
        let index = usize::try_from(n).ok()?.checked_sub(1)?;
        let catalogue = self.catalogue.as_ref()?;
        match catalogue.attribute("PARA") {
            Ok(Some(DescriptorValue::RealArray(items))) => {
                Some(items.get(index).copied().unwrap_or(0.0))
            }
            _ => None,
        }
    }

    /// 元组操作数各波段（Core3D `pplib/DECARG`）：`PARAM` 问目录件、`DESP` 问设计
    /// 构件、`IPARAM` 走保温选件；`APARAM`/`ADESP`/`OPARAM`/`ODESP` 问连接对象 / 属主截面
    /// （[`Self::related_element`]），越界与 `PARAM` 同样折成 0。
    ///
    /// `DESP` 越界也折成 0：元组形只有 `pplib/YPARUN` 的「四整数参数形」一条读法
    /// （Core3D `0x103C4BB4`），读不出就是整个属性值 0.0——没有 PML 形那条
    /// 快路 / 全量之分（见 `Self::design_parameter`）。没有设计构件仍是 `None`。
    fn parameter(&self, array: ParamArray, n: i32) -> Option<f64> {
        match array {
            ParamArray::Para => self.param(n),
            ParamArray::Desp => {
                self.design.as_ref()?;
                Some(self.stored_design_parameter(n).unwrap_or(0.0))
            }
            ParamArray::IPar => self.iparam(n),
            ParamArray::APar | ParamArray::ADes | ParamArray::OPar | ParamArray::ODes => {
                let index = usize::try_from(n).ok()?.checked_sub(1)?;
                let items = self.related_parameters(array)?;
                Some(items.get(index).copied().unwrap_or(0.0))
            }
        }
    }

    /// `IPARAM n` —— 保温参数。
    ///
    /// Core `exppdms/GTGETP` (`core.dll` 0x51B27D8) 对 IPAR 有一条独立于普通
    /// PARA/DESP 的规则：请求下标超过现有 IPAR 数量时返回数值 0，而不是 223。
    /// 无 `ISPE` 属性或 `ISPE` 为 Nulref 都是零个保温参数；这正是无保温目录公式
    /// `SUM PARAM n IPARAM 1` 应继续求值的情况。
    ///
    /// 非空 `ISPE` 按 Core 的 `SPEC -> SELE -> SPCO -> CATR -> SCOM` 路径选件。
    /// 选不到 SPCO 等价于零个 IPAR；请求任意正下标仍按 GTGETP 的特殊分支返回 0。
    /// 解析/跨库读取错误则保留为 `None`，不能把数据库缺失伪装成零保温。
    fn iparam(&self, n: i32) -> Option<f64> {
        if n <= 0 {
            return None;
        }
        if !self.insulation {
            return Some(0.0);
        }
        let design = self.design.as_deref()?;
        let has_ispe = design
            .attribute_names()
            .ok()?
            .iter()
            .any(|name| name == "ISPE");
        if !has_ispe {
            return Some(0.0);
        }
        let spec = match design.reference("ISPE") {
            Ok(None) => return Some(0.0),
            Ok(Some(spec)) => design.host_for(spec)?,
            Err(_) => return None,
        };
        let component = match self.selected_insulation_component(spec.as_ref()) {
            Ok(Some(component)) => component,
            Ok(None) => return Some(0.0),
            Err(_) => return None,
        };
        let index = usize::try_from(n).ok()?.checked_sub(1)?;
        match component.attribute("PARA") {
            Ok(Some(DescriptorValue::RealArray(items))) => {
                Some(items.get(index).copied().unwrap_or(0.0))
            }
            Ok(Some(DescriptorValue::IntArray(items))) => {
                Some(items.get(index).map_or(0.0, |value| f64::from(*value)))
            }
            Ok(None) => Some(0.0),
            Ok(Some(_)) | Err(_) => None,
        }
    }

    /// 设计维度关键字（`DDRADIUS` = 3、`DDANGLE` = 4、`DDHEIGHT` = 5）。
    ///
    /// `DDANGLE` 出现在 529 个 `PTAX` 的
    /// `PAXI` 上（`X DDANGLE Y` 152 处、`X DDANGLE -Y` 377 处），落在弯头这类
    /// 有转角的构件上，而弯头两端 P 点轴的夹角**必须等于**设计构件的 `ANGL`
    /// ——这是一条能在真库上逐条核的等式，不是一个说得通的猜测。
    /// [`crate::record::axis_spec::direction`] 求出的轴按这条对过账。
    ///
    /// `DDRADIUS` 由 AMS7997 的 `/YKS-AABAABESE120-1PL55` 弯头钉住：它的
    /// `PTAX.PDIS=[40,2,-3,-4]` 是 `TANF DDRADIUS DDANGLE`，而设计 BEND 明确存有
    /// `RADI=134, ANGL=90`。Core 用这两个设计维度定位 P1/P2；漏掉半径会让明明
    /// 存在的 `SCTO.PAAX=P1` 被误报成缺轴。
    ///
    /// `DDHEIGHT` 由 ams251142 的变长桥架直段钉住：`CTRAY 2013287686/11`（`HEIG=2955`）
    /// 的 `SPRE → /SW5/SL3/750/V` 两根侧轨 `SEXT.PHEI=[40,1,-5,0]`，即 `DDHEIGHT`；
    /// 同一 GMSE 的另一根侧轨 `PZ=( ATTRIB RPRO DISP - ATTRIB HEIG )` 明写读设计构件
    /// 的 `HEIG`，两条对得上——定长的 `/SW5/SL3/750` 这两格都是 `PARA[10]`（3000）。
    /// Core3D `pplib/DECARG` 把操作数 `-5` 直接交 `HEIG`（见 e3d-model
    /// `evidence/20260902-hvac-ctray-census/README.md` 的操作数表）。
    fn design_dimension(&self, id: i32) -> Option<f64> {
        match id {
            DESIGN_RADIUS => self.number("RADI"),
            DESIGN_ANGLE => self.number("ANGL"),
            DESIGN_HEIGHT => self.number("HEIG"),
            _ => None,
        }
    }

    fn attribute_number(&self, attribute: &AttribRef<'_>) -> Option<f64> {
        // `ATTRIB NAMN OF PSPE OF PIPE`：属主链怎么走没定死（连接词那几个词现在
        // 读不出，见 catalogue_pml 的 parse_owner_chain）。P 点的公式一条都没走
        // 到这儿，先不猜。
        if !attribute.owner_chain.is_empty() {
            return None;
        }
        match (attribute.subscript, attribute.qualifier) {
            // 两个同时出现的形态没见过，也没有约定的读法。
            (Some(_), Some(_)) => None,
            (Some(subscript), None) => {
                // 下标从栈上取，本来就是数；只有整数才是下标。
                let index = match subscript.fract() == 0.0 {
                    true => subscript as i32,
                    false => return None,
                };
                // PML writes the insulation form as `ATTRIB IPAR[n]`, while
                // the compact catalogue tuple writes `IPARAM n`.  They both
                // reach Core GTGETP's special IPAR branch, including its
                // no-insulation/out-of-range numeric-zero rule; routing the
                // former through ordinary array lookup incorrectly produced
                // `None` for the same expression.
                if attribute.name == "IPAR" {
                    self.iparam(index)
                } else if attribute.name == ParamArray::Desp.attribute() {
                    self.design_parameter(index)
                } else if attribute.name == NUMERIC_DESIGN_PARAMS {
                    self.numeric_design_parameter(index)
                } else if attribute.name == CATALOGUE_PARAMS {
                    // DESPRE：当前元素的 `PARA`，读不到再去目录件上读——就是 `hosts()`
                    // 的顺序，所以直接按 `PARA` 走同一条索引路。
                    self.indexed(CATALOGUE_PARAM_ARRAY, index)
                } else if let Some(array) = related_array(attribute.name) {
                    let slot = usize::try_from(index).ok()?.checked_sub(1)?;
                    self.related_parameters(array)?.get(slot).copied()
                } else {
                    self.indexed(attribute.name, index)
                }
            }
            (None, Some(qualifier)) => match attribute.name {
                DESIGN_PROPERTY => self.design_property(qualifier),
                reference => self.through_reference(reference, qualifier),
            },
            (None, None) if attribute.name == PIPE_OUTSIDE_DIAMETER => {
                Some(self.outside_diameter_answer())
            }
            (None, None) if attribute.name == PANEL_LOOP_HEIGHT => self.panel_loop_height(),
            (None, None) => self
                .derived
                .iter()
                .find(|(name, _)| *name == attribute.name)
                .map(|(_, value)| *value)
                .or_else(|| self.number(attribute.name)),
        }
    }

    /// `( :HXYsize[2] )`——按目录写下的键读一个 UDA，经宿主所在 `DbSet` 挂的字典
    /// （[`DbElement::uda_by_key`]）。宿主顺序同 [`Self::hosts`]：先设计构件再目录件。
    ///
    /// 一个宿主的字典**认**这个键（对它的 noun 有效）就到此为止，不再换宿主。有值取值。
    /// 这一格是 unset 时，不把公式停在未解：同一个名字在这份 MDB 里可能还有另一条定义
    /// （`AvevaMarineSample /ALL` 上 `HXYsize` 在 ams5100 与 acp7006 各一条），按字典
    /// 合并序取第一条存了值的，也就是 `Q :name` 打出来的那个数。目录写的键是它编译时
    /// 对着的那本字典；元素上的值存在本项目那本的键下。只认目录那把键，公式就永远未解。
    ///
    /// 字典对这个宿主说「不认识 / 无效」才换下一个宿主。哪个宿主都不认（没挂字典、
    /// 挂的字典里没有这个键）就是 `None`，公式按未解报出去。同名那条也没有数，同样是
    /// `None`，不拿默认值 0 充数。
    fn uda_number(&self, key: u32, subscript: Option<f64>) -> Option<f64> {
        for host in self.hosts() {
            match host.uda_by_key(key) {
                Ok(Some(value)) => return uda_value_number(&value, subscript),
                Ok(None) => return same_name_uda_number(host, key, subscript),
                Err(_) => continue,
            }
        }
        None
    }

    fn lookup_parameter_attribute(&self, attribute: &AttribRef<'_>) -> ParameterLookup {
        if attribute.owner_chain.is_empty() && attribute.qualifier.is_none() {
            if let (Some(subscript), Some(array)) =
                (attribute.subscript, related_array(attribute.name))
            {
                if subscript.fract() == 0.0 {
                    return match self.related_parameters(array) {
                        Some(values) => usize::try_from(subscript as i32)
                            .ok()
                            .and_then(|index| index.checked_sub(1))
                            .and_then(|slot| values.get(slot).copied())
                            .map_or(ParameterLookup::OutOfRange, ParameterLookup::Value),
                        None => {
                            let missing_fitt_owner_array = (attribute.name == "ODES"
                                || attribute.name == "OPAR")
                                && self
                                    .design
                                    .as_deref()
                                    .and_then(|design| design.noun_name())
                                    .as_deref()
                                    == Some("FITT");
                            if missing_fitt_owner_array {
                                ParameterLookup::NoArray
                            } else {
                                ParameterLookup::OutOfRange
                            }
                        }
                    };
                }
            }
        }
        match self.attribute_number(attribute) {
            Some(value) => ParameterLookup::Value(value),
            None if crate::record::catalogue_pml::is_parameter_array(attribute.name) => {
                ParameterLookup::OutOfRange
            }
            None => ParameterLookup::Missing,
        }
    }

    fn rejects_direction_angle_source(&self, source: DirectionAngleSource<'_>) -> bool {
        // Wall-door `FITT`s and wall `FIXING`s store door opening angles as
        // `DIST` (`PTYP DIST` or `UNIPAR[n] == DIST`), which `dopelib/DPEVAN`
        // (asking unit 35 degrees) rejects so `DPARAM` falls back to +Y.
        match source {
            DirectionAngleSource::DesignProperty(key) => {
                let fitting = self
                    .design
                    .as_deref()
                    .and_then(|design| design.noun_name())
                    .is_some_and(|noun| noun == "FITT" || noun == "FIXING");
                fitting && self.design_property_ptype_is_distance(key)
            }
            DirectionAngleSource::DesignParam(index) => self.design_param_unit_is_distance(index),
        }
    }
}

/// 目录键指到的定义在这个宿主上是 unset。按名字再找同名定义，取第一条能读成数的。
fn same_name_uda_number(
    host: &(dyn DesignHost<'_> + '_),
    key: u32,
    subscript: Option<f64>,
) -> Option<f64> {
    let catalog = host.uda_catalog()?;
    let name = catalog.by_key(key)?.name.clone();
    if name.is_empty() {
        return None;
    }
    for definition in catalog.by_name(&name) {
        if definition.answers_key(key) {
            continue;
        }
        match host.uda_by_key(definition.key) {
            Ok(Some(value)) => return uda_value_number(&value, subscript),
            Ok(None) | Err(_) => continue,
        }
    }
    None
}

/// 一个 UDA 值读成数：标量直接给（`[1]` 也算是它自己，与 `ATTRIB PARA` 写成 `[1, 1]`
/// 的那条回落同口径），数组按 1 起的下标取；文本、逻辑、引用都不是数。
fn uda_value_number(value: &DescriptorValue, subscript: Option<f64>) -> Option<f64> {
    let index = match subscript {
        None => None,
        Some(subscript) if subscript.fract() == 0.0 && subscript >= 1.0 => {
            Some(subscript as usize - 1)
        }
        Some(_) => return None,
    };
    match (value, index) {
        (DescriptorValue::Real(real), None | Some(0)) => Some(*real),
        (DescriptorValue::Int(int), None | Some(0)) => Some(f64::from(*int)),
        (DescriptorValue::RealArray(items), Some(index)) => items.get(index).copied(),
        (DescriptorValue::IntArray(items), Some(index)) => {
            items.get(index).map(|item| f64::from(*item))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::catalogue_eval::MapParamEnv;
    use crate::record::catalogue_pml::{evaluate_words, evaluate_words_full, render};

    /// 没有宿主时，每一条路都得答「不知道」。
    ///
    /// 这条钉的是本模块唯一真正危险的失效模式：答不上的时候返回 0。0 是一个
    /// 合法的距离、一个合法的通径，下游分不出它是「这里就是 0」还是「没问出
    /// 来」，几何照样建、报告照样绿，错要到看图的人觉得哪里不对时才发现。
    #[test]
    fn an_empty_environment_answers_nothing_rather_than_zero() {
        let env = DbElementParamEnv::new(None, None);

        assert_eq!(env.param(1), None);
        assert_eq!(env.iparam(1), None);
        assert_eq!(env.design_dimension(3), None);
        assert_eq!(env.attribute_number(&AttribRef::named("ANGL")), None);
        // 板厚要爬到面板才问得到：没有设计件就爬不了，同样不是 0。
        assert_eq!(
            env.attribute_number(&AttribRef::named(PANEL_LOOP_HEIGHT)),
            None
        );
        assert_eq!(
            env.attribute_number(&AttribRef::subscripted("PARA", 1.0)),
            None
        );
        assert_eq!(
            env.attribute_number(&AttribRef {
                name: DESIGN_PROPERTY,
                subscript: None,
                qualifier: Some("TLEN"),
                owner_chain: &[],
            }),
            None
        );
    }

    /// 板厚认的面板名单与 noun 目录对得上：硬类型是 PANEL 的 noun 就是 [`PANEL_HARD_NOUNS`] 这几个，
    /// 硬类型是 PLOOP 的只有 [`PANEL_LOOP`]。名字按 `element_type()` 交出来的写法比（由 noun 的散列
    /// 解出来），因为爬属主链时比的就是它。目录换版本、多出一个硬类型是 PANEL 的 noun 时这条会红。
    #[test]
    fn the_panels_lohe_stops_at_are_the_nouns_whose_hard_type_is_panel() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/schema/e3d31/catalog/noun_layout.json"
        );
        let text = std::fs::read_to_string(path).expect("the schema pack's noun layout reads");
        let nouns: Vec<serde_json::Value> =
            serde_json::from_str(&text).expect("the noun layout is a list of nouns");
        let with_hard_type = |hard: &str| {
            let mut names: Vec<String> = nouns
                .iter()
                .filter(|noun| noun["hard"] == hard)
                .map(|noun| {
                    let hash = noun["hash"].as_u64().expect("a noun carries its hash");
                    crate::db_element::noun_name(u32::try_from(hash).expect("a 32-bit hash"))
                })
                .collect();
            names.sort();
            names
        };

        let mut panels = PANEL_HARD_NOUNS.map(str::to_string).to_vec();
        panels.sort();
        assert_eq!(with_hard_type("PANEL"), panels);
        assert_eq!(with_hard_type("PLOOP"), [PANEL_LOOP]);
    }

    /// `PARAM n` 是 1 起的，0 和负数不是「第一个」。
    ///
    /// `GATPAR` 越界报 223 号错。这里没有目录件可问，但下标先于取值算：
    /// 0 与负数在拿到数组之前就该被判掉，不该悄悄折成 `PARA[1]`。
    #[test]
    fn a_parameter_index_below_one_is_out_of_range() {
        let env = DbElementParamEnv::new(None, None);
        assert_eq!(env.param(0), None);
        assert_eq!(env.param(-1), None);
    }

    /// Core3D `ANFIND` widens both range ends by exactly 0.001.  This is
    /// important at nominal catalogue boundaries such as PBOR 100/100.001.
    #[test]
    fn selection_ranges_use_core_anfinds_inclusive_tolerance() {
        assert!(selection_range_contains(15.0, 100.0, 14.999));
        assert!(selection_range_contains(15.0, 100.0, 100.001));
        assert!(!selection_range_contains(15.0, 100.0, 14.9989));
        assert!(!selection_range_contains(15.0, 100.0, 100.0011));
    }

    /// `CPAR` 走的是 `PARA` 那条索引路：没有宿主时同样答不上，而不是 0。
    /// 越界与非整数下标沿用 `PARA` 的判法（下面两条测试）。
    #[test]
    fn catalogue_params_without_hosts_answer_nothing() {
        let env = DbElementParamEnv::new(None, None);
        assert_eq!(
            env.attribute_number(&AttribRef::subscripted(CATALOGUE_PARAMS, 5.0)),
            None
        );
        assert_eq!(
            env.attribute_number(&AttribRef::subscripted(CATALOGUE_PARAMS, 0.0)),
            None
        );
    }

    /// 属主截面 / 连接对象的参数要有设计件才问得到：没有宿主时四个名字、四个元组波段都答不上，
    /// 不是 0（越界折 0 只在拿到了数组之后）。
    #[test]
    fn related_parameters_without_a_design_element_answer_nothing() {
        let env = DbElementParamEnv::new(None, None);
        for name in [
            OWNER_PARAMS,
            OWNER_DESIGN_PARAMS,
            ATTACHED_PARAMS,
            ATTACHED_DESIGN_PARAMS,
        ] {
            assert_eq!(
                env.attribute_number(&AttribRef::subscripted(name, 1.0)),
                None,
                "{name}"
            );
        }
        for array in [
            ParamArray::OPar,
            ParamArray::ODes,
            ParamArray::APar,
            ParamArray::ADes,
        ] {
            assert_eq!(env.parameter(array, 1), None, "{array:?}");
        }
        assert_eq!(related_array("OPAR"), Some(ParamArray::OPar));
        assert_eq!(related_array("ADES"), Some(ParamArray::ADes));
        assert_eq!(related_array("PARA"), None);
    }

    /// 调用方交进来的伪属性只答不带下标 / 限定词的那个名字，别的名字照旧答不上。
    #[test]
    fn a_derived_attribute_answers_its_plain_name_only() {
        let env = DbElementParamEnv::new(None, None).with_derived("AANGYZ", -14.481);
        assert_eq!(
            env.attribute_number(&AttribRef::named("AANGYZ")),
            Some(-14.481)
        );
        assert_eq!(env.attribute_number(&AttribRef::named("AANGXZ")), None);
        assert_eq!(
            env.attribute_number(&AttribRef::subscripted("AANGYZ", 1.0)),
            None
        );
    }

    /// 下标得是整数。`PARA[1.5]` 没有读法，截断成 `PARA[1]` 是编答案。
    #[test]
    fn a_fractional_subscript_is_not_an_index() {
        let env = DbElementParamEnv::new(None, None);
        assert_eq!(
            env.attribute_number(&AttribRef::subscripted("PARA", 1.5)),
            None
        );
    }

    /// 属主链形态（`ATTRIB NAMN OF PSPE OF PIPE`）还没取证，先一律不答。
    #[test]
    fn an_owner_chain_is_declined_whole() {
        let env = DbElementParamEnv::new(None, None);
        let owners = ["PSPE", "PIPE"];
        assert_eq!(
            env.attribute_number(&AttribRef {
                name: "NAMN",
                subscript: None,
                qualifier: None,
                owner_chain: &owners,
            }),
            None
        );
    }

    /// 没有宿主就没有字典，按键读 UDA 也得答「不知道」，不是 0。
    #[test]
    fn a_uda_key_without_hosts_answers_nothing() {
        let env = DbElementParamEnv::new(None, None);
        assert_eq!(env.uda_number(0x2652_AB52, Some(2.0)), None);
        assert_eq!(env.uda_number(0x2652_AB52, None), None);
    }

    /// UDA 值读成数的口径：标量整体（`[1]` 也是它自己），数组按 1 起下标，越界与
    /// 非整数下标、非数值形态一律答不上。
    #[test]
    fn a_uda_value_reads_as_a_number_only_where_it_is_one() {
        let sizes = DescriptorValue::RealArray(vec![675.0, 600.0]);
        assert_eq!(uda_value_number(&sizes, Some(1.0)), Some(675.0));
        assert_eq!(uda_value_number(&sizes, Some(2.0)), Some(600.0));
        assert_eq!(uda_value_number(&sizes, Some(3.0)), None);
        assert_eq!(uda_value_number(&sizes, Some(0.0)), None);
        assert_eq!(uda_value_number(&sizes, Some(1.5)), None);
        assert_eq!(
            uda_value_number(&sizes, None),
            None,
            "an array is not a number"
        );
        let scalar = DescriptorValue::Real(2800.0);
        assert_eq!(uda_value_number(&scalar, None), Some(2800.0));
        assert_eq!(uda_value_number(&scalar, Some(1.0)), Some(2800.0));
        assert_eq!(uda_value_number(&scalar, Some(2.0)), None);
        assert_eq!(uda_value_number(&DescriptorValue::Int(7), None), Some(7.0));
        assert_eq!(
            uda_value_number(&DescriptorValue::IntArray(vec![3, 4]), Some(2.0)),
            Some(4.0)
        );
        assert_eq!(
            uda_value_number(&DescriptorValue::Text("HP".into()), None),
            None
        );
        assert_eq!(uda_value_number(&DescriptorValue::Bool(true), None), None);
    }

    /// 深度闸关上之后，再深的一层直接答不上，而不是继续往下钻。
    #[test]
    fn the_depth_guard_closes_at_the_limit() {
        let env = DbElementParamEnv::new(None, None);
        env.depth.set(MAX_DEPTH);
        assert_eq!(env.nested(|| Some(1.0)), None);
        // 闸关掉之后深度不该被这次尝试改掉。
        assert_eq!(env.depth.get(), MAX_DEPTH);

        env.depth.set(MAX_DEPTH - 1);
        assert_eq!(env.nested(|| Some(1.0)), Some(1.0));
        assert_eq!(env.depth.get(), MAX_DEPTH - 1);
    }

    // ---- `RPRO`：`PPRO` 求不出取 `DPRO` ------------------------------------

    /// `( ATTRIB APAR[4 ] )`：垫板 `/End_Pad_for_Angle_75x10` 的 `XOFF` 行（886897 是 `APAR`）。
    const XOFF_PPRO: [i32; 17] = [
        17, 1, 101, 6, 32768, 0, 2, 0, 6, 106, 2, 886897, -1, -1, 0, 1601, 1701,
    ];
    /// `( ( ATTRIB PARA[1 ] - ATTRIB APAR[1 ] ) * 0.5 )`：同一张表的 `MWID` 行。
    const MWID_PPRO: [i32; 41] = [
        41, 1, 101, 6, 16384, 0, 1, 0, 6, 106, 2, 564289, -1, -1, 0, 1601, 1701, 101, 6, 16384, 0,
        1, 0, 6, 106, 2, 886897, -1, -1, 0, 1601, 1701, 803, 101, 6, 8192, 0, 1, 0, 6, 804,
    ];

    /// 行上的公式在夹具环境里求下来的结局，口径同 [`DbElementParamEnv::row_formula`]：
    /// 全量求值器，求不出就是 `Failed`。
    fn worked_out(words: &[i32], env: &MapParamEnv) -> RowFormula {
        match evaluate_words_full(words, env) {
            Some(value) => RowFormula::Value(value),
            None => RowFormula::Failed,
        }
    }

    /// `PPRO` 写了公式而求不出，取同行的 `DPRO`——Core3D `desgetattlib/GATCPR` 的次序。
    ///
    /// 垫板挂在没有接梁的主关节上（`CREF` 为空），连接对象的参数 `APAR` 没有。`GATCPR` 调的是
    /// 全量求值器，取不到的参数是错；走 `YPARUN` 的快路它会读成 0，公式照样出数，`DPRO`
    /// 就轮不到了——E3D 画出来的是 `DPRO` 的 28.2 与 `PARA[3]` 的 10，不是 0 与 37.5。
    #[test]
    fn a_stated_formula_that_cannot_be_worked_out_takes_the_row_default() {
        assert_eq!(render(&XOFF_PPRO).as_deref(), Some("( ATTRIB APAR[4 ] )"));
        assert_eq!(
            render(&MWID_PPRO).as_deref(),
            Some("( ( ATTRIB PARA[1 ] - ATTRIB APAR[1 ] ) * 0.5 )")
        );
        // 目录件 `PARA[1] = 75`、`PARA[3] = 10`；没有 `APAR`。
        let env = MapParamEnv::new()
            .set_attribute("PARA[1]", 75.0)
            .set_attribute("PARA[3]", 10.0);

        // 快路上的读法：正是原来顶在 `DPRO` 前面的那两个数。
        assert_eq!(evaluate_words(&XOFF_PPRO, &env), Some(0.0));
        assert_eq!(evaluate_words(&MWID_PPRO, &env), Some(37.5));
        // `GATCPR` 的读法：求不出。
        assert_eq!(worked_out(&XOFF_PPRO, &env), RowFormula::Failed);
        assert_eq!(worked_out(&MWID_PPRO, &env), RowFormula::Failed);

        // 求不出就取 `DPRO`；这一行有公式，`PURP` 指的源不问。
        let never = || -> Option<f64> { panic!("有公式的行不问 PURP 的源") };
        assert_eq!(
            design_property_value(RowFormula::Failed, never, || Some(28.200001)),
            Some(28.200001)
        );
        // `DPRO` 也答不上，这个键就没有值——不拿 0 充数。
        assert_eq!(
            design_property_value(RowFormula::Failed, never, || None),
            None
        );
    }

    /// `PPRO` 求得出时就是它，`DPRO` 与 `PURP` 的源都不看。
    #[test]
    fn a_stated_formula_that_works_out_never_reads_the_default() {
        // 同一只垫板接上了梁，`APAR` 有了（数是夹具里随手取的）。
        let env = MapParamEnv::new()
            .set_attribute("PARA[1]", 75.0)
            .set_attribute("APAR[1]", 55.0)
            .set_attribute("APAR[4]", 15.5);
        assert_eq!(worked_out(&XOFF_PPRO, &env), RowFormula::Value(15.5));
        assert_eq!(worked_out(&MWID_PPRO, &env), RowFormula::Value(10.0));

        let never = || -> Option<f64> { panic!("PPRO 求出来了，别的都不该问") };
        assert_eq!(
            design_property_value(RowFormula::Value(15.5), never, never),
            Some(15.5)
        );
        // 求出来的 0 也是值，不是「没求出」。
        assert_eq!(
            design_property_value(RowFormula::Value(0.0), never, never),
            Some(0.0)
        );
    }

    /// `PPRO` 没有公式的行：先问 `PURP` 指的源，源答不上才取 `DPRO`。
    #[test]
    fn a_row_without_a_formula_asks_its_source_before_the_default() {
        assert_eq!(
            design_property_value(
                RowFormula::Absent,
                || Some(1500.0),
                || panic!("源答上了，不该再看 DPRO")
            ),
            Some(1500.0)
        );
        assert_eq!(
            design_property_value(RowFormula::Absent, || None, || Some(230.0)),
            Some(230.0)
        );
        assert_eq!(
            design_property_value(RowFormula::Absent, || None, || None),
            None
        );
    }

    // ---- `POD`：外径的合理性上界 -------------------------------------------

    /// 外径的合理性上界挡掉的是「未解析编码落进实数格」，不是真实的粗管子。
    ///
    /// 语料里那一格真的会出现：`aps250179` 的 `SCOM /TUBI/150` 存着
    /// `PARA = [150, 35, 726491, 100]`——`726491` 是没解完的 refno 编码，落在第 3 格
    /// 只是运气。`PARA` 的哪一格是哪个尺寸由目录件自己的 `DTRE` 决定，换一只目录件
    /// 就可能落到第 2 格（`POD` 读的那格）。只判 `> 0` 会把这类值当合法外径放过去，
    /// `POD` 于是大出三个数量级，整件图元飞出模型。
    #[test]
    fn an_outside_diameter_is_bounded_above() {
        // 真实规格：DN40 / DN100 / DN150 / DN200 / DN300 的外径，以及顶到 DN3000。
        for value in [48.3, 114.3, 168.28, 219.08, 323.85, 3238.5] {
            assert!(
                plausible_pipe_outside_diameter(value),
                "{value} 是一个真实外径"
            );
        }
        // 垃圾：未解析编码、负数、零、非有限值，以及刚好卡在上界上的。
        for value in [
            726_491.0,
            -114.3,
            0.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            MAX_PIPE_OUTSIDE_DIAMETER,
            MAX_PIPE_OUTSIDE_DIAMETER + 1.0,
        ] {
            assert!(
                !plausible_pipe_outside_diameter(value),
                "{value} 不该被当成管外径"
            );
        }
    }

    /// 没有设计件就没有 `POD` 的链：诊断回 `None`，表达式那一格照旧是 0。
    #[test]
    fn pod_has_no_chain_without_a_design_element() {
        let env = DbElementParamEnv::new(None, None);
        assert_eq!(env.pipe_outside_diameter(), None);
        assert_eq!(env.pipe_outside_diameter_diagnostic(), None);
        assert_eq!(env.pipe_outside_diameter_miss(), None);
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(0.0),
            "不在实例上下文里，表达式按 0 继续"
        );
        assert_eq!(
            env.pipe_outside_diameter_miss(),
            None,
            "没有设计件不是「管没取到」，不记账"
        );
    }

    /// 规格引用落在表项上时，跟着 `PRTREF` 走到零件、再跟 `CATR` 走到目录件，不停在表项上。
    ///
    /// `aps250176` 带规格的路由节点 `/CWAY-AREA03-POWER_B1-RNODE-002`：
    ///
    /// ```text
    /// RNODE 2013286720/368
    ///   SPRE = 15213/473536   TABITE /CABLEWAY_REPRESENTATION.MAIN_TABITE
    ///     PRTREF → 15213/473530   GPART /CABLEWAY_REPRE_MAIN_GPART
    ///       CATR → 15213/473525   SCOM /CABLEWAY_REPRESENTATION.MAIN_SCOM
    /// ```
    ///
    /// 表项的 noun 在库里是六个字的 `TABITE`。这一臂写成全称 `TABITEM` 的时候从没命中，
    /// 链停在表项上、把表项当成了目录件。
    #[test]
    fn a_table_item_is_followed_through_to_the_catalogue_component() {
        let Some(set) = probe_set(&[("aps250176_0001", "DESI")]) else {
            return;
        };
        let node = set.element(RefNo::new(2_013_286_720, 368));
        assert_eq!(node.element_type().unwrap(), "RNODE");
        let spec = node.get_element("SPRE").unwrap().expect("这只节点带 SPRE");
        assert_eq!(spec.element_type().unwrap(), "TABITE");

        let component = component_of(&node).expect("表项 → 零件 → 目录件");
        assert_eq!(component.noun_name().as_deref(), Some("SCOM"));
        assert_eq!(component.refno(), RefNo::new(15_213, 473_525));
    }

    // ---- `POD`：`LSTU` 优先、`COMPRE` 回退（真库）--------------------------

    /// 设计件没有 `LSTU` 时，`COMPRE` 那一跳把 `POD` 接回目录件。
    ///
    /// 三只样本都在本机的 `aps250104` 上，`COMPRE` 的目标在 `aps250132`、目录件在
    /// `acp7000`——**两个库都与设计件不同**，跨库那一跳正是这条回退的全部意义。
    ///
    /// 钉的数值是 `PARA[2]`（`get(1)`），不是外径：形态 A 的目录件
    /// `/AAPA1A0NN` 里 `PARA[2] = 114.3` 是「端面到中心」，`OUTSIDE DIAM` 在
    /// `PARA[4] = 100`。换槽位是下一步的事，这一步只证明链走通了。
    #[test]
    fn pod_falls_back_to_compre_when_the_design_has_no_lstu() {
        let Some(set) = probe_set(&[("aps250104_0001", "DESI")]) else {
            return;
        };

        // 形态 A：`ANCI /PS-01-00229.1` 没有 `LSTU`。
        // `COMPRE = 2013286676/1759`（dbno 250132 的 `ELBO`）
        //   → 那只 `ELBO` 的 `LSTU = 15192/235104`（`SPCO /A1A/PA100`）
        //   → `CATR` → `SCOM /AAPA1A0NN`，`PARA = [100, 114.3, 533486]`。
        let design = set.element(RefNo::new(2_013_286_648, 1256));
        assert_eq!(design.element_type().unwrap(), "ANCI");
        assert_eq!(
            probe_ref(&design, "LSTU"),
            None,
            "ANCI 的模板里根本没有 LSTU（`has_attribute` 为假，不是 unset）"
        );
        assert_eq!(
            design.get_ref(COMPONENT_REFERENCE).unwrap(),
            Some(RefNo::new(2_013_286_676, 1759)),
            "COMPRE 指向设计库 250132 里的那只 ELBO"
        );

        let env = DbElementParamEnv::new(Some(design), None);
        assert_eq!(
            env.pipe_outside_diameter(),
            Some(114.3),
            "COMPRE → ELBO → LSTU → SCOM /AAPA1A0NN 的 PARA[2]"
        );
        let trace = tube_of(&env);
        assert_eq!(trace.source, COMPONENT_REFERENCE, "走的是 COMPRE 不是 LSTU");
        assert_eq!(trace.via, "LSTU", "形态 A 在目标自己的 LSTU 上接住");
        assert_eq!(trace.component, RefNo::new(15_192, 228_635));
        assert_eq!(trace.value, 114.3);
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(114.3),
            "`ATTRIB POD` 也走这条链"
        );

        // 形态 B：`COMPRE` 指向一只 `BRAN`，`BRAN` 没有 `LSTU`，外径挂在 `HSTU` 上。
        // 细项由 `pod_falls_back_to_hstu_when_the_compre_target_is_a_bran` 钉住，
        // 这里只确认两只样本不互相串味：形态 A 的 `via` 是 `LSTU`，形态 B 是 `HSTU`。
        let branch = set.element(RefNo::new(2_013_286_648, 1016));
        assert_eq!(branch.element_type().unwrap(), "ANCI");
        assert_eq!(probe_ref(&branch, "LSTU"), None);
        assert_eq!(
            branch.get_ref(COMPONENT_REFERENCE).unwrap(),
            Some(RefNo::new(2_013_286_676, 1941)),
            "COMPRE 指向那只 BRAN /300-A-42/B1"
        );
        let env = DbElementParamEnv::new(Some(branch), None);
        assert_eq!(
            env.pipe_outside_diameter(),
            Some(323.85),
            "形态 B：BRAN → HSTU → SPCO → CATR → SCOM /AAPA1A0WW 的 PARA[2]"
        );
        let trace = tube_of(&env);
        assert_eq!(trace.source, COMPONENT_REFERENCE);
        assert_eq!(trace.via, "HSTU");
    }

    /// 形态 B：`COMPRE` 的目标是一只没有 `LSTU` 的 `BRAN`，外径挂在它的 `HSTU` 上。
    ///
    /// 实测链路（2026-11-10，`aps250104` / `aps250132` / `acp7000`）：
    ///
    /// ```text
    /// ANCI 2013286648/1016  (/PS-01-00194.1)
    ///   COMPRE = 2013286676/1941   BRAN /300-A-42/B1
    ///     HBOR = 300.0  TBOR = 300.0     ← 公称口径，不是外径
    ///     HSTU = 15192/229429
    ///       → SPCO /A3B/PA300 → CATR 15192/228639
    ///         → SCOM /AAPA1A0WW (GTYP = TUBE)
    ///           PARA = [300.0, 323.85, 533486.0]   PARA[2] = 323.85 = DN300 外径
    /// ```
    ///
    /// `0.5 × 323.85 = 161.925` 正是实测的 `dz = 161.92`；同库
    /// `/PS-01-00217.4`（`COMPRE = 2013286676/1757`，`BRAN /100-A-18/B1`）的
    /// `dz = 57.15` 要的则是 `PARA[2] = 114.3`。
    ///
    /// 钉的仍是 `get(1)`（第 2 格）——槽位这一步不动。
    #[test]
    fn pod_falls_back_to_hstu_when_the_compre_target_is_a_bran() {
        let Some(set) = probe_set(&[("aps250104_0001", "DESI")]) else {
            return;
        };

        let design = set.element(RefNo::new(2_013_286_648, 1016));
        assert_eq!(design.element_type().unwrap(), "ANCI");
        assert_eq!(probe_ref(&design, "LSTU"), None);
        assert_eq!(
            design.get_ref(COMPONENT_REFERENCE).unwrap(),
            Some(RefNo::new(2_013_286_676, 1941)),
            "COMPRE 指向那只 BRAN /300-A-42/B1"
        );

        // 目标那只 BRAN 确实没有 LSTU，外径只能从 HSTU 走——这就是形态 B 的前提。
        let branch = set.element(RefNo::new(2_013_286_676, 1941));
        assert_eq!(branch.element_type().unwrap(), "BRAN");
        assert_eq!(
            probe_ref(&branch, "LSTU"),
            None,
            "BRAN 的模板里没有 LSTU，形态 A 那条路在它身上走不通"
        );
        assert_eq!(
            branch.get_ref("HSTU").unwrap(),
            Some(RefNo::new(15_192, 229_429)),
            "外径挂在 HSTU = 15192/229429 上"
        );

        let env = DbElementParamEnv::new(Some(design), None);
        assert_eq!(
            env.pipe_outside_diameter(),
            Some(323.85),
            "HSTU → SPCO /A3B/PA300 → CATR → SCOM /AAPA1A0WW 的 PARA[2] = DN300 外径"
        );
        let trace = tube_of(&env);
        assert_eq!(trace.source, COMPONENT_REFERENCE, "设计件自己没有 LSTU");
        assert_eq!(trace.via, "HSTU", "形态 B 在目标的 HSTU 上接住");
        assert_eq!(trace.component, RefNo::new(15_192, 228_639));
        assert_eq!(trace.value, 323.85);
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(323.85),
            "`ATTRIB POD` 也走这条链"
        );
    }

    /// 有 `LSTU` 的设计件照旧走 `LSTU`——接 `COMPRE` 不能把原来那条路改坏。
    ///
    /// `aps250179` 的 `FTUB 2013286723/792`：`LSTU = 15213/258024`
    /// （`SPCO /VANTRUNK-SW5-SS/TUBI/150`）→ `CATR` → `SCOM /TUBI/150`，
    /// `PARA = [150, 35, 726491, 100]`，`PARA[2] = 35`。
    ///
    /// 这只 `PARA` 里那个 `726491` 是没解完的 refno 编码：它这一格落在第 3 格，
    /// 换一只目录件就可能落到第 2 格（`POD` 读的那格）。上界就是为它加的。
    #[test]
    fn a_design_with_lstu_still_uses_lstu() {
        let Some(set) = probe_set(&[("aps250179_0001", "DESI")]) else {
            return;
        };
        let design = set.element(RefNo::new(2_013_286_723, 792));
        assert_eq!(design.element_type().unwrap(), "FTUB");
        assert_eq!(
            design.get_ref("LSTU").unwrap(),
            Some(RefNo::new(15_213, 258_024))
        );
        let env = DbElementParamEnv::new(Some(design), None);
        assert_eq!(env.pipe_outside_diameter(), Some(35.0));
        let trace = tube_of(&env);
        assert_eq!(trace.source, "LSTU");
        assert_eq!(trace.via, "LSTU", "设计件自己就有 LSTU 时不走 COMPRE");
        assert_eq!(trace.component, RefNo::new(15_213, 214_166));
        assert_eq!(trace.value, 35.0);
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(35.0)
        );
    }

    /// 目录件的 `PARA[2]` 是垃圾值时，管的外径算没取到（断点里留着原始值）。
    ///
    /// 用的是上面那只 `FTUB` 的目录件 `SCOM /TUBI/150` 本身——它的
    /// `PARA = [150, 35, 726491, 100]`，把 `PARA` 挪一位就是垃圾落在第 2 格的形态。
    /// 这里不去改库，直接把「目录件 + 垃圾 PARA」这条判定用
    /// [`plausible_pipe_outside_diameter`] 钉住；`tube_outside_diameter` 只是它的调用点。
    #[test]
    fn a_junk_para_slot_is_not_an_outside_diameter() {
        // 这只目录件真实存着的四个数：只有前两个与最后一个像尺寸。
        let para = [150.0, 35.0, 726_491.0, 100.0];
        assert_eq!(para.get(1).copied(), Some(35.0), "槽位仍是第 2 格");
        assert!(plausible_pipe_outside_diameter(para[1]));
        assert!(
            !plausible_pipe_outside_diameter(para[2]),
            "726491 不该被当成外径"
        );
        // 换一只目录件、垃圾落到第 2 格时，`POD` 就是答不上来，而不是 726491。
        let junk_slot = [150.0, 726_491.0, 150.0, 150.0];
        assert_eq!(junk_slot.get(1).copied(), Some(726_491.0));
        assert_eq!(
            junk_slot
                .get(1)
                .copied()
                .filter(|value| plausible_pipe_outside_diameter(*value)),
            None
        );
    }

    // ---- `POD`：管没取到时拿什么顶、断在哪一步（真库）----------------------

    /// 支撑件夹在电缆桥架托盘上：托盘既没有 `LSTU` 也没有 `HSTU`，管取不到，`POD` 是离开 P 点的口径。
    ///
    /// `aps250104` 的 `ANCI 2013286648/629`（规格 `RACK-REST-150mm`）与 `2013286648/732`
    /// （`RACK-REST-600mm`），`COMPRE` 指着 `aps250182` 的托盘。E3D 里这两种件 `Q PROP PLOD` 是
    /// 150 / 600，`Q LBOR` 也是 150 / 600；点集里离开点（`LEAV = 2`）的口径写的是 `PARAM 1`。
    #[test]
    fn a_support_on_a_cable_tray_takes_its_leave_bore() {
        let Some(set) = probe_set(&[("aps250104_0001", "DESI")]) else {
            return;
        };
        for (design, bore) in [
            (RefNo::new(2_013_286_648, 629), 150.0),
            (RefNo::new(2_013_286_648, 732), 600.0),
        ] {
            let design = set.element(design);
            assert_eq!(design.element_type().unwrap(), "ANCI");
            let target = design
                .get_element(COMPONENT_REFERENCE)
                .unwrap()
                .expect("COMPRE 指着托盘");
            let tray = target.refno();
            assert_eq!(tray.dbno(), 250_182);
            assert_eq!(target.element_type().unwrap(), "CTRAY");
            assert_eq!(probe_ref(&target, "LSTU"), None);
            assert_eq!(probe_ref(&target, "HSTU"), None);

            let catalogue = catalogue_of(&design);
            let env = DbElementParamEnv::new(Some(design), Some(catalogue));
            assert_eq!(env.pipe_outside_diameter(), None, "管取不到");
            let expected = PipeOutsideDiameterMiss {
                broke_at: PipeOutsideDiameterBreak::TargetHasNoTube {
                    target: tray,
                    noun: "CTRAY".to_string(),
                },
                stand_in: PipeOutsideDiameterStandIn::LeaveBore { point: 2 },
                value: bore,
            };
            assert_eq!(
                env.pipe_outside_diameter_diagnostic(),
                Some(PipeOutsideDiameterAnswer::Missed(expected.clone()))
            );
            assert_eq!(
                env.pipe_outside_diameter_miss(),
                None,
                "诊断口不记账：表达式没问过就没有这一笔"
            );
            assert_eq!(
                env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
                Some(bore),
                "`ATTRIB POD` 答离开 P 点的口径，不是 0"
            );
            assert_eq!(env.pipe_outside_diameter_miss(), Some(expected));
        }
    }

    /// 支撑件的 `COMPRE` 去不了：`POD` 也是离开 P 点的口径，断点另记。
    ///
    /// 还是 `/PS-01-00194.1`（规格 `AN02-300mm`），这回只开支撑库和目录库、不开被支撑的支管所在的
    /// `aps250132`——`COMPRE` 指着的元素读不到，与它被删掉之后是同一支（`PPOD` 里 `DGOTO` 失败）。
    /// E3D 在 `COMPRE` 悬空 / 清空的状态下把这只件的下沿摆在 −250，即按 300 算；300 是目录件
    /// `/AN02-12.300` 的 `PARA[1]`，离开点的口径写的就是 `PARAM 1`。管取得到时是 323.85。
    #[test]
    fn a_support_whose_target_cannot_be_reached_takes_its_leave_bore() {
        let Some(set) = probe_set_with(&[("aps250104_0001", "DESI")], Box::new(CatalogueResolver))
        else {
            return;
        };
        let design = set.element(RefNo::new(2_013_286_648, 1016));
        let target = RefNo::new(2_013_286_676, 1941);
        assert_eq!(design.get_ref(COMPONENT_REFERENCE).unwrap(), Some(target));
        let catalogue = catalogue_of(&design);
        assert_eq!(
            real_array(&catalogue, CATALOGUE_PARAM_ARRAY).unwrap()[..2],
            [300.0, 324.0]
        );

        let env = DbElementParamEnv::new(Some(design), Some(catalogue));
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(300.0)
        );
        assert_eq!(
            env.pipe_outside_diameter_miss(),
            Some(PipeOutsideDiameterMiss {
                broke_at: PipeOutsideDiameterBreak::ReferenceOutOfSession { target },
                stand_in: PipeOutsideDiameterStandIn::LeaveBore { point: 2 },
                value: 300.0,
            })
        );
    }

    /// 管件自己的 `LSTU` 走不到目录件、又没有 `COMPRE`：`POD` 是 0，断点记的是 `LSTU` 那条链，
    /// 不和「什么引用都没有」混在一起。
    ///
    /// 上面那只 `FTUB`，这回不开目录库——与 AMS 的 `ATTA 23705/289`（`LSTU` 落到的目录件只在
    /// 没打开的 acp7000 里，E3D 按 `PLOD = 0` 摆支架）是同一种断法。
    #[test]
    fn a_pipe_component_whose_tube_is_out_of_session_answers_zero() {
        let Some(set) = probe_set_with(&[("aps250179_0001", "DESI")], Box::new(NoResolver)) else {
            return;
        };
        let design = set.element(RefNo::new(2_013_286_723, 792));
        assert_eq!(design.element_type().unwrap(), "FTUB");
        let refno = design.refno();
        let env = DbElementParamEnv::new(Some(design), None);
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(0.0)
        );
        assert_eq!(
            env.pipe_outside_diameter_miss(),
            Some(PipeOutsideDiameterMiss {
                broke_at: PipeOutsideDiameterBreak::ChainBroken {
                    holder: refno,
                    attribute: "LSTU",
                    spec: RefNo::new(15_213, 258_024),
                },
                stand_in: PipeOutsideDiameterStandIn::Zero,
                value: 0.0,
            })
        );
    }

    /// 管取到了就没有那一笔。
    #[test]
    fn a_resolved_outside_diameter_leaves_no_miss() {
        let Some(set) = probe_set(&[("aps250104_0001", "DESI")]) else {
            return;
        };
        let design = set.element(RefNo::new(2_013_286_648, 1016));
        let catalogue = catalogue_of(&design);
        let env = DbElementParamEnv::new(Some(design), Some(catalogue));
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(323.85)
        );
        assert_eq!(env.pipe_outside_diameter_miss(), None);
    }

    /// 支撑件自己的目录件，取成可以交给 [`DbElementParamEnv::new`] 的句柄。
    fn catalogue_of(design: &DbElement) -> DbElement {
        let component = component_of(design).expect("支撑件自己的目录件");
        design.db_set().element(component.refno())
    }

    /// 诊断口里「管取到了」的那一支。
    fn tube_of(env: &DesignHostParamEnv<'_>) -> PipeOutsideDiameterTrace {
        match env.pipe_outside_diameter_diagnostic() {
            Some(PipeOutsideDiameterAnswer::Tube(trace)) => trace,
            other => panic!("管应当取得到，得到 {other:?}"),
        }
    }

    /// 引用属性读成 `Option<RefNo>`，把「模板里没这个属性」与「属性 unset / Nulref」
    /// 都折成 `None`。
    ///
    /// 真库上这两种情形都要处理：`ANCI` 的模板里**没有** `LSTU` 这个名字
    /// （`noun_layout.json` 的 `ANCILLARY` 只声明 `COMPRE`），问它得到
    /// `UnknownAttribute` 而不是 `Ok(None)`。生产路径里 `spec_reference` 用
    /// `.ok()?` 同样把两者折成 `None`，所以这个辅助函数与那条路同口径。
    fn probe_ref(element: &DbElement, name: &str) -> Option<RefNo> {
        element.get_ref(name).ok().flatten()
    }

    /// 把一台安装里的库接进一个池子，给上面几条真库断言用。
    ///
    /// 夹具不在就跳过（与 `tests/common::missing` 同一口径）：报一个 skip，而不是让
    /// 「没装库」与「链走错了」在测试输出里长得一样。
    fn probe_set(wanted: &[(&str, &str)]) -> Option<std::sync::Arc<crate::db_element::DbSet>> {
        probe_set_with(wanted, Box::new(ProbeResolver))
    }

    /// [`probe_set`]，跨库引用怎么补开由调用方定——用来摆出「那本库没打开」的情形。
    fn probe_set_with(
        wanted: &[(&str, &str)],
        resolver: Box<dyn crate::db_element::DbFileResolver>,
    ) -> Option<std::sync::Arc<crate::db_element::DbSet>> {
        const APS: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaPlantSample\aps000";
        const ACP: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000";
        const BIN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31/binaries/");
        let missing: Vec<&str> = wanted
            .iter()
            .map(|(name, _)| *name)
            .filter(|name| {
                !std::path::Path::new(APS).join(name).is_file()
                    && !std::path::Path::new(ACP).join(name).is_file()
            })
            .collect();
        if !missing.is_empty() {
            eprintln!("skipped: fixtures not installed: {}", missing.join(", "));
            return None;
        }
        let set = std::sync::Arc::new(crate::db_element::DbSet::with_resolver(
            std::sync::Arc::new(e3d_attlib::AttlibData::default()),
            resolver,
        ));
        for (name, db_type) in wanted {
            let design = *db_type == "DESI";
            let dir = if design { APS } else { ACP };
            let template = if design { "desvir.dat" } else { "catvir.dat" };
            set.add_db(crate::db_element::DbFilePin {
                file: std::path::Path::new(dir).join(name),
                template: std::path::Path::new(BIN).join(template),
                db_type: Some((*db_type).to_string()),
                sesno: None,
            })
            .expect("开库");
        }
        Some(set)
    }

    /// 按 `dbno` 在安装目录里找库文件（`aps<n>_0001` / `acp<n>_0001`），给
    /// [`probe_set`] 之外那些跨库引用补开用。
    struct ProbeResolver;

    /// 只补开目录库：设计库之间的引用读不到。
    struct CatalogueResolver;

    /// 什么都不补开。
    struct NoResolver;

    impl crate::db_element::DbFileResolver for CatalogueResolver {
        fn resolve(&self, dbno: u32) -> Option<crate::db_element::DbFilePin> {
            ProbeResolver
                .resolve(dbno)
                .filter(|pin| pin.db_type.as_deref() == Some("CATA"))
        }
    }

    impl crate::db_element::DbFileResolver for NoResolver {
        fn resolve(&self, _dbno: u32) -> Option<crate::db_element::DbFilePin> {
            None
        }
    }

    impl crate::db_element::DbFileResolver for ProbeResolver {
        fn resolve(&self, dbno: u32) -> Option<crate::db_element::DbFilePin> {
            const APS: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaPlantSample\aps000";
            const ACP: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000";
            const BIN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31/binaries/");
            for (dir, prefix, db_type, template) in [
                (APS, "aps", "DESI", "desvir.dat"),
                (ACP, "acp", "CATA", "catvir.dat"),
            ] {
                let file = std::path::Path::new(dir).join(format!("{prefix}{dbno}_0001"));
                if file.is_file() {
                    return Some(crate::db_element::DbFilePin {
                        file,
                        template: std::path::Path::new(BIN).join(template),
                        db_type: Some(db_type.to_string()),
                        sesno: None,
                    });
                }
            }
            None
        }
    }

    // ---- 设计侧是状态宿主时的 `LOHE` 与 `POD` -------------------------------

    /// 内存里的几只元素，给状态宿主当底。成员按属主反推，次序就是列出来的次序。
    struct Elements(Vec<Element>);

    struct Element {
        refno: RefNo,
        noun: &'static str,
        owner: Option<RefNo>,
        attrs: Vec<(&'static str, DescriptorValue)>,
    }

    impl Elements {
        fn find(&self, refno: RefNo) -> Option<&Element> {
            self.0.iter().find(|element| element.refno == refno)
        }

        /// 设计侧是 `refno` 的状态宿主、没有目录件的环境。
        fn env(&self, refno: RefNo) -> DesignHostParamEnv<'_> {
            let host = crate::spatial::branch::design_host::StateDesignHost::new(
                self, refno, None, None,
            );
            DesignHostParamEnv::with_design_host(Some(Box::new(host)), None)
        }
    }

    impl crate::spatial::SpatialState for Elements {
        fn noun(&self, refno: RefNo) -> Option<u32> {
            self.find(refno)
                .map(|element| e3d_attlib::db1_hash(element.noun))
        }

        fn owner(&self, refno: RefNo) -> Option<RefNo> {
            self.find(refno)?.owner
        }

        fn attr(
            &self,
            refno: RefNo,
            hash: u32,
        ) -> Result<Option<DescriptorValue>, crate::spatial::UndecodableAttr> {
            Ok(self.find(refno).and_then(|element| {
                element
                    .attrs
                    .iter()
                    .find(|(name, _)| e3d_attlib::db1_hash(name) == hash)
                    .map(|(_, value)| value.clone())
            }))
        }

        fn members(&self, refno: RefNo) -> Option<Vec<RefNo>> {
            Some(
                self.0
                    .iter()
                    .filter(|element| element.owner == Some(refno))
                    .map(|element| element.refno)
                    .collect(),
            )
        }
    }

    /// `ATTRIB LOHE` 经状态宿主：从开孔件起爬到硬类型是面板的属主，读它名下第一只环的 `HEIG`。
    #[test]
    fn lohe_reads_the_panel_loop_through_a_state_host() {
        let floor = RefNo::new(24_384, 10);
        let other_member = RefNo::new(24_384, 11);
        let ring = RefNo::new(24_384, 12);
        let fitting = RefNo::new(24_384, 13);
        let stray = RefNo::new(24_384, 14);
        let state = Elements(vec![
            Element {
                refno: floor,
                noun: "FLOOR",
                owner: None,
                attrs: vec![],
            },
            Element {
                refno: other_member,
                noun: "PAVE",
                owner: Some(floor),
                attrs: vec![("HEIG", DescriptorValue::Real(7.0))],
            },
            Element {
                refno: ring,
                noun: PANEL_LOOP,
                owner: Some(floor),
                attrs: vec![("HEIG", DescriptorValue::Real(20.0))],
            },
            Element {
                refno: fitting,
                noun: "PFIT",
                owner: Some(floor),
                attrs: vec![],
            },
            Element {
                refno: stray,
                noun: "PFIT",
                owner: None,
                attrs: vec![],
            },
        ]);
        let lohe = AttribRef::named(PANEL_LOOP_HEIGHT);

        assert_eq!(state.env(fitting).attribute_number(&lohe), Some(20.0));
        // `CLIMB` 先比当前元素：面板自己问，答的也是它名下那只环。
        assert_eq!(state.env(floor).attribute_number(&lohe), Some(20.0));
        // 不在面板名下的件答不上，不是 0。
        assert_eq!(state.env(stray).attribute_number(&lohe), None);
    }

    /// `ATTRIB POD` 经状态宿主，管的目录件就在状态里：`LSTU → SPCO → CATR → SCOM` 的 `PARA[2]`。
    #[test]
    fn pod_walks_lstu_to_the_tube_through_a_state_host() {
        let elbow = RefNo::new(24_384, 20);
        let spco = RefNo::new(24_384, 21);
        let scom = RefNo::new(24_384, 22);
        let state = Elements(vec![
            Element {
                refno: elbow,
                noun: "ELBO",
                owner: None,
                attrs: vec![("LSTU", DescriptorValue::RefNo(spco))],
            },
            Element {
                refno: spco,
                noun: "SPCO",
                owner: None,
                attrs: vec![("CATR", DescriptorValue::RefNo(scom))],
            },
            Element {
                refno: scom,
                noun: "SCOM",
                owner: None,
                attrs: vec![(
                    "PARA",
                    DescriptorValue::RealArray(vec![100.0, 114.3, 533_486.0]),
                )],
            },
        ]);
        let env = state.env(elbow);

        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(114.3)
        );
        assert_eq!(env.pipe_outside_diameter_miss(), None);
        let trace = tube_of(&env);
        assert_eq!(
            (trace.source, trace.via, trace.component, trace.value),
            ("LSTU", "LSTU", scom, 114.3)
        );
    }

    /// 状态只读一本库。管的链出了这本库，状态宿主换不到那只元素身上，断点与 `DbSet` 开不出
    /// 那本库时是同一种；同一本库里没有的目标是悬空。哪一种都留下那一笔，`POD` 答的 0 不会和
    /// 「取到了」长得一样。
    #[test]
    fn pod_through_a_state_host_says_where_the_chain_left_the_state() {
        let pipe_part = RefNo::new(24_384, 30);
        let support_far = RefNo::new(24_384, 31);
        let support_gone = RefNo::new(24_384, 32);
        let support_on_tray = RefNo::new(24_384, 33);
        let tray = RefNo::new(24_384, 34);
        let gone = RefNo::new(24_384, 99);
        let spec_elsewhere = RefNo::new(20_734, 5);
        let target_elsewhere = RefNo::new(20_734, 6);
        assert_eq!(pipe_part.dbno(), gone.dbno());
        assert_ne!(pipe_part.dbno(), spec_elsewhere.dbno());

        let support = |refno, target| Element {
            refno,
            noun: SUPPORT_ANCILLARY,
            owner: None,
            attrs: vec![(COMPONENT_REFERENCE, DescriptorValue::RefNo(target))],
        };
        let state = Elements(vec![
            Element {
                refno: pipe_part,
                noun: "ATTA",
                owner: None,
                attrs: vec![("LSTU", DescriptorValue::RefNo(spec_elsewhere))],
            },
            support(support_far, target_elsewhere),
            support(support_gone, gone),
            support(support_on_tray, tray),
            Element {
                refno: tray,
                noun: "CTRAY",
                owner: None,
                attrs: vec![],
            },
        ]);
        let broke_at = |design| {
            let env = state.env(design);
            assert_eq!(
                env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
                Some(0.0)
            );
            let miss = env
                .pipe_outside_diameter_miss()
                .expect("管没取到，留下一笔");
            assert_eq!(miss.stand_in, PipeOutsideDiameterStandIn::Zero);
            miss.broke_at
        };

        assert_eq!(
            broke_at(pipe_part),
            PipeOutsideDiameterBreak::ChainBroken {
                holder: pipe_part,
                attribute: "LSTU",
                spec: spec_elsewhere,
            }
        );
        assert_eq!(
            broke_at(support_far),
            PipeOutsideDiameterBreak::ReferenceOutOfSession {
                target: target_elsewhere
            }
        );
        assert_eq!(
            broke_at(support_gone),
            PipeOutsideDiameterBreak::ReferenceDangling { target: gone }
        );
        assert_eq!(
            broke_at(support_on_tray),
            PipeOutsideDiameterBreak::TargetHasNoTube {
                target: tray,
                noun: "CTRAY".to_string(),
            }
        );
    }

    // ---- 保温选件链上读不出的成员 ---------------------------------------------

    /// 每个答案都写死的设计侧宿主，只为摆出「成员在成员表里、记录却读不出」：真库上摆不出这样的成员，
    /// 状态宿主遇到它又是直接换不过去。`noun` 是 `None` 的元素就是读不出的那一只。
    struct Canned<'w> {
        world: &'w [CannedElement],
        refno: RefNo,
    }

    struct CannedElement {
        refno: RefNo,
        noun: Option<&'static str>,
        attrs: Vec<(&'static str, DescriptorValue)>,
        members: Vec<RefNo>,
    }

    impl Canned<'_> {
        fn readable(&self) -> Result<&CannedElement, DbElementError> {
            self.world
                .iter()
                .find(|element| element.refno == self.refno && element.noun.is_some())
                .ok_or_else(|| DbElementError::Parse {
                    refno: self.refno,
                    detail: "夹具里这只元素读不出".to_string(),
                })
        }
    }

    impl<'d, 'w: 'd> DesignHost<'d> for Canned<'w> {
        fn refno(&self) -> RefNo {
            self.refno
        }

        fn noun_name(&self) -> Option<String> {
            self.readable().ok()?.noun.map(str::to_string)
        }

        fn attribute(&self, name: &str) -> Result<Option<DescriptorValue>, DbElementError> {
            Ok(self
                .readable()?
                .attrs
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, value)| value.clone()))
        }

        fn number(
            &self,
            _name: &str,
            _env: &dyn ParamEnv,
        ) -> Result<AttributeNumber, DbElementError> {
            self.readable().map(|_| AttributeNumber::Unset)
        }

        fn attribute_names(&self) -> Result<Vec<String>, DbElementError> {
            Ok(self
                .readable()?
                .attrs
                .iter()
                .map(|(name, _)| name.to_string())
                .collect())
        }

        fn has_attribute(&self, name: &str) -> Result<bool, DbElementError> {
            Ok(self.attribute_names()?.iter().any(|known| known == name))
        }

        fn uda_by_key(&self, _key: u32) -> Result<Option<DescriptorValue>, DbElementError> {
            self.readable().map(|_| None)
        }

        fn reference(&self, name: &str) -> Result<Option<RefNo>, DbElementError> {
            Ok(match self.attribute(name)? {
                Some(DescriptorValue::RefNo(refno)) if refno.is_valid() => Some(refno),
                _ => None,
            })
        }

        fn owner(&self) -> Result<Option<RefNo>, DbElementError> {
            self.readable().map(|_| None)
        }

        fn members(&self) -> Result<Vec<RefNo>, DbElementError> {
            Ok(self.readable()?.members.clone())
        }

        fn host_for(&self, refno: RefNo) -> Option<Box<dyn DesignHost<'d> + 'd>> {
            Some(Box::new(Canned {
                world: self.world,
                refno,
            }))
        }

        fn element_exists(&self, refno: RefNo) -> Result<bool, DbElementError> {
            Ok(self.world.iter().any(|element| element.refno == refno))
        }

        fn uda_catalog(&self) -> Option<&crate::uda_catalog::UdaCatalog> {
            None
        }
    }

    /// 保温规格名下有一只成员的记录读不出：`IPARAM` 答不上，不是零保温。
    ///
    /// [`DbElementParamEnv::iparam`] 的约定是「解析 / 跨库读取错误保留为 `None`，不能把数据库缺失伪装成
    /// 零保温」。选件链逐个成员问 noun：读不出的成员如果被当成「不是 `TEXT` 的成员」留在候选里，
    /// 链就在它身上静静地停下，`IPARAM 1` 答成 0。
    #[test]
    fn an_unreadable_member_on_the_insulation_chain_is_not_zero_insulation() {
        let design = RefNo::new(24_384, 40);
        let spec = RefNo::new(24_384, 41);
        let unreadable = RefNo::new(24_384, 42);
        let world = [
            CannedElement {
                refno: design,
                noun: Some("ELBO"),
                attrs: vec![("ISPE", DescriptorValue::RefNo(spec))],
                members: vec![],
            },
            CannedElement {
                refno: spec,
                noun: Some("SPEC"),
                attrs: vec![],
                members: vec![unreadable],
            },
            CannedElement {
                refno: unreadable,
                noun: None,
                attrs: vec![],
                members: vec![],
            },
        ];
        let env = DesignHostParamEnv::with_design_host(
            Some(Box::new(Canned {
                world: &world,
                refno: design,
            })),
            None,
        );

        assert_eq!(env.iparam(1), None);
    }

    /// 对照：同一条链，规格名下没有可选的成员时是零个保温参数，`IPARAM 1` 是 0——上一条拦的不是这个。
    #[test]
    fn an_insulation_spec_with_no_choice_is_zero_insulation() {
        let design = RefNo::new(24_384, 50);
        let spec = RefNo::new(24_384, 51);
        let world = [
            CannedElement {
                refno: design,
                noun: Some("ELBO"),
                attrs: vec![("ISPE", DescriptorValue::RefNo(spec))],
                members: vec![],
            },
            CannedElement {
                refno: spec,
                noun: Some("SPEC"),
                attrs: vec![],
                members: vec![],
            },
        ];
        let env = DesignHostParamEnv::with_design_host(
            Some(Box::new(Canned {
                world: &world,
                refno: design,
            })),
            None,
        );

        assert_eq!(env.iparam(1), Some(0.0));
    }

    #[test]
    fn direction_angle_rejects_distance_typed_design_param_and_lookup_distinguishes_no_array() {
        let wall = RefNo::new(24_384, 60);
        let fitting = RefNo::new(24_384, 61);
        let state = Elements(vec![
            Element {
                refno: wall,
                noun: "STWALL",
                owner: None,
                attrs: vec![("DESP", DescriptorValue::RealArray(vec![500.0]))],
            },
            Element {
                refno: fitting,
                noun: "FITT",
                owner: Some(wall),
                attrs: vec![
                    ("DESP", DescriptorValue::RealArray(vec![90.0, 45.0])),
                    (
                        "UNIPAR",
                        DescriptorValue::WordArray(vec![DIST_TYPE, NONE_TYPE]),
                    ),
                ],
            },
        ]);
        let env = state.env(fitting);

        // Build `X ( ATTRIB DESP[n] ) Z`: DESP[1] (DIST) fails and DESP[2] (unitless) yields +45° turn.
        let desp = i32::from_ne_bytes(e3d_attlib::db1_hash("DESP").to_ne_bytes()) as u32;
        let ptcd_for = |exp_word: u32| -> [u32; 24] {
            [
                24,
                5,
                2,
                22,
                11,
                17,
                1,
                101,
                6,
                0,
                0,
                exp_word,
                0,
                0,
                106,
                2,
                desp,
                u32::MAX,
                u32::MAX,
                0,
                1601,
                1701,
                15,
                61,
            ]
        };
        let ptcd_desp1 = ptcd_for(1_073_742_847);
        let ptcd_desp2 = ptcd_for(1_073_742_848);
        assert_eq!(crate::record::direction_spec::direction(&ptcd_desp1, &env), None);
        let turned = crate::record::direction_spec::direction(&ptcd_desp2, &env)
            .expect("unitless DESP[2] angle resolves");
        let root_half = 0.5_f64.sqrt();
        assert!((turned[0] - root_half).abs() < 1e-12);
        assert!((turned[2] - root_half).abs() < 1e-12);
        assert_eq!(
            env.lookup_parameter_attribute(&AttribRef::subscripted("ODES", 1.0)),
            ParameterLookup::NoArray
        );
        assert_eq!(
            env.lookup_parameter_attribute(&AttribRef::subscripted("DESP", 9.0)),
            ParameterLookup::OutOfRange
        );
    }
}
