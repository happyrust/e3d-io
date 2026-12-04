//! Shared copy-on-write engine and page-header builder for Dabacon page-type-5 B+trees.

use std::collections::BTreeMap;

use crate::page::PageId;

pub(crate) const HEADER_DWORDS: usize = 7;
pub(crate) const TABLE_PAGE_TYPE: u32 = 5;
pub(crate) const SENTINEL_WORD: u32 = 0x8000_0001;

pub(crate) struct DecodedNode<Slot, Meta> {
    pub level: u32,
    pub meta: Meta,
    pub slots: Vec<Slot>,
}

pub(crate) struct CowRewrite {
    pub root: PageId,
    pub pages: Vec<(u32, Vec<u8>)>,
}

pub(crate) struct PageBuf {
    bytes: Vec<u8>,
}

impl PageBuf {
    pub(crate) fn new_table(
        page_words: usize,
        table_hash: u32,
        level: u32,
        key_dwords: u32,
        value_dwords: u32,
        flags: u32,
        free_dwords: usize,
    ) -> Self {
        let mut buf = Self {
            bytes: vec![0u8; page_words * 4],
        };
        buf.put_word(0, TABLE_PAGE_TYPE);
        buf.put_word(1, table_hash);
        buf.put_word(2, level);
        buf.put_word(3, key_dwords);
        buf.put_word(4, value_dwords);
        buf.put_word(5, flags);
        buf.put_word(6, free_dwords as u32);
        buf
    }

    pub(crate) fn put_word(&mut self, word: usize, value: u32) {
        self.bytes[word * 4..word * 4 + 4].copy_from_slice(&value.to_be_bytes());
    }

    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

pub(crate) fn split_fixed<T: Clone>(slots: Vec<T>, max_slots: usize) -> Vec<Vec<T>> {
    if slots.len() <= max_slots {
        return vec![slots];
    }
    let parts = slots.len().div_ceil(max_slots);
    let base = slots.len() / parts;
    let remainder = slots.len() % parts;
    let mut chunks = Vec::with_capacity(parts);
    let mut rest = slots.as_slice();
    for part in 0..parts {
        let take = base + usize::from(part < remainder);
        let (chunk, tail) = rest.split_at(take);
        chunks.push(chunk.to_vec());
        rest = tail;
    }
    chunks
}

pub(crate) trait BTreeTable {
    type Key;
    type Slot: Clone;
    type Edit: Clone;
    type Meta: Copy;
    type Error;

    fn decode_page(
        &self,
        page_no: u32,
        data: &[u8],
    ) -> Result<DecodedNode<Self::Slot, Self::Meta>, Self::Error>;

    fn apply_leaf(
        &self,
        slots: Vec<Self::Slot>,
        edits: &[Self::Edit],
    ) -> Result<Vec<Self::Slot>, Self::Error>;

    fn route(&self, page_no: u32, slots: &[Self::Slot], edit: &Self::Edit)
        -> Result<usize, Self::Error>;

    fn child_page(&self, slot: &Self::Slot) -> Option<u32>;

    fn with_child_page(&self, slot: &Self::Slot, page_no: u32, ext: u16) -> Self::Slot;

    fn make_child_slot(&self, key: Option<Self::Key>, page_no: u32, ext: u16) -> Self::Slot;

    fn first_key(&self, chunk: &[Self::Slot]) -> Option<Self::Key>;

    fn split_slots(
        &self,
        level: u32,
        slots: Vec<Self::Slot>,
    ) -> Result<Vec<Vec<Self::Slot>>, Self::Error>;

    fn encode_page(
        &self,
        level: u32,
        meta: Self::Meta,
        slots: &[Self::Slot],
        page_words: usize,
        ext: u16,
    ) -> Vec<u8>;

    fn err_unreadable(&self, page_no: u32, detail: String) -> Self::Error;

    fn err_too_deep(&self, limit: u32) -> Self::Error;
}

struct Rewritten<K> {
    first_page: u32,
    level: u32,
    extra: Vec<(K, u32)>,
}

pub(crate) struct PageIo<'a> {
    pub page_words: usize,
    pub read_page: &'a mut dyn FnMut(u32) -> Result<Vec<u8>, String>,
    pub alloc: &'a mut dyn FnMut() -> u32,
    pub page_limit: u32,
}

struct CowEngine<'a, 'b, T: BTreeTable> {
    table: &'a T,
    ext: u16,
    io: PageIo<'b>,
    pages: Vec<(u32, Vec<u8>)>,
    depth: u32,
}

