//! 活元素背书的 [`ParamEnv`]：目录表达式求值时，`PARAM n` 与 `ATTRIB …` 到底问谁。
//!
//! [`crate::record::catalogue_eval`] 定了 trait 与测试用的 `MapParamEnv`，
//! 注释里也写着「真实生成路径要在活元素上实现 ParamEnv」——这里就是那一个。
//! 镜像 core.dll `catdblib/GATINS`（0x51b2e1e）：`GATINS(instance)` 钉住实例，
//! 之后 `GATPAR(n)`（`exppdms`，0x51b228f）与 `EXEV*`（`exprlib`）都对着它问。
//!
//! ## 实例是两个元素，不是一个
//!
//! 这一条是量出来的，不是设计出来的。拿 ams8000 全库 2612 个路由构件走目录链
//! （`SPRE → SPCO.CATR → SCOM.PTRE → PTSE`），数表达式里出现的名字各自在哪个
//! 元素身上有值：
//!
//! | 名字 | 设计构件 | 目录件 |
//! |---|---:|---:|
//! | `ANGL` | **166** | 0 |
//! | `RADI` | **152** | 0 |
//! | `DESP` | **162** | 0 |
//! | `PARA` | 0 | **214** |
//!
//! 两边不相交，活 E3D 的 noun 导出（`noun_layout.json`，1933 个 noun）也印证：
//! `PARA` 只声明在 `SPRFILE / PRIM / SCOMPONENT / JOINT / WDETAIL / SFITTING`
//! 六个目录 noun 上，`ANGL` / `RADI` / `DESP` 只声明在设计 noun 上。所以求值
//! 环境是「设计构件 + 目录件」这一对，缺一边就有一类名字答不上。
//!
//! ## `PARAM n` 是目录件的 `PARA[n]`，不是设计构件的 `DESP[n]`
//!
//! `GATPAR` 的说法是「实例的第 n 个设计参数」，字面读像 `DESP`。**实测把这个
//! 读法否掉了**：`PTAX.PBOR` 全库 115 处存的就是 `PARAM 1`，而 FTUB
//! `24384/24774` 的 `DESP = [0, 0, 1]`——按 `DESP[1]` 读出的通径是 0；它指向的
//! `SCOM /ACP1000-TFVL-50` 的 `PARA = [50, 30, 3000, 1.5, …]`，按 `PARA[1]`
//! 读出的是 50，与元件名里的 50 mm 对得上。取 `PARA`。
//!
//! 但元组操作数**自己带波段**：Core3D `pplib/DECARG`（0x103C12B8）把 1..50 交给
//! `PARA`、51..100 减 50 交给 `DESP`、101..200 减 100 交给 `IPAR`（再往上是
//! `APAR`/`ADES`/`OPAR`/`ODES`，见 [`crate::record::catalogue_expr::ParamArray`]）。
//! 所以 HVAC 目录 `/RFJFD-BODY.PXLE = [40, 1, 52, 0]` 是 `DESP 2`，问的是设计构件
//! ——ams7997 的 129 只 DAMP、43 只 MESH 此前全按 `PARAM 52` 去问一格长的 `PARA`，
//! 体箱整只丢掉。两条读法互不矛盾：`PARAM n` 仍是 `PARA[n]`，只是 52 不是 `PARAM`。

mod gtoref;
mod ispe;
mod pod;
mod rpro;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::db_element::{DbElement, DbElementError};
use crate::design_host::DesignHost;
use crate::record::catalogue_eval::{
    AttribRef, AttributeNumber, DirectionAngleSource, ParamArray, ParamEnv, ParameterLookup,
};
use crate::record::descriptor::DescriptorValue;

pub use pod::{
    PipeOutsideDiameterAnswer, PipeOutsideDiameterBreak, PipeOutsideDiameterMiss,
    PipeOutsideDiameterStandIn, PipeOutsideDiameterTrace,
};

