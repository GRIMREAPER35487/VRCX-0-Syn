//! The native app's `UpdaterPort`: what `src-tauri`'s `TauriUpdaterPort`
//! (`bootstrap/adapters.rs`) does through `tauri-plugin-updater`, without
//! Tauri.
//!
//! - Manifest: the updater JSON (`version` or `name`, `notes`, `pub_date`,
//!   and either `platforms[target].{url,signature}` (static) or a top level
//!   `url` + `signature` (dynamic)), fetched with the connect and read
//!   timeouts and the optional proxy.
//! - A release is an update only when its version equals the expected one
//!   (the `version_comparator` the Tauri port sets); `allow_downgrades` only
//!   lifts the "expected must be newer than current" check.
//! - The artifact is verified against the minisign public key of
//!   `tauri.conf.json` (`plugins.updater.pubkey`), cached at
//!   `<cache>/updates/vrcx-update-<version>.bin` and reused when it still
//!   verifies; older artifacts are removed at startup.
//! - Install (Windows NSIS): the installer is written to a temp directory
//!   and started with `/P /UPDATE /R /ARGS <args>` through `ShellExecuteW`,
//!   then the process exits (after the before-exit hook, the counterpart of
//!   the Tauri port's `on_before_exit`).

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use serde::Deserialize;
use vrcx_0_application_core::{
    Error, Result, UpdaterCheckRequest, UpdaterDownloadOutcome, UpdaterDownloadProgress,
    UpdaterInstallHandle, UpdaterMetadata, UpdaterPort, UpdaterProgressCallback,
};
use vrcx_0_core::proxy::with_remote_dns;

/// `plugins.updater.pubkey` of `src-tauri/tauri.conf.json` (a public key).
const UPDATER_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEIwQTA3NTFDOTAxM0E3MjYKUldRbXB4T1FISFdnc0dXNWJhUEVNUVNNcm5ubytmR3lEdTBCUzJPUFY0dHpLcW1UdldwUFB4OWEK";

const UPDATER_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const UPDATER_READ_TIMEOUT: Duration = Duration::from_secs(30);
const UPDATE_ARTIFACT_PREFIX: &str = "vrcx-update-";
const UPDATE_ARTIFACT_SUFFIX: &str = ".bin";
const UPDATER_USER_AGENT: &str = concat!("vrcx-0-native-updater/", env!("CARGO_PKG_VERSION"));

type BeforeExit = Arc<dyn Fn() + Send + Sync>;

pub struct NativeUpdaterPort {
    cache_dir: PathBuf,
    before_exit: OnceLock<BeforeExit>,
}

impl NativeUpdaterPort {
    /// `cache_base` is the directory the app keeps its caches in; the
    /// artifacts live in `<cache_base>/updates`. Removes artifacts that are
    /// not newer than `current_version` (the Tauri port's startup cleanup).
    pub fn new(cache_base: &Path, current_version: &str) -> Self {
        let cache_dir = cache_base.join("updates");
        match semver::Version::parse(current_version) {
            Ok(version) => cleanup_update_cache_dir(&cache_dir, &version),
            Err(error) => tracing::warn!(
                error = %error,
                "failed to parse the app version during update cache cleanup"
            ),
        }
        Self {
            cache_dir,
            before_exit: OnceLock::new(),
        }
    }

    /// The hook run right before the installer is started and the process
    /// exits (the Tauri port stops the runtime services and cleans up the
    /// app there). Set once, after the runtime exists.
    pub fn set_before_exit(&self, hook: impl Fn() + Send + Sync + 'static) {
        let _ = self.before_exit.set(Arc::new(hook));
    }
}

struct PendingUpdate {
    update: ResolvedUpdate,
    artifact_path: PathBuf,
    before_exit: Option<BeforeExit>,
}

// ---- Manifest ----------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct PlatformEntry {
    url: reqwest::Url,
    signature: String,
}

#[derive(Clone, Debug)]
struct RemoteRelease {
    version: semver::Version,
    notes: Option<String>,
    /// The raw `pub_date` string (the Tauri port reports `raw_json.pub_date`).
    pub_date: Option<String>,
    /// Every platform, keyed by updater target; `None` for a dynamic answer
    /// (the endpoint resolved the platform itself, so it cannot say which
    /// build its installer is).
    platforms: Option<std::collections::HashMap<String, PlatformEntry>>,
}

#[derive(Deserialize)]
struct RawPlatform {
    url: reqwest::Url,
    signature: String,
}

