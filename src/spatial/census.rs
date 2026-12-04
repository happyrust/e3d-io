//! Read-only SPAMAP census and database input collection.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use e3d_attlib::db1_dehash;
use serde_json::{json, Value};

use crate::engine::{ReadOnlyEngine, ScanTier};
use crate::error::{E3dReaderError, PageIoError};
use crate::index::{read_spamap, SpamapEntry, SpamapRead};
use crate::meta::DbDescriptor;
use crate::refno::RefNo;
use crate::session::{DbView, SessionSelector};
use crate::spatial::rules;

/// Key0 formula description emitted in every SPAMAP census report.
pub const CENSUS_KEY0_READING: &str = "key0 = N * 10^8 + min, min the signed 0.1 mm minimum the value stores for one axis, \
     N = 6 * axis (x 0, y 1, z 2) + bucket (1..5); an entry no axis reads that way counts as key0_mismatch \
     (docs/evidence/2026-09-22-e3d-spamap-consequences.md, section 0 item 7)";

/// Number of sample entries listed for each anomaly category in a census report.
pub const CENSUS_LISTED: usize = 100;

pub fn display_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Checks whether `path` opens with a valid page-0 database descriptor (`Ok(false)` on truncated/non-db files, `Err` on I/O errors).
pub fn starts_with_a_database_descriptor(path: &Path) -> Result<bool, String> {
    match DbDescriptor::read_file(path) {
        Ok(_) => Ok(true),
        Err(E3dReaderError::Page(PageIoError::Io { source, .. }))
            if source.kind() != std::io::ErrorKind::UnexpectedEof =>
        {
            Err(format!("read the first page: {source}"))
        }
        Err(_) => Ok(false),
    }
}

/// Collects sorted deduplicated database paths, optional skipped non-database paths, and read/listing errors from files or directories.
pub fn collect_database_inputs(
    inputs: &[PathBuf],
    collect_non_databases: bool,
    ignore_entry_errors: bool,
) -> (Vec<PathBuf>, Vec<String>, Vec<(String, String)>) {
    let mut databases: Vec<PathBuf> = Vec::new();
    let mut not_databases: Vec<String> = Vec::new();
    let mut errors: Vec<(String, String)> = Vec::new();
    for input in inputs {
        if !input.is_dir() {
            databases.push(input.clone());
            continue;
        }
        let listing = match fs::read_dir(input) {
            Ok(listing) => listing,
            Err(error) => {
                errors.push((display_path(input), format!("list the directory: {error}")));
                continue;
            }
        };
        for entry in listing {
            let path = match entry {
                Ok(entry) => entry.path(),
                Err(error) => {
                    if !ignore_entry_errors {
                        errors.push((display_path(input), format!("list the directory: {error}")));
                    }
                    continue;
                }
            };
            if !path.is_file() {
                continue;
            }
            match starts_with_a_database_descriptor(&path) {
                Ok(true) => databases.push(path),
                Ok(false) => {
                    if collect_non_databases {
                        not_databases.push(display_path(&path));
                    }
                }
                Err(error) => errors.push((display_path(&path), error)),
            }
        }
    }
    databases.sort();
    databases.dedup();
    not_databases.sort();
    (databases, not_databases, errors)
}

/// Parse Key0 of one `SpamapEntry` as `(axis, bucket)`, or `None` on mismatch.
pub fn census_axis_bucket(entry: &SpamapEntry) -> Option<(usize, i64)> {
    const STEP: i64 = 100_000_000;
    let key0 = i64::from(entry.key0());
    (0..3).find_map(|axis| {
        let rest = key0 - i64::from(entry.value[axis] as i32);
        if rest < 0 || rest % STEP != 0 {
            return None;
        }
        let n = rest / STEP;
        (n / 6 == axis as i64 && (1..=5).contains(&(n % 6))).then_some((axis, n % 6))
    })
}

