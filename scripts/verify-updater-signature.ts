// Checks that an updater signature (the `.sig` the Tauri signer writes) was
// made by the key the apps trust, so a release signed with the wrong
// TAURI_UPDATER_PRIVATE_KEY fails here instead of shipping an update no
// install will accept.
//
//   node scripts/verify-updater-signature.ts --file <installer> \
//       --signature-file <installer>.sig \
//       [--config crates/native-app/app.json] [--also-in <file> ...]
//
// The trusted key is `plugins.updater.pubkey` of the config; every
// `--also-in` file (the native app's `UPDATER_PUBKEY`) must contain the
// same key. Signatures are minisign: `Ed` signs the file, `ED` its
// BLAKE2b-512 hash; the trusted comment is signed as well.
import crypto from 'node:crypto';
import fs from 'node:fs';

function readArgs(name: string): string[] {
    const values: string[] = [];
    process.argv.forEach((arg, index) => {
        if (arg === `--${name}` && index + 1 < process.argv.length) {
            values.push(process.argv[index + 1]);
        } else if (arg.startsWith(`--${name}=`)) {
            values.push(arg.slice(name.length + 3));
        }
    });
    return values;
}

function requireArg(name: string, fallback = ''): string {
    const value = readArgs(name)[0] ?? fallback;
    if (!value) {
        throw new Error(`Missing required argument: --${name}`);
    }
    return value;
}

/** The non-comment lines of a base64-wrapped minisign text file. */
function minisignLines(encoded: string): string[] {
    return Buffer.from(encoded.trim(), 'base64')
        .toString('utf8')
        .split(/\r?\n/)
        .filter((line) => line.length > 0);
}

function keyId(bytes: Buffer): string {
    return Buffer.from(bytes).reverse().toString('hex').toUpperCase();
}

function ed25519Key(raw: Buffer): crypto.KeyObject {
    const spkiPrefix = Buffer.from('302a300506032b6570032100', 'hex');
    return crypto.createPublicKey({
        key: Buffer.concat([spkiPrefix, raw]),
        format: 'der',
        type: 'spki'
    });
}

function main(): void {
    const file = requireArg('file');
    const signatureFile = requireArg('signature-file');
    const config = requireArg('config', 'crates/native-app/app.json');

    const pubkey: string = JSON.parse(fs.readFileSync(config, 'utf8'))?.plugins
        ?.updater?.pubkey;
    if (typeof pubkey !== 'string' || !pubkey) {
        throw new Error(`No plugins.updater.pubkey in ${config}`);
    }
    for (const other of readArgs('also-in')) {
        if (!fs.readFileSync(other, 'utf8').includes(pubkey)) {
            throw new Error(
                `${other} does not trust the key in ${config}; the two must match.`
            );
        }
    }

    const publicKeyLine = minisignLines(pubkey).find(
        (line) => !line.startsWith('untrusted comment:')
    );
    const publicKey = Buffer.from(publicKeyLine ?? '', 'base64');
    if (
        publicKey.length !== 42 ||
        publicKey.subarray(0, 2).toString() !== 'Ed'
    ) {
        throw new Error(`Unexpected public key format in ${config}`);
    }

    const [, signatureLine, trustedLine, globalLine] = minisignLines(
        fs.readFileSync(signatureFile, 'utf8')
    );
    const signature = Buffer.from(signatureLine ?? '', 'base64');
    if (
        signature.length !== 74 ||
        !trustedLine?.startsWith('trusted comment: ')
    ) {
        throw new Error(`Unexpected signature format in ${signatureFile}`);
    }

    const trustedId = keyId(publicKey.subarray(2, 10));
    const signedId = keyId(signature.subarray(2, 10));
    if (trustedId !== signedId) {
        throw new Error(
            `${signatureFile} was signed by key ${signedId}, but the apps trust ${trustedId}. ` +
                'Set the TAURI_UPDATER_PRIVATE_KEY secret to the private half of the trusted key.'
        );
    }

    const key = ed25519Key(publicKey.subarray(10));
    const algorithm = signature.subarray(0, 2).toString();
    const contents = fs.readFileSync(file);
    const message =
        algorithm === 'ED'
            ? crypto.createHash('blake2b512').update(contents).digest()
            : contents;
    if (!crypto.verify(null, message, key, signature.subarray(10))) {
        throw new Error(`${signatureFile} does not verify ${file}.`);
    }
    const trustedComment = trustedLine.slice('trusted comment: '.length);
    const globalMessage = Buffer.concat([
        signature.subarray(10),
        Buffer.from(trustedComment, 'utf8')
    ]);
    if (
        !crypto.verify(
            null,
            globalMessage,
            key,
            Buffer.from(globalLine ?? '', 'base64')
        )
    ) {
        throw new Error(
            `The trusted comment of ${signatureFile} does not verify.`
        );
    }

    console.log(`${file}: signature by trusted key ${trustedId} verified.`);
}

try {
    main();
} catch (error) {
    console.error(error instanceof Error ? error.message : error);
    process.exit(1);
}
