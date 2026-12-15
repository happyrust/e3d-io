# AMS 项目级写入与 BRAN 创建开发计划（定稿）

日期：2026-12-07
范围：`e3d-io` 项目级读写闭环（Rust 库 API + `e3d-write` CLI + 独立 `vendor/e3d-studio` GUI），覆盖打开 `AMS` 项目与 MDB、定位目标 `PIPE`、`SPEC` 自动选型、跨库 `HREF`/`TREF` 自动连接、创建 `BRAN` 与管件成员、锁冲突与旧基线合并、以及真 E3D 3.1 验收。
状态：已定稿。2026-12-08 的初查和 W5 `cb6c2c9` 的分阶段核验分别保留在文末；阶段 3/4 的三项拒写测试在 W5 基线仍缺，阶段 5（GUI）延后。历史执行路线见 `docs/plans/2026-12-08-project-write-next-steps-plan.md`。

## 1. 目标定义

建立完整的项目级建模写回闭环。程序输入搜索根、项目码（如 `AMS`）、MDB（如 `/ALL`）和目标父节点（`RefNo` 或 `/NAME`），完成以下动作：

1. 打开项目并解析 `amssys` 中的 MDB 声明，按页 0 自报库号将各库绑定到最高 extract 工作文件。
2. 唯一解析目标父节点归属的设计库，严格校验父节点为 `PIPE`（在 `ZONE` 下直接建 `BRAN` 一律拒绝），校验库类型为 `DESI`、访问权限 `DbAccess::writable()` 为真且满足单 extent 写限制。
3. 自动挂载该 MDB 声明的 `CATA` 目录库与 `schema/e3d31` 字典，按 `PSPE`（`SPEC`）选型树自动解析 `HSTU` 及管件 `SPRE`/`LSTU`，按跨库连接目标（如 `NOZZ`、`TEE`）自动计算首尾几何与连接属性并处理对端 `CREF` 关联。
4. 自动完成 `SPAMAP` 11 字包围盒计算，通过 `core.dll` 同款哨兵锁 `0x7FFFFFF6FFFFFFFF`、旧基线三视图 `SAVEWORK` 合并与页 0 原子提交落盘新会话。
5. 提供三层调用入口：Rust 库 API、`e3d-write` 项目级 CLI、以及遵循 `docs/adr/0002-gui-and-converter-outside-e3d-io.md` 的独立 GUI 界面。

## 2. 仓库现状与缺口盘点

以下结论均来自当前仓库及关联工作树的代码核查：

| 模块 | 已有能力 | 当前缺口 |
| --- | --- | --- |
| `src/mdb/locate.rs`、`declaration.rs`、`binding.rs` | 扫描搜索根、定位项目与跨项目 `PROJ`、展开 `CURD`/`DBSET`、解析 `DbAccess::writable()`、校验页 0 库号并绑定工作文件 | 无按 `dbno` 或目标节点反查可写 `BoundDb` 的统一路由 API |
| `src/mdb/world.rs` | `DESI_STYP = 1`（`design_databases`）、`DICT_STYP = 8`（`dictionary_databases`）、`find_named`、`site_roots` | 缺少 `CATA_STYP = 2` 与 `catalogue_databases()` |
| `src/db_param_env/ispe.rs`、`src/spatial/branch/` | 已有 `ISPE` 专用的 `SPEC -> SELE -> SPCO` 遍历求值（`QUES`/`ANSW`/`MAXA`/`TANS`/`PBOR`）与目录 P 点几何解算 | 缺少通用管道 `SPEC` 选型器（支持 `TYPE`/`PBOR`/`STYP` 等多维筛选并返回 `SPCO`）与首尾 P 点自动对齐连接器 |
| `src/write/transaction.rs`、`reverse.rs`、`batch.rs` | 单库 `Transaction`、发号与页 1 bucket 更新、`NAME`/`TYPEX`/type-16/17 反向表维护、`SPAMAP` 目录几何自算、旧基线三视图合并、`BatchSpec` 批量执行 | 只接受单库路径与手工目录列表；除 `GPWL`/`GPSET` 外无通用父子层级校验；缺少跨两本设计库的协调预提交（如本库 `BRAN.HREF` 与对端库 `NOZZ.CREF`） |
| `src/bin/e3d-write.rs` | `e3d-write apply --db <file> --ops <ops.json>` 单库 CLI | 无项目级子命令与 `SPEC` 选型、首尾自动连接声明语法 |
| GUI 载体（`e3d-io` 之外） | `docs/adr/0002-gui-and-converter-outside-e3d-io.md` 规定 GUI 必须独立于 `e3d-io`；已有设计稿 `docs/plans/2026-09-30-e3d-studio-gui-design.md`，本机同时存在 `d:\work\plant-code\plant3d-editor` 与 `d:\work\plant-code\plant-model-gui` | 尚无接入 `e3d-io` 项目级写会话的 GUI 创建与保存面板 |
| `tools/e3d/write_gate.ps1`、`q16_branch.json` | 隔离复制 `AvevaMarineSample` 并驱动真 E3D 3.1 `des.exe` 跑通 `Q0` 到 `Q16e` | 尚无项目级写入、跨库 `HREF`/`TREF`、`SPEC` 选型、双进程锁冲突与 GUI 写回的端到端门禁 |

