# 写侧实现状态矩阵

计划：`docs/plans/2026-12-03-full-database-write-out-plan.md` §2 AM、§3「AM 写侧实现状态矩阵」。
校验与生成：`tools/mission/status-matrix.ps1`（不带参数是检查，`-Update` 重写「E3D 对拍」一列和下面的来源行）。

## 怎么读这张表

行是操作、存储类型 1 至 23、派生表、文件布局、建库。列的含义：

| 列 | 含义 | 依据 |
|---|---|---|
| 读 | e3d-io 读侧能解码这一项 | 证据里的读侧测试或语料测试 |
| 写 | e3d-io 写侧（`write::Transaction`、`e3d-write apply`）能写出这一项 | 证据里的写侧测试 |
| E3D 读回 | 真机 E3D 3.1 的 TTY 会话读回 e3d-io 写出的库，打印出写进去的值 | `tools/e3d/write_gate.ps1`、`tools/e3d/group_gate.ps1`、`tools/e3d/alternate_write_gate.ps1`、`tools/e3d/format0_gate.ps1`、`tools/e3d/create_gate.ps1`、`tools/e3d/load_gate.ps1`、`tools/e3d/rewrite_gate.ps1` |
| E3D 对拍 | E3D 与 e3d-io 在同一份库副本上做同一个操作，两边写出的会话逐字比较（`tools/e3d/parity_matrix.ps1`） | 由 `status-matrix.ps1` 从 `results.json` 生成，不手填 |
| 证据 | 测试（`tests/<文件>.rs::<函数>`）、场景目录、证据文档 | `status-matrix.ps1` 逐个核对存在 |

格子只有五种值：

- **支持**：实现了，并有上面那一列要求的证据。
- **有差异**：对拍查出了 E3D 与 e3d-io 写出的不同，还没修。
- **拒写**：e3d-io 遇到这一项时报错，不写任何东西。
- **不写**：e3d-io 不产生、不维护这一项（原样带过或根本不涉及），也不针对它报错。
- **无样本**：没有样本或场景能核对这一项；实现可能已有，但没有证据。

「E3D 对拍」一列的生成规则：行里引用的场景有一个 FAIL 即「有差异」；全部 REFUSED（两边都拒绝）即「拒写」；否则（PASS，或 PASS 与 REFUSED 混合）为「支持」。行里没有引用场景时，「写」为拒写或不写就沿用它，否则为「无样本」。引用的场景缺结果，或结果是 ERROR、INVALID，校验失败。`tools/e3d/parity_cases/` 下每个场景都必须有结果、都必须被某一行引用。

<!-- parity:begin -->
对拍来源：93 个场景（PASS 90，REFUSED 3），结果文件 `docs/evidence/2026-12-07-stage-ab-integration/attrs.json`、`docs/evidence/2026-12-07-stage-ab-integration/branch.json`、`docs/evidence/2026-12-07-stage-ab-integration/create.json`、`docs/evidence/2026-12-07-stage-ab-integration/references.json`、`docs/evidence/2026-12-07-stage-ab-integration/smoke.json`、`docs/evidence/2026-12-07-stage-ab-integration/structure.json`、`docs/evidence/2026-12-07-stage-ab-integration/text-format0.json`、`docs/evidence/2026-12-07-stage-ab-integration/text.json`。
<!-- parity:end -->

## 矩阵

