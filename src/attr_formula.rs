use crate::record::catalogue_eval::{AttributeNumber, ExpressionForm, ParamEnv};
use crate::record::descriptor::DescriptorValue;
use crate::record::{catalogue_expr, catalogue_pml};
use crate::uda_catalog::{UdaCatalog, UdaDefaultResolution};

pub(crate) fn noun_name(noun_hash: u32) -> String {
    e3d_attlib::db1_dehash(noun_hash).unwrap_or_else(|| format!("0x{noun_hash:08X}"))
}

pub(crate) enum ExplicitBodyShape {
    Program,
    Tuple(Vec<u32>),
    NotAFormula,
}

pub(crate) fn explicit_body_shape(words: &[i32]) -> ExplicitBodyShape {
    if catalogue_pml::is_program(words) {
        return ExplicitBodyShape::Program;
    }
    let tuple: Vec<u32> = words.iter().map(|word| *word as u32).collect();
    if catalogue_expr::decode(&tuple).is_some() {
        return ExplicitBodyShape::Tuple(tuple);
    }
    ExplicitBodyShape::NotAFormula
}

pub(crate) fn evaluate_numeric_attribute(
    explicit_words: Option<&[i32]>,
    slot_value: Option<&DescriptorValue>,
    env: &dyn ParamEnv,
    uda: Option<&UdaCatalog>,
    evaluate_program: fn(&[i32], &dyn ParamEnv) -> Option<f64>,
) -> AttributeNumber {
    if let Some(words) = explicit_words {
        match explicit_body_shape(words) {
            ExplicitBodyShape::Program => {
                return match evaluate_program(words, env) {
                    Some(value) => AttributeNumber::Evaluated {
                        value,
                        form: ExpressionForm::Pml,
                    },
                    None => AttributeNumber::Unresolved {
                        form: ExpressionForm::Pml,
                        text: catalogue_pml::render_with_dictionary(words, uda),
                    },
                };
            }
            ExplicitBodyShape::Tuple(tuple) => {
                return match catalogue_expr::evaluate_words(&tuple, env) {
                    Some(value) => AttributeNumber::Evaluated {
                        value,
                        form: ExpressionForm::Tuple,
                    },
                    None => AttributeNumber::Unresolved {
                        form: ExpressionForm::Tuple,
                        text: catalogue_expr::render(&tuple),
                    },
                };
            }
            ExplicitBodyShape::NotAFormula => {}
        }
    }

    match slot_value {
        None | Some(DescriptorValue::Unset) => AttributeNumber::Unset,
        Some(DescriptorValue::Real(real)) => AttributeNumber::Stored(*real),
        Some(DescriptorValue::Int(int)) => AttributeNumber::Stored(f64::from(*int)),
        Some(DescriptorValue::RawWords(words)) if words.is_empty() => AttributeNumber::Stored(0.0),
        Some(DescriptorValue::RawWords(words)) => match catalogue_expr::evaluate_words(words, env)
        {
            Some(value) => AttributeNumber::Evaluated {
                value,
                form: ExpressionForm::Tuple,
            },
            None => match catalogue_expr::render(words) {
                Some(text) => AttributeNumber::Unresolved {
                    form: ExpressionForm::Tuple,
                    text: Some(text),
                },
                None => AttributeNumber::NotNumeric,
            },
        },
        Some(_) => AttributeNumber::NotNumeric,
    }
}

pub(crate) fn resolve_uda_value(
    catalog: Option<&UdaCatalog>,
    noun_hash: Option<u32>,
    key: u32,
    missing_catalog_detail: &str,
    fallback_noun: impl FnOnce() -> String,
    mut lookup_explicit: impl FnMut(u32) -> Option<DescriptorValue>,
) -> Result<Option<DescriptorValue>, (String, String)> {
    let Some(catalog) = catalog else {
        return Err((fallback_noun(), missing_catalog_detail.to_string()));
    };
    let Some(noun_hash) = noun_hash else {
        return Err((fallback_noun(), "no such element in this state".to_string()));
    };
    let noun = noun_name(noun_hash);
    let Some(definition) = catalog.by_key(key) else {
        return Err((
            noun,
            "字典里没有这个键（UKEY / OLDKEY 都对不上）——挂的字典不含这个键所属的那本，或键更早就被换过"
                .to_string(),
        ));
    };
    if !definition.applies_to(noun_hash) {
        return Err((
            noun.clone(),
            format!("字典定义 :{} 对 {noun} 无效（ELEL 不含它）", definition.name),
        ));
    }
    if let Some(value) = lookup_explicit(definition.key).or_else(|| {
        definition
            .old_key
            .and_then(&mut lookup_explicit)
    }) {
        return Ok(match value {
            DescriptorValue::Unset => None,
            other => Some(other),
        });
    }
    Ok(match definition.resolve_default() {
        UdaDefaultResolution::Value(value) => Some(value),
        UdaDefaultResolution::Unset | UdaDefaultResolution::Invalid { .. } => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::catalogue_eval::MapParamEnv;

    #[test]
    fn a_design_rule_body_falls_through_to_the_slot_value() {
        let rule = [0, 2, 10, 1, 106, 2, 897510, 1, 1, 712463, 1601, 1701];
        let env = MapParamEnv::default();
        let slot = DescriptorValue::Real(180.0);
        let result = evaluate_numeric_attribute(
            Some(&rule),
            Some(&slot),
            &env,
            None,
            catalogue_pml::evaluate_words,
        );
        assert_eq!(result, AttributeNumber::Stored(180.0));
    }

    #[test]
    fn empty_raw_words_slot_evaluates_to_stored_zero() {
        let env = MapParamEnv::default();
        let slot = DescriptorValue::RawWords(Vec::new());
        let result = evaluate_numeric_attribute(
            None,
            Some(&slot),
            &env,
            None,
            catalogue_pml::evaluate_words,
        );
        assert_eq!(result, AttributeNumber::Stored(0.0));
    }
}
