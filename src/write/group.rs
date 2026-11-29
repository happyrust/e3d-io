//! GPWL / GPSET / GPITEM 的便捷写入口 —— E3D 二级层级（secondary hierarchy）那一套。
//!
//! 底层原语 [`Transaction::insert`] / [`RecordDraft::set_explicit_refno`](super::record::RecordDraft::set_explicit_refno) /
//! [`RecordDraft::set_int_array_hunk`](super::record::RecordDraft::set_int_array_hunk) 早就在了，但「往一个分组里加一个设计元素」这件事要串四步：
//! 建 `GPITEM`、拿它的 refno、把 `GPREF` 写成目标、同组去重。散在调用方就各写各的，
//! 而这四步里错任何一步的后果都不是报错，是**读侧静默空组**——所以收在这里。
//!
//! 语义照真库样本（gen-model 仓库的 `docs/plans/2026-11-08-gpwl-gpset-group-nodes.md` §0；
//! 本仓库的取证见 `docs/evidence/2026-11-29-group-write.md`）：
//!
//! ```text
//! WORL ──members──▶ GPWL ──members──▶ GPSET ──members──▶ GPITEM ──GPREF──▶ 设计元素(可跨库)
//!                                                    └─SCOSEL──▶ 规则求值成员
//! ```
//!
//! 三个容易做错的点：
//!
//! 1. **`GPITEM` 是成员链上的元素，真身靠 `GPREF` 隐式属性指过去**。所以加成员是
//!    「插一个 GPITEM + 写它的 GPREF」，**不是** [`Transaction::add_reference_member`]——
//!    后者是 `GROU` 那种引用列表 noun 的路子，`GPITEM` 不走这条。搞混的后果是成员链上直接
//!    出现真身 refno，E3D 展开时找不到 GPITEM，分组变空。
//! 2. **`GPREF` 可以跨库**（真库里 GPITEM 在 250218、目标在 250209）。[`Transaction`] 按单库
//!    文件打开，[`RecordDraft::set_explicit_refno`](super::record::RecordDraft::set_explicit_refno) 只写 refno 值、不校验目标存在，所以
//!    **目标存在性由调用方在写之前查**；写进悬空引用，读侧就落到 `target_missing` 那个坏槽。
//! 3. **同组去重**：读侧 `resolved_members_on` 对同一真身只留第一次，写侧也就不该造出
//!    「一个 target 两个 GPITEM」这种状态。去重放在这里，和读侧对偶。
//!
//! 只在副本库演练：这些 API 写的是真实 dabacon 文件，写坏了不可恢复。

use e3d_attlib::db1_hash;

use super::transaction::{MemberPosition, Transaction, TransactionError};
use crate::refno::RefNo;

/// `GPREF` 的属性名。`GPITEM` 模板声明了它（desvir.dat 2.10 实锤），是隐式属性，
/// 值走 [`RecordDraft::set_explicit_refno`](super::record::RecordDraft::set_explicit_refno)。
const GPREF: &str = "GPREF";
/// `SCOSEL` 的属性名。`GPSET` 模板声明它是 int 数组，值走 type-20 hunk。
const SCOSEL: &str = "SCOSEL";
/// `GPRFTY` 的属性名。`putAtt` 用它标出目标是隐含管身 `TUBI`；普通元素不写。
const GPRFTY: &str = "GPRFTY";
/// 显式整数的 type code：存储类型 3 左移 10（`0x0C00`），读侧解成一个整数词。
const INTEGER_TYPE_CODE: u16 = 3 << 10;

/// [`Transaction::insert_gpset_member`] 的结果：新造的 GPITEM，或本组已有的那个。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpsetMember {
    /// 新插了一个 GPITEM。
    Inserted(RefNo),
    /// 本组已经收着这个 target，没有新增。
    Existing(RefNo),
}

impl GpsetMember {
    /// 无论新增还是既有，收着这个成员的 GPITEM 的 refno——读侧 `via` 字段就是它。
    pub fn item(self) -> RefNo {
        match self {
            Self::Inserted(item) | Self::Existing(item) => item,
        }
    }
}

impl<'a> Transaction<'a> {
    /// 在 `world`（`WORL`）下建一个 `GPWL`。
    ///
    /// 父不是 `WORL` 时回 [`TransactionError::NotAGroupContainer`]。
    pub fn insert_gpwl(&mut self, world: RefNo, name: &str) -> Result<RefNo, TransactionError> {
        self.require_noun(world, "WORL", "GPWL 的父")?;
        let noun = db1_hash("GPWL");
        self.insert(world, noun, Some(name), |_, _| Ok(()))
    }

