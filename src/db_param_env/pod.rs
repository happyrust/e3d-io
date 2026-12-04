use crate::design_host::DesignHost;
use crate::refno::RefNo;

use super::gtoref::{spec_reference, walk_to_component};
use super::{
    real_array, whole_number, DesignHostParamEnv, CATALOGUE_PARAM_ARRAY, COMPONENT_REFERENCE,
    LEAVE_POINT, MAX_PIPE_OUTSIDE_DIAMETER, POINT_BORE, POINT_NUMBER, POINT_SET_REFERENCE,
    SUPPORT_ANCILLARY,
};

struct ComponentTrace<'d> {
    source: &'static str,
    via: &'static str,
    component: Box<dyn DesignHost<'d> + 'd>,
}

/// 管的外径取到了：走的哪条链、落到哪个目录件、取的数。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PipeOutsideDiameterTrace {
    pub source: &'static str,
    pub via: &'static str,
    pub component: RefNo,
    pub value: f64,
}

/// 管的外径没取到时，链断在哪一步。
#[derive(Debug, Clone, PartialEq)]
pub enum PipeOutsideDiameterBreak {
    NoReference,
    ReferenceNull,
    ReferenceDangling { target: RefNo },
    ReferenceOutOfSession { target: RefNo },
    TargetHasNoTube { target: RefNo, noun: String },
    ChainBroken {
        holder: RefNo,
        attribute: &'static str,
        spec: RefNo,
    },
    NoSecondParameter { component: RefNo },
    Implausible { component: RefNo, raw: f64 },
}

/// 管的外径没取到时，`POD` 拿什么顶。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipeOutsideDiameterStandIn {
    Zero,
    LeaveBore { point: u32 },
}

/// 管的外径没取到的一笔：断在哪一步、拿什么顶的、顶上去的数。
#[derive(Debug, Clone, PartialEq)]
pub struct PipeOutsideDiameterMiss {
    pub broke_at: PipeOutsideDiameterBreak,
    pub stand_in: PipeOutsideDiameterStandIn,
    pub value: f64,
}

impl std::fmt::Display for PipeOutsideDiameterBreak {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoReference => write!(f, "设计件没有 LSTU，也没有 COMPRE"),
            Self::ReferenceNull => write!(f, "COMPRE 为空"),
            Self::ReferenceDangling { target } => {
                write!(f, "COMPRE 指着的 {target} 不存在（悬空）")
            }
            Self::ReferenceOutOfSession { target } => {
                write!(f, "COMPRE 指着的 {target} 所在的库没打开")
            }
            Self::TargetHasNoTube { target, noun } => {
                write!(f, "COMPRE 的目标 {target}（{noun}）没有 LSTU 也没有 HSTU")
            }
            Self::ChainBroken {
                holder,
                attribute,
                spec,
            } => write!(f, "{holder} 的 {attribute} {spec} 走不到目录件"),
            Self::NoSecondParameter { component } => {
                write!(f, "目录件 {component} 没有 PARA[2]")
            }
            Self::Implausible { component, raw } => {
                write!(f, "目录件 {component} 的 PARA[2] = {raw} 不像外径")
            }
        }
    }
}

impl std::fmt::Display for PipeOutsideDiameterMiss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "管外径（POD）没取到：{}；", self.broke_at)?;
        match self.stand_in {
            PipeOutsideDiameterStandIn::Zero => write!(f, "按 0 求值"),
            PipeOutsideDiameterStandIn::LeaveBore { point } => {
                write!(f, "取离开点 P{point} 的口径 {}", self.value)
            }
        }
    }
}

/// [`DesignHostParamEnv::pipe_outside_diameter_diagnostic`] 的结果。
#[derive(Debug, Clone, PartialEq)]
pub enum PipeOutsideDiameterAnswer {
    Tube(PipeOutsideDiameterTrace),
    Missed(PipeOutsideDiameterMiss),
}

pub(super) fn plausible_pipe_outside_diameter(value: f64) -> bool {
    value.is_finite() && value > 0.0 && value < MAX_PIPE_OUTSIDE_DIAMETER
}

impl<'d> DesignHostParamEnv<'d> {
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn pipe_outside_diameter(&self) -> Option<f64> {
        self.tube_outside_diameter(self.design.as_deref()?)
            .ok()
            .map(|trace| trace.value)
    }

    pub fn pipe_outside_diameter_diagnostic(&self) -> Option<PipeOutsideDiameterAnswer> {
        let design = self.design.as_deref()?;
        Some(match self.tube_outside_diameter(design) {
            Ok(trace) => PipeOutsideDiameterAnswer::Tube(trace),
            Err(broke_at) => PipeOutsideDiameterAnswer::Missed(self.stand_in(design, broke_at)),
        })
    }

    pub fn pipe_outside_diameter_miss(&self) -> Option<PipeOutsideDiameterMiss> {
        self.outside_diameter_miss.borrow().clone()
    }

