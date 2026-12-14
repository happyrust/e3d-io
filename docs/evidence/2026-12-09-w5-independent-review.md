# W5 合入后的独立复审（X0）

审查基线：`3908e3a..cb6c2c9`。审查时 `main` 和 `wp/project-write-next` 均指向 `cb6c2c9`。这是对已合入代码的独立复审，不是补签合入前审批。

## 结论

可开展 X2（拒写覆盖）与 X4（替身目录库）。W5 对已取证的常规批处理键序、成员 `DELDSG` 继承、`SPEC` 未解分支和三条 CLI 门禁路径有依据，但不能把历史 PASS 当作所有写入组合或所有几何错误的保证。下表 1 项潜在字节差异留给 X5；没有据此改生产代码、豁免表或冻结样本。

## 复审范围与方法

- 直接检查上述提交区间的完整相关差异：`src/write/batch.rs`、`src/write/project.rs`、`src/write/spec_select.rs`、`src/bin/e3d-write.rs`、`tools/e3d/project_write_gate.ps1`（5 个文件）。先从改动追踪调用与断言，再对照 12-07、12-08 计划及 N1–N5 既存证据；不是把 W5 变更日志重述为复审。
- 规范轴：项目/副本隔离、门禁是否真的断言报告内容、解析入口与实际写入的顺序。需求轴：默认仅 CLI、项目批处理保持显式属性次序、仅 `create_branch` 向成员传播 `DELDSG`、未解 `SPEC` 不任意选项、R7 拒写时两库不变。
- 复审者为未参与该提交的独立子代理。Git 提交未记录原实现者的模型标识；不将本次复审写成有凭据的原定 Gemini 签核。

## 发现与处理

| 编号 | 证据与影响 | 处理 |
|---|---|---|
| G1：门禁工作目录边界（高，既有行为） | `tools/e3d/project_write_gate.ps1:122–129` 在复制前递归清理现有 `WorkRoot`，不检查专用标记，也不排除与原项目、仓库或其父目录重叠。预先计算哈希不能阻止清理。 | 本次未执行此门禁。复跑只用事先解析核实、与源和工作树均无交集、从未使用的专用临时目录；建议门禁改为拒绝现有非空目录或重叠路径后，再作为无人值守入口。 |
| G2：几何诊断未成为自动失败条件（中） | 同脚本 `:328–361,445–473` 执行 `CHECK CE`，但断言的是错误处理标志、元素名和若干属性；没有断言连接分支不出现 `D410/E710`，也未要求 `NOZZLE` 的清洁结果。N5 证据在几何修正前就记录过这两条非致命输出，W5 的实测才确认它们消失。 | 将 W5 结论限定为该次已核对的回读。当前验收要检查隔离副本的 `tty_conn.log`；后续门禁可按节点区分允许的未接尾端提示与禁止的几何诊断。 |
| G3：冻结样本校验可被跳过（中） | 同脚本 `:27–45,109–120,540–558` 仅在判定为冻结路径且完整性脚本存在时执行全样本前后检。若脚本不存在，余下逻辑只比对列出的四个源文件仍能打印 PASS。 | `575/575` 只能引用真实的前后校验输出。缺任一完整性校验不得签 X6；后续应让所需脚本缺失时直接失败。 |
| **NF-X0-01：成员可能收到不同于分支最终值的 `DELDSG`（待 X5）** | `src/bin/e3d-write.rs:1260–1284` 不规范化 `extra_attrs` 的键；`src/write/project.rs:691–715` 对分支依次写入每个键，为成员却取**第一个**忽略大小写匹配的值。`src/write/transaction.rs::resolve_attr_for_set` 用 `db1_hash` 查找，`e3d-attlib/src/hash.rs::db1_hash` 先转大写。因此同一覆盖属性若以两种大小写出现并给出不同值，分支最后的写入和成员采用的值不一致。`create_branch_copies_deldsg_to_created_members` 只断言无覆盖的普通路径。 | 这是代码可见的不一致，未取真机记录，不宣称 E3D 的重复属性策略已知。X5 先在隔离项目固定有分歧的用例与期望（拒绝含歧义输入或按已证实规则继承），再决定是否改写字节；与空 `BRAN` 的 `CACHID` 分开建证据。本次不修、不猜。 |