/// Builds a JSON SPAMAP bucket/outlier report for one database at `session` (latest if `None`), optionally including branch-flag statistics.
pub fn census_database(path: &Path, session: Option<u32>, branch_flags: bool) -> Result<Value, String> {
    let at = session.map_or(SessionSelector::Latest, SessionSelector::Exact);
    let mut view = DbView::open_at(path, at).map_err(|e| format!("open: {e}"))?;
    let sesno = view.selected_session();
    let spamap = read_spamap(&mut view).map_err(|e| format!("read the SPAMAP: {e}"))?;
    let mut engine = ReadOnlyEngine::open_at(path, sesno).map_err(|e| format!("open the engine: {e}"))?;
    let mut nouns: HashMap<RefNo, u32> = HashMap::new();
    let mut owners: HashMap<RefNo, RefNo> = HashMap::new();
    for element in engine
        .scan_elements(ScanTier::Header)
        .map_err(|e| format!("walk the refno index: {e}"))?
    {
        let element = element.map_err(|e| format!("read an element record: {e}"))?;
        nouns.insert(element.refno, element.noun_hash);
        owners.insert(element.refno, element.owner);
    }

    let (table, entries): (Value, &[SpamapEntry]) = match &spamap {
        SpamapRead::NoTable { .. } => (json!("no_table"), &[]),
        SpamapRead::Table { table, .. } => (
            json!({ "root_page": table.root.page, "pages": table.pages.len(), "entries": table.entries().len() }),
            table.entries(),
        ),
    };
    let mut owned: HashMap<RefNo, Vec<&SpamapEntry>> = HashMap::new();
    let mut dangling: Vec<&SpamapEntry> = Vec::new();
    let mut key0_mismatch: Vec<&SpamapEntry> = Vec::new();
    for entry in entries {
        if !nouns.contains_key(&entry.refno()) {
            dangling.push(entry);
            continue;
        }
        if census_axis_bucket(entry).is_none() {
            key0_mismatch.push(entry);
        }
        owned.entry(entry.refno()).or_default().push(entry);
    }

    #[derive(Default)]
    struct NounTally {
        elements: u64,
        by_entry_count: [u64; 4],
        axis_bucket: BTreeMap<String, u64>,
        flags: BTreeMap<u32, u64>,
        k: BTreeMap<u32, u64>,
        k_combinations: BTreeMap<String, u64>,
    }
    let mut tallies: BTreeMap<String, NounTally> = BTreeMap::new();
    for (refno, &noun) in &nouns {
        let tally = tallies
            .entry(db1_dehash(noun).unwrap_or_else(|| format!("#{noun}")))
            .or_default();
        tally.elements += 1;
        let mine = owned.get(refno).map_or(&[][..], Vec::as_slice);
        tally.by_entry_count[mine.len().min(3)] += 1;
        if mine.is_empty() {
            continue;
        }
        let mut ks: Vec<u32> = mine.iter().map(|entry| entry.k()).collect();
        ks.sort_unstable();
        let combination = ks.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        *tally.k_combinations.entry(combination).or_default() += 1;
        for entry in mine {
            let cell = match census_axis_bucket(entry) {
                Some((axis, bucket)) => format!("{}{bucket}", ["x", "y", "z"][axis]),
                None => "key0_mismatch".to_owned(),
            };
            *tally.axis_bucket.entry(cell).or_default() += 1;
            *tally.flags.entry(entry.flags()).or_default() += 1;
            *tally.k.entry(entry.k()).or_default() += 1;
        }
    }

    let counted = |tally: &BTreeMap<u32, u64>| -> BTreeMap<String, u64> {
        tally
            .iter()
            .map(|(value, count)| (value.to_string(), *count))
            .collect()
    };
    let mut totals_axis_bucket: BTreeMap<String, u64> = BTreeMap::new();
    let mut totals_flags: BTreeMap<u32, u64> = BTreeMap::new();
    let mut totals_k: BTreeMap<u32, u64> = BTreeMap::new();
    for entry in entries {
        let cell = match census_axis_bucket(entry) {
            Some((axis, bucket)) => format!("{}{bucket}", ["x", "y", "z"][axis]),
            None => "key0_mismatch".to_owned(),
        };
        *totals_axis_bucket.entry(cell).or_default() += 1;
        *totals_flags.entry(entry.flags()).or_default() += 1;
        *totals_k.entry(entry.k()).or_default() += 1;
    }
    let nouns_json: BTreeMap<String, Value> = tallies
        .iter()
        .map(|(noun, tally)| {
            let [none, one, two, more] = tally.by_entry_count;
            let report = json!({
                "elements": tally.elements,
                "elements_by_entry_count": { "0": none, "1": one, "2": two, "3+": more },
                "axis_bucket": tally.axis_bucket,
                "flags": counted(&tally.flags),
                "k": counted(&tally.k),
                "k_combinations": tally.k_combinations,
            });
            (noun.clone(), report)
        })
        .collect();
    let mut report = json!({
        "path": display_path(path),
        "sesno": sesno,
        "spamap": table,
        "elements": nouns.len(),
        "dangling": {
            "entries": dangling.len(),
            "first": dangling.iter().take(CENSUS_LISTED).map(|entry| entry_words(entry)).collect::<Vec<_>>(),
        },
        "key0_mismatch": {
            "entries": key0_mismatch.len(),
            "first": key0_mismatch.iter().take(CENSUS_LISTED).map(|entry| entry_words(entry)).collect::<Vec<_>>(),
        },
        "totals": {
            "axis_bucket": totals_axis_bucket,
            "flags": counted(&totals_flags),
            "k": counted(&totals_k),
        },
        "nouns": nouns_json,
    });
    if branch_flags {
        report["branch_flags_by_k"] = branch_flags_by_k(&nouns, &owners, entries);
    }
    Ok(report)
}

