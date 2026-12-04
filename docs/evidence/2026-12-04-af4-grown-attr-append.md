# 取证：AF-4 变长的显式属性挪到显式流末尾，真机对拍

日期：2026-12-04
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` 阶段 A；规则出自 `docs/evidence/2026-12-04-name-order.md`
分支：`wp/af4-grown-attr-append`。实现提交 1933e30，对拍场景提交 0515073。本文不改 `src/`。

## 改了什么

1933e30 在 `src/write/record.rs` 加了 `order_like_committed`（第 1651 行）。一个写会话结束时，元素的显式流从已提交记录的字段顺序出发：

* 没改的字段原样照抄；删掉的属性不写。
* 改了的属性，最终值的数据字不多于已提交值的，原位写最终值。
* 改了的属性，最终值的数据字多于已提交值的，从原位拿掉，追加到显式流末尾。几个都变长的，按它们在已提交流里的先后追加。
* 已提交记录里没有的新属性，再追加到末尾。

比的是数据字，不是字符：文本的数据是一个字符数字加 ceil(字符数 / 4) 个字，所以 11 个字符和 12 个字符都是 4 个字。只看最终值，不看会话中间的值。

## 单元测试

`cargo test --lib write::record::tests::grown_fields`（提交 1933e30，本工作树，6 s）：

```text
test write::record::tests::grown_fields::an_inserted_element_keeps_its_order ... ok
test write::record::tests::grown_fields::a_new_field_appends_and_a_removed_one_leaves_the_rest ... ok
test write::record::tests::grown_fields::only_the_final_value_counts ... ok
test write::record::tests::grown_fields::grown_fields_append_in_committed_order ... ok
test write::record::tests::grown_fields::a_value_that_fits_its_committed_words_stays_in_place ... ok
test write::record::tests::grown_fields::a_value_that_takes_more_words_moves_to_the_end ... ok
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 626 filtered out; finished in 0.00s
```

全量 `cargo test`、clippy、doc 和各 selfcheck 由另一个工作树（`e3d-io-af4-verify`）跑，不在本文里。

## 对拍场景

`tools/e3d/parity_cases/attrs/`，格式同 `parity_cases/smoke`，都改冻结样本的 ZONE `24384/47`（起点显式流 `TYPEX NAME(11) DESC(15) FUNC(4) DUNIO #642951949 #688051939`，记录 1304 字节）。字符串取自 name-order 取证里实测过的 n07、n08、n15。

| 场景 | 改动 | 数据字 前 → 后 |
|---|---|---|
| desc-grown | `DESC` 15 → 35 字符（`'AF4 probe a much longer description'`）| 5 → 10 |
| desc-shrunk | `DESC` 15 → 6 字符（`'AF4 sh'`）| 5 → 3 |
| name-desc-grown | 先 `NAME /AF4-ZONE-RNDESC`（11 → 16），再 `DESC` 15 → 33 | 4 → 5，5 → 10 |
| name-same-words | `NAME /AF4-SAME-12`，11 → 12 字符 | 4 → 4 |

离线：`parity_matrix_selfcheck.ps1 -Scratch D:/e3dio-af4/selfcheck` 输出 `PASS parity-matrix offline (92 assertions)`，其中检查了 attrs 下每个场景都有 `e3d.pml` 和带 `ops` 数组的 `ops.json`。`parity_matrix.ps1 -StandIn` 跑 attrs，4 个都 PASS，说明各 `ops.json` 能 dry-run 也能应用。

## 环境

| 项 | 值 |
|---|---|
| 驱动 | `tools/e3d/parity_matrix.ps1 -Cases <套件> -Scratch D:/e3dio-af4/live` |
| E3D | E3D 3.1 shadow 安装 `E:/reverse/e3d/shadow_e3d31_gen_model_test`，经 `D:/work/plant-code/old/gen-model/target/debug/l3_suite.exe` 拉起（默认的 `D:/Rust/target/debug/l3_suite.exe` 不存在，脚本自己换成了这个）|
| 工程副本 | `D:/e3dio-af4/live/AvevaMarineSample`，本次 smoke 运行前新复制 |
| 起点 | 每个场景一份冻结样本 `ams8000_0001` 的新副本，起点会话 1214，两边都存成会话 1215 |
| cargo | `D:/Rust/.cargo/bin/cargo.exe`，自报 `cargo 1.102.0 (huacnlee/cargo 0.103.0-2)`，忽略 `CARGO_BUILD_BUILD_DIR`，中间产物在 `D:/Rust/.cargo/targets/` 下 |
| 日志 | `D:/e3dio-af4/live-smoke.log`、`live-attrs.log`、`live-rerun-new-equi.log`；smoke 第一次的输出另存在 `D:/e3dio-af4/live-smoke-run1/` |

