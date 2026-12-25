//! The shared wait after VRChat answers 429, and the paced retry that batches of writes use.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;

use crate::{Error, RateLimitBackoff, Result};

pub const RATE_LIMITED_STATUS: i32 = 429;
/// Why the rest of a batch was left alone.
pub const RATE_LIMITED_STOP_MESSAGE: &str =
    "VRChat is limiting requests, so the rest were not attempted.";
/// How a batch backs off before it sends the same item again.
pub const BATCH_RATE_LIMIT_BACKOFF: RateLimitBackoff =
    RateLimitBackoff::new(Duration::from_secs(2), 3);

const DEFAULT_COOLDOWN: Duration = Duration::from_secs(5);
const MAX_COOLDOWN: Duration = Duration::from_secs(60);
/// The longest a login or a user's click is held back.
const BRIEF_WAIT: Duration = Duration::from_secs(2);
const STOP_POLL: Duration = Duration::from_millis(100);

tokio::task_local! {
    static BULK: ();
    static REFUSED: Arc<AtomicBool>;
}

static VRCHAT_COOLDOWN: LazyLock<RequestCooldown> = LazyLock::new(RequestCooldown::new);

/// The one cooldown every VRChat API request shares.
pub fn vrchat_cooldown() -> &'static RequestCooldown {
    &VRCHAT_COOLDOWN
}

/// Marks background or bulk work: its requests sit out the whole cooldown.
pub fn bulk_requests<F: Future>(requests: F) -> impl Future<Output = F::Output> {
    BULK.scope((), requests)
}

/// Runs `requests` and tells whether any of them was answered with 429, for
/// callers whose errors do not keep the status.
pub async fn watch_rate_limit<F: Future>(requests: F) -> (F::Output, bool) {
    let refused = Arc::new(AtomicBool::new(false));
    let output = REFUSED.scope(Arc::clone(&refused), requests).await;
    (output, refused.load(Ordering::Acquire))
}

#[derive(Clone, Copy, Default)]
struct CooldownState {
    until: Option<Instant>,
    resets: u64,
}

pub struct RequestCooldown {
    state: watch::Sender<CooldownState>,
}

impl Default for RequestCooldown {
    fn default() -> Self {
        Self::new()
    }
}

impl RequestCooldown {
    pub fn new() -> Self {
        Self {
            state: watch::channel(CooldownState::default()).0,
        }
    }

    /// A 429 arrived. `retry_after` is what the server asked for, if anything.
    pub fn start(&self, retry_after: Option<Duration>) {
        let until = Instant::now() + retry_after.unwrap_or(DEFAULT_COOLDOWN).min(MAX_COOLDOWN);
        self.state.send_modify(|state| {
            state.until = Some(state.until.map_or(until, |current| current.max(until)));
        });
        let _ = REFUSED.try_with(|refused| refused.store(true, Ordering::Release));
    }

    /// Forgets the cooldown on sign-out or account change and releases waiters.
    pub fn reset(&self) {
        self.state.send_modify(|state| {
            state.until = None;
            state.resets += 1;
        });
    }

    pub fn remaining(&self) -> Option<Duration> {
        let until = self.state.borrow().until?;
        Some(until.saturating_duration_since(Instant::now())).filter(|left| !left.is_zero())
    }

    /// Waits before a request is sent. False means the session changed while
    /// waiting, so the request must not be sent.
    pub async fn wait(&self) -> bool {
        let limit = if BULK.try_with(|_| ()).is_ok() {
            MAX_COOLDOWN
        } else {
            BRIEF_WAIT
        };
        let give_up = Instant::now() + limit;
        let mut updates = self.state.subscribe();
        let resets = updates.borrow().resets;
        loop {
            let state = *updates.borrow_and_update();
            if state.resets != resets {
                return false;
            }
            let now = Instant::now();
            let Some(until) = state
                .until
                .map(|until| until.min(give_up))
                .filter(|until| *until > now)
            else {
                return true;
            };
            tokio::select! {
                _ = tokio::time::sleep_until(until) => {}
                _ = updates.changed() => {}
            }
        }
    }
}

pub fn is_rate_limited(error: &Error) -> bool {
    matches!(
        error,
        Error::VrchatApi {
            status_code: RATE_LIMITED_STATUS,
            ..
        }
    )
}

