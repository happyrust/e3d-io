//! The rule registry (`src/core_rules.rs`) keeps its own promises: one row per
//! rule under a unique name, every confirmed rule backed by an Evidence_Doc
//! whose 结论 names it, every rule an Evidence_Doc marks `状态: 未坐实` reading
//! back as `Unconfirmed` (not silently `Confirmed`), and the write side never
//! reaching for candidates.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use e3d_io::core_rules::{
    BucketCollision, BucketPersist, CandidatePick, RuleId, RuleSet, RuleStatus, SlotState, RULES,
};

const REPO: &str = env!("CARGO_MANIFEST_DIR");
const EVIDENCE_DIR: &str = "docs/evidence";
const UNCONFIRMED_MARKER: &str = "状态: 未坐实";

/// The 30 rules of `db448d8`, in order, before the branch rules landed. The
/// registry may only append to `RuleId::ALL`: a reordering would move a rule
/// id under a downstream caller that names it.
const PHASE_3_NAMES: [&str; 30] = [
    "spamap.table_shape",
    "spamap.table_header_rest",
    "spamap.word_sign",
    "spamap.rounding",
    "spamap.key0",
    "spamap.short_axis",
    "spamap.zero_extent",
    "spamap.bucket",
    "spamap.entries_k",
    "spamap.flags",
    "spamap.coverage",
    "spamap.recompute.<NOUN>",
    "spamap.descendants.move",
    "spamap.descendants.pos",
    "spamap.descendants.ori",
    "spamap.delete_residue",
    "spamap.record_item.<NOUN>",
    "aabb.ori_form",
    "aabb.compose",
    "aabb.box",
    "aabb.cyli",
    "aabb.cone",
    "aabb.pyramid",
    "aabb.members",
    "aabb.degenerate",
    "aabb.arithmetic",
    "alloc.counter_semantics",
    "alloc.index_order",
    "bucket.collision",
    "bucket.persist",
];

/// The 11 branch rules of `write-path-phase-4`, in the design's order.
const BRANCH_NAMES: [&str; 11] = [
    "spamap.branch.walk",
    "spamap.branch.member_box",
    "spamap.branch.tube_spec",
    "spamap.branch.tube_box",
    "spamap.branch.tube_condition",
    "spamap.branch.connect",
    "spamap.branch.atta_break",
    "spamap.branch.flags",
    "spamap.branch.hngt_variants",
    "spamap.branch.queue",
    "spamap.branch.recompute",
];

/// The box rules of the primitives beyond BOX, CYLI and the members, appended
/// after the branch rules.
const PRIMITIVE_NAMES: [&str; 6] =
    ["aabb.dish", "aabb.snout", "aabb.torus", "aabb.uncatalogued", "aabb.section", "aabb.node"];

