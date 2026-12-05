# E3D core.dll DRAFT 模块逆向架构文档

本文档基于 IDA Pro 数据库 `D:\ida_scratch\plant3\core.dll.i64`（32 位 x86，Image Base `0x5170000`）的反编译与动态符号维护结果编写。
文档阐述 `core.dll` 内部与 E3D DRAFT（PADD）及二维图形引擎相关的五层实现逻辑，并记录已持久化的 IDA 符号维护清单。

---

## 1. 模块边界与五层总体架构

### 1.1 core.dll 与 Core3D.dll 的职责边界

E3D DRAFT 功能在二进制层面拆分在两个 DLL 中。
交互式制图命令、视图更新与标注引擎（如 `sheetman`、`updview`、`buildanno`、`annotate`、`dimact`、`intext`、`replib`、`cpsman`）位于 `Core3D.dll`。
`core.dll` 负责底层的数据库类型注册、PADD 图文件命名与管理、`cpslib` 图纸生命周期管理、Wigwam / GTIGS 二维图形内核、`fmdevice` 工作站颜色系统以及 `H-list` 内存与块存储引擎。

需要与 DABACON 写路径中的 `RecordDraft`（DB4 元素暂存区，60 字节内存块结构）区分。
DB4 `RecordDraft` 属于通用数据库事务提交机制，与 DRAFT 制图模块无关。

### 1.2 五层架构总览

```mermaid
flowchart TD
    APP["Core3D.dll 上层 DRAFT 命令 (sheetman / updview / dimact)"] --> B
    APP --> C
    APP --> D_EXP

    subgraph LayerA["Layer A (C++ DB / ADM Facade)"]
        A1["DB_DatabaseTypes::LoadDatabaseTypes_Generated (0x5A2A4D0)"]
        A2["DB_DraftTreeDefinition::firstMember / next"]
        A3["ADM_Upgrade* (0x5A792A0 / 0x5A7AA30 / 0x5A523E0)"]
    end

    subgraph LayerB["Layer B (PADD Utilities / filelib / admutil / rcf5)"]
        B["paddbutilities (DRFNAM / DRFTYP / PADDRF / PADFIL)"]
        B2["filelib (PICDRF / CRPATP / CRFLNM / PICFIL / GETSUF)"]
        B3["admutil (ADPADD / LCPDRF / PADDEL / PADPUR / PICDFN)"]
        B4["rcf5 协调桥 (JJUPIC / JJSEG / JJSVGP / JJLDPC / SPLINX)"]
    end

    subgraph LayerC["Layer C (cpslib 图纸描述与文件管理)"]
        C["CMINIT / CMCRSH / CMFDSH / CMGTPF / CMHEAD / CMCHPV / CMLSPF"]
        C2["分段用户数据桥 (CMGTUD / CMPTUD / CMQSGU / CMSSGU / LCMGUD)"]
    end

    subgraph LayerD["Layer D (Wigwam / GTIGS 二维图形引擎)"]
        D_EXP["G* 导出 API (GDFPIC / GDFSEG / GOPTXS / GSVPI0 / GRTPH0 / GRTPC0 / GRTPI0)"]
        D_DISP["核心分发器 (0x54DC674 存储 / 0x54D9F04 图元 / 0x54EE498 属性)"]
        D_ENG["TEXT1 / TEXT2 编解码, 命中测试, 遍历渲染, 矢量字体引擎"]
        D_EXP --> D_DISP --> D_ENG
    end

    subgraph LayerE["Layer E (fmdevice & H-list 存储底座)"]
        E1["fmdevice (FWSBEG / FWSCOL 365 色表 / FWSQGN / FMDFPG)"]
        E2["H-list 引擎 (HCRTAR / HCRTEL / HINSEL / HQTREE / HWDBIR / HRDBIR)"]
        E3["FH 文件块层 (FHDBWN / FHDBRN, 128 字节记录)"]
        E2 --> E3
    end

    A1 --> A2
    B --> B2
    B3 --> B2
    B4 --> C
    B4 --> D_EXP
    C --> D_EXP
    C --> E2
    D_ENG --> E1
    D_DISP --> E2
```

---

## 2. Layer A (C++ DB / ADM Facade)

Layer A 负责向 DABACON 内核注册 Draft 数据库类型、定义层次树导航规则，并执行数据库模块升级。

### 2.1 数据库类型注册

| 函数名 | 地址 | 关键行为 |
| :--- | :--- | :--- |
| `DB_DatabaseTypes::LoadDatabaseTypes_Generated` | `0x5A2A4D0` | 注册 DB Type `7`，名称 `"Draft"`，描述 `"Draft database"`，代码 `"PADD"`，哈希 `613132`（`0x95B0C`），初始节点 `"DEPT"`，模板文件 `"padvir"`，`HasDrawings=1`，`hasLinkedDocs=0` |
| `DB_DatabaseType::HasDrawings` | `0x5A29790` | 读取对象偏移 `this + 201` 布尔标记，对 `PADD` 类型返回 `true` |