已知写引擎硬边界（必须显式拦截并报错，不能静默绕过）：

- `src/write/mod.rs`：只写单 extent 文件（extent 1），多 extent 库直接拒绝。
- `src/write/attr.rs`：拒绝改写 `compact` 布局记录的属性；存量 `compact` 父 `PIPE` 追加成员与对端 `compact` `NOZZ` 回写 `CREF` 的实测表现须在阶段 1 坐实。
- `src/write/reverse.rs`：`HREF`、`TREF`、`CREF`、`PSPE` 为 type 4/8 引用（无反向引用表），`SPRE`、`HSTU`、`LSTU` 为 type 16 引用（写引擎自动维护反向表）。
- `src/mdb/world.rs`：跨库重名是常态（如 `/MDS/HANGERS`），按名称定位命中多个库时必须拒绝盲选。

## 3. 已确认的产品决策（Q1 至 Q6 全部定案）

| 编号 | 决策主题 | 已确认方案 | 约束落点 |
| --- | --- | --- | --- |
| Q1 | 对外交付入口 | Rust 库 API 加 `e3d-write` CLI 加独立 GUI 界面 | 阶段 2、4、5；遵循 ADR-0002 保持 `e3d-io` 零 UI 依赖 |
| Q2 | `ZONE` 下直接建 `BRAN` | 严格拒绝并提示必须挂在 `PIPE` 下 | 阶段 2 层级守卫、阶段 4 拒绝测试、阶段 5 GUI 禁用态 |
| Q3 | 首个闭环 `BRAN` 数据范围 | 空 `BRAN`、带管件成员、跨库 `HREF`/`TREF` 自动连接与 `SPEC` 自动选型 | 阶段 1 原型 B/D/E、阶段 3 选型与连接引擎、阶段 6 门禁 |
| Q4 | 并发与 E3D 共存级别 | 离线写入加锁冲突拦截与旧基线三视图 `SAVEWORK` 合并 | 阶段 2 基线/冲突透传、阶段 4 锁测试、阶段 6 双进程门禁 |
| Q5 | GUI 集成载体 | 新建独立轻量 workspace `d:\work\plant-code\old\vendor\e3d-studio` | 阶段 5（基于 `gpui-kit`，路径依赖 `../e3d-io` 与同一份 `../e3d-attlib`） |
| Q6 | 跨库只读或加锁对端库处理 | 默认要求双库均可写并在不可写时拒绝，提供显式开关允许仅写本库单向 `HREF`/`TREF` | 阶段 3 `PeerWritePolicy`（默认 `RequireBoth`，可选 `AllowOneWay`）、阶段 4/5 开关与告警 |

## 4. 分阶段实施计划（6 个阶段）

