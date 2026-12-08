//! `useWorldDialogData`'s file analysis (`getFileAnalysisForUnityPackages`):
//! VRChat's analysis of the world's newest analysable package per platform,
//! for the sizes the header and the Info tab show and the JSON tab's
//! analysis block. The avatar dialog's logic does the picking and the
//! reading of the replies.

use gpui::Context;
use serde_json::{Map, Value};

use super::WorldDialog;
use crate::dialogs::avatar::performance_data::{
    analysis_outcome, collect_requests, package_unity_version, Outcome,
};

/// `fileAnalysisSizeForPlatform`: the `_fileSize` of the platform's
/// analysis (`PC` is `standalonewindows`, `Quest` and `Android` are
/// `android`), empty when there is none.
pub(super) fn size_for_platform(analysis: &Map<String, Value>, platform: &str) -> String {
    let key = match platform {
        "PC" => "standalonewindows",
        "Quest" | "Android" => "android",
        "iOS" => "ios",
        _ => return String::new(),
    };
    analysis
        .get(key)
        .and_then(|a| a.get("_fileSize"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

impl WorldDialog {
    /// Loads the analysis of the world on show (every platform at once);
    /// a newer call drops the answer of an older one.
    pub(super) fn load_analysis(&mut self, cx: &mut Context<Self>) {
        self.analysis_generation += 1;
        let generation = self.analysis_generation;
        self.analysis = Map::new();
        let packages = self
            .world
            .as_ref()
            .and_then(|w| w.get("unityPackages"))
            .cloned();
        // Without the SDK's Unity version this is a superset of the final
        // requests: enough to know whether to ask at all.
        if collect_requests(packages.as_ref(), "").is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let wanted = self.profile_id.clone();
        cx.spawn(async move |this, cx| {
            let records = backend
                .call_async(move |h| async move {
                    let sdk = match h.vrchat_config().get().await {
                        Ok(r) => serde_json::from_str::<Value>(&r.data)
                            .map(|c| package_unity_version(&c))
                            .unwrap_or_default(),
                        Err(_) => String::new(),
                    };
                    let mut records = Map::new();
                    for request in collect_requests(packages.as_ref(), &sdk) {
                        let Ok(reply) = h
                            .vrchat_remote()
                            .file_analysis(
                                request.file_id.clone(),
                                request.version,
                                request.variant.clone(),
                            )
                            .await
                        else {
                            continue;
                        };
                        if let Outcome::Record(record) = analysis_outcome(reply.status, &reply.data)
                        {
                            records.insert(request.platform.clone(), record);
                        }
                    }
                    records
                })
                .await;
            let _ = this.update(cx, |d, cx| {
                if d.analysis_generation != generation || d.profile_id != wanted {
                    return;
                }
                d.analysis = records.unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sizes_come_from_the_platforms_analysis() {
        let analysis = json!({
            "standalonewindows": { "_fileSize": "12.50 MB" },
            "android": { "_fileSize": "8.00 MB" },
        });
        let analysis = analysis.as_object().unwrap();
        assert_eq!(size_for_platform(analysis, "PC"), "12.50 MB");
        assert_eq!(size_for_platform(analysis, "Quest"), "8.00 MB");
        assert_eq!(size_for_platform(analysis, "Android"), "8.00 MB");
        assert_eq!(size_for_platform(analysis, "iOS"), "");
        assert_eq!(size_for_platform(analysis, "Other"), "");
    }
}