pub(crate) fn rewrite_btree<T: BTreeTable>(
    table: &T,
    root: Option<PageId>,
    new_meta: T::Meta,
    edits: &[T::Edit],
    io: PageIo<'_>,
) -> Result<CowRewrite, T::Error> {
    let ext = root.map_or(PageId::PRIMARY, |r| r.ext);
    let mut cow = CowEngine {
        table,
        ext,
        io,
        pages: Vec::new(),
        depth: 0,
    };
    let rewritten = match root {
        Some(root) => cow.rewrite_node(root.page, edits)?,
        None => {
            let empty = DecodedNode {
                level: 0,
                meta: new_meta,
                slots: Vec::new(),
            };
            cow.rebuild(0, empty, edits)?
        }
    };

    let Rewritten {
        mut first_page,
        mut level,
        mut extra,
    } = rewritten;
    while !extra.is_empty() {
        let mut slots = Vec::with_capacity(1 + extra.len());
        slots.push(table.make_child_slot(None, first_page, ext));
        for (key, page) in extra {
            slots.push(table.make_child_slot(Some(key), page, ext));
        }
        level += 1;
        let out = cow.emit_chunks(level, new_meta, slots)?;
        first_page = out.first_page;
        extra = out.extra;
    }

    Ok(CowRewrite {
        root: PageId::new(ext, first_page),
        pages: cow.pages,
    })
}

impl<T: BTreeTable> CowEngine<'_, '_, T> {
    fn rewrite_node(
        &mut self,
        page_no: u32,
        edits: &[T::Edit],
    ) -> Result<Rewritten<T::Key>, T::Error> {
        self.depth += 1;
        if self.depth > self.io.page_limit {
            return Err(self.table.err_too_deep(self.io.page_limit));
        }
        let data = (self.io.read_page)(page_no)
            .map_err(|detail| self.table.err_unreadable(page_no, detail))?;
        let node = self.table.decode_page(page_no, &data)?;
        let rewritten = self.rebuild(page_no, node, edits)?;
        self.depth -= 1;
        Ok(rewritten)
    }

    fn rebuild(
        &mut self,
        page_no: u32,
        node: DecodedNode<T::Slot, T::Meta>,
        edits: &[T::Edit],
    ) -> Result<Rewritten<T::Key>, T::Error> {
        let level = node.level;
        let meta = node.meta;
        let slots = if level == 0 {
            self.table.apply_leaf(node.slots, edits)?
        } else {
            self.rewrite_internal(page_no, node.slots, edits)?
        };
        self.emit_chunks(level, meta, slots)
    }

    fn emit_chunks(
        &mut self,
        level: u32,
        meta: T::Meta,
        slots: Vec<T::Slot>,
    ) -> Result<Rewritten<T::Key>, T::Error> {
        let chunks = self.table.split_slots(level, slots)?;
        let mut pages = chunks.into_iter().map(|chunk| {
            let page = (self.io.alloc)();
            let min_key = self.table.first_key(&chunk);
            let bytes = self
                .table
                .encode_page(level, meta, &chunk, self.io.page_words, self.ext);
            self.pages.push((page, bytes));
            (min_key, page)
        });
        let (_, first_page) = pages.next().expect("a node always emits at least one page");
        let mut extra = Vec::new();
        for (min_key, page) in pages {
            let key = min_key.ok_or_else(|| {
                self.table
                    .err_unreadable(page, "split chunk lacks a leading key".into())
            })?;
            extra.push((key, page));
        }
        Ok(Rewritten {
            first_page,
            level,
            extra,
        })
    }

    fn rewrite_internal(
        &mut self,
        page_no: u32,
        slots: Vec<T::Slot>,
        edits: &[T::Edit],
    ) -> Result<Vec<T::Slot>, T::Error> {
        let mut by_slot: BTreeMap<usize, Vec<T::Edit>> = BTreeMap::new();
        for edit in edits {
            let slot_idx = self.table.route(page_no, &slots, edit)?;
            by_slot.entry(slot_idx).or_default().push(edit.clone());
        }
        let mut rebuilt = Vec::with_capacity(slots.len());
        for (index, slot) in slots.iter().enumerate() {
            let (Some(child_edits), Some(child)) =
                (by_slot.get(&index), self.table.child_page(slot))
            else {
                rebuilt.push(slot.clone());
                continue;
            };
            let rewritten = self.rewrite_node(child, child_edits)?;
            rebuilt.push(self.table.with_child_page(slot, rewritten.first_page, self.ext));
            for (key, page) in rewritten.extra {
                rebuilt.push(self.table.make_child_slot(Some(key), page, self.ext));
            }
        }
        Ok(rebuilt)
    }
}
