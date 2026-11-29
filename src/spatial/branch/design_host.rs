//! The design element a catalogue expression is evaluated against
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, requirement 2.4, Property 3).
//!
//! [`crate::db_param_env::DbElementParamEnv`] used to name its design side as a
//! `DbElement`, which reads the committed session. The write side needs the
//! batch's end state instead, and the corpus checks need the same arithmetic
//! over a [`SpatialState`]. Both are the same handful of questions, so the
//! design side is a crate-private trait with two implementations:
//!
//! * [`DbElement`] itself — the committed session, semantics unchanged;
//! * [`StateDesignHost`] over a `&dyn SpatialState` — one session or a batch
//!   end state.
//!
//! The two must answer identically for the same element and session
//! (Property 3). Everything the environment needs is on the trait, and
//! `rg "self\.design" src/db_param_env.rs` is the check that it is complete:
//! a call the trait does not cover does not compile.
//!
//! The trait and the adapter are `#[doc(hidden)]` rather than crate-private
//! because the equivalence test that pins Property 3 is an integration test:
//! it has to build a [`StateDesignHost`] over a real session and hand it to the
//! environment. Nothing else is expected to name them.
//!
//! `host_for` hands back an owned host rather than a borrow of the receiver,
//! because the environment walks chains (`SPRE → SPCO → CATR`, the owner climb
//! for `OPAR`, the insulation `SPEC → SELE → SPCO → CATR`) and each step's
//! host has to outlive the step before it.

use std::cell::RefCell;

use crate::db_element::{DbElement, DbElementError};
use crate::record::catalogue_eval::{AttributeNumber, ExpressionForm, ParamEnv};
use crate::record::descriptor::DescriptorValue;
use crate::record::template::TemplateProvider;
use crate::record::{catalogue_expr, catalogue_pml};
use crate::refno::RefNo;
use crate::spatial::SpatialState;
use crate::uda_catalog::{UdaCatalog, UdaDefaultResolution};

/// The design-side element, as the catalogue evaluator asks about it.
///
/// One method per call site in `src/db_param_env.rs`; `owner`, `reference` and
/// `host_for` are the three that let the environment walk to another element.
#[doc(hidden)]
pub trait DesignHost<'d> {
    fn refno(&self) -> RefNo;
    /// `element_type`: the noun name, or `None` when the record cannot say.
    fn noun_name(&self) -> Option<String>;
    fn attribute(&self, name: &str) -> Result<Option<DescriptorValue>, DbElementError>;
    /// `get_number`: a stored number, or the number the stored expression
    /// works out to under `env`.
    fn number(&self, name: &str, env: &dyn ParamEnv) -> Result<AttributeNumber, DbElementError>;
    fn attribute_names(&self) -> Result<Vec<String>, DbElementError>;
    /// `IsAttributeValid`'s key test: does this noun's template declare `name`.
    fn has_attribute(&self, name: &str) -> Result<bool, DbElementError>;
    fn uda_by_key(&self, key: u32) -> Result<Option<DescriptorValue>, DbElementError>;
    /// `get_element`: the refno a reference attribute holds, `None` for Nulref.
    fn reference(&self, name: &str) -> Result<Option<RefNo>, DbElementError>;
    fn owner(&self) -> Result<Option<RefNo>, DbElementError>;
    /// The element's members, in file order.
    fn members(&self) -> Result<Vec<RefNo>, DbElementError>;
    /// The same host moved to another element. `None` when the element is not
    /// in the database this host reads.
    fn host_for(&self, refno: RefNo) -> Option<Box<dyn DesignHost<'d> + 'd>>;
    /// `exists`: whether `refno` is an element of the session this host reads.
    ///
    /// `Ok(false)` is a reference left dangling. `Err` is a database this host
    /// does not read, which says nothing about the element: a caller that
    /// reads the two alike reports a database that was not opened as an
    /// element that was deleted.
    fn element_exists(&self, refno: RefNo) -> Result<bool, DbElementError>;
    /// The UDA dictionary this host resolves keys through, when it has one.
    fn uda_catalog(&self) -> Option<&UdaCatalog>;
}

