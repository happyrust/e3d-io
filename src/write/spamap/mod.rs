//! Write-side SPAMAP planning primitives.

mod end_state;
mod plan;

pub(crate) use end_state::EndState;
use end_state::Snapshot;
pub(crate) use plan::SpamapPlan;

use std::collections::HashMap;
use std::rc::Rc;

use crate::refno::RefNo;
use crate::spatial::branch::catalogue::CatalogueSource;
use crate::spatial::{SpatialPolicy, SpatialReport, WorldAabb};

/// Input-only spatial state carried by a Transaction between edits and stage.
#[derive(Debug, Clone)]
pub(crate) struct SpatialStage {
    pub(crate) policy: SpatialPolicy,
    pub(crate) given: HashMap<RefNo, WorldAabb>,
    pub(crate) reminted: Vec<(RefNo, RefNo)>,
    pub(crate) base_sesno: u32,
    pub(crate) catalogue: Option<Rc<CatalogueSource>>,
}

impl SpatialStage {
    pub(crate) fn prepare(
        &self,
        path: &std::path::Path,
        latest: u32,
        elements: &[super::ElementWrite],
        templates: &mut crate::record::template::TemplateProvider,
        latest_engine: Option<&mut crate::ReadOnlyEngine>,
        base_engine: Option<&mut crate::ReadOnlyEngine>,
    ) -> Result<(SpamapPlan, Vec<super::ElementWrite>), super::WriteError> {
        let mut elements = elements.to_vec();
        if self.policy == SpatialPolicy::Off {
            return Ok((
                SpamapPlan {
                    report: self.report(),
                    ..SpamapPlan::default()
                },
                elements,
            ));
        }
        let shared = std::rc::Rc::new(std::cell::RefCell::new(templates));
        let previous = match latest_engine {
            Some(engine) if engine.session().sesno == latest => {
                Snapshot::from_engine(engine, shared.clone())
            }
            _ => Snapshot::open(path, latest, shared.clone())?,
        };
        let base = if self.base_sesno != latest {
            Some(match base_engine {
                Some(engine) if engine.session().sesno == self.base_sesno => {
                    Snapshot::from_engine(engine, shared.clone())
                }
                _ => Snapshot::open(path, self.base_sesno, shared.clone())?,
            })
        } else {
            None
        };
        let end = EndState::new(&previous, base.as_ref(), &elements);
        let plan = plan::prepare_stage(self, &end, path, &mut elements, &shared, || {
            let mut view = previous.view_mut();
            match crate::index::read_spamap(&mut view)
                .map_err(crate::spatial::SpatialError::MalformedTable)?
            {
                crate::index::SpamapRead::NoTable { .. } => Ok(None),
                crate::index::SpamapRead::Table { table, .. } => Ok(Some(table.entries().to_vec())),
            }
        })?;
        Ok((plan, elements))
    }

    pub(crate) fn report(&self) -> SpatialReport {
        SpatialReport {
            policy: self.policy,
            catalogues: self
                .catalogue
                .as_deref()
                .map_or_else(Vec::new, |source| source.mounts().to_vec()),
            ..SpatialReport::default()
        }
    }

}
