//! Write-side SPAMAP planning primitives.

mod end_state;
mod plan;

pub(crate) use end_state::EndState;
pub(crate) use end_state::Snapshot;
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
        let mut recompute_set = plan::recompute_set(&end);
        let branch_recompute = plan::branch_recompute(&end, &mut recompute_set);
        let old = if recompute_set.is_empty() && branch_recompute.is_empty() {
            None
        } else {
            let mut view = previous.view_mut();
            match crate::index::read_spamap(&mut view)
                .map_err(crate::spatial::SpatialError::MalformedTable)?
            {
                crate::index::SpamapRead::NoTable { .. } => None,
                crate::index::SpamapRead::Table { table, .. } => Some(table.entries().to_vec()),
            }
        };
        let plan = plan::plan(
            self,
            &end,
            &self.reminted,
            old.as_deref(),
            recompute_set,
            branch_recompute,
        )?;
        let text = previous.text_format();
        let patches = plan.record_items.as_slice();
        let mut positions: HashMap<_, _> = elements.iter().enumerate().rev().filter_map(|(i, e)| match e {
            super::ElementWrite::Insert(d) | super::ElementWrite::Update(d) => Some((d.refno, i)),
            super::ElementWrite::Delete(_) => None,
        }).collect();
        for patch in patches {
            let hash = crate::index::SPAMAP_NAME_HASH;
            let position = positions.get(&patch.refno).copied();
            let position = match position {
                Some(position) => position,
                None => {
                    let draft = previous
                        .record(patch.refno)
                        .map_err(|detail| super::WriteError::Io {
                            path: path.to_path_buf(),
                            source: std::io::Error::other(detail),
                        })?
                        .ok_or_else(|| super::WriteError::Io {
                            path: path.to_path_buf(),
                            source: std::io::Error::other("missing record for SPAMAP patch"),
                        })?;
                    let has_spamap = shared
                        .borrow_mut()
                        .template_for(draft.noun_hash)?
                        .is_some_and(|t| t.attrs.iter().any(|a| a.hash == hash));
                    if !has_spamap {
                        continue;
                    }
                    elements.push(super::ElementWrite::Update(draft));
                    positions.insert(patch.refno, elements.len() - 1);
                    elements.len() - 1
                }
            };
            let (super::ElementWrite::Insert(draft) | super::ElementWrite::Update(draft)) =
                &mut elements[position]
            else {
                unreachable!()
            };
            let mut provider = shared.borrow_mut();
            let template =
                provider
                    .template_for(draft.noun_hash)?
                    .ok_or_else(|| super::WriteError::Io {
                        path: path.to_path_buf(),
                        source: std::io::Error::other("missing SPAMAP template"),
                    })?;
            let Some(attr) = template.attrs.iter().find(|a| a.hash == hash) else {
                continue;
            };
            let mut slots = draft.read_word_array(attr);
            slots.resize(slots.len().max(patch.k as usize + 1), 0x8000_0001);
            slots[patch.k as usize] = patch.key0;
            super::attr::set_attribute(
                draft,
                template,
                hash,
                &crate::record::descriptor::DescriptorValue::RawWords(slots),
                text,
            )
            .map_err(|error| crate::spatial::SpatialError::UndecodableAttr {
                refno: patch.refno,
                name: error.to_string(),
                hash,
            })?;
        }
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
