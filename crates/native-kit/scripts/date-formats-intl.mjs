// The Intl half of export-date-formats.mjs: no imports and nothing but
// `Intl`, so it runs in a browser (the export script runs it in headless
// Edge, the engine the WebView uses: its ICU differs from Node's).

/** The app's locales (`appLocale`, which always wins over `dateCulture`),
 * and en-GB, `normalizeDateLocale`'s fallback. */
export const APP_LOCALES = [
    'en-GB',
    'cs',
    'de',
    'en',
    'es',
    'fr',
    'ja',
    'ko',
    'pt',
    'ru',
    'zh-CN',
    'zh-TW'
];

/** WebView languages the "system locale" calls (`toLocaleTimeString()`,
 * `toLocaleString()`, `toLocaleTimeString([], …)`) may run in. */
export const SYSTEM_LOCALES = [
    'ar',
    'bg',
    'ca',
    'cs',
    'da',
    'de',
    'de-AT',
    'de-CH',
    'el',
    'en',
    'en-AU',
    'en-CA',
    'en-GB',
    'en-IE',
    'en-IN',
    'en-NZ',
    'en-ZA',
    'es',
    'es-419',
    'es-MX',
    'et',
    'fi',
    'fil',
    'fr',
    'fr-CA',
    'fr-CH',
    'he',
    'hi',
    'hr',
    'hu',
    'id',
    'it',
    'ja',
    'ko',
    'lt',
    'lv',
    'ms',
    'nb',
    'nl',
    'pl',
    'pt',
    'pt-PT',
    'ro',
    'ru',
    'sk',
    'sl',
    'sr',
    'sv',
    'th',
    'tr',
    'uk',
    'vi',
    'zh-CN',
    'zh-HK',
    'zh-TW'
];

/** Every option set the app formats with (from scan-date-formats.mjs and
 * the dateTime.ts helpers). Time sets are also exported with `hour12`. */
