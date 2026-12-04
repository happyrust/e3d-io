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
}