### 2.2 Draft 树导航

`DB_DraftTreeDefinition` 通过三个虚函数实现 Draft 树结构遍历。
`firstMember`、`next(elem, root, dir)` 与 `next(elem)` 分别处理不同层次状态。

| 方法 | 地址 | 职责 |
| :--- | :--- | :--- |
| `firstMember` | `0x5952EA0` | 查询 `ATT_SPSF` 属性，若有效则标记 `this + 4 = 1` 并返回目标引用，否则回退调用 `DB_Element::dabFirstMember` |
| `next(elem, root, dir)` | `0x5953130` | 若元素为 `NOUN_SPST` 且 `this + 4` 非零则递归分派，否则当 `DB_Noun::psNext` 非零时调 `DB_Element::next`，否则调 `DB_Element::dabFindMember(..., 11547609, dir)` |
| `next(elem)` | `0x59531C0` | 若元素为 `NOUN_SPST` 且 `this + 4` 非零则读取 `ATT_SHRF` 并复位 `this + 4 = 0` 后取 `dabFirstMember`，否则调 `DB_Element::dabNext` |

### 2.3 ADM 升级钩子

| 函数名 | 地址 | 职责 |
| :--- | :--- | :--- |
| `ADM_UpgradeDraftWriteInTags::execute` | `0x5A792A0` | 通过 `0x5A94380` 为 Draft 数据库写入 `"RW"` 读写标记 |
| `ADM_UpgradeSetupDrawModule::execute` | `0x5A7AA30` | 在 Admin DB 创建模块 `40`（`DRAW*`），设置 `RUNF` 为 `/%PMLUI%/DRA/ADMIN/START` 与 `/%AVEVA_DESIGN_EXE%/draw` |
| `adm_upgrade_marine_drafting_module` (`sub_5A523E0`) | `0x5A523E0` | 将 Marine `HULLDRAFTING*` 升级为 `/MARINEDRAFTING*`，设置启动路径 `/%PMLUI%/MDRA/ADMIN/START` 与 `/%AVEVA_DESIGN_EXE%/mardra` |
| `db_upgrade_marine_padd_descr_1..3` | `0x5A529A0` / `0x5A52A30` / `0x5A52A90` | 返回 Marine PADD 升级项的描述对象，挂接在 `DB_Upgrades::Init`（`0x5A519B0`）注册链中 |

---

## 3. Layer B (PADD 工具集、图文件命名与管理同步)

Layer B 围绕 DRAFT 数据库元素的外部图形文件（Picture File）提供类型映射、路径构造、属性求值、管理员清理/拷贝与 `rcf5` 协调逻辑。

### 3.1 paddbutilities 与图类型映射

`DRFNAM`（`0x53A9DF0`）先调用 `padd_drftyp_get_pic_types`（`0x53AA1D8`，源码标记 `"paddbutilities/DRFTYP"`）根据元素 Noun 哈希解析关联的图类型列表，再调用 `PADDRF`（`0x53A9FB4`）生成具体外部文件名。

对 `0x53AA1D8` 中 8 个常量整数执行 AVEVA Base-27 解码（减去 `27^4 = 531441` 偏置），得到完整 Noun 映射关系。

| 常量哈希 | 十进制值 | 解码 Noun | 额外数据库开关判定 | 返回 Pic Type ID |
| :--- | :--- | :--- | :--- | :--- |
| `0x9AB88` | `633736` | `SHEE` | `LCMPFR` 为真加 `1`，额外整型属性非零加 `8` | `1`, `8` |
| `0xD9485` | `889989` | `OVER` | `LCMPFR` 为真加 `1` | `1` |
| `0x60F9892` | `101685394` | `SCDIAG` | 按格式属性 `0/1/2` 选 `4/9/17`，末尾追加 `7` | `4`/`9`/`17`, `7` |
| `0xC3021BB` | `204480955` | `SCSTEN` | 按格式属性 `0/1/2` 选 `5/10/18` | `5`/`10`/`18` |
| `0xE2267A5` | `237135781` | `SCTEMP` | 按格式属性 `0/1/2` 选 `6/11/19` | `6`/`11`/`19` |
| `0x11C16F40` | `297889600` | `DSINST` | 属性校验出错后返回 `12` | `12` |
| `0xAD15A85` | `181492357` | `DSTMPL` | 属性校验出错后返回 `13` | `13` |
| `0x10E51FFF` | `283451391` | `REVISS` | 格式值 `0` 返回 `14`，`1` 返回 `15,16`，`2` 返回 `20,16` | `14` / `15,16` / `20,16` |

Layer B 中的其余 `paddbutilities` 核心函数如下。

