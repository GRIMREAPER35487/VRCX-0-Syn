import { describe, expect, it } from 'vitest';

import {
    VRCX_OPEN_RELAY_ORIGIN,
    vrcxAvatarDeepLink,
    vrcxInstanceDeepLink,
    vrcxWorldDeepLink
} from './vrcxDeepLinks';

const UUID = '12345678-1234-1234-1234-1234567890ab';

describe('vrcxDeepLinks', () => {
    it('builds instance links and rejects invalid ones', () => {
        // Parsing these links is tested in Rust (core/src/direct_access).
        const input = {
            worldId: `wrld_${UUID}`,
            instanceId: '12345~region(jp)',
            shortName: 'token+with/symbols=',
            launchToken: 'secure/token+value='
        };
        expect(vrcxInstanceDeepLink(input)).toBe(
            `${VRCX_OPEN_RELAY_ORIGIN}/instance/wrld_${UUID}?instanceId=12345%7Eregion%28jp%29&shortName=token%2Bwith%2Fsymbols%3D&launchToken=secure%2Ftoken%2Bvalue%3D`
        );
        expect(
            vrcxInstanceDeepLink({
                worldId: 'wrld_invalid',
                instanceId: '123',
                shortName: ''
            })
        ).toBe('');
    });

    it('builds canonical world and avatar relay links', () => {
        expect(vrcxWorldDeepLink(`wrld_${UUID}`)).toBe(
            `${VRCX_OPEN_RELAY_ORIGIN}/world/wrld_${UUID}`
        );
        expect(vrcxAvatarDeepLink(`avtr_${UUID}`)).toBe(
            `${VRCX_OPEN_RELAY_ORIGIN}/avatar/avtr_${UUID}`
        );
    });

    it('normalizes surrounding whitespace and rejects invalid ids', () => {
        expect(vrcxWorldDeepLink(` wrld_${UUID} `)).toBe(
            `${VRCX_OPEN_RELAY_ORIGIN}/world/wrld_${UUID}`
        );
        expect(vrcxWorldDeepLink(`avtr_${UUID}`)).toBe('');
        expect(vrcxAvatarDeepLink('avtr_invalid')).toBe('');
    });
});
