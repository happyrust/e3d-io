//! Independent findings from a single pair of physical sessions.
use super::{json, Value};

#[derive(Default)]
pub(in crate::verify_recovery) struct Checks {
    pub(in crate::verify_recovery) history: bool,
    pub(in crate::verify_recovery) geometry: bool,
    pub(in crate::verify_recovery) references: bool,
    pub(in crate::verify_recovery) spatial: Option<usize>,
    pub(in crate::verify_recovery) fixed: bool,
    pub(in crate::verify_recovery) errors: Vec<Value>,
}

impl Checks {
    pub(in crate::verify_recovery) fn note(&mut self, name: &str, result: Result<(), String>) -> bool {
        match result {
            Ok(()) => true,
            Err(reason) => {
                self.errors.push(json!({"check":name,"reason":reason}));
                false
            }
        }
    }

    pub(in crate::verify_recovery) fn outcome(&self) -> Result<(), String> {
        if let Some(problem) = self.errors.first() {
            return Err(problem["reason"]
                .as_str()
                .unwrap_or("reconnect check failed")
                .to_owned());
        }
        Ok(())
    }

    pub(in crate::verify_recovery) fn as_json(
        &self,
        recorded: bool,
        spatial_recorded: bool,
        refs: bool,
        published: bool,
        fixed: Value,
    ) -> Value {
        let state = |ok, available| {
            if !available {
                "not_recorded"
            } else if ok {
                "matched"
            } else {
                "unconfirmed"
            }
        };
        json!({
            "fixed_end":fixed,
            "references":state(refs, true),
            "history":state(self.history, recorded),
            "geometry":state(self.geometry, recorded),
            "spatial":state(self.spatial.is_some(), spatial_recorded),
            "spatial_changes":self.spatial,
            "catalogue":"not_recorded",
            "publication":state(published, true),
            "issues":self.errors,
            "reason":self.errors.first().map(|v| &v["reason"]),
        })
    }
}
