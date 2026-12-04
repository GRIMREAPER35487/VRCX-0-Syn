import { afterEach, describe, expect, it, vi } from 'vitest';

import { installDevPerformanceTimelineGuard } from './devPerformanceTimelineGuard';

const realPerformance = globalThis.performance;

function fakePerformance() {
    return {
        measure: vi.fn((name: string) => ({ name })),
        clearMeasures: vi.fn()
    };
}

afterEach(() => {
    vi.stubGlobal('performance', realPerformance);
    vi.unstubAllEnvs();
});

describe('installDevPerformanceTimelineGuard', () => {
    it('clears each measure right after it is recorded in dev', () => {
        vi.stubEnv('DEV', true);
        const perf = fakePerformance();
        const { measure, clearMeasures } = perf;
        vi.stubGlobal('performance', perf);

        installDevPerformanceTimelineGuard();
        expect(clearMeasures).toHaveBeenCalledWith();

        expect(performance.measure('render')).toEqual({ name: 'render' });
        expect(measure).toHaveBeenCalledWith('render');
        expect(clearMeasures).toHaveBeenLastCalledWith('render');
    });

    it('installs only once', () => {
        vi.stubEnv('DEV', true);
        const perf = fakePerformance();
        vi.stubGlobal('performance', perf);

        installDevPerformanceTimelineGuard();
        const guarded = performance.measure;
        installDevPerformanceTimelineGuard();

        expect(performance.measure).toBe(guarded);
        expect(perf.clearMeasures).toHaveBeenCalledOnce();
    });

    it('keeps the measure when clearing fails', () => {
        vi.stubEnv('DEV', true);
        const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
        const perf = fakePerformance();
        perf.clearMeasures.mockImplementation((name?: string) => {
            if (name) throw new Error('nope');
        });
        vi.stubGlobal('performance', perf);

        installDevPerformanceTimelineGuard();

        expect(performance.measure('render')).toEqual({ name: 'render' });
        expect(warn).toHaveBeenCalledOnce();
        warn.mockRestore();
    });

    it('does nothing outside dev or without the timing API', () => {
        vi.stubEnv('DEV', false);
        const perf = fakePerformance();
        vi.stubGlobal('performance', perf);
        installDevPerformanceTimelineGuard();
        expect(perf.clearMeasures).not.toHaveBeenCalled();

        vi.stubEnv('DEV', true);
        vi.stubGlobal('performance', { measure: vi.fn() });
        expect(() => installDevPerformanceTimelineGuard()).not.toThrow();
    });
});