impl<'d> DesignHost<'d> for DbElement {
    fn refno(&self) -> RefNo {
        DbElement::refno(self)
    }

    fn noun_name(&self) -> Option<String> {
        self.element_type().ok()
    }

    fn attribute(&self, name: &str) -> Result<Option<DescriptorValue>, DbElementError> {
        DbElement::attribute(self, name)
    }

    fn number(&self, name: &str, env: &dyn ParamEnv) -> Result<AttributeNumber, DbElementError> {
        self.get_number(name, env)
    }

    fn attribute_names(&self) -> Result<Vec<String>, DbElementError> {
        DbElement::attribute_names(self)
    }

    fn has_attribute(&self, name: &str) -> Result<bool, DbElementError> {
        DbElement::has_attribute(self, name)
    }

    fn uda_by_key(&self, key: u32) -> Result<Option<DescriptorValue>, DbElementError> {
        DbElement::uda_by_key(self, key)
    }

    fn reference(&self, name: &str) -> Result<Option<RefNo>, DbElementError> {
        self.get_ref(name)
    }

    fn owner(&self) -> Result<Option<RefNo>, DbElementError> {
        Ok(DbElement::owner(self)?.map(|owner| owner.refno()))
    }

    fn members(&self) -> Result<Vec<RefNo>, DbElementError> {
        self.member_refnos()
    }

    fn host_for(&self, refno: RefNo) -> Option<Box<dyn DesignHost<'d> + 'd>> {
        Some(Box::new(self.db_set().element(refno)))
    }

    fn element_exists(&self, refno: RefNo) -> Result<bool, DbElementError> {
        self.db_set().element(refno).exists()
    }

    fn uda_catalog(&self) -> Option<&UdaCatalog> {
        DbElement::uda_catalog(self)
    }
}

/// One element of a [`SpatialState`] as the design side.
///
/// The state answers attributes by hash and nothing else, so the two things a
/// `DbElement` gets from its template are reconstructed here: the attribute
/// name list comes from the same `*vir.dat` the session was read with, and a
/// stored expression is evaluated out of the explicit stream's negated-hash
/// entry, which is where `DbElement::get_number` finds it too.
#[doc(hidden)]
pub struct StateDesignHost<'s> {
    state: &'s dyn SpatialState,
    refno: RefNo,
    templates: Option<&'s RefCell<TemplateProvider>>,
    uda: Option<&'s UdaCatalog>,
    catalogue: Option<&'s super::catalogue::CatalogueSource>,
}

impl<'s> StateDesignHost<'s> {
    /// `templates` is the provider the state's own records were decoded with:
    /// it is what turns "does this noun declare `ISPE`" into an answer, and
    /// without it [`DesignHost::attribute_names`] is an error rather than an
    /// empty list.
    pub fn new(
        state: &'s dyn SpatialState,
        refno: RefNo,
        templates: Option<&'s RefCell<TemplateProvider>>,
        uda: Option<&'s UdaCatalog>,
    ) -> Self {
        Self {
            state,
            refno,
            templates,
            uda,
            catalogue: None,
        }
    }

    /// Hand cross-database hops (`ISPE`, `LSTU`, `SPRE`, …) to `catalogue`
    /// (`design.md` §DesignHost).
    pub fn with_catalogue(mut self, catalogue: &'s super::catalogue::CatalogueSource) -> Self {
        self.catalogue = Some(catalogue);
        self
    }

