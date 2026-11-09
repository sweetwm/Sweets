use sweets_ipc::{ErrorCode, IpcError, OutputPower};

use crate::backend::BackendOutputPowerError;

use super::{State, bounded, validate_output_id};

impl State {
    pub(super) fn ipc_output_power(&mut self, request: &OutputPower) -> Result<bool, IpcError> {
        validate_output_id(&request.output.0)?;
        let outputs = self
            .output_management_snapshot()
            .iter()
            .filter(|output| {
                output.enabled && (request.output.0 == "*" || output.name == request.output.0)
            })
            .map(|output| output.name.clone())
            .collect::<Vec<_>>();
        if outputs.is_empty() {
            tracing::debug!(
                output = request.output.0,
                "output power target was not found"
            );
            return Err(IpcError::new(
                ErrorCode::NotFound,
                "no active output matches the power target",
            ));
        }

        apply_outputs(outputs, |output| {
            self.apply_output_power(output, request.powered)
        })
    }
}

fn apply_outputs(
    outputs: Vec<String>,
    mut apply: impl FnMut(&str) -> Result<bool, BackendOutputPowerError>,
) -> Result<bool, IpcError> {
    let total = outputs.len();
    let mut changed = false;
    let mut failures = 0;
    let mut first_error = None;
    for output in outputs {
        match apply(&output) {
            Ok(applied) => changed |= applied,
            Err(error) => {
                tracing::debug!(output, %error, "IPC output power request failed");
                failures += 1;
                first_error.get_or_insert_with(|| bounded(&error.to_string()));
            }
        }
    }
    if let Some(error) = first_error {
        return Err(IpcError::new(
            ErrorCode::Unavailable,
            bounded(&format!(
                "output power failed for {failures} of {total} outputs; successful changes remain applied; first failure: {error}"
            )),
        ));
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_outputs_are_attempted_after_changes_and_failures() {
        let outputs = ["A", "B", "C"].map(str::to_owned).to_vec();
        let mut attempted = Vec::new();
        let error = apply_outputs(outputs, |output| {
            attempted.push(output.to_owned());
            if output == "B" {
                Ok(true)
            } else {
                Err(BackendOutputPowerError::UnknownOutput(output.to_owned()))
            }
        })
        .expect_err("partial failure must not report success");
        assert_eq!(attempted, ["A", "B", "C"]);
        assert_eq!(error.code, ErrorCode::Unavailable);
        assert!(error.message.contains("2 of 3 outputs"));
        assert!(error.message.contains("successful changes remain applied"));
        assert!(error.message.contains("unknown output `A`"));
    }

    #[test]
    fn successful_requests_include_noops_and_do_not_short_circuit() {
        for changed in [false, true] {
            let mut attempted = Vec::new();
            let outputs = ["A", "B", "C"].map(str::to_owned).to_vec();
            let result = apply_outputs(outputs, |output| {
                attempted.push(output.to_owned());
                Ok(changed && output == "A")
            });
            assert_eq!(result.expect("all outputs succeeded"), changed);
            assert_eq!(attempted, ["A", "B", "C"]);
        }
    }
}