| 函数名 | 地址 | 作用 |
| :--- | :--- | :--- |
| `CMEXFI` / `padd_dbexfi_resolve_ext_file_no` | `0x53AA67C` / `0x53AAA6C` | 获取外部文件编号 `EXFI`，若为 `0` 则回退为 `10000 * dbno` |
| `LCMPFR` | `0x53AA794` | 校验复合视图与图框属性（`DGETI`/`DGETL`/`DGETIT`/`DFINDI`） |
| `padd_padcre_init_drawing_attrs` | `0x55C3A0C` | 初始化新建 DRAFT 元素的绘图默认属性 |
| `CMARNO` / `padd_dpropg_is_paged_pic_type` | `0x55C3B08` / `0x55C3B70` | 归档号查询，以及判断图类型是否为分页类型（`*a1 == 1 || 7 || 16`） |
| `padd_pvnown_collect_pvno_owners` | `0x55C3C00` | 通过 `DGETHI` 与 `DSWOLD` 回溯会话历史收集 `PVNO` 版本归属 |
| `padd_padfil_collect_pic_files` | `0x55C3E38` | 使用 `GATINT` 收集元素关联图类型并调用 `padd_padfln_format_pic_filename` |
| `padd_lpdelm_is_drawing_elem` / `LPOELM` | `0x55C40FC` / `0x55C4184` | 绘图元素与所属节点谓词 |
| `padd_padfln_format_pic_filename` | `0x55C420C` | 对第 `1` 页或分页类型（`7`/`16`）调用 `PICDRF`，写入输出 `H-list` |

### 3.2 filelib 路径与 20 类图文件格式表

`CRPATP`（`0x5582558`）先通过 `CRFLDR` 生成目录前缀，再调用 `CRFLNM`（`0x52664E8`）按图类型索引（`1..20`）格式化文件名 `<prefix><ref0>-<ref1>-<exfi>-<arno>[-P<page>].<ext>`。
`PICFIL`（`0x55EF26C` 调 `filelib_picfil_build_pic_path` `0x55EF2C8`）会在写模式 `"W"` 下通过 `SYUNIQ` 追加唯一后缀 `-<uniq>`。

通过检查 `.rdata` 表 `aPicDwgDwgDiaSt`（`0x613BD80`）、`dword_5FCE520`（`PAGEFI`）、`dword_5FCE580`（3 字扩展名数组）与 `aPdmsdwg`（`0x5FCE6E0`），可还原完整参数表。

| 工具函数 | 地址 | 关键数据来源与说明 |
| :--- | :--- | :--- |
| `PICDRF` | `0x5584DAC` | 使用 `aMmmvvvvdvvvdtr_0`（`0x613BCF0`，20 字符前缀 `"MMMVVVVDVVVDTRRRVVVR"`）调用 `CRPATP` |
| `CRFLNM` | `0x52664E8` | 当 `dword_5FCE520[type-1] & 1` 非零且页号非负时追加 `"-P<page>"`，支持的扩展名涵盖 `dwg`、`pdmsdwg`、`vdx`、`vsx`、`vtx`、`svg`、`sdb`、`vsd`、`vss`、`vst`、`xlx`、`xlsx`、`vsdx`、`vssx`、`vstx` |
| `PAGEFI` | `0x5266F6D` | 仅索引 `7` 与 `16` 在 `dword_5FCE520` 中为 `0xFFFFFFFF`（启用分页后缀） |
| `filelib_getsuf_get_pic_suffix` | `0x5587760` | 读取图类型前缀缩写（`PIC`、`DWG`、`DIA`、`STE`、`TPL`、`DRG`、`DFLTS`）及目录代码 |
| `filelib_fionew_create_file` | `0x5587E70` | 以模式 `2/3/5` 调用 `FHFIND` 与 `FIMAP` 创建外部二进制文件 |
| `filelib_flnglb_build_global_filename` | `0x558C118` | 为 AVEVA Global 卫星站构造带站点标识符的图文件路径 |

### 3.3 跨模块挂接、admutil 管理簇与 rcf5 协调器