所有实验与门禁均在 `D:\AVEVA\Projects\E3D3.1\AvevaMarineSample` 的隔离拷贝上进行，严禁修改原盘样本。

### 阶段 1：一手原型实验（先测清 5 个未知边界）

在编写正式接口前，用最小探针与真 E3D 3.1 `des.exe` TTY 坐实 5 个实测问题，并把观测数据记录为阶段 2、3 的设计依据：

1. **原型 A：存量 `PIPE`（`wide` 与 `compact`）追加 `BRAN` 实验。**
   - 在隔离 AMS 副本中选取 1 个 `wide` 布局与 1 个 `compact` 布局的存量 `PIPE`（如存在）。
   - 用真 E3D 3.1 执行 `NEW BRAN` + `SAVEWORK`，记录父 `PIPE` 记录字流变化与 `SPAMAP`，再与当前 `Transaction::insert` 对拍，确认对 `compact` 父节点增删成员是否需要展宽。
2. **原型 B：空 `BRAN` 与带成员 `BRAN` 的 `SPAMAP` 对拍。**
   - 分别由真 E3D 3.1 写入「仅设首尾属性的空 `BRAN`」与「含 `FTUB`/`ELBO` 的 `BRAN`」，用 `e3d-descriptor spamap-check --rules confirmed` 逐 11 字核对。
3. **原型 C：AMS `/ALL` 全部 `STYP = 2`（`CATA`）目录库自动挂载性能与可达率。**
   - 盘点 `MdbBinding` 解析出的全部 `CATA` 库文件，对比一次性全量挂载与按引用 `dbno` 惰性挂载的耗时和内存，记录未挂载外部库（如 `dbno 7600`）的报错表现。
4. **原型 D：跨库 `CONN PH TO /NOZZ` 与 `CONN PT TO /TEE` 真机字节对拍。**
   - 在隔离 AMS 副本中找一对分属不同 `DESI` 库的 `PIPE` 与 `NOZZ`（或 `TEE`），由真 E3D 3.1 执行 `CONN PH TO ...` + `SAVEWORK`。
   - 逐字段对比两本库的新增会话记录：确认本库 `BRAN` 被写入的全部属性（`HREF`、`HPOS`、`HDIR`、`HBOR`、`HCON`、`LHEA`、`HSTU` 等）、对端库 `NOZZ`/`TEE` 被写入的 `CREF`（以及对端为 `compact` 布局时 E3D 是否展宽对端记录）、以及两本库的 `SPAMAP` 是否联动变化。
5. **原型 E：AMS 真实 `SPEC` 等级库选型树普查。**
   - 抽样检查 AMS `/ALL` 常用管道 `SPEC`（如 `/A1A`、`PIPE.PSPE` 引用的等级）下的 `SELE` -> `SPCO` 树结构，统计实际出现的所有 `QUES` 提问类型（`TYPE`、`PBOR`、`STYP`、`ANGL`、`SHOP` 等）、`TANS`/`ANSW`/`MAXA`/`DANS` 匹配语义，核对与 `src/db_param_env/ispe.rs` 的复用与差异点。

**阶段 1 出口标准**：5 项原型全部产出实测证据，消除对 `compact` 布局、空 `BRAN` `SPAMAP`、目录挂载策略、跨库 `CREF` 联动与 `SPEC` 选型树语义的猜测。

### 阶段 2：项目级写会话核心层与并发/层级守卫（`src/mdb/` + `src/write/project.rs`）

按「先红灯测试 -> 最小实现 -> 单点验证」推进：

1. **扩展 `src/mdb/world.rs` 与 `src/mdb/binding.rs`**：
   - 新增 `pub const CATA_STYP: i64 = 2;` 与 `MdbBinding::catalogue_databases(&self) -> Vec<(u32, &Path)>`。
   - 新增 `MdbBinding::bound_db(&self, dbno: u32) -> Option<&BoundDb>`。
   - 新增 `MdbBinding::resolve_design_target(...)`：按 `RefNo` 或 `/NAME` 解析唯一目标节点及所属 `BoundDb`，显式返回未找到、跨库重名冲突清单或不可读库诊断。
