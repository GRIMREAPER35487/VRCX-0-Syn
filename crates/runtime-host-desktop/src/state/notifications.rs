use std::sync::Arc;

use crate::notification::{NotificationDoNotDisturbMode, NotificationDoNotDisturbSnapshot};
use serde_json::Value;
use vrcx_0_application_core::{
    batch_retry_delay, bulk_requests, wait_unless_stopped, watch_rate_limit,
    BATCH_RATE_LIMIT_BACKOFF,
};
use vrcx_0_composition::Result;

use super::DesktopRuntimeHostState;

impl DesktopRuntimeHostState {
    pub fn set_notification_desktop_notifier(
        &self,
        notifier: Arc<dyn crate::notification::DesktopNotifier>,
    ) {
        self.desktop
            .services
            .set_notification_desktop_notifier(notifier);
    }

    pub async fn mark_notifications_seen_batch(
        &self,
        input: vrcx_0_application::social::NotificationMarkSeenBatchInput,
    ) -> Result<vrcx_0_application::social::NotificationMarkSeenBatchResult> {
        let mutation = vrcx_0_application_core::AuthenticatedMutationContext::capture(
            self.runtime.desktop_assembly().auth_scope(),
            self.runtime.desktop_assembly().remote_mutations(),
            "Notification action",
        )?;
        let result = vrcx_0_application::social::mark_notifications_seen_batch(
            &vrcx_0_outbound_adapters::LocalNotificationMarkSeenActions::new(
                self.runtime.database().as_ref(),
                self.runtime.web_client().as_ref(),
                mutation,
            ),
            input,
        )
        .await?;
        self.refresh_tray_notification();
        Ok(result)
    }

    /// "Mark all as seen" in the notification center: over the same rows the
    /// center loaded (`limit`), dismisses unseen and recent notifications
    /// that have a dismiss button and marks the rest seen. Pushes
    /// `notificationMarkAllSeenProgress` while it runs.
    pub async fn mark_all_notifications_seen(
        &self,
        limit: i64,
    ) -> Result<vrcx_0_application::social::NotificationMarkAllSeenResult> {
        use vrcx_0_application::social::{
            plan_mark_all_seen, NotificationActionStatus, NotificationMarkAllSeenProgress,
            NotificationMarkAllSeenResult, NotificationMarkSeenBatchInput,
            NotificationMarkSeenItemState, NotificationRespondInput,
        };

        let scope = self.require_active_scope("Notification action")?;
        let owner = scope.current_user_id.clone();
        let limit = limit.clamp(1, 5000);
        let rows = self.local_data.notification_list_query(
            vrcx_0_contracts::notifications::NotificationListQueryInput {
                user_id: owner.clone(),
                search: String::new(),
                filters: Vec::new(),
                per_table_limit: limit * 2,
                limit,
                include_unseen: true,
                cursor: None,
            },
        )?;
        let plan = plan_mark_all_seen(&rows, chrono::Utc::now().timestamp_millis());
        let event_bus = self.runtime.desktop_assembly().event_bus().clone();
        let mut progress = NotificationMarkAllSeenProgress {
            total: (plan.read.len() + plan.dismiss.len()) as u32,
            done: 0,
            active_id: String::new(),
            queued_ids: plan.dismiss.iter().map(|d| d.target.id.clone()).collect(),
        };
        event_bus.emit(progress.clone());

        let mut failed_ids = Vec::new();
        let collect_failures =
            |result: vrcx_0_application::social::NotificationMarkSeenBatchResult,
             failed_ids: &mut Vec<String>| {
                for item in result.items {
                    if item.state == NotificationMarkSeenItemState::RemoteFailed {
                        tracing::warn!(id = %item.id, message = %item.message, "failed to mark notification seen");
                        failed_ids.push(item.id);
                    }
                }
            };

        if !plan.read.is_empty() {
            let count = plan.read.len() as u32;
            let result = bulk_requests(self.mark_notifications_seen_batch(
                NotificationMarkSeenBatchInput { items: plan.read },
            ))
            .await?;
            collect_failures(result, &mut failed_ids);
            progress.done += count;
            event_bus.emit(progress.clone());
        }

        let mut fallback = Vec::new();
        let signed_out = || !self.auth_scope_snapshot().current_user_id.eq(&owner);
        // Set once VRChat keeps answering 429: nothing more is sent then.
        let mut rate_limited = false;
        for dismiss in plan.dismiss {
            if signed_out() {
                break;
            }
            if rate_limited {
                failed_ids.push(dismiss.target.id);
                continue;
            }
            let id = dismiss.target.id.clone();
            progress.active_id = id.clone();
            progress.queued_ids.retain(|queued| queued != &id);
            event_bus.emit(progress.clone());
            let mut attempt = 0;
            let failed = loop {
                let delay = batch_retry_delay(attempt);
                if !delay.is_zero() && wait_unless_stopped(delay, signed_out).await {
                    break true;
                }
                let (outcome, refused) = watch_rate_limit(
                    self.social()
                        .respond_and_expire_notification(NotificationRespondInput {
                            owner_user_id: vrcx_0_core::owner::OwnerId::new(owner.clone()),
                            endpoint: String::new(),
                            target: dismiss.target.clone(),
                            response_type: "delete".to_string(),
                            response_data: dismiss.response_data.clone(),
                        }),
                )
                .await;
                let (failed, remote_failed) = match outcome {
                    Ok(outcome) => (
                        matches!(
                            outcome.status,
                            NotificationActionStatus::RemoteFailed
                                | NotificationActionStatus::RemoteOkLocalFailed
                        ),
                        outcome.status == NotificationActionStatus::RemoteFailed,
                    ),
                    Err(_) => (true, false),
                };
                // Only a refused request is safe to send again.
                if !(remote_failed && refused) {
                    break failed;
                }
                if attempt >= BATCH_RATE_LIMIT_BACKOFF.max_retries() {
                    rate_limited = true;
                    break true;
                }
                attempt += 1;
            };
            if failed {
                tracing::warn!(%id, "failed to dismiss notification");
                if dismiss.unseen && !rate_limited {
                    fallback.push(vrcx_0_application::social::NotificationMarkSeenBatchItem {
                        id: dismiss.target.id,
                        version: dismiss.target.version,
                    });
                } else {
                    failed_ids.push(id);
                }
            }
            progress.active_id.clear();
            progress.done += 1;
            event_bus.emit(progress.clone());
        }

        if rate_limited {
            progress.queued_ids.clear();
            progress.done = progress.total;
            event_bus.emit(progress.clone());
            failed_ids.extend(fallback.into_iter().map(|item| item.id));
        } else if !fallback.is_empty() {
            let result = bulk_requests(
                self.mark_notifications_seen_batch(NotificationMarkSeenBatchInput {
                    items: fallback,
                }),
            )
            .await?;
            collect_failures(result, &mut failed_ids);
        }
        self.refresh_tray_notification();
        Ok(NotificationMarkAllSeenResult { failed_ids })
    }

