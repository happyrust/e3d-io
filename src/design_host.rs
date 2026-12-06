use crate::db_element::DbElementError;
use crate::record::catalogue_eval::{AttributeNumber, ParamEnv};
use crate::record::descriptor::DescriptorValue;
use crate::refno::RefNo;
use crate::uda_catalog::UdaCatalog;

/// The design-side element, as the catalogue evaluator asks about it.
#[doc(hidden)]
pub trait DesignHost<'d> {
    fn refno(&self) -> RefNo;
    fn noun_name(&self) -> Option<String>;
    fn attribute(&self, name: &str) -> Result<Option<DescriptorValue>, DbElementError>;
    fn number(&self, name: &str, env: &dyn ParamEnv) -> Result<AttributeNumber, DbElementError>;
    fn number_full(&self, name: &str, env: &dyn ParamEnv) -> Result<AttributeNumber, DbElementError> {
        self.number(name, env)
    }
    fn attribute_names(&self) -> Result<Vec<String>, DbElementError>;
    fn has_attribute(&self, name: &str) -> Result<bool, DbElementError>;
    fn uda_by_key(&self, key: u32) -> Result<Option<DescriptorValue>, DbElementError>;
    fn reference(&self, name: &str) -> Result<Option<RefNo>, DbElementError>;
    fn owner(&self) -> Result<Option<RefNo>, DbElementError>;
    fn members(&self) -> Result<Vec<RefNo>, DbElementError>;
    fn host_for(&self, refno: RefNo) -> Option<Box<dyn DesignHost<'d> + 'd>>;
    fn element_exists(&self, refno: RefNo) -> Result<bool, DbElementError>;
    fn uda_catalog(&self) -> Option<&UdaCatalog>;

    fn indexed_number(&self, name: &str, slot: usize) -> Option<f64> {
        match self.attribute(name) {
            Ok(Some(DescriptorValue::RealArray(items))) => items.get(slot).copied(),
            Ok(Some(DescriptorValue::IntArray(items))) => items.get(slot).map(|v| f64::from(*v)),
            _ => None,
        }
    }

    fn param_array_at(
        &self,
        name: &str,
        slot: usize,
        allow_int_array: bool,
    ) -> Result<Option<f64>, DbElementError> {
        match self.attribute(name)? {
            None => Ok(None),
            Some(DescriptorValue::RealArray(items)) => {
                Ok(Some(items.get(slot).copied().unwrap_or(0.0)))
            }
            Some(DescriptorValue::IntArray(items)) if allow_int_array => {
                Ok(Some(items.get(slot).map_or(0.0, |v| f64::from(*v))))
            }
            Some(_) => Err(DbElementError::Parse {
                refno: self.refno(),
                detail: format!("{name} 不是有效参数数组"),
            }),
        }
    }

    fn indexed_u32(&self, name: &str, slot: usize) -> Option<u32> {
        match self.attribute(name) {
            Ok(Some(DescriptorValue::RawWords(words) | DescriptorValue::WordArray(words))) => {
                words.get(slot).copied()
            }
            Ok(Some(DescriptorValue::IntArray(words))) => words.get(slot).map(|w| *w as u32),
            Ok(Some(DescriptorValue::Word { raw, .. })) if slot == 0 => Some(raw),
            _ => None,
        }
    }

    fn stored_real_fast(&self, name: &str) -> Result<Option<f64>, DbElementError> {
        match self.attribute(name) {
            Ok(Some(DescriptorValue::Real(value))) => Ok(Some(value)),
            Ok(Some(DescriptorValue::Int(value))) => Ok(Some(f64::from(value))),
            Ok(_) | Err(DbElementError::UnknownAttribute { .. }) => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn whole_number_fast(&self, name: &str) -> Option<i32> {
        match self.attribute(name) {
            Ok(Some(DescriptorValue::Int(value))) => Some(value),
            Ok(Some(DescriptorValue::Word { raw, .. })) => i32::try_from(raw).ok(),
            _ => None,
        }
    }

    fn word_or_text_fast(&self, name: &str) -> Option<String> {
        match self.attribute(name) {
            Ok(Some(DescriptorValue::Word {
                text: Some(value), ..
            })) => Some(value),
            Ok(Some(DescriptorValue::Text(value))) => Some(value),
            _ => None,
        }
    }
}