    /// The attribute names this element's noun declares, from the template.
    fn template_names(&self) -> Result<Vec<String>, DbElementError> {
        let noun = self
            .state
            .noun(self.refno)
            .ok_or_else(|| DbElementError::Parse {
                refno: self.refno,
                detail: "no such element in this state".into(),
            })?;
        if let Some(templates) = self.templates {
            let mut provider = templates.borrow_mut();
            let template = provider
                .template_for(noun)
                .map_err(|error| DbElementError::Parse {
                    refno: self.refno,
                    detail: format!("load the noun template: {error}"),
                })?
                .ok_or_else(|| DbElementError::Parse {
                    refno: self.refno,
                    detail: format!("no template for noun 0x{noun:08X}"),
                })?;
            return Ok(template
                .attrs
                .iter()
                .map(|attr| attribute_name(attr.hash))
                .collect());
        }
        if let Some(catalogue) = self.catalogue {
            return catalogue
                .design_attr_names(noun)
                .map_err(|detail| DbElementError::Parse {
                    refno: self.refno,
                    detail,
                });
        }
        Err(DbElementError::Parse {
            refno: self.refno,
            detail: "no template provider: the noun's attribute names are unknown".into(),
        })
    }

    fn hash_of(&self, name: &str) -> u32 {
        e3d_attlib::db1_hash(&name.to_ascii_uppercase())
    }

    fn undecodable(&self, name: &str, hash: u32) -> DbElementError {
        DbElementError::Parse {
            refno: self.refno,
            detail: format!("attribute {name} ({hash}) could not be decoded"),
        }
    }

    /// The words of an expression stored under the negated attribute hash, the
    /// way `stored_expression_words` reads them off a parsed record.
    fn expression_words(&self, hash: u32) -> Option<Vec<i32>> {
        self.state.expression_words(self.refno, hash)
    }
}

