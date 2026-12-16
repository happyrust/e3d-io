# 写入开发计划 · 2026-12-17

基线为 `wp/project-write-next` 的 `7e3d319`。依据[本轮校审与复现实验](../evidence/2026-12-17-write-review.md)、[W5 独立复审](../evidence/2026-12-09-w5-independent-review.md)和[项目写入验收记录](2026-12-08-project-write-next-steps-plan.md)安排后续工作。

**先保护数据库和操作文件。** 当前 `--report` 如果指向输入文件，即使预演成功或操作解析失败，也可能把原文件覆盖成 JSON。修复前请为每次运行选择工程外、尚不存在的独立报告文件。任何提交报错都先读回，切勿直接重放 `create_branch`。

## 当前进度和不变条件

- [x] `7e3d319` 已完成尾部字节恢复、多库回滚错误汇总和 CLI 的 `recovery` 输出。在 `e4958fe` 完成 179 组全量回归，1,388 通过、0 失败、35 忽略。运行前后 575 份冻结样本校验均通过。
- [x] 旧复审的工作目录保护和完整性脚本缺失检查已由 `1df995b` 处理。大小写冲突的 `extra_attrs` 由 `7dfcc92` 拒绝。TEE 锁、只读和 LREFO 拒写测试由 `31fc2ad` 补齐，本轮复跑通过。
- 主库先提交，对端按库号升序提交。同库在抬高桶计数器时按 [ADR 0003](../adr/0003-page-1-in-place-bucket-write.md) 先写并同步 page 1，再写并同步 page 0。保留现有锁和会话位置复核。
- 跨库提交可能部分成功。仅回滚尚未尝试提交的库。已经尝试发布 page 0 的库必须先读回。`AllowOneWay` 不能忽略恢复错误。[恢复指南](../evidence/2026-12-15-partial-commit-not-atomic.md)仍适用。

## 开发顺序

| 优先级 | 工作项 | 前置条件 | 交付和验收 |
|---|---|---|---|
| P0 | R1 防止报告覆盖输入 | 可立即开始 | 冲突路径在写库前被拒绝，错误路径也不再写入输入文件 |
| P0 | R2 明确区分报告失败与事务失败 | R1 | 可预见的输出错误提前失败。提交后报告失败仍能判断是否已写入 |
| P1 | G2 补全几何门禁 | 可与 R1 独立开发 | 现有三类漏判都有离线失败测试，保留合法尾端提示 |
| P1 | R3 只读核对跨库结果 | R2 稳定报告语义 | 对每个目标列出实际状态及证据，整个核对过程不改库 |
| P1 | X3 项目级实机验收 | R1、R2、G2 和签名有效的 E3D 3.1 | 八例分别出具结果，每库列出七域差异和前后哈希 |
| P2 | X5 空 BRAN 的 CACHID | X3 的空分支与带成员对照 | 按五组变体取证。证据不足时保留未决，不改写出字节 |

每项单独提交，先加入能复现问题的断言，再改实现，并用同一用例复验。R1 和 R2 可先按顺序交付，无需等待 E3D 环境。以下均为待开发工作。

## 第一批 · 报告写入安全

### R1 · 保护报告目标

- [ ] 在 [e3d-write](../../src/bin/e3d-write.rs) 的 `apply` 和 `project-apply` 共用入口处理报告目标。正式写入、预演、操作解析失败和工程打开失败都要走相同检查，拒绝后不能再向该路径写错误报告。
- [ ] 优先采用独占新建报告文件的方案，避免依赖字符串比较和“检查后再截断”。既有文件、硬链接、符号链接及目录都不能被截断。调用方如果需要重复运行，保留既有报告并使用本次独立的输出路径，在变更日志写清兼容性影响。
- [ ] 在 `e4958fe` 中，14 个 `tools/e3d` PowerShell 脚本和 5 个 Rust 测试文件引用 `--report`。重点核对[项目对拍](../../tools/e3d/project_parity.ps1)和[历史回放](../../tools/e3d/project_parity_replay.ps1)共用的 `setup.report.json`、`project.ops.json`。把当次文件路径交给读取方，在同一 Scratch 连跑两次带 setup 的 `a-pipe-cascade-observe` 预演，验证第二次只读当次文件、第一次的报告哈希不变。再模拟第二次失败，确认脚本不会使用已有报告判定成功。
- [ ] 若保留覆盖现有报告的需求，先证明目标确实为可覆盖的独立报告，并覆盖路径替换竞态。无法确认文件身份时拒绝写入。禁止通过删除未知文件来绕过检查。
- [ ] 在[单库 CLI](../../tests/write_stage6_cli.rs)和[工程 CLI](../../tests/project_write_cli.rs)加入表驱动测试。覆盖主库、对端、ops、同文件的大小写与相对路径别名、硬链接、无效 ops、已存在目录以及正常独立输出。两个并发调用争用同一报告路径时，只有持有输出文件的调用可进入写库流程。

