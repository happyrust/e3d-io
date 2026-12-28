//! General `SPEC -> SELE -> SPCO` selection engine grounded in AMS `SPEC` trees.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::db_element::{DbElement, DbElementError, DbSet};
use crate::record::descriptor::DescriptorValue;
use crate::refno::RefNo;

const MAX_SELECTION_DEPTH: usize = 12;
const NUMERIC_TOLERANCE: f64 = 1e-3;

/// One answer supplied by the caller for a `SELE` question (`STYP`, `SHOP`, `ANGL`, …).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SpecAnswer {
    Text(String),
    Number(f64),
    Bool(bool),
}

/// Inputs for traversing a `SPEC -> SELE -> SPCO` selection tree.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecQuery {
    /// Component noun type (`TUBE`, `ELBO`, `FLAN`, `VALV`, `TEE`, …).
    pub component_type: String,
    /// Ordered `PBOR` answers (e.g. `[100.0]` or `[100.0, 50.0]` for reducers/tees).
    pub bores_mm: Vec<f64>,
    /// Additional keyed answers (`STYP`, `SHOP`, `ANGL`, `ALLO`, `EDGE`, …).
    pub answers: BTreeMap<String, SpecAnswer>,
}

impl SpecQuery {
    pub fn new(component_type: impl Into<String>, bore_mm: f64) -> Self {
        Self {
            component_type: component_type.into(),
            bores_mm: vec![bore_mm],
            answers: BTreeMap::new(),
        }
    }

    pub fn with_text(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.answers.insert(
            key.into().to_ascii_uppercase(),
            SpecAnswer::Text(value.into()),
        );
        self
    }

    pub fn with_number(mut self, key: impl Into<String>, value: f64) -> Self {
        self.answers
            .insert(key.into().to_ascii_uppercase(), SpecAnswer::Number(value));
        self
    }

    pub fn with_bool(mut self, key: impl Into<String>, value: bool) -> Self {
        self.answers
            .insert(key.into().to_ascii_uppercase(), SpecAnswer::Bool(value));
        self
    }
}

/// Leaf component selected from a `SPEC` tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedSpco {
    pub spco: RefNo,
    pub name: Option<String>,
    pub catr: Option<RefNo>,
    pub detr: Option<RefNo>,
}

/// Failure while resolving a component through a `SPEC` tree.
#[derive(Debug, thiserror::Error)]
pub enum SpecSelectError {
    #[error("读取 SPEC 元素失败：{0}")]
    Db(#[from] DbElementError),
    #[error("SPEC {refno} 不存在")]
    MissingSpec { refno: RefNo },
    #[error("元素 {refno} 的类型是 {noun}，不是 SPEC")]
    NotASpec { refno: RefNo, noun: String },
    #[error(
        "SPEC {spec} 在节点 {at} 处找不到匹配 {question} = {given} 的分支（候选：{candidates:?}）"
    )]
    NoMatch {
        spec: RefNo,
        at: RefNo,
        question: String,
        given: String,
        candidates: Vec<String>,
    },
    #[error(
        "SPEC {spec} 在节点 {at} 处缺少问题 {question} 的输入且无默认值（候选：{candidates:?}）"
    )]
    Ambiguous {
        spec: RefNo,
        at: RefNo,
        question: String,
        candidates: Vec<String>,
    },
    #[error("SPEC {spec} 选型树深度超过 {MAX_SELECTION_DEPTH} 层")]
    DepthExceeded { spec: RefNo },
}

/// Select the head/leave tube `SPCO` (`TYPE = "TUBE"`, `PBOR = hbor_mm`) from `spec`.
pub fn select_head_tube(
    db_set: &Arc<DbSet>,
    spec: RefNo,
    hbor_mm: f64,
) -> Result<SelectedSpco, SpecSelectError> {
    select_spco(db_set, spec, &SpecQuery::new("TUBE", hbor_mm))
}

