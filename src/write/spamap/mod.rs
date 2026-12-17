//! Write-side SPAMAP planning primitives.

mod end_state;
mod plan;

pub(crate) use end_state::EndState;
pub(super) use end_state::Snapshot;
pub(crate) use plan::SpamapPlan;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::refno::RefNo;
use crate::spatial::branch::catalogue::CatalogueSource;
use crate::spatial::{SpatialPolicy, SpatialReport, WorldAabb};

/// One fallback SPAMAP entry supplied by a stream dump when confirmed rules
/// cannot compute an element's entries on their own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpamapFallback {
    pub k: u32,
    pub aabb: WorldAabb,
    pub flags: u32,
}

/// Input-only spatial state carried by a Transaction between edits and stage.
#[derive(Debug, Clone)]
pub(crate) struct SpatialStage {
    pub(crate) policy: SpatialPolicy,
    /// Shared with the batch it came from: a million given boxes are not copied
    /// per staging.
    pub(crate) given: Rc<HashMap<RefNo, WorldAabb>>,
    /// RefNos whose SPAMAP entries are preserved verbatim instead of being
    /// recomputed from confirmed rules.
    pub(crate) preserved: HashSet<RefNo>,
    /// Fallback SPAMAP entries per element from a stream dump; consulted only
    /// when confirmed rules cannot compute an element or entry.
    pub(crate) fallback: Rc<HashMap<RefNo, Vec<SpamapFallback>>>,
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
        if self.policy == SpatialPolicy::Off {
            let elements = elements.to_vec();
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
        // The end state copies every draft; it is dropped before the batch is
        // copied for the patches, so the two copies are never alive together.
        let (plan, patches) = {
            let end = EndState::new(&previous, base.as_ref(), elements);
            plan::plan_with_patches(self, &end, || {
                let mut view = previous.view_mut();
                match crate::index::read_spamap(&mut view)
                    .map_err(crate::spatial::SpatialError::MalformedTable)?
                {
                    crate::index::SpamapRead::NoTable { .. } => Ok(None),
                    crate::index::SpamapRead::Table { table, .. } => Ok(Some(table.entries().to_vec())),
                }
            })?
        };
        let mut elements = elements.to_vec();
        plan::apply_record_item_patches(path, &previous, &mut elements, &shared, &patches)?;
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
