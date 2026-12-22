# E3D 3.1 写出例程与 Rust 实测范围

核对对象为 `core_write_inventory.py` 选定的 70 对名称，原厂 `core.dll` 的 SHA-256 为 `a6cf7129eace0d277ed877804109cd60322bdd7d0c62bb39ec94a05e97953c4f`。这里只说明选定例程的对应关系，未估计全部原厂接口的覆盖率。与此摘要不同的组件需重新确认例程表。

“局部”表示已有同类本地功能和定向测试。“关联”表示只有相邻机制或部分算法。“待实现”表示没有可确认的等价入口，或受管模式明确不开放。测试结果只对应指明的行为。矩阵列指向[写侧状态矩阵](write-status-matrix.md)中的历史证据，不能当成本轮原厂通过。没有直接关系的单元格留为 `-`。原厂本轮状态见[逐库验收](evidence/2026-12-22-write-g1-audit.md)。

在配置好的隔离目录执行 `python -B tools/mission/check_write_inventory.py --dll <已核对的主环境核心库> --results <解压包中的 results.json> --log <本轮完整 release 日志>`。工具复核例程对、文件、测试函数、测试结果、来源摘要及 23 种存储类型。输出中的 PASS 只表示核对成功。在线占用、extract 需要授权协议和实际环境。受管入口继续校验引用。