每个 E3D 日志都有 `PARITY-MATRIX-SAVED`，没有 PML 错误。

## 样本哈希

`D:/work/plant-code/e3d-io-samples/AvevaMarineSample/ams000/ams8000_0001` 的 SHA-256：

| 运行（本地时间）| 之前 | 之后 |
|---|---|---|
| smoke（10:10:21 → 10:11:29）| `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` | `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` |
| attrs（10:15:06 → 10:15:53）| `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` | `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` |
| new-equi 重跑（10:18:44 → 10:18:57）| `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` | `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` |

## 真机表

smoke，67.4 s（含复制工程）：

```text
case             result  seconds   session     page0      base  elements    record     table     page1
delete-leaf      FAIL       13.2       8/0       1/0       1/0       0/0       1/1       0/0       0/0
desc             PASS       12.4       7/0       2/0       1/0       0/0       0/0       0/0       0/0
new-box          FAIL         12       8/0       1/0       1/0       0/0       1/1       0/0       1/1
new-equi         FAIL       12.1       7/0       1/0       0/0       0/0       0/0       0/0       1/1
rename           PASS       12.4       9/0       3/0       2/0       0/0       0/0       0/0       0/0
(each scope: differences/unexempted)
--- delete-leaf FAIL
  record: {"a":[3072,175],"b":[3072,174],"detail":null,"exempt":false,"key":"explicit:CACHID","noun":"EQUI","refno":"24384/24776"}
--- new-box FAIL
  record: {"a":[3072,175],"b":[3072,174],"detail":null,"exempt":false,"key":"explicit:CACHID","noun":"EQUI","refno":"24384/24776"}
  page1: word 5
--- new-equi FAIL
  page1: word 5
--- delete-leaf classified, not failed
  base_writer_claim: page 27228 claim_owner (word 77 4/0)
  table_root_page: session word 207 roots SPAMAP
--- desc classified, not failed
  base_writer_claim: page 27228 claim_owner (word 77 5/0)
--- new-box classified, not failed
  base_writer_claim: page 27228 claim_owner (word 77 6/0)
  table_root_page: session word 207 roots SPAMAP
--- rename classified, not failed
  base_writer_claim: page 27226 last_page (word 5 27229/27228)
  base_writer_claim: page 27227 claim_link (word 9 27229/5158)
  table_root_page: session word 7 roots INDEX
  table_root_page: session word 201 roots NAME
```

attrs，46.5 s：

```text
case             result  seconds   session     page0      base  elements    record     table     page1
desc-grown       PASS       11.4       8/0       3/0       2/0       0/0       0/0       0/0       0/0
desc-shrunk      PASS         11       8/0       3/0       2/0       0/0       0/0       0/0       0/0
name-desc-grown  PASS       11.5       9/0       3/0       2/0       0/0       0/0       0/0       0/0
name-same-words  PASS       10.7       9/0       2/0       2/0       0/0       0/0       0/0       0/0
(each scope: differences/unexempted)
--- desc-grown classified, not failed
  base_writer_claim: page 27226 last_page (word 5 27229/27228)
  base_writer_claim: page 27227 claim_link (word 9 27229/5158)
  table_root_page: session word 7 roots INDEX
--- desc-shrunk classified, not failed
  base_writer_claim: page 27226 last_page (word 5 27229/27228)
  base_writer_claim: page 27227 claim_link (word 9 27229/5158)
  table_root_page: session word 7 roots INDEX
--- name-desc-grown classified, not failed
  base_writer_claim: page 27226 last_page (word 5 27229/27228)
  base_writer_claim: page 27227 claim_link (word 9 27229/5158)
  table_root_page: session word 7 roots INDEX
  table_root_page: session word 201 roots NAME
--- name-same-words classified, not failed
  base_writer_claim: page 27226 last_page (word 5 27229/27228)
  base_writer_claim: page 27227 claim_link (word 9 27229/5158)
  table_root_page: session word 7 roots INDEX
  table_root_page: session word 201 roots NAME
```

