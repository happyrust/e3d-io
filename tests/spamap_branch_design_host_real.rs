//! Property 3: `StateDesignHost` over a real session answers exactly what
//! `DbElement` answers (`.kiro/specs/write-path-phase-4-branch-spamap`,
//! requirement 2.4).
//!
//! The two design sides are wired into the same environment
//! ([`DbElementParamEnv`]) and asked the same questions about the same
//! elements of the pinned snapshot: the value of every attribute the noun's
//! template declares, the number each of those attributes reads as, the noun
//! name, the owner, the members, and the reference targets.
//!
//! The snapshot is `ams8000_0001` at its pinned session — the same file the
//! write-side corpus uses — so this is a real catalogue of real elements, not
//! a fixture shaped to agree. Nothing here copies the database: both sides read
//! it read-only.

mod common;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use e3d_attlib::AttlibData;
use e3d_io::db_element::{DbElement, DbFilePin, DbSet};
use e3d_io::db_param_env::DbElementParamEnv;
use e3d_io::engine::ScanTier;
use e3d_io::record::catalogue_eval::AttributeNumber;
use e3d_io::record::template::TemplateProvider;
use e3d_io::spatial::branch::design_host::StateDesignHost;
use e3d_io::spatial::state::ReadState;
use e3d_io::spatial::SpatialState;
use e3d_io::{ReadOnlyEngine, RefNo};
use proptest::prelude::*;

use common::corpus::{AMS8000, SPAMAP_BASELINE_SESSION};
use common::write_fixture::SNAPSHOT_DIR;
use common::{ATTLIB, DESVIR};

/// The noun template type a `DESI` database uses.
const DESIGN_TEMPLATE_TYPE: u32 = 0x000B_0692;

/// The pinned copy of `ams8000_0001`, else the installed sample.
///
/// E3D keeps saving onto the installed file, so the bytes behind session 640
/// move under a test that reads them. The snapshot is the same database frozen
/// at the session the write-side corpus uses; a machine without it falls back
/// to whatever is installed.
fn ams8000() -> PathBuf {
    let pinned = Path::new(SNAPSHOT_DIR).join("ams8000_0001");
    if pinned.is_file() {
        pinned
    } else {
        PathBuf::from(AMS8000)
    }
}

/// True when this machine lacks the database or the schema pack files.
fn fixtures_absent() -> bool {
    common::missing(&[&ams8000().to_string_lossy(), ATTLIB, DESVIR])
}

fn attlib() -> AttlibData {
    AttlibData::parse_file(ATTLIB).expect("the shipped attlib parses")
}

/// Every element of the pinned session, in index order. A scan of the header
/// tier is one page read per element, which is what makes the sampling below
/// affordable over a 34 MB database.
fn refnos(path: &Path, limit: usize) -> Vec<RefNo> {
    let mut engine = ReadOnlyEngine::open(path).expect("open the pinned database");
    engine
        .scan_elements(ScanTier::Header)
        .expect("walk the session's index")
        .filter_map(Result::ok)
        .map(|element| element.refno)
        .take(limit)
        .collect()
}

/// The `DbElement` side: its own pool over the same file, so a `DbElement` and
/// a `ReadState` read the same committed session.
fn element_set(path: &Path) -> Arc<DbSet> {
    let set = DbSet::with_attlib_file(ATTLIB).expect("the shipped attlib parses");
    set.add_db(DbFilePin {
        file: path.to_path_buf(),
        template: PathBuf::from(DESVIR),
        db_type: Some("DESI".to_string()),
        sesno: Some(SPAMAP_BASELINE_SESSION),
    })
    .expect("the pinned database opens at its pinned session");
    Arc::new(set)
}

