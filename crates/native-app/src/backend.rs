//! The desktop runtime the WebView app runs on (`src-tauri`'s `AppState`),
//! booted without Tauri: the same `DesktopRuntimeHostState`, its services
//! and auto-login, with runtime events sent to the UI over a channel.

use std::future::Future;
use std::sync::{Arc, Weak};

use serde_json::Value;
use tokio::sync::mpsc;
use vrcx_0_application_core::{
    RuntimeEventSink, RuntimeTask, RuntimeTaskExecutor, RuntimeTaskHandle,
    RuntimeVrchatAuthFailurePayload, TaskJoinFuture, TokioTaskHandle,
};
use vrcx_0_platform::app_paths::resolve_app_data_dir;
use vrcx_0_runtime_host_desktop::{
    DesktopRuntimeHostOptions, DesktopRuntimeHostState, RuntimeHostActions,
};

/// A runtime event: its name and JSON payload, as the WebView receives it.
pub type Event = (String, Value);

/// Boxed work for the runtime's blocking pool (see `Backend::spawn_blocking_job`).
type HostJob = Box<dyn FnOnce(&DesktopRuntimeHostState) + Send>;
/// A boxed task for the runtime (see `Backend::spawn_task`).
type HostTask = std::pin::Pin<Box<dyn Future<Output = ()> + Send>>;

/// The running backend. Cheap to clone.
#[derive(Clone)]
pub struct Backend {
    host: Arc<DesktopRuntimeHostState>,
    runtime: tokio::runtime::Handle,
    /// Where downloaded images are kept between runs.
    pub image_cache_dir: std::path::PathBuf,
    /// The cookie-less client for `PUBLIC_IMAGE_HOSTS`, built on first use.
    public_images: Arc<std::sync::OnceLock<Result<reqwest::Client, String>>>,
}

impl Backend {
    /// Boots the runtime like `src-tauri`'s setup (`AppState::new`,
    /// `start_host_services`) and returns it with its event stream.
    pub fn boot() -> Result<(Self, mpsc::UnboundedReceiver<Event>), String> {
        Self::boot_with(true)
    }

    /// [`Self::boot`] on the profile's data alone: nothing watches the game,
    /// its logs or this computer, and no local server starts.
    #[cfg(feature = "harness")]
    pub fn boot_data_only() -> Result<(Self, mpsc::UnboundedReceiver<Event>), String> {
        Self::boot_with(false)
    }

    fn boot_with(services: bool) -> Result<(Self, mpsc::UnboundedReceiver<Event>), String> {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        // The workspace's thread policy (2-8 workers, 64 blocking), as
        // `src-tauri` uses: tokio's default is a worker per logical CPU.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(vrcx_0_application_core::recommended_tokio_worker_threads())
            .max_blocking_threads(vrcx_0_application_core::recommended_tokio_max_blocking_threads())
            .thread_name("vrcx-0-native-runtime")
            .enable_all()
            .build()
            .map_err(|e| format!("async runtime: {e}"))?;
        let handle = runtime.handle().clone();
        // The runtime lives as long as the process.
        std::thread::Builder::new()
            .name("vrcx-0-native-runtime-keeper".into())
            .spawn(move || runtime.block_on(std::future::pending::<()>()))
            .map_err(|e| format!("runtime thread: {e}"))?;

        let _guard = handle.enter();
        let app_data_dir = resolve_app_data_dir().map_err(|e| format!("data directory: {e}"))?;
        let image_cache_dir = app_data_dir.current_dir.join("native-image-cache");
        let updater_port = Arc::new(crate::platform::updater::NativeUpdaterPort::new(
            &app_data_dir.current_dir.join("native-cache"),
            crate::platform::app_version(),
        ));
        let executor = Arc::new(HandleExecutor(handle.clone()));
        let host = DesktopRuntimeHostState::new(DesktopRuntimeHostOptions {
            realtime_origin: "http://tauri.localhost".into(),
            launched_from_autostart: crate::platform::launch::launched_from_autostart(),
            app_data_dir,
            app_version: crate::platform::app_version().into(),
            // `app_update_build_label` / `_badge` / `_check_disabled` of
            // src-tauri's setup, with the native gate on top.
            app_update_build_label: crate::platform::app_update::build_label(),
            app_update_build_badge: option_env!("VRCX_0_BUILD_BADGE")
                .unwrap_or("")
                .trim()
                .to_string(),
            app_update_check_disabled: crate::platform::app_update::update_check_disabled(),
            updater_port: updater_port.clone(),
            database_maintenance_cache_dir: None,
            task_executor: executor,
        })
        .map_err(|e| format!("runtime: {e}"))?;
        let host = Arc::new(host);

        let (tx, rx) = mpsc::unbounded_channel();
        host.set_runtime_event_sink(ChannelSink(tx));
        host.set_runtime_host_actions(NativeHostActions {
            host: Arc::downgrade(&host),
            runtime: handle.clone(),
        });
        host.set_notification_desktop_notifier(Arc::new(
            crate::platform::desktop_notifier::NativeDesktopNotifier,
        ));
        if services {
            host.start_telemetry_runtime();
            host.start_data_services();
            host.start_game_services();
            host.start_desktop_services();
        }
        // The installer exits the process: stop the runtime first, as
        // `Backend::shutdown` does on a normal quit.
        let (hook_host, hook_runtime) = (host.clone(), handle.clone());
        updater_port.set_before_exit(move || stop_for_exit(&hook_host, &hook_runtime));
        Ok((
            Self {
                host,
                runtime: handle,
                image_cache_dir,
                public_images: Default::default(),
            },
            rx,
        ))
    }

