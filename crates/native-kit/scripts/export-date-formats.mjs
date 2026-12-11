// Exports the date, relative-time and number formats the web app uses (via
// Intl and date-fns) as data for the native kit's `dates` module:
//
//   node crates/native-kit/scripts/export-date-formats.mjs [--cases out.json] [--node | --port N]
//
// writes crates/native-kit/data/date-formats.json. Every Intl option set the
// app passes (see scan-date-formats.mjs) becomes a pattern per locale and
// `hour12`, read from `formatToParts` and checked by rebuilding sample dates
// (date-formats-intl.mjs). Intl runs in the browser that opens the page the
// script serves (`--port`, default 9411): use Edge or a current Chromium,
// the WebView's engine. `--node` uses Node's own Intl instead, whose ICU
// differs for ko and zh-TW.
// `--cases` also writes reference outputs for the Rust test
// (`DATES_REFERENCE=out.json cargo test -p vrcx-0-native-kit -- --ignored`).

import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { format as dfFormat } from 'date-fns';
import { enUS, ja as dfJa, zhCN } from 'date-fns/locale';

import {
    buildIntlData,
    intlReferenceCases,
    sampleDates
} from './date-formats-intl.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));

/** Serves a page that runs date-formats-intl.mjs and posts the result
 * back; open it in Edge or another current Chromium: `{ data, cases }`. */
async function intlFromBrowser(port) {
    const module = fs.readFileSync(
        path.join(here, 'date-formats-intl.mjs'),
        'utf8'
    );
    const page = `<!doctype html><meta charset="utf-8"><title>date formats</title><pre id="out">Running…</pre>
<script type="module">
${module}
const out = document.getElementById('out');
try {
    const data = buildIntlData();
    const body = JSON.stringify({ data, cases: intlReferenceCases(data), version: navigator.userAgent });
    await fetch('/result', { method: 'POST', body });
    out.textContent = 'Sent. You can close this page.';
} catch (e) {
    out.textContent = String(e && e.stack || e);
    await fetch('/result', { method: 'POST', body: JSON.stringify({ error: out.textContent }) });
}
</script>`;
    return new Promise((resolve, reject) => {
        const server = http.createServer((req, res) => {
            if (req.method === 'POST' && req.url === '/result') {
                const chunks = [];
                req.on('data', (c) => chunks.push(c));
                req.on('end', () => {
                    res.end('ok');
                    server.close();
                    const result = JSON.parse(
                        Buffer.concat(chunks).toString('utf8')
                    );
                    if (result.error) reject(new Error(result.error));
                    else {
                        console.log(result.version);
                        resolve(result);
                    }
                });
                return;
            }
            res.setHeader('content-type', 'text/html; charset=utf-8');
            res.end(page);
        });
        server.listen(port, '127.0.0.1', () =>
            console.log(
                `open http://127.0.0.1:${port}/ in Edge (or a current Chromium)…`
            )
        );
    });
}

// date-fns (`format` with the gantt / group calendar locales).
const DATE_FNS_LOCALES = { 'en-US': enUS, ja: dfJa, 'zh-CN': zhCN };

function dateFnsData() {
    const out = {};
    for (const [code, locale] of Object.entries(DATE_FNS_LOCALES)) {
        const l = locale.localize;
        const range = (n, f) => Array.from({ length: n }, (_, i) => f(i));
        out[code] = {
            MMM: range(12, (i) => l.month(i, { width: 'abbreviated' })),
            MMMM: range(12, (i) => l.month(i, { width: 'wide' })),
            LLLL: range(12, (i) =>
                l.month(i, { width: 'wide', context: 'standalone' })
            ),
            EEE: range(7, (i) => l.day(i, { width: 'abbreviated' })),
            EEEE: range(7, (i) => l.day(i, { width: 'wide' })),
            cccccc: range(7, (i) =>
                l.day(i, { width: 'short', context: 'standalone' })
            ),
            QQQ: range(4, (i) => l.quarter(i + 1, { width: 'abbreviated' })),
            a: ['am', 'pm'].map((p) =>
                l.dayPeriod(p, { width: 'abbreviated' })
            ),
            do: range(31, (i) => l.ordinalNumber(i + 1, { unit: 'date' })),
            PPPP: locale.formatLong.date({ width: 'full' })
        };
    }
    return out;
}

const DATE_FNS_PATTERNS = [
    'yyyy-MM-dd',
    'yyyy-MM',
    'yyyy-QQQ',
    'yyyy',
    'MMM',
    'MMMM',
    'MMM d',
    'MMMM d',
    'd',
    'd, yyyy',
    'MMM d, yyyy',
    'EEE d',
    'QQQ yyyy',
    'MMMM yyyy',
    'EEEE, MMMM d, yyyy',
    'PPPP',
    'h a',
    'HH:mm',
    'h:mm a',
    'h:mm',
    'MMM d, h:mm a',
    'MMM d, HH:mm',
    "yyyy-MM-dd'T'HH:mm:ss'Z'",
    // react-day-picker's caption and weekday header.
    'LLLL y',
    'y LLLL',
    'cccccc'
];

function dateFnsCases() {
    const cases = [];
    for (const [code, locale] of Object.entries(DATE_FNS_LOCALES))
        for (const p of DATE_FNS_PATTERNS)
            for (const d of sampleDates()) {
                // date-fns formats local time: shift so local wall time = UTC fields.
                const local = new Date(
                    d.getUTCFullYear(),
                    d.getUTCMonth(),
                    d.getUTCDate(),
                    d.getUTCHours(),
                    d.getUTCMinutes(),
                    d.getUTCSeconds()
                );
                cases.push([
                    'fns',
                    code,
                    p,
                    d.getTime(),
                    dfFormat(local, p, { locale })
                ]);
            }
    return cases;
}

const intl = process.argv.includes('--node')
    ? (() => {
          const data = buildIntlData();
          return { data, cases: intlReferenceCases(data) };
      })()
    : await intlFromBrowser(
          Number(process.argv[process.argv.indexOf('--port') + 1]) || 9411
      );
const out = path.resolve(here, '../data/date-formats.json');
fs.mkdirSync(path.dirname(out), { recursive: true });
fs.writeFileSync(
    out,
    JSON.stringify({ ...intl.data, dateFns: dateFnsData() }) + '\n'
);
console.log(`wrote ${out} (${fs.statSync(out).size} bytes)`);
const i = process.argv.indexOf('--cases');
if (i > 0) {
    const cases = [...intl.cases, ...dateFnsCases()];
    fs.writeFileSync(process.argv[i + 1], JSON.stringify(cases));
    console.log(`wrote ${cases.length} cases to ${process.argv[i + 1]}`);
}
