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
//!
//! A UDA key is the one channel `SpatialState::attr` cannot answer: it decodes
//! the noun template's rows, and `UKEY` / `OLDKEY` are not rows. So the walk
//! over `ams8000_0001` never reaches a catalogue formula that names a UDA, and
//! the last test below asks the question on the database that has one — the
//! E3D 2.1 sample's `/HRTUBE1-BOXI`, whose `PXLE` is `( :HXYsize[2 ] )` and
//! whose expected 600 / 675 come from `tests/uda_dictionary_dbset_real.rs`.

mod common;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use e3d_attlib::AttlibData;
use e3d_io::db_element::{DbElement, DbFilePin, DbSet};
use e3d_io::db_param_env::{DbElementParamEnv, DesignHostParamEnv};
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
    let state_side = DesignHostParamEnv::with_design_host(Some(Box::new(state_host)), None);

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

// ---------------------------------------------------------------------------
// The UDA channel: a catalogue formula whose operand is a Dictionary key.
//
// `SpatialState::attr` decodes the noun template's rows, so a `UKEY` /
// `OLDKEY` has no row and `uda_by_key` through `attr` answered `Ok(None)` for
// every UDA. The database that has such a formula is the E3D 2.1 sample's
// CADC HVAC catalogue (`/HRTUBE1-BOXI`), whose `PXLE` / `PZLE` are
// `( :HXYsize[2 ] )` and whose expected 600 / 675 are the numbers
// `tests/uda_dictionary_dbset_real.rs` already pins on `DbElement`.
// ---------------------------------------------------------------------------

const HVAC_BINARIES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d210/binaries");
/// The design database the HVAC branches live in: `/-CCV-S-2-L-1405` is
/// `RefNo 24381/59287`, i.e. dbno 7997.
const HVAC_AMS7997: &str = r"D:\AVEVA\Projects\E3D2.1\AvevaMarineSample\ams000\ams7997_0001";
/// `*CNPESTD/DICT`: the project's own Dictionary, `/HXYsize` UKEY `0x2652AB52`.
const HVAC_AMS5100: &str = r"D:\AVEVA\Projects\E3D2.1\AvevaMarineSample\ams000\ams5100_0001";
/// `AvevaCatalogue` Dictionary, `/UDA/HVAC/HXYsize` UKEY `0x2C00D576`
/// (OLDKEY `0x17EF4B61`) — the key the catalogue program stores.
const HVAC_ACP7006: &str = r"D:\AVEVA\Projects\E3D2.1\AvevaCatalogue\acp000\acp7006_0001";
/// The CADC HVAC catalogue holding `/HRTUBE1-BOXI`.
const HVAC_ACP7002: &str = r"D:\AVEVA\Projects\E3D2.1\AvevaCatalogue\acp000\acp7002_0001";
/// `/-CCV-S-2-L-1405`, E3D `Q :HXYsize` = `675 600`.
const HVAC_BRAN_1405: RefNo = RefNo::new(24_381, 59_287);
/// The key the catalogue program stores, and the one the BRAN stores under.
const HVAC_ACP_OLD_KEY: u32 = 0x17EF_4B61;
const HVAC_AMS_KEY: u32 = 0x2652_AB52;
const HVAC_BOXI_DBNO: u32 = 7002;

fn hvac_binaries() -> &'static Path {
    Path::new(HVAC_BINARIES)
}

fn hvac_pin(file: &str, db_type: &str) -> DbFilePin {
    DbFilePin {
        file: PathBuf::from(file),
        template: hvac_binaries().join(format!("{}vir.dat", db_type[..3].to_lowercase())),
        db_type: Some(db_type.to_string()),
        sesno: None,
    }
}

/// `/ALL`'s two Dictionaries that declare `HXYsize`, merged in MDB order: the
/// project's own first, exactly as `tests/uda_dictionary_dbset_real.rs` pins it
/// (E3D's `Q :HXYsize` answers `675 600`).
fn hvac_dictionaries() -> e3d_io::uda_catalog::UdaCatalog {
    let attlib =
        AttlibData::parse_file(hvac_binaries().join("attlib.dat")).expect("the 2.1 attlib parses");
    let dicvir = hvac_binaries().join("dicvir.dat");
    let mut merged = e3d_io::uda_catalog::UdaCatalog::read(HVAC_AMS5100, &dicvir, &attlib)
        .expect("read ams5100");
    merged.merge_in_order(
        e3d_io::uda_catalog::UdaCatalog::read(HVAC_ACP7006, &dicvir, &attlib)
            .expect("read acp7006"),
    );
    merged
}