#[derive(Deserialize)]
struct RawRelease {
    #[serde(alias = "name")]
    version: String,
    notes: Option<String>,
    pub_date: Option<String>,
    platforms: Option<std::collections::HashMap<String, RawPlatform>>,
    url: Option<reqwest::Url>,
    signature: Option<String>,
}

fn parse_release(bytes: &[u8]) -> std::result::Result<RemoteRelease, String> {
    let raw: RawRelease = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let version = semver::Version::parse(raw.version.trim_start_matches('v'))
        .map_err(|error| error.to_string())?;
    // `pub_date` must be RFC 3339 when present, like the plugin requires.
    if let Some(date) = &raw.pub_date {
        chrono::DateTime::parse_from_rfc3339(date)
            .map_err(|error| format!("invalid value for `pub_date`: {error}"))?;
    }
    let platforms = match raw.platforms {
        Some(platforms) => Some(
            platforms
                .into_iter()
                .map(|(target, platform)| {
                    (
                        target,
                        PlatformEntry {
                            url: platform.url,
                            signature: platform.signature,
                        },
                    )
                })
                .collect(),
        ),
        None => {
            // A dynamic answer must still be well formed, like the plugin
            // requires.
            raw.url
                .ok_or("the `url` field was not set on the updater response")?;
            raw.signature
                .ok_or("the `signature` field was not set on the updater response")?;
            None
        }
    };
    Ok(RemoteRelease {
        version,
        notes: raw.notes,
        pub_date: raw.pub_date,
        platforms,
    })
}

#[derive(Clone, Debug)]
struct ResolvedUpdate {
    current_version: String,
    version: String,
    date: Option<String>,
    body: Option<String>,
    download_url: reqwest::Url,
    signature: String,
    proxy: Option<String>,
}

impl ResolvedUpdate {
    fn metadata(&self) -> UpdaterMetadata {
        UpdaterMetadata {
            current_version: self.current_version.clone(),
            version: self.version.clone(),
            date: self.date.clone(),
            body: self.body.clone(),
        }
    }

    fn verify(&self, bytes: &[u8]) -> std::result::Result<(), String> {
        verify_signature(bytes, &self.signature, UPDATER_PUBKEY, &self.version, false)
    }
}

/// The comparison the Tauri port installs: the release is the update iff
/// its version is exactly the expected one.
fn is_expected_release(expected: &semver::Version, release: &RemoteRelease) -> bool {
    &release.version == expected
}

/// The request checks `find_update` does before any network access.
fn parse_versions(request: &UpdaterCheckRequest) -> Result<(semver::Version, semver::Version)> {
    let current = semver::Version::parse(&request.current_version)
        .map_err(|error| Error::Custom(format!("Invalid current update version: {error}")))?;
    let expected = semver::Version::parse(&request.expected_version)
        .map_err(|error| Error::Custom(format!("Invalid expected update version: {error}")))?;
    if !request.allow_downgrades && expected <= current {
        return Err(Error::Custom(
            "Expected update version must be newer than the current version.".into(),
        ));
    }
    Ok((current, expected))
}

/// The manifest entry the native build installs from: the runtime's target
/// with `-native` before the channel (`windows-x86_64-stable` →
/// `windows-x86_64-native-stable`). The release manifests key the WebView
/// build's installer by the plain target, so a native install never picks
/// it up; a release that ships no native installer is no update.
pub fn native_target(target: &str) -> String {
    match target.rsplit_once('-') {
        Some((platform, channel)) => format!("{platform}-native-{channel}"),
        None => format!("{target}-native"),
    }
}

fn resolve_release(
    release: RemoteRelease,
    current: &semver::Version,
    expected: &semver::Version,
    target: &str,
    proxy: Option<String>,
) -> std::result::Result<Option<ResolvedUpdate>, String> {
    if !is_expected_release(expected, &release) {
        return Ok(None);
    }
    // Only a static manifest says which build an installer is; no native
    // entry (or a dynamic answer) means no native installer to install.
    let entry = release
        .platforms
        .as_ref()
        .and_then(|platforms| platforms.get(&native_target(target)));
    let Some(entry) = entry else {
        return Ok(None);
    };
    Ok(Some(ResolvedUpdate {
        current_version: current.to_string(),
        version: release.version.to_string(),
        date: release.pub_date.clone(),
        body: release.notes.clone(),
        download_url: entry.url.clone(),
        signature: entry.signature.clone(),
        proxy,
    }))
}