## 已核对的正向证据与边界

- `read_project_payload` 的数组与对象批处理均把原文本交给 `BatchSpec`；`take_ordered_attrs` 将首次出现的顺序交给写路径，同一拼写的重复键后值替换原位置。`from_json_str_preserves_attr_key_order` 不仅校验解析结果，还比较 `TPRESS` 与 `PLANU` 在显式记录流中的位置。不将它外推到 `create_branch.extra_attrs` 的键序。
- `ProjectContext::create_branch` 先写继承/覆盖的 `DELDSG` 后写成员 `NAME`，仅吞掉该名词模板的 `UnknownAttribute`；其他写入错误继续上传。`spec_select` 这段差异只增测试，没有替换选择算法：`selects_a1a_tube_and_elbow_on_real_ams_spec` 对 `STYP`、缺 `QUES`、`LIMB` 的未解多子分支匹配 `Ambiguous`。
- `project_write_gate.ps1` 默认不要求 GUI、只将副本根交给 `project-apply`；`spamap-check` 锁定目标数据库、拒绝未挂目录/未读记录/等待/反例，连接场景要求至少两个条目与两个已写元素。N5 文档记载四项 E3D 3.1 门禁顺序实测通过、冻结样本 `575/575`、离线 `1348` 通过 / `0` 失败 / `35` 忽略。这些是**历史结果**；本次未启动 E3D、未重跑 Cargo/Forge、未执行写入。
- R7 三项在 W5 基线均缺准确测试：`TEE` 失败注入、真实只读拒写、`LREFO` 目标拒写。已有 `NOZZ` 注入、允许单向连接、`TEE` 成功对拍均不能替代。详见 `docs/plans/2026-12-07-ams-project-write-branch-plan.md` 文末。原型 A 的 `compact PIPE` 在 AMS 无样本，不验；GUI 与 `gmre-less-bend` 不纳入。

## X0 验证

`pwsh -NoProfile -File tools/mission/compare-doc-xrefs.ps1`（无参数，检查脚本指定的四份地址证据；不写文件）。退出码 `0`：

| 证据（2026-11-04） | 正文引用 | 环境记录 | 缺失 |
|---|---:|---:|---:|
| `spamap-branch-walk` | 39 | 57 | 0 |
| `spamap-branch-member` | 59 | 75 | 0 |
| `spamap-branch-tube` | 34 | 57 | 0 |
| `spamap-branch-recompute` | 22 | 40 | 0 |

此工具比较二进制地址，不是 Markdown 链接或写入正确性的测试。

## X1 只读安全预检

结论：**不要删除这条 stash 或存档分支。** 12-09 计划的删除前提未满足；按原样保留。只读核对了 `git worktree list`、`git stash list`、各 stash 父树及其他命名引用，没有执行 `drop`、删除分支或 `worktree prune`。

- `stash@{0}` 对象 `dab1c62d279f84d6073cf4a56bd7f7de44e82c22` 含基线、暂存父树和未跟踪父树。暂存父树的 9 项与当前 `main` 同 blob；未跟踪父树的 8 项中 3 项在当前 `main` 同 blob，另 5 项在其历史。10 个未暂存的 Rust 文件快照不在其他命名分支、远端跟踪引用或标签的历史；其中 `src/bin/e3d-write.rs`、`src/spatial/branch/geometry.rs` 分别发现 10、6 个去缩进后的新增/替换非空行不在 `main` 同路径。这不是业务等价性判定，不能证明都已被吸收。
- `wip/worktree-archive-20261119/write` 头 `c3f34cae17e0600b6528fb1ba4c2c411102d22f5` 比 `main` 多 1 个未合入提交，`git cherry main` 为 `+`；只有该命名分支包含它。`.kiro/specs/write-path-phase-4-branch-spamap/tasks.md` 与 `ib_tmp.txt` 的准确版本未在其他命名引用历史保留。旧工作树和 `porpoise` 的 `prunable` 登记未动。