    /// `stop_runtime_services` on exit: stops the runtime after flushing
    /// telemetry and leaving the feed logger. Blocks until done.
    pub fn shutdown(&self) {
        let (host, runtime) = (self.host.clone(), self.runtime.clone());
        let worker = std::thread::spawn(move || stop_for_exit(&host, &runtime));
        let _ = worker.join();
    }

    /// Runs `f` on the runtime (blocking calls go to its blocking pool) and
    /// resolves with its result; await it from GPUI. `None` if `f` panicked.
    #[cfg_attr(feature = "harness", track_caller)]
    pub fn call<T, F>(&self, f: F) -> impl Future<Output = Option<T>>
    where
        T: Send + 'static,
        F: FnOnce(&DesktopRuntimeHostState) -> T + Send + 'static,
    {
        #[cfg(feature = "harness")]
        let timed = crate::harness::perf::Call::start();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.spawn_blocking_job(Box::new(move |host| {
            #[cfg(feature = "harness")]
            let _timed = timed;
            let _ = tx.send(f(host));
        }));
        async move { rx.await.ok() }
    }

    /// Runs `f` on the runtime without waiting for it (a write whose result
    /// nobody reads).
    pub fn fire<T, F>(&self, f: F)
    where
        T: Send + 'static,
        F: FnOnce(&DesktopRuntimeHostState) -> T + Send + 'static,
    {
        self.spawn_blocking_job(Box::new(move |host| {
            f(host);
        }));
    }

    /// Runs an async call on the runtime; await it from GPUI. `None` if it
    /// panicked.
    #[cfg_attr(feature = "harness", track_caller)]
    pub fn call_async<T, F, Fut>(&self, f: F) -> impl Future<Output = Option<T>>
    where
        T: Send + 'static,
        F: FnOnce(Arc<DesktopRuntimeHostState>) -> Fut + Send + 'static,
        Fut: Future<Output = T> + Send + 'static,
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let host = self.host.clone();
        #[cfg(feature = "harness")]
        let timed = crate::harness::perf::Call::start();
        self.spawn_task(Box::pin(async move {
            #[cfg(feature = "harness")]
            let _timed = timed;
            let _ = tx.send(f(host).await);
        }));
        async move { rx.await.ok() }
    }

    // `call`, `fire` and `call_async` hand tokio boxed work through these two
    // non-generic functions, so tokio's task machinery (harness, waker,
    // unwinding, per scheduler) is compiled once instead of once per call
    // site (~1,200 sites). The result comes back on a oneshot channel; a
    // panic drops the sender, which resolves the caller with `None`.
    fn spawn_blocking_job(&self, job: HostJob) {
        let host = self.host.clone();
        drop(self.runtime.spawn_blocking(move || job(&host)));
    }

    fn spawn_task(&self, task: HostTask) {
        drop(self.runtime.spawn(task));
    }
}

/// Stops the runtime after flushing telemetry and leaving the feed logger.
fn stop_for_exit(host: &DesktopRuntimeHostState, runtime: &tokio::runtime::Handle) {
    let _guard = runtime.enter();
    host.stop_for_application_exit("application-exit", || {
        runtime.block_on(async {
            host.shutdown_telemetry_flush().await;
            host.leave_feed_logger().await;
        });
    });
}

/// `http(s)` images for the kit's `RemoteImages`, through the backend's
/// VRChat web client on its own runtime.
/// Hosts the web UI loads straight into `<img>` (the default emoji files)
/// but the shared image fetcher refuses: it keeps VRCX's exact allowlist.
/// Fetched here without cookies.
const PUBLIC_IMAGE_HOSTS: &[&str] = &["wiki-files.vrchat.com"];

