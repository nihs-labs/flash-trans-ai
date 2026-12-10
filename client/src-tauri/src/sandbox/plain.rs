//! No sandbox: the debug override (AC-027-17) and the control run of the
//! sandbox tests ("the same thing without a sandbox must succeed").

use super::{
    OsChild, SandboxBackend, SandboxError, SandboxPolicy, SandboxState, SandboxStatus, SpawnSpec,
    prepare,
};
use crate::translate::llama::ChildProc;

pub struct PlainBackend {
    disabled: bool,
}

impl PlainBackend {
    /// The debug override: reported as "Tắt (bản dev)".
    pub fn disabled() -> Self {
        Self { disabled: true }
    }

    /// For test control runs.
    pub fn control() -> Self {
        Self { disabled: false }
    }
}

impl SandboxBackend for PlainBackend {
    fn status(&self) -> SandboxStatus {
        let mut s = SandboxStatus::disabled();
        if !self.disabled {
            s = SandboxStatus {
                detail: Some("not isolated".into()),
                ..s
            }
            .coded("not_isolated", &[]);
        }
        debug_assert_eq!(s.state, SandboxState::Disabled);
        s
    }

    fn spawn(
        &self,
        spec: &SpawnSpec,
        policy: &SandboxPolicy,
    ) -> Result<Box<dyn ChildProc>, SandboxError> {
        let mut cmd = std::process::Command::new(&spec.program);
        cmd.args(&spec.args);
        prepare(&mut cmd, policy);
        let child = cmd
            .spawn()
            .map_err(|e| SandboxError::Spawn(e.to_string()))?;
        Ok(Box::new(OsChild::new(child, policy.capture_output)))
    }
}