/// `RuleId::ALL` grew from 30 to 41 by appending the branch rules, then to 47
/// by appending the primitive box rules: the first 30 are the phase-3 names in
/// their phase-3 order, the next 11 the branch rules in the design's order,
/// and each of the 11 starts unconfirmed.
#[test]
fn the_registry_appends_the_eleven_branch_rules_and_leaves_the_first_thirty_alone() {
    assert_eq!(RuleId::ALL.len(), 47, "RuleId::ALL is [RuleId; 47]");
    assert_eq!(RULES.len(), 47, "one row per rule");

    let names: Vec<&str> = RuleId::ALL.iter().map(|id| id.name()).collect();
    assert_eq!(&names[..30], &PHASE_3_NAMES[..], "the first 30 rules keep db448d8's names and order");
    assert_eq!(&names[30..41], &BRANCH_NAMES[..], "the branch rules follow in the design's order");
    assert_eq!(&names[41..], &PRIMITIVE_NAMES[..], "the primitive box rules follow the branch rules");
    for name in PRIMITIVE_NAMES {
        let rule = RULES.iter().find(|rule| rule.name == name).unwrap_or_else(|| panic!("{name}: no row in RULES"));
        assert!(rule.status.is_confirmed(), "{name}: confirmed");
        assert_eq!(RuleSet::confirmed().state(rule.id), SlotState::Confirmed, "{name}");
    }

    for name in BRANCH_NAMES {
        let rule = RULES
            .iter()
            .find(|rule| rule.name == name)
            .unwrap_or_else(|| panic!("{name}: no row in RULES"));
        let expected = if rule.status.is_confirmed() {
            SlotState::Confirmed
        } else {
            SlotState::Pending
        };
        assert_eq!(
            RuleSet::confirmed().state(rule.id),
            expected,
            "{name}: RULES status and RuleSet::confirmed() slot state must match"
        );
    }
    for name in PHASE_3_NAMES {
        let rule = RULES.iter().find(|rule| rule.name == name).unwrap_or_else(|| panic!("{name}: no row in RULES"));
        assert!(rule.status.is_confirmed(), "{name}: the phase-3 rules stay confirmed");
    }
}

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
/// case, `spamap.branch.recompute`'s Branch_Owner-ancestor-POS/ORI row).
///
/// The marker is also checked against the registry the other way round: the
/// section's name must be a rule in `RULES`, and that rule's `evidence` must
/// point at exactly this section (`path#规则名`). A typo in the heading, a
/// marker in a section that names no rule, or an `evidence` that points
/// elsewhere now fails here instead of passing silently.
#[test]
fn every_unconfirmed_marker_names_a_rule_that_reads_back_unconfirmed() {
    let synthetic = "### `synthetic.rule`\n\n**一、子项**\n\n状态: 未坐实\n";
    let parsed_synth = rule_sections(synthetic);
    assert_eq!(parsed_synth.len(), 1);
    assert!(parsed_synth[0].1.lines().any(|line| line.trim() == UNCONFIRMED_MARKER));

    let marked = unconfirmed_marker_sections();
    let any_unconfirmed = RULES.iter().any(|r| !r.status.is_confirmed());
    if any_unconfirmed {
        assert!(!marked.is_empty(), "expected at least one {UNCONFIRMED_MARKER:?} marker under docs/evidence");
    } else {
        assert!(
            marked.is_empty(),
            "all RULES are Confirmed, yet docs/evidence still marks {marked:?} as {UNCONFIRMED_MARKER:?}"
        );
    }
    let mut problems = Vec::new();
    for (file, name) in &marked {
        let Some(rule) = RULES.iter().find(|rule| rule.name == name) else {
            problems.push(format!("{file}: section `{name}` is marked {UNCONFIRMED_MARKER:?} but no rule has that name"));
            continue;
        };
        let RuleStatus::Unconfirmed { evidence, .. } = rule.status else {
            problems.push(format!("{name}: an Evidence_Doc marks it {UNCONFIRMED_MARKER:?} but RULES has it Confirmed"));
            continue;
        };
        let expected = format!("{file}#{name}");
        if evidence != Some(expected.as_str()) {
            problems.push(format!("{name}: evidence is {evidence:?}, the marker sits in {expected:?}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The `(file, rule name)` of every rule section, across every
/// `docs/evidence/*.md`, whose body contains the fixed marker line
/// `状态: 未坐实` verbatim (its own line, trimmed). `file` is the path
/// relative to the repository root, as an `evidence` field spells it. A rule
/// section is a level-3-or-deeper heading `### \`<name>\`` (or `####`, …); the
/// marker may sit under a nested bold sub-heading inside that section (as in
/// 2026-11-04-spamap-branch-recompute.md's Branch_Owner-ancestor row), which
/// is not a markdown heading and so stays inside the enclosing rule section.
fn unconfirmed_marker_sections() -> HashSet<(String, String)> {
    let mut marked = HashSet::new();
    let dir = Path::new(REPO).join(EVIDENCE_DIR);
    for entry in fs::read_dir(&dir).unwrap_or_else(|error| panic!("list {EVIDENCE_DIR}: {error}")) {
        let path = entry.expect("a directory entry").path();
        if path.extension().is_none_or(|ext| ext != "md") {
            continue;
        }
        let file = format!("{EVIDENCE_DIR}/{}", path.file_name().unwrap().to_string_lossy());
        let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        for (name, body) in rule_sections(&text) {
            if body.lines().any(|line| line.trim() == UNCONFIRMED_MARKER) {
                marked.insert((file.clone(), name));
            }
        }
    }
    marked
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

fn names_rule_candidates(src: &str) -> bool {
    ["::candidates", "candidates::", ".candidates(", " candidates(", "mod candidates"]
        .iter()
        .any(|token| src.contains(token))
}

#[test]
fn the_write_side_never_names_candidates() {
    assert!(names_rule_candidates("RuleSet::candidates()"));
    assert!(names_rule_candidates("use crate::spatial::candidates;"));
    assert!(names_rule_candidates("candidates::foo"));
    assert!(!names_rule_candidates("candidates: Vec<String>"));
    assert!(!names_rule_candidates("describe_candidates(&children)"));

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
            && names_rule_candidates(&fs::read_to_string(&path).expect("read a source file"))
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
