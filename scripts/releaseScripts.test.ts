import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { afterEach, describe, expect, it } from 'vitest';

import {
    readBaseManifest,
    releaseAssetUrl,
    validateTarget
} from './create-tauri-updater-manifest';
import {
    buildReleaseMeta,
    syncVersionToManifests
} from './prepare-release-version';

const temporaryDirectories: string[] = [];

function createTemporaryDirectory(): string {
    const directory = fs.mkdtempSync(
        path.join(os.tmpdir(), 'vrcx-0-release-script-')
    );
    temporaryDirectories.push(directory);
    return directory;
}

function releaseScriptEnvironment(): NodeJS.ProcessEnv {
    const environment = { ...process.env };
    delete environment.GITHUB_OUTPUT;
    return environment;
}

afterEach(() => {
    for (const directory of temporaryDirectories.splice(0)) {
        fs.rmSync(directory, { recursive: true, force: true });
    }
});

describe('release version', () => {
    function releaseCheckout() {
        const root = createTemporaryDirectory();
        const manifest = (name: string) =>
            `[package]\nname = "${name}"\nversion = "0.1.0"\n`;
        const lockEntry = (name: string) =>
            `[[package]]\nname = "${name}"\nversion = "0.1.0"\n`;
        const write = (content: string, ...segments: string[]) => {
            fs.mkdirSync(path.join(root, ...segments.slice(0, -1)), {
                recursive: true
            });
            fs.writeFileSync(path.join(root, ...segments), content);
        };
        write(
            JSON.stringify({ version: '2.31.0', plugins: { updater: {} } }),
            'crates',
            'native-app',
            'app.json'
        );
        write(manifest('vrcx-0-logger'), 'crates', 'logger', 'Cargo.toml');
        write(
            manifest('vrcx-0-logger-protocol'),
            'crates',
            'logger-protocol',
            'Cargo.toml'
        );
        write(
            ['vrcx-0-logger-protocol', 'vrcx-0-logger']
                .map(lockEntry)
                .join('\n'),
            'Cargo.lock'
        );
        const read = (...segments: string[]) =>
            fs.readFileSync(path.join(root, ...segments), 'utf8');
        return { root, read, manifest, lockEntry };
    }

    it('sets the app version and moves the recorder to it', () => {
        const { root, read } = releaseCheckout();

        syncVersionToManifests('2.32.0-syn.1', root);

        const app = JSON.parse(read('crates', 'native-app', 'app.json'));
        expect(app.version).toBe('2.32.0-syn.1');
        expect(app.plugins).toEqual({ updater: {} });
        expect(read('crates', 'logger', 'Cargo.toml')).toContain(
            'version = "2.32.0-syn.1"'
        );
        expect(read('Cargo.lock')).toContain(
            'name = "vrcx-0-logger"\nversion = "2.32.0-syn.1"'
        );
    });

    it('leaves similarly named crates such as the recorder protocol on their own version', () => {
        const { root, read, manifest, lockEntry } = releaseCheckout();

        syncVersionToManifests('2.32.0-syn.1', root);

        expect(read('crates', 'logger-protocol', 'Cargo.toml')).toBe(
            manifest('vrcx-0-logger-protocol')
        );
        expect(read('Cargo.lock')).toBe(
            [
                lockEntry('vrcx-0-logger-protocol'),
                lockEntry('vrcx-0-logger').replace('0.1.0', '2.32.0-syn.1')
            ].join('\n')
        );
    });
});

