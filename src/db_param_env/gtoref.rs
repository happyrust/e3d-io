use crate::design_host::DesignHost;
use crate::record::catalogue_eval::ParamArray;
use crate::refno::RefNo;

use super::{
    real_array, stored_real, DesignHostParamEnv, CATALOGUE_PARAM_ARRAY, MAX_COMPONENT_HOPS,
    MAX_OWNER_CLIMB, PANEL_HARD_NOUNS, PANEL_LOOP,
};

impl<'d> DesignHostParamEnv<'d> {
    pub(super) fn related_element(
        &self,
        array: ParamArray,
    ) -> Option<Box<dyn DesignHost<'d> + 'd>> {
        let design = self.design.as_deref()?;
        match array {
            ParamArray::APar | ParamArray::ADes => {
                let target = design.reference("CREF").ok().flatten()?;
                design.host_for(target)
            }
            ParamArray::OPar | ParamArray::ODes => {
                if let Some(section) = owning_section(design) {
                    return design.host_for(section);
                }
                let host = self.host_section.as_deref()?;
                host.host_for(host.refno())
            }
            ParamArray::Para | ParamArray::Desp | ParamArray::IPar => None,
        }
    }

    pub(super) fn panel_loop_height(&self) -> Option<f64> {
        let panel = nearest_of_types(self.design.as_deref()?, &PANEL_HARD_NOUNS)?;
        let ring = panel
            .members()
            .ok()?
            .into_iter()
            .filter_map(|member| panel.host_for(member))
            .find(|member| member.noun_name().as_deref() == Some(PANEL_LOOP))?;
        stored_real(ring.as_ref(), "HEIG").ok().flatten()
    }

    pub(super) fn related_parameters(&self, array: ParamArray) -> Option<Vec<f64>> {
        let target = self.related_element(array)?;
        let target: &(dyn DesignHost<'d> + 'd) = &*target;
        match array {
            ParamArray::APar | ParamArray::OPar => {
                if let Some(items) = real_array(target, CATALOGUE_PARAM_ARRAY) {
                    return Some(items);
                }
                real_array(&*component_of(target)?, CATALOGUE_PARAM_ARRAY)
            }
            ParamArray::ADes | ParamArray::ODes => real_array(target, ParamArray::Desp.attribute()),
            ParamArray::Para | ParamArray::Desp | ParamArray::IPar => None,
        }
    }
}

fn owning_section<'d>(design: &(dyn DesignHost<'d> + 'd)) -> Option<RefNo> {
    let noun = design.noun_name()?;
    if noun == "FIXING" {
        let owner = design.owner().ok()??;
        let owner = design.host_for(owner)?;
        if owner.noun_name()?.as_str() == "ENDATU" {
            return owner.reference("OWNREF").ok().flatten();
        }
    }
    let target = match noun.as_str() {
        "FIXING" => "GENSEC",
        "SJOI" | "SCOJ" | "CMFI" | "FITT" | "SBFI" | "SNOD" => "SCTN",
        "SUBJ" => return design.owner().ok().flatten(),
        _ => return None,
    };
    owner_of_type(design, target)
}

fn owner_of_type<'d>(element: &(dyn DesignHost<'d> + 'd), noun: &str) -> Option<RefNo> {
    let mut cursor = element
        .owner()
        .ok()
        .flatten()
        .and_then(|refno| element.host_for(refno));
    for _ in 0..MAX_OWNER_CLIMB {
        let current = cursor?;
        if current.noun_name()?.as_str() == noun {
            return Some(current.refno());
        }
        cursor = current
            .owner()
            .ok()
            .flatten()
            .and_then(|refno| current.host_for(refno));
    }
    None
}

fn nearest_of_types<'d>(
    element: &(dyn DesignHost<'d> + 'd),
    nouns: &[&str],
) -> Option<Box<dyn DesignHost<'d> + 'd>> {
    let mut current = element.host_for(element.refno())?;
    for _ in 0..=MAX_OWNER_CLIMB {
        if nouns.contains(&current.noun_name()?.as_str()) {
            return Some(current);
        }
        let owner = current.owner().ok()??;
        current = current.host_for(owner)?;
    }
    None
}

pub(super) fn component_of<'d>(
    design: &(dyn DesignHost<'d> + 'd),
) -> Option<Box<dyn DesignHost<'d> + 'd>> {
    walk_to_component(design, spec_reference(design, "SPRE")?)
}

pub(super) fn spec_reference(element: &(dyn DesignHost<'_> + '_), name: &str) -> Option<RefNo> {
    element.reference(name).ok()?
}

pub(super) fn walk_to_component<'d>(
    from: &(dyn DesignHost<'d> + 'd),
    spec: RefNo,
) -> Option<Box<dyn DesignHost<'d> + 'd>> {
    let mut cursor = from.host_for(spec)?;
    for _ in 0..MAX_COMPONENT_HOPS {
        let via = match cursor.noun_name()?.as_str() {
            "SPCO" | "GPART" | "PRTELE" => "CATR",
            "TABITE" => "PRTREF",
            _ => return Some(cursor),
        };
        let next = cursor.reference(via).ok().flatten()?;
        cursor = cursor.host_for(next)?;
    }
    None
}