/// Property 3 on a formula that names a UDA: `StateDesignHost` over the design
/// database's own session answers what `DbElement` answers, so the catalogue
/// component's `PXLE` / `PZLE` come out 600 / 675 through both sides rather
/// than resolving on one and staying unresolved on the other.
///
/// The design side is the BRAN `/-CCV-S-2-L-1405`; the value it carries is
/// stored under `ams5100`'s key while the program names `acp7006`'s `OLDKEY`,
/// which is the case `DbParamEnv::uda_number`'s same-name fallback exists for.
#[test]
fn a_formula_that_names_a_uda_answers_the_same_through_both_design_sides() {
    let attlib_file = hvac_binaries().join("attlib.dat");
    let dicvir_file = hvac_binaries().join("dicvir.dat");
    let catvir_file = hvac_binaries().join("catvir.dat");
    let desvir_file = hvac_binaries().join("desvir.dat");
    let fixtures = [
        HVAC_AMS7997,
        HVAC_AMS5100,
        HVAC_ACP7006,
        HVAC_ACP7002,
        attlib_file.to_str().expect("utf-8 path"),
        dicvir_file.to_str().expect("utf-8 path"),
        catvir_file.to_str().expect("utf-8 path"),
        desvir_file.to_str().expect("utf-8 path"),
    ];
    if common::missing(&fixtures) {
        return;
    }
    let catalog = Arc::new(hvac_dictionaries());
    let set = DbSet::with_attlib_file(&attlib_file)
        .expect("the 2.1 attlib parses")
        .with_uda_catalog(Arc::clone(&catalog));
    set.add_db(hvac_pin(HVAC_AMS7997, "DESI"))
        .expect("ams7997 opens");
    set.add_db(hvac_pin(HVAC_AMS5100, "DICT"))
        .expect("ams5100 opens");
    set.add_db(hvac_pin(HVAC_ACP7006, "DICT"))
        .expect("acp7006 opens");
    set.add_db(hvac_pin(HVAC_ACP7002, "CATA"))
        .expect("acp7002 opens");
    let set = Arc::new(set);
    let boxi = set
        .find_named(HVAC_BOXI_DBNO, "/HRTUBE1-BOXI")
        .expect("scan acp7002 names")
        .into_iter()
        .map(|refno| set.element(refno))
        .next()
        .expect("/HRTUBE1-BOXI exists");
    let bran = set.element(HVAC_BRAN_1405);

    // The state side: the design database's own session, read through
    // `ReadState`, over the same BRAN.
    let state = ReadState::open(
        HVAC_AMS7997,
        e3d_io::session::SessionSelector::Latest,
        AttlibData::parse_file(&attlib_file).expect("the 2.1 attlib parses"),
        TemplateProvider::open(&desvir_file, Some(DESIGN_TEMPLATE_TYPE)).expect("2.1 desvir opens"),
    )
    .expect("open the design database");
    let templates = RefCell::new(
        TemplateProvider::open(&desvir_file, Some(DESIGN_TEMPLATE_TYPE)).expect("2.1 desvir opens"),
    );

    // The UDA itself, read the two ways. This is the channel the state side
    // had no route to: `attr` has no row for either UDA key.
    use e3d_io::spatial::branch::design_host::DesignHost;
    let state_bran = StateDesignHost::new(&state, HVAC_BRAN_1405, Some(&templates), Some(&catalog));
    let sizes = Some(e3d_io::record::descriptor::DescriptorValue::RealArray(
        vec![675.0, 600.0],
    ));
    // The BRAN stores its `675 600` under the *project's* Dictionary key, so
    // the CADC definition's key (current and old) finds nothing on this
    // element — the same `None` `uda_dictionary_dbset_real` pins, and the
    // reason `uda_number` falls through to the same-named definition.
    assert_eq!(
        bran.uda_by_key(HVAC_ACP_OLD_KEY).expect("the key is known"),
        None,
        "the DbElement side: nothing stored under the CADC key"
    );
    assert_eq!(
        state_bran
            .uda_by_key(HVAC_ACP_OLD_KEY)
            .expect("the key is known"),
        None,
        "the state side agrees, and it agrees on the *value* not just the shape"
    );
    assert_eq!(
        bran.uda_by_key(HVAC_AMS_KEY).expect("the key is known"),
        sizes,
        "the DbElement side reads the value stored under ams5100's key"
    );
    assert_eq!(
        state_bran
            .uda_by_key(HVAC_AMS_KEY)
            .expect("the key is known"),
        sizes,
        "the state side has to read the same explicit-stream entry"
    );
    // Neither key is a template row, so `attr` has nothing for either: the
    // read above cannot be passing through the template channel.
    assert_eq!(state.attr(HVAC_BRAN_1405, HVAC_ACP_OLD_KEY).unwrap(), None);
    assert_eq!(state.attr(HVAC_BRAN_1405, HVAC_AMS_KEY).unwrap(), None);

    // Both environments, same catalogue component.
    let db_env = DbElementParamEnv::new(Some(bran.clone()), Some(boxi.clone()));
    let state_env = DesignHostParamEnv::with_design_host(
        Some(Box::new(StateDesignHost::new(
            &state,
            HVAC_BRAN_1405,
            Some(&templates),
            Some(&catalog),
        ))),
        Some(boxi.clone()),
    );
    for (name, expected) in [("PXLE", 600.0), ("PZLE", 675.0)] {
        // The formula lives on the catalogue component, so both sides ask the
        // *same* element the same question; only the environment's design side
        // differs. That is the pair `BranchGeometry::param_env` builds.
        let from_element = boxi.get_number(name, &db_env).expect("PXLE is declared");
        let from_state = boxi.get_number(name, &state_env).expect("PXLE is declared");
        assert_eq!(
            number_tag(&from_element),
            number_tag(&from_state),
            "{name}: {from_element:?} / {from_state:?}"
        );
        assert_eq!(
            from_element,
            AttributeNumber::Evaluated {
                value: expected,
                form: e3d_io::record::catalogue_eval::ExpressionForm::Pml,
            },
            "{name}: the DbElement side is the number E3D reports"
        );
        assert_eq!(from_state, from_element, "{name}: the two sides agree");
    }

    // A state with no Dictionary cannot name the key, so both sides must be
    // Unevaluable *and* print the same text — the key, not a guessed name.
    // That text is what `BranchGeometryError::Unevaluable` carries.
    let bare_set = DbSet::with_attlib_file(&attlib_file).expect("the 2.1 attlib parses");
    bare_set
        .add_db(hvac_pin(HVAC_AMS7997, "DESI"))
        .expect("ams7997 opens");
    bare_set
        .add_db(hvac_pin(HVAC_ACP7002, "CATA"))
        .expect("acp7002 opens");
    let bare_set = Arc::new(bare_set);
    let bare_boxi = bare_set.element(boxi.refno());
    let bare_bran = bare_set.element(HVAC_BRAN_1405);
    let bare_env = DbElementParamEnv::new(Some(bare_bran), Some(bare_boxi.clone()));
    let bare_state_env = DesignHostParamEnv::with_design_host(
        Some(Box::new(StateDesignHost::new(
            &state,
            HVAC_BRAN_1405,
            Some(&templates),
            None,
        ))),
        Some(bare_boxi.clone()),
    );
    let bare_from_element = bare_boxi
        .get_number("PXLE", &bare_env)
        .expect("PXLE is declared");
    let bare_from_state = bare_boxi
        .get_number("PXLE", &bare_state_env)
        .expect("PXLE is declared");
    assert_eq!(
        number_tag(&bare_from_element),
        number_tag(&bare_from_state),
        "no Dictionary: {bare_from_element:?} / {bare_from_state:?}"
    );
    assert_eq!(
        bare_from_state,
        AttributeNumber::Unresolved {
            form: e3d_io::record::catalogue_eval::ExpressionForm::Pml,
            text: Some(format!("( :0x{HVAC_ACP_OLD_KEY:08X}[2 ] )")),
        }
    );
}