new-equi 单独重跑（`-Only new-equi`，同一份工程副本），13.4 s：

```text
case             result  seconds   session     page0      base  elements    record     table     page1
new-equi         FAIL       11.4       7/0       1/0       0/0       0/0       0/0       0/0       1/1
(each scope: differences/unexempted)
--- new-equi FAIL
  page1: word 5
```

`base_writer_claim` 和 `table_root_page` 是比较器点名归类的 E3D 已知写法（`docs/evidence/2026-12-04-comparator-e3d-claims.md`），不算失败。本次没有加任何豁免。

## attrs 的显式流

`examples/explicit_stream.rs` 的 `changes 1214 latest` 读 ZONE `24384/47`。四个场景里 E3D 和 e3d-io 的显式流逐字段相同：

| 场景 | 改后的显式流（两边相同）| 记录字节 | 位置 |
|---|---|---|---|
| desc-grown | `TYPEX NAME FUNC DUNIO #642951949 #688051939 DESC` | 1304 → 1324 | `DESC` 挪到末尾 |
| desc-shrunk | `TYPEX NAME DESC FUNC DUNIO #642951949 #688051939` | 1304 → 1296 | 原位，记录短 2 个字 |
| name-desc-grown | `TYPEX FUNC DUNIO #642951949 #688051939 NAME DESC` | 1304 → 1328 | 两个都到末尾，`NAME` 在前 |
| name-same-words | `TYPEX NAME DESC FUNC DUNIO #642951949 #688051939` | 1304 → 1304 | 原位，只变字 298 到 301 和头部字 6 到 9 |

name-same-words 的头部字 6、8 两边是不同的绝对页号（E3D 27230，e3d-io 27229），这是两边追加页的次序不同；比较器不把它报成差异。

## smoke 的结果和意外

* rename：0 个未豁免差异。冒烟时的 `explicit:order` 差异没有了，`NAME` 两边都挪到末尾。
* desc：PASS，符合预期。
* new-equi：预期 PASS，结果 FAIL，只差页 1 字 5，见下。
* delete-leaf：只剩 EQUI `24384/24776` 的 `explicit:CACHID`，E3D 175、e3d-io 174（D1，另有修复）。没有豁免。
* new-box：同一个 `CACHID` 差异，另加页 1 字 5。

### 意外：页 1 字 5

| 副本 | 页 1 字 0 到 7（大端）|
|---|---|
| 冻结样本 | `1 4294967295 8 24384 26731 0 32576 99` |
| new-equi E3D | `1 4294967295 8 24384 26732 7 32576 99` |
| new-equi e3d-io | `1 4294967295 8 24384 26732 0 32576 99` |
| new-box E3D | `1 4294967295 8 24384 26732 6 32576 99` |
| new-box e3d-io | `1 4294967295 8 24384 26732 0 32576 99` |
| new-equi 重跑，E3D / e3d-io | 字 5 为 14 / 0 |
| 之前的矩阵 `D:/e3dio-parity-matrix/new-equi`、`new-box`，E3D | 字 5 为 0 |

字 3 到 5 是一个桶表项：extent 24384、计数 26731 → 26732、第三字（S6b 的 `[extent,counter,third]`）。只有分配了新元素的两个场景抬了计数，也只有它们在字 5 上不同。E3D 在字 5 写的值等于它这个会话的 RUNUM（会话 1215 的 tail：new-box 6，new-equi 7，重跑 14）。

之前那次矩阵 new-equi PASS：那次 E3D 在 SAVEWORK（会话 1215）之后还写了退出时的 `Saving Meta Data.` 会话 1216（reason 15，runum 13），页 1 字 5 是 0，和 e3d-io 相同。今天 smoke、attrs、重跑的 E3D 副本里都没有 reason 15 的会话，最新会话都是 1215。两次的驱动日志相同：`L3-DONE written 5s ago but the session has not exited ... terminating it`。`parity_exempt.tsv` 里 `CLAIM:value:0@DBMETA` 写的是同一种机制：E3D 开着会话时用写者号占着，退出会话时放掉。这里是在页 1 上。

这个差异不在显式流里，和本文的规则无关。没有豁免它。页 1 怎么比（只比 SAVEWORK 那一刻，还是把这个字归类成 E3D 的写者占用）另行决定。

## 实测和推断

