// Resolves VRCX-0's colour variables (and the opacity/mix variants the
// components use) to the exact sRGB the browser paints, for the native theme.
import globalsCss from '@/styles/globals.css?raw';

/** Tailwind `x/NN` and the few `color-mix` hovers the shadcn files use. */
const DERIVED: Record<string, string> = {
    'primary/80': 'color-mix(in oklab, var(--primary) 80%, transparent)',
    'destructive/10':
        'color-mix(in oklab, var(--destructive) 10%, transparent)',
    'destructive/20':
        'color-mix(in oklab, var(--destructive) 20%, transparent)',
    'destructive/30':
        'color-mix(in oklab, var(--destructive) 30%, transparent)',
    'destructive/90':
        'color-mix(in oklab, var(--destructive) 90%, transparent)',
    'input/30': 'color-mix(in oklab, var(--input) 30%, transparent)',
    'input/50': 'color-mix(in oklab, var(--input) 50%, transparent)',
    'input/80': 'color-mix(in oklab, var(--input) 80%, transparent)',
    'foreground/10': 'color-mix(in oklab, var(--foreground) 10%, transparent)',
    'ring/50': 'color-mix(in oklab, var(--ring) 50%, transparent)',
    'muted-foreground/72':
        'color-mix(in oklab, var(--muted-foreground) 72%, transparent)',
    'secondary-hover':
        'color-mix(in oklch, var(--secondary), var(--foreground) 5%)'
};

function rootVariableNames(): string[] {
    const root = globalsCss.match(/:root\s*\{([\s\S]*?)\n\}/);
    const names = new Set<string>();
    for (const match of (root?.[1] ?? '').matchAll(/--([\w-]+)\s*:/g)) {
        names.add(match[1]);
    }
    return [...names];
}

function toHex(color: string, ctx: CanvasRenderingContext2D): string {
    ctx.clearRect(0, 0, 1, 1);
    ctx.fillStyle = color;
    ctx.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
    const hex = (n: number) => n.toString(16).padStart(2, '0');
    return `#${hex(r)}${hex(g)}${hex(b)}${a === 255 ? '' : hex(a)}`;
}

function resolvePanel(panel: HTMLElement, ctx: CanvasRenderingContext2D) {
    const sentinel = 'rgb(1, 2, 3)';
    const host = document.createElement('div');
    host.style.color = sentinel;
    const probe = document.createElement('div');
    host.append(probe);
    panel.append(host);
    const resolve = (expression: string): string | null => {
        probe.style.color = '';
        probe.style.color = expression;
        const computed = getComputedStyle(probe).color;
        return computed === sentinel ? null : toHex(computed, ctx);
    };
    const colors: Record<string, string> = {};
    for (const name of rootVariableNames()) {
        const value = resolve(`var(--${name})`);
        if (value) {
            colors[name] = value;
        }
    }
    for (const [name, expression] of Object.entries(DERIVED)) {
        const value = resolve(expression);
        if (value) {
            colors[name] = value;
        }
    }
    host.remove();
    return colors;
}

/** In a single-theme frame: that theme's colours. On the side-by-side page:
 * both, read from the frames. */
export function exportNativeTheme(): string {
    const frames = [...document.querySelectorAll('iframe')];
    if (frames.length > 0) {
        const themes = Object.fromEntries(
            frames.map((frame) => [
                frame.title,
                JSON.parse(
                    (
                        frame.contentWindow as unknown as {
                            exportNativeTheme: () => string;
                        }
                    ).exportNativeTheme()
                ).colors
            ])
        );
        return JSON.stringify({ radius: rootRadius(), ...themes }, null, 2);
    }
    const canvas = document.createElement('canvas');
    canvas.width = 1;
    canvas.height = 1;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    const panel = document.querySelector<HTMLElement>('[data-gallery-panel]');
    if (!ctx || !panel) {
        throw new Error('open a ?theme= frame first');
    }
    return JSON.stringify({ colors: resolvePanel(panel, ctx) });
}

function rootRadius(): string {
    return getComputedStyle(document.documentElement)
        .getPropertyValue('--radius')
        .trim();
}
