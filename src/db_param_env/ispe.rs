use crate::db_element::DbElementError;
use crate::design_host::DesignHost;

use super::{
    readable_noun, selection_range_contains, stored_real, word_or_text, DesignHostParamEnv,
    MAX_SELECTION_DEPTH,
};

impl<'d> DesignHostParamEnv<'d> {
    /// Resolve the insulation `SCOM` selected by a design element's `ISPE`.
    pub(super) fn selected_insulation_component(
        &self,
        spec: &(dyn DesignHost<'d> + 'd),
    ) -> Result<Option<Box<dyn DesignHost<'d> + 'd>>, DbElementError> {
        let Some(mut cursor) = self.insulation_type_branch(spec)? else {
            return Ok(None);
        };

        for _ in 0..MAX_SELECTION_DEPTH {
            match readable_noun(cursor.as_ref())?.as_str() {
                "SPCO" => {
                    let Some(target) = cursor.reference("CATR")? else {
                        return Ok(None);
                    };
                    return Ok(cursor.host_for(target));
                }
                "SELE" => {
                    let Some(next) = self.select_range_child(cursor.as_ref())? else {
                        return Ok(None);
                    };
                    cursor = next;
                }
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    fn insulation_type_branch(
        &self,
        spec: &(dyn DesignHost<'d> + 'd),
    ) -> Result<Option<Box<dyn DesignHost<'d> + 'd>>, DbElementError> {
        let mut candidates = Vec::new();
        for child in spec.members()? {
            let Some(host) = spec.host_for(child) else {
                continue;
            };
            if readable_noun(host.as_ref())? == "TEXT" {
                continue;
            }
            if word_or_text(host.as_ref(), "TANS").as_deref() == Some("INSU") {
                return Ok(Some(host));
            }
            candidates.push(host);
        }
        Ok((candidates.len() == 1).then(|| candidates.remove(0)))
    }

    fn select_range_child(
        &self,
        selection: &(dyn DesignHost<'d> + 'd),
    ) -> Result<Option<Box<dyn DesignHost<'d> + 'd>>, DbElementError> {
        let Some(question) = word_or_text(selection, "QUES") else {
            return Ok(None);
        };
        let answers = self.selection_answers(&question)?;
        if answers.is_empty() {
            return Ok(None);
        }

        for child in selection.members()? {
            let Some(host) = selection.host_for(child) else {
                continue;
            };
            if readable_noun(host.as_ref())? == "TEXT" {
                continue;
            }
            if word_or_text(host.as_ref(), "TANS").as_deref() == Some("ANY") {
                return Ok(Some(host));
            }
            let Some(minimum) = stored_real(host.as_ref(), "ANSW")? else {
                continue;
            };
            let maximum = stored_real(host.as_ref(), "MAXA")?.unwrap_or(minimum);
            if answers
                .iter()
                .any(|answer| selection_range_contains(minimum, maximum, *answer))
            {
                return Ok(Some(host));
            }
        }
        Ok(None)
    }

    fn selection_answers(&self, question: &str) -> Result<Vec<f64>, DbElementError> {
        let Some(root) = self.design.as_ref() else {
            return Ok(Vec::new());
        };
        let Some(mut cursor) = root.host_for(root.refno()) else {
            return Ok(Vec::new());
        };
        let names: &[&str] = if question == "PBOR" {
            &["PBOR", "HBOR", "TBOR"]
        } else {
            &[question]
        };
        let mut answers = Vec::new();
        for _ in 0..MAX_SELECTION_DEPTH {
            for name in names {
                if !cursor.has_attribute(name)? {
                    continue;
                }
                if let Some(value) = cursor.number(name, self)?.value() {
                    if value.is_finite()
                        && !answers
                            .iter()
                            .any(|seen: &f64| seen.to_bits() == value.to_bits())
                    {
                        answers.push(value);
                    }
                }
            }
            let Some(owner) = cursor.owner()? else {
                break;
            };
            let Some(next) = cursor.host_for(owner) else {
                break;
            };
            cursor = next;
        }
        Ok(answers)
    }
}