2. **新增 `src/write/project.rs` 并在 `src/write/mod.rs` 导出**：
   - 定义 `ProjectOpenConfig`、`ProjectTarget`、`ProjectWriteSession`、`ProjectWriteError`。
   - 实现项目打开与路由：定位项目 -> 绑定 MDB -> 路由目标父节点 -> 校验 `STYP == DESI`、`DbAccess::writable()`、单 extent -> 打开 `Transaction`（支持 `open_at` 旧基线会话与 `OnClash` 合并策略）-> 加载 `Dictionary::from_pack` -> 按阶段 1 原型 C 结论挂载 `CATA` 目录库。
3. **补齐严格父子层级校验**：
   - 新增表驱动父子归属校验（至少覆盖 `WORL -> SITE -> ZONE -> PIPE -> BRAN -> Branch_Member` 与既有 `GPWL/GPSET`）。
   - 在 `ZONE` 或其他非 `PIPE` 节点下创建 `BRAN` 时，前置返回结构化错误并保持文件字节不变。

**阶段 2 出口标准**：`forge test` 全绿，覆盖路由、权限、跨库重名、非法父节点、锁冲突与旧基线合并单测；`tests/write_stage11_off_compat` 116 条无分支金样零回退。

### 阶段 3：`SPEC` 自动选型引擎与跨库 `HREF`/`TREF` 自动连接

1. **通用 `SPEC` 选型模块（`src/write/spec_select.rs` 或 `src/db_param_env/spec.rs`）**：
   - 复用 `src/db_param_env/ispe.rs` 的 `SELE -> SPCO` 遍历模式，实现通用 `SpecSelector`。
   - 支持按 `PSPE`（`SPEC` 引用）+ 选型输入（`TYPE` 如 `TUBE`/`ELBO`/`FLAN`/`VALV`、口径 `PBOR`、可选 `STYP`/`ANGL` 等）求值选型树，返回唯一命中的 `SPCO`（及其 `CATR`、`DETR`），在无匹配或存在多候选歧义时返回可读错误与候选列表。
   - 为 `BRAN` 自动解算 `HSTU`（由 `PSPE` + `HBOR` 选出 `TUBE` `SPCO`），为管件成员自动解算 `SPRE` 与 `LSTU`。
2. **跨库 `HREF`/`TREF` 自动连接模块（`src/write/branch_connect.rs`）**：
   - 在已绑定的 MDB 上跨全部设计库解析连接目标节点（`RefNo` 或 `/NAME`，如另一设计库的 `NOZZ` 或 `TEE`）。
   - 复用 `src/spatial/branch/` 与 `CatalogueSource` 求值目标连接点（如 `NOZZ` 的 `P1`、`TEE` 的 `P3`）的世界坐标、轴向（按流向取同向或反向，以阶段 1 原型 D 实测为准）、公称口径 `PBOR` 与连接类型 `PCON`。
   - 自动填充 `BRAN` 的 `HREF`/`HPOS`/`HDIR`/`HBOR`/`HCON`/`LHEA`（及 Tail 侧对应字段），并联动触发 `HSTU` 自动选型。
   - **双库两阶段预提交协调器（`PeerWritePolicy`）**：默认策略 `RequireBoth` 下，若对端节点所在库需要回写 `CREF` 且与 `BRAN` 不在同一设计库，先分别完成两本库的权限校验与 `stage()`（同时持有两把哨兵锁与冲突扫描），全部预提交成功后再依次写页 0；任一库失败则两本库均不写页 0。显式传入 `AllowOneWay` 时，对端库只读或不可写允许仅写本库 `BRAN.HREF`/`TREF` 并在报告中显式标记单向连接。
3. **类型化 `BranchBuilder`**：
   - 封装 `SPEC` 选型、首尾自动连接与管件成员添加，提供清晰的高层 Rust API（例如 `session.create_branch(pipe, spec)`）。