| 说法 | 依据 |
|---|---|
| e3d-io 对一个已有文本属性变长、变短、等字数的改动，写出的显式流顺序和记录长度与 E3D 3.1 相同 | 实测：attrs 4 个场景，0 个未豁免差异，显式流逐字段相同 |
| 比的是字数不是字符数 | 实测：name-same-words（11 → 12 字符，原位）|
| 同一会话 `NAME`、`DESC` 都变长，按已提交流的先后追加 | 实测：name-desc-grown；只有这一对，旧流里 `NAME` 在 `DESC` 前 |
| 冒烟 rename 的顺序差异已消除 | 实测：smoke rename 0 个未豁免差异 |
| desc、new-equi 的显式流照旧 | 实测：desc PASS；new-equi 记录、元素、表都 0 差异，只差页 1 字 5 |
| 页 1 字 5 的差异来自 E3D 没写出退出会话 | 推断：值等于 RUNUM，写了退出会话的那次是 0；没在同一份副本上同时看到两种结果 |
| 非文本的变长属性（例如类型字 6144 的数组字段）同样按数据字判断 | 推断，未测 |
| `NAME`、`DESC` 以外的属性对也按已提交流先后追加；旧流里 `DESC` 在 `NAME` 前时也如此 | 推断，未测 |
| 同一会话里一个属性先删掉再设回，按最终值和已提交值比 | 推断，真机未测；单元测试 `a_new_field_appends_and_a_removed_one_leaves_the_rest`、`only_the_final_value_counts` 只说明 e3d-io 按规则写 |
| 同一会话里一个变长属性和一个新属性，变长的在前 | 推断，未测 |

## 重跑

```powershell
cd D:/work/plant-code/old/vendor/e3d-io-af4
$env:CARGO_BUILD_BUILD_DIR = 'D:/Rust/.cargo/targets/e3d-io-af4'
pwsh -NoProfile -File tools/e3d/parity_matrix.ps1 -Cases tools/e3d/parity_cases/smoke -Scratch D:/e3dio-af4/live
pwsh -NoProfile -File tools/e3d/parity_matrix.ps1 -Cases tools/e3d/parity_cases/attrs -Scratch D:/e3dio-af4/live
cargo build --example explicit_stream
& target/debug/examples/explicit_stream.exe D:/e3dio-af4/live/name-desc-grown/e3d_db changes 1214 latest
```

一次只能跑一个真机任务。第一次跑要复制整个工程（约 2.8 GB），之后每个场景约 11 到 13 s。

## 追加：E3D 的退出会话和无效运行（11:07 起）

用户决定页 1 字 5 在驱动里修，不豁免：每个真机会话都要干净退出，E3D 在比较之前写出 reason 15 的 `Saving Meta Data.` 会话。

### 驱动改动

* `tools/e3d/parity_matrix.ps1` 新参数 `-QuitGraceSeconds`（默认 120），设成 l3_suite 的 `E3D_MCP_DONE_GRACE_SECS`：`L3-DONE` 之后等 E3D 自己退出的时间从 5 s 变成 120 s。
* `Get-ShutdownVerdict`：只有 l3_suite 既没杀掉也没超时 E3D，而且 SAVEWORK 会话之后有一个 reason 15 的会话，这次运行才有效。否则场景记为 `INVALID`，不比较，e3d-io 那一半也不跑，脚本退出码 2。`-RediffOnly` 保留之前的 `INVALID`。
* `parity_matrix_selfcheck.ps1` 离线测这个判定（干净退出、重试后只看最后一次、被杀、超时、没有 reason 15 会话、没有驱动证据），共 99 条断言通过。

### 真机：smoke 全部无效

smoke，634.6 s：

```text
case             result  seconds   session     page0      base  elements    record     table     page1
delete-leaf      INVALID    126.8         -         -         -         -         -         -         -
desc             INVALID    126.7         -         -         -         -         -         -         -
new-box          INVALID    126.8         -         -         -         -         -         -         -
new-equi         INVALID    126.1         -         -         -         -         -         -         -
rename           INVALID    126.3         -         -         -         -         -         -         -
(each scope: differences/unexempted)
--- delete-leaf INVALID: invalid run, not compared: E3D had not exited 120 s after L3-DONE and l3_suite killed it (tail markers reached: 0)
--- desc INVALID: invalid run, not compared: E3D had not exited 120 s after L3-DONE and l3_suite killed it (tail markers reached: 0)
--- new-box INVALID: invalid run, not compared: E3D had not exited 120 s after L3-DONE and l3_suite killed it (tail markers reached: 0)
--- new-equi INVALID: invalid run, not compared: E3D had not exited 120 s after L3-DONE and l3_suite killed it (tail markers reached: 0)
--- rename INVALID: invalid run, not compared: E3D had not exited 120 s after L3-DONE and l3_suite killed it (tail markers reached: 0)
```