impl<'d, 's: 'd> DesignHost<'d> for StateDesignHost<'s> {
    fn refno(&self) -> RefNo {
        self.refno
    }

    fn noun_name(&self) -> Option<String> {
        self.state.noun(self.refno).map(noun_name)
    }

    fn attribute(&self, name: &str) -> Result<Option<DescriptorValue>, DbElementError> {
        let hash = self.hash_of(name);
        // A stored formula outranks the slot in the descriptor path too: it
        // comes back as the rendered text, so `ATTRIB DDES`-style readers see
        // the same shape whichever design side they were given.
        if let Some(words) = self.expression_words(hash) {
            if let Some(text) = catalogue_pml::render(&words) {
                return Ok(Some(DescriptorValue::Text(text)));
            }
        }
        self.state
            .attr(self.refno, hash)
            .map_err(|_| self.undecodable(name, hash))
    }

    fn number(&self, name: &str, env: &dyn ParamEnv) -> Result<AttributeNumber, DbElementError> {
        let hash = self.hash_of(name);
        // The explicit body outranks the slot, exactly as `DbElement::get_number`
        // orders it.
        if let Some(words) = self.expression_words(hash) {
            if catalogue_pml::is_program(&words) {
                return Ok(match catalogue_pml::evaluate_words(&words, env) {
                    Some(value) => AttributeNumber::Evaluated {
                        value,
                        form: ExpressionForm::Pml,
                    },
                    None => AttributeNumber::Unresolved {
                        form: ExpressionForm::Pml,
                        // The text `DbElement::get_number` puts here, which is
                        // what `Unevaluable` reports: a UDA key prints by name
                        // when the Dictionary knows it.
                        text: catalogue_pml::render_with_dictionary(&words, self.uda),
                    },
                });
            }
            let tuple: Vec<u32> = words.iter().map(|word| *word as u32).collect();
            if catalogue_expr::decode(&tuple).is_some() {
                return Ok(match catalogue_expr::evaluate_words(&tuple, env) {
                    Some(value) => AttributeNumber::Evaluated {
                        value,
                        form: ExpressionForm::Tuple,
                    },
                    None => AttributeNumber::Unresolved {
                        form: ExpressionForm::Tuple,
                        text: catalogue_expr::render(&tuple),
                    },
                });
            }
        }
        let value = self
            .state
            .attr(self.refno, hash)
            .map_err(|_| self.undecodable(name, hash))?;
        Ok(match value {
            None | Some(DescriptorValue::Unset) => AttributeNumber::Unset,
            Some(DescriptorValue::Real(real)) => AttributeNumber::Stored(real),
            Some(DescriptorValue::Int(int)) => AttributeNumber::Stored(f64::from(int)),
            // An empty word group is this slot's zero, not a miss: the same
            // reading `DbElement::get_number` gives it.
            Some(DescriptorValue::RawWords(words)) if words.is_empty() => {
                AttributeNumber::Stored(0.0)
            }
            Some(DescriptorValue::RawWords(words)) => {
                match catalogue_expr::evaluate_words(&words, env) {
                    Some(value) => AttributeNumber::Evaluated {
                        value,
                        form: ExpressionForm::Tuple,
                    },
                    None => match catalogue_expr::render(&words) {
                        Some(text) => AttributeNumber::Unresolved {
                            form: ExpressionForm::Tuple,
                            text: Some(text),
                        },
                        None => AttributeNumber::NotNumeric,
                    },
                }
            }
            Some(_) => AttributeNumber::NotNumeric,
        })
    }

    fn attribute_names(&self) -> Result<Vec<String>, DbElementError> {
        self.template_names()
    }

    fn has_attribute(&self, name: &str) -> Result<bool, DbElementError> {
        Ok(self
            .template_names()?
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name)))
    }

    fn uda_by_key(&self, key: u32) -> Result<Option<DescriptorValue>, DbElementError> {
        let uda_error = |detail: String| DbElementError::Uda {
            refno: self.refno,
            noun: self.noun_name().unwrap_or_else(|| "?".to_string()),
            key,
            detail,
        };
        let Some(catalog) = self.uda else {
            return Err(uda_error("this state has no UDA dictionary".into()));
        };
        let Some(definition) = catalog.by_key(key) else {
            return Err(uda_error("the dictionary does not declare this key".into()));
        };
        let Some(noun) = self.state.noun(self.refno) else {
            return Err(uda_error("no such element in this state".into()));
        };
        if !definition.applies_to(noun) {
            return Err(uda_error(format!(
                "the definition :{} is not valid for {}",
                definition.name,
                noun_name(noun)
            )));
        }
        // The value sits in the explicit stream under the current key, and
        // under the old key on elements written before the dictionary moved
        // it. Neither is a row any noun template declares, so `state.attr`
        // answers `None` for both: read the stream the way
        // `DbElement::uda_by_key` reads `parsed.explicit_attributes`.
        for key in [definition.key, definition.old_key.unwrap_or(definition.key)] {
            match self.state.explicit_value(self.refno, key) {
                Some(DescriptorValue::Unset) | None => continue,
                Some(value) => return Ok(Some(value)),
            }
        }
        // Nothing persisted: the type-checked Dictionary default answers, which
        // is what `UdaDefinition::value_for` gives `DbElement::uda_by_key`.
        Ok(match definition.resolve_default() {
            UdaDefaultResolution::Value(value) => Some(value),
            UdaDefaultResolution::Unset | UdaDefaultResolution::Invalid { .. } => None,
        })
    }

    fn reference(&self, name: &str) -> Result<Option<RefNo>, DbElementError> {
        let hash = self.hash_of(name);
        let value = self
            .state
            .attr(self.refno, hash)
            .map_err(|_| self.undecodable(name, hash))?;
        Ok(match value {
            Some(DescriptorValue::RefNo(refno)) if refno.is_valid() => Some(refno),
            Some(DescriptorValue::RefNoArray(items)) => items.into_iter().find(RefNo::is_valid),
            _ => None,
        })
    }

    fn owner(&self) -> Result<Option<RefNo>, DbElementError> {
        Ok(self.state.owner(self.refno))
    }

    fn members(&self) -> Result<Vec<RefNo>, DbElementError> {
        Ok(self.state.members(self.refno).unwrap_or_default())
    }

    fn host_for(&self, refno: RefNo) -> Option<Box<dyn DesignHost<'d> + 'd>> {
        if self.state.noun(refno).is_some() {
            return Some(Box::new(StateDesignHost {
                state: self.state,
                refno,
                templates: self.templates,
                uda: self.uda,
                catalogue: self.catalogue,
            }));
        }
        self.catalogue
            .and_then(|catalogue| catalogue.get(refno))
            .map(|element| Box::new(element) as Box<dyn DesignHost<'d> + 'd>)
    }

    /// A state holds one database, the one its own element is in. A refno of
    /// that database it has no record for is dangling; a refno of any other
    /// database gets the answer `CatalogueSource` gives when mounted, or
    /// `DbNotRegistered` otherwise.
    fn element_exists(&self, refno: RefNo) -> Result<bool, DbElementError> {
        if self.state.noun(refno).is_some() {
            return Ok(true);
        }
        if !refno.is_valid() || refno.dbno() == self.refno.dbno() {
            return Ok(false);
        }
        if let Some(catalogue) = self.catalogue {
            return catalogue.element_exists(refno);
        }
        Err(DbElementError::DbNotRegistered { dbno: refno.dbno() })
    }

    fn uda_catalog(&self) -> Option<&UdaCatalog> {
        self.uda
    }
}