fn build_client(proxy: Option<&str>) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .user_agent(UPDATER_USER_AGENT)
        .connect_timeout(UPDATER_CONNECT_TIMEOUT)
        .read_timeout(UPDATER_READ_TIMEOUT);
    if let Some(proxy_url) = proxy.filter(|value| !value.trim().is_empty()) {
        let proxy_url = with_remote_dns(proxy_url);
        let parsed: reqwest::Url = proxy_url
            .parse()
            .map_err(|error| Error::Custom(format!("Invalid update proxy URL: {error}")))?;
        let proxy = reqwest::Proxy::all(parsed.as_str())
            .map_err(|error| Error::Custom(format!("Invalid update proxy URL: {error}")))?;
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(|error| Error::Custom(format!("Failed to initialize updater: {error}")))
}

async fn find_update(request: &UpdaterCheckRequest) -> Result<Option<ResolvedUpdate>> {
    let endpoint = vrcx_0_host_desktop::updater_policy::validate_update_request(
        &request.manifest_url,
        &request.target,
    )
    .map_err(|error| Error::Custom(error.to_string()))?;
    let (current, expected) = parse_versions(request)?;
    let proxy = request
        .proxy
        .clone()
        .filter(|value| !value.trim().is_empty());
    let client = build_client(proxy.as_deref())?;

    let fail = |error: String| Error::Custom(format!("Failed to check for updates: {error}"));
    let response = client
        .get(endpoint.as_str())
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|error| fail(error.to_string()))?;
    if !response.status().is_success() {
        return Err(fail(
            "Could not fetch a valid release JSON from the remote".into(),
        ));
    }
    if response.status() == reqwest::StatusCode::NO_CONTENT {
        return Ok(None);
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| fail(error.to_string()))?;
    let release = parse_release(&bytes).map_err(fail)?;
    resolve_release(release, &current, &expected, &request.target, proxy).map_err(fail)
}

// ---- Signature ---------------------------------------------------------

fn base64_to_string(value: &str) -> std::result::Result<String, String> {
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(value)
        .map_err(|error| error.to_string())?;
    String::from_utf8(decoded).map_err(|_| "signature is not valid UTF-8".to_string())
}

fn signed_version(trusted_comment: &str) -> Option<&str> {
    trusted_comment
        .split('\t')
        .find_map(|field| field.strip_prefix("version:"))
}

fn verify_signed_version(
    trusted_comment: &str,
    announced_version: &str,
    require_signed_version: bool,
) -> std::result::Result<(), String> {
    let Some(signed) = signed_version(trusted_comment) else {
        return if require_signed_version {
            Err("the signature does not carry a signed version".into())
        } else {
            Ok(())
        };
    };
    let matches = match (
        semver::Version::parse(signed.trim_start_matches('v')),
        semver::Version::parse(announced_version.trim_start_matches('v')),
    ) {
        (Ok(signed), Ok(announced)) => signed == announced,
        _ => signed == announced_version,
    };
    if matches {
        Ok(())
    } else {
        Err(format!(
            "the artifact was signed for version {signed}, not {announced_version}"
        ))
    }
}

fn verify_signature(
    data: &[u8],
    release_signature: &str,
    pub_key: &str,
    announced_version: &str,
    require_signed_version: bool,
) -> std::result::Result<(), String> {
    let public_key = minisign_verify::PublicKey::decode(&base64_to_string(pub_key)?)
        .map_err(|error| error.to_string())?;
    let signature = minisign_verify::Signature::decode(&base64_to_string(release_signature)?)
        .map_err(|error| error.to_string())?;
    public_key
        .verify(data, &signature, true)
        .map_err(|error| error.to_string())?;
    // Only after `verify` is the trusted comment authenticated.
    verify_signed_version(
        signature.trusted_comment(),
        announced_version,
        require_signed_version,
    )
}

// ---- Cache -------------------------------------------------------------

fn update_artifact_path(cache_dir: &Path, version: &str) -> PathBuf {
    let safe_version: String = version
        .chars()
        .take(128)
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect();
    let safe_version = if safe_version.is_empty() {
        "unknown"
    } else {
        &safe_version
    };
    cache_dir.join(format!(
        "{UPDATE_ARTIFACT_PREFIX}{safe_version}{UPDATE_ARTIFACT_SUFFIX}"
    ))
}

