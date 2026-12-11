import type {
    FavoriteBaselineSnapshot,
    FavoriteGroupOutput
} from '@/platform/tauri/bindings';

/** A complete favorites baseline as the backend sends it. */
export function favoriteBaseline(
    overrides: Partial<FavoriteBaselineSnapshot> = {}
): FavoriteBaselineSnapshot {
    return {
        currentUserId: '',
        favoriteLimits: {
            maxFavoriteGroups: {
                avatar: 6,
                friend: 3,
                vrcPlusWorld: 4,
                world: 4
            },
            maxFavoritesPerGroup: {
                avatar: 50,
                friend: 150,
                vrcPlusWorld: 100,
                world: 100
            }
        },
        favoritesSortOrder: [],
        remoteFavoritesById: {},
        favoriteFriendIds: [],
        groupedFavoriteFriendIdsByGroupKey: {},
        favoriteWorldIds: [],
        groupedFavoriteWorldIdsByGroupKey: {},
        favoriteAvatarIds: [],
        cachedFavoriteGroupsById: {},
        favoriteFriendGroups: [],
        favoriteWorldGroups: [],
        favoriteAvatarGroups: [],
        localAvatarFavorites: {},
        localFriendFavorites: {},
        localAvatarFavoriteGroups: [],
        localFriendFavoriteGroups: [],
        localAvatarFavoritesList: [],
        localFriendFavoritesList: [],
        detail: '',
        ...overrides
    };
}

/** A remote favorite group as the backend sends it. */
export function favoriteGroupOutput(
    overrides: Partial<FavoriteGroupOutput> = {}
): FavoriteGroupOutput {
    return {
        assign: false,
        key: '',
        type: '',
        name: '',
        displayName: '',
        capacity: 0,
        count: 0,
        visibility: 'private',
        ...overrides
    };
}