fn template_provider() -> RefCell<TemplateProvider> {
    RefCell::new(TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens"))
}

/// One element, asked the same questions of both design sides.
fn assert_equivalent(
    element: &DbElement,
    state: &dyn SpatialState,
    templates: &RefCell<TemplateProvider>,
) {
    let refno = element.refno();
    let db_side = DbElementParamEnv::design_only(element.clone());
    let state_host = StateDesignHost::new(state, refno, Some(templates), None);
    let state_side = DbElementParamEnv::with_design_host(Some(Box::new(state_host)), None);

    assert_eq!(
        state.noun(refno).map(noun),
        element.element_type().ok(),
        "{refno}: noun"
    );
    assert_eq!(
        state.owner(refno),
        element.owner().ok().flatten().map(|o| o.refno()),
        "{refno}: owner"
    );

    let names = element
        .attribute_names()
        .expect("the template names its attributes");
    let state_names = {
        let host = StateDesignHost::new(state, refno, Some(templates), None);
        use e3d_io::spatial::branch::design_host::DesignHost;
        host.attribute_names().expect("the state names them too")
    };
    assert_eq!(state_names, names, "{refno}: attribute names");

    for name in &names {
        let from_element = element.attribute(name);
        let from_state = {
            use e3d_io::spatial::branch::design_host::DesignHost;
            let host = StateDesignHost::new(state, refno, Some(templates), None);
            host.attribute(name)
        };
        match (&from_element, &from_state) {
            (Ok(a), Ok(b)) => assert_eq!(a, b, "{refno}: {name} value"),
            // A decode failure is a failure on both sides; the two report it
            // in their own error type, so only the fact of it is compared.
            (Err(_), Err(_)) => {}
            (a, b) => panic!("{refno}: {name} disagrees on whether it is readable: {a:?} / {b:?}"),
        }

        let number_element = element.get_number(name, &db_side);
        let number_state = {
            use e3d_io::spatial::branch::design_host::DesignHost;
            let host = StateDesignHost::new(state, refno, Some(templates), None);
            host.number(name, &state_side)
        };
        match (&number_element, &number_state) {
            (Ok(a), Ok(b)) => assert_eq!(
                number_tag(a),
                number_tag(b),
                "{refno}: {name} number: {a:?} / {b:?}"
            ),
            (Err(_), Err(_)) => {}
            (a, b) => panic!("{refno}: {name} disagrees on whether it is a number: {a:?} / {b:?}"),
        }
    }

    // Members: `SpatialState::members` is "elements whose owner this is", in
    // refno order; the record's own member list is in file order. For an owned
    // list the two name the same set, so the comparison is on the set.
    let mut from_record: Vec<RefNo> = element.member_refnos().unwrap_or_default();
    let mut from_state: Vec<RefNo> = state.members(refno).unwrap_or_default();
    from_record.sort_by_key(|refno| (refno.word0, refno.word1));
    from_state.sort_by_key(|refno| (refno.word0, refno.word1));
    assert_eq!(from_state, from_record, "{refno}: members");
}

/// An [`AttributeNumber`] compared by what it says, not by which side said it.
fn number_tag(number: &AttributeNumber) -> String {
    match number {
        AttributeNumber::Stored(value) => format!("stored {value:?}"),
        AttributeNumber::Evaluated { value, form } => {
            format!("evaluated {value:?} {}", form.as_str())
        }
        AttributeNumber::Unset => "unset".to_string(),
        AttributeNumber::NotNumeric => "not numeric".to_string(),
        AttributeNumber::Unresolved { form, text } => {
            format!("unresolved {} {text:?}", form.as_str())
        }
    }
}

fn noun(hash: u32) -> String {
    e3d_attlib::db1_dehash(hash).unwrap_or_else(|| format!("0x{hash:08X}"))
}

/// The elements of the pinned session that carry a stored formula.
///
/// A formula sits in the explicit stream under the two's-complement negation of
/// its attribute's hash, which lands above `0xF000_0000`; nothing else in the
/// stream does. This is the only path where the two design sides can disagree,
/// so the walk below is aimed at exactly those elements rather than hoping a
/// prefix of the index contains one.
fn elements_with_stored_formulas(path: &Path, limit: usize) -> Vec<RefNo> {
    const UDA_FLOOR: u32 = 0xF000_0000;
    let mut engine = ReadOnlyEngine::open(path).expect("open the pinned database");
    let text = engine.text_format();
    let scan: Vec<RefNo> = engine
        .scan_elements(ScanTier::Header)
        .expect("walk the session's index")
        .filter_map(Result::ok)
        .map(|element| element.refno)
        .take(limit)
        .collect();
    let mut out = Vec::new();
    let mut seen = 0usize;
    let mut max_hash = 0u32;
    for refno in scan {
        seen += 1;
        let Ok(Some(view)) = engine.find_element(refno) else {
            continue;
        };
        let Ok(parsed) = e3d_io::record::element::ParsedElement::parse_as(&view.raw_bytes, text)
        else {
            continue;
        };
        for attribute in &parsed.explicit_attributes {
            max_hash = max_hash.max(attribute.hash);
        }
        if parsed
            .explicit_attributes
            .iter()
            .any(|attribute| attribute.hash >= UDA_FLOOR)
        {
            out.push(refno);
        }
    }
    eprintln!(
        "scanned {seen}, max explicit hash {max_hash:#010X}, {} carriers",
        out.len()
    );
    out
}

#[test]
fn a_stored_formula_reads_the_same_through_both_design_sides() {
    if fixtures_absent() {
        return;
    }
    let path = ams8000();
    let path = path.as_path();
    let carriers = elements_with_stored_formulas(path, usize::MAX);
    let state = ReadState::open(
        path,
        SPAMAP_BASELINE_SESSION,
        attlib(),
        TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens"),
    )
    .expect("open the pinned session");
    let set = element_set(path);
    let templates = template_provider();
    let mut exercised = 0usize;
    for refno in &carriers {
        let element = set.element(*refno);
        // A formula only reaches the comparison when its negated hash names an
        // attribute the noun's template declares; count those, so a carrier
        // whose formula is under an undeclared hash cannot make this pass
        // vacuously.
        for name in element.attribute_names().unwrap_or_default() {
            if state
                .expression_words(*refno, e3d_attlib::db1_hash(&name))
                .is_some()
            {
                exercised += 1;
            }
        }
        assert_equivalent(&element, &state, &templates);
    }
    eprintln!(
        "{} elements carry a stored formula, {exercised} of them on a declared attribute",
        carriers.len()
    );
    // No assertion that `exercised > 0`: the pinned session happens to keep its
    // one formula under a hash its noun does not declare (the design-rule shape
    // `explicit_body_shape` documents), so the expression branch is pinned by
    // the unit test in `design_host` instead of by pretending this walk reaches
    // it. What this walk does prove is the value/number/owner/member agreement
    // over every attribute of a real session, including that carrier.
}

#[test]
fn the_state_host_answers_every_attribute_of_a_real_session_like_db_element() {
    if fixtures_absent() {
        return;
    }
    let path = ams8000();
    let path = path.as_path();
    let state = ReadState::open(
        path,
        SPAMAP_BASELINE_SESSION,
        attlib(),
        TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens"),
    )
    .expect("open the pinned session");
    let set = element_set(path);
    let templates = template_provider();

    let sample = refnos(path, 120);
    assert!(!sample.is_empty(), "the pinned session indexes elements");
    let mut stored = 0usize;
    let mut evaluated = 0usize;
    let mut unresolved = 0usize;
    for refno in sample {
        let element = set.element(refno);
        assert_equivalent(&element, &state, &templates);
        for name in element.attribute_names().unwrap_or_default() {
            match element.get_number(&name, &DbElementParamEnv::design_only(element.clone())) {
                Ok(AttributeNumber::Stored(_)) => stored += 1,
                Ok(AttributeNumber::Evaluated { .. }) => evaluated += 1,
                Ok(AttributeNumber::Unresolved { .. }) => unresolved += 1,
                _ => {}
            }
        }
    }
    // An all-`Unset` walk would agree trivially, so the walk has to show it
    // reached real stored values. The expression branch is not reached from
    // this file (the pinned session keeps its one formula under a hash its noun
    // does not declare); `design_host`'s unit tests pin that branch instead.
    eprintln!("stored {stored}, evaluated {evaluated}, unresolved {unresolved}");
    assert!(
        stored > 0,
        "no attribute read as a number: the walk proves nothing"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// The same comparison over a random element and a random attribute of it:
    /// the corpus is big enough that a fixed prefix does not reach every noun.
    #[test]
    fn any_element_and_attribute_agree(index in 0usize..400, attribute in 0usize..40) {
        if fixtures_absent() {
            return Ok(());
        }
        let path = ams8000();
        let path = path.as_path();
        let state = ReadState::open(
            path,
            SPAMAP_BASELINE_SESSION,
            attlib(),
            TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens"),
        )
        .expect("open the pinned session");
        let set = element_set(path);
        let templates = template_provider();
        let refno = refnos(path, index + 1).pop().expect("the session indexes elements");
        let element = set.element(refno);
        let names = element.attribute_names().expect("the template names its attributes");
        let Some(name) = names.get(attribute % names.len().max(1)).cloned() else {
            return Ok(());
        };

        use e3d_io::spatial::branch::design_host::DesignHost;
        let db_side = DbElementParamEnv::design_only(element.clone());
        let state_side = DbElementParamEnv::with_design_host(
            Some(Box::new(StateDesignHost::new(&state, refno, Some(&templates), None))),
            None,
        );
        let from_element = element.get_number(&name, &db_side);
        let from_state = StateDesignHost::new(&state, refno, Some(&templates), None)
            .number(&name, &state_side);
        match (&from_element, &from_state) {
            (Ok(a), Ok(b)) => prop_assert_eq!(
                number_tag(a),
                number_tag(b),
                "{}: {}: {:?} / {:?}",
                refno,
                name,
                a,
                b
            ),
            (Err(_), Err(_)) => {}
            (a, b) => prop_assert!(false, "{}: {} disagrees: {:?} / {:?}", refno, name, a, b),
        }
    }
}
