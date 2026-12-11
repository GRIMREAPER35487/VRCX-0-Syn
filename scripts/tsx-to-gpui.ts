/**
 * TSX → GPUI skeleton converter.
 *
 * Reads React components and writes Rust functions that build the same
 * layout tree with GPUI and the native kit (`crates/native-kit`):
 *
 * - intrinsic elements become `div()` with Tailwind classes as style calls,
 * - shadcn / app components with a kit equivalent become kit calls,
 * - lucide icons become `icon("name", size, color)`,
 * - `cond && <X/>`, `cond ? <X/> : null` become `.when(..)`, `.map(..)`
 *   becomes `.children(..)`, `t('key')` becomes `t("key", cx)`.
 *
 * Anything it cannot map gets a `TODO(tsx-to-gpui)` comment. Data hookup
 * (props, hooks, handlers) stays manual: expressions are carried over
 * best-effort and handlers become empty closures.
 *
 * Usage: node scripts/tsx-to-gpui.ts <file.tsx...> [--out dir] [--json]
 * The spec lives in docs/native-ui-translation-patterns.md.
 */
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

import { parse } from '@babel/parser';
import type * as B from '@babel/types';

const ROOT = path.resolve(import.meta.dirname, '..');
const TODO = 'TODO(tsx-to-gpui)';

// ---------------------------------------------------------------- kit facts

function loadPalette(): Set<string> {
    const file = path.join(ROOT, 'crates/native-kit/assets/vrcx-0-colors.json');
    try {
        const json = JSON.parse(fs.readFileSync(file, 'utf8')) as {
            dark: Record<string, string>;
        };
        return new Set(Object.keys(json.dark));
    } catch {
        return new Set();
    }
}

function loadIcons(): Set<string> {
    const dir = path.join(ROOT, 'crates/native-kit/assets/icons');
    try {
        return new Set(
            fs
                .readdirSync(dir)
                .filter((name) => name.endsWith('.svg'))
                .map((name) => name.slice(0, -4))
        );
    } catch {
        return new Set();
    }
}

export interface KitFacts {
    palette: Set<string>;
    icons: Set<string>;
}

let defaultFacts: KitFacts | null = null;
export function kitFacts(): KitFacts {
    defaultFacts ??= { palette: loadPalette(), icons: loadIcons() };
    return defaultFacts;
}

// ---------------------------------------------------------------- stats

export interface Stats {
    components: number;
    elements: number;
    elementsMapped: number;
    classes: number;
    classesMapped: number;
    classesDropped: number;
    todos: number;
    handlers: number;
    dataExprs: number;
    unmapped: Record<string, number>;
    unmappedClasses: Record<string, number>;
    /** TODO count by kind (see `todoKind`). */
    todoKinds: Record<string, number>;
    /** Unmapped component → the module it was imported from. */
    unmappedFrom: Record<string, string>;
}

export function emptyStats(): Stats {
    return {
        components: 0,
        elements: 0,
        elementsMapped: 0,
        classes: 0,
        classesMapped: 0,
        classesDropped: 0,
        todos: 0,
        handlers: 0,
        dataExprs: 0,
        unmapped: {},
        unmappedClasses: {},
        unmappedFrom: {},
        todoKinds: {}
    };
}

function bump(map: Record<string, number>, key: string) {
    map[key] = (map[key] ?? 0) + 1;
}

// ---------------------------------------------------------------- names

export function snake(name: string): string {
    return name
        .replace(/([a-z0-9])([A-Z])/g, '$1_$2')
        .replace(/([A-Z]+)([A-Z][a-z])/g, '$1_$2')
        .replace(/[-\s]+/g, '_')
        .toLowerCase();
}

export function kebab(name: string): string {
    return snake(name).replace(/_/g, '-');
}

/** `ChevronDownIcon` / `LucideChevronDown` → `chevron-down`. */
export function lucideName(component: string): string {
    return kebab(component.replace(/^Lucide/, '').replace(/Icon$/, ''));
}

const RUST_KEYWORDS = new Set([
    'type',
    'match',
    'move',
    'ref',
    'loop',
    'impl',
    'fn',
    'mod',
    'use',
    'self',
    'super',
    'crate',
    'where',
    'struct',
    'enum',
    'trait',
    'dyn',
    'box',
    'priv',
    'final',
    'override',
    'macro',
    'async',
    'await',
    'yield'
]);

function ident(name: string): string {
    const s = snake(name);
    return RUST_KEYWORDS.has(s) ? `r#${s}` : s;
}

function fmt(n: number): string {
    const r = Math.round(n * 1000) / 1000;
    return Number.isInteger(r) ? `${r}.` : `${r}`;
}

// ---------------------------------------------------------------- tailwind

/** A Tailwind length value (`4`, `px`, `[12px]`, `1/2`, `full`) → GPUI. */
export function length(value: string): string | null {
    if (/^\d+(\.\d+)?$/.test(value)) return `px(${fmt(Number(value) * 4)})`;
    if (value === 'px') return 'px(1.)';
    if (value === 'full') return 'relative(1.)';
    let m = /^\[(-?\d+(?:\.\d+)?)px\]$/.exec(value);
    if (m) return `px(${fmt(Number(m[1]))})`;
    m = /^\[(\d+(?:\.\d+)?)rem\]$/.exec(value);
    if (m) return `px(${fmt(Number(m[1]) * 16)})`;
    m = /^(\d+)\/(\d+)$/.exec(value);
    if (m) return `relative(${fmt(Number(m[1]) / Number(m[2]))})`;
    m = /^\[(\d+(?:\.\d+)?)%\]$/.exec(value);
    if (m) return `relative(${fmt(Number(m[1]) / 100)})`;
    return null;
}

const MAX_W: Record<string, number> = {
    '3xs': 256,
    '2xs': 288,
    xs: 320,
    sm: 384,
    md: 448,
    lg: 512,
    xl: 576,
    '2xl': 672,
    '3xl': 768,
    '4xl': 896,
    '5xl': 1024,
    '6xl': 1152,
    '7xl': 1280
};

const RADIUS: Record<string, string> = {
    '': 'px(4.)',
    none: 'px(0.)',
    xs: 'px(2.)',
    sm: 'radius_sm()',
    md: 'radius_md()',
    lg: 'radius_lg()',
    xl: 'radius_xl()',
    '2xl': 'px(18.)',
    '3xl': 'px(22.)',
    '4xl': 'px(26.)'
};

const TEXT_SIZE: Record<string, [string, string]> = {
    xs: ['px(text::XS)', 'px(text::XS_LINE)'],
    sm: ['px(text::SM)', 'px(text::SM_LINE)'],
    base: ['px(text::BASE)', 'px(text::BASE_LINE)'],
    lg: ['px(18.)', 'px(28.)'],
    xl: ['px(20.)', 'px(28.)'],
    '2xl': ['px(24.)', 'px(32.)'],
    '3xl': ['px(30.)', 'px(36.)']
};

const LEADING: Record<string, string> = {
    none: 'relative(1.)',
    tight: 'relative(1.25)',
    snug: 'relative(1.375)',
    normal: 'relative(1.5)',
    relaxed: 'relative(1.625)',
    loose: 'relative(2.)'
};

const WEIGHT: Record<string, string> = {
    thin: 'THIN',
    light: 'LIGHT',
    normal: 'NORMAL',
    medium: 'MEDIUM',
    semibold: 'SEMIBOLD',
    bold: 'BOLD',
    extrabold: 'EXTRA_BOLD'
};

const EXACT: Record<string, string[]> = {
    flex: ['.flex()'],
    'inline-flex': ['.flex()'],
    hidden: ['.hidden()'],
    'flex-col': ['.flex_col()'],
    'flex-row': ['.flex_row()'],
    'flex-col-reverse': ['.flex_col_reverse()'],
    'flex-row-reverse': ['.flex_row_reverse()'],
    'flex-wrap': ['.flex_wrap()'],
    'flex-nowrap': ['.flex_nowrap()'],
    'flex-1': ['.flex_1()'],
    'flex-auto': ['.flex_auto()'],
    'flex-none': ['.flex_none()'],
    'flex-initial': ['.flex_initial()'],
    grow: ['.flex_grow()'],
    'grow-0': ['.flex_grow_0()'],
    shrink: ['.flex_shrink()'],
    'shrink-0': ['.flex_shrink_0()'],
    'items-center': ['.items_center()'],
    'items-start': ['.items_start()'],
    'items-end': ['.items_end()'],
    'items-baseline': ['.items_baseline()'],
    'items-stretch': ['.items_stretch()'],
    'justify-center': ['.justify_center()'],
    'justify-between': ['.justify_between()'],
    'justify-start': ['.justify_start()'],
    'justify-end': ['.justify_end()'],
    'justify-around': ['.justify_around()'],
    'justify-evenly': ['.justify_evenly()'],
    'self-start': ['.self_start()'],
    'self-end': ['.self_end()'],
    'self-center': ['.self_center()'],
    'self-stretch': ['.self_stretch()'],
    'self-baseline': ['.self_baseline()'],
    'content-center': ['.content_center()'],
    'content-start': ['.content_start()'],
    'content-end': ['.content_end()'],
    'content-between': ['.content_between()'],
    relative: ['.relative()'],
    absolute: ['.absolute()'],
    'overflow-hidden': ['.overflow_hidden()'],
    'overflow-x-hidden': ['.overflow_x_hidden()'],
    'overflow-y-hidden': ['.overflow_y_hidden()'],
    'overflow-auto': ['.overflow_y_scroll()'],
    'overflow-y-auto': ['.overflow_y_scroll()'],
    'overflow-x-auto': ['.overflow_x_scroll()'],
    'overflow-scroll': ['.overflow_y_scroll()'],
    'overflow-y-scroll': ['.overflow_y_scroll()'],
    truncate: ['.truncate()'],
    'text-ellipsis': ['.text_ellipsis()'],
    'whitespace-nowrap': ['.whitespace_nowrap()'],
    'whitespace-normal': ['.whitespace_normal()'],
    'text-nowrap': ['.whitespace_nowrap()'],
    italic: ['.italic()'],
    'not-italic': ['.not_italic()'],
    underline: ['.underline()'],
    'line-through': ['.line_through()'],
    'no-underline': ['.text_decoration_none()'],
    'text-left': ['.text_left()'],
    'text-center': ['.text_center()'],
    'text-right': ['.text_right()'],
    'text-start': ['.text_left()'],
    'text-end': ['.text_right()'],
    'tabular-nums': ['.font_features(text_features(&["tnum"]))'],
    'w-full': ['.w_full()'],
    'h-full': ['.h_full()'],
    'size-full': ['.size_full()'],
    'min-w-0': ['.min_w(px(0.))'],
    'min-h-0': ['.min_h(px(0.))'],
    'mx-auto': ['.mx_auto()'],
    'inset-0': ['.inset_0()'],
    'rounded-full': ['.rounded_full()'],
    border: ['.border_1()'],
    'border-dashed': ['.border_dashed()'],
    'cursor-pointer': ['.cursor_pointer()'],
    'cursor-default': ['.cursor_default()'],
    'cursor-text': ['.cursor_text()'],
    'cursor-not-allowed': ['.cursor_not_allowed()'],
    'cursor-grab': ['.cursor_grab()'],
    visible: ['.visible()'],
    invisible: ['.invisible()'],
    'aspect-square': ['.aspect_square()'],
    'sr-only': ['.hidden()'],
    'line-clamp-1': ['.line_clamp(1)'],
    'line-clamp-2': ['.line_clamp(2)'],
    'line-clamp-3': ['.line_clamp(3)']
};

/** Classes with no GPUI meaning: web-only behaviour, dropped silently. */
const DROPPED =
    /^(block|inline|inline-block|select-none|select-text|outline-none|outline-hidden|antialiased|isolate|transition.*|duration-.*|ease-.*|delay-.*|will-change-.*|@container.*|origin-.*|touch-.*|scroll-.*|overscroll-.*|appearance-none|bg-transparent|text-inherit|text-current|shadow-none|bg-clip-.*|box-border|contain-.*|break-words|break-all|wrap-break-word|text-pretty|text-balance|focus-visible:.*|focus:.*|aria-.*|data-.*|disabled:.*|pointer-events-auto|font-sans|resize-none|resize-y|resize|field-sizing-.*)$/;

const BORDER_WIDTH = /^border(-[trblxy])?(-(0|2|4|8))?$/;

function color(
    token: string,
    facts: KitFacts
): { name: string; alpha?: string } | null {
    let name = token;
    let alpha: string | undefined;
    const slash = /^(.*)\/(\d+|\[\d+(?:\.\d+)?%\])$/.exec(token);
    if (slash) {
        name = slash[1];
        alpha = slash[2].replace(/[[\]%]/g, '');
    }
    const v = /^\[var\(--(.+)\)\]$/.exec(name) ?? /^\(--(.+)\)$/.exec(name);
    if (v) name = v[1];
    if (!facts.palette.has(name)) return null;
    return { name, alpha };
}

function colorCode(c: { name: string; alpha?: string }): string {
    return c.alpha
        ? `p.alpha("${c.name}", ${fmt(Number(c.alpha))})`
        : `p.get("${c.name}")`;
}

const SIDE: Record<string, string> = {
    p: 'p',
    px: 'px',
    py: 'py',
    pt: 'pt',
    pr: 'pr',
    pb: 'pb',
    pl: 'pl',
    ps: 'pl',
    pe: 'pr',
    m: 'm',
    mx: 'mx',
    my: 'my',
    mt: 'mt',
    mr: 'mr',
    mb: 'mb',
    ml: 'ml',
    ms: 'ml',
    me: 'mr',
    gap: 'gap',
    'gap-x': 'gap_x',
    'gap-y': 'gap_y',
    w: 'w',
    h: 'h',
    size: 'size',
    'min-w': 'min_w',
    'min-h': 'min_h',
    'max-w': 'max_w',
    'max-h': 'max_h',
    top: 'top',
    right: 'right',
    bottom: 'bottom',
    left: 'left',
    inset: 'inset'
};

export type ClassResult =
    | { kind: 'calls'; calls: string[]; border?: 'width' | 'color' }
    | { kind: 'dropped' }
    | { kind: 'unmapped' };

