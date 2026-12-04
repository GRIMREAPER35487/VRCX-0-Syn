/**
 * Shapes entity JSON for the dialogs' JSON tab the way VRCX does, so the two
 * apps show (and copy) the same thing for the same avatar or world.
 *
 * VRCX: `formatJsonVars` (shared/utils/base/ui.js), `createDefaultAvatarRef`
 * (avatarTransforms.js), `createDefaultWorldRef` (worldTransforms.js).
 */

type JsonRecord = Record<string, unknown>;

/** VRCX `textToHex`: UTF-16 code units as upper-case hex, space-separated. */
export function textToHex(text: unknown): string {
    return String(text)
        .split('')
        .map((char) => char.charCodeAt(0).toString(16).toUpperCase())
        .join(' ');
}

/**
 * VRCX `formatJsonVars`: drop top-level `$` keys, sort keys alphabetically,
 * and put `_hexDisplayName` (users) or `_hexName` (everything else with a
 * name) first.
 */
export function formatJsonVars(ref: JsonRecord): JsonRecord {
    const sorted: JsonRecord = {};
    for (const key of Object.keys(ref)
        .filter((key) => !key.startsWith('$'))
        .sort()) {
        sorted[key] = ref[key];
    }
    if ('displayName' in sorted) {
        return { _hexDisplayName: textToHex(sorted.displayName), ...sorted };
    }
    const user = sorted.user;
    if (user && typeof user === 'object' && (user as JsonRecord).displayName) {
        return {
            _hexDisplayName: textToHex((user as JsonRecord).displayName),
            ...sorted
        };
    }
    if ('name' in sorted) {
        return { _hexName: textToHex(sorted.name), ...sorted };
    }
    return sorted;
}

function omitKeys(value: JsonRecord, keys: readonly string[]): JsonRecord {
    const result = { ...value };
    for (const key of keys) {
        delete result[key];
    }
    return result;
}

/** VRCX `createDefaultAvatarRef` defaults. */
const AVATAR_REF_DEFAULTS: JsonRecord = {
    acknowledgements: '',
    activeAssetReviewId: '',
    assetUrl: '',
    assetUrlObject: {},
    attribution: null,
    authorId: '',
    authorName: '',
    created_at: '',
    description: '',
    featured: false,
    highestPrice: null,
    id: '',
    imageUrl: '',
    listingDate: null,
    lock: false,
    lowestPrice: null,
    name: '',
    pendingUpload: false,
    performance: {},
    productId: null,
    publishedListings: [],
    releaseStatus: 'private',
    searchable: false,
    styles: {},
    tags: [],
    thumbnailImageUrl: '',
    unityPackageUrl: '',
    unityPackageUrlObject: {},
    unityPackages: [],
    updated_at: '',
    version: 0
};

/**
 * VRCX `createDefaultWorldRef` defaults (its `$isLabs` is dropped anyway),
 * plus the legacy URL fields current VRCX also shows blank for worlds.
 */
const WORLD_REF_DEFAULTS: JsonRecord = {
    assetUrl: '',
    assetUrlObject: {},
    pluginUrl: '',
    pluginUrlObject: {},
    unityPackageUrl: '',
    unityPackageUrlObject: {},
    id: '',
    name: '',
    description: '',
    defaultContentSettings: {},
    disabledPropAbilities: [],
    supportedPlatforms: [],
    authorId: '',
    authorName: '',
    capacity: 0,
    recommendedCapacity: 0,
    tags: [],
    releaseStatus: 'private',
    imageUrl: '',
    thumbnailImageUrl: '',
    unityPackages: [],
    version: 0,
    favorites: 0,
    created_at: '',
    updated_at: '',
    publicationDate: '',
    labsPublicationDate: '',
    visits: 0,
    popularity: 0,
    heat: 0,
    publicOccupants: 0,
    privateOccupants: 0,
    occupants: 0,
    instances: [],
    featured: false,
    organization: '',
    previewYoutubeId: '',
    isHypeTrainEligible: false,
    namespace: '',
    slimInstances: [],
    storeId: '',
    udonProducts: [],
    urlList: []
};

/** Fields VRCX-0's dialog state adds to the avatar that are not API data. */
const AVATAR_APP_KEYS = ['fileAnalysis', 'galleryImages'] as const;

/** Fields the world normalization adds that are not API data. */
const WORLD_APP_KEYS = [
    'fileAnalysis',
    'isLabs',
    'createdAt',
    'updatedAt',
    'platforms'
] as const;

/** The avatar as VRCX's avatar dialog JSON tab shows it. */
export function avatarJsonView(avatar: JsonRecord): JsonRecord {
    return formatJsonVars({
        ...AVATAR_REF_DEFAULTS,
        ...omitKeys(avatar, AVATAR_APP_KEYS)
    });
}

/** The world as VRCX's world dialog JSON tab shows it. */
export function worldJsonView(world: JsonRecord): JsonRecord {
    return formatJsonVars({
        ...WORLD_REF_DEFAULTS,
        ...omitKeys(world, WORLD_APP_KEYS)
    });
}