* **属性与导出钩子** 由 `adm_drafpg_register_draft_att_hooks`（`0x53B5ECE`）注册，涵盖 `DRAFIL`（`0x51D9A01`）、`DRAVLO`（`0x51D9C92`，匹配属性哈希 `88408539` `ISPICF`）与 `DRAFNA`（`0x51D9813`）。
* **查询、备份与 Global 同步** 包括 `QADRFF`（`0x5271B0C`）、`QADRFL`（`0x5273808`）、`datal_drfbac_export_drawing_files`（`0x53683B8`，输出 `"LOADDRAWINGS ..."` 并拷贝文件）、`select_evadrf_eval_draft_attr`（`0x53891D8`）、`globalutil_gdrfto_export_padd_refs`（`0x5408AE4`）、`globalutil_gdrffr_import_padd_refs`（`0x5409990`）与 `filelib_drfglb_resolve_global_pic_path`（`0x5588388`）。
* **admutil 管理簇** 涵盖 `0x542372D..0x5425E7A` 的 10 个函数（`ADPADD`、`ADPAD2`、`LCPDRF`、`PADCPF`、`DRFCER`、`PADDL2`、`PADDEL`、`PADPUR`、`PADDLF`、`PADPIC`）与路径辅助 `admutil_picdfn_build_pic_filename`（`0x5431756`），负责 PADD 文件批量拷贝、删除与孤立文件清理。需要说明，相邻的 `0x5422631` 属于通用数据库填充函数 `admutil/INFILL`，不属于 PADD 簇。
* **rcf5 图形与数据库协调桥** 首先通过 `rcf5_splinx_init_pic_hlist_and_wigwam`（`0x5440C6E`）初始化 `"Picture file use"` 树区、`CMINIT` 与 Wigwam。接着由 `rcf5_jjupic_reconcile_sheet_pic`（`0x543F6C4`）通过 `rcf5_jjldpc_load_sheet_pic`（`0x5440A91`）加载图纸并递归遍历分段树调用 `rcf5_jjseg_reconcile_segment_refs`（`0x543F9B9`）。该过程依据用户数据中的元素 Noun（`GEOM` `798397`、`PPTS` `920446`、`PLIN` `813904`、`DESI` `722578`、`SYTM` `802594`）重绑定主段或更新坐标，最后由 `rcf5_jjsvgp_save_reconciled_pic`（`0x5440628`）回写磁盘。

---

## 4. Layer C (cpslib 图纸描述与图文件生命周期)

`cpslib` 是 PADD 数据库元素与 Wigwam 内存图树之间的中间管理层，维护当前会话的图纸列表与底层 `PIC` 目录状态。

### 4.1 全局状态与可写目录探测

* **状态全局变量** 包括 `g_cps_hlist_area_id`（`0x6B17E50`）、`g_cps_sheets_root_elem`（`0x6B17E54`）、`g_cps_active_sheet_flag`（`0x6B7AA84`）、`g_cps_active_sheet_id`（`0x6B7AA88`）与 `g_cps_sheet_mode`（`0x6B7AA94`）。
* **工作目录探测** 由 `cps_lcmdir_resolve_pic_dir`（`0x5594BBC`）读取环境变量路径并调用 `cps_lcmdi1_probe_pic_dir_writable`（`0x5597410`）。探测过程会依次尝试创建并删除 `DB0JUNK0..31`（最多 32 次）。若开启覆盖层标志且主目录不可写，系统回退探测 `PDMS_Overlays/DB0JUNK0`。底层探测动作由 `cps_lcmcf1_probe_junk_file`（`0x5598868`）完成。

### 4.2 图纸描述符、头校验与分段用户数据桥

| 函数名 | 地址 | 核心逻辑 |
| :--- | :--- | :--- |
| `CMINIT` / `CMRTAE` / `CMGTPS` | `0x559729C` / `0x55973CE` / `0x5597E00` | 初始化与查询 `g_cps_hlist_area_id` 及 `g_cps_sheets_root_elem` |
| `CMCRSH` / `CMFDSH` | `0x55951B4` / `0x559508C` | 按 DB Ref 查找或创建图纸 H-list 描述符，写入 `EXFI`、`ARNO`、`PVNO`、`MDBPRJ`、纸张尺寸（`CMPTSZ`）并挂载到 `g_cps_sheets_root_elem` |
| `CMGTPF` | `0x55960CC` | 调用 `PICFIL` 拼装路径，按模式 `"NEW"` / `"UNK"` / `"OLD"` 执行 `FIONEW` / `FIOPEN` / `FIOXST`，并在新建文件成功后回写数据库 `EXFI` 与 `ARNO` 属性 |
| `CMHEAD` / `cps_cmheax_format_pic_header` | `0x55967D4` / `0x5597A7C` | 从图纸描述符提取 `(ref0, ref1, pvno, exfi, arno)` 格式化为空格填充的 32 字节标准头字符串 |
| `CMCHPV` | `0x5596BF0` | 调用 `GRTPH0` 读取磁盘图文件头并与 `CMHEAD` 比对（先全长 32 字节匹配，失败再尝试 18 字节前导匹配） |
| `CMLSPF` / `CMDLGP` / `CMCLWP` | `0x5596908` / `0x5595834` / `0x5597120` | 按 `"KEEP"` / `"DELETE"` 关闭或 `FUDEL` 物理文件、调用 `GDLPIC` 释放图形句柄及复位活动工作区 |
| `CMGTUD` / `CMPTUD` / `LCMGUD` | `0x5595980` / `0x5595AEC` / `0x5617F30` | 通过 `GQUSGD` / `GSTSGD` 在 Wigwam 分段的用户数据区读写 3 字数据库关联记录（2 字 DB Ref + 1 字标签），`LCMGUD` 返回长度是否 `>= 3` |
| `CMQSGU` / `CMSSGU` | `0x5595C28` / `0x5595DA8` | 查询或以 `+3` 字偏移编辑分段用户数据切片，`"REP"` 转 `cps_cmriud_replace_seg_userdata`，`"INS"` 转 `cps_cmiuid_insert_seg_userdata`，`"DEL"` 转 `cps_cmdlud_delete_seg_userdata` |

