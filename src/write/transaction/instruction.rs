//! A savepoint for one declarative instruction. Capture only drafts written by
//! this operation. Secondary reference lookups are derived and rebuilt on error.
use super::*;

#[derive(Default)]
pub(super) struct Instruction {
    drafts: HashMap<RefNo, Option<ElementWrite>>,
    order_len: usize,
    names_len: usize,
    operands_len: usize,
    names: Option<Vec<NamedEdit>>,
    member_len: usize,
    removed: Vec<(usize, MemberOp)>,
    reordered: Option<Vec<RefNo>>,
    reordered_len: usize,
    cancelled: Vec<RefNo>,
    cancelled_owners: Vec<RefNo>,
    allocation: Option<crate::write::alloc::AllocationMark>,
    spatial: HashMap<RefNo, SpatialState>,
}

struct SpatialState {
    given: Option<WorldAabb>,
    fallback: Option<Vec<crate::write::spamap::SpamapFallback>>,
    preserved: bool,
}

impl Transaction<'_> {
    pub(in crate::write) fn instruction<T, E>(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        debug_assert!(self.savepoint.is_none());
        self.savepoint = Some(Box::new(Instruction {
            order_len: self.order.len(),
            names_len: self.names.len(),
            operands_len: self.work_operands.as_ref().map_or(0, Vec::len),
            member_len: self.member_ops.ordered.len(),
            reordered_len: self.reordered.len(),
            ..Instruction::default()
        }));
        self.batch_checks.begin_instruction();
        let result = run(self);
        let mark = self.savepoint.take().expect("instruction started");
        self.batch_checks.finish_instruction(result.is_ok());
        if result.is_err() {
            self.restore_instruction(*mark);
        }
        result
    }

    pub(super) fn remember_draft(&mut self, id: RefNo) {
        if let Some(mark) = &mut self.savepoint {
            mark.drafts
                .entry(id)
                .or_insert_with(|| self.writes.get(&id).cloned());
        }
    }

    pub(super) fn remember_spatial(&mut self, id: RefNo) {
        if let Some(mark) = &mut self.savepoint {
            mark.spatial.entry(id).or_insert_with(|| SpatialState {
                given: self.spatial_given.get(&id).copied(),
                fallback: self.spatial_fallback.get(&id).cloned(),
                preserved: self.spatial_preserved.contains(&id),
            });
        }
    }

    pub(super) fn forget_name_edits(&mut self, id: RefNo) {
        if let Some(mark) = &mut self.savepoint {
            if mark.names.is_none() && self.names[..mark.names_len].iter().any(|n| n.refno == id) {
                mark.names = Some(self.names[..mark.names_len].to_vec());
            }
        }
        self.names.retain(|n| n.refno != id);
    }

    pub(super) fn forget_reorder(&mut self, id: RefNo) {
        if self.reordered.contains(&id) {
            if let Some(mark) = &mut self.savepoint {
                mark.reordered.get_or_insert_with(|| self.reordered.clone());
            }
            self.reordered.retain(|r| *r != id);
        }
    }

    pub(super) fn remember_allocation(&mut self) {
        if let Some(mark) = &mut self.savepoint {
            mark.allocation.get_or_insert_with(|| self.allocator.mark());
        }
    }

    pub(super) fn discard_member_ops(&mut self, id: RefNo) {
        if let Some(mark) = &mut self.savepoint {
            if let Some(indices) = self.member_ops.by_owner.get(&id) {
                for &i in indices.iter().filter(|&&i| i < mark.member_len) {
                    if let Some(op) = self.member_ops.ordered[i] {
                        mark.removed.push((i, op));
                    }
                }
            }
        }
        self.member_ops.discard_owner(id);
    }

    pub(super) fn mark_cancelled(&mut self, id: RefNo) {
        if self.cancelled_inserts.insert(id) {
            if let Some(mark) = &mut self.savepoint {
                mark.cancelled.push(id);
            }
        }
    }

    pub(super) fn mark_cancelled_owner(&mut self, id: RefNo) {
        if self.cancelled_member_owners.insert(id) {
            if let Some(mark) = &mut self.savepoint {
                mark.cancelled_owners.push(id);
            }
        }
    }

    fn restore_instruction(&mut self, mark: Instruction) {
        fn restore<V>(map: &mut HashMap<RefNo, V>, id: RefNo, old: Option<V>) {
            if let Some(v) = old {
                map.insert(id, v);
            } else {
                map.remove(&id);
            }
        }
        for (id, old) in mark.drafts {
            restore(&mut self.writes, id, old);
        }
        self.order.truncate(mark.order_len);
        if let Some(trace) = &mut self.work_operands {
            trace.truncate(mark.operands_len);
        }
        if let Some(names) = mark.names {
            self.names = names;
        } else {
            self.names.truncate(mark.names_len);
        }
        if let Some(prev) = mark.reordered {
            self.reordered = prev;
        }
        self.reordered.truncate(mark.reordered_len);
        for id in mark.cancelled {
            self.cancelled_inserts.remove(&id);
        }
        for id in mark.cancelled_owners {
            self.cancelled_member_owners.remove(&id);
        }
        for (id, old) in mark.spatial {
            restore(&mut self.spatial_given, id, old.given);
            restore(&mut self.spatial_fallback, id, old.fallback);
            if old.preserved {
                self.spatial_preserved.insert(id);
            } else {
                self.spatial_preserved.remove(&id);
            }
        }
        if let Some(alloc) = mark.allocation {
            self.allocator.restore(alloc);
        }
        if self.member_ops.ordered.len() != mark.member_len || !mark.removed.is_empty() {
            self.member_ops.ordered.truncate(mark.member_len);
            for (i, op) in mark.removed {
                self.member_ops.ordered[i] = Some(op);
            }
            self.member_ops.by_owner.clear();
            for (i, op) in self.member_ops.ordered.iter().enumerate() {
                if let Some(MemberOp::Add { owner, .. } | MemberOp::Remove { owner, .. }) = op {
                    self.member_ops.by_owner.entry(*owner).or_default().push(i);
                }
            }
        }
        self.pending_refs = PendingReferences {
            dirty: self.writes.keys().copied().collect(),
            ..PendingReferences::default()
        };
    }
}