fn cached_artifact_version(path: &Path) -> Option<semver::Version> {
    let name = path.file_name()?.to_str()?;
    let version = name
        .strip_prefix(UPDATE_ARTIFACT_PREFIX)?
        .strip_suffix(UPDATE_ARTIFACT_SUFFIX)?;
    semver::Version::parse(version).ok()
}

fn remove_cache_entry(path: &Path) {
    let result = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    if let Err(error) = result {
        if error.kind() != ErrorKind::NotFound {
            tracing::warn!(
                path = %path.display(),
                error = %error,
                "failed to remove cached update entry"
            );
        }
    }
}

fn remove_cache_entries_except(cache_dir: &Path, keep: impl Fn(&Path) -> bool) {
    let entries = match fs::read_dir(cache_dir) {
        Ok(entries) => entries,
        Err(error) => {
            if error.kind() != ErrorKind::NotFound {
                tracing::warn!(
                    path = %cache_dir.display(),
                    error = %error,
                    "failed to read update cache directory"
                );
            }
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !keep(&path) {
            remove_cache_entry(&path);
        }
    }
}

fn cleanup_update_cache_dir(cache_dir: &Path, current_version: &semver::Version) {
    remove_cache_entries_except(cache_dir, |path| {
        path.is_file()
            && cached_artifact_version(path).is_some_and(|version| &version > current_version)
    });
}

async fn read_cached_update_artifact(update: &ResolvedUpdate, artifact_path: &Path) -> bool {
    let Ok(bytes) = tokio::fs::read(artifact_path).await else {
        return false;
    };
    match update.verify(&bytes) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(
                path = %artifact_path.display(),
                error = %error,
                "discarding cached update artifact that failed verification"
            );
            remove_cache_entry(artifact_path);
            false
        }
    }
}

async fn persist_update_artifact(artifact_path: &Path, bytes: &[u8]) -> Result<()> {
    let partial_path = artifact_path.with_extension("part");
    let written = match tokio::fs::write(&partial_path, bytes).await {
        Ok(()) => tokio::fs::rename(&partial_path, artifact_path).await,
        Err(error) => Err(error),
    };
    written.map_err(|error| {
        remove_cache_entry(&partial_path);
        Error::Custom(format!(
            "Failed to persist downloaded update artifact: {error}"
        ))
    })
}

async fn read_verified_update_artifact(
    update: &ResolvedUpdate,
    artifact_path: &Path,
) -> Result<Vec<u8>> {
    let bytes = tokio::fs::read(artifact_path).await.map_err(|error| {
        Error::UpdateArtifactInvalid(format!("cached update file could not be read: {error}"))
    })?;
    if let Err(error) = update.verify(&bytes) {
        remove_cache_entry(artifact_path);
        return Err(Error::UpdateArtifactInvalid(format!(
            "cached update file failed signature verification: {error}"
        )));
    }
    Ok(bytes)
}

// ---- Download ----------------------------------------------------------

async fn download_artifact(
    update: &ResolvedUpdate,
    on_progress: UpdaterProgressCallback,
) -> Result<Vec<u8>> {
    let fail = |error: String| Error::Custom(format!("Failed to download update: {error}"));
    let client = build_client(update.proxy.as_deref())?;
    let mut response = client
        .get(update.download_url.clone())
        .header(reqwest::header::ACCEPT, "application/octet-stream")
        .send()
        .await
        .map_err(|error| fail(error.to_string()))?;
    if !response.status().is_success() {
        return Err(fail(format!(
            "Download request failed with status: {}",
            response.status()
        )));
    }
    let content_length: Option<u64> = response
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok());

    let mut buffer = Vec::new();
    let mut first_chunk = true;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| fail(error.to_string()))?
    {
        if first_chunk {
            first_chunk = false;
            on_progress(UpdaterDownloadProgress::Started { content_length });
        }
        on_progress(UpdaterDownloadProgress::Progress {
            chunk_length: chunk.len(),
        });
        buffer.extend_from_slice(&chunk);
    }
    on_progress(UpdaterDownloadProgress::Finished);
    update.verify(&buffer).map_err(fail)?;
    Ok(buffer)
}

// ---- Install (Windows NSIS) --------------------------------------------