每个 E3D 副本的最新会话都是 1215（reason 0），没有 reason 15 的会话：delete-leaf runum 15、desc 16、new-box 17、new-equi 18、rename 19。new-equi 又单跑两次诊断（11:26、11:29），都是 `INVALID`（125.7 s、129.4 s），最新会话 1215，runum 20、21。attrs 没有按新驱动重跑：smoke 已经说明每个场景都会无效。

| 运行（本地时间）| 之前 | 之后 |
|---|---|---|
| smoke（11:07:30 → 11:18:05）| `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` | `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` |
| new-equi 诊断 1（11:26:27 → 11:28:38）| `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` | `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` |
| new-equi 诊断 2（11:29:51 → 11:32:04）| `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` | `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` |

### 查到的

* l3_suite 收尾用 `taskkill /PID <pid> /T /F`，是硬杀，E3D 没有机会走退出流程。`spamap_probe.ps1`、`s6b_probe.ps1` 用 `Stop-Process -Force`，也一样。
* `QUIT` 本身不返回：120 s 内一个收尾标记都没写（`L3-AFTER-QUIT` 的日志都没出现）。观察进程（`D:/e3dio-af4/diag/observe-new-equi.txt`）：没有对话框，只有一个不可见的控制台窗口，控制台缓冲区是空的（光标 0,0）；49 个线程都在等待，其中 6 个在 `ExecutionDelay`（轮询睡眠），120 s 里 CPU 只涨了约 1 s。
* des.exe 有一个子进程 `PDMSConsole.exe`（没有窗口）。只杀它，des.exe 40 s 后仍在 `QUIT` 里，也没写会话（`D:/e3dio-af4/diag/observe-close-new-equi.txt`）。
* reason 15 会话只出现在今天 08:15 以前的运行：`D:/e3dio-parity-matrix`（02:31，会话 1216 比 1215 晚 5 s）和 `D:/e3dio-live-probes`（08:14:46，会话 1216 比 1215 晚 5 s）。这些运行同样是 `L3-DONE` 5 s 后被硬杀，会话的时间正好是杀的那一刻。10:10 以后的运行一次都没有。
* 安装目录的 `_avevaconfiguration.xml` 最后一次写在 08:14:49，内容和其他各个安装的副本相同。像是 E3D 走完退出流程时顺手重写的，那之后再没走完过。`E3DNativeFixup.dll` 自 2026-08-09 未变；08:14 到 10:10 之间安装目录和 gen-model 里没有别的相关文件变动。

### 结论和没解决的

在这台机器上，现在没有已知的办法让 E3D 每次都干净退出。不是宽限不够，是 `QUIT` 不返回。08:14 以前那几次 reason 15 会话是硬杀时赶上的。新驱动不再把这种运行当作有效的来比较，所以真机矩阵现在每个场景都是 `INVALID`，直到找到让 `QUIT` 返回的办法。08:14 到 10:10 之间是什么变了，没有查出来。

## 追加：撤回 47f290e 之后重跑（cb88deb，13:30）

47f290e 把被杀掉的运行判成 `INVALID`。这台机器上 E3D 从不走完 `QUIT`，所以每个场景都无效，矩阵给不出任何结论。用户决定撤回这个判定，另查原因；47f290e 由 cb88deb 撤回（cb88deb 之前的 4822195 合入了重新录制的 golden）。cb88deb 的 `tools/` 和 518bc30 相同，驱动又在 `L3-DONE` 5 s 后杀掉 E3D。

smoke，69.7 s（13:30:55 → 13:32:05）：