pub fn entry_words(entry: &SpamapEntry) -> Value {
    json!(entry.key.iter().chain(&entry.value).copied().collect::<Vec<u32>>())
}

fn branch_flags_by_k(
    nouns: &HashMap<RefNo, u32>,
    owners: &HashMap<RefNo, RefNo>,
    entries: &[SpamapEntry],
) -> Value {
    let is_owner = |refno: RefNo| {
        nouns
            .get(&refno)
            .is_some_and(|&noun| rules::records_its_members(noun))
    };
    let is_member = |refno: RefNo| owners.get(&refno).is_some_and(|&owner| is_owner(owner));

    let mut owners_count = 0u64;
    let mut members_count = 0u64;
    for &refno in nouns.keys() {
        if is_owner(refno) {
            owners_count += 1;
        } else if is_member(refno) {
            members_count += 1;
        }
    }

    let mut by_k: [BTreeMap<u32, u64>; 2] = Default::default();
    let mut by_role: BTreeMap<&str, [BTreeMap<u32, u64>; 2]> = BTreeMap::new();
    let mut other_k = 0u64;
    let mut counted = 0u64;
    for entry in entries {
        let refno = entry.refno();
        if !nouns.contains_key(&refno) {
            continue;
        }
        let owner = is_owner(refno);
        if !owner && !is_member(refno) {
            continue;
        }
        counted += 1;
        let k = entry.k();
        let flags = entry.flags();
        let slot = match k {
            0 => 0,
            1 => 1,
            _ => {
                other_k += 1;
                continue;
            }
        };
        *by_k[slot].entry(flags).or_default() += 1;
        let role = if owner { "owner" } else { "member" };
        *by_role.entry(role).or_default()[slot]
            .entry(flags)
            .or_default() += 1;
    }
    let counted_maps = |maps: &[BTreeMap<u32, u64>; 2]| -> BTreeMap<String, BTreeMap<String, u64>> {
        [("0".to_owned(), &maps[0]), ("1".to_owned(), &maps[1])]
            .into_iter()
            .map(|(k, map)| {
                (
                    k,
                    map.iter()
                        .map(|(flags, count)| (flags.to_string(), *count))
                        .collect(),
                )
            })
            .collect()
    };
    json!({
        "branch_owners": owners_count,
        "branch_members": members_count,
        "entries": counted,
        "k": counted_maps(&by_k),
        "by_role": by_role
            .iter()
            .map(|(role, maps)| ((*role).to_owned(), counted_maps(maps)))
            .collect::<BTreeMap<_, _>>(),
        "other_k": other_k,
    })
}
