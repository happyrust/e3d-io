# 取证：阶段 A 五个分支合在一起的对拍（集成验证）

日期：2026-12-06
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` 阶段 A 的集成验证与 AM
分支：`wp/stage-a-integration`，只用于验证，不替代各 PR

## 合了什么

| 步 | 提交 | 内容 | 冲突 |
|---|---|---|---|
| 起点 | `d6d6999` | `wp/a7-sctn`，已含 `wp/af3-cachid-bump`（写出主干，A0 至 A5、A7 前三单元）与 `wp/a7-catalogue`（带目录的 NOZZ）、目录型材 SCTN | — |
| merge `wp/a6-references` | `6b67706` | 引用表与分组（`f43b1db`） | 无，CHANGELOG 与计划台账自动合并 |
| merge `wp/a8-text` | `b0df07e` | 中文与字符集（`a823fdd`） | 计划 §3 小结一处（A7 目录件一段与 A8 一段），两段都保留 |

三个分支的 merge-base 都是 `wp/af3-cachid-bump` 的 `d5cd72b`，没有 rebase。`src/write/cachid.rs`（A6 的子树遍历与 A7 的重排规则）自动合并。`tools/e3d/parity_matrix.ps1` 与 `parity_matrix_selfcheck.ps1` 合并后与 `wp/a8-text` 的版本逐字相同，别的分支没有改它们。

## 离线

在 `b0df07e` 上，持 `D:/work/plant-code/cargo-test.lock`：

- `cargo test --all-targets --no-fail-fast -- --test-threads=4`：192 个测试可执行文件，1236 通过 / 0 失败 / 35 忽略，没有 "never executed"。
- `cargo clippy --all-targets -- -D warnings`：0 警告。
- `tools/e3d/parity_matrix_selfcheck.ps1`：`PASS parity-matrix offline (308 assertions)`。

## 真机

同一提交，先 cargo 锁再 `D:/work/plant-code/e3d-live.lock`，2026-12-06 21:31–21:48 一次跑完八族，每族 `pwsh -NoProfile -File tools/e3d/parity_matrix.ps1 -Cases tools/e3d/parity_cases/<族> -Scratch D:/e3dio-int/<族>`：

| 族 | 场景 | 结果 | 用时 |
|---|---|---|---|
| `smoke` | 5 | PASS 5 | 62 s |
| `attrs` | 17 | PASS 17 | 204 s |
| `structure` | 9 | PASS 9 | 106 s |
| `create` | 22 | PASS 22 | 226 s |
| `branch` | 6 | PASS 6 | 69 s |
| `references` | 19 | PASS 19 | 200 s |
| `text` | 8 | PASS 6、REFUSED 2（`desc-121-ascii`、`desc-121-cjk`） | 82 s |
| `text/format0` | 5 | PASS 4、REFUSED 1（`desc-unmappable`） | 21 s |
| 合计 | 91 | PASS 88、REFUSED 3、FAIL 0、ERROR 0、INVALID 0 | |

每族的 `results.json` 原样存在 `docs/evidence/2026-12-06-stage-a-integration/<族>.json`（`text/format0` 存为 `text-format0.json`），`docs/write-status-matrix.md` 的「E3D 对拍」一列由它们生成。REFUSED 的三个场景两边都拒写：E3D 报 `(2,9)`（121 个字符的 `DESC`）与 `(2,89)`（`FORMAT 0` 里的 U+2013），e3d-io 的 dry-run 同样报错。单个场景最长 15.4 s（`attrs/name-desc-grown`），远在计划 A2 的 120 s 失败线以内；整个矩阵 17 分钟，在 30 分钟以内。

冻结样本：`D:/work/plant-code/e3d-io-samples` 下 3305 个文件的哈希清单（每行 SHA-256、长度、路径）运行前后相同，清单本身的 SHA-256 前后都是 `CA8420C3CAC05C8A93CB25D3DC630EAF4FC48B9C834221357C4A0B36739DE63D`；`tools/mission/check-samples.ps1` 前后退出码都是 0。每族 `results.json` 记的源库哈希前后一致：`ams8000_0001` 为 `B866295A5ECC…`，`TES023` 为 `CDB87F444680…`。

## 结论

- 五个 PR 合在一起没有互相打架：A6 的引用表与删除连带、A7 的目录型包围盒、A8 的文本写法同在一份代码上，八族 91 个场景与各分支单独跑时的结果相同（各分支单独时：smoke 5、attrs 17、structure 9、create 22、branch 6、references 19 全 PASS；text 6 + 2 REFUSED；text/format0 4 + 1 REFUSED）。
- 没有查出差异，AF-50 到 AF-59 一个都没用，集成分支上没有修复提交，没有要回到哪个 PR 的改动。
- 集成分支只加了 AM（`docs/write-status-matrix.md`、`tools/mission/status-matrix.ps1`、`README.md`）与本证据。

## 没有覆盖的

- `write_gate.ps1`、`group_gate.ps1`、`alternate_write_gate.ps1`、`format0_gate.ps1` 这些「E3D 读回」门禁没有在集成分支上重跑，矩阵里那一列引用它们的存档运行。
- `tools/e3d/parity_cases_blocked/branch/gmre-less-bend` 仍拒写，不在对拍里。

## 第二轮：合并 A6 的整宽 `set_reference_array`（2026-12-06 晚）

- 把 `github/wp/a6-references`（`fda58fc`：`reverse::set_reference_array` 也按类型 17 整宽写，与 AF-23 一致；PR #11 重录 `off_compat_phase4.json` 一条金样）merge 进来，合并提交 `58e065d`，没有冲突，没有 rebase。
- 持 cargo 锁：全量 `cargo test --all-targets --no-fail-fast -- --test-threads=4` 1237 通过 / 0 失败 / 35 忽略，没有 "never executed"；clippy `-D warnings` 0 警告。
- 真机（先 cargo 锁再真机锁，22:57–23:03）：A6 只改了离线写出函数，按编排者安排只重跑 `references` 19/19 PASS 与 `smoke` 5/5 PASS；两族的 `results.json` 替换了第一轮的同名文件，其余六族沿用第一轮。冻结样本 3305 个文件的哈希清单前后相同（`CA8420C3…DE63D`），`check-samples.ps1` 前后 0。
- 状态矩阵 TB-09 改为「反向引用数组按整宽写」，写＝支持，E3D 读回与 E3D 对拍＝无样本（没有直接走 `set_reference_array` 的场景）。它仍单独成行、不并进 ST-17 / TB-04：那两行的对拍来自经 `attr::set_attribute` 的 `references/ref17-*`，并进去会让这条没有场景的离线路径借用它们的「支持」。