<!-- matrix:begin -->
| id | 行 | 读 | 写 | E3D 读回 | E3D 对拍 | 证据 |
|---|---|---|---|---|---|---|
| OP-01 | 新建层级元素（`SITE`、`ZONE`、`EQUI`、`SUBE`） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage6_transaction.rs::a_facade_insert_equals_the_primitive_path_byte_for_byte`、`tests/write_create.rs::a_site_under_the_world_is_numbered_in_a_growing_extent`；`tools/e3d/parity_cases/create/site`、`tools/e3d/parity_cases/create/zone`、`tools/e3d/parity_cases/create/equi`、`tools/e3d/parity_cases/create/sube`、`tools/e3d/parity_cases/smoke/new-equi`；读回 `tools/e3d/write_gate.ps1` Q5、Q12；`docs/evidence/2026-12-06-a3-create.md` |
| OP-02 | 新建基本体（`BOX`、`CYLI`、`CONE`、`DISH`、`SNOU`、`PYRA`、`CTOR`、`RTOR`、无目录 `NOZZ`） | 支持 | 支持 | 支持 | 支持 | `tests/spamap_aabb_real.rs::every_built_in_element_is_held_against_its_stored_entries`；`tools/e3d/parity_cases/create/box`、`tools/e3d/parity_cases/create/cyli`、`tools/e3d/parity_cases/create/cone`、`tools/e3d/parity_cases/create/dish`、`tools/e3d/parity_cases/create/snou`、`tools/e3d/parity_cases/create/pyra`、`tools/e3d/parity_cases/create/ctor`、`tools/e3d/parity_cases/create/rtor`、`tools/e3d/parity_cases/create/nozz`、`tools/e3d/parity_cases/smoke/new-box`；读回 `tools/e3d/write_gate.ps1` Q1（`BOX`）；`docs/evidence/2026-12-06-a7-primitive-create.md` |
| OP-03 | 新建结构元素（`STRU`、`FRMW`、无目录 `SCTN`、`PANE`） | 支持 | 支持 | 无样本 | 支持 | `tests/write_cachid.rs::a_new_frmw_leaves_its_stru_without_one`；`tools/e3d/parity_cases/create/stru`、`tools/e3d/parity_cases/create/frmw`、`tools/e3d/parity_cases/create/sctn`、`tools/e3d/parity_cases/create/pane`；`docs/evidence/2026-12-06-a7-structure-create.md` |
| OP-04 | 新建管道元素（`PIPE`、挂目录库的 `BRAN`） | 支持 | 支持 | 无样本 | 支持 | `tests/write_stage11_branch_cli.rs::cli_branch_entries_report_matches_read_side_diff_and_dry_run_parity`；`tools/e3d/parity_cases/create/pipe`、`tools/e3d/parity_cases/create/bran`；`docs/evidence/2026-12-06-a7-primitive-create.md` |
| OP-05 | 新建带目录的 `NOZZ`（`MBXCAT` 求框） | 支持 | 支持 | 无样本 | 支持 | `tests/spamap_aabb_real.rs::every_catalogued_nozzle_is_held_against_its_stored_entries`；`tools/e3d/parity_cases/create/nozz-catalogued`；`docs/evidence/2026-12-06-a7-catalogued-nozzle.md` |
| OP-06 | 新建或移动带 `SPRE` 的 `SCTN`（`MBXSTL` 扫掠 `SPRO` 型材） | 支持 | 支持 | 无样本 | 支持 | `tests/spamap_aabb_real.rs::every_catalogued_section_is_held_against_its_stored_entries`；`tools/e3d/parity_cases/create/sctn-catalogued`、`tools/e3d/parity_cases/create/sctn-catalogued-tos`、`tools/e3d/parity_cases/structure/move-sctn-catalogued`；`docs/evidence/2026-12-06-a7-sctn-profile.md` |
| OP-07 | 型材含 `SREC` / `SANN`、`PLAX` 为 p-line 引用或表达式、`NAXI` 无角、带 `ISPE` 或短于 0.001 mm 的 `SCTN` | 支持 | 拒写 | 无样本 | 拒写 | `src/spatial/branch/section_box.rs`；`docs/evidence/2026-12-06-a7-sctn-profile.md` |
| OP-08 | 无 `GMRE` 的光滑 `BEND`（需要 `MBXGML`） | 支持 | 拒写 | 无样本 | 拒写 | `tools/e3d/parity_cases_blocked/branch/gmre-less-bend`；`docs/evidence/2026-12-06-a7-branch.md` |
| OP-09 | 改名、给无名元素起名 | 支持 | 支持 | 支持 | 支持 | `tests/write_stage2_naming.rs::renaming_elements_moves_them_in_the_name_table`、`tests/write_stage6_transaction.rs::a_facade_rename_moves_the_name_and_rewrites_the_record`；`tools/e3d/parity_cases/smoke/rename`、`tools/e3d/parity_cases/attrs/name-same-words`、`tools/e3d/parity_cases/attrs/name-desc-grown`；读回 `tools/e3d/write_gate.ps1` Q8a |
| OP-10 | 去掉名字 | 支持 | 支持 | 无样本 | 支持 | `tools/e3d/parity_cases/structure/unname`；`docs/evidence/2026-12-06-a5-structure.md` |
| OP-11 | 起一个已被占用的名字（冲突 561） | 支持 | 拒写 | 无样本 | 拒写 | `tests/write_stage2_naming.rs::a_name_already_taken_is_refused_and_nothing_is_written` |
| OP-12 | 删叶子元素 | 支持 | 支持 | 无样本 | 支持 | `tests/write_stage2_modify_delete.rs::deleting_two_leaves_removes_them_and_leaves_their_old_records_readable`、`tests/write_stage6_transaction.rs::a_facade_delete_drops_the_key_and_the_owner_membership`；`tools/e3d/parity_cases/smoke/delete-leaf` |
| OP-13 | 删带成员的元素（整棵子树） | 支持 | 支持 | 无样本 | 支持 | `tests/write_structure.rs::deleting_an_element_deletes_its_subtree`；`tools/e3d/parity_cases/structure/delete-with-members`；`docs/evidence/2026-12-06-a5-structure.md` |
| OP-14 | 删被引用的元素：连带删本库 `GPREF` 指向它的 `GPITEM`、从本库每个 `GROU` 去掉它 | 支持 | 支持 | 无样本 | 支持 | `tests/write_delete_holders.rs::delete_takes_the_gpitem_of_its_target_and_its_place_in_every_grou`；`tools/e3d/parity_cases/references/gpref-delete-target`、`tools/e3d/parity_cases/references/grou-delete-member`、`tools/e3d/parity_cases/references/ref16-change-delete`；`docs/evidence/2026-12-06-a6-references.md` |
| OP-15 | 移到另一个属主（`INCLUDE`） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage6_transaction.rs::move_to_reparents_the_box_and_rewrites_exactly_both_owners`、`tests/write_structure.rs::a_moved_carrier_raises_itself`；`tools/e3d/parity_cases/structure/move-box`、`tools/e3d/parity_cases/structure/move-primary`、`tools/e3d/parity_cases/structure/move-stru`；读回 `tools/e3d/write_gate.ps1` Q9a、Q9c |
| OP-16 | 同属主内重排（`REORDER`） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage6_transaction.rs::reorder_moves_a_member_within_its_owner_and_rewrites_only_the_owner`、`tests/write_structure.rs::a_reordered_box_raises_its_equi`；`tools/e3d/parity_cases/structure/reorder`、`tools/e3d/parity_cases/structure/reorder-box`、`tools/e3d/parity_cases/structure/reorder-stru`；读回 `tools/e3d/write_gate.ps1` Q9b |
| OP-17 | 分支成员：中间插入、删、重排、改 `POS`、在两根 `BRAN` 间移动，`SSLC` 原语的斜接 `BEND` | 支持 | 支持 | 无样本 | 支持 | `tests/write_stage11_branch_rows.rs::every_single_row_batch_changes_only_entries_within_its_triggered_scope`；`tools/e3d/parity_cases/branch/`；`docs/evidence/2026-12-06-a7-branch.md` |
| OP-18 | `GROU`：新建、加引用成员、去引用成员 | 支持 | 支持 | 支持 | 支持 | `tests/write_stage6_transaction.rs::reference_members_are_edited_on_the_group_and_nowhere_else`；`tools/e3d/parity_cases/references/grou-new`、`tools/e3d/parity_cases/references/grou-add`、`tools/e3d/parity_cases/references/grou-remove`；读回 `tools/e3d/write_gate.ps1` Q2、Q9d |
| OP-19 | `GPWL` / `GPSET` / `GPITEM`：`GPREF`、`SITEM`、`GPRFTY` | 支持 | 支持 | 支持 | 支持 | `tests/write_stage11_groups.rs::a_group_written_through_the_facade_reads_back_through_the_member_lists`、`tests/write_group_sitem.rs::gpref_and_sitem_are_set_as_e3d_sets_them`；`tools/e3d/parity_cases/references/gpwl-new`、`tools/e3d/parity_cases/references/gpset-new`、`tools/e3d/parity_cases/references/gpitem-gpref`、`tools/e3d/parity_cases/references/gpitem-sitem`、`tools/e3d/parity_cases/references/gprfty-tubi`、`tools/e3d/parity_cases/references/gprfty-clear`、`tools/e3d/parity_cases/references/gpref-change`；读回 `tools/e3d/group_gate.ps1`（不含 `GPRFTY`）；`docs/evidence/2026-11-29-group-write.md` |
| OP-20 | 设回缺省（`UNSET`、清零） | 支持 | 支持 | 无样本 | 支持 | `tools/e3d/parity_cases/attrs/desc-unset`、`tools/e3d/parity_cases/attrs/desc-empty-zero`；`docs/evidence/2026-12-04-af4-grown-attr-append.md` |
| OP-21 | 超过字典上限的值（121 个字符的 `DESC`、多一个元素的数组、`RATM`、拼错的属性） | 支持 | 拒写 | 拒写 | 拒写 | `tests/write_stage6_set_by_name.rs::the_dictionary_holds_a_set_to_what_e3d_allows`；`tools/e3d/parity_cases/text/desc-121-ascii`、`tools/e3d/parity_cases/text/desc-121-cjk`；读回 `tools/e3d/write_gate.ps1` Q0；`docs/evidence/2026-12-06-a8-text.md` |
| OP-22 | 三方合并（`--base` 打开旧会话，提交时合并到最新会话） | 支持 | 支持 | 支持 | 无样本 | `tests/write_stage6_merge.rs::a_transaction_opened_at_the_base_merges_onto_what_was_committed_meanwhile`、`tests/write_stage3_merge.rs::a_disjoint_merge_is_the_union_of_both_writers`；读回 `tools/e3d/write_gate.ps1` Q12、`tools/e3d/alternate_write_gate.ps1` |
| OP-23 | 合并冲突（562、590、561，同一属性两边都改） | 支持 | 拒写 | 无样本 | 拒写 | `tests/write_stage3_merge.rs::a_change_over_a_delete_is_refused_562`、`tests/write_stage3_merge.rs::a_delete_over_a_change_is_refused_590`、`tests/write_stage6_merge.rs::a_same_attribute_clash_is_refused_by_default_and_taken_under_writer_wins` |
| OP-24 | 给有子孙的元素设字典 `DCHC` 4 的属性（子树载体 `CACHID` 加 1） | 支持 | 支持 | 无样本 | 支持 | `tests/write_cachid.rs::the_carriers_own_dchc_4_attribute_raises_it`；`tools/e3d/parity_cases/references/ispe-populated-zone`；`docs/evidence/2026-12-06-a6-references.md` |
| ST-01 | 存储类型 1（宽度表为 0，模板里不出现） | 无样本 | 不写 | 无样本 | 不写 | `docs/evidence/2026-09-20-core-dll-dabacon-write-path-algorithms.md` |
| ST-02 | 存储类型 2：实数（`XLEN`） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage4_set_attribute.rs::every_decoded_attribute_of_the_samples_writes_back_word_for_word`、`tests/value_text_round_trip.rs::every_decoded_value_reads_back_from_its_text`；`tools/e3d/parity_cases/attrs/real-xlen`；读回 `tools/e3d/write_gate.ps1` Q1 |
| ST-03 | 存储类型 3：整数与 word（`NUMB`、`PURP`） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage6_set_by_name.rs::every_shape_set_by_name_reads_back_as_the_value_it_names`；`tools/e3d/parity_cases/attrs/int-numb`、`tools/e3d/parity_cases/attrs/int-numb-carrier`、`tools/e3d/parity_cases/attrs/word-purp`；读回 `tools/e3d/write_gate.ps1` Q11a、Q11b |
| ST-04 | 存储类型 4：引用（`PSPE`、`CREF`） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage4_set_attribute.rs::every_decoded_attribute_of_the_samples_writes_back_word_for_word`；`tools/e3d/parity_cases/attrs/ref-pspe`；读回 `tools/e3d/write_gate.ps1` Q11b |
| ST-05 | 存储类型 5：打包的逻辑位（`BUIL`） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage6_set_by_name.rs::every_shape_set_by_name_reads_back_as_the_value_it_names`；`tools/e3d/parity_cases/attrs/bool-buil`；读回 `tools/e3d/write_gate.ps1` Q11b |
| ST-06 | 存储类型 6：实数数组（`POS`、`DESP` 连带 `UNIPAR`） | 支持 | 支持 | 支持 | 支持 | `tests/write_desp_unipar.rs::desp_brings_unipar_of_none_right_before_it`；`tools/e3d/parity_cases/attrs/pos-real-array`、`tools/e3d/parity_cases/attrs/desp-real-array`；读回 `tools/e3d/write_gate.ps1` Q1、Q11a |
| ST-07 | 存储类型 7：整数数组（`LEVE`） | 支持 | 支持 | 无样本 | 支持 | `tests/write_stage4_set_attribute.rs::every_decoded_attribute_of_the_samples_writes_back_word_for_word`；`tools/e3d/parity_cases/attrs/int-array-leve` |
| ST-08 | 存储类型 8：已实测 DESI 的 `PPIECE.AELRFA` 显式引用数组。其他属性的合法目标规则待验 | 支持 | 支持 | 无样本 | 无样本 | `tests/write_reference_array_8.rs::explicit_reference_array_updates_keep_old_sessions_and_exact_counts`；`src/write/attr.rs`；`docs/evidence/2026-12-22-type8-array.md` |
| ST-09 | 存储类型 9：已实测 DESI 的 `FIXING.RULPAR` 显式逻辑位集，使用本地赋值。原厂非空样本待补 | 支持 | 支持 | 无样本 | 无样本 | `tests/write_bitset_9.rs::explicit_bitsets_keep_bit_order_and_count_through_save_and_unset`；`src/engine.rs`；`docs/evidence/2026-12-22-bitset-9.md` |
| ST-10 | 存储类型 10：文本（`DESC`；`FORMAT` 1 与 `FORMAT` 0） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage5_text.rs::a_utf8_file_stores_chinese_text_as_utf8`、`tests/write_stage5_text.rs::an_escaped_format_file_names_and_describes_in_the_project_code_page`；`tools/e3d/parity_cases/smoke/desc`、`tools/e3d/parity_cases/attrs/desc-grown`、`tools/e3d/parity_cases/attrs/desc-shrunk`、`tools/e3d/parity_cases/text/desc-cjk`、`tools/e3d/parity_cases/text/desc-120-ascii`、`tools/e3d/parity_cases/text/desc-120-cjk`、`tools/e3d/parity_cases/text/desc-cjk-ext-b`、`tools/e3d/parity_cases/text/format0/desc-cjk`、`tools/e3d/parity_cases/text/format0/desc-120-cjk`；读回 `tools/e3d/write_gate.ps1` Q8b、`tools/e3d/format0_gate.ps1`；`docs/evidence/2026-12-06-a8-text.md` |
| ST-11 | 存储类型 11（只在运行时表，模板里不出现） | 无样本 | 不写 | 无样本 | 不写 | `docs/evidence/2026-09-20-core-dll-dabacon-write-path-algorithms.md` |
| ST-12 | 存储类型 12（只在运行时表，模板里不出现） | 无样本 | 不写 | 无样本 | 不写 | `docs/evidence/2026-09-20-core-dll-dabacon-write-path-algorithms.md` |
| ST-13 | 存储类型 13（只在运行时表，模板里不出现） | 无样本 | 不写 | 无样本 | 不写 | `docs/evidence/2026-09-20-core-dll-dabacon-write-path-algorithms.md` |
| ST-14 | 存储类型 14：键控记录（`TYPEX`；作为属性由写侧追加） | 支持 | 支持 | 无样本 | 支持 | `tests/write_stage6_transaction.rs::a_new_element_carries_typex_right_after_its_seeded_prefix`；`tools/e3d/parity_cases/create/`；`docs/evidence/2026-12-04-name-order.md` |
| ST-14U | 存储类型 14：UDA 表（`UDATAB` / `UDAFTB` / `UUIDAR`） | 支持 | 不写 | 无样本 | 不写 | `README.md`；`docs/evidence/2026-09-20-core-dll-dabacon-write-path-algorithms.md` |
| ST-15 | 存储类型 15：带唯一索引的文本（`NAME`；中文名） | 支持 | 支持 | 支持 | 支持 | `tests/name_table_real.rs::a_name_encodes_as_the_table_keys_it`；`tools/e3d/parity_cases/text/name-cjk`、`tools/e3d/parity_cases/text/format0/name-cjk`、`tools/e3d/parity_cases/text/new-equi-cjk`、`tools/e3d/parity_cases/text/format0/new-equi-cjk`；读回 `tools/e3d/write_gate.ps1` Q8a |
| ST-16 | 存储类型 16：带反向引用表的引用（`ISPE`、`SPRE`、`GPREF`） | 支持 | 支持 | 无样本 | 支持 | `tests/write_stage2_tables.rs::changing_a_reference_moves_its_edge_and_deleting_the_element_withdraws_all_its_keys`；`tools/e3d/parity_cases/references/ref16-set`、`tools/e3d/parity_cases/references/ref16-unset`；`docs/evidence/2026-12-06-a6-references.md` |
| ST-17 | 存储类型 17：带反向引用表的引用数组（`MDSYSF`，按整宽写） | 支持 | 支持 | 无样本 | 支持 | `tests/write_stage2_tables.rs::a_reference_array_moves_one_edge_per_entry_and_a_deleted_referrer_withdraws_them_all`；`tools/e3d/parity_cases/references/ref17-set`、`tools/e3d/parity_cases/references/ref17-add-slot`、`tools/e3d/parity_cases/references/ref17-remove-slot`；`docs/evidence/2026-12-06-a6-references.md` |
| ST-18 | UDASTB 集合带计数前缀，记录为 `[len, key, payload…]`，长度包含自身。变长索引含完整值和 RefNo。畸形字段拒写，清空删除字段。已在 12 个库副本复验，未做原生 UDA 赋值 | 支持 | 支持 | 无样本 | 无样本 | `tests/write_stage2_tables.rs::native_set_rewrite_and_restore_every_entry`、`tests/write_stage2_tables.rs::native_set_index_tracks_full_payload_replacement_split_and_clear`、`docs/evidence/2026-12-17-udastb-roundtrip.md` |
| ST-19 | 存储类型 19：串列表（`ROKEYS`） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage2_hunks.rs::hunks_and_a_text_list_read_back_through_their_directory_entries`；`tools/e3d/parity_cases/attrs/text-list-rokeys`；读回 `tools/e3d/write_gate.ps1` Q4a、Q11b |
| ST-20 | 存储类型 20：整数 hunk（`UUIDIA`、`DBMVAL`） | 支持 | 支持 | 支持 | 无样本 | `tests/hunk_resolve_real.rs::e3ds_own_int_array_hunk_resolves_to_its_5709_ints`、`tests/write_stage2_hunks.rs::hunks_and_a_text_list_read_back_through_their_directory_entries`；读回 `tools/e3d/write_gate.ps1` Q3c、Q3f |
| ST-21 | 存储类型 21：实数 hunk（`DESP`，含跨页链） | 支持 | 支持 | 支持 | 无样本 | `tests/write_stage2_hunks.rs::hunks_and_a_text_list_read_back_through_their_directory_entries`；读回 `tools/e3d/write_gate.ps1` Q3b、Q3e |
| ST-22 | 存储类型 22：文本 hunk（`DESC`；改写已有 hunk 后移） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage6_set_by_name.rs::a_value_set_by_name_as_a_hunk_is_stored_out_of_the_record_and_reads_back`；`tools/e3d/parity_cases/attrs/hunk-desc-rewrite`；读回 `tools/e3d/write_gate.ps1` Q3a、Q3d |
| ST-23 | 存储类型 23：串列表 hunk（`ROVALS`） | 支持 | 支持 | 支持 | 无样本 | `tests/write_stage2_hunks.rs::hunks_and_a_text_list_read_back_through_their_directory_entries`；读回 `tools/e3d/write_gate.ps1` Q4b |
| TB-01 | `NAME` 表 | 支持 | 支持 | 支持 | 支持 | `tests/name_table_real.rs::name_table_agrees_with_the_elements_on_ams8000`、`tests/write_stage2_naming.rs::naming_a_previously_unnamed_element_adds_it_to_the_table`；`tools/e3d/parity_cases/smoke/rename`；读回 `tools/e3d/write_gate.ps1` Q8a |
| TB-02 | `TYPEX` 表 | 支持 | 支持 | 无样本 | 支持 | `tests/write_stage2_tables.rs::a_new_zone_files_its_typex_key_and_its_reference_edges_and_builds_a_missing_table`；`tools/e3d/parity_cases/smoke/new-box` |
| TB-03 | 类型 16 反向引用表（`SPRE`、`GPREF` 等，缺表时新建） | 支持 | 支持 | 无样本 | 支持 | `tests/reference_table_real.rs::the_spre_table_names_this_databases_own_elements`、`tests/write_stage2_tables.rs::changing_a_reference_moves_its_edge_and_deleting_the_element_withdraws_all_its_keys`；`tools/e3d/parity_cases/references/gpref-change`、`tools/e3d/parity_cases/references/ref16-change-delete` |
| TB-04 | 类型 17 反向引用表（`MDSYSF` 等） | 支持 | 支持 | 无样本 | 支持 | `tests/write_stage2_tables.rs::a_reference_array_moves_one_edge_per_entry_and_a_deleted_referrer_withdraws_them_all`；`tools/e3d/parity_cases/references/ref17-add-slot`、`tools/e3d/parity_cases/references/ref17-remove-slot` |
| TB-05 | 主元素会话索引 `CLAIM` | 支持 | 支持 | 无样本 | 支持 | `tests/write_stage2_claim.rs::a_new_primary_is_claimed_a_child_is_not_and_a_delete_withdraws_it`、`tests/write_claim_members_only.rs::moving_a_primary_bumps_it_and_neither_owner`；`tools/e3d/parity_cases/smoke/new-equi`、`tools/e3d/parity_cases/structure/move-primary`、`tools/e3d/parity_cases/create/atta-under-bran-same-extent`、`tools/e3d/parity_cases/create/atta-under-bran-other-extent`；`docs/evidence/2026-12-03-af2-claim-refresh.md`、`docs/evidence/2026-12-07-b4-af66-claim.md` |
| TB-06 | `SPAMAP` 空间表（`SpatialPolicy::Require`） | 支持 | 支持 | 无样本 | 支持 | `tests/write_stage8_spamap_pages.rs::every_corpus_table_is_encoded_back_to_the_same_entries`、`tests/write_stage8_spamap_examples.rs::requirement_6_17_box_registers_its_exact_world_bounds`；`tools/e3d/parity_cases/create/cyli`、`tools/e3d/parity_cases/branch/mid-pos`、`tools/e3d/parity_cases/structure/move-stru`；`docs/evidence/2026-12-06-a7-primitive-aabb.md` |
| TB-07 | 载体 `CACHID`（新建、移动、重排、`DCHC` 4 属性） | 支持 | 支持 | 无样本 | 支持 | `tests/write_cachid.rs::a_new_box_raises_its_equi`、`tests/write_structure.rs::a_reordered_carrier_raises_itself`；`tools/e3d/parity_cases/structure/reorder-stru`、`tools/e3d/parity_cases/branch/mid-reorder`；`docs/evidence/2026-12-04-cachid.md` |
| TB-08 | 页 1 的 extent 计数器（原地抬高与会话桶） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage10_bucket.rs::the_third_word_claim_is_kept_as_found`、`tests/write_stage9_alloc.rs::historical_base_and_remint_use_their_pinned_index_and_current_bucket`、`tests/write_stage12_new_extent.rs::an_element_under_an_owner_in_extent_3_is_numbered_in_the_claimed_bucket`；`tools/e3d/parity_cases/create/site`、`tools/e3d/parity_cases/create/atta-under-bran-same-extent`、`tools/e3d/parity_cases/create/atta-under-bran-other-extent`；读回 `tools/e3d/write_gate.ps1` Q14、`tools/e3d/alternate_write_gate.ps1` Q15；`docs/adr/0003-page-1-in-place-bucket-write.md`、`docs/evidence/2026-12-07-b3-new-extent.md`、`docs/evidence/2026-12-07-b4-af61-live.md` |
| TB-09 | 反向引用数组按整宽写（`reverse::set_reference_array`，与 AF-23 一致） | 支持 | 支持 | 无样本 | 无样本 | `src/write/reverse.rs::a_reference_array_is_written_as_e3d_wrote_mdsysf`、`tests/write_stage2_tables.rs::a_reference_array_moves_one_edge_per_entry_and_a_deleted_referrer_withdraws_them_all`；`docs/evidence/2026-12-06-a6-references.md` |
| TB-10 | UDA 表（`UDATAB` / `UDAFTB` / `UUIDAR`）、extract 模型（属性 17） | 支持 | 不写 | 无样本 | 不写 | `README.md` |
| FL-01 | 会话页与页 0 提交（会话尾、计数字） | 支持 | 支持 | 支持 | 支持 | `tests/write_commit_parity.rs::commit_writes_session_tail_zeroes`、`tests/write_stage1_empty_session.rs::commit_refuses_when_page_0_moved_under_it`；`tools/e3d/parity_cases/smoke/`；读回 `tools/e3d/write_gate.ps1` Q7 |
| FL-02 | 宽记录（`FORMAT` 字第 29 位置位） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage2_elements.rs::three_boxes_and_a_grown_zone_read_back_on_ams8000`；`tools/e3d/parity_cases/attrs/`；读回 `tools/e3d/write_gate.ps1` Q6 |
| FL-03 | 紧凑记录 | 支持 | 拒写 | 无样本 | 拒写 | `README.md` |
| FL-04 | 多 extent 文件 | 无样本 | 拒写 | 无样本 | 拒写 | `README.md`；`docs/evidence/2026-09-20-core-dll-dabacon-write-path-algorithms.md` |
| FL-05 | 跨页的块与续块（续块不短于 7 字） | 支持 | 支持 | 支持 | 支持 | `tests/write_stage2_crosspage.rs::a_member_list_that_spans_many_pages_reads_back_whole`、`tests/write_stage2_crosspage.rs::a_record_that_spans_still_finds_its_explicit_block`；`tools/e3d/parity_cases/structure/reorder-stru`；读回 `tools/e3d/write_gate.ps1` Q3e |
| FL-06 | 格式字的块数饱和在 `0x3FFF` | 支持 | 支持 | 支持 | 无样本 | `tests/write_stage2_crosspage.rs::a_member_list_past_the_format_words_reach_saturates_the_count_and_reads_back_whole`、`tests/write_stage2_crosspage.rs::a_saturated_explicit_stream_is_refused_when_it_ends_in_zero_and_written_otherwise`；读回 `tools/e3d/write_gate.ps1` Q10 |
| FL-07 | `FORMAT` 0 里没有转义形式的字符（`–`、BMP 以外） | 支持 | 拒写 | 无样本 | 拒写 | `tests/text_format_real.rs::format_0_database_restores_escaped_chinese_and_reads_raw_gbk`；`tools/e3d/parity_cases/text/format0/desc-unmappable`；`docs/evidence/2026-09-22-core-dll-text-charset-write.md` |
| FL-08 | 写模式锁（`core.dll` 的哨兵字节锁） | 支持 | 支持 | 无样本 | 无样本 | `tests/write_stage7_lock.rs::a_write_is_refused_while_the_file_is_in_write_mode_and_succeeds_once_it_is_free` |
| DB-01 | 从零建库（`CREATE DB` 的初始元素与页） | 支持 | 支持 | 支持 | 无样本 | `tests/write_stage12_create.rs::ams0001_is_written_word_for_word_but_for_e3d_ios_own_words`、`tests/write_stage12_create.rs::a_new_database_opens_with_its_two_sessions_and_takes_a_transaction`、`tests/write_stage12_new_extent.rs::the_first_insert_in_an_empty_database_opens_extent_2`；读回 `tools/e3d/create_gate.ps1`；`docs/evidence/2026-12-06-core-dll-db-create.md`、`docs/evidence/2026-12-06-b3-create-gate.md`、`docs/evidence/2026-12-07-stage-ab-integration.md` |
| DB-02 | 整库写出（从读出的元素与 `SPAMAP` 重写一份库） | 支持 | 支持 | 支持 | 无样本 | `tests/write_stage12_load.rs::a_random_tree_loads_and_dumps_back_as_the_stream_said`、`tests/write_stage12_load.rs::a_real_database_dumps_loads_and_dumps_the_same_stream`、`tests/rewrite_roundtrip_real.rs::real_roundtrip_ams8000`、`tests/rewrite_spamap_real.rs::real_spamap_roundtrip_ams8000_with_catalogues`；读回 `tools/e3d/load_gate.ps1`、`tools/e3d/rewrite_gate.ps1`；`docs/evidence/2026-12-07-rewrite-roundtrip.md`、`docs/evidence/2026-12-07-rewrite-spamap.md`、`docs/evidence/2026-12-07-stage-ab-integration.md` |
<!-- matrix:end -->

## 写入与恢复专项

[写出与恢复说明](equipment-edit.md)及[复验记录](evidence/2026-12-20-equipment-hardening.md)单独记录整管层级、旧日志兼容、设备备份、事务引用和性能对照。工程日志的 verified 受日志版本可证明的范围限制。专项通过不修改由 parity_matrix 生成的对拍列。

## 维护

- 加了场景族或重跑之后：把每族的 `results.json` 放进 `docs/evidence/<日期>-<名字>/`（或用 `-Results` 指定），跑 `pwsh -NoProfile -File tools/mission/status-matrix.ps1 -Update`，再不带参数跑一遍，退出码 0。
- 新场景必须被某一行引用，否则校验失败。改「读」「写」「E3D 读回」时同步改证据。
- 阶段 A+B 集成验证已于 `wp/stage-ab-integration` 将 DB-01、DB-02 更新为支持并补齐全部 `parity_cases/` 引用。