    /// 在 `gpwl` 下建一个 `GPSET`。父不是 `GPWL` 时回 [`TransactionError::NotAGroupContainer`]。
    pub fn insert_gpset(&mut self, gpwl: RefNo, name: &str) -> Result<RefNo, TransactionError> {
        self.require_noun(gpwl, "GPWL", "GPSET 的父")?;
        let noun = db1_hash("GPSET");
        self.insert(gpwl, noun, Some(name), |_, _| Ok(()))
    }

    /// 给 `gpset` 加一个显式成员：建 `GPITEM`，把它的 `GPREF` 写成 `target`。
    ///
    /// 普通元素的 `GPRFTY` 为 0，不写该属性。目标 noun 是 `TUBI` 时要写入 noun hash，
    /// 用 [`Self::insert_gpset_member_with_gprfty`]。
    ///
    /// 返回的 [`GpsetMember`] 里是收着这个成员的 GPITEM（新增的，或本组已有的那个）。
    /// **`target` 必须已经存在**——这里不查，因为 [`Transaction`] 只开着 `gpset` 所在的库，
    /// 而 `target` 可以在别的库。写前校验是调用方的事。
    ///
    /// 同 target 已在本组时不重复加，回 [`GpsetMember::Existing`]。判断靠读一遍现有成员的
    /// `GPREF`，和读侧 `resolved_members_on` 的 `seen` 去重对偶。
    pub fn insert_gpset_member(
        &mut self,
        gpset: RefNo,
        target: RefNo,
        at: MemberPosition,
    ) -> Result<GpsetMember, TransactionError> {
        self.insert_gpset_member_with_gprfty(gpset, target, at, 0)
    }

    /// 同 [`Self::insert_gpset_member`]，并在 `gprfty != 0` 时把该值写成 `GPITEM` 的
    /// 显式整数属性 `GPRFTY`。
    ///
    /// `DB_PseudoGroupSITEM::putAtt`（`Core3D.dll` `0x108BAB50`）写完 `GPREF` 之后：
    /// 目标 noun 是 `TUBI` 时写入目标的 noun hash，否则写 0。目标可以在别的库，
    /// 本函数不查 noun，由调用方把 hash 传进来。`gprfty == 0` 不写该属性
    /// （读侧缺省就是 0）。同组已有这个 target 时回 [`GpsetMember::Existing`]，不改已有项。
    pub fn insert_gpset_member_with_gprfty(
        &mut self,
        gpset: RefNo,
        target: RefNo,
        at: MemberPosition,
        gprfty: u32,
    ) -> Result<GpsetMember, TransactionError> {
        self.require_noun(gpset, "GPSET", "成员的父")?;
        // 在插入新 `GPITEM` 之前先校验锚点：避免 `After`/`Before` 指向不存在的成员时
        // 先行写入新元素、随后 `reorder` 失败而在事务中残留孤儿 `GPITEM`。
        self.check_anchor(gpset, None, at)?;
        if let Some(item) = self.gpset_item_for(gpset, target)? {
            return Ok(GpsetMember::Existing(item));
        }
        let noun = db1_hash("GPITEM");
        let gpref = db1_hash(GPREF);
        let item = self.insert(gpset, noun, None, move |draft, template| {
            // `GPREF` 是**隐式**属性：`desvir.dat` 里 GPITEM 把它声明在 wide 区的
            // 第 11 个词槽（两个词）。读侧按 wide 偏移从 implicit 取，所以写进
            // 显式流的那一份永远读不回来——属性回落到模板默认 0，分组静默变空。
            // 模板把它摆在隐式区就写隐式区；只有模板真声明成显式（wide 偏移 0）
            // 时才走显式流。
            //
            // `GPRFTY` 不在这条隐式槽上：`putAtt` 把它写成显式整数。非 0 才落盘，
            // 0 保持「不写」。显式块仍由记录编码器按实际字数填字 6..10。
            let slot = template
                .attrs
                .iter()
                .find(|attr| attr.hash == gpref)
                .map(|attr| attr.wide.location.word_offset() as usize)
                .filter(|offset| *offset != 0);
            match slot {
                Some(offset) => draft.set_implicit_refno(gpref, target, offset)?,
                None => draft.set_explicit_refno(gpref, target),
            }
            if gprfty != 0 {
                draft.set_explicit_words(db1_hash(GPRFTY), INTEGER_TYPE_CODE, vec![gprfty]);
            }
            Ok(())
        })?;
        if at != MemberPosition::Last {
            // `insert` 把新元素放在末尾；调用方要别的位次就再排一次。
            self.reorder(item, at)?;
        }
        Ok(GpsetMember::Inserted(item))
    }

