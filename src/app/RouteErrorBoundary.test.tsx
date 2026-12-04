// @vitest-environment jsdom

import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { RouteErrorBoundary } from './RouteErrorBoundary';

function ThrowingRoute({ shouldThrow }: { shouldThrow: boolean }) {
    if (shouldThrow) {
        throw new TypeError('bad props');
    }
    return <span>content</span>;
}

describe('RouteErrorBoundary', () => {
    afterEach(() => {
        cleanup();
        vi.restoreAllMocks();
    });

    it('shows the fallback when a route throws', () => {
        vi.spyOn(console, 'error').mockImplementation(() => undefined);

        render(
            <RouteErrorBoundary resetKey="route-a" fallback={<p>fallback</p>}>
                <ThrowingRoute shouldThrow />
            </RouteErrorBoundary>
        );

        expect(screen.getByText('fallback')).toBeTruthy();
        expect(screen.queryByText('content')).toBeNull();
    });

    it('renders the route again after navigating to a new reset key', () => {
        vi.spyOn(console, 'error').mockImplementation(() => undefined);

        const { rerender } = render(
            <RouteErrorBoundary resetKey="route-a" fallback={<p>fallback</p>}>
                <ThrowingRoute shouldThrow />
            </RouteErrorBoundary>
        );
        expect(screen.getByText('fallback')).toBeTruthy();

        rerender(
            <RouteErrorBoundary resetKey="route-b" fallback={<p>fallback</p>}>
                <ThrowingRoute shouldThrow={false} />
            </RouteErrorBoundary>
        );

        expect(screen.getByText('content')).toBeTruthy();
        expect(screen.queryByText('fallback')).toBeNull();
    });
});