/// Traverse `spec`'s `SELE` tree using `query` and return the matching leaf `SPCO`.
pub fn select_spco(
    db_set: &Arc<DbSet>,
    spec: RefNo,
    query: &SpecQuery,
) -> Result<SelectedSpco, SpecSelectError> {
    let root = db_set.element(spec);
    if !root.exists()? {
        return Err(SpecSelectError::MissingSpec { refno: spec });
    }
    let root_noun = root.element_type()?;
    if root_noun != "SPEC" {
        return Err(SpecSelectError::NotASpec {
            refno: spec,
            noun: root_noun,
        });
    }

    let normalized_answers: BTreeMap<String, SpecAnswer> = query
        .answers
        .iter()
        .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.clone()))
        .collect();
    let mut cursor = root;
    let mut pbor_index = 0usize;

    for _ in 0..MAX_SELECTION_DEPTH {
        let noun = cursor.element_type()?;
        if noun == "SPCO" {
            let name = cursor.stored_name()?;
            let catr = ref_attr(&cursor, "CATR")?;
            let detr = ref_attr(&cursor, "DETA")?.or(ref_attr(&cursor, "DETR")?);
            return Ok(SelectedSpco {
                spco: cursor.refno(),
                name,
                catr,
                detr,
            });
        }
        if noun != "SPEC" && noun != "SELE" {
            return Err(SpecSelectError::NoMatch {
                spec,
                at: cursor.refno(),
                question: "NODE".to_string(),
                given: noun,
                candidates: Vec::new(),
            });
        }

        let children = non_text_children(&cursor)?;
        if children.is_empty() {
            return Err(SpecSelectError::NoMatch {
                spec,
                at: cursor.refno(),
                question: "CHILDREN".to_string(),
                given: "empty".to_string(),
                candidates: Vec::new(),
            });
        }

        let Some(question) = word_or_text_attr(&cursor, "QUES")? else {
            if children.len() == 1 {
                cursor = children.into_iter().next().expect("len == 1");
                continue;
            }
            return Err(SpecSelectError::Ambiguous {
                spec,
                at: cursor.refno(),
                question: "QUES".to_string(),
                candidates: children.iter().map(|c| c.refno().to_string()).collect(),
            });
        };
        let question_key = question.trim().to_ascii_uppercase();

        let answer = resolve_answer(
            &cursor,
            &question_key,
            query,
            &normalized_answers,
            &mut pbor_index,
        )?;

        let Some(answer) = answer else {
            if children.len() == 1 {
                cursor = children.into_iter().next().expect("len == 1");
                continue;
            }
            let candidates = describe_candidates(&children)?;
            return Err(SpecSelectError::Ambiguous {
                spec,
                at: cursor.refno(),
                question: question_key,
                candidates,
            });
        };

        let matched = match_child(&children, &answer)?;
        let Some(next) = matched else {
            let candidates = describe_candidates(&children)?;
            return Err(SpecSelectError::NoMatch {
                spec,
                at: cursor.refno(),
                question: question_key,
                given: format_answer(&answer),
                candidates,
            });
        };
        cursor = next;
    }

    Err(SpecSelectError::DepthExceeded { spec })
}

/// Check an explicit SPCO through its real owner chain. Read the TYPE answer
/// at the same selection node used by select_spco, including nested SELEs.
pub(super) fn component_of_spec(
    db_set: &Arc<DbSet>,
    spec: RefNo,
    spco: RefNo,
    expected: &str,
) -> Result<bool, DbElementError> {
    let mut node = db_set.element(spco);
    if !node.exists()? || node.element_type()? != "SPCO" || ref_attr(&node, "CATR")?.is_none() {
        return Ok(false);
    }
    let mut correct_type = false;
    for _ in 0..MAX_SELECTION_DEPTH {
        let Some(parent) = node.owner()? else {
            return Ok(false);
        };
        if word_or_text_attr(&parent, "QUES")?
            .is_some_and(|q| q.trim().eq_ignore_ascii_case("TYPE"))
        {
            correct_type = word_or_text_attr(&node, "TANS")?
                .is_some_and(|name| name.trim().eq_ignore_ascii_case(expected));
        }
        if parent.refno() == spec {
            return Ok(correct_type && parent.element_type()? == "SPEC");
        }
        if parent.element_type()? != "SELE" {
            return Ok(false);
        }
        node = parent;
    }
    Ok(false)
}

fn non_text_children(parent: &DbElement) -> Result<Vec<DbElement>, DbElementError> {
    let mut out = Vec::new();
    for child_ref in parent.member_refnos()? {
        let el = parent.db_set().element(child_ref);
        if el.element_type()? == "TEXT" {
            continue;
        }
        out.push(el);
    }
    Ok(out)
}

fn resolve_answer(
    node: &DbElement,
    question: &str,
    query: &SpecQuery,
    answers: &BTreeMap<String, SpecAnswer>,
    pbor_index: &mut usize,
) -> Result<Option<SpecAnswer>, DbElementError> {
    if question == "TYPE" {
        return Ok(Some(SpecAnswer::Text(
            query.component_type.trim().to_ascii_uppercase(),
        )));
    }
    if question == "PBOR" && !query.bores_mm.is_empty() {
        let idx = (*pbor_index).min(query.bores_mm.len() - 1);
        *pbor_index += 1;
        return Ok(Some(SpecAnswer::Number(query.bores_mm[idx])));
    }
    if let Some(explicit) = answers.get(question) {
        return Ok(Some(explicit.clone()));
    }
    if let Some(tdef) = word_or_text_attr(node, "TDEF")? {
        let trimmed = tdef.trim();
        if !trimmed.is_empty()
            && !trimmed.eq_ignore_ascii_case("NONE")
            && !trimmed.eq_ignore_ascii_case("UNSET")
            && !trimmed.eq_ignore_ascii_case("EQUA")
            && trimmed != "="
        {
            return Ok(Some(SpecAnswer::Text(trimmed.to_string())));
        }
    }
    if let Some(defa) = node.get_double("DEFA")? {
        if defa.is_finite() && defa != 0.0 {
            return Ok(Some(SpecAnswer::Number(defa)));
        }
    }
    Ok(None)
}