fn is_public_image(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| {
        url.scheme() == "https"
            && url
                .host_str()
                .is_some_and(|host| PUBLIC_IMAGE_HOSTS.contains(&host))
    })
}

fn public_image_client(proxy: Option<String>) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .read_timeout(std::time::Duration::from_secs(30));
    if let Some(proxy) = proxy.filter(|p| !p.trim().is_empty()) {
        let proxy = vrcx_0_core::proxy::with_remote_dns(&proxy);
        builder = builder.proxy(reqwest::Proxy::all(proxy.as_ref()).map_err(|e| e.to_string())?);
    }
    builder.build().map_err(|e| e.to_string())
}

impl vrcx_0_native_kit::images::ImageFetch for Backend {
    fn fetch(&self, url: &str) -> vrcx_0_native_kit::images::FetchFuture {
        let (host, url) = (self.host.clone(), url.to_string());
        let task = if is_public_image(&url) {
            let client = self
                .public_images
                .get_or_init(|| public_image_client(host.proxy_url().map(str::to_owned)))
                .clone();
            self.runtime.spawn(async move {
                let response = client?
                    .get(url)
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .map_err(|e| e.to_string())?;
                response
                    .bytes()
                    .await
                    .map(|bytes| bytes.to_vec())
                    .map_err(|e| e.to_string())
            })
        } else {
            self.runtime
                .spawn(async move { host.fetch_image(&url).await.map_err(|e| e.to_string()) })
        };
        Box::pin(async move { task.await.map_err(|e| e.to_string())? })
    }
}

struct ChannelSink(mpsc::UnboundedSender<Event>);

impl RuntimeEventSink for ChannelSink {
    fn emit(&self, event: &str, payload: Value) {
        let _ = self.0.send((event.to_string(), payload));
    }
}

/// Tray and window actions the runtime asks for, forwarded to `platform`.
struct NativeHostActions {
    /// Weak: the host owns these actions.
    host: Weak<DesktopRuntimeHostState>,
    runtime: tokio::runtime::Handle,
}

impl RuntimeHostActions for NativeHostActions {
    fn focus_main_window(&self) {
        crate::platform::request_focus();
    }
    fn set_tray_icon_notification(&self, notify: bool) {
        crate::platform::request_tray_notify(notify);
    }
    fn vrchat_auth_failed(&self, failure: &RuntimeVrchatAuthFailurePayload) {
        tracing::warn!(?failure, "VRChat authentication failed");
        if let Some(host) = self.host.upgrade() {
            crate::platform::auth_failure::handle(&host, &self.runtime, failure);
        }
    }
    fn refresh_tray_menu(&self) {
        crate::platform::request_tray_refresh();
    }
    fn open_activity_target(
        &self,
        action: vrcx_0_runtime_host_desktop::notification::DesktopNotificationAction,
    ) {
        crate::platform::notification_activation::queue(action);
    }
}

/// `RuntimeTaskExecutor` on the runtime's handle (tasks may be spawned from
/// the UI thread, outside the runtime).
struct HandleExecutor(tokio::runtime::Handle);

impl RuntimeTaskExecutor for HandleExecutor {
    fn spawn(&self, task: RuntimeTask) -> Box<dyn RuntimeTaskHandle> {
        Box::new(TokioTaskHandle::new(self.0.spawn(task), block_on_task))
    }
}

fn block_on_task(future: TaskJoinFuture<'_>) -> Option<bool> {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            Some(tokio::task::block_in_place(|| handle.block_on(future)))
        }
        _ => None,
    }
}

/// VRCX-0's single-instance mutex: the native app and VRCX-0 share the
/// database and login, so only one may run.
#[cfg(windows)]
pub fn single_instance() -> Option<impl Drop> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    struct Guard(windows_sys::Win32::Foundation::HANDLE);
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                windows_sys::Win32::System::Threading::ReleaseMutex(self.0);
                CloseHandle(self.0);
            }
        }
    }
    let name: Vec<u16> = r"Local\VRCX-0.App.SingleInstanceGuard"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
    if handle.is_null() {
        return None;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(handle) };
        return None;
    }
    Some(Guard(handle))
}

#[cfg(not(windows))]
pub fn single_instance() -> Option<()> {
    Some(())
}

#[cfg(test)]
mod tests {
    use super::is_public_image;

    #[test]
    fn only_https_wiki_files_skip_the_shared_fetcher() {
        assert!(is_public_image("https://wiki-files.vrchat.com/ZZZZ.webp"));
        assert!(!is_public_image("http://wiki-files.vrchat.com/ZZZZ.webp"));
        assert!(!is_public_image(
            "https://wiki-files.vrchat.com.evil.test/a.webp"
        ));
        assert!(!is_public_image("https://api.vrchat.cloud/api/1/file/x/1"));
    }
}
