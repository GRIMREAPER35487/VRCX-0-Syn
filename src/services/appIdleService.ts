import { commands } from '@/platform/tauri/bindings';

/**
 * The app is "idle" when nobody is using the window: no input over it for
 * {@link APP_IDLE_AFTER_INPUT_MS}, or it has been unfocused/hidden for
 * {@link APP_IDLE_AFTER_BLUR_MS}. This is the common case while playing in
 * VR with the window left open on the desktop, where Chromium otherwise
 * keeps painting and holding memory as if the window were in use.
 *
 * While idle:
 * - `html.app-idle` is set, which pauses CSS animations (globals.css);
 * - the status-bar ticker stops;
 * - the host asks WebView2 to trim memory (`app__set_window_idle`).
 *
 * Data keeps flowing; only effects and memory use go down. Any input over
 * the window, or focusing it, wakes it immediately.
 */
export const APP_IDLE_AFTER_INPUT_MS = 60_000;
export const APP_IDLE_AFTER_BLUR_MS = 15_000;

const APP_IDLE_CLASS = 'app-idle';
const ACTIVITY_EVENTS = [
    'pointermove',
    'pointerdown',
    'wheel',
    'keydown',
    'touchstart'
] as const;

let appIdle = false;
const idleListeners = new Set<(idle: boolean) => void>();

export function isAppIdle(): boolean {
    return appIdle;
}

export function subscribeAppIdle(listener: (idle: boolean) => void) {
    idleListeners.add(listener);
    return () => {
        idleListeners.delete(listener);
    };
}

function setAppIdle(next: boolean) {
    if (next === appIdle) {
        return;
    }
    appIdle = next;
    document.documentElement.classList.toggle(APP_IDLE_CLASS, next);
    commands.appSetWindowIdle(next).catch(() => undefined);
    for (const listener of idleListeners) {
        listener(next);
    }
}

export function startAppIdleTracking(): () => void {
    let lastActivityAt = Date.now();
    let timer: ReturnType<typeof setTimeout> | null = null;

    const windowInactive = () =>
        document.visibilityState === 'hidden' || !document.hasFocus();

    const schedule = () => {
        if (timer !== null) {
            clearTimeout(timer);
        }
        const threshold = windowInactive()
            ? APP_IDLE_AFTER_BLUR_MS
            : APP_IDLE_AFTER_INPUT_MS;
        const remaining = Math.max(0, lastActivityAt + threshold - Date.now());
        timer = setTimeout(check, remaining);
    };

    function check() {
        timer = null;
        const threshold = windowInactive()
            ? APP_IDLE_AFTER_BLUR_MS
            : APP_IDLE_AFTER_INPUT_MS;
        if (Date.now() - lastActivityAt >= threshold) {
            setAppIdle(true);
            return;
        }
        schedule();
    }

    // Pointer moves fire constantly; only record the time here and let the
    // single pending timer re-check, instead of re-arming it per event.
    const onActivity = () => {
        lastActivityAt = Date.now();
        if (appIdle) {
            setAppIdle(false);
            schedule();
        } else if (timer === null) {
            schedule();
        }
    };

    const onFocusChange = () => {
        if (!windowInactive()) {
            lastActivityAt = Date.now();
            setAppIdle(false);
        }
        schedule();
    };

    for (const type of ACTIVITY_EVENTS) {
        window.addEventListener(type, onActivity, { passive: true });
    }
    window.addEventListener('focus', onFocusChange);
    window.addEventListener('blur', onFocusChange);
    document.addEventListener('visibilitychange', onFocusChange);
    schedule();

    return () => {
        for (const type of ACTIVITY_EVENTS) {
            window.removeEventListener(type, onActivity);
        }
        window.removeEventListener('focus', onFocusChange);
        window.removeEventListener('blur', onFocusChange);
        document.removeEventListener('visibilitychange', onFocusChange);
        if (timer !== null) {
            clearTimeout(timer);
        }
        setAppIdle(false);
    };
}