---

## 5. Layer D (Wigwam / GTIGS 二维图形引擎)

Wigwam（源码标识涵盖 `GTIGS` / `WIGWAM Area 1`）是 `core.dll` 的二维矢量绘图内核，将图片、分段、图元分组、变换矩阵与矢量字体全部存放在 H-list 树中。

### 5.1 引擎初始化、守卫与三大中央分发器

`ww_init_wigwam_engine`（`0x54D2FC0`）创建 H-list 区域 `g_ww_hlist_area_id`（`0x72A2000`，标签 `"WIGWAM Area 1"`，错误回调 `ww_hlist_error_callback` `0x54D353A`），随后 `ww_init_handle_trees_and_attrs`（`0x54D3D6D`）分配图形句柄树 `g_ww_pic_handle_tree`（`0x72A3090`）、字体句柄树 `g_ww_font_handle_tree`（`0x72A3098`）及整数/实数暂存元素，并初始化 17 项默认图形属性。
外部 `G*` 导出函数统一先调用 `ww_enter_guard_check_state`（`0x54D436D`）校状态机 `g_ww_state_flags`（`0x72A3040`），返回前调用 `ww_exit_guard_flush_errors`（`0x54D418C`）刷新错误环形缓冲区（由 `ww_log_error` `0x54D36ED` 最多缓存 10 条）。

引擎内部通过三个大型 `switch` 分发器执行核心工作。

#### (1) `ww_picture_storage_dispatch`（`0x54DC674`）操作码表

| Opcode | 调用方 | 核心功能与内部操作 |
| :--- | :--- | :--- |
| `1` | `ww_init_wigwam_engine` | 初始化 `g_ww_font_table_elem`、`g_ww_pic_dir_root_elem`、`g_ww_instance_stack_elems`，重置当前图形与游标全局变量 |
| `2` | `GDFPIC` | 创建类型 `2` 的图片根 H-list 并调用 `ww_register_picture_entry`（`0x551C868`）登记（pic_id, root_seg, mode, bbox） |
| `3` | `ww_font_load_from_file` 调用入口 | 调用 `ww_font_load_from_file`（`0x552549C`）从二进制字库加载矢量字体 |
| `4` | `GDFPIB` | 按 pic_id 查找记录并更新 4 个双精度包围盒值 |
| `5`, `12` | 无动作 | 直接返回状态值 |
| `6` | `GSVPI0` | 将当前图片打包为 5 块二进制流写入 `HWDBIR` |
| `7` | `GRTPH0` | 读取块 1 文件头并校验 15 字节魔数 `"Gxxxxxxxx PC 06"`，再读取块 2 文本头字符串 |
| `8` | `GRTPC0` | 校验魔数后读取块 4 目录控制数据（每项按 `8` 字切片） |
| `9` | `GRTPI0` | 依次恢复块 1/4/5 与各段子节点，重建 H-list 树与主段映射 |
| `10` | `0x54C3799`（未导出内部入口，位于 `GRTPC0` 后，`0x54C384C` 调用） | 读取块 3 字体索引表，每条记录 `4` 字 |
| `11` | `0x54C2F71`（未导出内部入口，位于 `GSVPI0` 后，`0x54C2FF6` 调用） | 读取图片包围盒与控制元数据切片（`dword_5D9B968` 起始 `5` 字） |
| `13` | `core.dll` 内无活动调用点（仅作为 `default` 错误分支兜底） | 调用 `ww_log_error` 报告非法存储操作码 |
| `14` | `GSTSGD` | 更新分段第 2 位标志并向分段内写/擦除用户数据区 |
| `15` | `GMASTE` | 复制 `12` 字请求块调用 `ww_hit_test_picture`（`0x551DC7C`）执行图形拾取 |
| `16` | `GDLPIC` | 删除指定图片（或 `*a4 == 0` 时清空全部图片及 `g_ww_pic_dir_root_elem`） |
| `17` | `GQUSGD` | 检查分段第 2 位标志并读取分段用户数据字数组 |
| `18` | `GQUCPS` | 查询当前激活图片及其内部游标位置（`ww_get_current_cursor_pos`） |
| `19` | `GQUREL` | 查询分段树父/子/兄关系（`HQTREE`），返回类型 3 分段或负图片 ID |
| `20` | `GQUSGA` | 调用 `ww_eval_segment_effective_attrs`（`0x552219D`）查询属性 `1..5`（可见性、可拾取性、高亮等） |
| `21` | `GQUSGT` | 调用 `ww_eval_segment_effective_attrs` 查询有效 2D 变换矩阵（6 个 double） |
| `22` | `core.dll` 内无活动调用点（内部切片读取分支） | 按起始偏移与长度切片读取分段用户数据 |
| `23` | `GQUPRA` | 读取图元头 5-bit type（`1..10`）、pen、word count，并对类型 `1`（TEXT1）调用解码 |
| `24` | `GQUTXS` / `GQUPMK`..`GQUBCN` / `GQUSGI` | 读取图元几何点集或 TEXT1/TEXT2 元数据及内容 |
| `25` | `GQUSGM` / `GQUMSG` | 查询主段关联关系及被引用主段 ID |
| `26` | `sub_54BCD14`（`0x54BCD14`） | 按 pic_id 查询 `g_ww_pic_dir_root_elem` 中 `+4` 偏移的包围盒 |
| `27` | `GQUTXE` | 调用 `ww_text1_layout_and_extents`（`0x54E891D`）计算文字包围盒或反向复位状态 |
| `28` | `GQUTXF` | 调用 `ww_font_query_attribute`（`0x5527083`）查询字体度量或字符笔画 |
| `29` | `GQUPGL` | 计算当前或指定分段/分组内图元的索引编号（`ww_prim_offset_to_index`） |

