# 取证：原型 E，AMS `SPEC` `SELE` 到 `SPCO` 选型树 `QUES` 普查

日期：2026-12-08
任务：`docs/plans/2026-12-08-project-write-next-steps-plan.md` 的 N4，原型 E
探针：`examples/spec_ques_census.rs`（只读全库扫描 `AMS /ALL` 全部 6 个 `CATA` 库）

## 1. 总体规模（实测）

| 指标 | 值 | 对照 `src/write/spec_select.rs` |
|---|---:|---|
| 全部 `SPEC` 数 | `447` | - |
| 含管道元件 `TANS` 的 `SPEC` 数 | `161` | 包含管件/支吊/电缆桥架等共用名 |
| 遍历节点总数（`SPEC` + `SELE` + `SPCO`） | `510,299`（`SELE = 196,857`，`SPCO = 312,995`） | `other_nouns = {}`，跳过 `TEXT = 312` |
| 最大树深度 | `7` | `MAX_SELECTION_DEPTH = 12`，`>=12` 的 `SPEC` 为 `0` |
| `TANS` / `TANS = ANY` 出现次数 | `416,536` / `28` | `spec_select.rs` 已支持精确匹配、大小写与 `ANY` 通配 |
| `ANSW` / `MAXA` / 区间匹配（`MAXA > ANSW`） | `509,852` / `509,852` / `3,948` | `match_number_child` 已支持 `ANSW..=MAXA`（含 `1e-3` 容差） |
| 有效默认值 `TDEF` / 非零 `DEFA` | `16,354` / `34` | `resolve_answer` 已支持 `TDEF`（排除空/`NONE`/`UNSET`/`EQUA`/`=`）与 `DEFA` |
| `DANS` 属性非空出现次数 | `0` | AMS 无节点使用 `DANS` |
| 无 `QUES` 但有多个子节点的内部节点 | 存在（如 `/EHS-XB-SPEC`、`23274/190368` 等，多为支吊/型钢规格） | `select_spco` 返回 `Err(SpecSelectError::Ambiguous { question: "QUES", .. })` |

## 2. 全部 `QUES` 类型统计与 `spec_select.rs` 支持对照（实测）

| `QUES` 键 | 全库出现次数 | 管道相关 `SPEC` 次数 | `spec_select.rs` 支持现状 |
|---|---:|---:|---|
| `STYP` | `84,076` | `71,594` | 通过 `SpecQuery::with_text("STYP", ...)` 或 `TDEF` 默认支持 |
| `SHOP` | `77,755` | `68,410` | 通过 `SpecQuery::with_text/with_bool("SHOP", ...)`（含 `FALSE`/`FALS` 对齐）或 `TDEF` 支持 |
| `PBOR` | `15,476` | `14,589` | 原生支持：按 `SpecQuery.bores_mm` 顺序消费（含多通径如变径/三通） |
| `CODE` | `6,707` | `0` | 通过 `SpecQuery.answers["CODE"]` 或 `TDEF` 支持；未答且无默认则显式报 `Ambiguous` |
| `ALLO` | `5,166` | `5,166` | 通过 `SpecQuery.answers["ALLO"]` 或 `TDEF`/`DEFA` 支持 |
| `ANGL` | `2,803` | `2,803` | 通过 `SpecQuery::with_number("ANGL", ...)` 或 `DEFA`/`TDEF` 支持 |
| `EDGE` | `1,722` | `1,722` | 通过 `SpecQuery.answers["EDGE"]` 或 `TDEF` 支持 |
| `TTYP` | `1,626` | `1,461` | 通过 `SpecQuery.answers["TTYP"]` 或 `TDEF` 支持 |
| `TYPE` | `829` | `619` | 原生支持：读取 `SpecQuery.component_type` |
| `BSEL` | `399` | `0` | 非管道规格，需 `answers["BSEL"]` 或 `TDEF`，未答显式报 `Ambiguous` |
| `BTYP` | `133` | `0` | 非管道规格，需 `answers["BTYP"]` 或 `TDEF`，未答显式报 `Ambiguous` |
| `TEMP` | `106` | `0` | 非管道规格，需 `answers["TEMP"]` 或 `TDEF`/`DEFA`，未答显式报 `Ambiguous` |
| `UTYP` | `99` | `0` | 非管道规格，需 `answers["UTYP"]` 或 `TDEF`，未答显式报 `Ambiguous` |
| `GTYP` | `68` | `34` | 需 `answers["GTYP"]` 或 `TDEF`，未答显式报 `Ambiguous` |
| `LIMB` | `23` | `1` | 需 `answers["LIMB"]` 或 `TDEF`，未答显式报 `Ambiguous` |
| `VTYP` | `22` | `0` | 非管道规格，需 `answers["VTYP"]` 或 `TDEF`，未答显式报 `Ambiguous` |
| `RADI` | `18` | `18` | 需 `answers["RADI"]` 或 `TDEF`/`DEFA`，未答显式报 `Ambiguous` |
| `NEWQ` | `16` | `16` | 需 `answers["NEWQ"]` 或 `TDEF`，未答显式报 `Ambiguous` |
| `BDIA` | `8` | `0` | 非管道规格，需 `answers["BDIA"]` 或 `TDEF`/`DEFA`，未答显式报 `Ambiguous` |
| `OTYP` | `5` | `0` | 非管道规格，需 `answers["OTYP"]` 或 `TDEF`，未答显式报 `Ambiguous` |
| `ATYP` | `2` | `0` | 非管道规格，需 `answers["ATYP"]` 或 `TDEF`，未答显式报 `Ambiguous` |
| `SIZE` | `2` | `0` | 非管道规格，需 `answers["SIZE"]` 或 `TDEF`/`DEFA`，未答显式报 `Ambiguous` |
| `BORE` | `1` | `0` | 非管道规格，`spec_select.rs` 只自动映射 `PBOR` 不映射 `BORE`；未显式传入且无默认时显式报 `Ambiguous` |
| `QTYP` | `1` | `0` | 非管道规格，需 `answers["QTYP"]` 或 `TDEF`，未答显式报 `Ambiguous` |

## 3. 结论与未覆盖项

- 结论（实测）：在 `AMS /ALL` 全部 447 个 `SPEC` 中，未出现 `MAX_SELECTION_DEPTH > 12`、未出现 `SPEC`/`SELE`/`SPCO`/`TEXT` 之外的其他节点类型、也未出现 `DANS` 属性。
- `spec_select.rs` 对非 `TYPE`/`PBOR` 的问题（`STYP`、`SHOP`、`ANGL`、`RADI`、`BORE` 等）走通用 `answers.get(question)` -> `TDEF` -> `DEFA` -> 单子透传；对于多子节点且无 `answers`/默认值的提问（如未传 `STYP` 问 `/A150` `ELBO`、未传 `RADI` 问 `/NBS`，或无 `QUES` 多子支吊节点），均显式返回 `Err(SpecSelectError::Ambiguous { .. })`，不会悄悄选错 `SPCO`（已在 `src/write/spec_select.rs` 单测中验证）。
- 注意事项（推断）：`TANS` 的字/文本混合、`BORE`（仅 1 例，非管道）以及同时需要 `MAXA` 开闭区间的少数节点未在真实管道写入样本上逐个对拍。