/// Sleeps for `delay` unless `stopped` turns true first; returns true then.
pub async fn wait_unless_stopped(delay: Duration, stopped: impl Fn() -> bool) -> bool {
    let until = Instant::now() + delay;
    loop {
        if stopped() {
            return true;
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        tokio::time::sleep(left.min(STOP_POLL)).await;
    }
}

/// The wait before a batch sends: any shared cooldown, and from the second
/// attempt on at least the backoff step.
pub fn batch_retry_delay(attempt: u32) -> Duration {
    let cooling = vrchat_cooldown().remaining().unwrap_or_default();
    match attempt.checked_sub(1) {
        Some(step) => cooling.max(BATCH_RATE_LIMIT_BACKOFF.delay(step)),
        None => cooling,
    }
}

/// What became of one batch item.
pub enum BatchSend<T> {
    /// Success, or any error other than 429.
    Answered(Result<T>),
    /// Still refused after every retry: the batch should stop.
    RateLimited(Error),
    /// `stopped` turned true while waiting; nothing was applied.
    Stopped,
}

/// Sends one write of a batch, again after a 429 (VRChat refused it, so it was
/// not applied). Any other outcome is returned as it is and never resent.
pub async fn send_batch_request<T, F, Fut>(stopped: impl Fn() -> bool, mut send: F) -> BatchSend<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T>>,
{
    let mut attempt = 0;
    loop {
        let delay = batch_retry_delay(attempt);
        if !delay.is_zero() && wait_unless_stopped(delay, &stopped).await {
            return BatchSend::Stopped;
        }
        match send().await {
            Err(error) if is_rate_limited(&error) => {
                if attempt >= BATCH_RATE_LIMIT_BACKOFF.max_retries() {
                    return BatchSend::RateLimited(error);
                }
                attempt += 1;
            }
            outcome => return BatchSend::Answered(outcome),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn refused() -> Error {
        Error::VrchatApi {
            status_code: RATE_LIMITED_STATUS,
            message: "slow down".into(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn bulk_work_waits_the_cooldown_and_a_click_only_briefly() {
        let cooldown = RequestCooldown::new();
        cooldown.start(Some(Duration::from_secs(30)));

        let start = Instant::now();
        assert!(cooldown.wait().await);
        assert_eq!(start.elapsed(), BRIEF_WAIT);

        assert!(bulk_requests(cooldown.wait()).await);
        assert_eq!(start.elapsed(), Duration::from_secs(30));
        assert_eq!(cooldown.remaining(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn cooldown_is_capped_and_never_shortened() {
        let cooldown = RequestCooldown::new();
        cooldown.start(Some(Duration::from_secs(3_600)));
        cooldown.start(None);
        assert_eq!(cooldown.remaining(), Some(MAX_COOLDOWN));
    }

    #[tokio::test(start_paused = true)]
    async fn a_session_change_releases_waiters_without_sending() {
        let cooldown = Arc::new(RequestCooldown::new());
        cooldown.start(None);
        let waiter = tokio::spawn({
            let cooldown = Arc::clone(&cooldown);
            async move { bulk_requests(cooldown.wait()).await }
        });
        tokio::time::sleep(Duration::from_secs(1)).await;
        cooldown.reset();

        assert!(!waiter.await.unwrap());
        assert!(cooldown.wait().await);
    }

    #[tokio::test]
    async fn watched_requests_report_a_429() {
        let cooldown = RequestCooldown::new();
        assert!(watch_rate_limit(async { cooldown.start(None) }).await.1);
        assert!(!watch_rate_limit(async {}).await.1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_batch_item_is_retried_then_the_batch_is_told_to_stop() {
        let calls = Cell::new(0);
        let outcome: BatchSend<()> = send_batch_request(
            || false,
            || {
                calls.set(calls.get() + 1);
                async { Err(refused()) }
            },
        )
        .await;

        assert!(matches!(outcome, BatchSend::RateLimited(_)));
        assert_eq!(calls.get(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn an_unknown_outcome_is_not_sent_again() {
        let calls = Cell::new(0);
        let outcome: BatchSend<()> = send_batch_request(
            || false,
            || {
                calls.set(calls.get() + 1);
                async { Err(Error::Custom("connection reset".into())) }
            },
        )
        .await;

        assert!(matches!(outcome, BatchSend::Answered(Err(_))));
        assert_eq!(calls.get(), 1);
    }
}
