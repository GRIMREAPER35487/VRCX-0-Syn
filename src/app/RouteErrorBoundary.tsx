import { Component, type ReactNode } from 'react';

type RouteErrorBoundaryProps = {
    resetKey: string;
    fallback: ReactNode;
    children: ReactNode;
};

type RouteErrorBoundaryState = {
    hasError: boolean;
    renderedKey: string;
};

export class RouteErrorBoundary extends Component<
    RouteErrorBoundaryProps,
    RouteErrorBoundaryState
> {
    state: RouteErrorBoundaryState = {
        hasError: false,
        renderedKey: this.props.resetKey
    };

    static getDerivedStateFromError(): Partial<RouteErrorBoundaryState> {
        return { hasError: true };
    }

    static getDerivedStateFromProps(
        props: RouteErrorBoundaryProps,
        state: RouteErrorBoundaryState
    ): Partial<RouteErrorBoundaryState> | null {
        if (props.resetKey !== state.renderedKey) {
            return { hasError: false, renderedKey: props.resetKey };
        }
        return null;
    }

    render(): ReactNode {
        if (this.state.hasError) {
            return this.props.fallback;
        }
        return this.props.children;
    }
}