/// `escape_nsis_current_exe_arg`: Windows argument quoting that also quotes
/// `/` so NSIS does not read the argument as one of its own.
fn escape_nsis_current_exe_arg(arg: &str) -> String {
    let quote = arg.chars().any(|c| matches!(c, ' ' | '\t' | '/')) || arg.is_empty();
    let mut out = String::new();
    if quote {
        out.push('"');
    }
    let mut backslashes = 0usize;
    for c in arg.chars() {
        if c == '\\' {
            backslashes += 1;
        } else {
            if c == '"' {
                out.extend(std::iter::repeat_n('\\', backslashes + 1));
            }
            backslashes = 0;
        }
        out.push(c);
    }
    if quote {
        out.extend(std::iter::repeat_n('\\', backslashes));
        out.push('"');
    }
    out
}

/// The NSIS installer parameters of the plugin in `passive` install mode
/// with `restart_after_install`: `/P /UPDATE /R /ARGS <current args>`.
fn nsis_installer_parameters(current_args: &[String]) -> String {
    let mut parts: Vec<String> = vec!["/P".into(), "/UPDATE".into(), "/R".into(), "/ARGS".into()];
    parts.extend(
        current_args
            .iter()
            .map(|arg| escape_nsis_current_exe_arg(arg)),
    );
    parts.join(" ")
}

fn is_windows_exe(bytes: &[u8]) -> bool {
    bytes.len() > 1 && bytes.starts_with(b"MZ")
}

#[cfg(windows)]
fn install_nsis(bytes: &[u8], version: &str, before_exit: Option<&BeforeExit>) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;

    if !is_windows_exe(bytes) {
        return Err(Error::Custom(
            "Failed to install pending update: the update package is not a Windows installer."
                .into(),
        ));
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let temp_dir = std::env::temp_dir().join(format!(
        "vrcx-0-{version}-updater-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir_all(&temp_dir)
        .map_err(|error| Error::Custom(format!("Failed to install pending update: {error}")))?;
    let installer_path = temp_dir.join(format!("vrcx-0-{version}-installer.exe"));
    fs::write(&installer_path, bytes)
        .map_err(|error| Error::Custom(format!("Failed to install pending update: {error}")))?;

    if let Some(hook) = before_exit {
        hook();
    }

    let current_args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let parameters = nsis_installer_parameters(&current_args);
    let wide = |value: &std::ffi::OsStr| -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    };
    let verb = wide(std::ffi::OsStr::new("open"));
    let file = wide(installer_path.as_os_str());
    let parameters = wide(std::ffi::OsStr::new(&parameters));
    // SAFETY: all strings are NUL terminated and outlive the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            parameters.as_ptr(),
            std::ptr::null(),
            SW_SHOW,
        )
    };
    if result as isize <= 32 {
        return Err(Error::Custom(format!(
            "Failed to install pending update: ShellExecute failed with code {}",
            result as isize
        )));
    }
    std::process::exit(0);
}

#[cfg(not(windows))]
fn install_nsis(_bytes: &[u8], _version: &str, _before_exit: Option<&BeforeExit>) -> Result<()> {
    Err(Error::Custom(
        "Failed to install pending update: installing updates is only supported on Windows in the native app."
            .into(),
    ))
}

#[async_trait]
impl UpdaterPort for NativeUpdaterPort {
    async fn check(&self, request: UpdaterCheckRequest) -> Result<Option<UpdaterMetadata>> {
        Ok(find_update(&request)
            .await?
            .as_ref()
            .map(ResolvedUpdate::metadata))
    }

    async fn download(
        &self,
        request: UpdaterCheckRequest,
        on_progress: UpdaterProgressCallback,
    ) -> Result<UpdaterDownloadOutcome> {
        let Some(update) = find_update(&request).await? else {
            return Err(Error::Custom("No installable update was found.".into()));
        };
        let metadata = update.metadata();
        let artifact_path = update_artifact_path(&self.cache_dir, &update.version);
        let before_exit = self.before_exit.get().cloned();
        if read_cached_update_artifact(&update, &artifact_path).await {
            on_progress(UpdaterDownloadProgress::Finished);
            return Ok(UpdaterDownloadOutcome {
                metadata,
                handle: UpdaterInstallHandle(Box::new(PendingUpdate {
                    update,
                    artifact_path,
                    before_exit,
                })),
            });
        }

        let bytes = download_artifact(&update, on_progress).await?;
        tokio::fs::create_dir_all(&self.cache_dir)
            .await
            .map_err(|error| {
                Error::Custom(format!("Failed to create update cache directory: {error}"))
            })?;
        persist_update_artifact(&artifact_path, &bytes).await?;
        drop(bytes);
        remove_cache_entries_except(&self.cache_dir, |path| path == artifact_path);

        Ok(UpdaterDownloadOutcome {
            metadata,
            handle: UpdaterInstallHandle(Box::new(PendingUpdate {
                update,
                artifact_path,
                before_exit,
            })),
        })
    }

