# 取证：带目录的 NOZZ 的 SPAMAP 包围盒（A7，wp/a7-catalogue）

日期：2026-12-06
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` A7 的剩余缺口之二：带目录的 NOZZ
场景：`tools/e3d/parity_cases/create/nozz-catalogued`（新建 NOZZ，CATR `13244/217568`，挂 `ams5052_0001`–`ams5054_0001`）

## 规则

取证见 `docs/evidence/2026-12-06-a7-primitive-aabb.md` 的 `aabb.uncatalogued`：NOZZ 是 `BOXELE` 的 box type 24；`dbboxlib/MBXCMP` @ `0x1037095C` 先读 SPRE，读不出再读 CATR（NOZZ 的模板只有 CATR），`CGOCAT` 后读 GMRE 并 `DGOTO`。找到目录时 `BOXELE` n = 354–356 调 `dbboxlib/MBXCAT` @ `0x1036CC5C`——与分支成员同一例程，`src/spatial/branch/cat_box.rs` 的 `mbxcat_box` 已按 IDA 实现（`docs/evidence/2026-11-04-spamap-branch-member.md`）；`MBXCAT` 没有给出框时转 n = 236–238 的 `MBXPOI`，即元素原点一点。flags 是 `BOXELE` n = 86–88 对元素自身 OBST 置的位，加上 `MBXCAT` 两趟遍历里原语 OBST 置的位，`MPBOX` 不启用时为 0。

## 实现

- `BranchGeometry::design_element_box`：SPRE，否则 CATR，经 `CatalogueSource::resolve_component` 到 SCOM → GMRE → GMSE，以元素的世界系跑 `mbxcat_box`；没有框时取原点一点；flags 如上。
- 写侧：`spamap::plan` 对内建框给出 `CATALOGUE_GEOMETRY`（带目录的 NOZZ）的元素，挂了目录库时用它编码 k = 0 条目；没挂时为 `NoCatalogue`，目录链断开时为 `CatalogueUnreachable`，照旧拒写。

## 核对

- Corpus（`tests/spamap_aabb_real.rs` 的 `every_catalogued_nozzle_is_held_against_its_stored_entries`）：安装语料最新会话里 E3D 写了条目、带目录的 NOZZ 15 个；`ams7999_0001` 的 11 个目录可达，11 / 11 逐字相同（含 flags）；`TES023` 的 4 个的 CATR 在 db 6804，测试没有挂，记为不可达。
- 真机：`create/nozz-catalogued` PASS；同一轮 create 20/20、branch 6/6、structure 8/8、smoke 5/5 PASS，冻结样本 `ams8000_0001` 哈希 `B866295A…CD56` 前后不变。
