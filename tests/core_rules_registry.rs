//! The rule registry (`src/core_rules.rs`) keeps its own promises: one row per
//! rule under a unique name, every confirmed rule backed by an Evidence_Doc
//! whose 结论 names it, every rule an Evidence_Doc marks `状态: 未坐实` reading
//! back as `Unconfirmed` (not silently `Confirmed`), and the write side never
//! reaching for candidates.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use e3d_io::core_rules::{BucketCollision, BucketPersist, CandidatePick, RuleSet, RuleStatus, RULES};

const REPO: &str = env!("CARGO_MANIFEST_DIR");
const EVIDENCE_DIR: &str = "docs/evidence";
const UNCONFIRMED_MARKER: &str = "状态: 未坐实";

/// The write side touches page 1 only when both bucket rules (and the counter
/// meaning) are confirmed; a pending slot reads as None and keeps it unwritten.
#[test]
fn the_page_1_rules_read_as_none_until_confirmed() {
    let confirmed = RuleSet::confirmed();
    assert_eq!(confirmed.bucket_collision(), Some(BucketCollision::HistoricalReuse));
    assert_eq!(confirmed.bucket_persist(), Some(BucketPersist::InPlace));
    let pending = RuleSet::candidates_alone(&CandidatePick::default());
    assert_eq!(pending.bucket_collision(), None);
    assert_eq!(pending.bucket_persist(), None);
    assert_eq!(pending.counter_semantics(), None);
}

#[test]
fn rule_names_are_unique() {
    let mut seen = HashSet::new();
    for rule in RULES {
        assert!(seen.insert(rule.name), "{} appears twice", rule.name);
    }
}

#[test]
fn every_confirmed_rule_is_stated_in_the_conclusion_of_its_evidence() {
    for rule in RULES {
        let RuleStatus::Confirmed { evidence } = rule.status else {
            continue;
        };
        let file = evidence.split('#').next().unwrap();
        let text = fs::read_to_string(Path::new(REPO).join(file))
            .unwrap_or_else(|error| panic!("{}: evidence {file}: {error}", rule.name));
        assert!(
            conclusions(&text).iter().any(|section| section.contains(rule.name)),
            "{}: no 结论 section of {file} names it",
            rule.name
        );
    }
}

/// The text of every section whose heading says 结论, up to the next heading
/// at its level or above.
fn conclusions(markdown: &str) -> Vec<String> {
    let lines: Vec<&str> = markdown.lines().collect();
    let level = |line: &str| line.chars().take_while(|&c| c == '#').count();
    let mut sections = Vec::new();
    for (start, line) in lines.iter().enumerate() {
        let depth = level(line);
        if depth == 0 || !line.contains("结论") {
            continue;
        }
        let body: Vec<&str> =
            lines[start + 1..].iter().take_while(|next| !(1..=depth).contains(&level(next))).copied().collect();
        sections.push(body.join("\n"));
    }
    sections
}

/// Every rule name an Evidence_Doc marks `状态: 未坐实` must read back as
/// `RuleStatus::Unconfirmed`, not `Confirmed`: the fixed marker line is the
/// only thing a worker can rely on when a rule is registered but the
/// evidence underneath it was never finished (`tasks.md` 2.12 is the first
/// case, `spamap.branch.recompute`'s Branch_Owner-ancestor-POS/ORI row). This
/// does not require the rule to already exist in `RULES`: the 11
/// `spamap.branch.*` names land in a later milestone, and the marker line
/// must be ready in the Evidence_Doc before that registration happens.
#[test]
fn every_unconfirmed_marker_names_a_rule_that_reads_back_unconfirmed() {
    let marked = unconfirmed_marker_rule_names();
    assert!(!marked.is_empty(), "expected at least one {UNCONFIRMED_MARKER:?} marker under docs/evidence");
    for rule in RULES {
        if marked.contains(rule.name) {
            assert!(
                matches!(rule.status, RuleStatus::Unconfirmed { .. }),
                "{}: an Evidence_Doc marks it {UNCONFIRMED_MARKER:?} but RULES has it Confirmed",
                rule.name
            );
        }
    }
}