/** One Tailwind class without variants → style calls. */
export function mapBaseClass(cls: string, facts: KitFacts): ClassResult {
    const calls = (c: string[]): ClassResult => ({ kind: 'calls', calls: c });
    const important = cls.endsWith('!') ? cls.slice(0, -1) : cls;
    cls = important.startsWith('!') ? important.slice(1) : important;

    if (EXACT[cls]) {
        const r = calls(EXACT[cls]);
        if (cls === 'border' && r.kind === 'calls') r.border = 'width';
        return r;
    }
    if (DROPPED.test(cls)) return { kind: 'dropped' };

    // text sizes before text colours
    let m =
        /^text-(xs|sm|base|lg|xl|2xl|3xl)(?:\/(\d+|none|tight|snug|normal))?$/.exec(
            cls
        );
    if (m) {
        const [size, line] = TEXT_SIZE[m[1]];
        const lh = m[2]
            ? (LEADING[m[2]] ?? `px(${fmt(Number(m[2]) * 4)})`)
            : line;
        return calls([`.text_size(${size})`, `.line_height(${lh})`]);
    }
    m = /^text-\[(\d+(?:\.\d+)?)px\]$/.exec(cls);
    if (m) return calls([`.text_size(px(${fmt(Number(m[1]))}))`]);
    m = /^font-(\w+)$/.exec(cls);
    if (m && WEIGHT[m[1]])
        return calls([`.font_weight(FontWeight::${WEIGHT[m[1]]})`]);
    if (cls === 'font-mono') return calls(['.font_family("Geist Mono")']);
    if (cls === 'grid') return calls(['.grid()']);
    m = /^space-([xy])-(.+)$/.exec(cls);
    if (m && length(m[2]))
        return calls(
            m[1] === 'y'
                ? ['.flex()', '.flex_col()', `.gap(${length(m[2])})`]
                : ['.flex()', `.gap(${length(m[2])})`]
        );
    if (cls === 'whitespace-pre-wrap' || cls === 'whitespace-pre-line')
        return calls(['.whitespace_normal()']);
    if (cls === 'border-transparent')
        return {
            kind: 'calls',
            calls: ['.border_color(transparent_black())'],
            border: 'color'
        };
    if (cls === 'inset-y-0') return calls(['.top(px(0.))', '.bottom(px(0.))']);
    if (cls === 'inset-x-0') return calls(['.left(px(0.))', '.right(px(0.))']);
    m = /^grid-cols-(\d+)$/.exec(cls);
    if (m) return calls([`.grid_cols(${m[1]})`]);
    m = /^grid-rows-(\d+)$/.exec(cls);
    if (m) return calls([`.grid_rows(${m[1]})`]);
    m = /^col-span-(\d+|full)$/.exec(cls);
    if (m)
        return calls([
            m[1] === 'full' ? '.col_span_full()' : `.col_span(${m[1]})`
        ]);
    m = /^leading-(.+)$/.exec(cls);
    if (m) {
        const lh = LEADING[m[1]] ?? length(m[1]);
        return lh ? calls([`.line_height(${lh})`]) : { kind: 'unmapped' };
    }
    m = /^opacity-(\d+)$/.exec(cls);
    if (m) return calls([`.opacity(${fmt(Number(m[1]) / 100)})`]);
    m = /^shadow(?:-(2xs|xs|sm|md|lg|xl|2xl))?$/.exec(cls);
    if (m) return calls([`.shadow_${m[1] ?? 'sm'}()`]);

    m =
        /^rounded(?:-([trbl]{1,2}))?(?:-(none|xs|sm|md|lg|xl|2xl|3xl|4xl|\[\d+(?:\.\d+)?px\]))?$/.exec(
            cls
        );
    if (m) {
        const r = m[2]?.startsWith('[') ? length(m[2]) : RADIUS[m[2] ?? ''];
        const side = m[1] ? `_${m[1]}` : '';
        return r ? calls([`.rounded${side}(${r})`]) : { kind: 'unmapped' };
    }

    m = BORDER_WIDTH.exec(cls);
    if (m) {
        const side = m[1] ? `_${m[1].slice(1)}` : '';
        const width = m[3] ?? '1';
        return {
            kind: 'calls',
            calls: [`.border${side}_${width}()`],
            border: 'width'
        };
    }

    // colours
    m = /^(text|bg|border|fill|stroke)-(.+)$/.exec(cls);
    if (m) {
        const c = color(m[2], facts);
        if (c) {
            const code = colorCode(c);
            if (m[1] === 'text') return calls([`.text_color(${code})`]);
            if (m[1] === 'bg') return calls([`.bg(${code})`]);
            if (m[1] === 'border')
                return {
                    kind: 'calls',
                    calls: [`.border_color(${code})`],
                    border: 'color'
                };
            // fill/stroke only matter on icons; handled by the icon mapper
            return { kind: 'dropped' };
        }
    }

    // spacing and sizing
    m =
        /^(-?)(p[xytrblse]?|m[xytrblse]?|gap(?:-[xy])?|size|min-w|min-h|max-w|max-h|w|h|top|right|bottom|left|inset)-(.+)$/.exec(
            cls
        );
    if (m) {
        const [, neg, key, value] = m;
        const method = SIDE[key];
        if (!method) return { kind: 'unmapped' };
        if (key === 'max-w' && MAX_W[value])
            return calls([`.max_w(px(${fmt(MAX_W[value])}))`]);
        if (value === 'auto' && key.startsWith('m'))
            return calls([`.${method}_auto()`]);
        if (value === 'full' && ['w', 'h', 'size'].includes(key))
            return calls([`.${method}_full()`]);
        if (value === 'none' && key.startsWith('max-'))
            return { kind: 'dropped' };
        let v = length(value);
        if (!v) return { kind: 'unmapped' };
        if (neg) v = v.replace(/^px\(/, 'px(-');
        if (key === 'inset') {
            return calls(
                ['top', 'right', 'bottom', 'left'].map((s) => `.${s}(${v})`)
            );
        }
        return calls([`.${method}(${v})`]);
    }

    return { kind: 'unmapped' };
}

/** Split `hover:bg-x` into variants and the base class; brackets kept. */
export function splitVariants(cls: string): {
    variants: string[];
    base: string;
} {
    const parts: string[] = [];
    let depth = 0;
    let cur = '';
    for (const ch of cls) {
        if (ch === '[' || ch === '(') depth++;
        if (ch === ']' || ch === ')') depth--;
        if (ch === ':' && depth === 0) {
            parts.push(cur);
            cur = '';
        } else cur += ch;
    }
    return { variants: parts, base: cur };
}

export interface ClassCalls {
    calls: string[];
    todos: string[];
    hasBorderWidth: boolean;
    hasBorderColor: boolean;
    needsId: boolean;
    group: string | null;
}

/** A whole static class string → style calls plus TODOs. */
export function mapClasses(
    classes: string,
    facts: KitFacts,
    stats?: Stats
): ClassCalls {
    const out: ClassCalls = {
        calls: [],
        todos: [],
        hasBorderWidth: false,
        hasBorderColor: false,
        needsId: false,
        group: null
    };
    for (const cls of classes.split(/\s+/).filter(Boolean)) {
        if (stats) stats.classes++;
        if (cls === 'group' || cls.startsWith('group/')) {
            out.group = cls === 'group' ? 'group' : cls.slice(6);
            out.calls.push(`.group("${out.group}")`);
            if (stats) stats.classesMapped++;
            continue;
        }
        if (cls.startsWith('peer')) {
            if (stats) stats.classesDropped++;
            continue;
        }
        const { variants, base } = splitVariants(cls);
        if (variants.length && DROPPED.test(cls)) {
            if (stats) stats.classesDropped++;
            continue;
        }
        const r = mapBaseClass(base, facts);
        if (r.kind === 'dropped') {
            if (stats) stats.classesDropped++;
            continue;
        }
        let wrapped: string[] | null = null;
        if (r.kind === 'calls') {
            if (variants.length === 0) wrapped = r.calls;
            else if (variants.length === 1 && variants[0] === 'hover') {
                wrapped = [`.hover(|s| s${r.calls.join('')})`];
                out.needsId = true;
            } else if (
                variants.length === 1 &&
                /^group-hover(\/[\w-]+)?$/.test(variants[0])
            ) {
                const name = variants[0].includes('/')
                    ? variants[0].split('/')[1]
                    : 'group';
                wrapped = [`.group_hover("${name}", |s| s${r.calls.join('')})`];
            } else if (
                variants.length === 1 &&
                (variants[0] === 'disabled' || variants[0] === 'dark')
            ) {
                if (stats) stats.classesDropped++;
                continue;
            }
            if (wrapped && r.border === 'width') out.hasBorderWidth = true;
            if (wrapped && r.border === 'color') out.hasBorderColor = true;
            if (wrapped && /overflow_[xy]_scroll/.test(r.calls.join('')))
                out.needsId = true;
        }
        if (wrapped) {
            out.calls.push(...wrapped);
            if (stats) stats.classesMapped++;
        } else {
            out.todos.push(cls);
            if (stats) bump(stats.unmappedClasses, cls);
        }
    }
    return out;
}

// ---------------------------------------------------------------- emitter

interface ComponentInfo {
    name: string;
    params: string[];
}

interface Ctx {
    source: string;
    facts: KitFacts;
    stats: Stats;
    local: Map<string, ComponentInfo>;
    imports: Map<string, string>;
    component: string;
    ids: number;
    indent: string;
}

function src(ctx: Ctx, node: B.Node): string {
    return ctx.source.slice(node.start ?? 0, node.end ?? 0);
}

function oneLine(text: string, max = 90): string {
    const s = text.replace(/\s+/g, ' ').trim();
    return s.length > max ? `${s.slice(0, max - 1)}…` : s;
}

export function todoKind(note: string): string {
    if (/has no kit mapping|^menu child|return these entries/.test(note))
        return 'unmapped component';
    if (/^classes [^f]/.test(note)) return 'unmapped classes';
    if (/^dynamic classes|^classes from|className/.test(note))
        return 'dynamic classes';
    if (note.startsWith('grid columns')) return 'grid layout';
    if (
        /State entity|DialogHandle|selected tab|index of|width|count \/ open/.test(
            note
        )
    )
        return 'state wiring';
    if (/icon/.test(note)) return 'icons';
    if (
        /spread|props not in signature|attribute|inline style|^on[A-Z]/.test(
            note
        )
    )
        return 'props/attributes';
    if (/fragment/.test(note)) return 'fragments';
    return 'other';
}

function todo(ctx: Ctx, note: string): string {
    ctx.stats.todos++;
    bump(ctx.stats.todoKinds, todoKind(note));
    return `/* ${TODO}: ${note.replace(/\*\//g, '* /')} */`;
}

function nextId(ctx: Ctx, what: string): string {
    ctx.ids++;
    return `"${kebab(ctx.component)}-${what}-${ctx.ids}"`;
}

function rustString(text: string): string {
    return JSON.stringify(text);
}

/** Best-effort JS expression → Rust. Falls back to `todo!("js")`. */
function expr(ctx: Ctx, node: B.Node, count = true): string {
    if (count && !isLiteral(node)) ctx.stats.dataExprs++;
    return exprInner(ctx, node);
}

function isLiteral(node: B.Node): boolean {
    return (
        node.type === 'StringLiteral' ||
        node.type === 'NumericLiteral' ||
        node.type === 'BooleanLiteral' ||
        node.type === 'NullLiteral' ||
        (node.type === 'CallExpression' &&
            node.callee.type === 'Identifier' &&
            node.callee.name === 't' &&
            node.arguments[0]?.type === 'StringLiteral')
    );
}

function fallback(ctx: Ctx, node: B.Node): string {
    ctx.stats.todos++;
    bump(ctx.stats.todoKinds, 'js expression');
    return `todo!(${rustString(oneLine(src(ctx, node), 80))})`;
}

function exprInner(ctx: Ctx, node: B.Node): string {
    switch (node.type) {
        case 'StringLiteral':
            return rustString(node.value);
        case 'NumericLiteral':
            return String(node.value);
        case 'BooleanLiteral':
            return String(node.value);
        case 'NullLiteral':
            return 'None';
        case 'Identifier':
            return node.name === 'undefined' ? 'None' : ident(node.name);
        case 'TSAsExpression':
        case 'TSNonNullExpression':
        case 'TSSatisfiesExpression':
        case 'ParenthesizedExpression':
            return exprInner(ctx, node.expression);
        case 'MemberExpression':
        case 'OptionalMemberExpression': {
            if (node.computed) {
                return `${exprInner(ctx, node.object)}[${exprInner(ctx, node.property)}]`;
            }
            const prop = (node.property as B.Identifier).name;
            const obj = exprInner(ctx, node.object);
            if (prop === 'length') return `${obj}.len()`;
            return `${obj}.${METHOD[prop] ?? ident(prop)}`;
        }
        case 'UnaryExpression':
            if (node.operator === '!') return `!${wrap(ctx, node.argument)}`;
            if (node.operator === '-') return `-${wrap(ctx, node.argument)}`;
            return fallback(ctx, node);
        case 'BinaryExpression': {
            const strict: Record<string, string> = { '===': '==', '!==': '!=' };
            const op = strict[node.operator] ?? node.operator;
            if (
                ![
                    '==',
                    '!=',
                    '<',
                    '>',
                    '<=',
                    '>=',
                    '+',
                    '-',
                    '*',
                    '/',
                    '%'
                ].includes(op)
            )
                return fallback(ctx, node);
            return `${wrap(ctx, node.left)} ${op} ${wrap(ctx, node.right)}`;
        }
        case 'LogicalExpression':
            if (node.operator === '??')
                return `${wrap(ctx, node.left)}.unwrap_or(${exprInner(ctx, node.right)})`;
            return `${wrap(ctx, node.left)} ${node.operator} ${wrap(ctx, node.right)}`;
        case 'ConditionalExpression':
            return `if ${condInner(ctx, node.test)} { ${exprInner(ctx, node.consequent)} } else { ${exprInner(ctx, node.alternate)} }`;
        case 'TemplateLiteral': {
            let fmtStr = '';
            node.quasis.forEach((q, i) => {
                fmtStr += (q.value.cooked ?? '').replace(/[{}]/g, '$&$&');
                if (i < node.expressions.length) fmtStr += '{}';
            });
            const args = node.expressions.map((e) => exprInner(ctx, e));
            return args.length
                ? `format!(${rustString(fmtStr)}, ${args.join(', ')})`
                : rustString(fmtStr);
        }
        case 'CallExpression':
            return callExpr(ctx, node);
        default:
            return fallback(ctx, node);
    }
}

const METHOD: Record<string, string> = {
    includes: 'contains',
    toLowerCase: 'to_lowercase',
    toUpperCase: 'to_uppercase',
    trim: 'trim',
    some: 'iter().any',
    every: 'iter().all',
    find: 'iter().find',
    filter: 'iter().filter',
    join: 'join',
    toString: 'to_string'
};

/** A JS truthiness test → a Rust bool (`.length` → `!is_empty()`). */
function cond(ctx: Ctx, node: B.Node): string {
    ctx.stats.dataExprs++;
    return condInner(ctx, node);
}

function condInner(ctx: Ctx, node: B.Node): string {
    if (node.type === 'ParenthesizedExpression')
        return condInner(ctx, node.expression);
    if (
        node.type === 'MemberExpression' &&
        !node.computed &&
        (node.property as B.Identifier).name === 'length'
    ) {
        return `!${wrap(ctx, node.object)}.is_empty()`;
    }
    if (node.type === 'UnaryExpression' && node.operator === '!') {
        const a = node.argument;
        if (
            a.type === 'MemberExpression' &&
            !a.computed &&
            (a.property as B.Identifier).name === 'length'
        ) {
            return `${wrap(ctx, a.object)}.is_empty()`;
        }
        return `!${condWrap(ctx, a)}`;
    }
    if (node.type === 'LogicalExpression' && node.operator !== '??') {
        return `${condWrap(ctx, node.left)} ${node.operator} ${condWrap(ctx, node.right)}`;
    }
    return exprInner(ctx, node);
}

function condWrap(ctx: Ctx, node: B.Node): string {
    const s = condInner(ctx, node);
    return /^[\w.!()"&:]+$/.test(s) ? s : `(${s})`;
}

/** `x` used as a value inside `body` → `.when_some(x, |el, x| ..)`. */
function optionalName(ctx: Ctx, test: B.Node, body: B.Node): string | null {
    if (test.type !== 'Identifier') return null;
    const text = src(ctx, body);
    return new RegExp(`\\b${test.name}\\b`).test(text) ? test.name : null;
}

function wrap(ctx: Ctx, node: B.Node): string {
    const s = exprInner(ctx, node);
    return /^[\w.!()"&:]+$/.test(s) ? s : `(${s})`;
}

function callExpr(ctx: Ctx, node: B.CallExpression): string {
    const callee = node.callee;
    if (callee.type === 'Identifier' && callee.name === 't') {
        const [key, params] = node.arguments;
        const keyCode =
            key?.type === 'StringLiteral'
                ? rustString(key.value)
                : key
                  ? `&${exprInner(ctx, key)}`
                  : '""';
        if (params?.type === 'ObjectExpression') {
            const pairs = params.properties.map((prop) => {
                if (prop.type !== 'ObjectProperty') return fallback(ctx, prop);
                const name =
                    prop.key.type === 'Identifier'
                        ? prop.key.name
                        : src(ctx, prop.key);
                return `(${rustString(name)}, ${exprInner(ctx, prop.value)}.to_string())`;
            });
            if (
                params.properties.some(
                    (p) =>
                        p.type === 'ObjectProperty' &&
                        p.key.type === 'Identifier' &&
                        p.key.name === 'count'
                )
            ) {
                return `t_count(${keyCode}, /* count */ 0, &[${pairs.join(', ')}], cx)`;
            }
            return `t_with(${keyCode}, &[${pairs.join(', ')}], cx)`;
        }
        return `t(${keyCode}, cx)`;
    }
    if (callee.type === 'Identifier' || callee.type === 'MemberExpression') {
        const name = exprInner(ctx, callee);
        if (name.includes('todo!')) return fallback(ctx, node);
        const args = node.arguments.map((a) =>
            a.type === 'ArrowFunctionExpression' ||
            a.type === 'FunctionExpression'
                ? closure(ctx, a)
                : exprInner(ctx, a)
        );
        return `${name}(${args.join(', ')})`;
    }
    return fallback(ctx, node);
}

function closure(
    ctx: Ctx,
    fn: B.ArrowFunctionExpression | B.FunctionExpression
): string {
    const params = fn.params.map((p) =>
        p.type === 'Identifier' ? ident(p.name) : '_'
    );
    if (fn.body.type !== 'BlockStatement') {
        return `|${params.join(', ')}| ${exprInner(ctx, fn.body)}`;
    }
    return `|${params.join(', ')}| ${fallback(ctx, fn.body)}`;
}

// ---- JSX helpers

type JsxChild = B.JSXElement['children'][number];

function elementName(el: B.JSXElement): string {
    const n = el.openingElement.name;
    if (n.type === 'JSXIdentifier') return n.name;
    if (n.type === 'JSXMemberExpression') {
        const parts: string[] = [];
        let cur: B.JSXMemberExpression | B.JSXIdentifier = n;
        while (cur.type === 'JSXMemberExpression') {
            parts.unshift(cur.property.name);
            cur = cur.object as B.JSXMemberExpression | B.JSXIdentifier;
        }
        parts.unshift(cur.name);
        return parts.join('.');
    }
    return `${n.namespace.name}:${n.name.name}`;
}

function attrs(el: B.JSXElement): Map<string, B.JSXAttribute['value']> {
    const map = new Map<string, B.JSXAttribute['value']>();
    for (const a of el.openingElement.attributes) {
        if (a.type === 'JSXAttribute') {
            const name =
                a.name.type === 'JSXIdentifier'
                    ? a.name.name
                    : `${a.name.namespace.name}:${a.name.name.name}`;
            map.set(name, a.value);
        }
    }
    return map;
}

function spreads(el: B.JSXElement): number {
    return el.openingElement.attributes.filter(
        (a) => a.type === 'JSXSpreadAttribute'
    ).length;
}

/** The expression of an attribute value (`{x}` → x, `"s"` → literal). */
function attrNode(value: B.JSXAttribute['value'] | undefined): B.Node | null {
    if (value === undefined) return null;
    if (value === null)
        return { type: 'BooleanLiteral', value: true } as B.BooleanLiteral;
    if (value.type === 'JSXExpressionContainer') {
        return value.expression.type === 'JSXEmptyExpression'
            ? null
            : value.expression;
    }
    return value;
}

function stringAttr(value: B.JSXAttribute['value'] | undefined): string | null {
    const n = attrNode(value);
    return n?.type === 'StringLiteral' ? n.value : null;
}

function meaningful(children: JsxChild[]): JsxChild[] {
    return children.filter((c) => {
        if (c.type === 'JSXText') return c.value.trim() !== '';
        if (c.type === 'JSXExpressionContainer')
            return c.expression.type !== 'JSXEmptyExpression';
        return true;
    });
}

function isIcon(ctx: Ctx, el: B.JSXElement): boolean {
    const name = elementName(el);
    return /^[A-Z]\w*Icon$/.test(name) && !ctx.local.has(name);
}

// ---- class handling

interface Styled {
    calls: string[];
    notes: string[];
    needsId: boolean;
    group: string | null;
    sizePx: number | null;
    color: string | null;
}

/** `grid-cols-[4.75rem_1rem_minmax(0,16rem)_5rem]` → `76px | 16px | 0..256px | 80px`. */
export function gridColumns(cls: string): string {
    const body = /^grid-cols-\[(.*)\]$/.exec(cls)?.[1] ?? cls;
    const px = (v: string) => {
        const m = /^(\d+(?:\.\d+)?)(rem|px)$/.exec(v);
        if (!m) return v;
        return `${fmt(Number(m[1]) * (m[2] === 'rem' ? 16 : 1)).replace(/\.$/, '')}px`;
    };
    return body
        .split('_')
        .map((col) => {
            const mm = /^minmax\(([^,]+),([^)]+)\)$/.exec(col);
            return mm ? `${px(mm[1])}..${px(mm[2])}` : px(col);
        })
        .join(' | ');
}

function classAttr(ctx: Ctx, el: B.JSXElement): Styled {
    const out: Styled = {
        calls: [],
        notes: [],
        needsId: false,
        group: null,
        sizePx: null,
        color: null
    };
    const value = attrs(el).get('className');
    const node = attrNode(value);
    if (!node) return out;
    let border = { width: false, color: false };
    const addStatic = (classes: string, into: string[]) => {
        const r = mapClasses(classes, ctx.facts, ctx.stats);
        const template = r.todos.find((c) => c.startsWith('grid-cols-['));
        if (template) {
            // GPUI grids only repeat equal columns: a flex row with sized cells instead
            const i = r.calls.indexOf('.grid()');
            if (i >= 0) r.calls.splice(i, 1, '.flex()', '.flex_row()');
            r.todos.splice(r.todos.indexOf(template), 1);
            out.notes.push(
                `grid columns ${gridColumns(template)}: size each child cell (.w(..) / .flex_1())`
            );
        }
        into.push(...r.calls);
        if (r.todos.length) {
            out.notes.push(`classes ${r.todos.join(' ')}`);
        }
        out.needsId ||= r.needsId;
        out.group ??= r.group;
        border = {
            width: border.width || r.hasBorderWidth,
            color: border.color || r.hasBorderColor
        };
        const size = /(?:^|\s)size-(\d+(?:\.\d+)?)(?:\s|$)/.exec(classes);
        if (size) out.sizePx = Number(size[1]) * 4;
        const col = /(?:^|\s)text-([\w-]+(?:\/\d+)?)(?:\s|$)/.exec(classes);
        if (col) {
            const c = color(col[1], ctx.facts);
            if (c) out.color = colorCode(c);
        }
    };
    const visit = (n: B.Node, into: string[]) => {
        switch (n.type) {
            case 'StringLiteral':
                addStatic(n.value, into);
                return;
            case 'TemplateLiteral':
                n.quasis.forEach((q) => addStatic(q.value.cooked ?? '', into));
                if (n.expressions.length) {
                    out.notes.push(
                        `dynamic classes ${n.expressions.map((e) => oneLine(src(ctx, e), 50)).join(', ')}`
                    );
                }
                return;
            case 'CallExpression':
                if (
                    n.callee.type === 'Identifier' &&
                    ['cn', 'clsx', 'twMerge', 'cx'].includes(n.callee.name)
                ) {
                    for (const a of n.arguments) visit(a, into);
                    return;
                }
                break;
            case 'LogicalExpression':
                if (n.operator === '&&') {
                    const inner: string[] = [];
                    visit(n.right, inner);
                    if (inner.length)
                        into.push(
                            `.when(${cond(ctx, n.left)}, |el| el${inner.join('')})`
                        );
                    return;
                }
                break;
            case 'ConditionalExpression': {
                const a: string[] = [];
                const b: string[] = [];
                visit(n.consequent, a);
                visit(n.alternate, b);
                if (a.length && b.length)
                    into.push(
                        `.when_else(${cond(ctx, n.test)}, |el| el${a.join('')}, |el| el${b.join('')})`
                    );
                else if (a.length)
                    into.push(
                        `.when(${cond(ctx, n.test)}, |el| el${a.join('')})`
                    );
                else if (b.length)
                    into.push(
                        `.when(!${condWrap(ctx, n.test)}, |el| el${b.join('')})`
                    );
                return;
            }
            case 'Identifier':
                if (n.name === 'className') {
                    out.notes.push('className prop passed through');
                    return;
                }
                break;
            case 'NullLiteral':
                return;
        }
        if (n.type === 'Identifier' && n.name === 'undefined') return;
        out.notes.push(`classes from ${oneLine(src(ctx, n), 60)}`);
    };
    visit(node, out.calls);
    if (border.width && !border.color)
        out.calls.push('.border_color(p.get("border"))');
    return out;
}

// ---- element emitter

const INTRINSIC =
    /^(div|span|p|section|header|footer|nav|main|aside|article|ul|ol|li|label|h[1-6]|strong|em|small|b|i|dl|dt|dd|figure|figcaption|time|code|pre|form|fieldset|table|thead|tbody|tr|td|th)$/;

function pad(ctx: Ctx): string {
    return ctx.indent;
}

function deeper<T>(ctx: Ctx, f: () => T): T {
    const saved = ctx.indent;
    ctx.indent += '    ';
    try {
        return f();
    } finally {
        ctx.indent = saved;
    }
}

/** Children of an element as `.child(..)` / `.when(..)` / `.children(..)`. */
function childCalls(ctx: Ctx, children: JsxChild[]): string[] {
    const out: string[] = [];
    for (const c of meaningful(children)) {
        switch (c.type) {
            case 'JSXText':
                out.push(`.child(${rustString(oneLine(c.value, 200))})`);
                break;
            case 'JSXElement':
                out.push(`.child(${element(ctx, c)})`);
                break;
            case 'JSXFragment':
                out.push(...childCalls(ctx, c.children));
                break;
            case 'JSXExpressionContainer':
                out.push(exprChild(ctx, c.expression as B.Expression));
                break;
            case 'JSXSpreadChild':
                out.push(todo(ctx, 'spread child'));
                break;
        }
    }
    return out;
}

function isJsx(
    n: B.Node | null | undefined
): n is B.JSXElement | B.JSXFragment {
    return !!n && (n.type === 'JSXElement' || n.type === 'JSXFragment');
}

function jsxValue(ctx: Ctx, n: B.Node): string {
    if (n.type === 'JSXElement') return element(ctx, n);
    if (n.type === 'JSXFragment') return fragment(ctx, n);
    if (n.type === 'ParenthesizedExpression')
        return jsxValue(ctx, n.expression);
    if (
        n.type === 'ConditionalExpression' &&
        (isJsx(n.consequent) || isJsx(n.alternate))
    ) {
        const a = isNullish(n.consequent)
            ? 'div()'
            : jsxValue(ctx, n.consequent);
        const b = isNullish(n.alternate) ? 'div()' : jsxValue(ctx, n.alternate);
        return `if ${expr(ctx, n.test)} {\n${pad(ctx)}    ${a}.into_any_element()\n${pad(ctx)}} else {\n${pad(ctx)}    ${b}.into_any_element()\n${pad(ctx)}}`;
    }
    return expr(ctx, n);
}

function isNullish(n: B.Node): boolean {
    return (
        n.type === 'NullLiteral' ||
        (n.type === 'Identifier' && n.name === 'undefined') ||
        (n.type === 'BooleanLiteral' && n.value === false)
    );
}

function whenChild(
    ctx: Ctx,
    test: B.Node,
    body: B.Node,
    negate: boolean
): string {
    const value = () => deeper(ctx, () => jsxValue(ctx, body));
    const name = negate ? null : optionalName(ctx, test, body);
    if (name) {
        ctx.stats.dataExprs++;
        return `.when_some(${ident(name)}, |el, ${ident(name)}| el.child(${value()}))`;
    }
    const c = negate ? `!${condWrap(ctx, test)}` : cond(ctx, test);
    if (negate) ctx.stats.dataExprs++;
    return `.when(${c}, |el| el.child(${value()}))`;
}

function exprChild(ctx: Ctx, e: B.Expression): string {
    const inner = e.type === 'ParenthesizedExpression' ? e.expression : e;
    if (isJsx(inner)) return `.child(${jsxValue(ctx, inner)})`;
    if (inner.type === 'LogicalExpression' && inner.operator === '&&') {
        return whenChild(ctx, inner.left, inner.right, false);
    }
    if (inner.type === 'ConditionalExpression') {
        const yes = isNullish(inner.consequent);
        const no = isNullish(inner.alternate);
        if (yes && !no)
            return whenChild(ctx, inner.test, inner.alternate, true);
        if (no && !yes)
            return whenChild(ctx, inner.test, inner.consequent, false);
        return `.child(${jsxValue(ctx, inner)})`;
    }
    if (
        inner.type === 'CallExpression' &&
        inner.callee.type === 'MemberExpression' &&
        !inner.callee.computed &&
        (inner.callee.property as B.Identifier).name === 'map'
    ) {
        const fn = inner.arguments[0];
        const list = expr(ctx, inner.callee.object);
        if (
            fn &&
            (fn.type === 'ArrowFunctionExpression' ||
                fn.type === 'FunctionExpression')
        ) {
            const params = fn.params.map((p) =>
                p.type === 'Identifier'
                    ? ident(p.name)
                    : todo(ctx, `destructured ${oneLine(src(ctx, p), 40)}`)
            );
            const body = returnedJsx(fn);
            const value = body
                ? deeper(ctx, () => jsxValue(ctx, body))
                : fallback(ctx, fn.body);
            const enumerate = params.length > 1;
            const pat = enumerate
                ? `(${params[1]}, ${params[0]})`
                : (params[0] ?? '_');
            return `.children(${list}.iter()${enumerate ? '.enumerate()' : ''}.map(|${pat}| ${value}))`;
        }
    }
    if (
        inner.type === 'CallExpression' &&
        inner.callee.type === 'Identifier' &&
        inner.callee.name === 't'
    ) {
        return `.child(${expr(ctx, inner)})`;
    }
    return `.child(${expr(ctx, inner)})`;
}

/** The JSX an arrow / function returns (expression body or last return). */
function returnedJsx(
    fn: B.ArrowFunctionExpression | B.FunctionExpression | B.FunctionDeclaration
): B.Node | null {
    if (fn.body.type !== 'BlockStatement') {
        const b =
            fn.body.type === 'ParenthesizedExpression'
                ? fn.body.expression
                : fn.body;
        return b;
    }
    const last = [...fn.body.body]
        .reverse()
        .find((s) => s.type === 'ReturnStatement') as
        | B.ReturnStatement
        | undefined;
    return last?.argument ?? null;
}

function fragment(ctx: Ctx, f: B.JSXFragment): string {
    const kids = deeper(ctx, () => childCalls(ctx, f.children));
    return chain(
        ctx,
        `div() ${todo(ctx, 'fragment: inline these children into the parent')}`,
        kids
    );
}

function chain(ctx: Ctx, head: string, calls: string[]): string {
    if (calls.length === 0) return head;
    const flat = head + calls.join('');
    if (flat.length < 80 && !flat.includes('\n')) return flat;
    return head + calls.map((c) => `\n${pad(ctx)}    ${c}`).join('');
}

/** Style calls plus a TODO per class note. */
function classCalls(ctx: Ctx, el: B.JSXElement): string[] {
    const st = classAttr(ctx, el);
    return [...st.calls, ...withNotes(ctx, st.notes)];
}

function withNotes(ctx: Ctx, notes: string[]): string[] {
    return notes.map((n) => todo(ctx, n));
}

function element(ctx: Ctx, el: B.JSXElement): string {
    ctx.stats.elements++;
    const name = elementName(el);
    if (INTRINSIC.test(name)) {
        ctx.stats.elementsMapped++;
        return intrinsic(ctx, el, name);
    }
    if (name === 'button' || name === 'a') {
        ctx.stats.elementsMapped++;
        return intrinsic(ctx, el, name);
    }
    if (name === 'img') {
        ctx.stats.elementsMapped++;
        const s = classAttr(ctx, el);
        const srcAttr = attrNode(attrs(el).get('src'));
        return chain(
            ctx,
            `RemoteImage::new(${srcAttr ? expr(ctx, srcAttr) : '""'})`,
            [
                ...withNotes(ctx, [
                    'img classes: size/round via RemoteImage::rounded, wrap in a sized div'
                ]),
                ...(s.calls.length
                    ? [`/* classes: ${s.calls.join('')} */`]
                    : [])
            ]
        );
    }
    if (isIcon(ctx, el)) {
        ctx.stats.elementsMapped++;
        return lucide(ctx, el, name);
    }
    const kit =
        KIT[name] ??
        (/^(DropdownMenu|ContextMenu)(Checkbox|Radio)?(Item|Separator|Label|Group|Content|RadioGroup|Sub)$/.test(
            name
        )
            ? standaloneMenu
            : undefined) ??
        (/\.Provider$|Context$/.test(name) ? passthrough : undefined) ??
        (name.endsWith('.Icon') ? dynamicIcon : undefined);
    if (kit) {
        const out = kit(ctx, el);
        if (out !== null) {
            ctx.stats.elementsMapped++;
            return out;
        }
    }
    const local = ctx.local.get(name);
    if (local) {
        ctx.stats.elementsMapped++;
        return localCall(ctx, el, local);
    }
    bump(ctx.stats.unmapped, name);
    ctx.stats.unmappedFrom[name] =
        ctx.imports.get(name.split('.')[0]) ?? '(this file)';
    return unmapped(ctx, el, name);
}

function lucide(ctx: Ctx, el: B.JSXElement, name: string): string {
    const s = classAttr(ctx, el);
    const icon = lucideName(name);
    const size = s.sizePx ?? 16;
    const col = s.color ?? 'p.get("foreground")';
    const head = `icon(${rustString(icon)}, ${fmt(size)}, ${col})`;
    const extra = s.calls.filter(
        (c) => !c.startsWith('.size(') && !c.startsWith('.text_color(')
    );
    const notes = [...s.notes];
    if (!ctx.facts.icons.has(icon))
        notes.push(`icon "${icon}" not in kit assets`);
    return chain(ctx, head, [...extra, ...withNotes(ctx, notes)]);
}

function intrinsic(ctx: Ctx, el: B.JSXElement, name: string): string {
    const a = attrs(el);
    const s = classAttr(ctx, el);
    const calls = [...s.calls];
    const notes = [...s.notes];
    let needsId = s.needsId;
    for (const [key, value] of a) {
        if (
            key === 'className' ||
            key === 'key' ||
            key.startsWith('aria-') ||
            key.startsWith('data-') ||
            key === 'role' ||
            key === 'id' ||
            key === 'htmlFor' ||
            key === 'type' ||
            key === 'tabIndex' ||
            key === 'ref'
        )
            continue;
        const node = attrNode(value);
        if (/^on[A-Z]/.test(key)) {
            ctx.stats.handlers++;
            needsId ||= key === 'onClick';
            calls.push(handler(ctx, key, node));
            continue;
        }
        if (key === 'title' && node) {
            needsId = true;
            calls.push(`.tooltip(title_tip(${expr(ctx, node)}))`);
            continue;
        }
        if (key === 'style') {
            notes.push(`inline style ${oneLine(src(ctx, node ?? el), 60)}`);
            continue;
        }
        notes.push(`attribute ${key}`);
    }
    if (spreads(el)) notes.push('spread props');
    if (name === 'button' || name === 'a') {
        needsId = true;
        if (!calls.some((c) => c.startsWith('.cursor_')))
            calls.push('.cursor_pointer()');
    }
    const head = needsId ? `div().id(${nextId(ctx, name)})` : 'div()';
    const kids = deeper(ctx, () => childCalls(ctx, el.children));
    return chain(ctx, head, [...calls, ...withNotes(ctx, notes), ...kids]);
}

const EVENT: Record<string, string> = {
    onClick: 'on_click',
    onMouseDown: 'on_mouse_down(MouseButton::Left, ',
    onMouseUp: 'on_mouse_up(MouseButton::Left, ',
    onContextMenu: 'on_mouse_down(MouseButton::Right, ',
    onDoubleClick: 'on_click',
    onMouseEnter: 'on_hover',
    onMouseLeave: 'on_hover',
    onKeyDown: 'on_key_down',
    onScroll: 'on_scroll_wheel'
};

function handler(ctx: Ctx, key: string, node: B.Node | null): string {
    const what = node ? oneLine(src(ctx, node), 60) : key;
    const method = EVENT[key];
    if (!method) return todo(ctx, `${key}={${what}}`);
    const open = method.endsWith(', ') ? `.${method}` : `.${method}(`;
    return `${open}move |_, _window, _cx| { /* ${what.replace(/\*\//g, '* /')} */ })`;
}

function unmapped(ctx: Ctx, el: B.JSXElement, name: string): string {
    const props = [...attrs(el).keys()].filter((k) => k !== 'key');
    const head = `div() ${todo(ctx, `<${name}${props.length ? ` ${props.join(' ')}` : ''}> has no kit mapping`)}`;
    const s = classAttr(ctx, el);
    const kids = deeper(ctx, () => childCalls(ctx, el.children));
    return chain(ctx, head, [...s.calls, ...withNotes(ctx, s.notes), ...kids]);
}

function localCall(ctx: Ctx, el: B.JSXElement, info: ComponentInfo): string {
    const a = attrs(el);
    const args = info.params.map((p) => {
        if (p === 'children') {
            const kids = meaningful(el.children);
            if (!kids.length) return 'None';
            return deeper(ctx, () =>
                chain(ctx, 'div()', childCalls(ctx, el.children))
            );
        }
        if (!a.has(p)) return 'Default::default()';
        const node = attrNode(a.get(p));
        if (!node) return 'true';
        if (/^on[A-Z]/.test(p)) {
            ctx.stats.handlers++;
            return `move |_window, _cx| { /* ${oneLine(src(ctx, node), 60).replace(/\*\//g, '* /')} */ }`;
        }
        return isJsx(node)
            ? deeper(ctx, () => jsxValue(ctx, node))
            : expr(ctx, node);
    });
    const extra = [...a.keys()].filter(
        (k) => k !== 'key' && !info.params.includes(k) && info.params.length > 0
    );
    const notes = extra.length
        ? ` ${todo(ctx, `props not in signature: ${extra.join(', ')}`)}`
        : '';
    return `${snake(info.name)}(${[...args, 'cx'].join(', ')})${notes}`;
}

// ---- kit component mappings

type Mapper = (ctx: Ctx, el: B.JSXElement) => string | null;

const VARIANT: Record<string, string> = {
    default: 'Default',
    outline: 'Outline',
    secondary: 'Secondary',
    ghost: 'Ghost',
    destructive: 'Destructive',
    link: 'Link'
};

const BUTTON_SIZE: Record<string, string> = {
    xs: 'Xs',
    sm: 'Sm',
    default: 'Default',
    lg: 'Lg',
    icon: 'Icon',
    'icon-sm': 'IconSm',
    'icon-xs': 'IconXsMd'
};

/** `"outline"` or `cond ? 'secondary' : 'outline'` → enum code. */
function enumValue(
    ctx: Ctx,
    node: B.Node | null,
    table: Record<string, string>,
    ty: string
): string | null {
    if (!node) return null;
    if (node.type === 'StringLiteral')
        return table[node.value]
            ? `${ty}::${table[node.value]}`
            : todo(ctx, `${ty} "${node.value}"`);
    if (node.type === 'ConditionalExpression') {
        const a = enumValue(ctx, node.consequent, table, ty);
        const b = enumValue(ctx, node.alternate, table, ty);
        return `if ${cond(ctx, node.test)} { ${a} } else { ${b} }`;
    }
    return todo(ctx, `${ty} from ${oneLine(src(ctx, node), 50)}`);
}

/** Text of children: one literal, `t()` call or expression; icons split out. */
function labelAndIcons(
    ctx: Ctx,
    el: B.JSXElement
): {
    label: string;
    icon: string | null;
    iconEnd: string | null;
    rest: number;
} {
    let label: string | null = null;
    let icon: string | null = null;
    let iconEnd: string | null = null;
    let rest = 0;
    for (const c of meaningful(el.children)) {
        if (c.type === 'JSXElement' && isIcon(ctx, c)) {
            const name = lucideName(elementName(c));
            const end =
                stringAttr(attrs(c).get('data-icon')) === 'inline-end' ||
                label !== null;
            if (end) iconEnd = name;
            else icon = name;
            if (!ctx.facts.icons.has(name)) {
                ctx.stats.todos++;
                bump(ctx.stats.todoKinds, 'icons');
            }
            continue;
        }
        if (c.type === 'JSXText') {
            label = rustString(oneLine(c.value, 120));
            continue;
        }
        if (c.type === 'JSXExpressionContainer' && !isJsx(c.expression)) {
            label = expr(ctx, c.expression as B.Node);
            continue;
        }
        if (c.type === 'JSXElement' && label === null) {
            // <span className="truncate">{label}</span> wrappers
            const inner = meaningful(c.children);
            if (
                inner.length === 1 &&
                inner[0].type === 'JSXExpressionContainer'
            ) {
                label = expr(ctx, inner[0].expression as B.Node);
                continue;
            }
            if (inner.length === 1 && inner[0].type === 'JSXText') {
                label = rustString(oneLine(inner[0].value, 120));
                continue;
            }
        }
        rest++;
    }
    return { label: label ?? '""', icon, iconEnd, rest };
}

function button(ctx: Ctx, el: B.JSXElement): string {
    const a = attrs(el);
    const { label, icon, iconEnd, rest } = labelAndIcons(ctx, el);
    const calls: string[] = [];
    const variant = enumValue(
        ctx,
        attrNode(a.get('variant')),
        VARIANT,
        'ButtonVariant'
    );
    if (variant && variant !== 'ButtonVariant::Default')
        calls.push(`.variant(${variant})`);
    const size = enumValue(
        ctx,
        attrNode(a.get('size')),
        BUTTON_SIZE,
        'ButtonSize'
    );
    if (size && size !== 'ButtonSize::Default') calls.push(`.size(${size})`);
    if (icon) calls.push(`.icon(${rustString(icon)})`);
    if (iconEnd) calls.push(`.icon_end(${rustString(iconEnd)})`);
    const disabled = attrNode(a.get('disabled'));
    if (disabled) calls.push(`.disabled(${expr(ctx, disabled)})`);
    const title = attrNode(a.get('title'));
    if (title) calls.push(`.title(${expr(ctx, title)})`);
    for (const [key, value] of a) {
        if (/^on[A-Z]/.test(key)) {
            ctx.stats.handlers++;
            calls.push(handler(ctx, key, attrNode(value)));
        }
    }
    const cls = stringAttr(a.get('className'));
    if (cls) calls.push(todo(ctx, `Button className "${cls}"`));
    if (rest) calls.push(todo(ctx, `${rest} extra child element(s)`));
    return chain(ctx, `Button::new(${nextId(ctx, 'button')}, ${label})`, calls);
}

function badge(ctx: Ctx, el: B.JSXElement): string {
    const { label } = labelAndIcons(ctx, el);
    const variant = enumValue(
        ctx,
        attrNode(attrs(el).get('variant')),
        VARIANT,
        'BadgeVariant'
    );
    return `Badge::new(${label})${variant && variant !== 'BadgeVariant::Default' ? `.variant(${variant})` : ''}`;
}

function toggleLike(kind: 'Switch' | 'Checkbox'): Mapper {
    return (ctx, el) => {
        const a = attrs(el);
        const checked = attrNode(a.get('checked'));
        const calls: string[] = [];
        const disabled = attrNode(a.get('disabled'));
        if (disabled) calls.push(`.disabled(${expr(ctx, disabled)})`);
        const change = attrNode(a.get('onCheckedChange'));
        if (change) {
            ctx.stats.handlers++;
            calls.push(
                `.on_change(move |_checked, _window, _cx| { /* ${oneLine(src(ctx, change), 60)} */ })`
            );
        }
        return chain(
            ctx,
            `${kind}::new(${nextId(ctx, kind.toLowerCase())}, ${checked ? expr(ctx, checked) : 'false'})`,
            calls
        );
    };
}

function findChild(el: B.JSXElement, name: string): B.JSXElement | null {
    for (const c of el.children) {
        if (c.type === 'JSXElement') {
            if (elementName(c) === name) return c;
            const deep = findChild(c, name);
            if (deep) return deep;
        }
    }
    return null;
}

/** `render={<Button/>}` or the trigger's children. */
function triggerOf(ctx: Ctx, trigger: B.JSXElement | null): string {
    if (!trigger) return todo(ctx, 'no trigger');
    const render = attrNode(attrs(trigger).get('render'));
    if (render?.type === 'JSXElement') {
        // children of the trigger become the rendered element's children
        const merged: B.JSXElement = {
            ...render,
            children: [...render.children, ...trigger.children]
        };
        return element(ctx, merged);
    }
    const kids = meaningful(trigger.children);
    if (kids.length === 1 && kids[0].type === 'JSXElement')
        return element(ctx, kids[0]);
    return chain(ctx, 'div()', childCalls(ctx, trigger.children));
}

function tooltip(ctx: Ctx, el: B.JSXElement): string {
    if (attrs(el).has('content')) {
        const r = labelTooltip('content', false)(ctx, el);
        if (r) return r;
    }
    const trigger = findChild(el, 'TooltipTrigger');
    const content = findChild(el, 'TooltipContent');
    if (!trigger || !content) {
        const kids = meaningful(el.children);
        if (kids.length === 1 && kids[0].type === 'JSXElement') {
            return `${element(ctx, kids[0])} ${todo(ctx, 'Tooltip without TooltipContent')}`;
        }
        return chain(
            ctx,
            `div() ${todo(ctx, 'Tooltip without TooltipTrigger/Content')}`,
            childCalls(ctx, el.children)
        );
    }
    const text = labelAndIcons(ctx, content).label;
    const side = stringAttr(attrs(content).get('side'));
    const t = deeper(ctx, () => triggerOf(ctx, trigger));
    const sideCall =
        side && side !== 'top'
            ? `.side(Side::${side[0].toUpperCase()}${side.slice(1)})`
            : '';
    return `Tooltip::new(${nextId(ctx, 'tooltip')}, ${t}, ${text})${sideCall}`;
}

function menuEntries(
    ctx: Ctx,
    el: B.JSXElement | B.JSXFragment,
    into: string[]
) {
    for (const c of meaningful(el.children)) {
        if (c.type === 'JSXElement') {
            const name = elementName(c);
            if (/^(DropdownMenu|ContextMenu)(Radio)?Group$/.test(name)) {
                menuEntries(ctx, c, into);
                continue;
            }
            if (/^(DropdownMenu|ContextMenu)Separator$/.test(name)) {
                into.push('.separator()');
                continue;
            }
            if (/^(DropdownMenu|ContextMenu)Label$/.test(name)) {
                into.push(`.label(${labelAndIcons(ctx, c).label})`);
                continue;
            }
            if (
                /^(DropdownMenu|ContextMenu)(Checkbox|Radio)?Item$/.test(name)
            ) {
                into.push(`.entry(${menuItem(ctx, c)})`);
                continue;
            }
            if (/^(DropdownMenu|ContextMenu)Sub$/.test(name)) {
                into.push(`.entry(${subMenu(ctx, c)})`);
                continue;
            }
            bump(ctx.stats.unmapped, name);
            ctx.stats.unmappedFrom[name] =
                ctx.imports.get(name) ?? '(this file)';
            into.push(todo(ctx, `menu child <${name}>`));
            continue;
        }
        if (c.type === 'JSXExpressionContainer') {
            const e = c.expression;
            if (
                e.type === 'CallExpression' &&
                e.callee.type === 'MemberExpression' &&
                (e.callee.property as B.Identifier).name === 'map'
            ) {
                const fn = e.arguments[0];
                const body =
                    fn &&
                    (fn.type === 'ArrowFunctionExpression' ||
                        fn.type === 'FunctionExpression')
                        ? returnedJsx(fn)
                        : null;
                if (
                    fn &&
                    body?.type === 'JSXElement' &&
                    (fn.type === 'ArrowFunctionExpression' ||
                        fn.type === 'FunctionExpression')
                ) {
                    const param =
                        fn.params[0]?.type === 'Identifier'
                            ? ident(fn.params[0].name)
                            : 'item';
                    into.push(
                        `.map(|menu| ${expr(ctx, e.callee.object)}.iter().fold(menu, |menu, ${param}| menu.entry(${menuItem(ctx, body)})))`
                    );
                    continue;
                }
            }
            into.push(
                todo(ctx, `menu entries from ${oneLine(src(ctx, e), 60)}`)
            );
            continue;
        }
        into.push(todo(ctx, 'menu text child'));
    }
}

function menuItem(ctx: Ctx, el: B.JSXElement): string {
    ctx.stats.elements++;
    ctx.stats.elementsMapped++;
    const a = attrs(el);
    const { label, icon } = labelAndIcons(ctx, el);
    const calls: string[] = [];
    const checked = attrNode(a.get('checked'));
    if (checked) calls.push(`.checked(${expr(ctx, checked)})`);
    const close = attrNode(a.get('closeOnClick'));
    if (close?.type === 'BooleanLiteral' && !close.value)
        calls.push('.keep_open()');
    if (stringAttr(a.get('variant')) === 'destructive')
        calls.push('.destructive()');
    const disabled = attrNode(a.get('disabled'));
    if (disabled) calls.push(`.disabled(${expr(ctx, disabled)})`);
    const select =
        attrNode(a.get('onCheckedChange')) ??
        attrNode(a.get('onClick')) ??
        attrNode(a.get('onSelect'));
    if (select) {
        ctx.stats.handlers++;
        calls.push(
            `.on_select(move |_window, _cx| { /* ${oneLine(src(ctx, select), 60).replace(/\*\//g, '* /')} */ })`
        );
    }
    if (icon) calls.push(`.icon(${rustString(icon)})`);
    return `MenuItem::new(${label})${calls.join('')}`;
}

/** `<DropdownMenuSub>` with its `SubTrigger` and `SubContent` → `SubMenu`. */
function subMenu(ctx: Ctx, el: B.JSXElement): string {
    ctx.stats.elements += 3;
    ctx.stats.elementsMapped += 3;
    const trigger = meaningful(el.children).find(
        (c): c is B.JSXElement =>
            c.type === 'JSXElement' && elementName(c).endsWith('SubTrigger')
    );
    const content = meaningful(el.children).find(
        (c): c is B.JSXElement =>
            c.type === 'JSXElement' && elementName(c).endsWith('SubContent')
    );
    const { label, icon } = trigger
        ? labelAndIcons(ctx, trigger)
        : { label: '""', icon: null };
    const entries: string[] = [];
    if (content) menuEntries(ctx, content, entries);
    // Builder calls → `MenuEntry` values.
    const asEntry = (call: string): string => {
        if (call === '.separator()') return 'MenuEntry::Separator';
        const label = /^\.label\(([\s\S]*)\)$/.exec(call);
        if (label) return `MenuEntry::Label(${label[1]}.into())`;
        const entry = /^\.entry\(([\s\S]*)\)$/.exec(call);
        if (entry) return `${entry[1]}.into()`;
        return call;
    };
    const list = `vec![${entries.map(asEntry).join(', ')}]`;
    const disabled = trigger && attrNode(attrs(trigger).get('disabled'));
    return `SubMenu::new(${label}, ${list})${icon ? `.icon(${rustString(icon)})` : ''}${disabled ? `.disabled(${expr(ctx, disabled)})` : ''}`;
}

function dropdown(ctx: Ctx, el: B.JSXElement): string {
    const trigger = findChild(el, 'DropdownMenuTrigger');
    const content = findChild(el, 'DropdownMenuContent');
    const t = deeper(ctx, () => triggerOf(ctx, trigger));
    const calls: string[] = [];
    if (content) {
        const cls = stringAttr(attrs(content).get('className')) ?? '';
        const w = /(?:^|\s)w-(\d+)(?:\s|$)/.exec(cls);
        if (w) calls.push(`.width(${fmt(Number(w[1]) * 4)})`);
        deeper(ctx, () => menuEntries(ctx, content, calls));
    } else calls.push(todo(ctx, 'no DropdownMenuContent'));
    return chain(ctx, `DropdownMenu::new(${nextId(ctx, 'menu')}, ${t})`, calls);
}

function simple(code: (ctx: Ctx, el: B.JSXElement) => string): Mapper {
    return code;
}

function empty(ctx: Ctx, el: B.JSXElement): string {
    const title = findChild(el, 'EmptyTitle');
    const desc = findChild(el, 'EmptyDescription');
    const calls: string[] = [];
    if (desc) calls.push(`.description(${labelAndIcons(ctx, desc).label})`);
    const media = findChild(el, 'EmptyMedia');
    const ic =
        media &&
        meaningful(media.children).find(
            (c) => c.type === 'JSXElement' && isIcon(ctx, c)
        );
    if (ic && ic.type === 'JSXElement')
        calls.push(`.icon(${rustString(lucideName(elementName(ic)))})`);
    return `Empty::new(${title ? labelAndIcons(ctx, title).label : '""'})${calls.join('')}`;
}

function alertMap(ctx: Ctx, el: B.JSXElement): string {
    const title = findChild(el, 'AlertTitle');
    const desc = findChild(el, 'AlertDescription');
    const variant = stringAttr(attrs(el).get('variant'));
    return `alert(${title ? labelAndIcons(ctx, title).label : '""'}, ${desc ? labelAndIcons(ctx, desc).label : '""'}, AlertVariant::${variant === 'destructive' ? 'Destructive' : 'Default'}, cx)`;
}

function scrollArea(ctx: Ctx, el: B.JSXElement): string {
    const s = classAttr(ctx, el);
    const kids = deeper(ctx, () => childCalls(ctx, el.children));
    return (
        chain(ctx, `ScrollArea::new(${nextId(ctx, 'scroll')})`, [
            ...withNotes(ctx, s.notes),
            ...kids
        ]) + (s.calls.length ? ` /* wrap in div()${s.calls.join('')} */` : '')
    );
}

function skeletonMap(ctx: Ctx, el: B.JSXElement): string {
    return `skeleton_box(${nextId(ctx, 'skeleton')}, div()${classCalls(ctx, el).join('')}, cx)`;
}

function input(ctx: Ctx, _el: B.JSXElement): string {
    ctx.stats.handlers++;
    return `TextInput::new(&${todo(ctx, 'InputState entity (input_state(window, cx, placeholder))')}state)`;
}

function inputGroup(ctx: Ctx, el: B.JSXElement): string {
    ctx.stats.handlers++;
    const calls: string[] = [];
    for (const c of meaningful(el.children)) {
        if (c.type !== 'JSXElement') continue;
        const name = elementName(c);
        if (name === 'InputGroupAddon') {
            const align = stringAttr(attrs(c).get('align'));
            const end = align === 'inline-end';
            const inner = meaningful(c.children);
            const one =
                inner.length === 1 && inner[0].type === 'JSXElement'
                    ? inner[0]
                    : null;
            const value =
                one && isIcon(ctx, one)
                    ? `addon_icon(${rustString(lucideName(elementName(one)))}, cx)`
                    : deeper(ctx, () =>
                          chain(ctx, 'div()', childCalls(ctx, c.children))
                      );
            calls.push(`.${end ? 'suffix' : 'prefix'}(${value})`);
        }
    }
    return chain(
        ctx,
        `TextInput::new(&${todo(ctx, 'InputState entity')}state)`,
        calls
    );
}

function separatorMap(): string {
    return 'separator(cx)';
}

function contextMenu(ctx: Ctx, el: B.JSXElement): string {
    const trigger = findChild(el, 'ContextMenuTrigger');
    const content = findChild(el, 'ContextMenuContent');
    const t = deeper(ctx, () => triggerOf(ctx, trigger));
    const calls: string[] = [];
    if (content) deeper(ctx, () => menuEntries(ctx, content, calls));
    else calls.push(todo(ctx, 'no ContextMenuContent'));
    return chain(
        ctx,
        `ContextMenu::new(${nextId(ctx, 'context-menu')}, ${t})`,
        calls
    );
}

/** Popover / HoverCard: a trigger plus lazily built content. */
function overlay(kind: 'Popover' | 'HoverCard'): Mapper {
    return (ctx, el) => {
        const trigger = findChild(el, `${kind}Trigger`);
        const content = findChild(el, `${kind}Content`);
        const t = deeper(ctx, () => triggerOf(ctx, trigger));
        const body = content
            ? deeper(ctx, () =>
                  chain(ctx, 'div()', [
                      ...classCalls(ctx, content),
                      ...childCalls(ctx, content.children)
                  ])
              )
            : todo(ctx, `no ${kind}Content`);
        return `${kind}::new(${nextId(ctx, kind.toLowerCase())}, ${t})\n${pad(ctx)}    .content(move |_window, cx| {\n${pad(ctx)}        let p = theme(cx).palette();\n${pad(ctx)}        ${body}\n${pad(ctx)}    })`;
    };
}

function collapsible(ctx: Ctx, el: B.JSXElement): string {
    const a = attrs(el);
    const open = attrNode(a.get('open')) ?? attrNode(a.get('defaultOpen'));
    const trigger = findChild(el, 'CollapsibleTrigger');
    const content = findChild(el, 'CollapsibleContent');
    const calls: string[] = [];
    if (trigger)
        calls.push(`.trigger(${deeper(ctx, () => triggerOf(ctx, trigger))})`);
    if (content)
        calls.push(
            `.content(${deeper(ctx, () => chain(ctx, 'div()', [...classCalls(ctx, content), ...childCalls(ctx, content.children)]))})`
        );
    const change = attrNode(a.get('onOpenChange'));
    if (change) {
        ctx.stats.handlers++;
        calls.push(todo(ctx, `onOpenChange ${oneLine(src(ctx, change), 50)}`));
    }
    return chain(
        ctx,
        `Collapsible::new(${nextId(ctx, 'collapsible')}, ${open ? expr(ctx, open) : 'false'})`,
        calls
    );
}

function avatar(ctx: Ctx, el: B.JSXElement): string {
    const image = findChild(el, 'AvatarImage');
    const fb = findChild(el, 'AvatarFallback');
    const srcNode = image ? attrNode(attrs(image).get('src')) : null;
    const s = classAttr(ctx, el);
    const size = s.sizePx;
    const sizeName =
        size === null
            ? 'Default'
            : size <= 24
              ? 'Sm'
              : size >= 40
                ? 'Lg'
                : 'Default';
    const fallback = fb
        ? `.fallback(avatar_fallback(${labelAndIcons(ctx, fb).label}, AvatarSize::${sizeName}, cx))`
        : '';
    return `div()${size !== null ? `.size(px(${fmt(size)}))` : ''}.rounded_full().overflow_hidden().child(RemoteImage::new(${srcNode ? expr(ctx, srcNode) : '""'}).rounded(${fmt((size ?? 32) / 2)})${fallback})`;
}

function itemLabels(ctx: Ctx, el: B.JSXElement, itemName: string): string[] {
    const out: string[] = [];
    const walk = (n: B.JSXElement) => {
        for (const c of n.children) {
            if (c.type !== 'JSXElement') continue;
            if (elementName(c) === itemName)
                out.push(labelAndIcons(ctx, c).label);
            else walk(c);
        }
    };
    walk(el);
    return out;
}

function toggleGroup(ctx: Ctx, el: B.JSXElement): string {
    const labels = itemLabels(ctx, el, 'ToggleGroupItem');
    const calls: string[] = [];
    const value = attrNode(attrs(el).get('value'));
    if (value)
        calls.push(
            `.selected(${todo(ctx, `index of ${oneLine(src(ctx, value), 40)}`)}None)`
        );
    const change = attrNode(attrs(el).get('onValueChange'));
    if (change) {
        ctx.stats.handlers++;
        calls.push(
            `.on_select(move |_index, _window, _cx| { /* ${oneLine(src(ctx, change), 60).replace(/\*\//g, '* /')} */ })`
        );
    }
    return chain(
        ctx,
        `ToggleGroup::new(${nextId(ctx, 'toggle-group')}, [${labels.join(', ')}])`,
        calls
    );
}

function select(ctx: Ctx, el: B.JSXElement): string {
    const labels = itemLabels(ctx, el, 'SelectItem');
    const trigger = findChild(el, 'SelectTrigger');
    const cls = trigger
        ? (stringAttr(attrs(trigger).get('className')) ?? '')
        : '';
    const w = /(?:^|\s)w-(\d+)(?:\s|$)/.exec(cls);
    const width = w ? fmt(Number(w[1]) * 4) : `${todo(ctx, 'width')}160.`;
    const value = attrNode(attrs(el).get('value'));
    ctx.stats.handlers++;
    return `Select::new(${nextId(ctx, 'select')}, [${labels.join(', ')}], ${todo(ctx, `index of ${value ? oneLine(src(ctx, value), 40) : 'value'}`)}0, ${width})`;
}

function toggle(ctx: Ctx, el: B.JSXElement): string {
    const a = attrs(el);
    const { label } = labelAndIcons(ctx, el);
    const calls: string[] = [];
    const pressed = attrNode(a.get('pressed'));
    if (pressed) calls.push(`.pressed(${expr(ctx, pressed)})`);
    const change = attrNode(a.get('onPressedChange'));
    if (change) {
        ctx.stats.handlers++;
        calls.push(
            `.on_change(move |_pressed, _window, _cx| { /* ${oneLine(src(ctx, change), 60).replace(/\*\//g, '* /')} */ })`
        );
    }
    return chain(ctx, `Toggle::new(${nextId(ctx, 'toggle')}, ${label})`, calls);
}

/** Menu pieces outside a menu: a component that returns entries for a parent menu. */
function standaloneMenu(ctx: Ctx, el: B.JSXElement): string {
    const name = elementName(el);
    if (/(Checkbox|Radio)?Item$/.test(name)) return menuItem(ctx, el);
    if (name.endsWith('Sub')) return subMenu(ctx, el);
    if (name.endsWith('Separator')) return 'MenuEntry::Separator';
    if (name.endsWith('Label'))
        return `MenuEntry::Label(${labelAndIcons(ctx, el).label})`;
    const entries: string[] = [];
    deeper(ctx, () => menuEntries(ctx, el, entries));
    return `${todo(ctx, `return these entries as Vec<MenuEntry> for the parent menu (<${name}>)`)}vec![${entries
        .map(
            (e) => `
${pad(ctx)}    /* ${e.replace(/\*\//g, '* /').slice(0, 160)} */`
        )
        .join('')}]`;
}

/** Wrappers that render their children unchanged (context providers, lazy mounts). */
function passthrough(ctx: Ctx, el: B.JSXElement): string {
    const kids = meaningful(el.children);
    if (kids.length === 1 && kids[0].type === 'JSXElement')
        return element(ctx, kids[0]);
    return chain(
        ctx,
        'div()',
        deeper(ctx, () => childCalls(ctx, el.children))
    );
}

/** `<Icon />` where Icon is a variable holding a lucide component. */
function dynamicIcon(ctx: Ctx, el: B.JSXElement): string {
    const s = classAttr(ctx, el);
    return `icon(${todo(ctx, `icon name for <${elementName(el)}>`)}"", ${fmt(s.sizePx ?? 16)}, ${s.color ?? 'p.get("foreground")'})`;
}

/** `<HintTooltip label>` / `<IntentTooltip content>` / `<Tooltip content>` around one child. */
function labelTooltip(attr: string, intent: boolean): Mapper {
    return (ctx, el) => {
        const text = attrNode(attrs(el).get(attr));
        const kids = meaningful(el.children);
        const child =
            kids.length === 1 && kids[0].type === 'JSXElement' ? kids[0] : null;
        if (!text || !child) return null;
        const trigger = deeper(ctx, () => element(ctx, child));
        return `${intent ? 'hint_tooltip' : 'Tooltip::new'}(${nextId(ctx, 'tooltip')}, ${trigger}, ${expr(ctx, text)})`;
    };
}

function fieldMap(ctx: Ctx, el: B.JSXElement): string {
    const name = elementName(el);
    if (name === 'FieldLabel' || name === 'FieldTitle')
        return `label(${labelAndIcons(ctx, el).label}, cx)`;
    if (name === 'FieldDescription')
        return `field_description(${labelAndIcons(ctx, el).label}, cx)`;
    if (name === 'FieldError')
        return `field_error(${labelAndIcons(ctx, el).label}, cx)`;
    const horizontal =
        stringAttr(attrs(el).get('orientation')) === 'horizontal';
    const head =
        name === 'FieldGroup'
            ? 'field_group()'
            : horizontal
              ? 'field_row()'
              : 'field()';
    const st = classAttr(ctx, el);
    const kids = deeper(ctx, () => childCalls(ctx, el.children));
    return chain(ctx, head, [
        ...st.calls,
        ...withNotes(ctx, st.notes),
        ...kids
    ]);
}

function tabs(ctx: Ctx, el: B.JSXElement): string {
    const triggers: { value: string; label: string }[] = [];
    const contents: B.JSXElement[] = [];
    const walk = (n: B.JSXElement) => {
        for (const c of n.children) {
            if (c.type !== 'JSXElement') continue;
            const name = elementName(c);
            if (name === 'TabsTrigger') {
                triggers.push({
                    value: stringAttr(attrs(c).get('value')) ?? '?',
                    label: labelAndIcons(ctx, c).label
                });
            } else if (name === 'TabsContent') contents.push(c);
            else walk(c);
        }
    };
    walk(el);
    const calls: string[] = [];
    const tab = `Tabs::new(${nextId(ctx, 'tabs')}, [${triggers.map((t) => t.label).join(', ')}])`;
    ctx.stats.handlers++;
    calls.push(
        `.child(${tab}.selected(${todo(ctx, 'selected tab index')}0).on_select(move |_index, _window, _cx| {}))`
    );
    for (const c of contents) {
        const value = stringAttr(attrs(c).get('value')) ?? '?';
        const body = deeper(ctx, () =>
            chain(ctx, 'div()', [
                ...classCalls(ctx, c),
                ...childCalls(ctx, c.children)
            ])
        );
        ctx.stats.dataExprs++;
        calls.push(
            `.when(selected_tab == ${rustString(value)}, |el| el.child(${body}))`
        );
    }
    return chain(ctx, 'div().flex().flex_col().gap(px(8.))', [
        ...classCalls(ctx, el),
        ...calls
    ]);
}

function cardMap(ctx: Ctx, el: B.JSXElement): string {
    const title = findChild(el, 'CardTitle');
    const desc = findChild(el, 'CardDescription');
    const content = findChild(el, 'CardContent');
    const body = content
        ? deeper(ctx, () =>
              chain(ctx, 'div()', [
                  ...classCalls(ctx, content),
                  ...childCalls(ctx, content.children)
              ])
          )
        : deeper(ctx, () =>
              chain(
                  ctx,
                  'div()',
                  childCalls(
                      ctx,
                      el.children.filter(
                          (c) =>
                              !(
                                  c.type === 'JSXElement' &&
                                  /^Card(Header|Title|Description|Action)$/.test(
                                      elementName(c)
                                  )
                              )
                      )
                  )
              )
          );
    const action = findChild(el, 'CardAction');
    const note = action
        ? ` ${todo(ctx, 'CardAction: place in the header')}`
        : '';
    return `card(${title ? labelAndIcons(ctx, title).label : '""'}, ${desc ? labelAndIcons(ctx, desc).label : '""'}, ${body}, cx)${note}`;
}

function textarea(ctx: Ctx): string {
    ctx.stats.handlers++;
    return `text_area(&${todo(ctx, 'TextareaState entity (textarea_state(..))')}state, window, cx)`;
}

function dialog(ctx: Ctx, el: B.JSXElement): string {
    const title = findChild(el, 'DialogTitle');
    const desc = findChild(el, 'DialogDescription');
    const content = findChild(el, 'DialogContent');
    const footer = findChild(el, 'DialogFooter');
    const skip = /^Dialog(Header|Title|Description|Footer)$/;
    const calls: string[] = [];
    if (desc) calls.push(`.description(${labelAndIcons(ctx, desc).label})`);
    if (content) {
        const kids = content.children.filter(
            (c) => !(c.type === 'JSXElement' && skip.test(elementName(c)))
        );
        calls.push(
            `.body(${deeper(ctx, () => chain(ctx, 'div()', childCalls(ctx, kids)))})`
        );
    }
    if (footer) {
        for (const c of meaningful(footer.children)) {
            if (c.type === 'JSXElement')
                calls.push(`.footer(${deeper(ctx, () => element(ctx, c))})`);
        }
    }
    const open = src(
        ctx,
        attrNode(attrs(el).get('open')) ?? el.openingElement.name
    );
    return chain(
        ctx,
        `Dialog::new(&${todo(ctx, `DialogHandle; opened when ${oneLine(open, 40)}`)}handle, ${title ? labelAndIcons(ctx, title).label : '""'})`,
        calls
    );
}

// ---------------------------------------------------------- shared pieces
//
// The shared pieces of §8 of docs/native-ui-translation-patterns.md, ported
// once into the kit (page, data_table, entity_dialog, tile, chips_combobox,
// date_time_range, timeline, forms) or the app (crate::entity). `call`
// builds a mapper from an argument spec:
//
//   'id'            a fresh element id
//   'cx', 'window'  passed through
//   'p:name'        the prop's expression; a TODO when it is missing
//   'p:name=code'   the prop's expression, else `code`
//   'b:name'        a boolean prop, `false` when missing
//   'o:name'        `Some(prop)` or `None`
//   'h<N>:name'     a handler prop as an N-argument closure
//   'label'         the children's text (or the `label` / `title` prop)
//   anything else   copied as is
//
// `builders` maps optional props to builder methods: `.method(prop)` when
// the prop is given (`b:` marks a bare boolean method, `.method()` when
// true; `f:` an f64 argument; `h<N>:` a closure).

interface CallOpts {
    builders?: Record<string, string>;
    children?: boolean;
    classes?: boolean;
    /** Props left to the hand pass, named in one TODO when given. */
    manual?: string[];
}

function propCode(ctx: Ctx, el: B.JSXElement, name: string): string | null {
    const node = attrNode(attrs(el).get(name));
    return node ? expr(ctx, node) : null;
}

function propClosure(
    ctx: Ctx,
    el: B.JSXElement,
    name: string,
    arity: number
): string {
    const node = attrNode(attrs(el).get(name));
    const args = Array.from({ length: arity }, () => '_').join(', ');
    if (!node) return `move |${args}| {}`;
    ctx.stats.handlers++;
    const what = oneLine(src(ctx, node), 60).replace(/\*\//g, '* /');
    return `move |${args}| { /* ${what} */ }`;
}

function argCode(
    ctx: Ctx,
    el: B.JSXElement,
    spec: string,
    base: string
): string {
    if (spec === 'id') return nextId(ctx, base);
    if (spec === 'label') {
        const a = attrs(el);
        const prop = attrNode(a.get('label')) ?? attrNode(a.get('title'));
        if (prop) return expr(ctx, prop);
        return meaningful(el.children).length
            ? labelAndIcons(ctx, el).label
            : '""';
    }
    const m = /^(p|b|o|h\d):([A-Za-z]+)(?:=(.*))?$/.exec(spec);
    if (!m) return spec;
    const [, kind, name, fallback] = m;
    if (kind.startsWith('h'))
        return propClosure(ctx, el, name, Number(kind.slice(1)));
    const code = propCode(ctx, el, name);
    if (kind === 'b') return code ?? 'false';
    if (kind === 'o') return code ? `Some(${code})` : 'None';
    if (code) return code;
    return fallback ?? todo(ctx, `${name}`);
}

function call(head: string, args: string[], opts: CallOpts = {}): Mapper {
    return (ctx, el) => {
        const base = kebab(head.replace(/::new$/, '').replace(/^.*::/, ''));
        const code = `${head}(${args.map((a) => argCode(ctx, el, a, base)).join(', ')})`;
        const calls: string[] = [];
        const a = attrs(el);
        for (const [prop, method] of Object.entries(opts.builders ?? {})) {
            if (!a.has(prop)) continue;
            if (method.startsWith('b:')) {
                const v = propCode(ctx, el, prop);
                calls.push(
                    v === 'true'
                        ? `.${method.slice(2)}()`
                        : `.when(${v}, |el| el.${method.slice(2)}())`
                );
                continue;
            }
            if (method.startsWith('f:')) {
                const v = propCode(ctx, el, prop) ?? '0';
                calls.push(
                    `.${method.slice(2)}(${/^-?\d+$/.test(v) ? `${v}.` : v})`
                );
                continue;
            }
            if (method.startsWith('h')) {
                const [arity, name] = method.split(':');
                calls.push(
                    `.${name}(${propClosure(ctx, el, prop, Number(arity.slice(1)))})`
                );
                continue;
            }
            calls.push(`.${method}(${propCode(ctx, el, prop)})`);
        }
        const manual = (opts.manual ?? []).filter((m) => a.has(m));
        if (manual.length) calls.push(todo(ctx, `props ${manual.join(', ')}`));
        if (opts.classes !== false) {
            const st = classAttr(ctx, el);
            calls.push(...st.calls, ...withNotes(ctx, st.notes));
        }
        if (opts.children)
            calls.push(...deeper(ctx, () => childCalls(ctx, el.children)));
        return chain(ctx, code, calls);
    };
}

/** `<X>` whose children make the whole element: a layout wrapper. */
function wrapper(head: string): Mapper {
    return call(head, [], { children: true });
}

const EMPTY_VARIANT: Record<string, string> = {
    page: 'Page',
    panel: 'Panel',
    table: 'Table',
    inline: 'Inline',
    default: 'Bare'
};

function emptyState(ctx: Ctx, el: B.JSXElement): string {
    const a = attrs(el);
    const title = propCode(ctx, el, 'title') ?? '""';
    const desc = propCode(ctx, el, 'description');
    const variant =
        enumValue(
            ctx,
            attrNode(a.get('variant')),
            EMPTY_VARIANT,
            'EmptyVariant'
        ) ?? 'EmptyVariant::Bare';
    const calls: string[] = [];
    const ic = attrNode(a.get('icon'));
    if (ic)
        calls.push(
            ic.type === 'Identifier' && /^[A-Z]/.test(ic.name)
                ? `.icon(${rustString(lucideName(ic.name))})`
                : `.icon(${expr(ctx, ic)})`
        );
    const st = classAttr(ctx, el);
    calls.push(...withNotes(ctx, st.notes));
    if (a.has('loading')) calls.push(todo(ctx, 'loading: use loading_state'));
    calls.push(...deeper(ctx, () => childCalls(ctx, el.children)));
    return chain(
        ctx,
        `empty_state(${title}, ${desc ? `Some(&${desc})` : 'None'}, ${variant}, cx)`,
        calls
    );
}

function loadingState(ctx: Ctx, el: B.JSXElement): string {
    const a = attrs(el);
    const variant =
        enumValue(
            ctx,
            attrNode(a.get('variant')),
            EMPTY_VARIANT,
            'EmptyVariant'
        ) ?? 'EmptyVariant::Bare';
    const label = propCode(ctx, el, 'label') ?? 't("common.loading", cx)';
    return `loading_state(${nextId(ctx, 'loading')}, ${label}, ${variant}, cx)`;
}

/** `<Timeline>` with `<TimelineItem>` children → `Timeline::new(active).item(..)`. */
function timelineMap(ctx: Ctx, el: B.JSXElement): string {
    const active =
        propCode(ctx, el, 'value') ?? propCode(ctx, el, 'defaultValue') ?? '0';
    const items: string[] = [];
    for (const c of meaningful(el.children)) {
        if (c.type === 'JSXElement' && elementName(c) === 'TimelineItem') {
            const content = deeper(ctx, () =>
                chain(
                    ctx,
                    'div()',
                    childCalls(
                        ctx,
                        c.children
                            .filter(
                                (k) =>
                                    !(
                                        k.type === 'JSXElement' &&
                                        /^Timeline(Indicator|Separator|Header)$/.test(
                                            elementName(k)
                                        )
                                    )
                            )
                            .concat(
                                c.children.flatMap((k) =>
                                    k.type === 'JSXElement' &&
                                    elementName(k) === 'TimelineHeader'
                                        ? k.children
                                        : []
                                )
                            )
                    )
                )
            );
            items.push(`.item(${content})`);
        } else if (c.type === 'JSXExpressionContainer') {
            items.push(
                `${todo(ctx, 'mapped timeline items: fold into .item(..)')}`
            );
        }
    }
    return chain(ctx, `Timeline::new(${active})`, items);
}

/** A shadcn part drawn as a div with the part's own classes (`base`), then
 *  the element's className and children: for parts used outside the parent
 *  the dialog, card or popover mappers consume them from. */
function styledPart(base: string): Mapper {
    return (ctx, el) => {
        const r = mapClasses(base, ctx.facts, ctx.stats);
        const own = classAttr(ctx, el);
        const calls = [
            ...r.calls,
            ...own.calls,
            ...withNotes(
                ctx,
                r.todos.length ? [`classes ${r.todos.join(' ')}`] : []
            ),
            ...withNotes(ctx, own.notes),
            ...deeper(ctx, () => childCalls(ctx, el.children))
        ];
        return chain(ctx, 'div()', calls);
    };
}

/** `HighlightedCodeBlock` → the kit's `CodeBlock` (header, copy, colours). */
function codeBlockMap(ctx: Ctx, el: B.JSXElement): string {
    const a = attrs(el);
    const calls: string[] = [];
    if (stringAttr(a.get('size')) === 'sm') calls.push('.small()');
    const wrap = attrNode(a.get('wrap'));
    if (wrap)
        calls.push(
            wrap.type === 'BooleanLiteral'
                ? wrap.value
                    ? '.wrap()'
                    : ''
                : `.when(${expr(ctx, wrap)}, |el| el.wrap())`
        );
    const st = classAttr(ctx, el);
    calls.push(...withNotes(ctx, st.notes));
    return chain(
        ctx,
        `CodeBlock::new(${nextId(ctx, 'code')}, ${propCode(ctx, el, 'code') ?? '""'}, ${propCode(ctx, el, 'language') ?? '""'})`,
        calls.filter(Boolean)
    );
}

/** `AvatarGroup className="-space-x-1"` → `AvatarGroup::new().overlap(4.)`. */
function avatarGroupMap(ctx: Ctx, el: B.JSXElement): string {
    const cls = stringAttr(attrs(el).get('className')) ?? '';
    const m = /(?:^|\s)-space-x-(\d+(?:\.\d+)?)(?:\s|$)/.exec(cls);
    const head =
        m && m[1] !== '2'
            ? `AvatarGroup::new().overlap(${fmt(Number(m[1]) * 4)})`
            : 'AvatarGroup::new()';
    const rest = cls.replace(/(?:^|\s)-space-x-\d+(?:\.\d+)?/, '').trim();
    const r = rest
        ? mapClasses(rest, ctx.facts, ctx.stats)
        : { calls: [], todos: [] as string[] };
    const calls = [
        ...withNotes(
            ctx,
            r.calls.length ? [`wrap in div()${r.calls.join('')}`] : []
        ),
        ...withNotes(
            ctx,
            r.todos.length ? [`classes ${r.todos.join(' ')}`] : []
        ),
        ...deeper(ctx, () => childCalls(ctx, el.children))
    ];
    return chain(ctx, head, calls);
}

const KIT: Record<string, Mapper> = {
    // shadcn parts used outside their parent's mapper.
    DialogHeader: styledPart('flex flex-col gap-2'),
    DialogFooter: styledPart(
        'bg-muted/50 -mx-4 -mb-4 flex flex-col-reverse gap-2 rounded-b-xl border-t p-4 sm:flex-row sm:justify-end'
    ),
    DialogTitle: styledPart('text-base leading-none font-medium'),
    DialogDescription: styledPart('text-muted-foreground text-sm'),
    PopoverHeader: styledPart('flex flex-col gap-0.5 text-sm'),
    PopoverTitle: styledPart('font-medium'),
    PopoverDescription: styledPart('text-muted-foreground'),
    CardHeader: styledPart('flex flex-col items-start gap-1 rounded-t-xl px-4'),
    CardTitle: styledPart('text-base leading-snug font-medium'),
    CardDescription: styledPart('text-muted-foreground text-sm'),
    CardContent: styledPart('px-4'),
    CardFooter: styledPart(
        'bg-muted/50 flex items-center rounded-b-xl border-t p-4'
    ),
    CardAction: styledPart('self-start'),
    TabsContent: (ctx, el) =>
        chain(ctx, styledPart('flex-1')(ctx, el) as string, [
            todo(
                ctx,
                `tab panel for ${oneLine(src(ctx, attrNode(attrs(el).get('value')) ?? el), 40)}: show when selected`
            )
        ]),
    // Code blocks, avatar groups, the data-table view and its pagination.
    HighlightedCodeBlock: codeBlockMap,
    AvatarGroup: avatarGroupMap,
    AvatarGroupCount: (ctx, el) =>
        `avatar_group_count(${labelAndIcons(ctx, el).label}, AvatarSize::Default, cx)`,
    DataTableView: call('DataTable::new', ['id', '&table_state'], {
        manual: [
            'table',
            'columns',
            'data',
            'onRowClick',
            'emptyState',
            'pageSizeOptions'
        ]
    }),
    DataTableHeader: call('table_header_row', ['cx'], { children: true }),
    DataTableColumnSizeColGroup: simple(
        () => 'div() /* column sizes: DataTable columns carry their widths */'
    ),
    DataTableColumnDndProvider: passthrough,
    DataTableColumnSortableContext: passthrough,
    Pagination: wrapper('div().flex().items_center'),
    PaginationContent: call('div().flex().items_center().gap', ['px(2.)'], {
        children: true
    }),
    PaginationItem: passthrough,
    LogFilterMenuItems: call(
        'log_filter_menu_items',
        ['&p:target', '&p:commands', 'cx'],
        { classes: false }
    ),

    // Page and toolbar (kit page.rs).
    PageToolbar: wrapper('page_toolbar'),
    PageBody: wrapper('page_body'),
    PageFooter: call('page_footer', ['window', 'cx'], { children: true }),
    PageTitle: call('page_title', ['label', 'cx'], { classes: false }),
    ToolbarActions: wrapper('toolbar_actions'),
    ToolbarViews: wrapper('toolbar_views'),
    ToolbarStatus: call('toolbar_status', ['label', 'cx']),
    EmptyState: emptyState,
    AppEmptyState: emptyState,
    LoadingState: loadingState,
    ToolbarSearch: call('ToolbarSearch::new', ['id', `&${'search_state'}`], {
        builders: {
            disabled: 'disabled',
            onClear: 'h2:on_clear',
            trailing: 'trailing'
        },
        manual: [
            'value',
            'onValueChange',
            'onCommit',
            'commitOnBlur',
            'placeholder',
            'autoFocus'
        ]
    }),
    ToolbarRefreshButton: call('toolbar_refresh_button', [
        'id',
        'b:loading',
        'b:disabled',
        'h2:onRefresh',
        'cx'
    ]),
    ToolbarIconButton: call(
        'toolbar_icon_button',
        [
            'id',
            'p:icon',
            'p:label',
            'b:active',
            'b:disabled',
            'b:loading',
            'h3:onClick'
        ],
        {
            manual: ['shortcut']
        }
    ),
    ToolbarSegmented: call('toolbar_segmented', [
        'id',
        '&p:options',
        'p:value',
        'b:iconOnly',
        'h3:onValueChange'
    ]),
    ToolbarFilterChips: call(
        'ToolbarFilterChips::new',
        ['id', '&p:options', 'p:value'],
        {
            builders: { leading: 'leading', onValueChange: 'h3:on_change' }
        }
    ),
    ToolbarFilterMenu: call(
        'toolbar_filter_menu',
        ['id', 'p:activeCount=0', 'cx'],
        {
            manual: ['children']
        }
    ),
    ToolbarOverflowMenu: call('toolbar_overflow_menu', ['id', 'cx']),
    // Entity display (crate::entity).
    Location: call('Location::new', ['id', 'p:location', '&session'], {
        builders: {
            hint: 'hint',
            grouphint: 'group_hint',
            link: 'link',
            disableTooltip: 'disable_tooltip',
            enableContextMenu: 'context_menu',
            showInstanceIdInLocation: 'show_instance_id',
            showLaunchActions: 'launch_actions',
            previousInstancesDisabled: 'previous_instances_disabled',
            showGroupLink: 'group_link',
            traveling: 'traveling'
        },
        manual: [
            'asButton',
            'worldNameClassName',
            'contextMenuExtraItems',
            'onShowPreviousInstances',
            'onNewInstance',
            'endpoint'
        ]
    }),
    UserHoverCard: call('UserHoverCard::new', ['id', 'p:userId', 'div()'], {
        builders: { side: 'side', align: 'align' },
        manual: ['seed', 'disabled'],
        children: true
    }),
    UserStatusDot: call(
        'user_status_dot',
        ['p:dot', '8.', 'DotVariant::Inline', '&p'],
        {
            manual: ['statusDotClassName']
        }
    ),
    AffinityBadge: call('affinity_badge', [
        'b:isFriend',
        'b:isFavorite',
        'b:iconOnly',
        'None',
        'cx'
    ]),
    TimestampText: call('TimestampText::new', ['id', 'p:value'], {
        builders: {
            format: 'format',
            tooltip: 'tooltip',
            tooltipSide: 'tooltip_side',
            emptyText: 'empty_text'
        }
    }),
    RegionCodeBadge: call('region_code_badge', ['id', '&p:region', 'cx'], {
        classes: false
    }),
    InstanceActionBar: call('InstanceActionBar::new', ['id', 'p:target'], {
        builders: {
            instance: 'instance',
            friendCount: 'friend_count',
            showRefresh: 'show_refresh',
            showInstanceInfo: 'show_info',
            disableInstanceInfoTooltip: 'disable_info_tooltip',
            refreshTooltip: 'refresh_tooltip',
            historyTooltip: 'history_tooltip',
            onRefresh: 'h2:on_refresh',
            actionVariant: 'variant'
        },
        manual: [
            'playerCount',
            'capacity',
            'instanceCountAlign',
            'instanceInfoPlacement',
            'instanceSummaryOrder',
            'showHistory',
            'onHistory',
            'renderLayout'
        ]
    }),
    TranslatableText: call('translatable_text', [
        'id',
        '&p:source',
        '&p:entityId',
        'p:density',
        'window',
        'cx'
    ]),
    UserListItem: call(
        'user_list_item_text',
        ['p:displayName', 'None', 'None', 'None', 'None', 'cx'],
        {
            manual: [
                'userId',
                'seed',
                'imageUrl',
                'subline',
                'onOpen',
                'namePrefix',
                'nameSuffix',
                'nameStyle'
            ]
        }
    ),
    // Data tables (kit data_table.rs), and the raw `@/ui/table` parts.
    Table: call('table_surface', [], { children: true }),
    TableHeader: wrapper('div().flex().flex_col'),
    TableBody: wrapper('div().flex().flex_col'),
    TableRow: call('table_row', ['id', 'b:selected', 'cx'], { children: true }),
    TableHead: call('table_head', ['cx'], { children: true }),
    TableCell: call('table_cell', ['cx'], { children: true }),
    PageBackButton: call('page_back_button', [
        'id',
        'label',
        'h3:onClick',
        'cx'
    ]),
    DataTableSurface: wrapper('table_surface'),
    DataTableScrollArea: call('table_scroll_area', ['id'], { children: true }),
    DataTableHeaderLabel: call('header_label', ['label', 'cx']),
    DataTableHeaderRow: call('table_header_row', ['cx'], { children: true }),
    DataTableHead: call('table_head', ['cx'], { children: true }),
    DataTableRow: call('table_row', ['id', 'b:selected', 'cx'], {
        children: true
    }),
    DataTableCell: call('table_cell', ['cx'], { children: true }),
    DataTableEmptyRow: call('table_empty_row', ['div()', 'cx'], {
        children: true
    }),
    DataTablePagination: call('data_table_pagination', ['&p:table'], {
        manual: ['pageSizes', 'onPageSizeChange']
    }),
    TableColumnVisibilityMenu: call('table_column_visibility_menu', [
        'id',
        '&p:table',
        'cx'
    ]),
    DataTable: call('DataTable::new', ['id', '&table_state'], {
        manual: ['columns', 'data', 'onRowClick', 'getRowId', 'emptyState']
    }),
    // Entity dialog scaffold (kit entity_dialog.rs).
    EntityDialogScaffold: call('entity_dialog_scaffold', [], {
        children: true
    }),
    EntityDialogTabContent: call('entity_dialog_tab_content', ['p:value'], {
        children: true
    }),
    EntityOverviewCard: call('EntityOverviewCard::new', [], {
        children: true,
        manual: ['media']
    }),
    EntityDialogTabs: call('EntityDialogTabs::new', ['id', 'p:value'], {
        builders: { onValueChange: 'h3:on_change' },
        manual: ['tabs', 'actions'],
        children: true
    }),
    EntityRawJson: call('EntityRawJson::new', ['id', 'p:value'], {
        manual: ['fileAnalysis']
    }),
    EntityInfoBlock: call('EntityInfoBlock::new', ['id', 'label'], {
        builders: {
            value: 'value',
            hint: 'hint',
            mono: 'b:mono',
            full: 'b:full',
            wide: 'b:wide',
            onClick: 'h3:on_click'
        },
        children: true
    }),
    EntityFactRow: call('EntityFactRow::new', ['label'], {
        builders: { value: 'value' },
        children: true
    }),
    EntityActionItem: call('entity_action_item', ['label'], {
        manual: ['onSelect', 'icon', 'variant']
    }),
    EntityActionDropdown: call('EntityActionDropdown::new', ['id'], {
        builders: { busy: 'busy', dangerous: 'dangerous' },
        manual: ['children']
    }),
    JsonView: call('JsonView::new', ['id', 'format_json_vars(&p:value)']),
    // Tiles and menus (kit tile.rs, overlay.rs).
    TileShell: call('TileShell::new', ['id', 'b:selected', 'cx'], {
        builders: { onActivate: 'h2:on_activate', inert: 'inert' },
        children: true
    }),
    SelectableTile: call(
        'SelectableTile::new',
        [
            'id',
            'p:label',
            'TilePreview::Empty { fallback_icon: "image".into() }'
        ],
        {
            builders: {
                hint: 'hint',
                badge: 'badge',
                current: 'current',
                busy: 'busy',
                onClick: 'h3:on_click'
            },
            manual: ['preview', 'image', 'icon', 'locked']
        }
    ),
    DialogErrorState: call('dialog_error_state', ['label', 'cx']),
    DeferredContextMenu: call(
        'ContextMenu::deferred',
        ['id', 'div()', `move |_, _| ${'vec![]'}`],
        {
            manual: ['items', 'menu'],
            children: true
        }
    ),
    // Missing kit pieces.
    Combobox: (ctx, el) =>
        attrs(el).has('multiple')
            ? call('ChipsCombobox::new', ['id', '&chips_state'], {
                  manual: [
                      'items',
                      'value',
                      'onValueChange',
                      'itemToStringLabel',
                      'autoHighlight'
                  ],
                  builders: { inline: 'b:inline', disabled: 'disabled' }
              })(ctx, el)
            : call('Combobox::new', ['id', '&combobox_state'], {
                  manual: [
                      'items',
                      'value',
                      'onValueChange',
                      'itemToStringLabel'
                  ]
              })(ctx, el),
    DateTimeRangePicker: call(
        'DateTimeRangePicker::new',
        ['id', 'p:value', 'PickerLabels::default()', 'today', 'render_trigger'],
        {
            builders: {
                maxDays: 'max_days',
                minuteStep: 'minute_step',
                align: 'align',
                onChange: 'h3:on_change'
            },
            manual: ['disabledAfter', 'weekStartsOn', 'formatLabel', 'children']
        }
    ),
    NumberField: call('NumberField::new', ['id', '&number_state'], {
        builders: {
            min: 'f:min',
            max: 'f:max',
            step: 'f:step',
            disabled: 'disabled'
        },
        manual: ['value', 'onValueChange', 'onValueCommitted']
    }),
    Timeline: timelineMap,
    HintTooltip: labelTooltip('label', true),
    IntentTooltip: labelTooltip('content', true),
    Field: fieldMap,
    FieldGroup: fieldMap,
    FieldLabel: fieldMap,
    FieldTitle: fieldMap,
    FieldDescription: fieldMap,
    FieldError: fieldMap,
    Tabs: tabs,
    Card: cardMap,
    Textarea: textarea,
    Dialog: dialog,
    Suspense: passthrough,
    FreezeWhenHidden: passthrough,
    ContextMenu: contextMenu,
    Popover: overlay('Popover'),
    HoverCard: overlay('HoverCard'),
    Collapsible: collapsible,
    Avatar: avatar,
    ToggleGroup: toggleGroup,
    Select: select,
    Toggle: toggle,
    Label: simple((ctx, el) => `label(${labelAndIcons(ctx, el).label}, cx)`),
    MountOnIntent: passthrough,
    Icon: dynamicIcon,
    Button: button,
    InputGroupButton: button,
    Badge: badge,
    Switch: toggleLike('Switch'),
    Checkbox: toggleLike('Checkbox'),
    Separator: simple(separatorMap),
    Spinner: simple((ctx) => `spinner(${nextId(ctx, 'spinner')}, cx)`),
    Skeleton: skeletonMap,
    Kbd: simple((ctx, el) => `kbd(${labelAndIcons(ctx, el).label}, cx)`),
    Tooltip: tooltip,
    DropdownMenu: dropdown,
    Empty: empty,
    Alert: alertMap,
    ScrollArea: scrollArea,
    Input: input,
    InputGroup: inputGroup,
    FadeInImage: simple((ctx, el) => {
        const srcNode = attrNode(attrs(el).get('src'));
        return `RemoteImage::new(${srcNode ? expr(ctx, srcNode) : '""'})`;
    }),
    Spinner2: simple((ctx) => `spinner(${nextId(ctx, 'spinner')}, cx)`),
    Progress: simple((ctx, el) => {
        const v = attrNode(attrs(el).get('value'));
        return `progress(${v ? expr(ctx, v) : '0.'}, ${todo(ctx, 'width')}0., cx)`;
    }),
    ListSectionHeader: simple((ctx, el) => {
        const a = attrs(el);
        const title = attrNode(a.get('title')) ?? attrNode(a.get('label'));
        return `sidebar_section(${title ? expr(ctx, title) : '""'}, ${todo(ctx, 'count / open / on_toggle')})`;
    }),
    SidebarSkeletonRow: simple(
        (ctx) => `sidebar_skeleton(${todo(ctx, 'shape')})`
    ),
    Fragment: simple((ctx, el) =>
        chain(
            ctx,
            `div() ${todo(ctx, 'fragment: inline these children into the parent')}`,
            deeper(ctx, () => childCalls(ctx, el.children))
        )
    )
};

// ---------------------------------------------------------------- components

interface Found {
    name: string;
    fn:
        | B.FunctionDeclaration
        | B.ArrowFunctionExpression
        | B.FunctionExpression;
    line: number;
}

function unwrapFn(node: B.Node | null | undefined): Found['fn'] | null {
    if (!node) return null;
    if (
        node.type === 'ArrowFunctionExpression' ||
        node.type === 'FunctionExpression'
    )
        return node;
    if (node.type === 'CallExpression') {
        // memo(fn), forwardRef(fn), memo(forwardRef(fn))
        return unwrapFn(node.arguments[0] as B.Node);
    }
    if (node.type === 'TSAsExpression') return unwrapFn(node.expression);
    return null;
}

function containsJsx(node: B.Node): boolean {
    let found = false;
    const walk = (n: unknown) => {
        if (found || !n || typeof n !== 'object') return;
        const t = (n as { type?: string }).type;
        if (t === 'JSXElement' || t === 'JSXFragment') {
            found = true;
            return;
        }
        for (const [k, v] of Object.entries(n)) {
            if (
                k === 'loc' ||
                k === 'leadingComments' ||
                k === 'trailingComments'
            )
                continue;
            if (Array.isArray(v)) v.forEach(walk);
            else if (v && typeof v === 'object') walk(v);
        }
    };
    walk(node);
    return found;
}

export function findComponents(ast: B.File): Found[] {
    const out: Found[] = [];
    const visit = (stmt: B.Statement) => {
        if (
            stmt.type === 'ExportNamedDeclaration' ||
            stmt.type === 'ExportDefaultDeclaration'
        ) {
            if (stmt.declaration) visit(stmt.declaration as B.Statement);
            return;
        }
        if (
            stmt.type === 'FunctionDeclaration' &&
            stmt.id &&
            /^[A-Z]/.test(stmt.id.name)
        ) {
            if (containsJsx(stmt.body))
                out.push({
                    name: stmt.id.name,
                    fn: stmt,
                    line: stmt.loc?.start.line ?? 0
                });
            return;
        }
        if (stmt.type === 'VariableDeclaration') {
            for (const d of stmt.declarations) {
                if (d.id.type !== 'Identifier' || !/^[A-Z]/.test(d.id.name))
                    continue;
                const fn = unwrapFn(d.init);
                if (fn && containsJsx(fn.body))
                    out.push({
                        name: d.id.name,
                        fn,
                        line: d.loc?.start.line ?? 0
                    });
            }
        }
    };
    ast.program.body.forEach(visit);
    return out;
}

/** `const A = memo(B)` / `forwardRef(B)` pairs whose argument is a name. */
export function componentAliases(ast: B.File): [string, string][] {
    const out: [string, string][] = [];
    for (const stmt of ast.program.body) {
        const decl =
            stmt.type === 'ExportNamedDeclaration' ? stmt.declaration : stmt;
        if (decl?.type !== 'VariableDeclaration') continue;
        for (const d of decl.declarations) {
            if (
                d.id.type === 'Identifier' &&
                /^[A-Z]/.test(d.id.name) &&
                d.init?.type === 'CallExpression' &&
                d.init.callee.type === 'Identifier' &&
                /^(memo|forwardRef)$/.test(d.init.callee.name) &&
                d.init.arguments[0]?.type === 'Identifier'
            )
                out.push([d.id.name, d.init.arguments[0].name]);
        }
    }
    return out;
}

function paramsOf(fn: Found['fn']): string[] {
    const first = fn.params[0];
    if (!first) return [];
    if (first.type === 'ObjectPattern') {
        return first.properties.flatMap((p) => {
            if (p.type === 'RestElement') return [];
            if (p.key.type === 'Identifier') return [p.key.name];
            return [];
        });
    }
    return [first.type === 'Identifier' ? first.name : 'props'];
}

function emitComponent(ctx: Ctx, found: Found, file: string): string {
    ctx.component = found.name;
    ctx.ids = 0;
    ctx.stats.components++;
    const fn = found.fn;
    const params = paramsOf(fn);
    const lines: string[] = [];
    lines.push(`/// \`${found.name}\` (${file}:${found.line}).`);
    const sig = params.map((p) => `${ident(p)}: TodoType`);
    lines.push(
        `pub fn ${snake(found.name)}(${[...sig, 'cx: &App'].join(', ')}) -> AnyElement {`
    );
    lines.push('    let p = theme(cx).palette();');
    ctx.indent = '    ';
    if (fn.body.type !== 'BlockStatement') {
        const body =
            fn.body.type === 'ParenthesizedExpression'
                ? fn.body.expression
                : fn.body;
        lines.push(`    ${jsxValue(ctx, body)}.into_any_element()`);
        lines.push('}');
        return lines.join('\n');
    }
    const stmts = fn.body.body;
    for (let i = 0; i < stmts.length; i++) {
        const s = stmts[i];
        const last = i === stmts.length - 1;
        if (s.type === 'ReturnStatement') {
            const value = s.argument ? jsxValue(ctx, s.argument) : 'div()';
            lines.push(
                last
                    ? `    ${value}.into_any_element()`
                    : `    return ${value}.into_any_element();`
            );
            continue;
        }
        if (s.type === 'IfStatement' && s.consequent) {
            const ret =
                s.consequent.type === 'ReturnStatement'
                    ? s.consequent
                    : s.consequent.type === 'BlockStatement'
                      ? (s.consequent.body.find(
                            (b) => b.type === 'ReturnStatement'
                        ) as B.ReturnStatement | undefined)
                      : undefined;
            if (ret && !s.alternate) {
                const value =
                    ret.argument && !isNullish(ret.argument)
                        ? jsxValue(ctx, ret.argument)
                        : 'div()';
                lines.push(`    if ${cond(ctx, s.test)} {`);
                lines.push(`        return ${value}.into_any_element();`);
                lines.push('    }');
                continue;
            }
        }
        // hooks and locals: data hookup stays manual
        ctx.stats.dataExprs++;
        lines.push(`    // data: ${oneLine(src(ctx, s), 110)}`);
    }
    lines.push('}');
    return lines.join('\n');
}

export interface ConvertResult {
    rust: string;
    stats: Stats;
    components: string[];
    files: string[];
}

const PRELUDE = `// Generated by scripts/tsx-to-gpui.ts — a skeleton, not finished code.
// Wire data by hand, then resolve every TODO(tsx-to-gpui).
#![allow(unused)]
use gpui::prelude::FluentBuilder;
use gpui::*;
use vrcx_0_native_kit::components::*;
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::input::{addon_icon, text_area, TextInput};
use vrcx_0_native_kit::layout::{Empty, ScrollArea};
use vrcx_0_native_kit::extras::Toggle;
use vrcx_0_native_kit::forms::{field, field_description, field_error, field_group, field_row, label};
use vrcx_0_native_kit::overlay::{hint_tooltip, ContextMenu, Dialog, DropdownMenu, HoverCard, MenuEntry, MenuItem, Popover, Select, Side, SubMenu, Tooltip};
use vrcx_0_native_kit::panels::Collapsible;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, radius_sm, radius_xl, text, text_features, theme};
use vrcx_0_native_kit::page::*;
use vrcx_0_native_kit::data_table::*;
use vrcx_0_native_kit::entity_dialog::*;
use vrcx_0_native_kit::tile::*;
use vrcx_0_native_kit::chips_combobox::ChipsCombobox;
use vrcx_0_native_kit::date_time_range::{DateTimeRangePicker, PickerLabels};
use vrcx_0_native_kit::timeline::Timeline;
use vrcx_0_native_kit::forms::NumberField;
use vrcx_0_native_kit::code::CodeBlock;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::panels::Combobox;
use crate::entity::{location::*, hover_card::UserHoverCard, instance::InstanceActionBar, text::{TimestampText, translatable_text}, user::*};

/// Replace with the prop's real type.
type TodoType = ();
`;

function importsOf(ast: B.File): Map<string, string> {
    const map = new Map<string, string>();
    for (const stmt of ast.program.body) {
        if (stmt.type !== 'ImportDeclaration') continue;
        for (const spec of stmt.specifiers)
            map.set(spec.local.name, stmt.source.value);
    }
    return map;
}

function jsxNames(ast: B.File): Set<string> {
    const names = new Set<string>();
    const walk = (n: unknown) => {
        if (!n || typeof n !== 'object') return;
        const node = n as B.Node;
        if (
            node.type === 'JSXOpeningElement' &&
            node.name.type === 'JSXIdentifier'
        )
            names.add(node.name.name);
        for (const [k, v] of Object.entries(n)) {
            if (k === 'loc' || k.endsWith('Comments')) continue;
            if (Array.isArray(v)) v.forEach(walk);
            else if (v && typeof v === 'object') walk(v);
        }
    };
    walk(ast.program);
    return names;
}

/** `@/components/x` or `./x` → an existing .tsx file, else null. */
export function resolveImport(spec: string, fromFile: string): string | null {
    let base: string;
    if (spec.startsWith('@/')) base = path.join(ROOT, 'src', spec.slice(2));
    else if (spec.startsWith('.'))
        base = path.resolve(path.dirname(fromFile), spec);
    else return null;
    for (const candidate of [`${base}.tsx`, path.join(base, 'index.tsx')]) {
        if (fs.existsSync(candidate)) return candidate;
    }
    return null;
}

/** Modules whose components are kit territory: map them, never convert. */
const KIT_MODULES = /^@\/ui\//;

export interface ConvertOptions {
    facts?: KitFacts;
    /** Also convert app components imported by the inputs, this many levels deep. */
    follow?: number;
}

function parseTsx(source: string): B.File {
    return parse(source, {
        sourceType: 'module',
        plugins: ['typescript', 'jsx'],
        errorRecovery: true
    }) as unknown as B.File;
}

export function convertSources(
    files: { path: string; source: string }[],
    options: ConvertOptions = {}
): ConvertResult {
    const facts = options.facts ?? kitFacts();
    const stats = emptyStats();
    const parsed = files.map((f) => ({
        ...f,
        ast: parseTsx(f.source),
        followed: false
    }));
    const seen = new Set(parsed.map((f) => path.resolve(f.path)));
    let frontier = [...parsed];
    for (let depth = 0; depth < (options.follow ?? 0); depth++) {
        const next: typeof parsed = [];
        for (const f of frontier) {
            const imports = importsOf(f.ast);
            for (const name of jsxNames(f.ast)) {
                const spec = imports.get(name);
                if (
                    !spec ||
                    KIT_MODULES.test(spec) ||
                    KIT[name] ||
                    name.endsWith('Icon')
                )
                    continue;
                const file = resolveImport(spec, f.path);
                if (!file || seen.has(file)) continue;
                seen.add(file);
                next.push({
                    path: file,
                    source: fs.readFileSync(file, 'utf8'),
                    ast: parseTsx(fs.readFileSync(file, 'utf8')),
                    followed: true
                });
            }
        }
        parsed.push(...next);
        frontier = next;
    }
    const local = new Map<string, ComponentInfo>();
    const found = parsed.map((f) => {
        const comps = findComponents(f.ast);
        for (const c of comps)
            local.set(c.name, { name: c.name, params: paramsOf(c.fn) });
        return comps;
    });
    // `const MemoX = memo(X)` (or `lazy`-free wrappers like it): calls
    // to the alias go to X.
    for (const f of parsed) {
        for (const [alias, target] of componentAliases(f.ast)) {
            const info = local.get(target);
            if (info && !local.has(alias)) local.set(alias, info);
        }
    }
    const out: string[] = [PRELUDE];
    const names: string[] = [];
    parsed.forEach((f, i) => {
        const ctx: Ctx = {
            source: f.source,
            facts,
            stats,
            local,
            imports: importsOf(f.ast),
            component: '',
            ids: 0,
            indent: ''
        };
        const rel = path.relative(ROOT, f.path).replace(/\\/g, '/') || f.path;
        if (f.followed) out.push(`// ---- followed import: ${rel}`);
        for (const c of found[i]) {
            out.push(emitComponent(ctx, c, rel));
            names.push(c.name);
        }
    });
    return {
        rust: `${out.join('\n\n')}\n`,
        stats,
        components: names,
        files: parsed.map((f) => f.path)
    };
}

export function convertSource(
    source: string,
    file = 'input.tsx',
    facts?: KitFacts
): ConvertResult {
    return convertSources([{ path: file, source }], { facts });
}

function unmappedGroups(stats: Stats): string[] {
    const groups: Record<string, string[]> = {};
    for (const [name, count] of Object.entries(stats.unmapped).sort(
        (a, b) => b[1] - a[1]
    )) {
        const from = stats.unmappedFrom[name] ?? '';
        const group = KIT_MODULES.test(from)
            ? 'kit gaps (@/ui)'
            : from.startsWith('@/components/')
              ? 'shared app components (@/components)'
              : from.startsWith('.') || from === '(this file)'
                ? 'feature-local'
                : `other (${from})`;
        (groups[group] ??= []).push(`${name} ×${count}`);
    }
    const lines = Object.entries(groups).map(
        ([g, items]) => `unmapped, ${g}: ${items.join(', ')}`
    );
    return lines.length ? lines : ['unmapped components: none'];
}

export function summary(stats: Stats): string {
    const pct = (a: number, b: number) =>
        b ? `${Math.round((a / b) * 100)}%` : '-';
    const top = (m: Record<string, number>, n: number) =>
        Object.entries(m)
            .sort((a, b) => b[1] - a[1])
            .slice(0, n)
            .map(([k, v]) => `${k} ×${v}`)
            .join(', ') || 'none';
    return [
        `components: ${stats.components}`,
        `elements: ${stats.elementsMapped}/${stats.elements} mapped (${pct(stats.elementsMapped, stats.elements)})`,
        `classes: ${stats.classesMapped} mapped, ${stats.classesDropped} dropped (web-only), ${stats.classes - stats.classesMapped - stats.classesDropped} unmapped of ${stats.classes} (${pct(stats.classesMapped + stats.classesDropped, stats.classes)} handled)`,
        `TODOs: ${stats.todos} (${top(stats.todoKinds, 12)})`,
        `manual data hookups: ${stats.dataExprs} expressions/statements, ${stats.handlers} handlers`,
        ...unmappedGroups(stats),
        `unmapped classes: ${top(stats.unmappedClasses, 25)}`
    ].join('\n');
}

// ---------------------------------------------------------------- cli

function main(argv: string[]) {
    const files: string[] = [];
    let out: string | null = null;
    let json = false;
    let follow = 0;
    for (let i = 0; i < argv.length; i++) {
        if (argv[i] === '--out') out = argv[++i];
        else if (argv[i] === '--json') json = true;
        else if (argv[i] === '--follow') follow = Number(argv[++i]);
        else files.push(argv[i]);
    }
    const expanded = files.flatMap((f) =>
        fs.statSync(f).isDirectory()
            ? fs
                  .readdirSync(f, { recursive: true })
                  .map(String)
                  .filter((n) => n.endsWith('.tsx') && !n.endsWith('.test.tsx'))
                  .map((n) => path.join(f, n))
            : [f]
    );
    if (!expanded.length) {
        console.error(
            'usage: node scripts/tsx-to-gpui.ts <file.tsx|dir...> [--out file.rs] [--json] [--follow N]'
        );
        process.exit(2);
    }
    const result = convertSources(
        expanded.map((p) => ({
            path: path.resolve(p),
            source: fs.readFileSync(p, 'utf8')
        })),
        { follow }
    );
    if (out) fs.writeFileSync(out, result.rust);
    else if (!json) process.stdout.write(result.rust);
    if (json)
        process.stdout.write(`${JSON.stringify(result.stats, null, 2)}\n`);
    else console.error(summary(result.stats));
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
    main(process.argv.slice(2));
}