/// 属性求值的递归深度上限。
pub(super) const MAX_DEPTH: u32 = 8;
pub(super) const DESIGN_PROPERTY: &str = "RPRO";
pub(super) const NUMERIC_DESIGN_PARAMS: &str = "DDES";
pub(super) const CATALOGUE_PARAMS: &str = "CPAR";
pub(super) const CATALOGUE_PARAM_ARRAY: &str = "PARA";
pub(super) const OWNER_PARAMS: &str = "OPAR";
pub(super) const OWNER_DESIGN_PARAMS: &str = "ODES";
pub(super) const ATTACHED_PARAMS: &str = "APAR";
pub(super) const ATTACHED_DESIGN_PARAMS: &str = "ADES";
pub(super) const PIPE_OUTSIDE_DIAMETER: &str = "POD";
pub(super) const SUPPORT_ANCILLARY: &str = "ANCI";
pub(super) const LEAVE_POINT: &str = "LEAV";
pub(super) const POINT_SET_REFERENCE: &str = "PTRE";
pub(super) const POINT_NUMBER: &str = "NUMB";
pub(super) const POINT_BORE: &str = "PBOR";
pub(super) const PANEL_LOOP_HEIGHT: &str = "LOHE";
pub(super) const PANEL_HARD_NOUNS: [&str; 4] = ["PANE", "FLOOR", "GWALL", "SCREED"];
pub(super) const PANEL_LOOP: &str = "PLOO";
pub(super) const COMPONENT_REFERENCE: &str = "COMPRE";
pub(super) const MAX_PIPE_OUTSIDE_DIAMETER: f64 = 10_000.0;
pub(super) const MAX_OWNER_CLIMB: usize = 16;
pub(super) const MAX_COMPONENT_HOPS: usize = 8;
pub(super) const DESIGN_PARAM_UNITS: &str = "UNIPAR";
pub(super) const WORD_TYPE: u32 = 623_723;
pub(super) const DIST_TYPE: u32 = 939_199;
pub(super) const NONE_TYPE: u32 = 640_481;
pub(super) const DESIGN_RADIUS: i32 = 3;
pub(super) const DESIGN_ANGLE: i32 = 4;
pub(super) const DESIGN_HEIGHT: i32 = 5;
pub(super) const SELECTION_RANGE_TOLERANCE: f64 = 0.001;
pub(super) const MAX_SELECTION_DEPTH: usize = 32;

/// 一个被实例化的构件：设计侧元素 + 它选中的目录件。
pub struct DesignHostParamEnv<'d> {
    pub(super) design: Option<Box<dyn DesignHost<'d> + 'd>>,
    pub(super) catalogue: Option<Rc<dyn DesignHost<'d> + 'd>>,
    pub(super) insulation: bool,
    pub(super) derived: Vec<(&'static str, f64)>,
    pub(super) host_section: Option<Rc<dyn DesignHost<'d> + 'd>>,
    pub(super) depth: Cell<u32>,
    pub(super) outside_diameter_miss: RefCell<Option<PipeOutsideDiameterMiss>>,
}

/// 设计侧是 `DbElement` 的 [`DesignHostParamEnv`]：0.5.0 发布的那个类型，名字也是它发布的那个。
/// 三个公开构造函数造出来的都是它。
///
/// 是别名而不是结构体本身：结构体带着设计侧宿主的生命周期（写侧的状态宿主是借来的），而下游把这个
/// 环境写在结构体字段和返回类型里，类型一旦带参数，那些写法都得改。
/// `tests/param_env_source_compat.rs` 钉着那几种写法。
pub type DbElementParamEnv = DesignHostParamEnv<'static>;

impl std::fmt::Debug for DesignHostParamEnv<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DbElementParamEnv")
            .field("design", &self.design.as_ref().map(|design| design.refno()))
            .field(
                "catalogue",
                &self.catalogue.as_ref().map(|catalogue| catalogue.refno()),
            )
            .field(
                "host_section",
                &self.host_section.as_ref().map(|host| host.refno()),
            )
            .finish()
    }
}

impl<'d> DesignHostParamEnv<'d> {
    /// 设计构件 + 目录件。
    pub fn new(design: Option<DbElement>, catalogue: Option<DbElement>) -> Self {
        Self::with_hosts(
            design.map(|element| Box::new(element) as Box<dyn DesignHost<'d> + 'd>),
            catalogue.map(|element| Rc::new(element) as Rc<dyn DesignHost<'d> + 'd>),
        )
    }

    /// 设计侧换成任意 [`DesignHost`]：写侧的本批结束状态与读侧的会话都从这条进来。
    #[doc(hidden)]
    pub fn with_design_host(
        design: Option<Box<dyn DesignHost<'d> + 'd>>,
        catalogue: Option<DbElement>,
    ) -> Self {
        Self::with_hosts(
            design,
            catalogue.map(|element| Rc::new(element) as Rc<dyn DesignHost<'d> + 'd>),
        )
    }