#### (2) `ww_segment_and_prim_dispatch`（`0x54D9F04`）与 `ww_segment_attr_and_edit_dispatch`（`0x54EE498`）

* `ww_segment_and_prim_dispatch`（`0x54D9F04`）负责结构操作与图元写入。
  * 当 `*a2 == 2` 时处理图片/分段/分组命令，覆盖 `1`（`GSTPIC` 选中图片）、`2`（清空激活段与游标）、`5`（`GDFSEG` 创建分段）、`6`（开始或步进图元分组，写入分组头 `| 0x78000000`）、`8`（`GDFSGM` 注册主段映射）、`9`（`GCHSGM` 修改或清除主段映射）、`10`（`GOPSGI` 插入子图片主段实例，累加父分组长度校验 `<= 0xFFFF`）、`13`（`GSTCPA` 定位指定分段/分组/图元为当前写入游标）、`14`（`GSTCPR` 按树关系推进游标）、`15`/`17`（校验分段/分组/图元存在性）、`16`（`GCYSGH` 递归深度复制整个分段子树并清空主段标记）与 `18`（`GSTTXA`）。
  * 当 `*a2 != 2` 时在当前激活分组末尾追加图元。`*a3` 为 `61` 对应 TEXT1（调用 `ww_text1_layout_and_extents` 与 `sub_54E772B`），`69` 对应 TEXT2（调用 `sub_5523467` 与 `sub_54F47DB`），其余分支对应 `62..68` 与 `70` 等几何图元。图元首字高 5 位存储 `1..10` 类型编码，第 2 字高 16 位存画笔属性，低 16 位存字长度。
* `ww_segment_attr_and_edit_dispatch`（`0x54EE498`）以 ASCII 字符为操作码执行分段修改。
  * `'*'`（`GDLSTE`）用于删除整个分段子树并清理主段索引表，或删除分组/单个图元。
  * `'+'`（`GSTSGO`）用于重挂接分段到新父节点并迁移所属图片主段目录条目。
  * `','`（`GCLSEG`）用于清空分段内所有图元与分组。
  * `'-'`（`GCLPGP`）用于删除指定图元分组及其占用的 H-list 区间。
  * `'.'`（`GSTSGA`）按参数 `1..5` 设置分段标志位 `0x01`、`0x02`、`0x80`、`0x100`、`0x200`。
  * `'/'`（`GSTSGT`）操作第 3 位标志（掩码 `0x08`，右移 3 位）对应的 6-double 2D 变换矩阵（支持清除/覆盖/左乘/右乘）。
  * `'0'`（`GSTSGP`）调用 `ww_rewrite_prim_pens_in_range` 重映射图元画笔与颜色编号。
  * `'3'`（`GCYPGP`）调用 `ww_copy_and_transform_prims`（`0x551D27F`）在分段之间变换并拷贝图元。
  * `'5'` 用于就地写入或擦除分段第 `0x40` 标志位关联的用户数据区。

### 5.2 五块式二进制图文件读写时序