```text
case             result  seconds   session     page0      base  elements    record     table     page1
delete-leaf      FAIL       13.8       8/0       1/0       1/0       0/0       1/1       0/0       0/0
desc             PASS       15.9       7/0       2/0       1/0       0/0       0/0       0/0       0/0
new-box          FAIL       12.6       8/0       1/0       1/0       0/0       1/1       0/0       1/1
new-equi         FAIL       13.1       7/0       1/0       0/0       0/0       0/0       0/0       1/1
rename           PASS       12.3       9/0       2/0       2/0       0/0       0/0       0/0       0/0
(each scope: differences/unexempted)
--- delete-leaf FAIL
  record: {"a":[3072,175],"b":[3072,174],"detail":null,"exempt":false,"key":"explicit:CACHID","noun":"EQUI","refno":"24384/24776"}
--- new-box FAIL
  record: {"a":[3072,175],"b":[3072,174],"detail":null,"exempt":false,"key":"explicit:CACHID","noun":"EQUI","refno":"24384/24776"}
  page1: word 5
--- new-equi FAIL
  page1: word 5
--- delete-leaf classified, not failed
  base_writer_claim: page 27228 claim_owner (word 77 22/0)
  table_root_page: session word 207 roots SPAMAP
--- desc classified, not failed
  base_writer_claim: page 27228 claim_owner (word 77 23/0)
--- new-box classified, not failed
  base_writer_claim: page 27228 claim_owner (word 77 24/0)
  table_root_page: session word 207 roots SPAMAP
--- rename classified, not failed
  base_writer_claim: page 27226 last_page (word 5 27229/27228)
  base_writer_claim: page 27227 claim_link (word 9 27229/5158)
  table_root_page: session word 7 roots INDEX
  table_root_page: session word 201 roots NAME
```

attrs，52.4 s（13:32:06 → 13:32:59）：

```text
case             result  seconds   session     page0      base  elements    record     table     page1
desc-grown       PASS       13.1       8/0       3/0       2/0       0/0       0/0       0/0       0/0
desc-shrunk      PASS       13.2       8/0       3/0       2/0       0/0       0/0       0/0       0/0
name-desc-grown  PASS       12.4       9/0       3/0       2/0       0/0       0/0       0/0       0/0
name-same-words  PASS       11.8       9/0       3/0       2/0       0/0       0/0       0/0       0/0
(each scope: differences/unexempted)
--- desc-grown classified, not failed
  base_writer_claim: page 27226 last_page (word 5 27229/27228)
  base_writer_claim: page 27227 claim_link (word 9 27229/5158)
  table_root_page: session word 7 roots INDEX
--- desc-shrunk classified, not failed
  base_writer_claim: page 27226 last_page (word 5 27229/27228)
  base_writer_claim: page 27227 claim_link (word 9 27229/5158)
  table_root_page: session word 7 roots INDEX
--- name-desc-grown classified, not failed
  base_writer_claim: page 27226 last_page (word 5 27229/27228)
  base_writer_claim: page 27227 claim_link (word 9 27229/5158)
  table_root_page: session word 7 roots INDEX
  table_root_page: session word 201 roots NAME
--- name-same-words classified, not failed
  base_writer_claim: page 27226 last_page (word 5 27229/27228)
  base_writer_claim: page 27227 claim_link (word 9 27229/5158)
  table_root_page: session word 7 roots INDEX
  table_root_page: session word 201 roots NAME
```

每个 E3D 副本 SAVEWORK 之后有没有 reason 15 会话（驱动证据：每个场景都是 `forced_after_done`，收尾标记 0）：

| 场景 | 最新会话 | reason 15 会话 |
|---|---|---|
| delete-leaf | 1215，reason 0，runum 22 | 没有 |
| desc | 1215，reason 0，runum 23 | 没有 |
| new-box | 1215，reason 0，runum 24 | 没有 |
| new-equi | 1215，reason 0，runum 25 | 没有 |
| rename | 1215，reason 0，runum 26 | 没有 |
| desc-grown | 1215，reason 0，runum 27 | 没有 |
| desc-shrunk | 1215，reason 0，runum 28 | 没有 |
| name-desc-grown | 1215，reason 0，runum 30 | 没有 |
| name-same-words | 1215，reason 0，runum 31 | 没有 |

| 运行（本地时间）| 之前 | 之后 |
|---|---|---|
| smoke（13:30:55 → 13:32:05）| `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` | `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` |
| attrs（13:32:06 → 13:32:59）| `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` | `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56` |

和预期相同：rename、desc 0 个未豁免差异；delete-leaf 只剩 EQUI `24384/24776` 的 `CACHID`（D1）；new-box 是 `CACHID` 加页 1 字 5；new-equi 只有页 1 字 5（没有赶上 reason 15 会话）；attrs 四个都是 0 个未豁免差异。没有新增豁免。