| 序号 | 原厂名 | 例程 | 任务 | 范围 | Rust 路径 | 定向测试 | 矩阵 | 已知边界或待补内容 |
|---|---|---|---|---|---|---|---|---|
| 137 | `DOPENW` | `db_open_write_db` | P03 | 局部 | `src/write/transaction.rs` | `tests/write_stage7_lock.rs::a_write_is_refused_while_the_file_is_in_write_mode_and_succeeds_once_it_is_free` | FL-08 | 单库写锁。共享打开与登录权限待测 |
| 197 | `DSVWRK` | `db_save_work` | P11 | 局部 | `src/write/working.rs` | `tests/working_session.rs::preview_is_reversible_and_save_publishes_only_the_selected_prefix` | OP-22 | 单库提交活动工作集。原厂多写者交替保存待测 |
| 253 | `DOPENS` | `db_open_shared_db` | P12 | 待实现 | - | - | - | 共享打开所需在线占用与权限变更 |
| 417 | `DXSWRK` | `dbx_save_work_extra` | P11 | 关联 | `src/write/transaction.rs` | `tests/write_stage6_merge.rs::a_transaction_opened_at_the_base_merges_onto_what_was_committed_meanwhile` | OP-22 | 只核对基线合并。扩展保存参数待证 |
| 543 | `DOPENN` | `db_open_nosave_db` | P11 | 关联 | `src/write/working.rs` | `tests/working_session_cli.rs::explicit_save_and_no_publication_on_error_or_eof` | - | 退出未保存工作集。未复现独立的禁止保存打开模式 |
| 603 | `DXSWK2` | `dbx_save_work_incl_table_changes` | P11 | 关联 | `src/write/transaction.rs` | `tests/write_stage3_merge.rs::a_merge_keeps_the_reverse_reference_tables_in_step` | TB-03 | 只核对合并时维护反向表。包含表变更的独立选项待证 |
| 31 | `DCREAT` | `db_create_element` | P01 | 局部 | `src/write/transaction.rs` | `tests/write_create.rs::a_site_under_the_world_is_numbered_in_a_growing_extent` | OP-01 | 按属主新建。其他库型需单列 |
| 35 | `DDELET` | `db_delete_element` | P01 | 局部 | `src/write/transaction.rs` | `tests/write_structure.rs::deleting_an_element_deletes_its_subtree` | OP-13 | 本库子树删除。跨库须通过受管工程操作 |
| 117 | `DINSER` | `db_insert_element` | P01 | 局部 | `src/write/transaction.rs` | `tests/write_stage6_transaction.rs::a_facade_insert_equals_the_primitive_path_byte_for_byte` | OP-01 | 层级插入。完整目录资格待测 |
| 179 | `DREMOV` | `db_detach_element` | P01 | 关联 | `src/write/transaction.rs` | `tests/write_stage6_transaction.rs::move_to_reparents_the_box_and_rewrites_exactly_both_owners` | OP-15 | 改挂时从原属主移除。无属主独立暂存待证 |
| 263 | `DCRTRF` | `db_create_given_element` | P14 | 局部 | `src/write/load.rs` | `tests/write_stage12_load.rs::minted_refnos_never_take_a_given_one` | DB-02 | 受控导入指定编号。普通编辑不开放任意占号 |
| 597 | `DCRTNB` | `db_create_element_no_bucket_alloc` | P14 | 关联 | `src/write/load.rs` | `tests/write_stage12_load.rs::a_random_tree_loads_and_dumps_back_as_the_stream_said` | DB-02 | 流导入。跳过桶分配的原厂路径待证 |
| 139 | `DPUTF` | `db_put_reference` | P02 | 局部 | `src/write/integrity.rs` | `tests/write_stage2_tables.rs::changing_a_reference_moves_its_edge_and_deleting_the_element_withdraws_all_its_keys` | ST-16 | 已测反向引用维护。各属性合法目标仍需单列 |
| 141 | `DPUTFA` | `db_put_ref_array` | P02 | 局部 | `src/write/integrity.rs` | `tests/write_integrity.rs::mdsysf_rejects_wrong_or_unavailable_references` | ST-17 | 按 MDSYSF 约束校验。类型 8 已验证 AELRFA 存储，合法目标待证 |
| 161 | `DPUTX` | `db_put_reference_no_check` | P02 | 待实现 | - | - | - | 无检查写入未向受管入口开放 |
| 163 | `DPUTXA` | `db_put_ref_array_no_check` | P02 | 待实现 | - | - | - | 无检查的引用数组未向受管入口开放 |
| 631 | `DPUTFVEC` | `db_cxx_put_ref_vector` | P02 | 关联 | `src/write/reverse.rs` | `tests/write_stage2_tables.rs::reminted_references_follow_the_insert_in_counted_arrays_and_reverse_tables` | TB-04 | 已测重发号与数组边。独立向量语义待证 |
| 643 | `DPUTFVEX` | `db_cxx_put_ref_vector_no_check` | P02 | 待实现 | - | - | - | 无检查的引用向量未向受管入口开放 |
| 143 | `DPUTI` | `db_put_integer` | P08 | 局部 | `src/write/attr.rs` | `tests/write_stage6_set_by_name.rs::every_shape_set_by_name_reads_back_as_the_value_it_names` | ST-03 | 字典内整数及 word。跨格式边界待测 |
| 145 | `DPUTIA` | `db_put_int_array` | P08 | 局部 | `src/write/attr.rs` | `tests/write_stage4_set_attribute.rs::every_decoded_attribute_of_the_samples_writes_back_word_for_word` | ST-07 | 已解码整数数组。其他长度与外部块待测 |
| 147 | `DPUTIT` | `db_put_int_table` | P08 | 关联 | `src/write/record.rs` | `tests/write_stage2_hunks.rs::hunks_and_a_text_list_read_back_through_their_directory_entries` | ST-20 | 仅关联整数 hunk。整数表独立写入语义待证 |
| 149 | `DPUTL` | `db_put_logical` | P08 | 局部 | `src/write/attr.rs` | `tests/write_stage6_set_by_name.rs::every_shape_set_by_name_reads_back_as_the_value_it_names` | ST-05 | 已测字典逻辑位。其他布局待证 |
| 151 | `DPUTLA` | `db_put_log_array` | P08 | 局部 | `src/engine.rs` | `tests/write_bitset_9.rs::explicit_bitsets_keep_bit_order_and_count_through_save_and_unset` | ST-09 | 本地显式逻辑位集读写。原厂非空样本及原厂赋值待验 |
| 153 | `DPTNTS` | `db_put_name_table` | P08 | 局部 | `src/write/named_cow.rs` | `tests/write_stage2_naming.rs::renaming_elements_moves_them_in_the_name_table` | TB-01 | 维护 NAME 索引。全表替换待证 |
| 155 | `DPUTR` | `db_put_real` | P08 | 局部 | `src/write/attr.rs` | `tests/write_stage4_set_attribute.rs::every_decoded_attribute_of_the_samples_writes_back_word_for_word` | ST-02 | 已解码实数。特殊值与精度需逐项检查 |
| 157 | `DPUTRA` | `db_put_real_array` | P08 | 局部 | `src/write/attr.rs` | `tests/write_desp_unipar.rs::desp_brings_unipar_of_none_right_before_it` | ST-06 | DESP 数组及 UNIPAR。其他联动参数待测 |
| 159 | `DPUTS` | `db_put_string` | P08 | 局部 | `src/write/record.rs` | `tests/write_stage5_text.rs::an_escaped_format_file_names_and_describes_in_the_project_code_page` | ST-10 | 按工程字符格式写入。不可编码字符拒写 |
| 571 | `DPUTCT` | `db_put_combined_table` | P08 | 关联 | `src/write/keyed_cow.rs` | `tests/write_stage2_tables.rs::native_set_index_tracks_full_payload_replacement_split_and_clear` | ST-18 | 仅见集合索引维护。组合表独立行为待证 |
| 639 | `DPUTSVEC` | `db_cxx_put_str_vector` | P08 | 局部 | `src/write/record.rs` | `tests/write_stage2_hunks.rs::hunks_and_a_text_list_read_back_through_their_directory_entries` | ST-19 | 内联串列表和外部块。原厂多写者合并待测 |
| 215 | `DCLMEL` | `db_claim_element` | P12 | 关联 | `src/write/claim.rs` | `tests/write_stage2_claim.rs::a_new_primary_is_claimed_a_child_is_not_and_a_delete_withdraws_it` | TB-05 | 只核对盘上主元素记录。在线领取待实现 |
| 217 | `DRLSEL` | `db_release_element` | P12 | 待实现 | - | - | - | 在线释放单个对象 |
| 219 | `DRLSAL` | `db_release_all` | P12 | 待实现 | - | - | - | 在线释放全部占用 |
| 273 | `DEXPUS` | `db_expunge_user` | P12 | 待实现 | - | - | - | 异常退出后的授权清理 |
| 281 | `DRFCL` | `db_refresh_claim_list` | P12 | 待实现 | - | - | - | 在线占用列表刷新 |
| 305 | `DCHKCL` | `db_check_claim_lists` | P12 | 待实现 | - | - | - | 校验多个在线占用列表 |
| 351 | `DFNDUB` | `db_find_unused_bucket` | P12 | 关联 | `src/write/alloc.rs` | `tests/write_stage9_alloc.rs::unavailable_or_missing_bucket_uses_index_and_exhaustion_writes_nothing` | TB-08 | 只测本地发号回退。在线空闲桶选择待证 |
| 357 | `DADBKT` | `db_add_bucket` | P12 | 关联 | `src/write/alloc.rs` | `tests/write_stage12_new_extent.rs::the_first_insert_in_an_empty_database_opens_extent_2` | TB-08 | 仅逻辑发号扩展。在线新增桶与物理分卷另验 |
| 359 | `DGTBKT` | `db_get_bucket` | P12 | 局部 | `src/write/bucket.rs` | `tests/write_stage10_bucket.rs::counters_already_ahead_of_the_index_are_left_alone` | TB-08 | 读取桶计数器。在线所有者识别待测 |
| 381 | `DUPDBL` | `db_update_bucket_list` | P12 | 局部 | `src/write/bucket.rs` | `tests/write_stage10_bucket.rs::the_third_word_claim_is_kept_as_found` | TB-08 | 只更新计数，不改变原有占用者 |
| 125 | `DMKSES` | `db_mark_session` | P11 | 关联 | `src/write/working.rs` | `tests/working_session.rs::undo_redo_discard_and_marks_are_pure_and_cannot_cross_branches` | - | 内存工作标记。持久会话标记另验 |
| 171 | `DQUIT` | `db_quit` | P11 | 局部 | `src/write/working.rs` | `tests/working_session_cli.rs::explicit_save_and_no_publication_on_error_or_eof` | - | 放弃本地未保存指令。在线资源回收待实现 |
| 199 | `DSWBCK` | `db_switch_to_current_session` | P11 | 关联 | `src/session/mod.rs` | `tests/session_l1_contract.rs::open_takes_the_newest_session_and_open_at_takes_the_one_named` | - | 读取最新会话。工作集视图切换待验 |
| 203 | `DSWOLD` | `db_switch_to_old_session` | P11 | 关联 | `src/session/mod.rs` | `tests/session_l1_contract.rs::an_older_session_descends_the_root_that_session_recorded` | - | 按指定历史会话读取。保留编辑切换待验 |
| 209 | `DSTMRK` | `db_set_mark` | P11 | 局部 | `src/write/working.rs` | `tests/working_session.rs::undo_redo_discard_and_marks_are_pure_and_cannot_cross_branches` | - | 本地标记恢复。在线语义另验 |
| 211 | `DUNDO` | `db_undo` | P11 | 局部 | `src/write/working.rs` | `tests/working_session.rs::history_moves_validate_the_replayed_prefix_before_moving_the_cursor` | - | 撤销前重放验证。原厂跨对象工作栈待测 |
| 213 | `DREDO` | `db_redo` | P11 | 局部 | `src/write/working.rs` | `tests/working_session.rs::undo_redo_discard_and_marks_are_pure_and_cannot_cross_branches` | - | 重做与分支失效。原厂跨对象工作栈待测 |
| 245 | `DRFWRK` | `db_refresh_work` | P11 | 关联 | `src/write/working.rs` | `tests/working_session.rs::pending_numeric_operands_survive_another_writers_allocation` | OP-22 | 重发号和四视图名称预演。任意属性与成员视图待实现 |
| 277 | `DRWIND` | `db_rewind_db` | P14 | 待实现 | - | - | - | 原库回退与历史重建不能用读取旧会话代替 |
| 459 | `DPSWRK` | `db_partial_save_work` | P11 | 局部 | `src/write/working.rs` | `tests/working_session.rs::partial_save_respects_geometry_and_membership_dependencies` | - | 对独立批次按依赖部分保存。完整跨对象图待测 |
| 465 | `DPSWAB` | `db_partial_save_work_all_but` | P11 | 局部 | `src/write/working.rs` | `tests/working_session.rs::partial_saves_retain_independent_edits_and_reject_overlap` | - | 排除式保存。过期基线拒绝 |
| 467 | `DPQUIT` | `db_partial_quit` | P11 | 局部 | `src/write/working.rs` | `tests/working_session.rs::dropping_a_creator_cannot_retarget_a_numeric_operand` | - | 放弃部分批次时校验新建来源。在线工作集待测 |
| 41 | `DEXNEW` | `db_create_extract_db` | P13A | 待实现 | - | - | - | 创建并登记父子库 |
| 295 | `DFLSH` | `db_flush` | P13A | 关联 | `src/write/merge/mod.rs` | `tests/write_stage3_merge.rs::an_extract_flush_merge_keeps_the_committed_value_where_plain_keeps_the_writers` | - | 仅离线合并策略。未对真实父子库回刷 |
| 297 | `DFLDB` | `db_flush_db` | P13A | 待实现 | - | - | - | 全库回刷及状态确认 |
| 343 | `DEOCLM` | `db_claim_element_in_owning_extract` | P13A | 待实现 | - | - | - | 在所属父库申请占用 |
| 349 | `DEXCLM` | `db_claim_element_in_local_extract` | P13A | 待实现 | - | - | - | 在本地子库申请占用 |
| 391 | `DEXFL` | `db_flush_from_local_ext` | P13A | 关联 | `src/write/merge/mod.rs` | `tests/write_stage3_merge.rs::an_added_member_the_committed_side_re_parented_is_left_out_under_extract_flush` | - | 仅离线成员冲突策略。未执行子库回刷 |
| 393 | `DEXFDB` | `db_flush_db_from_local_ext` | P13A | 待实现 | - | - | - | 从本地子库整库回刷 |
| 395 | `DEOFL` | `db_flush_to_owning_ext` | P13A | 待实现 | - | - | - | 回刷到所属父库 |
| 397 | `DEOFDB` | `db_flush_db_to_owning_ext` | P13A | 待实现 | - | - | - | 整库回刷到所属父库 |
| 407 | `DUNDFF` | `db_undo_failed_flush` | P13A | 待实现 | - | - | - | 撤回失败回刷 |
| 545 | `DQPFFL` | `db_get_pending_and_failed_flushes` | P13A | 待实现 | - | - | - | 查询未完成及失败回刷 |
| 567 | `DREGFF` | `db_register_failed_flush` | P13A | 待实现 | - | - | - | 登记失败回刷 |
| 27 | `DCMPCT` | `db_compact` | P14 | 待实现 | - | - | - | 数据库压缩与重建。紧凑记录展宽属于另一项操作 |
| 33 | `DDBNEW` | `db_create_master_db` | P14 | 局部 | `src/write/create.rs` | `tests/write_stage12_create.rs::a_new_database_opens_with_its_two_sessions_and_takes_a_transaction` | DB-01 | 独立 DESI 建库。ADMIN 登记和加入 MDB 待验 |
| 289 | `DWRTPG` | `db_write_page` | P09 | 局部 | `src/write/pages.rs` | `tests/write_stage2_elements.rs::a_staged_element_write_reads_as_the_old_session_until_commit` | FL-01 | 单物理分卷暂存。跨卷增长待实现 |
| 291 | `DUPSES` | `db_check_and_update_session` | P03 | 局部 | `src/write/transaction.rs` | `tests/write_stage6_merge.rs::merge_refuses_a_newer_head_that_no_longer_contains_the_read_base` | OP-22 | 持锁复核当前会话与历史。在线权限变化待测 |
| 331 | `DCHKSP` | `db_check_session_pages` | P03 | 关联 | `src/session/mod.rs` | `tests/session_l1_contract.rs::a_broken_session_page_does_not_read_as_a_missing_session` | FL-01 | 读侧损坏页识别。原厂维护检查另验 |
| 333 | `DADSP0` | `db_add_session_to_page0` | P03 | 局部 | `src/write/session_page.rs` | `tests/write_commit_parity.rs::commit_writes_session_tail_zeroes` | FL-01 | 会话页及目录更新。实际断电行为待测 |
| 405 | `DWRTP0` | `db_write_page0` | P03 | 局部 | `src/write/pages.rs` | `tests/write_stage10_bucket.rs::a_counter_raised_without_page_0_keeps_the_previous_session_and_does_not_reuse` | FL-01 | 页 1 先同步、页 0 后发布。实际介质故障待测 |