    /// 设计侧与目录侧均通过 [`DesignHost`] 注入，支持纯内存构造与测试。
    #[doc(hidden)]
    pub fn with_hosts(
        design: Option<Box<dyn DesignHost<'d> + 'd>>,
        catalogue: Option<Rc<dyn DesignHost<'d> + 'd>>,
    ) -> Self {
        Self {
            design,
            catalogue,
            insulation: true,
            derived: Vec::new(),
            host_section: None,
            depth: Cell::new(0),
            outside_diameter_miss: RefCell::new(None),
        }
    }

    /// Evaluate a narrow, uninsulated model: every positive `IPARAM n` is 0.
    pub fn without_insulation(mut self) -> Self {
        self.insulation = false;
        self
    }

    /// 一条由调用方现算的伪属性：`ATTRIB <name>`（不带下标、限定词、属主链）答这个值。
    pub fn with_derived(mut self, name: &'static str, value: f64) -> Self {
        self.derived.push((name, value));
        self
    }

    /// 给宿主开孔时，`OPAR` / `ODES` 按 GTOREF 表爬不到属主截面，就改问被切的这只宿主。
    pub fn with_host_section(mut self, host: DbElement) -> Self {
        self.host_section = Some(Rc::new(host));
        self
    }

    /// 给宿主开孔时通过 [`DesignHost`] 注入被切的宿主截面。
    #[doc(hidden)]
    pub fn with_host_section_host(mut self, host: Rc<dyn DesignHost<'d> + 'd>) -> Self {
        self.host_section = Some(host);
        self
    }

    /// 只有设计构件的环境。`PARAM n` 与 `ATTRIB PARA[i]` 会答不上。
    pub fn design_only(design: DbElement) -> Self {
        Self::new(Some(design), None)
    }

    /// 只有目录件的环境。`ATTRIB ANGL` 这类设计侧的名字会答不上。
    pub fn catalogue_only(catalogue: DbElement) -> Self {
        Self::new(None, Some(catalogue))
    }

    /// Evaluate one catalogue design property (`ATTRIB RPRO <key>`).
    pub fn rpro(&self, key: &str) -> Option<f64> {
        self.design_property(key)
    }

    /// 查名字的顺序：先设计构件，再目录件。
    pub(super) fn hosts(&self) -> impl Iterator<Item = &(dyn DesignHost<'d> + 'd)> {
        self.design
            .as_deref()
            .into_iter()
            .chain(self.catalogue.as_deref())
    }

    /// 在深度预算内跑一段求值，超预算就当答不上。
    pub(super) fn nested<T>(&self, run: impl FnOnce() -> Option<T>) -> Option<T> {
        if self.depth.get() >= MAX_DEPTH {
            return None;
        }
        self.depth.set(self.depth.get() + 1);
        let out = run();
        self.depth.set(self.depth.get() - 1);
        out
    }

    /// 一个名字在宿主上读成数，含它自己可能带的公式。
    pub(super) fn number(&self, name: &str) -> Option<f64> {
        self.nested(|| {
            for host in self.hosts() {
                match host.number(name, self) {
                    Ok(AttributeNumber::Stored(value)) => return Some(value),
                    Ok(AttributeNumber::Evaluated { value, .. }) => return Some(value),
                    _ => continue,
                }
            }
            None
        })
    }

    pub(super) fn design_parameter(&self, index: i32) -> Option<f64> {
        self.stored_design_parameter(index)
    }

    pub(super) fn stored_design_parameter(&self, index: i32) -> Option<f64> {
        let slot = usize::try_from(index).ok()?.checked_sub(1)?;
        match self
            .design
            .as_ref()?
            .attribute(ParamArray::Desp.attribute())
        {
            Ok(Some(DescriptorValue::RealArray(items))) => items.get(slot).copied(),
            Ok(Some(DescriptorValue::IntArray(items))) => {
                items.get(slot).map(|value| f64::from(*value))
            }
            _ => None,
        }
    }

    pub(super) fn numeric_design_parameter(&self, index: i32) -> Option<f64> {
        let value = self.design_parameter(index)?;
        let slot = usize::try_from(index).ok()?.checked_sub(1)?;
        let unit = match self.design.as_ref()?.attribute(DESIGN_PARAM_UNITS) {
            Ok(Some(DescriptorValue::RawWords(words) | DescriptorValue::WordArray(words))) => {
                words.get(slot).copied().unwrap_or(NONE_TYPE)
            }
            Ok(Some(DescriptorValue::IntArray(words))) => words
                .get(slot)
                .map(|word| *word as u32)
                .unwrap_or(NONE_TYPE),
            _ => NONE_TYPE,
        };
        let numeric = unit != WORD_TYPE && (unit == DIST_TYPE || unit == NONE_TYPE);
        Some(if numeric { value } else { 0.0 })
    }