```mermaid
sequenceDiagram
    participant Caller as rcf5 / cpslib
    participant WwExp as GSVPI0 / GRTPH0 / GRTPC0 / GRTPI0
    participant Disp as ww_picture_storage_dispatch (0x54DC674)
    participant HL as H-list (HWDBIR / HRDBIR)
    participant FH as FHDBWN / FHDBRN

    Note over Caller,FH: Save Path (GSVPI0 -> Opcode 6)
    Caller->>WwExp: GSVPI0(file_tok, header_32, seg_ids)
    WwExp->>Disp: dispatch(opcode=6)
    Disp->>HL: HWDBIR Block 1 (5B magic + 15W ASCII Header + Offsets)
    Disp->>HL: HWDBIR Block 2 (String Header / User Text)
    Disp->>HL: HWDBIR Block 3 (Filtered Font Table from g_ww_font_table_elem)
    Disp->>HL: HWDBIR Block 4 (8-word Segment Directory Index)
    loop Each Segment in Directory
        Disp->>HL: HWDBIR Segment H-list Payload
        Disp->>HL: Update Block 5 TOC & Rewrite Block 1/4 Header
    end
    HL->>FH: FHDBWN (128-byte blocks)

    Note over Caller,FH: Load Path (GRTPH0 / GRTPC0 / GRTPI0 -> Opcodes 7, 8, 9)
    Caller->>WwExp: GRTPH0(file_tok) -> dispatch(7)
    Disp->>HL: HRDBIR Block 1 & validate "Gxxxxxxxx PC 06"
    Disp->>HL: HRDBIR Block 2 (header_32)
    Caller->>WwExp: GRTPC0(file_tok) -> dispatch(8)
    Disp->>HL: HRDBIR Block 4 (Segment Dir) [Opcode 10 @ 0x54C3799 reads Block 3 Fonts]
    Caller->>WwExp: GRTPI0(file_tok, pic_id) -> dispatch(9)
    Disp->>HL: HRDBIR Block 5 & Rebuild H-list Segment Tree
    Disp->>HL: Register Master Links in g_ww_pic_dir_root_elem
```

### 5.3 TEXT1 / TEXT2、命中测试、渲染与矢量字库

* **TEXT1 与 TEXT2 编码** 由两组编解码器组成。`ww_text2_encode_rich_runs`（`0x54F1B00`）将对齐与字体槽打包进混合基数整数（系数 `47185920`、`737280`、`11520`、`180`、`36`、`6`），随后解析 `B/b`（加粗开关）、`I/i`（斜体开关）、`U/u`（下划线）、`O`（上划线）、`N`（重置）、字体槽切换及上下标转义段并写入图元。`ww_text2_decode_rich_runs`（`0x54F39D9`）逆向还原转义字符流。旧版 TEXT1 由 `ww_text1_encode_string`（`0x54E57B7`）、`ww_text1_decode_string`（`0x54E77BD`）与 `ww_text1_layout_and_extents`（`0x54E891D`）处理。
* **图形命中测试** 由 `ww_hit_test_picture`（`0x551DC7C`）与 `ww_hit_test_scan_primitives`（`0x551F228`）执行。遍历分段时维护嵌套主段调用栈 `g_ww_instance_stack_elems`，并按图元类型执行几何拾取（`1/10` 旋转文本盒、`2` 标记点、`3` 折线分段距离、`4` 圆弧/贝塞尔、`5/8` 多边形射线奇偶法、`7/9` 曲线多边形求根）。
* **遍历渲染** 由 `ww_render_picture_by_id`（`0x5520B0A`）发起，经 `ww_render_segment_tree`（`0x5520E4E`）、`ww_render_segment_node`（`0x552100E`）、`ww_render_prim_group`（`0x55215CB`）到达 `ww_render_prim_range`（`0x552173B`），通过驱动回调 `sub_5B8F020` 输出图元包与子图片实例。
* **矢量字体引擎** 由三部分组成。`ww_font_load_from_file`（`0x552549C`）利用 `ww_read_fh_blocks_to_hlist`（`0x54D9AD2`）将字库索引表与笔画数据读入 `g_ww_font_table_elem`。`ww_font_select_active_set`（`0x55263E9`）装配 `4` 个主字体槽与 `4` 个回退槽。`ww_font_query_attribute`（`0x5527083`）响应字体名称、字形存在性及轮廓点集查询。

---

## 6. Layer E (fmdevice 与 H-list 存储底座)

### 6.1 fmdevice 工作站与 365 色逻辑调色板

* **启动与线型初始化** 由 `FWSBEG`（`0x533A5C4`）完成。函数先由 `UQPD3D` 与掩码参数计算 `g_graphics_mode_mask`，调用 `UIINIT` / `UIGTDP`，为 `1..12` 号线宽注册 5 种线型（`THIN, SOLID`、`THIN, DASH`、`THIN, DOT`、`THIN, CHAIN`、`THIN, LDASH`，基准编号为 `5120+i`、`5132+i`、`5144+i`、`5156+i`、`5168+i`）。最后依据 `AVEVA_NO_DOTNET_TTY`、`MF_APPSERVER`、`AVEVA_GPU_ENABLE_CACHE` 与 `AVEVA_GPU_CACHE_SIZE_PERCENT` 启动 SGL（`GLSTST` / `GLSOPT`）。
* **365+ 逻辑颜色表** 在 `FWSCOL`（`0x533B140`）中建立。函数基于静态表 `aGrey` 与 `g_fmdev_colour_rgb_table`（`0x5FFF220`）依次注册 `1..16` 基础色、`17..272` 256 级 RGB 立方体色、`61` 个映射到 RGB 索引的具名色、`305..365` 具名色别名，以及高亮与背景专用颜色。
* **能力查询与页面定义** 由 `fmdev_fwsqgn_query_graphics_info`（`0x533BA4A`）查询设备几何特性，由 `fmdev_fmdfpg_define_page`（`0x533E624`）拼接页面配置并转发给 UI 驱动 `sub_5B8F190`。