**阶段 3 出口标准**：针对 AMS 真实 `SPEC` 选型与跨库 `NOZZ`/`TEE` 连接的离线集成测试全绿；双库预提交失败注入测试验证两本库均零脏写。

### 阶段 4：CLI 项目模式与结构化拒绝测试（`src/bin/e3d-write.rs`）

1. **新增 `e3d-write project-apply` 子命令**：
   - 参数：`--root <dir>... --project <code|dir> --mdb <name> --target <refno|/NAME> --ops <ops.json> [--schema <dir>] [--base <sesno>] [--on-clash refuse|writer-wins] [--spatial require|skip|off] [--dry-run] [--user ...] [--comment ...] [--report <report.json>]`。
   - 扩展 `BatchSpec`（或项目级操作清单）支持 `spec` 自动选型与 `connect_head`/`connect_tail` 自动连接指令，在 `--report` 输出目标库、对端连接库、挂载目录库、选型结果、`RefNo` 映射与 `SPAMAP` 报告。
2. **补齐结构化拒绝与并发测试**：
   - 跨库重名父节点未消歧 -> 拒绝且库字节 SHA-256 不变。
   - `ZONE` 下直接建 `BRAN` -> 拒绝且库字节 SHA-256 不变。
   - 只读或 `LREFO` 目标库 -> 拒绝且库字节 SHA-256 不变。
   - 多 extent 目标库 -> 拒绝且库字节 SHA-256 不变。
   - 无效 `SPEC` 或无匹配口径 -> 拒绝且给出候选诊断，库字节 SHA-256 不变。
   - 外部进程持有哨兵锁 -> 立即返回 `WriteError::Locked`。
   - `--dry-run` 执行完整 `BRAN` 批次 -> 输出完整报告且目标库与对端库字节 SHA-256 不变。

**阶段 4 出口标准**：CLI 离线自检与全部拒绝用例通过，失败路径零脏写。

### 阶段 5：独立 GUI 界面集成（`vendor/e3d-studio`，遵循 ADR-0002）

在 `d:\work\plant-code\old\vendor\e3d-studio` 新建独立 workspace（基于 `gpui-kit`，路径依赖 `../e3d-io` 与同一份 `../e3d-attlib`，自带 MSVC `/STACK:8000000` 与 dev profile 优化配置），保持 `e3d-io` 零 UI 依赖：

1. **项目打开与树浏览面板**：
   - 选择搜索根、项目（如 `AMS`）与 MDB（如 `/ALL`），后台线程执行 `MdbBinding` 并展示可写设计库清单与懒加载元素树（`WORL -> SITE -> ZONE -> PIPE -> BRAN`）。
   - 支持按 `/NAME` 或 `RefNo` 快速定位节点并显示归属库、权限与当前会话号。
2. **「新建 BRAN」向导与属性编辑**：
   - 仅当选中节点为 `PIPE` 时启用创建入口；选中 `ZONE` 等非 `PIPE` 节点时明确禁用并提示「BRAN 必须挂在 PIPE 下」。
   - 支持填写名称、选择项目内 `SPEC`（`PSPE`）、手工输入首尾参数或点选跨库 `NOZZ`/`TEE` 自动带出首尾连接（`HREF`/`TREF`）、按 `SPEC` 选型添加管件成员（如 `FTUB`、`ELBO`）。
3. **预检预览与安全提交**：
   - 点击「预检」后台运行 `dry-run`，展示即将修改的库文件（含对端 `CREF` 库）、选型出的 `SPCO`、计算出的 `HPOS`/`TPOS` 与 `SPAMAP` 包围盒，以及锁冲突或只读告警。
   - 用户确认后执行提交，落盘成功后刷新树视图、显示新分配的 `RefNo` 与会话号，并提供导出本次 `--report` JSON。

**阶段 5 出口标准**：GUI 编译运行无警告，能在隔离 AMS 副本上完整走通「打开项目 -> 定位 `PIPE` -> 配置 `SPEC` 与跨库连接 -> 预检 -> 保存 -> 界面刷新回读」，并能正确拦截非法父节点与加锁库。

