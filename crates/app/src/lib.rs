//! Process startup coordination for Regolith (REQ-WIN-4 / D186).
//!
//! The GUI entry point and headless acceptance tests call the same fail-closed single-instance decision.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use regolith_markdown_workspace::{
    Instance, InstanceOptions, LaunchRequest, PrimaryInstance, WorkspaceError, acquire_instance,
};

/// Validate and anchor a launch vault before IPC, logging or window I/O (REQ-OFF-1 / D184).
pub fn local_vault_root(root: &Path) -> Result<PathBuf, WorkspaceError> {
    regolith_markdown_vault_core::validate_vault_root(root)
        .map_err(|error| WorkspaceError::InvalidSetting(error.to_string()))
}

/// Acquire the primary instance or forward this launch to it.
///
/// `start_window` is called exactly once for the primary, with its listener. A forwarded launch returns
/// `Ok(false)` without starting a window. Every acquisition error is returned unchanged: callers must not
/// treat an IPC failure as permission to start a duplicate primary (D186).
pub fn start_instance(
    options: &InstanceOptions,
    request: &LaunchRequest,
    start_window: impl FnOnce(Option<Box<dyn PrimaryInstance>>),
) -> Result<bool, WorkspaceError> {
    match acquire_instance(options, request)? {
        Instance::Forwarded => Ok(false),
        Instance::Primary(primary) => {
            start_window(Some(primary));
            Ok(true)
        }
    }
}
