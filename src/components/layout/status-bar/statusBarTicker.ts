import { useEffect, useState } from 'react';

import { isAppIdle, subscribeAppIdle } from '@/services/appIdleService';

let tickerNowMs = Date.now();
let tickerTimer: number | null = null;
const tickerListeners = new Set<(nowMs: number) => void>();

// Nobody is looking at the clock while the app is idle; skip the per-second
// re-render and catch up as soon as it wakes.
subscribeAppIdle((idle) => {
    if (!idle && tickerListeners.size > 0) {
        emitTicker();
    }
});

function emitTicker() {
    if (isAppIdle()) {
        return;
    }
    tickerNowMs = Date.now();
    for (const listener of tickerListeners) {
        listener(tickerNowMs);
    }
}

function subscribeStatusTicker(listener: (nowMs: number) => void) {
    tickerListeners.add(listener);
    if (tickerTimer === null) {
        tickerTimer = window.setInterval(emitTicker, 1000);
    }

    return () => {
        tickerListeners.delete(listener);
        if (tickerListeners.size === 0 && tickerTimer !== null) {
            window.clearInterval(tickerTimer);
            tickerTimer = null;
        }
    };
}

export function useStatusNowMs(active: boolean = true) {
    const [nowMs, setNowMs] = useState(() => tickerNowMs);

    useEffect(() => {
        if (!active) {
            return undefined;
        }
        setNowMs(tickerNowMs);
        return subscribeStatusTicker(setNowMs);
    }, [active]);

    return nowMs;
}