### 阶段 6：真实 E3D 3.1 端到端门禁与收口

1. **新增项目级真机门禁 `tools/e3d/project_write_gate.ps1`**：
   - 从 `D:\AVEVA\Projects\E3D3.1\AvevaMarineSample` 复制隔离沙盒并记录原盘哈希。
   - 通过项目级入口打开隔离 `AMS` 与 `/ALL`，定位存量 `PIPE`，创建并保存：空 `BRAN`、按 `SPEC` 自动选型带管件的 `BRAN`、以及跨库连接 `NOZZ`/`TEE` 的 `BRAN`。
   - 启动真 E3D 3.1 `des.exe`（经 `l3_suite.exe`）回读本库 `BRAN` 的全部属性、成员与 `SPCO` 指向，以及对端库 `NOZZ`/`TEE` 的 `CREF`。
   - 由真 E3D 3.1 对程序新建的 `BRAN` 修改并执行 `SAVEWORK`，再用 `e3d-descriptor spamap-check --rules confirmed` 验证 `SPAMAP` 11 字零反例，并跑 E3D `CHECK`。
   - 跑双进程并发门禁：验证 E3D 持锁时写入立即被拒，以及基于旧基线会话提交时触发三视图 `SAVEWORK` 合并并被真 E3D 正确读回。
2. **GUI 写回结果真机核验**：
   - 将 GUI 在隔离 AMS 副本上保存的 `BRAN` 会话送入真 E3D 3.1 TTY 读回并校验 `CHECK` 与 `SPAMAP`。
3. **全量回归与独立复审**：
   - 运行 `forge test`、`tests/write_stage11_off_compat`、`tools/e3d/write_gate.ps1`、`tools/e3d/alternate_write_gate.ps1` 与 `tools/mission/check-samples.ps1`。
   - 执行 `deslop`、`no-comments` 清理，并提交独立复审门禁 `thermo-nuclear-review` 拿到通过结论。

**阶段 6 出口标准**：真实 E3D 3.1 读回、双向 `SAVEWORK`、跨库 `CREF`、并发合并、`SPAMAP` 核对、GUI 实操写回、既有 `write_gate`（`Q0` 到 `Q16e`）与 575 份样本 SHA-256 守卫全部通过。

## 5. 风险与重规划触发条件

遇到以下任一情况时暂停实现并重新审视设计：

1. 阶段 1 原型 A 或 D 实测发现真 E3D 对 `compact` 布局的存量 `PIPE` 或对端 `NOZZ` 写入时要求展宽记录，而当前写路径拒绝改写 `compact` 记录，则需单列前置子任务实现 `compact -> wide` 展宽。
2. 阶段 1 原型 B 实测发现空 `BRAN` 的 `SPAMAP` 行为在 `src/core_rules.rs` 中仍有未坐实分支，需先取证坐实规则，严禁在 `src/write/` 写启发式绕过。
3. 阶段 1 原型 E 发现 AMS 管道 `SPEC` 树依赖动态 PML 表达式或特殊 `QUES` 关键字超出当前 `db_param_env` 覆盖范围，需先收窄首期支持的 `QUES` 集合并显式报错未支持项。
4. 双库提交场景下写完第一本库页 0 后第二本库 I/O 失败，需在报告中输出可审计的部分提交恢复信息并评估是否增加预检补偿策略。
5. 选定的目标库在真实 AMS 场景中存在多 extent（extent > 1），需先确认是否切库或单立多 extent 写入专项。

## 执行记录