    pub(super) fn indexed(&self, name: &str, index: i32) -> Option<f64> {
        let index = usize::try_from(index).ok()?.checked_sub(1)?;
        for host in self.hosts() {
            match host.attribute(name) {
                Ok(Some(DescriptorValue::RealArray(items))) => {
                    if let Some(value) = items.get(index) {
                        return Some(*value);
                    }
                }
                Ok(Some(DescriptorValue::IntArray(items))) => {
                    if let Some(value) = items.get(index) {
                        return Some(f64::from(*value));
                    }
                }
                _ => continue,
            }
        }
        None
    }

    fn design_param_unit_is_distance(&self, index: usize) -> bool {
        let Some(slot) = index.checked_sub(1) else {
            return false;
        };
        let Some(design) = self.design.as_ref() else {
            return false;
        };
        match design.attribute(DESIGN_PARAM_UNITS) {
            Ok(Some(DescriptorValue::RawWords(words) | DescriptorValue::WordArray(words))) => {
                words.get(slot).copied() == Some(DIST_TYPE)
            }
            Ok(Some(DescriptorValue::IntArray(words))) => {
                words.get(slot).map(|word| *word as u32) == Some(DIST_TYPE)
            }
            Ok(Some(DescriptorValue::Word { raw, .. })) => slot == 0 && raw == DIST_TYPE,
            _ => false,
        }
    }

    fn through_reference(&self, reference: &str, name: &str) -> Option<f64> {
        self.nested(|| {
            for host in self.hosts() {
                let Ok(Some(target)) = host.reference(reference) else {
                    continue;
                };
                let Some(next) = host.host_for(target) else {
                    continue;
                };
                let env = DesignHostParamEnv::with_hosts(Some(next), self.catalogue.clone());
                match env.design.as_deref()?.number(name, &env) {
                    Ok(AttributeNumber::Stored(value)) => return Some(value),
                    Ok(AttributeNumber::Evaluated { value, .. }) => return Some(value),
                    _ => continue,
                }
            }
            None
        })
    }
}

