use std::sync::Arc;

use vrcx_0_application_core::Result;

use super::{
    join_instance_launch, resolve_instance_launch_details, resolve_vrc_launch_url,
    InstanceLaunchDeps, InstanceLaunchDetails, InstanceLaunchHttpClient, InstanceLaunchInput,
    InstanceLaunchOutcome, InstanceLaunchPipe,
};

#[derive(Clone)]
pub struct InstanceLaunchRuntime {
    api: Arc<dyn InstanceLaunchHttpClient>,
    launch_pipe: Arc<dyn InstanceLaunchPipe>,
}

impl InstanceLaunchRuntime {
    pub fn new(
        api: Arc<dyn InstanceLaunchHttpClient>,
        launch_pipe: Arc<dyn InstanceLaunchPipe>,
    ) -> Self {
        Self { api, launch_pipe }
    }

    pub async fn join(&self, input: InstanceLaunchInput) -> Result<InstanceLaunchOutcome> {
        join_instance_launch(
            &InstanceLaunchDeps {
                api: self.api.as_ref(),
                launch_pipe: self.launch_pipe.as_ref(),
            },
            input,
        )
        .await
    }

    pub async fn launch_details(
        &self,
        tag: &str,
        short_name: &str,
        launch_token: &str,
    ) -> InstanceLaunchDetails {
        resolve_instance_launch_details(self.api.as_ref(), tag, short_name, launch_token).await
    }

    pub async fn vrc_launch_url(&self, location: &str, short_name: &str) -> String {
        resolve_vrc_launch_url(self.api.as_ref(), location, short_name).await
    }
}