- 2026-12-08：对账（后续计划的 N0）。按 `aec597a` 的代码与当天的测试结果，逐条对出口标准：

  | 阶段 | 状态 | 依据 |
  |---|---|---|
  | 1 | 不满足 | `docs/evidence/` 里没有原型 A 至 E 的证据文件 |
  | 2 | 部分满足，部分没验 | `tests/project_write.rs` 11 条通过，按用例名覆盖非法父节点、跨库重名、锁冲突、旧基线合并。`tests/write_stage11_off_compat` 与全量 `forge test` 当天没有跑 |
  | 3 | 部分满足 | 跨库 `NOZZ` 连接与 `SPEC` 选型有用例且通过。按用例名没有找到 `TEE` 连接的用例。失败注入只见到对端加锁一种 |
  | 4 | 部分满足 | `tests/project_write_cli.rs` 4 条通过，按用例名覆盖 `ZONE` 下建 `BRAN`、跨库重名、多 extent、无效 `SPEC`、外部持锁、`--dry-run`。按用例名没有找到只读或 `LREFO` 目标库的拒绝用例 |
  | 5 | 没验 | 没有核对 `vendor/e3d-studio` |
  | 6 | 没验 | `tools/e3d/project_write_gate.ps1` 在，没有运行记录 |

  当天验证：`cargo check --all-targets` 通过；`cargo test --lib --bin e3d-write --test project_write --test project_write_cli` 749 条通过、2 条忽略。「按用例名」的判断没有读用例内容。

- 2026-12-09：W0–W5 收口对账（基线 `cb6c2c9`，已合入 `main`；X0 按源代码与历史证据复核）：

  | 阶段 | 状态 | 依据 |
  |---|---|---|
  | 1 | 已有 A–E 证据，有限定 | A 的 `wide PIPE` 走单库 `apply`，项目入口归 X3；`compact PIPE` 在 AMS 无样本、不验。D 的 `d-conn-ph-nozz` / `d-conn-pt-tee` 是成功连接；B 的 `SPAMAP` 11 字相同不等于 `CACHID` 已解释。见 12-08 计划 N1–N4。 |
  | 2 | 已满足 | `tests/project_write.rs`、`tests/core_rules_registry.rs`、`tests/sample_roots.rs` 及全量 `forge.exe test`（`1348` 通过/`0` 失败）全部通过 |
  | 3 | 部分满足 | `creates_branch_with_spec_members_and_cross_db_nozz_connection` 验证 `NOZZ`，`d-conn-pt-tee` 是 `TEE` 成功对拍；`rolls_back_primary_when_peer_is_locked_under_require_both` 注入的是 `NOZZ` 对端锁。不能据此认定 `TEE` 失败路径零脏写。 |
  | 4 | 部分满足 | `cli_refuses_zone_ambiguous_multi_extent_and_bad_spec_cleanly`、`cli_refuses_active_lock_and_respects_peer_policy` 均不等价于真实只读或 `LREFO` 目标拒写。精确缺项见 R7。 |
  | 5 | 按 Q2 延后 | 独立 `vendor/e3d-studio` GUI 从本次 CLI 主门禁拆出，单独排期 |
  | 6（CLI） | 历史真机门禁通过；独立复审已补 | W5 四门禁与 `575/575` 摘要见 `docs/evidence/2026-12-08-n5-project-write-gate.md`；X0 未重跑，门禁断言未覆盖的范围见 `docs/evidence/2026-12-09-w5-independent-review.md`。 |

  **R7：W5 基线的拒写覆盖（锁、文件只读和 `LREFO` 是不同条件）**

  | 要求 | `cb6c2c9` 的精确用例 | 已有但不能替代的覆盖 |
  |---|---|---|
  | 跨库 `TEE` 对端预提交失败，主/对端两库无改动 | **缺** | `d-conn-pt-tee` 是成功场景；`rolls_back_primary_when_peer_is_locked_under_require_both` 锁的是 `NOZZ` 对端。 |
  | 真实只读目标库拒写，校验原始库字节 | **缺** | `allows_one_way_connection_when_peer_is_locked_or_readonly` 实际只取得文件锁；`cli_refuses_active_lock_and_respects_peer_policy` 同样测的是锁。 |
  | `LREFO` 目标库拒写，校验原始库字节 | **缺** | 上述两个用例均未构造 `LREFO` 目标。 |

  以上是 X2 **之前**的覆盖，不提前登记后续实现为通过。