/// The noun's short name, or its hex hash when it does not reverse — the same
/// rule `element_type` follows.
pub(crate) fn noun_name(noun_hash: u32) -> String {
    e3d_attlib::db1_dehash(noun_hash).unwrap_or_else(|| format!("0x{noun_hash:08X}"))
}

/// An attribute's name from its hash, the way the descriptor path names rows.
pub(crate) fn attribute_name(hash: u32) -> String {
    e3d_attlib::lookup_system_name(hash)
        .map(String::from)
        .or_else(|| e3d_attlib::db1_dehash(hash))
        .unwrap_or_else(|| format!("0x{hash:08X}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spatial::UndecodableAttr;
    use crate::uda_catalog::UdaDefinition;
    use std::collections::HashMap;

    /// One element, entirely in memory: the shape the adapter has to read is
    /// the state's, and a state is four methods wide.
    ///
    /// `attrs` is what [`SpatialState::attr`] answers — the template's rows —
    /// and `uda` is what [`SpatialState::explicit_value`] answers. They are
    /// kept apart on purpose: a real `ReadState` has no row for a UDA key, and
    /// a fixture that answered one through `attr` would hide that.
    struct One {
        noun: u32,
        owner: Option<RefNo>,
        members: Vec<RefNo>,
        attrs: HashMap<u32, DescriptorValue>,
        uda: HashMap<u32, DescriptorValue>,
    }

    impl SpatialState for One {
        fn noun(&self, _refno: RefNo) -> Option<u32> {
            Some(self.noun)
        }
        fn owner(&self, _refno: RefNo) -> Option<RefNo> {
            self.owner
        }
        fn attr(
            &self,
            _refno: RefNo,
            hash: u32,
        ) -> Result<Option<DescriptorValue>, UndecodableAttr> {
            Ok(self.attrs.get(&hash).cloned())
        }
        fn members(&self, _refno: RefNo) -> Option<Vec<RefNo>> {
            Some(self.members.clone())
        }
        fn expression_words(&self, _refno: RefNo, hash: u32) -> Option<Vec<i32>> {
            match self.attrs.get(&hash.wrapping_neg())? {
                DescriptorValue::IntArray(words) => Some(words.clone()),
                _ => None,
            }
        }
        /// The stored UDA values this element carries, keyed by `UKEY` /
        /// `OLDKEY` — a row `attr` has none for, exactly like the real states.
        fn explicit_value(&self, _refno: RefNo, hash: u32) -> Option<DescriptorValue> {
            self.uda.get(&hash).cloned()
        }
    }

    fn hash(name: &str) -> u32 {
        e3d_attlib::db1_hash(name)
    }

    /// A state that holds the listed elements and no others.
    struct Only(Vec<RefNo>);

    impl SpatialState for Only {
        fn noun(&self, refno: RefNo) -> Option<u32> {
            self.0.contains(&refno).then(|| hash("FTUB"))
        }
        fn owner(&self, _refno: RefNo) -> Option<RefNo> {
            None
        }
        fn attr(
            &self,
            _refno: RefNo,
            _hash: u32,
        ) -> Result<Option<DescriptorValue>, UndecodableAttr> {
            Ok(None)
        }
    }

    /// An element the state has no record for is dangling only when it
    /// belongs to the database the state reads. One in another database is not
    /// there to be asked about: answering "absent" for it would report a
    /// database that was never opened as an element that was deleted.
    #[test]
    fn a_missing_element_is_dangling_only_inside_the_states_own_database() {
        let here = RefNo::new(24_384, 100);
        let sibling = RefNo::new(24_384, 101);
        let gone = RefNo::new(24_384, 102);
        let elsewhere = RefNo::new(20_734, 100);
        assert_eq!(here.dbno(), gone.dbno());
        assert_ne!(here.dbno(), elsewhere.dbno());

        let state = Only(vec![here, sibling]);
        let host = StateDesignHost::new(&state, here, None, None);
        assert!(matches!(host.element_exists(here), Ok(true)));
        assert!(matches!(host.element_exists(sibling), Ok(true)));
        assert!(matches!(host.element_exists(gone), Ok(false)));
        assert!(matches!(
            host.element_exists(elsewhere),
            Err(DbElementError::DbNotRegistered { dbno }) if dbno == elsewhere.dbno()
        ));
        // A null reference names no database: it is simply not an element.
        assert!(matches!(host.element_exists(RefNo::new(0, 0)), Ok(false)));
    }

    /// A number literal as `catalogue_pml` writes it: `101 6 <three words> 0 6`,
    /// where the value is `(first + second/32768) * 2^(third - 15)`.
    fn number(value: i32) -> [i32; 7] {
        [101, 6, value, 0, 15, 0, 6]
    }

    /// `( 10 + 20 )` as a program: length, the program marker, two numbers,
    /// then `OP_ADD`.
    fn ten_plus_twenty() -> Vec<i32> {
        let mut program = vec![0, 1];
        program.extend_from_slice(&number(10));
        program.extend_from_slice(&number(20));
        program.push(802);
        program[0] = program.len() as i32;
        program
    }

    /// A stored expression is evaluated through the same evaluator the
    /// `DbElement` path uses, not read out of the slot.
    #[test]
    fn a_stored_program_is_evaluated_not_read_as_the_slot() {
        let refno = RefNo::new(1, 2);
        let state = One {
            noun: hash("FTUB"),
            owner: None,
            members: Vec::new(),
            attrs: HashMap::from([(
                hash("PXLE").wrapping_neg(),
                DescriptorValue::IntArray(ten_plus_twenty()),
            )]),
            uda: HashMap::new(),
        };
        let host = StateDesignHost::new(&state, refno, None, None);
        let env = crate::record::catalogue_eval::MapParamEnv::new();
        match host.number("PXLE", &env).expect("PXLE is declared") {
            AttributeNumber::Evaluated { value, form } => {
                assert_eq!(form, ExpressionForm::Pml);
                assert_eq!(value, 30.0, "10 + 20");
            }
            other => panic!("expected an evaluated program, got {other:?}"),
        }
        // The value channel sees the rendered formula, as the descriptor path
        // does, rather than the (absent) slot.
        assert!(matches!(
            host.attribute("PXLE"),
            Ok(Some(DescriptorValue::Text(_)))
        ));
    }

    /// A slot that holds a real number stays `Stored`; the adapter must not
    /// route every value through the expression reader.
    #[test]
    fn a_stored_number_is_reported_as_stored() {
        let refno = RefNo::new(1, 3);
        let state = One {
            noun: hash("FTUB"),
            owner: Some(RefNo::new(1, 1)),
            members: vec![RefNo::new(1, 4)],
            attrs: HashMap::from([(hash("HEIG"), DescriptorValue::Real(1500.0))]),
            uda: HashMap::new(),
        };
        let host = StateDesignHost::new(&state, refno, None, None);
        assert_eq!(
            host.number("HEIG", &crate::record::catalogue_eval::MapParamEnv::new())
                .expect("HEIG is declared"),
            AttributeNumber::Stored(1500.0)
        );
        assert_eq!(
            host.owner().expect("the owner reads"),
            Some(RefNo::new(1, 1))
        );
        assert_eq!(
            host.members().expect("the members read"),
            vec![RefNo::new(1, 4)]
        );
        assert_eq!(host.noun_name().as_deref(), Some("FTUB"));
    }

    /// A reference attribute reads as its target; a Nulref reads as none.
    #[test]
    fn a_reference_reads_its_target_and_a_nulref_reads_as_none() {
        let target = RefNo::new(2, 7);
        let refno = RefNo::new(1, 5);
        let state = One {
            noun: hash("FTUB"),
            owner: None,
            members: Vec::new(),
            attrs: HashMap::from([
                (hash("SPRE"), DescriptorValue::RefNo(target)),
                (hash("CREF"), DescriptorValue::RefNo(RefNo::new(0, 0))),
            ]),
            uda: HashMap::new(),
        };
        let host = StateDesignHost::new(&state, refno, None, None);
        assert_eq!(host.reference("SPRE").expect("SPRE reads"), Some(target));
        assert_eq!(host.reference("CREF").expect("CREF reads"), None);
    }

    /// Without a template provider the adapter says so instead of reporting an
    /// empty attribute list, which `iparam` would read as "no `ISPE`".
    #[test]
    fn attribute_names_without_a_template_provider_is_an_error() {
        let state = One {
            noun: hash("FTUB"),
            owner: None,
            members: Vec::new(),
            attrs: HashMap::new(),
            uda: HashMap::new(),
        };
        let host = StateDesignHost::new(&state, RefNo::new(1, 6), None, None);
        assert!(host.attribute_names().is_err());
        assert!(host.has_attribute("ISPE").is_err());
    }

    /// `:HXYsize`'s key in the CADC catalogue's Dictionary (`acp7006`), the
    /// word `/HRTUBE1-BOXI.PXLE` stores.
    const HXYSIZE_KEY: u32 = 0x17EF_4B61;
    const HXYSIZE_OLD_KEY: u32 = 0x2652_AB52;

    fn hxysize_definition() -> UdaDefinition {
        UdaDefinition {
            refno: RefNo::new(15_198, 55),
            owner: RefNo::new(15_198, 0),
            key: HXYSIZE_KEY,
            old_key: Some(HXYSIZE_OLD_KEY),
            element_name: "/UDA/HVAC/HXYsize".into(),
            name: "HXYsize".into(),
            dynamic_name: false,
            is_pseudo: false,
            value_type_hash: e3d_attlib::db1_hash("REALAR"),
            value_type: Some("REALAR".into()),
            length: 2,
            applicable_nouns: vec![hash("FTUB")],
            default_is_defined: false,
            default_type: None,
            default_mode: 0,
            default_text: None,
            default_real: None,
            default_location: None,
            default_attribute: None,
            default_expression: None,
        }
    }

    /// `( :HXYsize[2 ] )`: push 2, then the attribute named by the key with
    /// its subscript off the stack.
    fn hxysize_subscript_two() -> Vec<i32> {
        let mut program = vec![0, 1];
        program.extend_from_slice(&number(2));
        program.extend_from_slice(&[106, 2, HXYSIZE_KEY as i32, -1, -1, 0, 1601, 1701]);
        program[0] = program.len() as i32;
        program
    }

    /// A UDA key is not a row any noun template declares, so `state.attr` has
    /// none for it. The adapter has to read the explicit stream instead —
    /// `state.explicit_value` — the way `DbElement::uda_by_key` reads
    /// `parsed.explicit_attributes`; a read through `attr` answers `None` for
    /// every UDA and leaves the catalogue formula unresolved.
    #[test]
    fn a_uda_key_is_read_from_the_explicit_stream_not_from_the_template_rows() {
        let refno = RefNo::new(1, 7);
        let stored = DescriptorValue::RealArray(vec![675.0, 600.0]);
        let state = One {
            noun: hash("FTUB"),
            owner: None,
            members: Vec::new(),
            attrs: HashMap::new(),
            uda: HashMap::from([(HXYSIZE_KEY, stored.clone())]),
        };
        let catalog = UdaCatalog::from_definitions(vec![hxysize_definition()]);
        let host = StateDesignHost::new(&state, refno, None, Some(&catalog));
        assert_eq!(
            host.uda_by_key(HXYSIZE_KEY).expect("the key is known"),
            Some(stored.clone())
        );
        // `by_key` resolves the `OLDKEY` to the same definition, and the
        // definition reads the value under either key — the same answer
        // `DbElement::uda_by_key` gives (`value_for` tries both).
        assert_eq!(
            host.uda_by_key(HXYSIZE_OLD_KEY).expect("OLDKEY is known"),
            Some(stored)
        );
        // And the template row channel really has nothing for either key, so
        // the assertion above cannot be passing through it.
        assert_eq!(state.attr(refno, HXYSIZE_KEY).unwrap(), None);
        assert_eq!(state.attr(refno, HXYSIZE_OLD_KEY).unwrap(), None);
    }

    /// Nothing persisted: the type-checked Dictionary default answers, which is
    /// what `UdaDefinition::value_for` gives `DbElement::uda_by_key`.
    #[test]
    fn an_unset_uda_falls_back_to_its_dictionary_default() {
        let mut definition = hxysize_definition();
        // `resolve_default` types the default by `UTYP`, exactly as the
        // Dictionary states it: a `REAL` default on a `REAL` definition.
        definition.value_type = Some("REAL".into());
        definition.default_text = Some("0.5".into());
        definition.default_type = Some("REAL".into());
        let catalog = UdaCatalog::from_definitions(vec![definition]);
        let state = One {
            noun: hash("FTUB"),
            owner: None,
            members: Vec::new(),
            attrs: HashMap::new(),
            uda: HashMap::new(),
        };
        let host = StateDesignHost::new(&state, RefNo::new(1, 8), None, Some(&catalog));
        assert_eq!(
            host.uda_by_key(HXYSIZE_KEY).expect("the key is known"),
            Some(DescriptorValue::Real(0.5))
        );
    }

    /// The text an unresolved formula reports is the text `DbElement` puts in
    /// the same field, and `Unevaluable` is that text: a UDA key prints by
    /// name when the Dictionary knows it.
    #[test]
    fn an_unresolved_formula_names_its_uda_the_way_db_element_does() {
        let refno = RefNo::new(1, 9);
        let state = One {
            noun: hash("FTUB"),
            owner: None,
            members: Vec::new(),
            attrs: HashMap::from([(
                hash("PXLE").wrapping_neg(),
                DescriptorValue::IntArray(hxysize_subscript_two()),
            )]),
            uda: HashMap::new(),
        };
        let catalog = UdaCatalog::from_definitions(vec![hxysize_definition()]);
        let env = crate::record::catalogue_eval::MapParamEnv::new();
        let with_dictionary = StateDesignHost::new(&state, refno, None, Some(&catalog));
        assert_eq!(
            with_dictionary
                .number("PXLE", &env)
                .expect("PXLE is declared"),
            AttributeNumber::Unresolved {
                form: ExpressionForm::Pml,
                text: Some("( :HXYsize[2 ] )".into()),
            }
        );
        // Without a Dictionary the same formula prints its key — which is the
        // text `DbElement` gives when its pool carries no Dictionary either.
        let without = StateDesignHost::new(&state, refno, None, None);
        assert_eq!(
            without.number("PXLE", &env).expect("PXLE is declared"),
            AttributeNumber::Unresolved {
                form: ExpressionForm::Pml,
                text: Some(format!("( :0x{HXYSIZE_KEY:08X}[2 ] )")),
            }
        );
    }
}