describe('prepare-release-version', () => {
    it('builds stable and beta metadata without changing manifests', () => {
        expect(buildReleaseMeta('v2.31.4-beta.2')).toEqual({
            base_version: '2.31.4',
            build_version: '2.31.4-beta.2',
            channel: 'beta',
            prerelease: 'true',
            beta_number: '2',
            display_version: '2.31.4-beta.2',
            tag: 'v2.31.4-beta.2'
        });
        expect(buildReleaseMeta('2.31.4')).toMatchObject({
            channel: 'stable',
            prerelease: 'false',
            beta_number: ''
        });
        expect(buildReleaseMeta('2.36.0-syn.1')).toEqual({
            base_version: '2.36.0',
            build_version: '2.36.0-syn.1',
            channel: 'stable',
            prerelease: 'false',
            beta_number: '',
            display_version: '2.36.0-syn.1',
            tag: 'v2.36.0-syn.1'
        });
        expect(() => buildReleaseMeta('2.31.4-preview.2')).toThrow(
            'Invalid release version: 2.31.4-preview.2'
        );
        expect(() => buildReleaseMeta('2.031.4')).toThrow(
            'Invalid release version: 2.031.4'
        );
    });

    it('preserves the command line dry-run output contract', () => {
        const result = spawnSync(
            process.execPath,
            [
                path.join(import.meta.dirname, 'prepare-release-version.ts'),
                '--version',
                'v2.31.4-beta.2',
                '--dry-run'
            ],
            { encoding: 'utf8', env: releaseScriptEnvironment() }
        );

        expect(result.status).toBe(0);
        expect(result.stderr).toBe('');
        expect(result.stdout.trim().split(/\r?\n/)).toEqual([
            'base_version=2.31.4',
            'build_version=2.31.4-beta.2',
            'channel=beta',
            'prerelease=true',
            'beta_number=2',
            'display_version=2.31.4-beta.2',
            'tag=v2.31.4-beta.2'
        ]);
    });
});

describe('create-tauri-updater-manifest', () => {
    it('validates supported targets and encodes release asset URLs', () => {
        expect(() => validateTarget('windows-x86_64-stable')).not.toThrow();
        expect(() =>
            validateTarget('windows-x86_64-native-stable')
        ).not.toThrow();
        expect(() => validateTarget('linux-x86_64-deb-stable')).not.toThrow();
        expect(() => validateTarget('macos-aarch64-stable')).not.toThrow();
        expect(() => validateTarget('windows-aarch64-stable')).toThrow(
            'Invalid updater target: windows-aarch64-stable'
        );
        expect(releaseAssetUrl('v2.31.4 preview', 'VRCX 0.exe')).toBe(
            'https://github.com/GRIMREAPER35487/VRCX-0-Syn/releases/download/v2.31.4%20preview/VRCX%200.exe'
        );
    });

    it('keeps existing platform entries when reading a base manifest', () => {
        const directory = createTemporaryDirectory();
        const basePath = path.join(directory, 'base.json');
        fs.writeFileSync(
            basePath,
            JSON.stringify({
                version: '2.31.4',
                notes: 'Existing notes',
                platforms: {
                    'windows-x86_64-stable': {
                        signature: 'windows-signature',
                        url: 'https://example.test/windows'
                    }
                }
            })
        );

        expect(readBaseManifest(basePath, '2.31.4')).toMatchObject({
            version: '2.31.4',
            notes: 'Existing notes',
            platforms: {
                'windows-x86_64-stable': {
                    signature: 'windows-signature',
                    url: 'https://example.test/windows'
                }
            }
        });
        expect(() => readBaseManifest(basePath, '2.31.5')).toThrow(
            'Base manifest version 2.31.4 does not match 2.31.5.'
        );
    });

    it('writes the updater manifest through the production CLI', () => {
        const directory = createTemporaryDirectory();
        const signaturePath = path.join(directory, 'signature.sig');
        const notesPath = path.join(directory, 'notes.md');
        const outputPath = path.join(directory, 'nested', 'latest.json');
        fs.writeFileSync(signaturePath, ' signed-value \n');
        fs.writeFileSync(notesPath, ' Release notes \n');

        const result = spawnSync(
            process.execPath,
            [
                path.join(
                    import.meta.dirname,
                    'create-tauri-updater-manifest.ts'
                ),
                '--version',
                '2.31.4',
                '--tag',
                'v2.31.4',
                '--target',
                'linux-x86_64-appimage-stable',
                '--asset-name',
                'VRCX-0.AppImage',
                '--signature-file',
                signaturePath,
                '--notes-file',
                notesPath,
                '--out',
                outputPath
            ],
            { encoding: 'utf8', env: releaseScriptEnvironment() }
        );

        expect(result.status).toBe(0);
        expect(result.stderr).toBe('');
        expect(result.stdout.trim()).toBe(outputPath);
        expect(JSON.parse(fs.readFileSync(outputPath, 'utf8'))).toMatchObject({
            version: '2.31.4',
            notes: 'Release notes',
            platforms: {
                'linux-x86_64-appimage-stable': {
                    signature: 'signed-value',
                    url: 'https://github.com/GRIMREAPER35487/VRCX-0-Syn/releases/download/v2.31.4/VRCX-0.AppImage'
                }
            }
        });
    });
});