impl ParamEnv for DesignHostParamEnv<'_> {
    fn param(&self, n: i32) -> Option<f64> {
        let index = usize::try_from(n).ok()?.checked_sub(1)?;
        let catalogue = self.catalogue.as_ref()?;
        match catalogue.attribute("PARA") {
            Ok(Some(DescriptorValue::RealArray(items))) => {
                Some(items.get(index).copied().unwrap_or(0.0))
            }
            _ => None,
        }
    }

    fn parameter(&self, array: ParamArray, n: i32) -> Option<f64> {
        match array {
            ParamArray::Para => self.param(n),
            ParamArray::Desp => {
                self.design.as_ref()?;
                Some(self.stored_design_parameter(n).unwrap_or(0.0))
            }
            ParamArray::IPar => self.iparam(n),
            ParamArray::APar | ParamArray::ADes | ParamArray::OPar | ParamArray::ODes => {
                let index = usize::try_from(n).ok()?.checked_sub(1)?;
                let items = self.related_parameters(array)?;
                Some(items.get(index).copied().unwrap_or(0.0))
            }
        }
    }

    fn iparam(&self, n: i32) -> Option<f64> {
        if n <= 0 {
            return None;
        }
        if !self.insulation {
            return Some(0.0);
        }
        let design = self.design.as_deref()?;
        let has_ispe = design
            .attribute_names()
            .ok()?
            .iter()
            .any(|name| name == "ISPE");
        if !has_ispe {
            return Some(0.0);
        }
        let spec = match design.reference("ISPE") {
            Ok(None) => return Some(0.0),
            Ok(Some(spec)) => design.host_for(spec)?,
            Err(_) => return None,
        };
        let component = match self.selected_insulation_component(spec.as_ref()) {
            Ok(Some(component)) => component,
            Ok(None) => return Some(0.0),
            Err(_) => return None,
        };
        let index = usize::try_from(n).ok()?.checked_sub(1)?;
        match component.attribute("PARA") {
            Ok(Some(DescriptorValue::RealArray(items))) => {
                Some(items.get(index).copied().unwrap_or(0.0))
            }
            Ok(Some(DescriptorValue::IntArray(items))) => {
                Some(items.get(index).map_or(0.0, |value| f64::from(*value)))
            }
            Ok(None) => Some(0.0),
            Ok(Some(_)) | Err(_) => None,
        }
    }

    fn design_dimension(&self, id: i32) -> Option<f64> {
        match id {
            DESIGN_RADIUS => self.number("RADI"),
            DESIGN_ANGLE => self.number("ANGL"),
            DESIGN_HEIGHT => self.number("HEIG"),
            _ => None,
        }
    }

    fn attribute_number(&self, attribute: &AttribRef<'_>) -> Option<f64> {
        if !attribute.owner_chain.is_empty() {
            return None;
        }
        match (attribute.subscript, attribute.qualifier) {
            (Some(_), Some(_)) => None,
            (Some(subscript), None) => {
                let index = match subscript.fract() == 0.0 {
                    true => subscript as i32,
                    false => return None,
                };
                if attribute.name == "IPAR" {
                    self.iparam(index)
                } else if attribute.name == ParamArray::Desp.attribute() {
                    self.design_parameter(index)
                } else if attribute.name == NUMERIC_DESIGN_PARAMS {
                    self.numeric_design_parameter(index)
                } else if attribute.name == CATALOGUE_PARAMS {
                    self.indexed(CATALOGUE_PARAM_ARRAY, index)
                } else if let Some(array) = related_array(attribute.name) {
                    let slot = usize::try_from(index).ok()?.checked_sub(1)?;
                    self.related_parameters(array)?.get(slot).copied()
                } else {
                    self.indexed(attribute.name, index)
                }
            }
            (None, Some(qualifier)) => match attribute.name {
                DESIGN_PROPERTY => self.design_property(qualifier),
                reference => self.through_reference(reference, qualifier),
            },
            (None, None) if attribute.name == PIPE_OUTSIDE_DIAMETER => {
                Some(self.outside_diameter_answer())
            }
            (None, None) if attribute.name == PANEL_LOOP_HEIGHT => self.panel_loop_height(),
            (None, None) => self
                .derived
                .iter()
                .find(|(name, _)| *name == attribute.name)
                .map(|(_, value)| *value)
                .or_else(|| self.number(attribute.name)),
        }
    }

    fn uda_number(&self, key: u32, subscript: Option<f64>) -> Option<f64> {
        for host in self.hosts() {
            match host.uda_by_key(key) {
                Ok(Some(value)) => return uda_value_number(&value, subscript),
                Ok(None) => return same_name_uda_number(host, key, subscript),
                Err(_) => continue,
            }
        }
        None
    }

    fn lookup_parameter_attribute(&self, attribute: &AttribRef<'_>) -> ParameterLookup {
        if attribute.owner_chain.is_empty() && attribute.qualifier.is_none() {
            if let (Some(subscript), Some(array)) =
                (attribute.subscript, related_array(attribute.name))
            {
                if subscript.fract() == 0.0 {
                    return match self.related_parameters(array) {
                        Some(values) => usize::try_from(subscript as i32)
                            .ok()
                            .and_then(|index| index.checked_sub(1))
                            .and_then(|slot| values.get(slot).copied())
                            .map_or(ParameterLookup::OutOfRange, ParameterLookup::Value),
                        None => {
                            let missing_fitt_owner_array = (attribute.name == "ODES"
                                || attribute.name == "OPAR")
                                && self
                                    .design
                                    .as_deref()
                                    .and_then(|design| design.noun_name())
                                    .as_deref()
                                    == Some("FITT");
                            if missing_fitt_owner_array {
                                ParameterLookup::NoArray
                            } else {
                                ParameterLookup::OutOfRange
                            }
                        }
                    };
                }
            }
            if (attribute.name == "DESP" || attribute.name == "DDES") && self.design.is_none() {
                return ParameterLookup::NoArray;
            }
            if (attribute.name == "PARA" || attribute.name == "CPAR")
                && self.catalogue.is_none()
                && self.design.is_none()
            {
                return ParameterLookup::NoArray;
            }
        }
        match self.attribute_number(attribute) {
            Some(value) => ParameterLookup::Value(value),
            None if crate::record::catalogue_pml::is_parameter_array(attribute.name) => {
                ParameterLookup::OutOfRange
            }
            None => ParameterLookup::Missing,
        }
    }

    fn rejects_direction_angle_source(&self, source: DirectionAngleSource<'_>) -> bool {
        match source {
            DirectionAngleSource::DesignProperty(key) => {
                let fitting = self
                    .design
                    .as_deref()
                    .and_then(|design| design.noun_name())
                    .is_some_and(|noun| noun == "FITT" || noun == "FIXING");
                fitting && self.design_property_ptype_is_distance(key)
            }
            DirectionAngleSource::DesignParam(index) => self.design_param_unit_is_distance(index),
        }
    }
}