    /// 给 `gpset` 写规则成员：`SCOSEL` 的 int 数组原样写进去。
    ///
    /// 编码由调用方给——e3d-io 不认识 `SCOSEL` 的栈机格式（那是 gen-model 的
    /// `data_interface::scosel`），收 `&[i32]` 是为了不让这层依赖上层。
    pub fn set_gpset_rules(
        &mut self,
        gpset: RefNo,
        scosel: &[i32],
    ) -> Result<(), TransactionError> {
        self.require_noun(gpset, "GPSET", "规则成员的宿主")?;
        let hash = db1_hash(SCOSEL);
        let draft = self.draft_mut(gpset, "set SCOSEL")?;
        draft.set_int_array_hunk(hash, scosel)?;
        Ok(())
    }

    /// `gpset` 现有的成员里，哪个 GPITEM 的 `GPREF` 指向 `target`。
    ///
    /// 用 [`Transaction::members_after_batch`] 而不是 `members_of`：同一个事务里刚插进去的
    /// GPITEM 只进了 `member_ops` 队列，还没进 GPSET 的 draft，`members_of` 看不到它——
    /// 那会让「同一 target 加两次」在同一个事务里漏判。
    fn gpset_item_for(
        &mut self,
        gpset: RefNo,
        target: RefNo,
    ) -> Result<Option<RefNo>, TransactionError> {
        let gpref = db1_hash(GPREF);
        let item_noun = db1_hash("GPITEM");
        for member in self.members_after_batch(gpset)? {
            if self.noun_of(member)? != item_noun {
                continue;
            }
            // 读的口径必须与写的口径一致：`GPREF` 在 GPITEM 模板里是隐式槽，
            // 只读显式流会永远读不到，去重随之失效（同一 target 会反复加 GPITEM）。
            if self.gpref_of(member, gpref)? == Some(target) {
                return Ok(Some(member));
            }
        }
        Ok(None)
    }

    /// `GPITEM` 的 `GPREF` 当前指向谁。隐式槽按模板布局读，显式流兜底——
    /// 与 [`Self::insert_gpset_member`] 的写入口径对偶。
    fn gpref_of(
        &mut self,
        item: RefNo,
        gpref: u32,
    ) -> Result<Option<RefNo>, TransactionError> {
        let implicit = self.gpref_implicit_words(item, gpref)?;
        if let Some(words) = implicit {
            if words.len() == 2 && (words[0] != 0 || words[1] != 0) {
                return Ok(Some(RefNo::new(words[0], words[1])));
            }
        }
        let Some(words) = self.explicit_words_of(item, gpref)? else {
            return Ok(None);
        };
        Ok((words.len() == 2).then(|| RefNo::new(words[0], words[1])))
    }
}

/// `GPWL` / `GPSET` / `GPITEM` 的属性名，给调用方按名字取 hash 用，免得自己抄字符串。
pub mod attrs {
    /// `GPITEM` 指向真身的隐式属性。
    pub const GPREF: &str = super::GPREF;
    /// `GPITEM` 上标记隐含管身 `TUBI` 的显式整数。0 不写。
    pub const GPRFTY: &str = super::GPRFTY;
    /// `GPSET` 的规则成员（int 数组）。
    pub const SCOSEL: &str = super::SCOSEL;
}

#[cfg(test)]
mod tests {
    //! 这里只验不碰文件也能验的部分：属性名与结果类型的取值。
    //! 真正写库的用例在 `tests/write_stage11_groups.rs`，跑在样本库的临时副本上。

    use super::*;

    #[test]
    fn the_attribute_names_are_the_ones_the_templates_declare() {
        // 抄错一个字母就是一个查不到的属性，而 `set_explicit_refno` 不会报错。
        assert_eq!(attrs::GPREF, "GPREF");
        assert_eq!(attrs::GPRFTY, "GPRFTY");
        assert_eq!(attrs::SCOSEL, "SCOSEL");
        assert_ne!(db1_hash("GPITEM"), 0);
    }

    #[test]
    fn a_member_reports_the_item_that_holds_it() {
        let item = RefNo::new(7, 9);
        assert_eq!(GpsetMember::Inserted(item).item(), item);
        assert_eq!(GpsetMember::Existing(item).item(), item);
    }
}
