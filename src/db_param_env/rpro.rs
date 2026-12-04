use crate::design_host::DesignHost;
use crate::record::catalogue_eval::{AttributeNumber, ParamEnv};

use super::{whole_number, word_or_text, DesignHostParamEnv};

mod purpose {
    pub const CATALOGUE_PARAM: &str = "DATA";
    pub const DESIGN_PARAM: &str = "DESP";
    pub const DESIGN_ATTRIBUTE: &str = "ATTR";
    pub const EXPRESSION: &str = "EXPR";
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum RowFormula {
    Absent,
    Value(f64),
    Failed,
}

pub(super) fn design_property_value(
    stated: RowFormula,
    source: impl FnOnce() -> Option<f64>,
    default: impl FnOnce() -> Option<f64>,
) -> Option<f64> {
    match stated {
        RowFormula::Value(value) => Some(value),
        RowFormula::Failed => default(),
        RowFormula::Absent => source().or_else(default),
    }
}

fn design_table_row<'d>(
    catalogue: &(dyn DesignHost<'d> + 'd),
    key: &str,
) -> Option<Box<dyn DesignHost<'d> + 'd>> {
    for name in ["PTDTRE", "DTRE"] {
        let Some(table_ref) = catalogue.reference(name).ok().flatten() else {
            continue;
        };
        let Some(table) = catalogue.host_for(table_ref) else {
            continue;
        };
        let Ok(rows) = table.members() else {
            continue;
        };
        for row_ref in rows {
            let Some(row) = table.host_for(row_ref) else {
                continue;
            };
            if word_or_text(row.as_ref(), "DKEY").as_deref() == Some(key) {
                return Some(row);
            }
        }
    }
    None
}

impl<'d> DesignHostParamEnv<'d> {
    pub(super) fn design_property(&self, key: &str) -> Option<f64> {
        self.nested(|| {
            let catalogue = self.catalogue.as_deref()?;
            let row = design_table_row(catalogue, key)?;
            self.design_property_row(row.as_ref(), key)
        })
    }

    pub(super) fn design_property_ptype_is_distance(&self, key: &str) -> bool {
        let Some(catalogue) = self.catalogue.as_deref() else {
            return false;
        };
        let Some(row) = design_table_row(catalogue, key) else {
            return false;
        };
        word_or_text(row.as_ref(), "PTYP").as_deref() == Some("DIST")
    }

    fn design_property_row(&self, row: &(dyn DesignHost<'d> + 'd), key: &str) -> Option<f64> {
        design_property_value(
            self.row_formula(row, "PPRO"),
            || self.design_property_source(row, key),
            || self.row_default(row),
        )
    }

    fn design_property_source(&self, row: &(dyn DesignHost<'d> + 'd), key: &str) -> Option<f64> {
        match word_or_text(row, "PURP")?.as_str() {
            purpose::CATALOGUE_PARAM => self.param(whole_number(row, "NUMB")?),
            purpose::DESIGN_PARAM => self.design_parameter(whole_number(row, "NUMB")?),
            purpose::DESIGN_ATTRIBUTE => {
                let design = self.design.as_deref()?;
                self.nested(|| match design.number(key, self) {
                    Ok(number) => number.value(),
                    Err(_) => None,
                })
            }
            purpose::EXPRESSION => self.ftub_true_length(key),
            _ => None,
        }
    }

    fn row_formula(&self, row: &(dyn DesignHost<'d> + 'd), name: &str) -> RowFormula {
        self.nested(|| {
            Some(match row.number_full(name, self) {
                Ok(AttributeNumber::Stored(value) | AttributeNumber::Evaluated { value, .. }) => {
                    RowFormula::Value(value)
                }
                Ok(AttributeNumber::Unresolved { .. }) => RowFormula::Failed,
                Ok(AttributeNumber::Unset | AttributeNumber::NotNumeric) | Err(_) => {
                    RowFormula::Absent
                }
            })
        })
        .unwrap_or(RowFormula::Failed)
    }

    fn row_default(&self, row: &(dyn DesignHost<'d> + 'd)) -> Option<f64> {
        match self.row_formula(row, "DPRO") {
            RowFormula::Value(value) => Some(value),
            RowFormula::Absent | RowFormula::Failed => None,
        }
    }

    fn ftub_true_length(&self, key: &str) -> Option<f64> {
        if key != "TLEN" {
            return None;
        }
        let design = self.design.as_ref()?;
        if design.noun_name().as_deref() != Some("FTUB") {
            return None;
        }
        self.nested(|| match design.number("HEIG", self) {
            Ok(number) => number.value(),
            Err(_) => None,
        })
    }
}