impl DbElement {
    pub fn catalogue_property_number(&self, name: &str) -> Result<AttributeNumber, DbElementError> {
        let env = DbElementParamEnv::catalogue_only(self.clone());
        if self.has_attribute(name)? {
            return self.get_number(name, &env);
        }
        if self.has_attribute("CMPR")? {
            if let Some(property) = self.get_element("CMPR")? {
                return property.get_number(name, &env);
            }
        }
        self.get_number(name, &env)
    }
}

pub(super) fn readable_noun(element: &(dyn DesignHost<'_> + '_)) -> Result<String, DbElementError> {
    element.noun_name().ok_or_else(|| DbElementError::Parse {
        refno: element.refno(),
        detail: "noun 读不出".to_string(),
    })
}

pub(super) fn word_or_text(element: &(dyn DesignHost<'_> + '_), name: &str) -> Option<String> {
    match element.attribute(name) {
        Ok(Some(DescriptorValue::Word {
            text: Some(value), ..
        })) => Some(value),
        Ok(Some(DescriptorValue::Text(value))) => Some(value),
        _ => None,
    }
}

pub(super) fn stored_real(
    element: &(dyn DesignHost<'_> + '_),
    name: &str,
) -> Result<Option<f64>, DbElementError> {
    Ok(match element.attribute(name)? {
        Some(DescriptorValue::Real(value)) => Some(value),
        Some(DescriptorValue::Int(value)) => Some(f64::from(value)),
        _ => None,
    })
}

pub(super) fn selection_range_contains(minimum: f64, maximum: f64, answer: f64) -> bool {
    answer >= minimum - SELECTION_RANGE_TOLERANCE && answer <= maximum + SELECTION_RANGE_TOLERANCE
}

pub(super) fn whole_number(element: &(dyn DesignHost<'_> + '_), name: &str) -> Option<i32> {
    match element.attribute(name) {
        Ok(Some(DescriptorValue::Int(value))) => Some(value),
        Ok(Some(DescriptorValue::Word { raw, .. })) => i32::try_from(raw).ok(),
        _ => None,
    }
}

pub(super) fn real_array(element: &(dyn DesignHost<'_> + '_), name: &str) -> Option<Vec<f64>> {
    match element.attribute(name) {
        Ok(Some(DescriptorValue::RealArray(items))) => Some(items),
        Ok(Some(DescriptorValue::IntArray(items))) => {
            Some(items.into_iter().map(f64::from).collect())
        }
        _ => None,
    }
}

pub(super) fn related_array(name: &str) -> Option<ParamArray> {
    match name {
        OWNER_PARAMS => Some(ParamArray::OPar),
        OWNER_DESIGN_PARAMS => Some(ParamArray::ODes),
        ATTACHED_PARAMS => Some(ParamArray::APar),
        ATTACHED_DESIGN_PARAMS => Some(ParamArray::ADes),
        _ => None,
    }
}

fn same_name_uda_number(
    host: &(dyn DesignHost<'_> + '_),
    key: u32,
    subscript: Option<f64>,
) -> Option<f64> {
    let catalog = host.uda_catalog()?;
    let name = catalog.by_key(key)?.name.clone();
    if name.is_empty() {
        return None;
    }
    for definition in catalog.by_name(&name) {
        if definition.answers_key(key) {
            continue;
        }
        match host.uda_by_key(definition.key) {
            Ok(Some(value)) => return uda_value_number(&value, subscript),
            Ok(None) | Err(_) => continue,
        }
    }
    None
}

fn uda_value_number(value: &DescriptorValue, subscript: Option<f64>) -> Option<f64> {
    let index = match subscript {
        None => None,
        Some(subscript) if subscript.fract() == 0.0 && subscript >= 1.0 => {
            Some(subscript as usize - 1)
        }
        Some(_) => return None,
    };
    match (value, index) {
        (DescriptorValue::Real(real), None | Some(0)) => Some(*real),
        (DescriptorValue::Int(int), None | Some(0)) => Some(f64::from(*int)),
        (DescriptorValue::RealArray(items), Some(index)) => items.get(index).copied(),
        (DescriptorValue::IntArray(items), Some(index)) => {
            items.get(index).map(|item| f64::from(*item))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