    pub(super) fn outside_diameter_answer(&self) -> f64 {
        let Some(design) = self.design.as_deref() else {
            return 0.0;
        };
        match self.tube_outside_diameter(design) {
            Ok(trace) => trace.value,
            Err(broke_at) => {
                let miss = self.stand_in(design, broke_at);
                let value = miss.value;
                self.outside_diameter_miss.replace(Some(miss));
                value
            }
        }
    }

    fn stand_in(
        &self,
        design: &(dyn DesignHost<'_> + '_),
        broke_at: PipeOutsideDiameterBreak,
    ) -> PipeOutsideDiameterMiss {
        let leave_bore = (design.noun_name().as_deref() == Some(SUPPORT_ANCILLARY))
            .then(|| self.leave_point_bore(design))
            .flatten();
        match leave_bore {
            Some((point, bore)) => PipeOutsideDiameterMiss {
                broke_at,
                stand_in: PipeOutsideDiameterStandIn::LeaveBore { point },
                value: bore,
            },
            None => PipeOutsideDiameterMiss {
                broke_at,
                stand_in: PipeOutsideDiameterStandIn::Zero,
                value: 0.0,
            },
        }
    }

    fn leave_point_bore(&self, design: &(dyn DesignHost<'_> + '_)) -> Option<(u32, f64)> {
        let number = whole_number(design, LEAVE_POINT)
            .and_then(|number| u32::try_from(number).ok())
            .filter(|number| *number > 0)?;
        let catalogue = self.catalogue.as_deref()?;
        let points_ref = catalogue.reference(POINT_SET_REFERENCE).ok().flatten()?;
        let points = catalogue.host_for(points_ref)?;
        let point = points
            .members()
            .ok()?
            .into_iter()
            .filter_map(|member| points.host_for(member))
            .find(|point| {
                whole_number(point.as_ref(), POINT_NUMBER)
                    .and_then(|found| u32::try_from(found).ok())
                    == Some(number)
            })?;
        let bore = self.nested(|| point.number(POINT_BORE, self).ok()?.value())?;
        Some((number, bore))
    }

    fn tube_outside_diameter(
        &self,
        design: &(dyn DesignHost<'d> + 'd),
    ) -> Result<PipeOutsideDiameterTrace, PipeOutsideDiameterBreak> {
        let trace = self.tube_component(design)?;
        let component = trace.component.refno();
        let raw = real_array(trace.component.as_ref(), CATALOGUE_PARAM_ARRAY)
            .and_then(|items| items.get(1).copied());
        match raw {
            None => Err(PipeOutsideDiameterBreak::NoSecondParameter { component }),
            Some(raw) if !plausible_pipe_outside_diameter(raw) => {
                Err(PipeOutsideDiameterBreak::Implausible { component, raw })
            }
            Some(value) => Ok(PipeOutsideDiameterTrace {
                source: trace.source,
                via: trace.via,
                component,
                value,
            }),
        }
    }

    fn tube_component(
        &self,
        design: &(dyn DesignHost<'d> + 'd),
    ) -> Result<ComponentTrace<'d>, PipeOutsideDiameterBreak> {
        let own = match spec_reference(design, "LSTU") {
            Some(spec) => match walk_to_component(design, spec) {
                Some(component) => {
                    return Ok(ComponentTrace {
                        source: "LSTU",
                        via: "LSTU",
                        component,
                    });
                }
                None => Some(PipeOutsideDiameterBreak::ChainBroken {
                    holder: design.refno(),
                    attribute: "LSTU",
                    spec,
                }),
            },
            None => None,
        };
        let target_ref = match design.reference(COMPONENT_REFERENCE) {
            Ok(Some(target)) => target,
            Ok(None) => return Err(own.unwrap_or(PipeOutsideDiameterBreak::ReferenceNull)),
            Err(_) => return Err(own.unwrap_or(PipeOutsideDiameterBreak::NoReference)),
        };
        let target = design.host_for(target_ref);
        let mut broken = None;
        if let Some(target) = target.as_deref() {
            for attribute in ["LSTU", "HSTU"] {
                let Some(spec) = spec_reference(target, attribute) else {
                    continue;
                };
                match walk_to_component(target, spec) {
                    Some(component) => {
                        return Ok(ComponentTrace {
                            source: COMPONENT_REFERENCE,
                            via: attribute,
                            component,
                        });
                    }
                    None => {
                        broken.get_or_insert(PipeOutsideDiameterBreak::ChainBroken {
                            holder: target_ref,
                            attribute,
                            spec,
                        });
                    }
                }
            }
        }
        Err(match design.element_exists(target_ref) {
            Ok(true) => broken.unwrap_or_else(|| PipeOutsideDiameterBreak::TargetHasNoTube {
                target: target_ref,
                noun: target
                    .as_deref()
                    .and_then(|target| target.noun_name())
                    .unwrap_or_default(),
            }),
            Ok(false) => PipeOutsideDiameterBreak::ReferenceDangling { target: target_ref },
            Err(_) => PipeOutsideDiameterBreak::ReferenceOutOfSession { target: target_ref },
        })
    }
}