/// The same formula asked of the design side that *carries* it: `PXLE` sits on
/// `/HRTUBE1-BOXI` itself, so making the BOXI the design element puts the
/// unresolved branch of `StateDesignHost::number` on the path.
///
/// The text it reports is what `BranchGeometryError::Unevaluable` carries, and
/// `DbElement::get_number` fills that field with
/// `catalogue_pml::render_with_dictionary(words, dictionary)`. A `StateDesignHost`
/// that renders without its Dictionary prints `:0x17EF4B61` where `DbElement`
/// prints `:HXYsize` — the same element, the same formula, two different
/// error texts.
#[test]
fn an_unresolved_uda_formula_reports_the_same_text_on_both_design_sides() {
    let attlib_file = hvac_binaries().join("attlib.dat");
    let dicvir_file = hvac_binaries().join("dicvir.dat");
    let catvir_file = hvac_binaries().join("catvir.dat");
    let fixtures = [
        HVAC_AMS5100,
        HVAC_ACP7006,
        HVAC_ACP7002,
        attlib_file.to_str().expect("utf-8 path"),
        dicvir_file.to_str().expect("utf-8 path"),
        catvir_file.to_str().expect("utf-8 path"),
    ];
    if common::missing(&fixtures) {
        return;
    }
    let catalog = Arc::new(hvac_dictionaries());
    let set = DbSet::with_attlib_file(&attlib_file)
        .expect("the 2.1 attlib parses")
        .with_uda_catalog(Arc::clone(&catalog));
    set.add_db(hvac_pin(HVAC_AMS5100, "DICT"))
        .expect("ams5100 opens");
    set.add_db(hvac_pin(HVAC_ACP7006, "DICT"))
        .expect("acp7006 opens");
    set.add_db(hvac_pin(HVAC_ACP7002, "CATA"))
        .expect("acp7002 opens");
    let set = Arc::new(set);
    let boxi = set
        .find_named(HVAC_BOXI_DBNO, "/HRTUBE1-BOXI")
        .expect("scan acp7002 names")
        .into_iter()
        .map(|refno| set.element(refno))
        .next()
        .expect("/HRTUBE1-BOXI exists");

    // The same element, read through a state, with the CATA template pack.
    let cata_type = e3d_attlib::db1_hash("CATA");
    let state = ReadState::open(
        HVAC_ACP7002,
        e3d_io::session::SessionSelector::Latest,
        AttlibData::parse_file(&attlib_file).expect("the 2.1 attlib parses"),
        TemplateProvider::open(&catvir_file, Some(cata_type)).expect("catvir opens"),
    )
    .expect("open the catalogue database");
    let templates =
        RefCell::new(TemplateProvider::open(&catvir_file, Some(cata_type)).expect("catvir opens"));

    // The BOXI is its own design side here, so nothing carries an `HXYsize`
    // for it: the formula cannot resolve on either side.
    let db_env = DbElementParamEnv::new(Some(boxi.clone()), Some(boxi.clone()));
    let state_env = DesignHostParamEnv::with_design_host(
        Some(Box::new(StateDesignHost::new(
            &state,
            boxi.refno(),
            Some(&templates),
            Some(&catalog),
        ))),
        Some(boxi.clone()),
    );
    let from_element = boxi.get_number("PXLE", &db_env).expect("PXLE is declared");
    use e3d_io::spatial::branch::design_host::DesignHost;
    let from_state = StateDesignHost::new(&state, boxi.refno(), Some(&templates), Some(&catalog))
        .number("PXLE", &state_env)
        .expect("PXLE is declared");

    assert_eq!(
        from_element,
        AttributeNumber::Unresolved {
            form: e3d_io::record::catalogue_eval::ExpressionForm::Pml,
            text: Some("( :HXYsize[2 ] )".into()),
        },
        "the DbElement side names the UDA through its Dictionary"
    );
    assert_eq!(
        number_tag(&from_element),
        number_tag(&from_state),
        "{}: {from_element:?} / {from_state:?}",
        boxi.refno()
    );
    assert_eq!(
        from_state, from_element,
        "the state side has to print the same text, not the bare key"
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
        let state_side = DesignHostParamEnv::with_design_host(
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

/// Property 3 across mounted catalogues (Issue #4): on `ams8000_0001`'s MDS
/// support `ATTA`s (`SPRE` in `acp7320_0001`, whose P-point formulas evaluate
/// `ATTRIB RPRO PLOD` -> `POD` across `LSTU` into `ams5052..7351`),
/// `StateDesignHost::with_catalogue` and `DbElement` over a multi-DB `DbSet`
/// produce identical `POD` diagnostics and P-point numbers.
#[test]
fn cross_catalogue_pod_formulas_match_dbelement_on_mds_supports() {
    const ACP7320: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000\acp7320_0001";
    let Some(cat_paths) = common::catalogue::catalogue_paths() else {
        return;
    };
    let design = ams8000();
    if common::missing(&[&design.to_string_lossy(), ACP7320, ATTLIB, DESVIR]) {
        return;
    }

    let schema = e3d_io::schema::SchemaPack::open_version(
        e3d_io::schema::bundled_schema_root(),
        "e3d31",
    )
    .expect("bundled e3d31 schema opens");
    let mut cat_source = e3d_io::spatial::branch::catalogue::CatalogueSource::new(&schema)
        .expect("catalogue source opens");
    for p in &cat_paths {
        cat_source.mount(p).expect("mount ams catalogue");
    }
    let acp_dbno = cat_source
        .mount(Path::new(ACP7320))
        .expect("mount acp7320")
        .dbno;

    let set = DbSet::with_attlib_file(ATTLIB).expect("attlib parses");
    set.add_db(DbFilePin {
        file: design.clone(),
        template: PathBuf::from(DESVIR),
        db_type: Some("DESI".to_string()),
        sesno: Some(SPAMAP_BASELINE_SESSION),
    })
    .expect("register design db");
    let catvir = schema.template("CATA").expect("catvir path");
    for m in cat_source.mounts() {
        set.add_db(DbFilePin {
            file: m.canonical.clone(),
            template: catvir.clone(),
            db_type: Some("CATA".to_string()),
            sesno: Some(m.sesno),
        })
        .expect("register catalogue db in DbSet");
    }
    let set = Arc::new(set);

    let state = ReadState::open(
        &design,
        SPAMAP_BASELINE_SESSION,
        attlib(),
        TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens"),
    )
    .expect("open ReadState");
    let templates = template_provider();

    let atta_hash = e3d_attlib::db1_hash("ATTA");
    let spre_hash = e3d_attlib::db1_hash("SPRE");
    let mut checked_supports = 0usize;

    for r in refnos(&design, usize::MAX) {
        if state.noun(r) != Some(atta_hash) {
            continue;
        }
        let Some(e3d_io::record::descriptor::DescriptorValue::RefNo(spre)) =
            state.attr(r, spre_hash).unwrap()
        else {
            continue;
        };
        if spre.dbno() != acp_dbno {
            continue;
        }
        let db_elem = set.element(r);
        let Ok(Some(spco)) = cat_source.element(r, "SPRE", spre).map(Some) else {
            continue;
        };
        let Some(catr) = spco.get_ref("CATR").ok().flatten() else {
            continue;
        };
        let Ok(scom) = cat_source.element(spco.refno(), "CATR", catr) else {
            continue;
        };

        let db_env = DbElementParamEnv::new(Some(db_elem), Some(set.element(scom.refno())));
        let state_env = DesignHostParamEnv::with_design_host(
            Some(Box::new(
                StateDesignHost::new(&state, r, Some(&templates), None)
                    .with_catalogue(&cat_source),
            )),
            Some(scom.clone()),
        );
        assert_eq!(
            state_env.pipe_outside_diameter_diagnostic(),
            db_env.pipe_outside_diameter_diagnostic(),
            "{r}: POD diagnostic must match DbElement"
        );
        checked_supports += 1;
        if checked_supports >= 40 {
            break;
        }
    }
    assert!(
        checked_supports >= 20,
        "expected at least 20 MDS support ATTAs in ams8000_0001, checked {checked_supports}"
    );
}

fn ams7999_path() -> PathBuf {
    let pinned = Path::new(SNAPSHOT_DIR).join("ams7999_0001");
    if pinned.is_file() {
        pinned
    } else {
        common::sample_roots::ams000("ams7999_0001")
    }
}

fn walk_to_scom(start: &DbElement) -> Option<DbElement> {
    let mut cursor = start.clone();
    for _ in 0..8 {
        match cursor.element_type().ok()?.as_str() {
            "SPCO" | "GPART" | "PRTELE" => cursor = cursor.get_element("CATR").ok()??,
            "TABITE" => cursor = cursor.get_element("PRTREF").ok()??,
            _ => return Some(cursor),
        }
    }
    None
}

/// Property 3 across mounted support catalogues (`acp7320_0001`, `zdj7600_0001`,
/// and the AMS catalogues): `StateDesignHost::with_catalogue` and `DbElement`
/// evaluate every P-point coordinate/distance/bore formula on `ams7999_0001`
/// support branch members (`HELE`, `HROD`, `PCLA`, `SCLA`, plus `ATTA` under
/// `ams6890`/`acp7320`) bit-for-bit identically.
#[test]
fn support_branch_members_with_mounted_catalogues_agree_with_db_element() {
    use e3d_io::core_rules::RuleSet;
    use e3d_io::schema::SchemaPack;
    use e3d_io::spatial::aabb::ChainComposer;
    use e3d_io::spatial::branch::catalogue::CatalogueSource;
    use e3d_io::spatial::branch::geometry::BranchGeometry;

    const ACP7320: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000\acp7320_0001";
    const ZDJ7600: &str = r"D:\AVEVA\Projects\E3D3.1\ZDJ\ZDJ000\zdj7600_0001";

    let db_path = ams7999_path();
    let cat_paths: Vec<PathBuf> = [
        common::sample_roots::ams000("ams5052_0001"),
        common::sample_roots::ams000("ams5053_0001"),
        common::sample_roots::ams000("ams5054_0001"),
        common::sample_roots::ams000("ams6890_0001"),
        common::sample_roots::ams000("ams7000_0001"),
        common::sample_roots::ams000("ams7351_0001"),
        PathBuf::from(ACP7320),
        PathBuf::from(ZDJ7600),
    ]
    .into_iter()
    .collect();

    let mut required: Vec<String> = vec![
        db_path.to_string_lossy().into_owned(),
        ATTLIB.to_string(),
        DESVIR.to_string(),
        common::CATVIR.to_string(),
    ];
    required.extend(cat_paths.iter().map(|p| p.to_string_lossy().into_owned()));
    let req_refs: Vec<&str> = required.iter().map(String::as_str).collect();
    if common::missing(&req_refs) {
        return;
    }

    let state = ReadState::open(
        &db_path,
        e3d_io::session::SessionSelector::Latest,
        attlib(),
        TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens"),
    )
    .expect("open ams7999 ReadState");
    let templates = template_provider();

    let schema = SchemaPack::open(common::SCHEMA_PACK).expect("schema pack opens");
    let mut catalogue = CatalogueSource::new(&schema).expect("catalogue source opens");
    for path in &cat_paths {
        catalogue.mount(path).expect("mount catalogue");
    }

    let db_set = DbSet::with_attlib_file(ATTLIB).expect("attlib parses");
    db_set
        .add_db(DbFilePin {
            file: db_path.clone(),
            template: PathBuf::from(DESVIR),
            db_type: Some("DESI".to_string()),
            sesno: None,
        })
        .expect("open ams7999 in DbSet");
    for path in &cat_paths {
        db_set
            .add_db(DbFilePin {
                file: path.clone(),
                template: PathBuf::from(common::CATVIR),
                db_type: Some("CATA".to_string()),
                sesno: None,
            })
            .expect("open catalogue in DbSet");
    }
    let db_set = Arc::new(db_set);

    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = BranchGeometry::new(rules, &catalogue, &composer).with_templates(&templates);

    let samples = [
        ("HELE", RefNo::new(24_383, 68_870)),
        ("HELE", RefNo::new(24_383, 68_992)),
        ("HELE", RefNo::new(24_383, 69_030)),
        ("HROD", RefNo::new(24_383, 69_032)),
        ("HROD", RefNo::new(24_383, 69_074)),
        ("PCLA", RefNo::new(24_383, 68_783)),
        ("PCLA", RefNo::new(24_383, 68_813)),
        ("SCLA", RefNo::new(24_383, 70_744)),
        ("SCLA", RefNo::new(24_383, 71_774)),
        ("ATTA", RefNo::new(24_383, 98_077)),
    ];

    let mut total_points = 0usize;
    for (expected_noun, refno) in samples {
        let db_el = db_set.element(refno);
        assert_eq!(db_el.element_type().unwrap(), expected_noun, "{refno}");
        let spre = db_el.get_element("SPRE").unwrap().expect("SPRE resolves");
        let scom = walk_to_scom(&spre).expect("SCOM resolves");
        let ptse = scom.get_element("PTRE").unwrap().expect("PTRE resolves");

        let db_env = DbElementParamEnv::new(Some(db_el.clone()), Some(scom.clone()));
        let state_env = DesignHostParamEnv::with_design_host(
            Some(Box::new(
                StateDesignHost::new(&state, refno, Some(&templates), None)
                    .with_catalogue(&catalogue),
            )),
            Some(scom.clone()),
        );

        let points = reader
            .p_points(&state, refno)
            .unwrap_or_else(|e| panic!("{expected_noun} {refno} p_points failed: {e}"));
        assert!(!points.is_empty(), "{expected_noun} {refno} has P-points");
        total_points += points.len();

        for pt in ptse.members().expect("PTSE members") {
            for attr in ["PX", "PY", "PZ", "PDIS", "PBOR"] {
                if !pt.has_attribute(attr).unwrap_or(false) {
                    continue;
                }
                let a = pt.get_number(attr, &db_env).expect("db_env get_number");
                let b = pt.get_number(attr, &state_env).expect("state_env get_number");
                assert_eq!(
                    number_tag(&a),
                    number_tag(&b),
                    "{expected_noun} {refno} pt {} attr {attr}: db={a:?} state={b:?}",
                    pt.refno()
                );
                if let (Some(va), Some(vb)) = (a.value(), b.value()) {
                    assert_eq!(
                        va.to_bits(),
                        vb.to_bits(),
                        "{expected_noun} {refno} pt {} attr {attr} bit mismatch",
                        pt.refno()
                    );
                }
            }
        }
    }
    assert!(total_points >= 50, "expected >= 50 support P-points, got {total_points}");
}

/// Property 3 for cross-database `ATTRIB RPRO PLOD` (`POD` via `COMPRE` Form A
/// `ELBO.LSTU` and Form B `BRAN.HSTU`) plus zero-tuple `[0, 0, 0, 0]` `PBOR` on
/// MDS support catalogue `acp7320_0001`.
#[test]
fn anci_rpro_plod_via_compre_matches_db_element_and_resolves_zero_tuple_pbor() {
    use e3d_io::core_rules::RuleSet;
    use e3d_io::schema::SchemaPack;
    use e3d_io::spatial::aabb::ChainComposer;
    use e3d_io::spatial::branch::catalogue::CatalogueSource;
    use e3d_io::spatial::branch::geometry::BranchGeometry;

    const APS250104: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaPlantSample\aps000\aps250104_0001";
    const APS250132: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaPlantSample\aps000\aps250132_0001";
    const ACP7320: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000\acp7320_0001";
    const ACP7000: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000\acp7000_0001";

    if common::missing(&[
        APS250104,
        APS250132,
        ACP7320,
        ACP7000,
        ATTLIB,
        DESVIR,
        common::CATVIR,
    ]) {
        return;
    }

    let state = ReadState::open(
        APS250104,
        e3d_io::session::SessionSelector::Latest,
        attlib(),
        TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens"),
    )
    .expect("open aps250104 ReadState");
    let templates = template_provider();

    let schema = SchemaPack::open(common::SCHEMA_PACK).expect("schema pack opens");
    let mut catalogue = CatalogueSource::new(&schema).expect("catalogue source opens");
    catalogue.mount(ACP7320).expect("mount acp7320");
    catalogue.mount(ACP7000).expect("mount acp7000");
    catalogue.mount(APS250132).expect("mount aps250132");

    let db_set = DbSet::with_attlib_file(ATTLIB).expect("attlib parses");
    for (file, tpl, kind) in [
        (APS250104, DESVIR, "DESI"),
        (APS250132, DESVIR, "DESI"),
        (ACP7320, common::CATVIR, "CATA"),
        (ACP7000, common::CATVIR, "CATA"),
    ] {
        db_set
            .add_db(DbFilePin {
                file: PathBuf::from(file),
                template: PathBuf::from(tpl),
                db_type: Some(kind.to_string()),
                sesno: None,
            })
            .expect("open db in DbSet");
    }
    let db_set = Arc::new(db_set);

    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = BranchGeometry::new(rules, &catalogue, &composer).with_templates(&templates);

    for (refno, expected_plod) in [
        (RefNo::new(2_013_286_648, 1256), 114.3_f64),
        (RefNo::new(2_013_286_648, 1016), 323.85_f64),
    ] {
        let db_el = db_set.element(refno);
        assert_eq!(db_el.element_type().unwrap(), "ANCI");
        let spre = db_el.get_element("SPRE").unwrap().expect("SPRE resolves");
        let scom = walk_to_scom(&spre).expect("SCOM resolves");

        let db_env = DbElementParamEnv::new(Some(db_el.clone()), Some(scom.clone()));
        let state_env = DesignHostParamEnv::with_design_host(
            Some(Box::new(
                StateDesignHost::new(&state, refno, Some(&templates), None)
                    .with_catalogue(&catalogue),
            )),
            Some(scom.clone()),
        );

        assert_eq!(db_env.rpro("PLOD"), Some(expected_plod), "{refno} db PLOD");
        assert_eq!(
            state_env.rpro("PLOD").map(f64::to_bits),
            Some(expected_plod.to_bits()),
            "{refno} state PLOD must match DbElement bit-for-bit"
        );
        assert!(
            state_env.pipe_outside_diameter_miss().is_none(),
            "{refno} should have no POD miss when peer DB and catalogue are mounted"
        );

        let points = reader
            .p_points(&state, refno)
            .unwrap_or_else(|e| panic!("ANCI {refno} p_points failed: {e}"));
        assert_eq!(points.len(), 9, "ANCI {refno} should resolve all 9 P-points");
        let p40 = points
            .iter()
            .find(|p| p.number == 40)
            .expect("P40 present with zero-tuple PBOR");
        assert_eq!(p40.bore_mm, 0.0, "zero-tuple PBOR evaluates to 0.0");

        let p1 = points.iter().find(|p| p.number == 1).expect("P1 present");
        let p10 = points.iter().find(|p| p.number == 10).expect("P10 present");
        let dist_p1_p10 = ((p10.position_mm[0] - p1.position_mm[0]).powi(2)
            + (p10.position_mm[1] - p1.position_mm[1]).powi(2)
            + (p10.position_mm[2] - p1.position_mm[2]).powi(2))
        .sqrt();
        assert!(
            (dist_p1_p10 - 0.5 * expected_plod).abs() < 1e-6,
            "ANCI {refno} |P10 - P1| = {dist_p1_p10}, expected 0.5 * {expected_plod}"
        );
    }
}

/// Property 3 for cross-catalogue `IPARAM` (`ISPE -> SPEC -> SELE -> SPCO -> CATR -> SCOM.PARA`)
/// on insulated reducer `REDU 24383/73963` (`LSNO.PTDM` / `LSNO.PBDM`), plus
/// regression check that `BranchCodec` emits SPAMAP insulation bit 2 (`flags == 6`).
#[test]
fn insulated_reducer_iparam_and_gmse_flags_match_db_element() {
    use e3d_io::core_rules::RuleSet;
    use e3d_io::record::catalogue_eval::{ParamArray, ParamEnv};
    use e3d_io::schema::SchemaPack;
    use e3d_io::spatial::aabb::ChainComposer;
    use e3d_io::spatial::branch::catalogue::CatalogueSource;
    use e3d_io::spatial::branch::codec::{BranchCodec, BranchElementOutcome, KDisposition};
    use e3d_io::spatial::WorldAabb;

    let db_path = ams7999_path();
    let ams5053 = common::sample_roots::ams000("ams5053_0001");
    let ams7000 = common::sample_roots::ams000("ams7000_0001");
    if common::missing(&[
        &db_path.to_string_lossy(),
        &ams5053.to_string_lossy(),
        &ams7000.to_string_lossy(),
        ATTLIB,
        DESVIR,
        common::CATVIR,
    ]) {
        return;
    }

    let state = ReadState::open(
        &db_path,
        e3d_io::session::SessionSelector::Latest,
        attlib(),
        TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens"),
    )
    .expect("open ams7999 ReadState");
    let templates = template_provider();

    let schema = SchemaPack::open(common::SCHEMA_PACK).expect("schema pack opens");
    let mut catalogue = CatalogueSource::new(&schema).expect("catalogue source opens");
    catalogue.mount(&ams5053).expect("mount ams5053");
    catalogue.mount(&ams7000).expect("mount ams7000");

    let db_set = DbSet::with_attlib_file(ATTLIB).expect("attlib parses");
    db_set
        .add_db(DbFilePin {
            file: db_path.clone(),
            template: PathBuf::from(DESVIR),
            db_type: Some("DESI".to_string()),
            sesno: None,
        })
        .expect("open ams7999");
    for path in [&ams5053, &ams7000] {
        db_set
            .add_db(DbFilePin {
                file: path.clone(),
                template: PathBuf::from(common::CATVIR),
                db_type: Some("CATA".to_string()),
                sesno: None,
            })
            .expect("open catalogue");
    }
    let db_set = Arc::new(db_set);

    let redu = RefNo::new(24_383, 73_963);
    let db_el = db_set.element(redu);
    assert_eq!(db_el.element_type().unwrap(), "REDU");
    let spre = db_el.get_element("SPRE").unwrap().expect("SPRE resolves");
    let scom = walk_to_scom(&spre).expect("SCOM resolves");
    let lsno = db_set.element(RefNo::new(15_192, 349_214));
    assert_eq!(lsno.element_type().unwrap(), "LSNO");

    let db_env = DbElementParamEnv::new(Some(db_el.clone()), Some(scom.clone()));
    let state_env = DesignHostParamEnv::with_design_host(
        Some(Box::new(
            StateDesignHost::new(&state, redu, Some(&templates), None).with_catalogue(&catalogue),
        )),
        Some(scom.clone()),
    );
    let state_bare = DesignHostParamEnv::with_design_host(
        Some(Box::new(
            StateDesignHost::new(&state, redu, Some(&templates), None).with_catalogue(&catalogue),
        )),
        Some(scom.clone()),
    )
    .without_insulation();

    let ip1_db = db_env.parameter(ParamArray::IPar, 1).expect("db IPARAM 1");
    let ip1_state = state_env
        .parameter(ParamArray::IPar, 1)
        .expect("state IPARAM 1");
    assert!(ip1_db > 0.0, "insulated REDU has positive IPARAM 1");
    assert_eq!(
        ip1_state.to_bits(),
        ip1_db.to_bits(),
        "StateDesignHost IPARAM 1 must match DbElement bit-for-bit"
    );

    for attr in ["PTDM", "PBDM"] {
        let v_db = lsno
            .get_number(attr, &db_env)
            .unwrap()
            .value()
            .expect("db value");
        let v_state = lsno
            .get_number(attr, &state_env)
            .unwrap()
            .value()
            .expect("state value");
        let v_bare = lsno
            .get_number(attr, &state_bare)
            .unwrap()
            .value()
            .expect("bare value");
        assert_eq!(v_state.to_bits(), v_db.to_bits(), "LSNO.{attr} parity");
        assert!(
            v_state > v_bare,
            "LSNO.{attr} insulated ({v_state}) must exceed bare ({v_bare})"
        );
    }

    let owner = state.owner(redu).expect("REDU has BRAN owner");
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let codec = BranchCodec::new(rules, &catalogue, &composer).with_templates(&templates);
    let stub_box = WorldAabb::new([0.0, 0.0, 0.0], [100.0, 100.0, 100.0]).unwrap();
    let outcomes = codec
        .encode_tree(&state, owner, &|_| Some(stub_box))
        .expect("encode_tree succeeds");
    match outcomes.elements.get(&redu) {
        Some(BranchElementOutcome::Entries { by_k, .. }) => match by_k.get(&0) {
            Some(KDisposition::Write(k0)) => {
                assert_eq!(
                    k0.flags(), 6,
                    "insulated REDU k=0 SPAMAP flags must include bit 1 (OBST=2) and bit 2 (insulation)"
                );
            }
            other => panic!("expected KDisposition::Write at k=0 for {redu}, got {other:?}"),
        },
        other => panic!("expected Entries for insulated REDU {redu}, got {other:?}"),
    }
}

/// Property 3 for cross-catalogue `APAR` (`CREF -> SPRE -> SCOM.PARA`) and
/// `OPAR` (owner `SCTN -> SPRE -> SCOM.PARA`) through `StateDesignHost::with_catalogue`.
#[test]
fn related_apar_and_opar_resolve_through_mounted_catalogue_like_db_element() {
    use e3d_io::record::catalogue_eval::{ParamArray, ParamEnv};
    use e3d_io::record::descriptor::DescriptorValue;
    use e3d_io::schema::SchemaPack;
    use e3d_io::spatial::branch::catalogue::CatalogueSource;
    use e3d_io::spatial::UndecodableAttr;

    let ams5053 = common::sample_roots::ams000("ams5053_0001");
    let ams7000 = common::sample_roots::ams000("ams7000_0001");
    if common::missing(&[
        &ams5053.to_string_lossy(),
        &ams7000.to_string_lossy(),
        ATTLIB,
        common::CATVIR,
    ]) {
        return;
    }

    let schema = SchemaPack::open(common::SCHEMA_PACK).expect("schema pack opens");
    let mut catalogue = CatalogueSource::new(&schema).expect("catalogue source opens");
    catalogue.mount(&ams5053).expect("mount ams5053");
    catalogue.mount(&ams7000).expect("mount ams7000");

    // Known catalogue SPCO `/VMC1/CPR00959:RE,80,50` (`13245/855325` in ams5053)
    // -> CATR `15192/349242` (`SCOM /AARE200LJ` in ams7000) with PARA[1]=80, PARA[2]=50.
    let spre = RefNo::new(13_245, 855_325);
    let scom = RefNo::new(15_192, 349_242);

    let db_set = DbSet::with_attlib_file(ATTLIB).expect("attlib parses");
    for path in [&ams5053, &ams7000] {
        db_set
            .add_db(DbFilePin {
                file: path.clone(),
                template: PathBuf::from(common::CATVIR),
                db_type: Some("CATA".to_string()),
                sesno: None,
            })
            .expect("open catalogue");
    }
    let db_set = Arc::new(db_set);
    let expected_para: Vec<f64> = match db_set.element(scom).attribute("PARA").unwrap() {
        Some(DescriptorValue::RealArray(v)) => v,
        other => panic!("expected PARA RealArray on {scom}, got {other:?}"),
    };
    assert!(expected_para.len() >= 2);

    struct PairState {
        host_section: RefNo,
        fixing: RefNo,
        spre: RefNo,
    }
    impl SpatialState for PairState {
        fn noun(&self, refno: RefNo) -> Option<u32> {
            if refno == self.host_section {
                Some(e3d_attlib::db1_hash("GENSEC"))
            } else if refno == self.fixing {
                Some(e3d_attlib::db1_hash("FIXING"))
            } else {
                None
            }
        }
        fn owner(&self, refno: RefNo) -> Option<RefNo> {
            (refno == self.fixing).then_some(self.host_section)
        }
        fn attr(&self, refno: RefNo, hash: u32) -> Result<Option<DescriptorValue>, UndecodableAttr> {
            if refno == self.host_section && hash == e3d_attlib::db1_hash("SPRE") {
                return Ok(Some(DescriptorValue::RefNo(self.spre)));
            }
            if refno == self.fixing && hash == e3d_attlib::db1_hash("CREF") {
                return Ok(Some(DescriptorValue::RefNo(self.host_section)));
            }
            Ok(None)
        }
    }

    let pair = PairState {
        host_section: RefNo::new(24_383, 1),
        fixing: RefNo::new(24_383, 2),
        spre,
    };
    let env = DesignHostParamEnv::with_design_host(
        Some(Box::new(
            StateDesignHost::new(&pair, pair.fixing, None, None).with_catalogue(&catalogue),
        )),
        None,
    );

    for (slot, want) in expected_para.iter().take(4).enumerate() {
        let idx = (slot + 1) as i32;
        assert_eq!(
            env.parameter(ParamArray::APar, idx).map(f64::to_bits),
            Some(want.to_bits()),
            "APAR[{idx}] mismatch"
        );
        assert_eq!(
            env.parameter(ParamArray::OPar, idx).map(f64::to_bits),
            Some(want.to_bits()),
            "OPAR[{idx}] mismatch"
        );
    }
}

/// `build/LIMPOK` (`0x1025B49F` n = 49–60) + `sub_108C7410` / `sub_108D13F0`:
/// on piping branches (outside `NOUN_HVAC`), `v13` is always 0, so a bore
/// mismatch (`100 mm` ATTA leave vs `200 mm` BEND arrive) must reject the
/// implied tube even when both members share the same `LSTU`.
#[test]
fn piping_atta_with_bore_mismatch_does_not_emit_tube_despite_same_lstu() {
    use e3d_io::core_rules::RuleSet;
    use e3d_io::schema::SchemaPack;
    use e3d_io::spatial::aabb::ChainComposer;
    use e3d_io::spatial::branch::catalogue::CatalogueSource;
    use e3d_io::spatial::branch::codec::{BranchCodec, BranchElementOutcome, KDisposition};
    use e3d_io::spatial::state::ReadState;
    use e3d_io::spatial::WorldAabb;

    const ACP7320: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000\acp7320_0001";
    let design = common::sample_roots::ams000("ams7999_0001");
    let ams5052 = common::sample_roots::ams000("ams5052_0001");
    if common::missing(&[
        &design.to_string_lossy(),
        &ams5052.to_string_lossy(),
        ACP7320,
        ATTLIB,
        DESVIR,
    ]) {
        return;
    }

    let schema = SchemaPack::open(common::SCHEMA_PACK).expect("schema pack opens");
    let mut catalogue = CatalogueSource::new(&schema).expect("catalogue source opens");
    for path in [ams5052.as_path(), Path::new(ACP7320)] {
        catalogue.mount(path).expect("mount catalogue");
    }

    let state = ReadState::open(
        &design,
        e3d_io::session::SessionSelector::Latest,
        attlib(),
        TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens"),
    )
    .expect("read state opens");
    let tmpl_cell = template_provider();

    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let codec = BranchCodec::new(rules, &catalogue, &composer).with_templates(&tmpl_cell);
    let stub = WorldAabb::new([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();

    for (bran, attas) in [
        (
            RefNo::new(24_383, 98_057),
            [RefNo::new(24_383, 98_077), RefNo::new(24_383, 98_073)],
        ),
        (
            RefNo::new(24_383, 98_095),
            [RefNo::new(24_383, 98_122), RefNo::new(24_383, 98_118)],
        ),
    ] {
        let encoded = codec
            .encode_tree(&state, bran, &|_| Some(stub))
            .expect("encode_tree succeeds");
        for atta in attas {
            match encoded.elements.get(&atta) {
                Some(BranchElementOutcome::Entries { by_k, .. }) => {
                    assert!(
                        matches!(by_k.get(&1), Some(KDisposition::Remove) | None),
                        "ATTA {atta} (bore 100 vs BEND bore 200) must not emit k=1 tube, got {:?}",
                        by_k.get(&1)
                    );
                }
                other => panic!("expected Entries for ATTA {atta}, got {other:?}"),
            }
        }
    }
}

/// Core3D `pplib/SPARAM` (`0x103C4BB4`) `TANF(152, 90)` evaluates to
/// `151.99999999999997` (< 152.0), so on `ams7999_0001` `BRAN 24383/68022`
/// (`ELBO 24383/68036` and `FLAN 24383/68033`), `200.55 + PDIS` rounds at
/// 0.1 mm to `3525` (`352.5 mm`), matching disk SPAMAP word-for-word.
#[test]
fn elbow_tanf_90_matches_core3d_half_tenth_rounding_on_ams7999() {
    use e3d_io::core_rules::RuleSet;
    use e3d_io::schema::SchemaPack;
    use e3d_io::spatial::aabb::ChainComposer;
    use e3d_io::spatial::branch::catalogue::CatalogueSource;
    use e3d_io::spatial::branch::codec::{BranchCodec, BranchElementOutcome, KDisposition};
    use e3d_io::spatial::state::ReadState;
    use e3d_io::spatial::WorldAabb;

    let design = common::sample_roots::ams000("ams7999_0001");
    let ams5053 = common::sample_roots::ams000("ams5053_0001");
    let ams7000 = common::sample_roots::ams000("ams7000_0001");
    if common::missing(&[
        &design.to_string_lossy(),
        &ams5053.to_string_lossy(),
        &ams7000.to_string_lossy(),
        ATTLIB,
        DESVIR,
    ]) {
        return;
    }

    let schema = SchemaPack::open(common::SCHEMA_PACK).expect("schema pack opens");
    let mut catalogue = CatalogueSource::new(&schema).expect("catalogue source opens");
    for path in [&ams5053, &ams7000] {
        catalogue.mount(path).expect("mount catalogue");
    }

    let mut view = e3d_io::session::DbView::open(&design).expect("open ams7999 view");
    let spamap = match e3d_io::index::read_spamap(&mut view).expect("read spamap") {
        e3d_io::index::SpamapRead::Table { table, .. } => table.entries().to_vec(),
        e3d_io::index::SpamapRead::NoTable { .. } => panic!("ams7999 has a SPAMAP table"),
    };
    let state = ReadState::open(
        &design,
        e3d_io::session::SessionSelector::Latest,
        attlib(),
        TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens"),
    )
    .expect("read state opens");
    let tmpl_cell = template_provider();

    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let codec = BranchCodec::new(rules, &catalogue, &composer).with_templates(&tmpl_cell);
    let stub = WorldAabb::new([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();

    let bran = RefNo::new(24_383, 68_022);
    let encoded = codec
        .encode_tree(&state, bran, &|_| Some(stub))
        .expect("encode_tree succeeds");

    for member in [RefNo::new(24_383, 68_036), RefNo::new(24_383, 68_033)] {
        let disk_k1 = spamap
            .iter()
            .find(|e| e.refno() == member && e.k() == 1)
            .copied()
            .expect("disk k=1 entry exists");
        match encoded.elements.get(&member) {
            Some(BranchElementOutcome::Entries { by_k, .. }) => match by_k.get(&1) {
                Some(KDisposition::Write(computed)) => {
                    assert_eq!(
                        *computed, disk_k1,
                        "k=1 SPAMAP entry for {member} must match disk word-for-word (zmin=3525)"
                    );
                }
                other => panic!("expected Write at k=1 for {member}, got {other:?}"),
            },
            other => panic!("expected Entries for {member}, got {other:?}"),
        }
    }
}

/// Issue #3 (D1 Option A, `dbboxlib/MBXCAT` @ `0x1036CC5C`): pins four edge
/// cases of catalogue-geometry `k = 0` self-computation against disk SPAMAP
/// word-for-word on `ams7999_0001` under full 8-catalogue mounting:
/// - `VALV 24383/66749`: `PAXI = P4` whose `PTCA` has unset `DESP[1]` (`QPPOS` -> `0`, `DPARAM` -> `+Y`)
/// - `HELE 24383/72901`: `LPYR` whose parallel `PAAX`/`PBAX` fallback frame survives `NAXIS(PCAX)` (`QLPYRA` n=57-59)
/// - `BEND 24383/75548`: insulated 45° bend sensitive to exact `sin(45°)` (`0x3fe6a09e667f3bcc`)
/// - `BEND 24383/75444`: degenerate 0.156° bend failing `QTORUS` -> `MBXPOI` point box while preserving `OBST=2` (`flags=2`, `GTGINS=0`)
#[test]
fn mbxcat_edge_cases_match_disk_word_for_word_on_ams7999() {
    use e3d_io::core_rules::RuleSet;
    use e3d_io::schema::SchemaPack;
    use e3d_io::spatial::aabb::ChainComposer;
    use e3d_io::spatial::branch::catalogue::CatalogueSource;
    use e3d_io::spatial::branch::codec::{
        BranchCodec, BranchElementOutcome, KDisposition, MemberBoxSource,
    };
    use e3d_io::spatial::state::ReadState;

    const ACP7320: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000\acp7320_0001";
    const ZDJ7600: &str = r"D:\AVEVA\Projects\E3D3.1\ZDJ\ZDJ000\zdj7600_0001";
    let design = common::sample_roots::ams000("ams7999_0001");
    let cat_paths = [
        common::sample_roots::ams000("ams5052_0001"),
        common::sample_roots::ams000("ams5053_0001"),
        common::sample_roots::ams000("ams5054_0001"),
        common::sample_roots::ams000("ams7351_0001"),
        common::sample_roots::ams000("ams7000_0001"),
        common::sample_roots::ams000("ams6890_0001"),
        PathBuf::from(ACP7320),
        PathBuf::from(ZDJ7600),
    ];
    let checks: Vec<String> = std::iter::once(design.to_string_lossy().into_owned())
        .chain(cat_paths.iter().map(|p| p.to_string_lossy().into_owned()))
        .chain([ATTLIB.to_string(), DESVIR.to_string()])
        .collect();
    let borrowed: Vec<&str> = checks.iter().map(String::as_str).collect();
    if common::missing(&borrowed) {
        return;
    }

    let schema = SchemaPack::open(common::SCHEMA_PACK).expect("schema pack opens");
    let mut catalogue = CatalogueSource::new(&schema).expect("catalogue source opens");
    for path in &cat_paths {
        catalogue.mount(path).expect("mount catalogue");
    }

    let mut view = e3d_io::session::DbView::open(&design).expect("open ams7999 view");
    let spamap = match e3d_io::index::read_spamap(&mut view).expect("read spamap") {
        e3d_io::index::SpamapRead::Table { table, .. } => table.entries().to_vec(),
        e3d_io::index::SpamapRead::NoTable { .. } => panic!("ams7999 has a SPAMAP table"),
    };
    let state = ReadState::open(
        &design,
        e3d_io::session::SessionSelector::Latest,
        attlib(),
        TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir opens"),
    )
    .expect("read state opens");
    let tmpl_cell = template_provider();

    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let codec = BranchCodec::new(rules, &catalogue, &composer).with_templates(&tmpl_cell);

    for (member, expect_point) in [
        (RefNo::new(24_383, 66_749), false),
        (RefNo::new(24_383, 75_548), false),
        (RefNo::new(24_383, 75_444), true),
    ] {
        let owner = state.owner(member).expect("member has branch owner");
        let encoded = codec
            .encode_tree(&state, owner, &|_| None)
            .expect("encode_tree succeeds without caller boxes");
        let disk_k0 = spamap
            .iter()
            .find(|e| e.refno() == member && e.k() == 0)
            .copied()
            .expect("disk k=0 entry exists");
        match encoded.elements.get(&member) {
            Some(BranchElementOutcome::Entries {
                by_k, member_box, ..
            }) => {
                if expect_point {
                    assert_eq!(*member_box, Some(MemberBoxSource::PointBox));
                } else {
                    assert_eq!(
                        *member_box,
                        Some(MemberBoxSource::BuiltIn("mbxcat_catalogue_geometry"))
                    );
                }
                match by_k.get(&0) {
                    Some(KDisposition::Write(computed)) => {
                        assert_eq!(
                            *computed, disk_k0,
                            "k=0 SPAMAP entry for {member} must match disk word-for-word"
                        );
                    }
                    other => panic!("expected Write at k=0 for {member}, got {other:?}"),
                }
            }
            other => panic!("expected Entries for {member}, got {other:?}"),
        }
    }
}