fn match_child(
    children: &[DbElement],
    answer: &SpecAnswer,
) -> Result<Option<DbElement>, DbElementError> {
    match answer {
        SpecAnswer::Text(want) => match_text_child(children, want),
        SpecAnswer::Bool(b) => match_text_child(children, if *b { "TRUE" } else { "FALSE" }),
        SpecAnswer::Number(num) => match_number_child(children, *num),
    }
}

fn match_text_child(
    children: &[DbElement],
    want: &str,
) -> Result<Option<DbElement>, DbElementError> {
    let want_upper = want.trim().to_ascii_uppercase();
    let mut wildcard = None;
    for child in children {
        let Some(tans) = word_or_text_attr(child, "TANS")? else {
            continue;
        };
        let tans_upper = tans.trim().to_ascii_uppercase();
        if tans_upper == "ANY" {
            if wildcard.is_none() {
                wildcard = Some(child.clone());
            }
            continue;
        }
        if text_answer_matches(&want_upper, &tans_upper) {
            return Ok(Some(child.clone()));
        }
    }
    Ok(wildcard)
}

fn text_answer_matches(want: &str, tans: &str) -> bool {
    if want == tans {
        return true;
    }
    matches!((want, tans), ("FALSE", "FALS") | ("FALS", "FALSE"))
}

fn match_number_child(
    children: &[DbElement],
    want: f64,
) -> Result<Option<DbElement>, DbElementError> {
    let mut wildcard = None;
    for child in children {
        if let Some(tans) = word_or_text_attr(child, "TANS")? {
            if tans.trim().eq_ignore_ascii_case("ANY") {
                if wildcard.is_none() {
                    wildcard = Some(child.clone());
                }
                continue;
            }
        }
        let Some(min_v) = child.get_double("ANSW")? else {
            continue;
        };
        let max_v = child
            .get_double("MAXA")?
            .filter(|m| m.is_finite() && *m >= min_v)
            .unwrap_or(min_v);
        if want + NUMERIC_TOLERANCE >= min_v && want - NUMERIC_TOLERANCE <= max_v {
            return Ok(Some(child.clone()));
        }
    }
    Ok(wildcard)
}

fn describe_candidates(children: &[DbElement]) -> Result<Vec<String>, DbElementError> {
    let mut out = Vec::new();
    for child in children.iter().take(12) {
        if let Some(t) = word_or_text_attr(child, "TANS")? {
            out.push(t);
        } else if let Some(a) = child.get_double("ANSW")? {
            if let Some(m) = child.get_double("MAXA")? {
                if (m - a).abs() > NUMERIC_TOLERANCE {
                    out.push(format!("{a}..{m}"));
                    continue;
                }
            }
            out.push(format!("{a}"));
        } else {
            out.push(child.refno().to_string());
        }
    }
    Ok(out)
}

fn format_answer(answer: &SpecAnswer) -> String {
    match answer {
        SpecAnswer::Text(s) => s.clone(),
        SpecAnswer::Number(v) => format!("{v}"),
        SpecAnswer::Bool(b) => b.to_string(),
    }
}

fn word_or_text_attr(el: &DbElement, name: &str) -> Result<Option<String>, DbElementError> {
    match el.attribute(name)? {
        Some(DescriptorValue::Text(s)) => Ok(Some(s)),
        Some(DescriptorValue::Word { text: Some(s), .. }) => Ok(Some(s)),
        Some(DescriptorValue::Word { raw, text: None }) if raw != 0 => {
            Ok(e3d_attlib::db1_dehash(raw))
        }
        _ => Ok(None),
    }
}