**完成条件**　原先会破坏输入的用例全部非零退出，所有输入的长度、SHA-256 和最新会话与调用前一致。预演正常输出仍返回 0，正式写入仅创建预期会话。重跑项目对拍夹具和复用工作目录的调用，确认旧报告不会被误读为新结果。

### R2 · 在报告落盘失败时保留操作结果

- [ ] 开始写库前识别不存在的父目录、只读目录和目录型目标。对已取得的输出句柄注入写入、刷新失败，分别覆盖尚未提交、已提交、部分提交和回滚失败。
- [ ] 保留 `error.op`、`error.message` 和既有非零退出行为。报告无法写完时，错误输出同时保留数据库操作结果和报告错误。对已发布会话列明库号和会话号，建分支时加上最终 BRAN，对结果不确定的库明确要求读回。残缺报告不得被消费端当成成功。
- [ ] 为 `partial_commit`、`primary_commit_uncertain`、`rollback_failed` 固定示例和断言。校验原始失败、未尝试对端、已提交对端、回滚失败列表以及单向连接通知都没有丢失。使用旧报告的调用方仍可读原有字段。

**完成条件**　目录型输出错误发生在暂存前，库哈希不变。对发布后才发生的输出错误，测试独立读回新会话，并能从错误输出判定下一步。进程崩溃时仍可能缺少报告，本批不引入跨库事务日志。

## 第二批 · 校验和读回

### G2 · 让几何诊断决定门禁结果

- [ ] 在 [project_write_gate.ps1](../../tools/e3d/project_write_gate.ps1) 给连接分支和 NOZZ 的 `CHECK CE` 输出分别加起止标识。将日志判断提取成可离线执行的 PowerShell 函数，实机和夹具共用。
- [ ] 把[校审中的七组日志](../evidence/2026-12-17-write-review.md)固化为测试。连接分支出现 `D410` 或 `E710` 时失败，NOZZ 自己的区段缺少 `NO DATA INCONSISTENCIES` 时不能通过。仅对预期未接尾端允许 `B 10 TAIL REFERENCE NOT SET`。
- [ ] 增加错区段、重复标记和截断日志。完整对照组通过，其余六个原始反例和新增异常均不通过。保留导航、CREF、SAVEWORK 和 SPAMAP 检查。

### R3 · 用报告和数据库副本核对每个目标

- [ ] 在 [e3d-descriptor](../../src/bin/e3d-descriptor.rs) 增加只读核对入口，使用现有会话读取与元素查询。显式提供工程副本根目录，核实库号和路径对应关系，不能盲目打开报告中的任意路径。
- [ ] 先核实主库会话、最终 BRAN、父 PIPE 和 HREF/TREF，再读各对端目标的 CREF。输出已匹配、缺失、指向其他元素、无法判定，并将允许的单向连接单列。回滚失败报告缺少 BRAN 时只列待核实库，不推断缺少连接。
- [ ] 覆盖主库状态不确定、首个和后续对端失败、会话又前进、路径缺失、旧报告，以及从 `24383/101743` 重新发号为 `24383/101744` 的案例。核对两遍结果一致，所有库哈希不变。缺失、冲突或证据不足时不给出可安全重放的结论。

## 实机验收和发布

- [ ] **X3**　本轮默认安装的 `core.dll` 签名为 `HashMismatch`。按[对拍脚本](../../tools/e3d/project_parity.ps1)校验 `des.exe`、`core.dll` 的厂商签名，记录实际版本和哈希，使用独立的工程副本与空工作目录。真机用例串行执行。
- [ ] 执行[原型 A](../../tools/e3d/parity_cases/project/) 四个 `a-*` 场景及[原型 B、D](../../tools/e3d/project_parity_cases/) 的空分支、带成员分支、NOZZ、TEE 四例。先 `-PrepareOnly`，再在已验证环境中正式对拍。区分匹配、有差和不可判定，逐库留存 `session/page0/base/elements/record/table/page1` 结果。保留[历史回放差异 X3-R1](../evidence/2026-12-09-x3-project-apply-parity.md)，先比较父 PIPE 的前置状态。
- [ ] **X5**　按[既有实验设计](../evidence/2026-12-14-x5-empty-bran-cachid-design.md)依次对照 V1、V2、V2h、V3a、V3b，记录 `explicit:CACHID` 和 `header:10`。只在触发条件可重复且有反例约束时改写入规则，禁止硬编码观测值或扩大豁免。
- [ ] **合入检查**　跑下列离线检查及新增的报告和门禁测试。实机运行前后都核验冻结样本。记录未通过和未执行的用例。用候选版本检查 `e3d-studio`、`e3d-model`、`e3d-sdk` 和 `gen-model` 的 Rust 错误匹配，先确认依赖实际解析到候选提交。版本发布、GUI 和自动修复另行安排。

```powershell
cargo test --locked --offline
pwsh -NoProfile -File tools/e3d/test_project_parity_fixtures.ps1
pwsh -NoProfile -File tools/mission/status-matrix.ps1
pwsh -NoProfile -File tools/mission/compare-doc-xrefs.ps1
pwsh -NoProfile -File tools/mission/check-samples.ps1
git diff --check
```