    async fn install(&self, handle: UpdaterInstallHandle) -> Result<()> {
        let pending = handle
            .0
            .downcast::<PendingUpdate>()
            .map_err(|_| Error::Custom("Invalid pending update handle.".into()))?;
        let bytes = read_verified_update_artifact(&pending.update, &pending.artifact_path).await?;
        let version = pending.update.version.clone();
        let before_exit = pending.before_exit.clone();
        // Spawns the installer and exits the process on success.
        tokio::task::spawn_blocking(move || install_nsis(&bytes, &version, before_exit.as_ref()))
            .await
            .map_err(|error| Error::Custom(format!("Failed to install pending update: {error}")))?
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "vrcx-0-native-updater-{name}-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create test directory");
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const STATIC_MANIFEST: &str = r#"{
        "version": "v2.1.0",
        "notes": "Fixes",
        "pub_date": "2026-01-02T03:04:05Z",
        "platforms": {
            "windows-x86_64-stable": {
                "url": "https://github.com/o/r/releases/download/v2.1.0/app-setup.exe",
                "signature": "c2ln"
            },
            "windows-x86_64-native-stable": {
                "url": "https://github.com/o/r/releases/download/v2.1.0/native-setup.exe",
                "signature": "bmF0"
            }
        }
    }"#;

    fn request(current: &str, expected: &str, allow_downgrades: bool) -> UpdaterCheckRequest {
        UpdaterCheckRequest {
            manifest_url: String::new(),
            target: "windows-x86_64-stable".into(),
            current_version: current.into(),
            expected_version: expected.into(),
            allow_downgrades,
            proxy: None,
        }
    }

    fn v(text: &str) -> semver::Version {
        semver::Version::parse(text).unwrap()
    }

    #[test]
    fn parses_static_manifest() {
        let release = parse_release(STATIC_MANIFEST.as_bytes()).unwrap();
        assert_eq!(release.version, v("2.1.0"));
        assert_eq!(release.notes.as_deref(), Some("Fixes"));
        assert_eq!(release.pub_date.as_deref(), Some("2026-01-02T03:04:05Z"));
        let entry = &release.platforms.as_ref().unwrap()["windows-x86_64-stable"];
        assert_eq!(entry.signature, "c2ln");
        assert!(entry.url.as_str().ends_with("app-setup.exe"));
    }

    #[test]
    fn parses_dynamic_manifest_and_name_alias() {
        let release = parse_release(
            br#"{"name":"3.0.0","url":"https://example.com/a.exe","signature":"c2ln"}"#,
        )
        .unwrap();
        assert_eq!(release.version, v("3.0.0"));
        // A dynamic release names no platforms.
        assert!(release.platforms.is_none());
    }

    #[test]
    fn rejects_malformed_manifests() {
        assert!(parse_release(b"not json").is_err());
        assert!(parse_release(br#"{"version":"nope","platforms":{}}"#).is_err());
        assert!(parse_release(br#"{"version":"1.0.0"}"#).is_err());
        assert!(parse_release(
            br#"{"version":"1.0.0","url":"https://example.com/a","signature":"s","pub_date":"yesterday"}"#
        )
        .is_err());
    }

    #[test]
    fn selects_the_requested_target() {
        let release = parse_release(STATIC_MANIFEST.as_bytes()).unwrap();
        assert!(!release
            .platforms
            .as_ref()
            .unwrap()
            .contains_key("macos-aarch64-stable"));
        let resolved = resolve_release(
            release.clone(),
            &v("2.0.0"),
            &v("2.1.0"),
            "windows-x86_64-stable",
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(resolved.version, "2.1.0");
        assert_eq!(resolved.current_version, "2.0.0");
        assert_eq!(resolved.date.as_deref(), Some("2026-01-02T03:04:05Z"));
        // The native installer, never the WebView build's.
        assert!(resolved.download_url.as_str().ends_with("native-setup.exe"));
        assert_eq!(resolved.signature, "bmF0");
        // No native installer for the target: no update.
        assert!(
            resolve_release(release, &v("2.0.0"), &v("2.1.0"), "other", None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn native_target_inserts_native_before_the_channel() {
        assert_eq!(
            native_target("windows-x86_64-stable"),
            "windows-x86_64-native-stable"
        );
        assert_eq!(
            native_target("linux-x86_64-appimage-stable"),
            "linux-x86_64-appimage-native-stable"
        );
    }

    #[test]
    fn a_release_without_a_native_installer_is_no_update() {
        let release = parse_release(
            br#"{"version":"2.1.0","platforms":{"windows-x86_64-stable":{"url":"https://github.com/o/r/a.exe","signature":"c2ln"}}}"#,
        )
        .unwrap();
        assert!(resolve_release(
            release,
            &v("2.0.0"),
            &v("2.1.0"),
            "windows-x86_64-stable",
            None
        )
        .unwrap()
        .is_none());
        let dynamic = parse_release(
            br#"{"version":"2.1.0","url":"https://example.com/a.exe","signature":"c2ln"}"#,
        )
        .unwrap();
        assert!(resolve_release(
            dynamic,
            &v("2.0.0"),
            &v("2.1.0"),
            "windows-x86_64-stable",
            None
        )
        .unwrap()
        .is_none());
    }

    #[test]
    fn only_the_expected_version_is_an_update() {
        let release = parse_release(STATIC_MANIFEST.as_bytes()).unwrap();
        assert!(is_expected_release(&v("2.1.0"), &release));
        assert!(!is_expected_release(&v("2.2.0"), &release));
        // Not an update is not an error, even without the target.
        assert!(
            resolve_release(release, &v("2.0.0"), &v("2.2.0"), "other", None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn expected_version_must_be_newer_unless_downgrades_are_allowed() {
        assert!(parse_versions(&request("2.0.0", "2.1.0", false)).is_ok());
        assert!(parse_versions(&request("2.1.0", "2.1.0", false)).is_err());
        assert!(parse_versions(&request("2.1.0", "2.0.0", false)).is_err());
        assert!(parse_versions(&request("2.1.0", "2.0.0", true)).is_ok());
        assert!(parse_versions(&request("bad", "2.0.0", true)).is_err());
        assert!(parse_versions(&request("2.0.0", "bad", true)).is_err());
    }

    #[test]
    fn update_artifact_path_stays_inside_cache_directory() {
        let cache_dir = PathBuf::from("update-cache");
        let path = update_artifact_path(&cache_dir, "../../2.15.0\\payload");
        assert_eq!(path.parent(), Some(cache_dir.as_path()));
        assert_eq!(
            update_artifact_path(&cache_dir, "2.15.0"),
            cache_dir.join("vrcx-update-2.15.0.bin")
        );
        assert_eq!(
            update_artifact_path(&cache_dir, ""),
            cache_dir.join("vrcx-update-unknown.bin")
        );
    }

    #[test]
    fn cached_artifact_version_reads_the_file_name() {
        assert_eq!(
            cached_artifact_version(Path::new("c/vrcx-update-2.15.0.bin")),
            Some(v("2.15.0"))
        );
        assert_eq!(cached_artifact_version(Path::new("c/other.bin")), None);
        assert_eq!(
            cached_artifact_version(Path::new("c/vrcx-update-x.bin")),
            None
        );
    }

    #[test]
    fn cleanup_keeps_only_newer_artifacts() {
        let dir = TestDir::new("cleanup");
        for name in [
            "vrcx-update-2.0.0.bin",
            "vrcx-update-2.1.0.bin",
            "vrcx-update-2.2.0.bin",
            "stray.txt",
            "vrcx-update-2.2.0.part",
        ] {
            fs::write(dir.0.join(name), b"x").unwrap();
        }
        fs::create_dir_all(dir.0.join("nested")).unwrap();
        cleanup_update_cache_dir(&dir.0, &v("2.1.0"));
        assert!(!dir.0.join("vrcx-update-2.0.0.bin").exists());
        assert!(!dir.0.join("vrcx-update-2.1.0.bin").exists());
        assert!(dir.0.join("vrcx-update-2.2.0.bin").exists());
        assert!(!dir.0.join("stray.txt").exists());
        assert!(!dir.0.join("vrcx-update-2.2.0.part").exists());
        assert!(!dir.0.join("nested").exists());
    }

    #[test]
    fn new_port_places_the_cache_under_updates() {
        let dir = TestDir::new("port");
        let updates = dir.0.join("updates");
        fs::create_dir_all(&updates).unwrap();
        fs::write(updates.join("vrcx-update-1.0.0.bin"), b"x").unwrap();
        let port = NativeUpdaterPort::new(&dir.0, "2.0.0");
        assert_eq!(port.cache_dir, updates);
        assert!(!updates.join("vrcx-update-1.0.0.bin").exists());
    }

    #[test]
    fn signed_version_reads_the_trusted_comment() {
        assert_eq!(
            signed_version("timestamp:1\tfile:a.exe\tversion:1.2.3"),
            Some("1.2.3")
        );
        assert_eq!(signed_version("timestamp:1\tfile:a.exe"), None);
    }

    #[test]
    fn signed_version_must_match_the_announced_one() {
        assert!(verify_signed_version("version:1.2.3", "v1.2.3", true).is_ok());
        assert!(verify_signed_version("version:1.2.3", "1.2.4", false).is_err());
        assert!(verify_signed_version("timestamp:1", "1.2.3", false).is_ok());
        assert!(verify_signed_version("timestamp:1", "1.2.3", true).is_err());
    }

    #[test]
    fn signature_verification_fails_for_bad_inputs() {
        let data = b"payload";
        // Not base64.
        assert!(verify_signature(data, "!!!", UPDATER_PUBKEY, "1.0.0", false).is_err());
        // Base64, but not a minisign signature.
        let junk = base64::engine::general_purpose::STANDARD.encode("not a signature");
        assert!(verify_signature(data, &junk, UPDATER_PUBKEY, "1.0.0", false).is_err());
        // A broken public key.
        assert!(verify_signature(data, &junk, "!!!", "1.0.0", false).is_err());
        // The embedded key itself is well formed.
        assert!(
            minisign_verify::PublicKey::decode(&base64_to_string(UPDATER_PUBKEY).unwrap()).is_ok()
        );
    }

    #[test]
    fn resolved_update_rejects_unsigned_bytes() {
        let update = ResolvedUpdate {
            current_version: "1.0.0".into(),
            version: "2.0.0".into(),
            date: None,
            body: None,
            download_url: "https://example.com/a.exe".parse().unwrap(),
            signature: "c2ln".into(),
            proxy: None,
        };
        assert!(update.verify(b"bytes").is_err());
    }

    #[test]
    fn cached_artifact_failing_verification_is_discarded() {
        let dir = TestDir::new("verify");
        let path = dir.0.join("vrcx-update-2.0.0.bin");
        fs::write(&path, b"tampered").unwrap();
        let update = ResolvedUpdate {
            current_version: "1.0.0".into(),
            version: "2.0.0".into(),
            date: None,
            body: None,
            download_url: "https://example.com/a.exe".parse().unwrap(),
            signature: "c2ln".into(),
            proxy: None,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert!(!runtime.block_on(read_cached_update_artifact(&update, &path)));
        assert!(!path.exists());

        fs::write(&path, b"tampered").unwrap();
        let error = runtime
            .block_on(read_verified_update_artifact(&update, &path))
            .unwrap_err();
        assert!(matches!(error, Error::UpdateArtifactInvalid(_)));
        assert!(!path.exists());
    }

    #[test]
    fn nsis_parameters_are_passive_update_restart_with_args() {
        assert_eq!(nsis_installer_parameters(&[]), "/P /UPDATE /R /ARGS");
        assert_eq!(
            nsis_installer_parameters(&["--autostart".into(), "C:\\a b\\c".into()]),
            "/P /UPDATE /R /ARGS --autostart \"C:\\a b\\c\""
        );
    }

    #[test]
    fn nsis_argument_escaping_quotes_slashes_and_spaces() {
        assert_eq!(escape_nsis_current_exe_arg("plain"), "plain");
        assert_eq!(escape_nsis_current_exe_arg(""), "\"\"");
        assert_eq!(escape_nsis_current_exe_arg("a b"), "\"a b\"");
        assert_eq!(escape_nsis_current_exe_arg("/x"), "\"/x\"");
        assert_eq!(escape_nsis_current_exe_arg("a\"b"), "a\\\"b");
        assert_eq!(escape_nsis_current_exe_arg("a b\\"), "\"a b\\\\\"");
    }

    #[test]
    fn only_windows_executables_are_installable() {
        assert!(is_windows_exe(b"MZ\x90\x00"));
        assert!(!is_windows_exe(b"PK\x03\x04"));
        assert!(!is_windows_exe(b""));
    }
}
