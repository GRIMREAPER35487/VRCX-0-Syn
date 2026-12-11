import { beforeEach, describe, expect, it, vi } from 'vitest';

import { useLaunchStore } from '@/state/launchStore';

const mocks = vi.hoisted(() => ({
    appDirectAccessResolve: vi.fn(),
    openAvatarDialog: vi.fn(),
    openGroupDialog: vi.fn(),
    openInstanceInGame: vi.fn(),
    openUserDialog: vi.fn(),
    openWorldDialog: vi.fn()
}));

vi.mock('@/platform/tauri/bindings', () => ({
    commands: { appDirectAccessResolve: mocks.appDirectAccessResolve }
}));

vi.mock('@/repositories/vrchatInstanceRepository', () => ({
    default: {
        getInstanceShortName: vi.fn()
    }
}));

vi.mock('@/services/dialogService', () => ({
    openAvatarDialog: mocks.openAvatarDialog,
    openGroupDialog: mocks.openGroupDialog,
    openUserDialog: mocks.openUserDialog,
    openWorldDialog: mocks.openWorldDialog
}));

vi.mock('@/services/instanceActionService', () => ({
    openInstanceInGame: mocks.openInstanceInGame
}));

import {
    directAccessParse,
    tryOpenLaunchLocation
} from './directAccessService';

// Parsing and lookups are tested in Rust (core/src/direct_access/tests.rs).

const WORLD_ID = 'wrld_12345678-1234-1234-1234-1234567890ab';
const INSTANCE_ID = '12345~hidden(usr_owner)';
const LOCATION = `${WORLD_ID}:${INSTANCE_ID}`;

describe('directAccessService', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        useLaunchStore.getState().closeLaunchDialog();
    });

    it('normalizes launch URLs before trying to open the instance', async () => {
        mocks.openInstanceInGame.mockResolvedValue(true);
        const launchUrl = `https://vrchat.com/home/launch?worldId=${WORLD_ID}&instanceId=${encodeURIComponent(INSTANCE_ID)}&shortName=freshTok`;

        await expect(
            tryOpenLaunchLocation(launchUrl, 'freshTok')
        ).resolves.toBe(true);

        expect(mocks.openInstanceInGame).toHaveBeenCalledWith(
            LOCATION,
            'freshTok'
        );
    });

    it('detects without lookups or side effects', async () => {
        mocks.appDirectAccessResolve.mockResolvedValue({
            detected: true,
            target: { kind: 'instanceShortName', shortName: 'AbCd1234' }
        });
        await expect(
            directAccessParse(' https://vrch.at/AbCd1234 ', 'detect')
        ).resolves.toBe(true);
        expect(mocks.appDirectAccessResolve).toHaveBeenCalledWith(
            'https://vrch.at/AbCd1234',
            false
        );
        expect(mocks.openWorldDialog).not.toHaveBeenCalled();
        await expect(directAccessParse('   ')).resolves.toBe(false);
        expect(mocks.appDirectAccessResolve).toHaveBeenCalledTimes(1);
    });

    it('opens the world before the launch dialog', async () => {
        mocks.openWorldDialog.mockImplementationOnce(() => {
            expect(useLaunchStore.getState().launchDialog.open).toBe(false);
        });
        mocks.appDirectAccessResolve.mockResolvedValue({
            detected: true,
            target: {
                kind: 'world',
                worldId: WORLD_ID,
                title: '',
                launch: {
                    location: LOCATION,
                    shortName: 'freshTok',
                    launchToken: 'secureToken'
                }
            }
        });
        await expect(directAccessParse(LOCATION)).resolves.toBe(true);
        expect(mocks.appDirectAccessResolve).toHaveBeenCalledWith(
            LOCATION,
            true
        );
        expect(mocks.openWorldDialog).toHaveBeenCalledWith({
            worldId: WORLD_ID,
            title: undefined
        });
        expect(useLaunchStore.getState().launchDialog).toMatchObject({
            open: true,
            tag: LOCATION,
            shortName: 'freshTok',
            launchToken: 'secureToken'
        });
        expect(mocks.openInstanceInGame).not.toHaveBeenCalled();
    });

    it('opens user, avatar and group dialogs', async () => {
        const group = { id: 'grp_x', name: 'Group' };
        for (const target of [
            { kind: 'user', userId: 'usr_x' },
            { kind: 'avatar', avatarId: 'avtr_x' },
            { kind: 'group', groupId: 'grp_x', title: 'Group', seed: group }
        ]) {
            mocks.appDirectAccessResolve.mockResolvedValueOnce({
                detected: true,
                target
            });
            await expect(directAccessParse('x')).resolves.toBe(true);
        }
        expect(mocks.openUserDialog).toHaveBeenCalledWith({ userId: 'usr_x' });
        expect(mocks.openAvatarDialog).toHaveBeenCalledWith({
            avatarId: 'avtr_x'
        });
        expect(mocks.openGroupDialog).toHaveBeenCalledWith({
            groupId: 'grp_x',
            title: 'Group',
            seedData: group
        });
    });

    it('reports unresolved lookups and lookup failures', async () => {
        mocks.appDirectAccessResolve.mockResolvedValueOnce({
            detected: true,
            target: { kind: 'groupShortCode', shortCode: 'VRCX.1234' }
        });
        await expect(directAccessParse('VRCX.1234')).resolves.toBe(false);
        mocks.appDirectAccessResolve.mockResolvedValueOnce({
            detected: false,
            target: null
        });
        await expect(directAccessParse('hello')).resolves.toBe(false);
        mocks.appDirectAccessResolve.mockRejectedValueOnce(
            new Error('lookup failed')
        );
        await expect(
            directAccessParse('https://vrch.at/AbCd1234')
        ).rejects.toThrow('lookup failed');
        expect(mocks.openWorldDialog).not.toHaveBeenCalled();
        expect(useLaunchStore.getState().launchDialog.open).toBe(false);
    });
});
