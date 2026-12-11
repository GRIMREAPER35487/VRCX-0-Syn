import { describe, expect, it } from 'vitest';

import { buildRemoteFavoriteCollections } from './favoriteStoreModel';

describe('favoriteStoreModel', () => {
    it('builds remote indexes and preserves previous sort order for live ids', () => {
        const collections = buildRemoteFavoriteCollections(
            {
                fvrt_friend: {
                    id: 'fvrt_friend',
                    type: 'friend',
                    favoriteId: 'usr_friend',
                    $groupKey: 'friend:group_0'
                },
                fvrt_world: {
                    id: 'fvrt_world',
                    type: 'world',
                    favoriteId: 'wrld_world',
                    $groupKey: 'world:group_0'
                },
                fvrt_avatar: {
                    id: 'fvrt_avatar',
                    type: 'avatar',
                    favoriteId: 'avtr_avatar',
                    $groupKey: 'avatar:group_0'
                }
            },
            ['wrld_world', 'missing', 'usr_friend']
        );

        expect(collections).toMatchObject({
            favoriteFriendIds: ['usr_friend'],
            favoriteWorldIds: ['wrld_world'],
            favoriteAvatarIds: ['avtr_avatar'],
            groupedFavoriteFriendIdsByGroupKey: {
                'friend:group_0': ['usr_friend']
            },
            favoritesSortOrder: ['wrld_world', 'usr_friend', 'avtr_avatar']
        });
        expect(collections.remoteFavoritesByObjectId.usr_friend).toMatchObject({
            id: 'fvrt_friend'
        });
    });
});
