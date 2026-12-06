use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use e3d_io::db_element::{DbFilePin, DbFileResolver, DbSet};
use e3d_io::{ReadOnlyEngine, RefNo, ScanTier};

struct MapResolver(HashMap<u32, DbFilePin>);

impl DbFileResolver for MapResolver {
    fn resolve(&self, dbno: u32) -> Option<DbFilePin> {
        self.0.get(&dbno).cloned()
    }
}

fn put_u32(page: &mut [u8], at: usize, value: u32) {
    page[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

fn make_refno(dbno: u32, elem: u32) -> RefNo {
    let low = dbno & 0x1FFF;
    let high = (dbno >> 13) << 26;
    RefNo::new(low | high | (1 << 13), elem)
}

/// 构造包含 `count` 条跨多个物理页记录的合成 DESI 文件，确保跨越并行扫描 256 条分块阈值。
fn build_multi_page_desi(root: &Path, name: &str, dbno: u32, count: usize) -> (std::path::PathBuf, Vec<RefNo>) {
    const REC_WORDS: usize = 11;
    const BIG_PAGE_WORDS: u32 = 2048;
    const BIG_PAGE_BYTES: usize = BIG_PAGE_WORDS as usize * 4;
    const RECS_PER_BIG_PAGE: usize = 80;
    let data_pages = count.div_ceil(RECS_PER_BIG_PAGE);
    let total_pages = 3 + data_pages;
    let mut pages = vec![vec![0u8; BIG_PAGE_BYTES]; total_pages];
    let ref0 = make_refno(dbno, 0);

    for (at, value) in [
        (0x08, dbno),
        (0x20, e3d_attlib::db1_hash("DESI")),
        (0x28, 1),
        (0x2c, 1),
        (0x30, 1),
        (0x34, BIG_PAGE_WORDS),
        (0x38, ref0.word0),
    ] {
        put_u32(&mut pages[0], at, value);
    }
    for (at, value) in [(0, 3), (4, u32::MAX), (0x0c, 1), (0x1c, 2), (0x20, 1)] {
        put_u32(&mut pages[1], at, value);
    }

    let box_hash = e3d_attlib::db1_hash("BOX");
    let mut refnos = Vec::with_capacity(count);
    for i in 0..count {
        refnos.push(make_refno(dbno, (i + 1) as u32));
    }

    let free_dwords = BIG_PAGE_WORDS - 7 - (count as u32) * 4;
    // Page 2: Single type=5 leaf with `count` entries
    put_u32(&mut pages[2], 0, 5);
    put_u32(&mut pages[2], 4, 13_387_743);
    put_u32(&mut pages[2], 8, 0);
    put_u32(&mut pages[2], 12, 2);
    put_u32(&mut pages[2], 16, 2);
    put_u32(&mut pages[2], 20, 0);
    put_u32(&mut pages[2], 24, free_dwords);

    for (i, r) in refnos.iter().enumerate() {
        let data_pg = 3 + i / RECS_PER_BIG_PAGE;
        let rec_in_pg = i % RECS_PER_BIG_PAGE;
        let word_off_2b = 20 + rec_in_pg * 24;
        let slot_base = 28 + i * 16;
        put_u32(&mut pages[2], slot_base, r.word0);
        put_u32(&mut pages[2], slot_base + 4, r.word1);
        put_u32(&mut pages[2], slot_base + 8, data_pg as u32);
        put_u32(&mut pages[2], slot_base + 12, ((word_off_2b as u32) << 12) | 1);

        // Record header on data_pg
        put_u32(&mut pages[data_pg], 0, 7);
        let byte_off = word_off_2b * 2;
        for (w, val) in [
            REC_WORDS as u32,
            r.word0,
            r.word1,
            box_hash,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ]
        .into_iter()
        .enumerate()
        {
            put_u32(&mut pages[data_pg], byte_off + w * 4, val);
        }
    }

    let path = root.join(name);
    std::fs::write(&path, pages.concat()).unwrap();
    (path, refnos)
}

#[test]
fn scan_elements_parallel_matches_sequential_across_all_tiers() {
    let dir = tempfile::tempdir().unwrap();
    let (file, refnos) = build_multi_page_desi(dir.path(), "ams8888_0001", 8888, 320);
    assert_eq!(refnos.len(), 320);

    for tier in [ScanTier::Header, ScanTier::Named, ScanTier::Full] {
        let mut seq_engine = ReadOnlyEngine::open(&file).unwrap();
        let seq: Vec<_> = seq_engine
            .scan_elements(tier)
            .unwrap()
            .map(|r| r.unwrap())
            .collect();

        let mut par_engine = ReadOnlyEngine::open(&file).unwrap();
        let par: Vec<_> = par_engine
            .scan_elements_parallel(tier, 4)
            .unwrap()
            .into_iter()
            .map(|r| r.unwrap())
            .collect();

        assert_eq!(seq.len(), par.len(), "tier {tier:?} len mismatch");
        assert!(
            par_engine.io_stats().pages_read > 0,
            "tier {tier:?} parallel scan should accumulate page reads on parent engine"
        );
        for (s, p) in seq.iter().zip(par.iter()) {
            assert_eq!(s.refno, p.refno);
            assert_eq!(s.page_no, p.page_no);
            assert_eq!(s.offset_words, p.offset_words);
            assert_eq!(s.noun_hash, p.noun_hash);
            assert_eq!(s.owner, p.owner);
            assert_eq!(s.name, p.name);
            assert_eq!(s.parsed.is_some(), p.parsed.is_some());
        }
    }
}

#[test]
fn dbset_tls_l1_and_parallel_parse_stay_consistent_across_clears() {
    let dir = tempfile::tempdir().unwrap();
    let (file, refnos) = build_multi_page_desi(dir.path(), "ams8889_0001", 8889, 120);
    let mut pins = HashMap::new();
    pins.insert(
        8889,
        DbFilePin {
            file,
            template: e3d_io::bundled_schema_root().join("e3d31/binaries/desvir.dat"),
            db_type: Some("DESI".to_owned()),
            sesno: Some(1),
        },
    );
    let set = Arc::new(
        DbSet::with_resolver(
            Arc::new(e3d_attlib::AttlibData::default()),
            Box::new(MapResolver(pins)),
        )
        .with_element_cache_limit(32),
    );

    std::thread::scope(|scope| {
        for _ in 0..4 {
            let set = Arc::clone(&set);
            let refs = &refnos;
            scope.spawn(move || {
                for round in 0..3 {
                    for &r in refs {
                        let el = set.element(r);
                        assert_eq!(el.noun_hash().unwrap(), e3d_attlib::db1_hash("BOX"));
                        assert_eq!(el.element_type().unwrap(), "BOX");
                    }
                    if round == 1 {
                        assert!(set.cached_element_count() <= 64);
                    }
                }
            });
        }
    });
}