export const OPTION_SETS = [
    { dateStyle: 'medium', timeStyle: 'short' },
    { dateStyle: 'medium', timeStyle: 'medium' },
    { dateStyle: 'medium' },
    { dateStyle: 'full' },
    { hour: '2-digit', minute: '2-digit' },
    { hour: '2-digit', minute: '2-digit', second: '2-digit' },
    { year: 'numeric', month: 'long', day: 'numeric' },
    {
        year: 'numeric',
        month: '2-digit',
        day: '2-digit',
        hour: '2-digit',
        minute: '2-digit'
    },
    {
        month: '2-digit',
        day: '2-digit',
        weekday: 'short',
        hour: '2-digit',
        minute: '2-digit'
    },
    { year: 'numeric', month: 'long' },
    { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' },
    { year: 'numeric', month: 'short', day: 'numeric' },
    { month: '2-digit', day: '2-digit' },
    { weekday: 'long' },
    { month: '2-digit', day: '2-digit', weekday: 'short' },
    { month: 'long', day: 'numeric', weekday: 'long' },
    { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' },
    { weekday: 'short' },
    { month: 'short', day: '2-digit', hour: '2-digit', minute: '2-digit' },
    { year: 'numeric', month: 'short' },
    { year: 'numeric', month: 'short', day: 'numeric', weekday: 'short' },
    { month: 'short' },
    { weekday: 'long', month: 'long', day: 'numeric', year: 'numeric' },
    ...['h12', 'h23'].flatMap((hourCycle) => [
        { hour: 'numeric', minute: '2-digit', hourCycle },
        { hour: 'numeric', minute: '2-digit', second: '2-digit', hourCycle },
        {
            month: 'short',
            day: 'numeric',
            hour: 'numeric',
            minute: '2-digit',
            hourCycle
        },
        {
            month: 'long',
            day: 'numeric',
            year: 'numeric',
            hour: 'numeric',
            minute: '2-digit',
            hourCycle
        }
    ])
];

/** The system-locale sets: `toLocaleTimeString()`, `toLocaleTimeString([],
 * {2-digit})` and `toLocaleString()`. */
export const SYSTEM_OPTION_SETS = [
    { hour: 'numeric', minute: 'numeric', second: 'numeric' },
    { hour: '2-digit', minute: '2-digit' },
    {
        year: 'numeric',
        month: 'numeric',
        day: 'numeric',
        hour: 'numeric',
        minute: 'numeric',
        second: 'numeric'
    }
];

const FIELD_ORDER = [
    'weekday',
    'year',
    'month',
    'day',
    'hour',
    'minute',
    'second',
    'dateStyle',
    'timeStyle',
    'hourCycle',
    'hour12'
];

/** The key the Rust side builds for an option set: `name=value` in a fixed
 * order, joined by `,`. */
export function optionKey(options) {
    return FIELD_ORDER.filter((f) => options[f] !== undefined)
        .map((f) => `${f}=${options[f]}`)
        .join(',');
}

const hasTime = (o) => o.hour || o.minute || o.second || o.timeStyle;

/** Sample instants (UTC) used to read and check the patterns. */
export function sampleDates() {
    const out = [];
    for (let m = 0; m < 12; m++)
        out.push(Date.UTC(2001, m, 3 + m, 4 + m, 5 + m * 3, 6 + m * 4));
    for (const h of [0, 1, 9, 11, 12, 13, 21, 23])
        out.push(Date.UTC(2024, 6, 21 + (h % 7), h, h === 0 ? 0 : 59, 7));
    out.push(
        Date.UTC(1999, 11, 31, 23, 59, 59),
        Date.UTC(2026, 1, 28, 12, 0, 0),
        Date.UTC(2030, 9, 10, 10, 10, 10)
    );
    for (let h = 0; h < 24; h++)
        for (const m of [0, 30]) out.push(Date.UTC(2025, 2, 1 + h, h, m, 0));
    return out.map((t) => new Date(t));
}

/** Reads one option set's pattern. Each pattern item is a field token or a
 * literal: `=text`; `y`, `M1` `M2` `Mn` (names), `d1` `d2`, `E`, `h1` `h2`,
 * `m1` `m2`, `s1` `s2`, `a`. */
function readPattern(locale, options) {
    const fmt = new Intl.DateTimeFormat(locale, {
        ...options,
        timeZone: 'UTC'
    });
    const resolved = fmt.resolvedOptions();
    const probe = new Date(Date.UTC(2001, 1, 3, 4, 5, 6));
    // Digits other than 0-9 (`numberingSystem`), mapped back to read widths.
    const digits =
        resolved.numberingSystem === 'latn'
            ? null
            : Array.from({ length: 10 }, (_, i) =>
                  new Intl.NumberFormat(
                      `${locale}-u-nu-${resolved.numberingSystem}`
                  ).format(i)
              );
    const latin = (v) =>
        digits
            ? [...v]
                  .map((c) =>
                      digits.includes(c) ? String(digits.indexOf(c)) : c
                  )
                  .join('')
            : v;
    const width = (value, two) =>
        /^\d+$/.test(latin(value)) ? (latin(value) === two ? '2' : '1') : 'n';
    // V8's `format` (unlike `formatToParts`) turns U+202F into a space.
    const plain = !fmt.format(probe).includes('\u202f');
    const clean = (v) => (plain && v ? v.replaceAll('\u202f', ' ') : v);
    const pattern = fmt.formatToParts(probe).map(({ type, value }) => {
        switch (type) {
            case 'literal':
                return `=${clean(value)}`;
            case 'year':
                return 'y';
            case 'month':
                return `M${width(value, '02')}`;
            case 'day':
                return `d${width(value, '03')}`;
            case 'weekday':
                return 'E';
            case 'hour':
                return `h${width(value, '04')}`;
            case 'minute':
                return `m${width(value, '05')}`;
            case 'second':
                return `s${width(value, '06')}`;
            case 'dayPeriod':
                return 'a';
            default:
                throw new Error(
                    `${locale} ${optionKey(options)}: part ${type}`
                );
        }
    });
    const part = (date, type) =>
        clean(fmt.formatToParts(date).find((p) => p.type === type)?.value);
    const entry = { p: pattern };
    if (digits) entry.nu = digits.join('');
    // Calendars other than the Gregorian one counted from it (th: Buddhist).
    const year = fmt.formatToParts(probe).find((p) => p.type === 'year');
    if (year && Number(latin(year.value)) !== 2001)
        entry.yo = Number(latin(year.value)) - 2001;
    if (resolved.hourCycle && pattern.some((t) => t[0] === 'h'))
        entry.hc = resolved.hourCycle;
    if (pattern.includes('Mn'))
        entry.M = Array.from({ length: 12 }, (_, m) =>
            part(new Date(Date.UTC(2001, m, 3, 4, 5, 6)), 'month')
        );
    // 2001-01-07 was a Sunday.
    if (pattern.includes('E'))
        entry.E = Array.from({ length: 7 }, (_, d) =>
            part(new Date(Date.UTC(2001, 0, 7 + d, 4, 5, 6)), 'weekday')
        );
    // By hour: some locales name more periods than am/pm (zh-TW 凌晨, 清晨, …).
    if (pattern.includes('a')) {
        const byHour = Array.from({ length: 24 }, (_, h) =>
            part(new Date(Date.UTC(2001, 1, 3, h, 5, 6)), 'dayPeriod')
        );
        entry.a = byHour.every((v, h) => v === byHour[h < 12 ? 0 : 12])
            ? [byHour[0], byHour[12]]
            : byHour;
    }
    return entry;
}

/** Fills a pattern the way the Rust side does. */
export function fillPattern(entry, d) {
    const nu = (text) =>
        entry.nu ? text.replace(/\d/g, (c) => [...entry.nu][c]) : text;
    const pad = (n, w) =>
        nu(w === '2' ? String(n).padStart(2, '0') : String(n));
    const h24 = d.getUTCHours();
    const hour = {
        h23: h24,
        h24: h24 === 0 ? 24 : h24,
        h12: h24 % 12 === 0 ? 12 : h24 % 12,
        h11: h24 % 12
    }[entry.hc || 'h23'];
    return entry.p
        .map((t) => {
            if (t[0] === '=') return t.slice(1);
            switch (t[0]) {
                case 'y':
                    return nu(String(d.getUTCFullYear() + (entry.yo || 0)));
                case 'M':
                    return t[1] === 'n'
                        ? entry.M[d.getUTCMonth()]
                        : pad(d.getUTCMonth() + 1, t[1]);
                case 'd':
                    return pad(d.getUTCDate(), t[1]);
                case 'E':
                    return entry.E[d.getUTCDay()];
                case 'h':
                    return pad(hour, t[1]);
                case 'm':
                    return pad(d.getUTCMinutes(), t[1]);
                case 's':
                    return pad(d.getUTCSeconds(), t[1]);
                case 'a':
                    return entry.a.length === 24
                        ? entry.a[h24]
                        : entry.a[h24 < 12 ? 0 : 1];
            }
            throw new Error(t);
        })
        .join('');
}

function checkedPattern(locale, options) {
    const entry = readPattern(locale, options);
    const fmt = new Intl.DateTimeFormat(locale, {
        ...options,
        timeZone: 'UTC'
    });
    for (const d of sampleDates()) {
        const want = fmt.format(d);
        const got = fillPattern(entry, d);
        if (got !== want)
            throw new Error(
                `${locale} ${optionKey(options)}: ${JSON.stringify(got)} != ${JSON.stringify(want)}`
            );
    }
    return entry;
}

export function variants(sets) {
    return sets.flatMap((o) =>
        hasTime(o) ? [o, { ...o, hour12: true }, { ...o, hour12: false }] : [o]
    );
}

export const REL_UNITS = [
    'year',
    'month',
    'week',
    'day',
    'hour',
    'minute',
    'second'
];

/** Templates of a formatter's output per plural category of `n`, with the
 * number as `{0}`; checks that one template per category is enough. */
function templatesByCategory(
    locale,
    values,
    render,
    numberText,
    shown = (n) => n
) {
    const rules = new Intl.PluralRules(locale);
    const out = {};
    for (const n of values) {
        const text = render(n);
        const num = numberText(n);
        const idx = text.indexOf(num);
        if (idx < 0) throw new Error(`${locale}: ${num} not in ${text}`);
        const tpl = text.slice(0, idx) + '{0}' + text.slice(idx + num.length);
        const cat = rules.select(shown(n));
        if (out[cat] === undefined) out[cat] = tpl;
        else if (out[cat] !== tpl)
            throw new Error(`${locale} ${n}: ${tpl} != ${out[cat]}`);
    }
    return out;
}

const INTEGERS = [
    ...Array.from({ length: 120 }, (_, i) => i),
    1000,
    1001,
    1002,
    1011,
    1021,
    1100,
    10000,
    100000,
    1000000
];
const DECIMALS = [0.5, 1.1, 1.5, 2.3, 2.5, 3.7, 4.5, 5.5, 11.5, 21.5, 101.5];

function relativeData(locale) {
    const out = {};
    for (const style of ['long', 'short']) {
        const rtf = new Intl.RelativeTimeFormat(locale, {
            numeric: 'auto',
            style
        });
        const always = new Intl.RelativeTimeFormat(locale, {
            numeric: 'always',
            style
        });
        const nf = new Intl.NumberFormat(locale);
        out[style] = {};
        for (const unit of REL_UNITS) {
            const special = {};
            for (const n of [-3, -2, -1, 0, 1, 2, 3]) {
                const text = rtf.format(n, unit);
                if (text !== always.format(n, unit)) special[n] = text;
            }
            out[style][unit] = {
                special,
                future: templatesByCategory(
                    locale,
                    INTEGERS,
                    (n) => always.format(n, unit),
                    (n) => nf.format(n)
                ),
                past: templatesByCategory(
                    locale,
                    INTEGERS,
                    (n) => always.format(-n, unit),
                    (n) => nf.format(n)
                )
            };
        }
    }
    return out;
}

/** One template for every plural category (true of the app locales'
 * compact and unit formats). */
function single(locale, what, byCategory) {
    const values = [...new Set(Object.values(byCategory))];
    if (values.length !== 1)
        throw new Error(`${locale} ${what}: ${values.join(' | ')}`);
    return values[0];
}

function numberData(locale, withNotations) {
    const parts = (n, o) => new Intl.NumberFormat(locale, o).formatToParts(n);
    const find = (ps, t) => ps.find((p) => p.type === t)?.value;
    if (
        new Intl.NumberFormat(locale).resolvedOptions().numberingSystem !==
        'latn'
    )
        throw new Error(`${locale}: digits`);
    const big = parts(123456789.5);
    const chunks = big
        .filter((p) => p.type === 'integer')
        .map((p) => p.value.length);
    const data = {
        g: find(big, 'group') ?? '',
        d: find(big, 'decimal'),
        // Group sizes: 3 and 3, or 3 then 2 (en-IN 12,34,56,789).
        gs: [chunks.at(-1), chunks.length > 1 ? chunks.at(-2) : chunks.at(-1)],
        // `minimumGroupingDigits` 2 leaves 1234 ungrouped (es, pl, …).
        mg: find(parts(1234), 'group') === undefined ? 2 : 1,
        neg: new Intl.NumberFormat(locale).format(-1).replace('1', '{0}')
    };
    if (!withNotations) return data;
    // Compact (`notation: 'compact'`): per power of ten, how many digits the
    // number is divided by (0: shown whole) and its affixes per category.
    data.compact = [];
    for (let e = 0; e <= 14; e++) {
        const fmt = new Intl.NumberFormat(locale, {
            notation: 'compact',
            maximumFractionDigits: 1
        });
        const ps = fmt.formatToParts(10 ** e);
        const compact = find(ps, 'compact');
        const integer = ps
            .filter((p) => p.type === 'integer' || p.type === 'group')
            .map((p) => p.value)
            .join('');
        const shown = Number(integer.replace(/\D/g, ''));
        const divide =
            compact === undefined ? 0 : Math.round(e - Math.log10(shown));
        const base = 10 ** e;
        const tpls = templatesByCategory(
            locale,
            [1, 2, 3, 5, 7, 1.5, 2.5, 9.9]
                .map((m) => m * (base >= 10 ? base : 1))
                .filter((v) => Math.floor(Math.log10(v)) === e),
            (v) => fmt.format(v),
            (v) =>
                new Intl.NumberFormat(locale, {
                    maximumFractionDigits: 1,
                    useGrouping: 'min2'
                }).format(v / 10 ** divide),
            (v) => v / 10 ** divide
        );
        data.compact.push({
            div: divide,
            t: single(locale, `compact 1e${e}`, tpls)
        });
    }
    data.unit = {};
    for (const unit of ['gigabyte', 'megabyte']) {
        const fmt = new Intl.NumberFormat(locale, {
            style: 'unit',
            unit,
            unitDisplay: 'short',
            maximumFractionDigits: 1
        });
        const nf = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
        data.unit[unit] = single(
            locale,
            unit,
            templatesByCategory(
                locale,
                [...INTEGERS, ...DECIMALS],
                (v) => fmt.format(v),
                (v) => nf.format(v)
            )
        );
    }
    return data;
}

/** Everything read from `Intl`. */
export function buildIntlData() {
    const intl = {};
    for (const locale of APP_LOCALES) {
        intl[locale] = {};
        for (const o of variants(OPTION_SETS))
            intl[locale][optionKey(o)] = checkedPattern(locale, o);
    }
    const system = {};
    for (const locale of SYSTEM_LOCALES) {
        system[locale] = {};
        for (const o of SYSTEM_OPTION_SETS)
            system[locale][optionKey(o)] = checkedPattern(locale, o);
    }
    const relative = Object.fromEntries(
        APP_LOCALES.map((l) => [l, relativeData(l)])
    );
    const numbers = Object.fromEntries(
        [...new Set([...APP_LOCALES, ...SYSTEM_LOCALES])].map((l) => [
            l,
            numberData(l, APP_LOCALES.includes(l))
        ])
    );
    return { intl, system, relative, numbers };
}

/** Reference outputs for the Rust test (`[kind, locale, key, value,
 * expected]`). Dates are UTC wall times. */
export function intlReferenceCases(data) {
    const cases = [];
    const dates = sampleDates();
    for (const locale of APP_LOCALES) {
        for (const o of variants(OPTION_SETS)) {
            const fmt = new Intl.DateTimeFormat(locale, {
                ...o,
                timeZone: 'UTC'
            });
            for (const d of dates)
                cases.push([
                    'dt',
                    locale,
                    optionKey(o),
                    d.getTime(),
                    fmt.format(d)
                ]);
        }
        for (const style of ['long', 'short']) {
            const rtf = new Intl.RelativeTimeFormat(locale, {
                numeric: 'auto',
                style
            });
            for (const unit of REL_UNITS)
                for (const n of [
                    -1234, -101, -22, -21, -5, -2, -1, 0, 1, 2, 3, 5, 11, 21,
                    22, 101, 1234
                ])
                    cases.push([
                        'rel',
                        locale,
                        `${style},${unit}`,
                        n,
                        rtf.format(n, unit)
                    ]);
        }
    }
    for (const locale of SYSTEM_LOCALES)
        for (const o of SYSTEM_OPTION_SETS) {
            const fmt = new Intl.DateTimeFormat(locale, {
                ...o,
                timeZone: 'UTC'
            });
            for (const d of dates)
                cases.push([
                    'sys',
                    locale,
                    optionKey(o),
                    d.getTime(),
                    fmt.format(d)
                ]);
        }
    const numbers = [
        0, 1, -1, 7, 12, 999, 1000, 1234, 9999, 10000, 12345, 99999, 123456,
        999999, 1000000, 1234567, 15500000, 999950, 1.5, 2.25, 0.125, 1234.5678,
        -9876.54321, 1e9, 1.23e12, 4.5e14
    ];
    for (const locale of Object.keys(data.numbers)) {
        for (const n of numbers) {
            cases.push([
                'num',
                locale,
                'default',
                n,
                new Intl.NumberFormat(locale).format(n)
            ]);
            cases.push([
                'num',
                locale,
                'max2',
                n,
                new Intl.NumberFormat(locale, {
                    maximumFractionDigits: 2
                }).format(n)
            ]);
            if (!data.numbers[locale].compact) continue;
            cases.push([
                'num',
                locale,
                'compact',
                n,
                new Intl.NumberFormat(locale, {
                    notation: 'compact',
                    maximumFractionDigits: 1
                }).format(n)
            ]);
            if (n >= 0)
                for (const unit of ['gigabyte', 'megabyte'])
                    cases.push([
                        'num',
                        locale,
                        unit,
                        n,
                        new Intl.NumberFormat(locale, {
                            style: 'unit',
                            unit,
                            unitDisplay: 'short',
                            maximumFractionDigits: 1
                        }).format(n)
                    ]);
        }
    }
    return cases;
}
