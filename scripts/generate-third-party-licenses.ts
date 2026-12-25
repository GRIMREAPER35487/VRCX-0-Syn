// Writes the notices the "Open source licenses" dialog reads and the installer
// ships: third-party-licenses.json and THIRD_PARTY_NOTICES.txt.
//
//   node scripts/generate-third-party-licenses.ts [output folder]
//
// The folder defaults to dist/licenses, where a build run from the source tree
// finds them. It asks cargo which crates the app links and reads their license
// files from cargo's local sources, so run it after a build; no npm packages
// are needed.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const rootDir = path.join(import.meta.dirname, '..');
const outputDir = path.resolve(
    process.argv[2] ?? path.join(rootDir, 'dist', 'licenses')
);
const appPackage = 'vrcx-0-native-app';
const target = 'x86_64-pc-windows-msvc';
// License texts for crates that publish none.
const vendoredDir = path.join(rootDir, 'scripts', 'third-party-license-texts');
const licenseFilePattern = /^(licen[cs]e|copying|notice|unlicense)/i;
// Files compiled into the exe that no crate covers.
const bundledAssets = [
    {
        name: 'Geist font',
        license: 'OFL-1.1',
        projectUrl: 'https://github.com/vercel/geist-font',
        licenseFile: 'crates/native-kit/assets/fonts/LICENSE.txt'
    },
    {
        name: 'Lucide icons',
        license: 'ISC',
        projectUrl: 'https://lucide.dev',
        licenseFile: 'crates/native-kit/assets/icons/LICENSE'
    }
];

type Entry = {
    id: string;
    name: string;
    version: string;
    license: string;
    sourceLabel: string;
    projectUrl: string;
    texts: string[];
};

type CargoPackage = {
    name: string;
    version: string;
    license: string | null;
    license_file: string | null;
    repository: string | null;
    homepage: string | null;
    manifest_path: string;
};

function readText(file: string): string {
    return fs.readFileSync(file, 'utf8').replace(/\r\n/g, '\n').trim();
}

/** Runs cargo offline, and with the network only if that is not enough. */
function cargo(args: string[]): string {
    const run = (extra: string[]) =>
        execFileSync('cargo', [...args, '--locked', ...extra], {
            cwd: rootDir,
            encoding: 'utf8',
            maxBuffer: 256 * 1024 * 1024
        });
    try {
        return run(['--offline']);
    } catch {
        return run([]);
    }
}

function crateTexts(pkg: CargoPackage): string[] {
    const crateDir = path.dirname(pkg.manifest_path);
    const files = fs
        .readdirSync(crateDir, { withFileTypes: true })
        .filter((f) => f.isFile() && licenseFilePattern.test(f.name))
        .map((f) => path.join(crateDir, f.name));
    if (pkg.license_file) {
        const named = path.resolve(crateDir, pkg.license_file);
        if (!files.includes(named) && fs.existsSync(named)) {
            files.push(named);
        }
    }
    if (!files.length) {
        const vendored = path.join(vendoredDir, `${pkg.name}.txt`);
        if (fs.existsSync(vendored)) {
            files.push(vendored);
        }
    }
    return files.sort().map(readText).filter(Boolean);
}

function rustEntries(): Entry[] {
    const linked = new Set(
        cargo([
            'tree',
            '-p',
            appPackage,
            '-e',
            'normal',
            '--target',
            target,
            '--prefix',
            'none',
            '--format',
            '{p}'
        ])
            .split('\n')
            .map((line) => /^(\S+) v(\S+)/.exec(line.trim()))
            .filter((match) => match !== null)
            .map((match) => `${match[1]} ${match[2]}`)
    );
    const metadata = JSON.parse(
        cargo([
            'metadata',
            '--format-version',
            '1',
            '--filter-platform',
            target
        ])
    ) as {
        packages: (CargoPackage & { id: string })[];
        workspace_members: string[];
    };
    const own = new Set(metadata.workspace_members);
    return metadata.packages
        .filter((p) => !own.has(p.id) && linked.has(`${p.name} ${p.version}`))
        .map((p) => ({
            id: `rust-${p.name}-${p.version}`,
            name: p.name,
            version: p.version,
            license:
                p.license ?? (p.license_file ? `See ${p.license_file}` : ''),
            sourceLabel: 'Rust crate',
            projectUrl: p.repository ?? p.homepage ?? '',
            texts: crateTexts(p)
        }));
}

function assetEntries(): Entry[] {
    return bundledAssets.map((asset) => ({
        id: `asset-${asset.name.toLowerCase().replace(/\s+/g, '-')}`,
        name: asset.name,
        version: '',
        license: asset.license,
        sourceLabel: 'Bundled asset',
        projectUrl: asset.projectUrl,
        texts: [readText(path.join(rootDir, asset.licenseFile))]
    }));
}

function noticeFile(entries: Entry[]): string {
    const lines = ['VRCX-0-Syn Third-Party Notices', ''];
    if (entries.some((e) => /\bIJG\b/.test(e.license))) {
        lines.push(
            'This software is based in part on the work of the Independent JPEG Group.',
            ''
        );
    }
    // Each license text once, under everything that uses it.
    const users = new Map<string, string[]>();
    for (const e of entries) {
        const label = `${e.name} ${e.version}`.trim() + ` (${e.license})`;
        const texts = e.texts.length
            ? e.texts
            : [`No license text was found. See ${e.projectUrl || e.name}.`];
        for (const text of texts) {
            users.set(text, [...(users.get(text) ?? []), label]);
        }
    }
    for (const [text, labels] of users) {
        lines.push('## Used by', ...labels.map((l) => `- ${l}`), '', text, '');
    }
    return `${lines.join('\n').trimEnd()}\n`;
}

const rust = rustEntries();
if (!rust.length) {
    throw new Error(`cargo listed no dependencies for ${appPackage}`);
}
const entries = [...rust, ...assetEntries()].sort((a, b) =>
    a.name.localeCompare(b.name)
);
const noticeTexts = [...new Set(entries.flatMap((e) => e.texts))];
const indexes = new Map(noticeTexts.map((text, index) => [text, index]));
const manifest = {
    noticePath: 'licenses/THIRD_PARTY_NOTICES.txt',
    noticeTexts,
    entries: entries.map(({ texts, ...entry }) => ({
        ...entry,
        noticeTextIndexes: texts.map((text) => indexes.get(text))
    }))
};

fs.mkdirSync(outputDir, { recursive: true });
fs.writeFileSync(
    path.join(outputDir, 'third-party-licenses.json'),
    JSON.stringify(manifest)
);
fs.writeFileSync(
    path.join(outputDir, 'THIRD_PARTY_NOTICES.txt'),
    noticeFile(entries)
);
const missing = entries.filter((e) => !e.texts.length).map((e) => e.name);
console.log(
    `Wrote ${entries.length} license entries to ${outputDir}.` +
        (missing.length
            ? ` Without a license text: ${missing.join(', ')}.`
            : '')
);
