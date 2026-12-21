# 写出任务与阶段门

每项以本次提交的测试和原厂证据为准。没有勾选的项目未验收。历史通过不自动沿用。

<a id="next-g1"></a>
## 下一轮任务 · 从 7b79211 到 G1

按[开发计划](plan.md)的运行约束执行。每项任务均列出依赖、优先检查的文件及验收条件。路径从仓库根目录算起。原厂条件未满足时保留 BLOCKED，不能用软件回归替代。

### 第一组 · 复现基线

- [ ] **N01 固定候选版本和证据清单**（P00、P04，无依赖）。在 `tools/e3d/write_evidence.py`、`tools/e3d/test_write_evidence.py` 和 `tools/e3d/core_write_inventory.py` 关联提交、写入器、读取器、实际加载的两个原厂模块、schema、输入与豁免摘要。运行 `python -B tools/e3d/test_write_evidence.py` 和 `tools/mission/status-matrix.ps1`。要求 24 个既有检查及新增反例通过，68 行能力矩阵有效，93 个历史场景仍为 90 通过、3 个预期拒绝。
- [ ] **N02 恢复原厂预检**（P06，依赖 N01）。通过 `tools/e3d/project_runtime.ps1`、`tools/e3d/x5_runtime.ps1` 和 `tools/e3d/recheck_equipment_move.py` 分别核对主环境、第二环境的启动器、授权、输出路径及模块。运行 `tools/e3d/test_x5_preflight.ps1`，再在每套空闲环境完成只读 TTY 预检。AMS 7999 应处于会话 242，查询对象为 PIPE 24383/66458。混用基线、错版组件及旧写入器双库必须在发布前被拒绝。
- [ ] **N03 补齐七项外部诊断输入**（P15c，依赖 N01）。从历史原件核实 429 库清单，单独获得符合预期的空闲 2.1 COMM 和原始 gwdump 大图清单。按 `tools/mission/sample-freeze.json`、`tests/common/sample_roots.rs`、`src/schema.rs`、`tests/picture_big.rs` 核对来源。按原断言重跑 `index_cursor_real`、`index_diff_real`、`index_page_decode`、`record_l3_contract`、`scan_elements_contract` 的忽略项，再核查 COMM 和大图逐行比较，确认没有提前返回。不用 2.1 同名集补足 3.1 样本数。

**检查点 A**　N01 的清单能在新目录复算。N02、N03 分别登记可用输入、未通过项、责任环境及复验命令。原厂预检失败时不启动原厂写入。

### 第二组 · 受管写入和恢复

- [ ] **N04 并发后的引用有效性**（P01、P02，依赖 N01）。在 `src/write/integrity.rs`、`src/write/transaction.rs`、`tests/write_integrity.rs` 和 `tests/write_stage6_merge.rs` 增加两笔真实并发事务。覆盖同号新建后重发号、对端删除和单向入边。运行 `cargo test --locked --offline --release --test write_integrity --test write_stage6_merge`。合法 MDSYSF 最终指向正确 SYSGRP，反向表一致，拒写时无新增会话。其他引用类型逐项取得原厂正反例后再开放。
- [ ] **N05 扩展中断和存储故障覆盖**（P03、P05，依赖 N01）。围绕 `src/write/equipment/storage.rs`、`src/write/pages.rs`、`src/write/project/equipment_move/persistence.rs` 和 `src/write/project/equipment_move/interruption.rs` 增加备份未完成、日志尾部短写、逐库同步及标记清理中断。设置完整工程副本路径 `E3DIO_EQUIPMENT_MOVE_ROOT` 后运行 `cargo test --locked --offline --release --lib interrupted_project_publication -- --ignored --nocapture`。既有 20 个退出位置全部保留，新增位置逐项证明实际字节、可见会话和拒绝重放原因。
- [ ] **N06 分库恢复演练**（P03、P05，依赖 N05）。在 `src/write/project/equipment_move/recovery.rs`、`src/write/project/equipment_move/change.rs`、`src/bin/e3d-descriptor/verify_recovery/journal.rs` 和 `tests/project_change.rs` 核对原像、暂存、部分发布和不确定状态。对每个现场运行 `e3d-descriptor verify-recovery`，再用已核实备份恢复至全新目录。要求恢复库与原像摘要及旧会话一致，源库、日志和标记保持不变，损坏备份或混用操作号时拒绝。真实掉电及磁盘异常另在可销毁的隔离环境验证。

**检查点 B**　拒绝路径不得改变业务会话。备份与恢复结果逐库可追溯，部分提交不认作整体回滚。进程退出、注入失败和实际存储故障分列记录。

### 第三组 · 严格差异