### 6.2 H-list 内存区域与块记录引擎

`H-list` 是 `cpslib` 与 Wigwam 共用的统一树表与变长数组引擎，所有对外与内部实现位于 `0x5CBA110..0x5CBF150`。

* **核心数据结构** 包含全局区域表与树节点链接。
  * 全局区域表 `g_hlist_area_table`（`0x6B1AA90`）包含 128 个槽位，槽 `0` 指向空哨兵 `g_hlist_null_area_desc`（`0x6B1AC94`），有效区通过 `HCRTAR`（`0x5CBAA40`）分配 `56` 字节（`0x38`）区域描述符。
  * 每个元素在 `hlist_alloc_element_slot`（`0x5CBBCA0`）中占用 `28` 字节固定描述符。若区域标志 `*(area + 52) & 1` 开启树模式，额外分配 `16` 字节树链接节点（`next`、`prev`、`parent`、`firstChild`，索引低 24 位以 `& 0xFFFFFF` 掩码存储）。元素槽位按 `2` 倍容量扩容，上限为 `0x1000000`。
* **错误码与持久化** 通过错误串与记录分片驱动。
  * `g_hlist_last_err_code`（`0x6B1AC90`）保存最近错误字符串（`"ELM"`、`"ARE"`、`"EOD"`、`"BOD"`、`"MEM"`、`"IRL"`、`"NWD"`、`"FHE"`）。
  * `hlist_write_db_records`（`0x5CBD6B0`，`"HWDBIR"`）与 `hlist_read_db_records`（`0x5CBD9D0`，`"HRDBIR"`）将 H-list 槽位中的双字对计数转换为 32 位词数，按 `2 * *word_cnt_ptr / *words_per_rec` 与 `2 * *word_cnt_ptr % *words_per_rec` 分片调用 `FHDBWN` / `FHDBRN`（默认每记录 `*words_per_rec = 32` 对应 128 字节记录块），尾部不足整块时补零拷贝写回。

---

## 7. IDA Pro 数据库维护清单与可复现验证

所有符号重命名、局部变量恢复与注释均直接写入并保存至 `D:\ida_scratch\plant3\core.dll.i64`，修改前备份位于 `D:\ida_scratch\plant3\backup-20261204-pre-draft-writeback\core.dll.i64`。

### 7.1 冷重启持久化验证结果

关闭全部常驻 `idalib` 会话后，通过冷启动 `ida-bridge exec-idb` 执行验证脚本 `verify_persistence.py`，实测统计如下。

| 维护类别 | 冷重启校验结果 | 说明 |
| :--- | :--- | :--- |
| 重命名 `sub_*` 函数 | `149 / 149` | 覆盖 Layer A (`4`)、Layer B (`34`)、Layer C (`9`)、Layer D (`66`)、Layer E (`36`) |
| 重命名全局变量 | `38 / 38` | `g_cps_*` (`5`)、`g_hlist_*` (`3`)、`g_ww_*` (`29`)、`g_fmdev_*` (`1`)，并附带 `38` 条 `[DRAFT]` 数据注释 |
| 函数头注释 (`set_func_cmt`) | `222 / 222` | 覆盖 `149` 个重命名函数与 `73` 个关键导出函数，并保留原有非 `[DRAFT]` 注释（如 `FWSBEG`） |
| Hex-Rays 局部变量/参数重命名 | `290` 个变量 | 跨越 `78` 个核心函数并在冷重启反编译中持久生效 |
| 关键指令行内注释 | `23 / 23` | 定位关键调用与图文件魔数/块读写指令 |
| DABACON 写路径零回归校验 | `4 / 4` | `0x5AE68D0` (`db5_save_work`)、`0x5AF2520` (`db1_flush_dirty_pages`)、`0x5B113E0` (`db5_merge_and_commit_session`)、`0x5B9B9D0` (`fh_write_blocks_impl`) 均完好 |
| 既有导出符号校验 | `0` 失败 | `DRFNAM`、`CMCRSH`、`GSVPI0`、`HCRTAR`、`FWSCOL`、`DB_DraftTreeDefinition::firstMember` 全部原样保留 |

### 7.2 可复现验证命令

可在无活跃 `idalib` 占用时运行以下命令重新校验全部符号与反编译局部变量持久化状态。

```powershell
ida-bridge exec-idb --idb "D:\ida_scratch\plant3\core.dll.i64" -f "C:\Users\dpc\.gemini\antigravity\brain\34d5f8e2-cc95-47fb-b70f-f8e75445723e\scratch\verify_persistence.py"
```
