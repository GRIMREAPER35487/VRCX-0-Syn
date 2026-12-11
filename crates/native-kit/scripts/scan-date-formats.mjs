// Lists every date/time format the web app asks Intl for, so the native
// kit's date data (`export-date-formats.mjs`) covers all of them. Run from
// vrcx-0-syn: node crates/native-kit/scripts/scan-date-formats.mjs
//
// Finds calls of the app's formatting helpers and of Intl/toLocale*
// directly, resolves their options argument (object literals, consts in the
// same file, spreads and conditional spreads, both branches of ?:), and
// prints each distinct option set with where it is used. Calls whose
// options it cannot resolve are listed separately, to be read by hand.
// @babel/parser and @babel/traverse come with the build toolchain (TypeScript
// 7 has no JS API).
import fs from 'node:fs';
import path from 'node:path';

import { parse } from '@babel/parser';
import traverseModule from '@babel/traverse';

const traverse = traverseModule.default || traverseModule;
const ROOT = 'src';
// callee name -> index of its Intl options argument
const CALLEES = {
    formatDateTime: 1,
    formatDateTimeWithPreferences: 1,
    formatDateTimeValue: 1,
    getDateTimeFormatter: 1,
    toLocaleString: 1,
    toLocaleDateString: 1,
    toLocaleTimeString: 1,
    DateTimeFormat: 1
};
const FILTERS = [
    'formatDateFilter',
    'formatDateFilterOrFallback',
    'formatDateFilterWithPreferences'
];
const SKIP = /(\.test\.|__tests__|kit-gallery|\.d\.ts$)/;

function walk(dir, out = []) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) walk(full, out);
        else if (/\.(ts|tsx)$/.test(entry.name) && !SKIP.test(full))
            out.push(full);
    }
    return out;
}

const found = new Map();
const unresolved = [];
const filterFormats = new Map();

function record(options, site) {
    const clean = Object.fromEntries(
        Object.entries(options).filter(([, v]) => v !== undefined)
    );
    const key = JSON.stringify(
        Object.keys(clean)
            .sort()
            .map((k) => [k, clean[k]])
    );
    if (!found.has(key)) found.set(key, { options: clean, sites: [] });
    found.get(key).sites.push(site);
}

const unwrap = (n) => {
    while (
        n &&
        [
            'TSAsExpression',
            'TSSatisfiesExpression',
            'TSNonNullExpression',
            'ParenthesizedExpression',
            'TSTypeAssertion'
        ].includes(n.type)
    )
        n = n.expression;
    if (
        n &&
        n.type === 'CallExpression' &&
        n.callee.type === 'MemberExpression' &&
        n.callee.object.name === 'Object' &&
        n.callee.property.name === 'freeze'
    )
        n = n.arguments[0];
    return n;
};

for (const file of walk(ROOT)) {
    const text = fs.readFileSync(file, 'utf8');
    let ast;
    try {
        ast = parse(text, {
            sourceType: 'module',
            plugins: ['typescript', 'jsx']
        });
    } catch (e) {
        unresolved.push(`${file}: parse error ${e.message}`);
        continue;
    }
    const consts = new Map();
    traverse(ast, {
        VariableDeclarator(p) {
            if (p.node.id.type === 'Identifier' && p.node.init)
                consts.set(p.node.id.name, unwrap(p.node.init));
        }
    });
    const evaluate = (node, depth = 0) => {
        node = unwrap(node);
        if (!node || depth > 8) return null;
        switch (node.type) {
            case 'Identifier':
                if (node.name === 'undefined') return [undefined];
                return consts.has(node.name)
                    ? evaluate(consts.get(node.name), depth + 1)
                    : null;
            case 'StringLiteral':
            case 'NumericLiteral':
            case 'BooleanLiteral':
                return [node.value];
            case 'TemplateLiteral':
                return node.expressions.length
                    ? null
                    : [node.quasis[0].value.cooked];
            case 'ConditionalExpression': {
                const a = evaluate(node.consequent, depth + 1);
                const b = evaluate(node.alternate, depth + 1);
                return a && b ? [...a, ...b] : null;
            }
            case 'LogicalExpression': {
                const a = evaluate(node.left, depth + 1);
                const b = evaluate(node.right, depth + 1);
                return a && b ? [...a, ...b] : null;
            }
            case 'ObjectExpression': {
                let alts = [{}];
                for (const prop of node.properties) {
                    if (prop.type === 'ObjectProperty') {
                        const name = prop.key.name ?? prop.key.value;
                        const values = evaluate(prop.value, depth + 1);
                        if (!values) return null;
                        alts = alts.flatMap((o) =>
                            values.map((v) => ({ ...o, [name]: v }))
                        );
                    } else if (prop.type === 'SpreadElement') {
                        const values = evaluate(prop.argument, depth + 1);
                        if (!values) return null;
                        alts = alts.flatMap((o) =>
                            values.map((v) => ({
                                ...o,
                                ...(v && typeof v === 'object' ? v : {})
                            }))
                        );
                    } else return null;
                }
                return alts;
            }
            default:
                return null;
        }
    };
    traverse(ast, {
        'CallExpression|NewExpression'(p) {
            const callee = p.node.callee;
            const name =
                callee.type === 'MemberExpression'
                    ? callee.property.name
                    : callee.type === 'Identifier'
                      ? callee.name
                      : '';
            const site = `${file.split(path.sep).join('/')}:${p.node.loc.start.line}`;
            const args = p.node.arguments;
            if (FILTERS.includes(name)) {
                for (const v of evaluate(args[1]) || ['?'])
                    filterFormats.set(v, [
                        ...(filterFormats.get(v) || []),
                        site
                    ]);
            } else if (Object.hasOwn(CALLEES, name)) {
                if (name === 'toLocaleString' && args.length === 0) return; // numbers
                const arg = args[CALLEES[name]];
                if (!arg) return record({}, site);
                const alts = evaluate(arg);
                if (alts) alts.forEach((o) => record(o || {}, site));
                else
                    unresolved.push(
                        `${site}  ${name}(…, ${text.slice(arg.start, arg.end).replace(/\s+/g, ' ').slice(0, 90)})`
                    );
            }
        }
    });
}

const result = {
    options: [...found.values()].sort(
        (a, b) => b.sites.length - a.sites.length
    ),
    filterFormats: Object.fromEntries(filterFormats),
    unresolved
};
if (process.argv[2] === '--json') {
    console.log(JSON.stringify(result, null, 2));
} else {
    for (const { options, sites } of result.options)
        console.log(JSON.stringify(options), '\n   ', sites.join('\n    '));
    console.log(
        '\nformatDateFilter formats:',
        Object.keys(result.filterFormats).join(', ')
    );
    console.log('\nUnresolved:');
    for (const u of unresolved) console.log('  ', u);
}