    pub async fn sync_notifications(
        &self,
    ) -> Result<vrcx_0_application::social::NotificationSyncOutcome> {
        let expected_scope = self.require_active_scope("Batch action")?;
        let result = vrcx_0_application::social::sync_notifications(
            &vrcx_0_application::social::NotificationSyncDeps::new(
                &self.notification_sync,
                self.runtime.desktop_assembly().auth_scope(),
                expected_scope,
            ),
        )
        .await?;
        self.refresh_tray_notification();
        Ok(result)
    }

    pub fn send_test_notification(&self, message: &str) {
        self.desktop
            .services
            .activity_router()
            .deliver_test_notification(message);
    }

    pub fn notification_activity_filter_profiles(
        &self,
    ) -> vrcx_0_application_activity::notification::NotificationActivityFilterProfiles {
        self.runtime
            .desktop_assembly()
            .notification_activity_filter_profiles()
    }

    pub fn set_notification_activity_filters(
        &self,
        input: vrcx_0_application_activity::notification::NotificationActivityFiltersSetInput,
    ) -> Result<vrcx_0_application_activity::notification::ActivityFilterProfile> {
        let profile = self
            .runtime
            .desktop_assembly()
            .set_notification_activity_filters(input)?;
        self.desktop.vr_overlay_runtime.reconcile_current();
        Ok(profile)
    }

    pub fn set_frontend_tray_notification(&self, notify: bool) {
        self.desktop.services.set_frontend_tray_notification(notify);
    }

    pub fn refresh_tray_notification(&self) {
        self.desktop.services.refresh_tray_notification();
    }

    pub async fn send_test_webhook(
        &self,
        url: String,
        format: vrcx_0_application_activity::notification::NotificationWebhookFormat,
        payload: Value,
    ) -> Result<vrcx_0_application_activity::notification::WebhookDeliveryOutcome> {
        let url = if format
            == vrcx_0_application_activity::notification::NotificationWebhookFormat::Discord
        {
            vrcx_0_application_activity::notification::discord_webhook_url_with_wait(&url)
        } else {
            url
        };
        vrcx_0_application_activity::notification::send_json_webhook_with_retry(
            &self.webhook_transport,
            &url,
            payload,
        )
        .await
        .map_err(|error| vrcx_0_application_core::Error::Custom(error.to_string()).into())
    }

    pub fn webhook_delivery_snapshot(
        &self,
    ) -> vrcx_0_application_activity::notification::WebhookDeliverySnapshot {
        self.runtime.desktop_assembly().webhook_delivery_snapshot()
    }

    pub fn notification_do_not_disturb_snapshot(&self) -> NotificationDoNotDisturbSnapshot {
        self.desktop
            .services
            .notification_do_not_disturb()
            .snapshot()
    }

    pub fn set_notification_do_not_disturb_mode(
        &self,
        mode: NotificationDoNotDisturbMode,
    ) -> Result<NotificationDoNotDisturbSnapshot> {
        let snapshot = self
            .desktop
            .services
            .notification_do_not_disturb()
            .set_mode(mode)?;
        if snapshot.mode != NotificationDoNotDisturbMode::Off {
            self.desktop.vr_overlay_runtime.clear_hmd_notifications();
        }
        Ok(snapshot)
    }
}
