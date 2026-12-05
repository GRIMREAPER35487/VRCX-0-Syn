mod details;
mod runtime;
mod service;
mod types;

#[cfg(test)]
mod tests;
#[cfg(test)]
use service::check_can_invite;
#[cfg(test)]
use std::collections::HashSet;
#[cfg(test)]
use vrcx_0_core::location::parse_location;

pub use details::{resolve_instance_launch_details, resolve_vrc_launch_url, InstanceLaunchDetails};
pub use runtime::InstanceLaunchRuntime;
pub use service::{evaluate_instance_action_gates, join_instance_launch};
pub use types::{
    InstanceActionGateTarget, InstanceActionGates, InstanceActionGatesBatchInput,
    InstanceActionGatesBatchOutput, InstanceLaunchApiFuture, InstanceLaunchDeps,
    InstanceLaunchHttpClient, InstanceLaunchInput, InstanceLaunchMode, InstanceLaunchOutcome,
    InstanceLaunchPipe,
};