- [ ] **N07 重新采集首存与续写原件**（P04、P06，依赖 N01、N02）。使用 `tools/e3d/verify_equipment_move.ps1`、`tools/e3d/recheck_equipment_move.py` 和 `tools/e3d/test_recheck_equipment_move.py`。在任何续写前冻结设备库 7997 的会话 525 和管道库 8000 的会话 1216 对应的原厂双库文件与摘要。预演依赖逐文件匹配，重放只读核验通过，错侧、混批、缺轮及已续写的原件均被拒绝。
- [ ] **N08 定位并修复 X5 的 CACHID 差异**（P06，依赖 N02）。以 `src/write/cachid.rs`、`tests/write_cachid.rs`、`tools/e3d/repeat_x5_v2.ps1` 和 `tools/e3d/trace_x5_sessions.ps1` 为入口。逐轮记录初始值、触发操作、读取状态、落盘值及后续会话，检查 246 的 E710 告警。每套环境连续 20 次新建、两组各 5 次续写均严格通过。若固定输入下原厂仍不确定，保留全部失败与复现条件，禁止模拟随机大值。
- [ ] **N09 追踪平移后 PREVSP 首次分歧**（P06，依赖 N07）。在 `src/write/claim_cow.rs`、`src/write/session_page.rs`、`tools/e3d/verify_equipment_move_evidence.py` 和 `tools/e3d/test_equipment_move_evidence.py` 比较首存前后的 CLAIM 追加顺序、会话页及末页。复算累计位移 50、100、25、0 mm 的双库四轮，要求 8/8。前驱必须指向本侧真实上一会话，禁止硬编码页差或伪造在线占用。

**检查点 C**　主环境和第二环境独立出报告。首存、续写、工程告警和严格比较分别列数。跨批不得凑齐轮次。任一未豁免差异保留 FAIL。

### 第四组 · 工程验收与结项

- [ ] **N10 首尾管嘴改接**（P06，依赖 N02、N07）。使用 `tools/e3d/verify_reconnect.ps1`、`tools/e3d/verify_rotate.ps1`、`tools/e3d/verify_turn.ps1` 和 `tools/e3d/compare_turn.py`。首尾偏移各两库、换向及改回六个快照逐库无未豁免差异。换向及改回的六个快照各核对 495 行属性，所有场景检查 CHECK CE、端点、管长、空间记录和归一化 RVM。短管拒写不得改变库。
- [ ] **N11 显式断连、删除和平移的原厂接手**（P05，依赖 N02、N04、N06）。对 `src/write/project/equipment_move/change.rs`、`tests/project_change.rs`、`tools/e3d/verify_pipe_delete.ps1` 和 `tools/e3d/test_equipment_move.py` 覆盖首尾断连、删支管、删父管和跨库平移。先验副本，再在隔离工程原地提交。逐库核对 HREF、TREF、CREF、成员、名称、空间索引和旧会话。原厂重开、修改、保存再重开后与独立原厂操作严格一致。
- [ ] **N12 汇总 G1 决策**（P04、P15，汇总 N03–N11 的结果与阻断项）。用 `tools/e3d/write_evidence.py`、`tools/mission/status-matrix.ps1` 生成本轮报告并更新 `docs/write-integrity.md`。运行全仓发布模式测试、默认忽略项、全目标严格 Clippy、严格库文档和 SDK、FFI 兼容检查。汇总注明各条证据的版本、输入、来源、原厂轮次、失败原因及复算入口，执行一次异目录复算。

**检查点 D**　所有 G1 适用项通过后才能勾选 G1。缺环境、缺样本、提前返回或存在已知差异时保留未通过状态。P07–P14 的后续交付和 G2、G3 继续独立跟踪。

## M1
- [ ] P00 冻结样本和二进制，按功能登记例程和 Rust 路径，复现三组反例并保留对照。
- [ ] P01 覆盖清空端点、删除 BRAN 和父级、属主和几何变更。重发号、合并后锁内重查，普通描述和无连接管线继续可编辑。
- [ ] P02 验证 MDSYSF 的 SYSGRP 正例和 ZONE、未挂载、不存在、已删除目标反例。逐项扩大到有证据的类型 4/8/16/17，核对集合和反向边。
- [ ] P03 统一标记、文件身份和写锁检查。覆盖备份、空间、短写、日志和发布中断，原像备份能独立恢复。

## M2
- [ ] P04 基础矩阵与专项结果分列汇总。检查版本、场景和轮次完整性，输出 HTML、JSON、Markdown。
- [ ] P05a 先支持 project/4 只读核验，保持旧日志的核验范围。
- [ ] P05b 断开支管端、受控删除支管和管道，预演、独立副本、同库和跨库原地提交。核对所有端点及旧会话。
- [ ] P05c 扩展设备移动。逐库备份、持锁、暂存和发布，注入故障并核实 partial 和 indeterminate，禁止自动重放。
- [ ] P06 固定构建下 X5 新建 20/20、后续 10/10、平移 8/8、偏移两端两库和换向六快照均严格通过。第二原厂环境独立复核。
- [ ] G1 受管安全写出和原厂专项均通过。