/// The names of every rule section, across every `docs/evidence/*.md`, whose
/// body contains the fixed marker line `状态: 未坐实` verbatim (its own line,
/// trimmed). A rule section is a level-3-or-deeper heading
/// `### \`<name>\`` (or `####`, …); the marker may sit under a nested bold
/// sub-heading inside that section (as in 2026-11-04-spamap-branch-recompute.md's
/// Branch_Owner-ancestor row), which is not a markdown heading and so stays
/// inside the enclosing rule section.
fn unconfirmed_marker_rule_names() -> HashSet<String> {
    let mut names = HashSet::new();
    let dir = Path::new(REPO).join(EVIDENCE_DIR);
    for entry in fs::read_dir(&dir).unwrap_or_else(|error| panic!("list {EVIDENCE_DIR}: {error}")) {
        let path = entry.expect("a directory entry").path();
        if path.extension().is_none_or(|ext| ext != "md") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        for (name, body) in rule_sections(&text) {
            if body.lines().any(|line| line.trim() == UNCONFIRMED_MARKER) {
                names.insert(name);
            }
        }
    }
    names
}

/// Every `### \`<name>\`` (or deeper) heading and the text of its section, up
/// to the next heading at its level or above.
fn rule_sections(markdown: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = markdown.lines().collect();
    let level = |line: &str| line.chars().take_while(|&c| c == '#').count();
    let mut sections = Vec::new();
    for (start, line) in lines.iter().enumerate() {
        let depth = level(line);
        let Some(name) = depth.gt(&0).then(|| heading_rule_name(line)).flatten() else {
            continue;
        };
        let body: Vec<&str> =
            lines[start + 1..].iter().take_while(|next| !(1..=depth).contains(&level(next))).copied().collect();
        sections.push((name, body.join("\n")));
    }
    sections
}

/// The rule name in a heading of the form `### \`spamap.branch.recompute\``,
/// or `None` if the heading's only inline-code span is not a bare rule name
/// (the template also uses headings like `### 本轮（2.12，...）命令`).
fn heading_rule_name(heading: &str) -> Option<String> {
    let after_hashes = heading.trim_start_matches('#').trim();
    let inner = after_hashes.strip_prefix('`')?.strip_suffix('`')?;
    inner.contains('.').then(|| inner.to_string())
}

#[test]
fn a_rule_section_heading_is_found_and_scoped_like_the_conclusion_finder() {
    let doc = "## 结论\n### `spamap.branch.recompute`\n**五、未坐实：...**\n\n状态: 未坐实\n\n- 假设：…\n### `spamap.branch.queue`\n状态: 源码已读完\n";
    let sections = rule_sections(doc);
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0].0, "spamap.branch.recompute");
    assert!(sections[0].1.lines().any(|line| line.trim() == UNCONFIRMED_MARKER));
    assert_eq!(sections[1].0, "spamap.branch.queue");
    assert!(!sections[1].1.lines().any(|line| line.trim() == UNCONFIRMED_MARKER));
}

#[test]
fn a_bare_rule_name_heading_is_recognized_and_a_round_heading_is_not() {
    assert_eq!(heading_rule_name("### `spamap.branch.recompute`"), Some("spamap.branch.recompute".to_string()));
    assert_eq!(heading_rule_name("#### `spamap.branch.queue`"), Some("spamap.branch.queue".to_string()));
    assert_eq!(heading_rule_name("### 本轮（2.12，`spamap.branch.recompute` 源码部分）"), None);
    assert_eq!(heading_rule_name("## 结论"), None);
}

#[test]
fn the_write_side_never_names_candidates() {
    let mut offenders = Vec::new();
    visit(&Path::new(REPO).join("src/write"), &mut offenders);
    assert!(offenders.is_empty(), "src/write names candidates in {offenders:?}");
}

fn visit(dir: &Path, offenders: &mut Vec<String>) {
    for entry in fs::read_dir(dir).expect("list src/write") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            visit(&path, offenders);
        } else if path.extension().is_some_and(|ext| ext == "rs")
            && fs::read_to_string(&path).expect("read a source file").contains("candidates")
        {
            offenders.push(path.display().to_string());
        }
    }
}

#[test]
fn the_conclusion_finder_reads_a_section_to_the_next_heading() {
    let doc = "# Evidence\n## 环境\nsha\n## 结论\n- spamap.key0 confirmed\n### detail\nstill in\n## 复现命令\nspamap.flags\n";
    let found = conclusions(doc);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("spamap.key0") && found[0].contains("still in"));
    assert!(!found[0].contains("spamap.flags"));
}