fn ref_attr(el: &DbElement, name: &str) -> Result<Option<RefNo>, DbElementError> {
    if !el.has_attribute(name)? {
        return Ok(None);
    }
    match el.attribute(name)? {
        Some(DescriptorValue::RefNo(r)) if r.is_valid() => Ok(Some(r)),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdb::{
        find_sys_file, locate_code, scan_roots, MdbBinding, MdbDeclaration,
        DEFAULT_ROOT_SCAN_TIMEOUT,
    };
    use crate::SchemaPack;
    use std::path::{Path, PathBuf};

    fn open_ams_db_set() -> Option<Arc<DbSet>> {
        let ams_root = Path::new(r"D:\AVEVA\Projects\E3D3.1\AvevaMarineSample");
        if !ams_root.exists() {
            return None;
        }
        let schema = SchemaPack::open("schema/e3d31").ok()?;
        let roots = vec![PathBuf::from(r"D:\AVEVA\Projects\E3D3.1")];
        let scans = scan_roots(&roots, DEFAULT_ROOT_SCAN_TIMEOUT);
        let location = locate_code(&scans, "AMS").ok()?;
        let sys = find_sys_file(&location.db_dirs, &location.code)?;
        let decl = MdbDeclaration::read(&schema, &sys, "/ALL").ok().flatten()?;
        let binding = MdbBinding::bind(&decl, &location.code, &location.db_dirs, &scans).ok()?;
        let (set, _) = binding.open_db_set(&schema).ok()?;
        Some(set)
    }

    #[test]
    fn selects_a1a_tube_and_elbow_on_real_ams_spec() {
        let Some(db_set) = open_ams_db_set() else {
            return;
        };
        let a1a = RefNo::new(15192, 235086);
        let tube = select_head_tube(&db_set, a1a, 65.0).unwrap();
        assert_eq!(tube.spco, RefNo::new(15192, 235100));
        assert_eq!(tube.name.as_deref(), Some("/A1A/PA65"));
        assert!(tube.catr.is_some());

        let elbo_default = select_spco(&db_set, a1a, &SpecQuery::new("ELBO", 100.0)).unwrap();
        let elbo_45 = select_spco(
            &db_set,
            a1a,
            &SpecQuery::new("ELBO", 100.0).with_text("STYP", "EL45"),
        )
        .unwrap();
        assert_ne!(elbo_default.spco, elbo_45.spco);
        assert!(elbo_default.catr.is_some());
        assert!(elbo_45.catr.is_some());

        let bad_bore = select_head_tube(&db_set, a1a, 9999.0);
        assert!(matches!(bad_bore, Err(SpecSelectError::NoMatch { .. })));

        let not_spec = select_head_tube(&db_set, RefNo::new(24383, 66458), 65.0);
        assert!(matches!(not_spec, Err(SpecSelectError::NotASpec { .. })));

        let uac1 = RefNo::new(13245, 838763);
        let uac_tube = select_head_tube(&db_set, uac1, 65.0).expect("uac1 tube 65");
        assert!(uac_tube.catr.is_some());
        if let Some(catr) = uac_tube.catr {
            assert!(
                db_set.element_exists(catr).unwrap(),
                "uac1 tube catr {catr} missing"
            );
        }
        let uac_elbo = select_spco(
            &db_set,
            uac1,
            &SpecQuery::new("ELBO", 65.0).with_text("STYP", "ELA"),
        )
        .expect("uac1 elbo 65 ELA");
        assert!(uac_elbo.catr.is_some());
        if let Some(catr) = uac_elbo.catr {
            assert!(
                db_set.element_exists(catr).unwrap(),
                "uac1 elbo catr {catr} missing"
            );
        }

        // Prototype E (N4): unanswered / unsupported QUES without TDEF/DEFA must fail loudly
        // as Ambiguous rather than silently picking an arbitrary SPCO.
        let a150 = RefNo::new(15192, 60082);
        let a150_elbo_no_styp = select_spco(&db_set, a150, &SpecQuery::new("ELBO", 100.0));
        assert!(
            matches!(
                a150_elbo_no_styp,
                Err(SpecSelectError::Ambiguous { ref question, .. }) if question == "STYP"
            ),
            "expected Ambiguous(STYP) on /A150 ELBO without STYP answer, got: {a150_elbo_no_styp:?}"
        );

        let missing_ques = select_head_tube(&db_set, RefNo::new(23274, 178945), 65.0);
        assert!(
            matches!(
                missing_ques,
                Err(SpecSelectError::Ambiguous { ref question, .. }) if question == "QUES"
            ),
            "expected Ambiguous(QUES) on multi-child /CHN/STEEL_PROFILE/SPEC without QUES, got: {missing_ques:?}"
        );

        let limbp_err = select_spco(
            &db_set,
            RefNo::new(15192, 66982),
            &SpecQuery::new("ELBO", 100.0),
        );
        assert!(
            matches!(
                limbp_err,
                Err(SpecSelectError::Ambiguous { ref question, .. }) if question == "LIMB"
            ),
            "expected Ambiguous(LIMB) on /*LIMBOSPEC without LIMB answer, got: {limbp_err:?}"
        );
    }
}