## M3–M4
- [ ] P07 仅在首次修改时展宽 compact，属性、未知块、hunk 和旧会话一致。
- [ ] P08 按存储类型补样本、动态 UDA、索引和原厂赋值，验证并发集合及整库导入。
- [ ] P09 跨物理分卷增长、切换和历史寻址。缺卷拒写，逐卷恢复。
- [ ] P10 扩大求框、缓存刷新和目录资格范围，完整工程重开、几何与碰撞检查。
- [ ] G2 本地 DESI 所有适用记录、分卷和编辑场景严格通过。

## M5–M7
- [ ] P11 长期工作视图、部分保存与放弃、撤销和重做，核对未保存的工作集。
- [ ] P12 两个独立写者验证共享模式、在线占用、权限变化与异常退出。
- [ ] P13a extract 创建、挂接、父子库回刷和失败恢复。
- [ ] P13b Central 实际授权环境下验证版本、锁、会话包、网络故障和重复请求。
- [ ] P14 建库参数、ADMIN/MDB 登记、页维护及其他库型逐项验收。
- [ ] G3 验证所有适用原厂模式，不能用模拟结果代替。
- [ ] P15 全仓构建、Clippy、下游兼容、原厂再编辑和七域对拍均通过，交付可复算证据包。

## 当前执行记录
- [x] P00a 固定版本及 575 份样本，登记 70 对选定原厂名称，复现三个失败回归。
- [x] P01a 拦截普通批次对已连接端点和相关子树的直接变更，确认旧基线保护。
- [x] P01b 在绑定的 DESI 范围内排查缺失反向字段的入向连接，拒绝删除仍被其他库 MDSYSF 引用的系统组。
- [x] P02a MDSYSF 本库目标、项目可见性、同批删除及合法 SYSGRP 回归。
- [x] P03a 待恢复标记阻断、独立原像和恢复副本验证。
- [x] P04a 基础清单检查与七域汇总工具，保持历史严格差异。
- [x] P05a/b 软件验证覆盖专用断连、受控删除、逐库备份与新副本发布。
- [x] P05c 显式跨库移动在隔离副本上完成原地写入及恢复复核。
- [ ] G1 仍待完整故障演练与全部严格原厂对拍。详见 [软件验证记录](../docs/evidence/2026-12-21-write-align-software.md)。
- [x] P11a 单库工作集已覆盖批次、标记、撤销、重做、放弃、预演和保存前缀。未完成原生工作栈和任意部分提交验收。
- [x] P07a 冻结 TEST 的 1,877 个 compact 草稿展宽与读回，核对 39,890 个描述符，并单独比较显式字段。TES6809 的 BOX 与 ATTRRL 两次修改及历史回读通过。尚未执行原厂对拍。
- [x] P11b 独立标量批次部分保存、排除式保存及放弃，过期基线与文件替换拒绝。
- [x] P02b 普通连接和 MDSYSF 拒绝非法数字及保留标记，允许符合规则的空引用。外库标记移入读锁内核对。
- [x] P03b 拒绝同路径文件替换和已脱离当前会话链的旧基线，保留正常合并。补检分卷缺口、Windows 文件增长空间和短写回滚。
- [x] P04b 首存复核在创建工程副本前拦截错误归档与输入快照，旧证据和本轮实测分别登记。
- [x] P04c 汇总时拒绝自比及同一输入会话换名复用。对照冻结豁免表复核七域明细、逐表计数和历史差异。24 项自动测试通过。
- [x] P05d 断连和平移各 10 个子进程退出切点，核对备份、暂存区、前驱与残留标记，拒绝重放。
- [x] P03c 普通事务在发布前重查迟到的待恢复标记。专用写入持有自己的标记句柄，单库核验拒绝其他操作的标记。
- [x] P05e 对两条路径各三个不确定切点逐一核对数据库摘要、标记和具体未确认原因，排除任意错误被计作通过。
- [x] P15a 发布模式默认 1,546 通过，0 失败，43 忽略。补跑写入专项 7 项和进程中断 1 项通过。Clippy 与库文档严格检查通过。
- [ ] P15c 补齐历史 429 库输入、空闲 COMM 和大图对照清单。其余 35 个忽略项中 28 通过、6 失败、1 缺样本跳过。
- [ ] P15b 新一轮原厂严格对拍、完整恢复演练、多人环境和全部下游发布验收。
