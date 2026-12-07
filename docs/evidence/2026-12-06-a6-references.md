# 取证：引用表与分组的写出与 E3D 3.1 对拍（A6）

日期：2026-12-06
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` A6；修复 AF-20 至 AF-24
场景：`tools/e3d/parity_cases/references/`，起点是冻结样本 `ams8000_0001` 的会话 1214

## 冻结样本里有什么

用 `examples/references_census.rs` 和 `examples/ref_array_census.rs` 普查了 `D:\work\plant-code\e3d-io-samples` 下的 658 个文件（571 个能读）：

| 对象 | 样本里的情况 |
|---|---|
| 类型 16 引用表 | `ams8000_0001` 有 `SPRE`、`LSTU`、`HSTU`、`CATR`、`ISPE` 五张表，目标全在别的库（目录库） |
| 类型 17 引用数组 | `ams8000_0001` 没有；语料里有 `HCREF`、`TCREF`、`CONNRE`（电缆桥架库）、`MDSYSF`（EQUI、PIPE、BRAN，目标在 `ams251046`）、`SCSYSF`、`SCSYSD` |
| `GROU` | 没有一个实例 |
| `GPWL` / `GPSET` / `GPITEM` | 只在 `ams251011_0001`：4 / 25 / 239 个 |
| `GPRFTY` | 239 个 `GPITEM` 都没有 |

没有样本的两样（`GROU` 的写法、非零 `GPRFTY`）这次由 E3D 自己在对拍里写出，场景的结果就是样本。

## 真机探针（不是对拍场景）

在 `ams8000_0001` 的副本上让 E3D 3.1 执行，读它写出的库和日志：

1. `GPREF =24384/24776` 在 `GPITEM` 上能设，`Q ATT` 显示 `SItem /1-LNR-Q005-PJ`。字典导出里没有 `GPREF`。
2. `SITEM =<元素>` 与 `GPREF =<元素>` 写出的记录逐字相同：`GPREF` 在隐式区第 11、12 字，没有显式字段。
3. `SITEM ILEA TUBE OF =24384/26231`：`GPREF` 存的是 ELBO 自己的 refno，另写一个显式字段 `GPRFTY`，类型码 `3 << 10`，值 710633，即 `db1_hash("TUBI")`。`GPREF ILEA TUBE OF ...` 只存 ELBO，不写 `GPRFTY`。
4. 隐含管身的有无：`ILEA TUBE` 在 24384/26230（197 mm）、24384/26238（435 mm）、24384/26231（312 mm）上成立，在 24384/26239、24384/26246 上报 "Implied tube does not exist (length < 1mm)"，在 24384/2945 上报 "does not have attribute TEXIST"。这 6 个元件在起点 `SPAMAP` 里有没有 `k` 1 的管身条目，与 E3D 的回答一一对应（有管身的 3 个都有，没有的 3 个都没有）。
5. `MDSYSF =2013287590/9`（语料里的目标）报 "Undefined reference (DB number 251046)"：这个 MDB 不含 `ams251046`。`MDSYSF =24384/47`（ZONE）报 "Trying to put a reference of illegal type"。目标换成在本库新建的 `SYSGRP` 后可以设。
6. `NEW GPITEM` 在 `GPSET` 处执行时，新元素排在成员表最前面，和其他 `NEW` 一样。

## 场景与结果

| 场景 | 内容 | 首跑 | 修复后 |
|---|---|---|---|
| `ref16-set` | 新建的空 ZONE 设 `ISPE`（类型 16，隐式） | PASS | PASS |
| `ref16-unset` | 同上，设回 `=0/0` | PASS | PASS |
| `gpref-change` | `GPITEM.GPREF` 从 BOX 改到 EQUI | e3d-io 拒写（AF-20） | PASS |
| `gpref-delete-target` | 删去 `GPREF` 指向的 BOX | e3d-io 拒写（AF-20），之后 FAIL（AF-21） | PASS |
| `ref16-change-delete` | 改 `GPREF` 再删原目标，同一会话 | e3d-io 拒写（AF-20） | PASS |
| `ref17-set` | EQUI 的 `MDSYSF`（类型 17，显式）由空到一项 | FAIL（AF-23） | PASS |
| `ref17-add-slot` | `MDSYSF` 一项增到两项 | FAIL（AF-23） | PASS |
| `ref17-remove-slot` | `MDSYSF` 两项减到一项 | FAIL（AF-23） | PASS |
| `gpwl-new` | WORL 下 `NEW GPWL` | PASS | PASS |
| `gpset-new` | `NEW GPSET` | PASS | PASS |
| `grou-new` | `NEW GROU` | PASS | PASS |
| `gpitem-gpref` | `NEW GPITEM` 后设 `GPREF` | e3d-io 拒写（AF-20） | PASS |
| `gpitem-sitem` | `NEW GPITEM` 后设 `SITEM` | e3d-io 拒写（AF-20） | PASS |
| `gprfty-tubi` | `SITEM ILEA TUBE OF` 一个元件 | e3d-io 拒写（AF-20） | PASS |
| `gprfty-clear` | 带 `GPRFTY` 的 `GPITEM` 改 `SITEM` 到普通元素 | e3d-io 拒写（AF-20） | PASS |
| `grou-add` | `GADD` | PASS | PASS |
| `grou-remove` | `GREM` | PASS | PASS |
| `grou-delete-member` | 删去 `GROU` 列表里的 BOX | FAIL（AF-22） | PASS |
| `ispe-populated-zone` | 有 1,633 个子孙的 ZONE 24384/47 设 `ISPE` | e3d-io 拒写（子树包围盒）；合并 A7 后 FAIL（AF-24） | PASS |

第 19 个场景 `ispe-populated-zone`：在 ZONE 24384/47 上设 `ISPE`。`ISPE` 按字典 `DCHC` 会重算整棵子树的 `SPAMAP`。首轮时这个 ZONE 下有很多 e3d-io 还算不出包围盒的名词，`SpatialPolicy::Require` 下拒写（`MissingAabb NoValue`），场景放在 `parity_cases_blocked/references/`，`ref16-*` 改用新建的空 ZONE。合并 A7 的 `9447b24`（无目录 SCTN、PNOD / SNOD、无成员 PANE 与 box type 1 元素的包围盒）后，e3d-io 能算出整棵子树，不再拒写，场景移回 `parity_cases/references/`，见下文「合并 A7 之后」。

## 合并 A7 之后

合并 `wp/af3-cachid-bump` 的 `9447b24` 后重跑 `ispe-populated-zone`：

- e3d-io 不再拒写。ZONE 24384/47 下是 124 个 STRU、124 个 FRMW、500 个 SCTN、389 个 SNOD、248 个 PNOD、248 个 PJOI（`examples/spatial_subtree.rs`），整棵子树的包围盒都能算出，重算后 `SPAMAP` 两边一致。
- 首跑 FAIL，查出 AF-24：E3D 设 `ISPE`（字典 `DCHC` 4）时，把子树里所有 500 个 SCTN 和 248 个 PNOD 的 `CACHID` 加 1，别的元素（STRU、FRMW、SNOD、PJOI 和 ZONE 自己）不动，这些载体的 `CLAIM` 也不动。e3d-io 只重写了 ZONE。
- 修 AF-24 后 PASS。

## 差异

### AF-20：`GPREF` 与 `SITEM`

E3D 接受 `GPREF =<ref>`，e3d-io 因为字典导出里没有 `GPREF` 而拒写（"not an attribute in E3D's dictionary"）；`SITEM` 是 E3D 自己的命令用的伪属性，e3d-io 没有。

修法：
- `dictionary::UNLISTED_WRITABLE` 列出导出里没有、E3D 却能设的属性，目前只有 `GPREF`。
- `Transaction::set` 对 `GPITEM` 的 `SITEM` 按 `DB_PseudoGroupSITEM::putAtt`（`Core3D.dll` `0x108BAB50`，见 `docs/evidence/2026-11-29-group-write.md`）写：先 `GPREF`，再 `GPRFTY`，隐含管身写 710633，否则写 0，0 不留显式字段。
- `ILEA TUBE OF <元件>` 只在能证明有管身时写：元件在本库、属主是 `BRAN`、本事务没改它和它的分支，并且起点 `SPAMAP` 有它的 `k` 1 条目。否则拒写（`TransactionError::NoImpliedTube`），对应 E3D 的 "Implied tube does not exist"。`SPAMAP` 判据只测了 6 个元件，是推断。

### AF-21：删去 `GPREF` 的目标

E3D 删 BOX 时，把 `GPREF` 指向它的 `GPITEM` 也删了（记录没了，`GPSET` 成员表少一项，`GPREF` 表少一条，`GPSET` 的 `CLAIM` 会话号提到本会话）。e3d-io 原来只删 BOX。

### AF-22：删去 `GROU` 列表里的元素

E3D 删 BOX 时，把它从 `GROU` 的引用成员表里去掉（`GROU` 记录重写，`GPWL` 的 `CLAIM` 会话号提到本会话）。e3d-io 原来留着一个指向已删元素的成员。

AF-21、AF-22 的修法：`Transaction::delete` 先找出被删元素及其子孙的持有者：起点 `GPREF` 表里的引用者和本事务写的 `GPITEM`（按当前 `GPREF` 判断，`ref16-change-delete` 里已改走的不删），以及本库所有引用型成员表名词（`desvir.dat` 里只有 `GROU`，每个事务扫一次记录头）和本事务写的这类元素。别的库里的持有者不归这个文件管，e3d-io 不动；E3D 会在那些库里自己改，这一点没有实测。删子孙时也找持有者，这是按同一规则推断，没有单独的场景。

### AF-23：类型 17 显式数组的宽度

E3D 3.1 写 `MDSYSF` 时，显式字段按描述子的整宽写：`[count][10 对]` 共 21 字，未用的对为 0，一项、两项都是这样。e3d-io 只写有的那几对（3 字、5 字）。语料里 2,822 个类型 17 显式字段全是紧凑形式（3、5、7、9 字），它们不是 PML 赋值写出的（导入或别的版本），不能拿来否定 E3D 3.1 的实测。

修法：`attr::set_attribute` 把作为值给出的显式类型 17 数组（`RefNoArray`）补齐到 `wide.storage_words`。读回的原字（`RawWords`）原样写回，所以为改别的属性而重写的记录保留它原来的紧凑字段。其他存储类型的显式数组不变（`attrs/` 族照旧 PASS）。`reverse::set_reference_array` 起初仍按项数写，因为改它会使 `write_stage2_tables` 的 `off_compat_phase4` 金样变化，按计划要先评审。用户评审后决定一并改为整宽：它现在同样补齐到 `wide.storage_words`（单元测试 `a_reference_array_is_written_as_e3d_wrote_mdsysf` 钉住 E3D 在 `ref17-set` 里写出的 21 字）。重录的金样只有一条：`off_compat_phase4.json` 的 `write_stage2_tables::a_reference_array_moves_one_edge_per_entry_and_a_deleted_referrer_withdraws_them_all#0`（`ams251142_0001` 上把一个 CWBRAN 的 `HCREF` / `TCREF` 改写后删去引用者），SHA-256 由 `E4B44469…99B9A` 变为 `A4B05E07…F030A`，长度 339,968 字节不变（两条 201 字的字段仍落在原来的页里）；`tools/golden/rerecord_keys.ps1` 两次录制一致。e3d-io 自己的写入路径（`e3d-write apply`、`Transaction::set`）不经过这个函数，所以没有能单独覆盖它的真机场景；它与 `attr::set_attribute` 现在写出同一形式，后者由 `ref17-*` 真机对拍。

### AF-24：`DCHC` 4 的属性改动抬高子树里的载体

E3D 3.1 给一个元素改了字典 `DCHC` 为 4 的自身属性时，它下面每一层的载体（`cachid::CARRIER_NOUNS`）`CACHID` 都加 1，而这些载体的 `CLAIM` 不动。这与 A7 查出的 AF-12（移动或重排一个元素时子树载体加 1）是同一种写法，只是 STRU 自己不因此加 1。

修法：`cachid::relocated_subtree_carriers` 对"自身有 `DCHC` 4 的属性改动"的元素也遍历子树；子树载体照 AF-12 进 `claim_kept`。实测的是非载体（ZONE）的情形；载体自己的这种改动（例如 EQUI 的 `NUMB`）也连带抬高它下面的载体，是按同一规则推断，现有场景里这些 EQUI 下面没有载体。

## 复现

```powershell
cargo run --release --example references_census -- D:\work\plant-code\e3d-io-samples
cargo run --release --example ref_array_census -- D:\work\plant-code\e3d-io-samples
pwsh -File tools/e3d/parity_matrix.ps1 -Cases tools/e3d/parity_cases/references -Scratch D:\e3dio-a6-matrix
cargo test --test write_group_sitem --test write_delete_holders
```
