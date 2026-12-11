import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
    launchDetails: vi.fn(),
    resolveVrcLaunchUrl: vi.fn(),
    joinInstanceWithFallback: vi.fn(),
    sendSelfInviteToInstance: vi.fn(),
    checkLaunchProfile: vi.fn(),
    startGame: vi.fn(),
    getConfigString: vi.fn(),
    confirm: vi.fn()
}));

vi.mock('@/services/toastService', () => ({
    toast: { add: vi.fn() }
}));

vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appCheckGameLaunchProfile: mocks.checkLaunchProfile,
        appStartGame: mocks.startGame,
        appVrchatInstanceLaunchDetails: mocks.launchDetails,
        appVrchatInstanceLaunchUrl: mocks.resolveVrcLaunchUrl
    }
}));

vi.mock('@/state/modalStore', () => ({
    useModalStore: { getState: () => ({ confirm: mocks.confirm }) }
}));

vi.mock('@/repositories/configRepository', () => ({
    default: { getString: mocks.getConfigString }
}));

vi.mock('@/services/hostCapabilityService', () => ({
    requireHostCapabilitySupported: vi.fn()
}));

vi.mock('@/services/i18nService', () => ({
    default: {
        t: (key: string) => key
    }
}));

vi.mock('@/services/instanceActionService', () => ({
    joinInstanceWithFallback: mocks.joinInstanceWithFallback,
    sendSelfInviteToInstance: mocks.sendSelfInviteToInstance
}));

import {
    attachRunningVrchat,
    launchVrchat,
    resolveLaunchDialogDetails,
    selfInviteToInstance
} from './launchService';

const WORLD_ID = 'wrld_12345678-1234-1234-1234-1234567890ab';
const INSTANCE_ID = '12345~hidden(usr_owner)~region(jp)';
const LOCATION = `${WORLD_ID}:${INSTANCE_ID}`;

describe('launchService', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        mocks.joinInstanceWithFallback.mockResolvedValue({ status: 'opened' });
        mocks.resolveVrcLaunchUrl.mockResolvedValue(
            `vrchat://launch?id=${LOCATION}`
        );
    });

    it('uses the canonical instance location when attaching from a web launch URL', async () => {
        const launchUrl = `https://vrchat.com/home/launch?worldId=${WORLD_ID}&instanceId=${encodeURIComponent(INSTANCE_ID)}&shortName=freshTok`;

        await attachRunningVrchat(launchUrl);

        expect(mocks.joinInstanceWithFallback).toHaveBeenCalledWith(
            LOCATION,
            'freshTok'
        );
    });

    it('uses the canonical instance location when self-inviting from a vrchat launch URL', async () => {
        const launchUrl = `vrchat://launch?id=${encodeURIComponent(LOCATION)}&shortName=freshTok`;

        await selfInviteToInstance(launchUrl);

        expect(mocks.sendSelfInviteToInstance).toHaveBeenCalledWith(
            LOCATION,
            'freshTok'
        );
    });

    it('takes launch details from Rust and parses the tag for the labels', async () => {
        // Lookups and links are tested in Rust (instance_launch/tests.rs).
        mocks.launchDetails.mockResolvedValue({
            tag: LOCATION,
            location: LOCATION,
            url: 'https://vrchat.com/home/launch',
            vrcUrl: `vrchat://launch?id=${LOCATION}&shortName=tok`,
            shortName: 'tok',
            launchToken: 'tok',
            shortUrl: 'https://vrch.at/tok'
        });

        const details = await resolveLaunchDialogDetails(
            ` ${LOCATION} `,
            '',
            'tok'
        );

        expect(mocks.launchDetails).toHaveBeenCalledWith(LOCATION, '', 'tok');
        expect(details).toMatchObject({
            location: LOCATION,
            shortUrl: 'https://vrch.at/tok',
            worldName: ''
        });
        expect(details.parsed).toMatchObject({
            worldId: WORLD_ID,
            accessType: 'friends+',
            shortName: 'tok'
        });
    });
});

describe('launchVrchat profile guard', () => {
    function configure(launchArguments: string) {
        mocks.getConfigString.mockImplementation(async (key: string) =>
            key === 'launchArguments' ? launchArguments : ''
        );
    }

    beforeEach(() => {
        vi.clearAllMocks();
        mocks.resolveVrcLaunchUrl.mockResolvedValue(
            `vrchat://launch?id=${LOCATION}`
        );
        mocks.checkLaunchProfile.mockResolvedValue({ status: 'available' });
        mocks.startGame.mockResolvedValue(true);
        configure('');
    });

    it('replaces the configured profile with the chosen one', async () => {
        configure('--fps=90 "--profile=0"');

        await expect(
            launchVrchat(LOCATION, '', true, { profile: 2 })
        ).resolves.toBe(true);

        const expected = `vrchat://launch?id=${LOCATION} --fps=90 --profile=2 --no-vr`;
        expect(mocks.checkLaunchProfile).toHaveBeenCalledWith(expected);
        expect(mocks.startGame).toHaveBeenCalledWith(expected);
    });

    it('keeps the configured arguments when no profile is chosen', async () => {
        configure('--profile=1');

        await launchVrchat(LOCATION);

        expect(mocks.startGame).toHaveBeenCalledWith(
            `vrchat://launch?id=${LOCATION} --profile=1`
        );
    });

    it('refuses to start a profile that is already running', async () => {
        mocks.checkLaunchProfile.mockResolvedValue({
            status: 'alreadyRunning',
            profile: 1
        });
        const beforeLaunch = vi.fn();

        await expect(
            launchVrchat(LOCATION, '', false, { profile: 1, beforeLaunch })
        ).rejects.toThrow('dialog.launch.profile.already_running');

        expect(beforeLaunch).not.toHaveBeenCalled();
        expect(mocks.startGame).not.toHaveBeenCalled();
    });

    it('asks before launching when running profiles cannot be read', async () => {
        mocks.checkLaunchProfile.mockResolvedValue({ status: 'unknown' });
        mocks.confirm.mockResolvedValue({ ok: false });

        await expect(launchVrchat(LOCATION)).resolves.toBe(false);
        expect(mocks.startGame).not.toHaveBeenCalled();

        mocks.confirm.mockResolvedValue({ ok: true });
        await expect(launchVrchat(LOCATION)).resolves.toBe(true);
        expect(mocks.startGame).toHaveBeenCalledTimes(1);
    });

    it('does not start the game when the pre-launch step fails', async () => {
        const beforeLaunch = vi
            .fn()
            .mockRejectedValue(new Error('avatar switch timed out'));

        await expect(
            launchVrchat(LOCATION, '', false, { beforeLaunch })
        ).rejects.toThrow('avatar switch timed out');

        expect(mocks.startGame).not.toHaveBeenCalled();
    });
});
