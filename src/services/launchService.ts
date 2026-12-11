import {
    commands,
    type InstanceLaunchDetails
} from '@/platform/tauri/bindings';
import configRepository from '@/repositories/configRepository';
import { requireHostCapabilitySupported } from '@/services/hostCapabilityService';
import i18n from '@/services/i18nService';
import {
    joinInstanceWithFallback,
    sendSelfInviteToInstance
} from '@/services/instanceActionService';
import { toast } from '@/services/toastService';
import { parseLocation } from '@/shared/utils/location';
import { normalizeString } from '@/shared/utils/string';
import { useModalStore } from '@/state/modalStore';

export type LaunchDialogDetails = InstanceLaunchDetails & {
    worldName: string;
    parsed: ReturnType<typeof parseLocation>;
};

function resolveLaunchLocation(location: string): string {
    const parsed = parseLocation(location);
    if (!parsed.worldId) {
        return normalizeString(location);
    }
    if (parsed.instanceId) {
        return `${parsed.worldId}:${parsed.instanceId}`;
    }
    return parsed.worldId;
}

/**
 * Links, short name and launch token come from Rust
 * (`app__vrchat_instance_launch_details`, one short-name lookup at most);
 * the parsed location is for the dialog's labels.
 */
export async function resolveLaunchDialogDetails(
    tag: string,
    shortName: string = '',
    launchToken: string = ''
): Promise<LaunchDialogDetails> {
    const details = await commands.appVrchatInstanceLaunchDetails(
        normalizeString(tag),
        normalizeString(shortName),
        normalizeString(launchToken)
    );
    return {
        ...details,
        worldName: '',
        parsed: {
            ...parseLocation(details.tag),
            shortName: details.shortName
        }
    };
}

export async function attachRunningVrchat(
    location: string,
    shortName: string = ''
): Promise<void> {
    const parsed = parseLocation(location);
    const launchLocation = resolveLaunchLocation(location);
    const launchShortName = normalizeString(shortName || parsed.shortName);
    const outcome = await joinInstanceWithFallback(
        launchLocation,
        launchShortName
    );
    if (outcome.status === 'opened') {
        return;
    }
    if (outcome.status === 'selfInvited') {
        toast.add({
            type: 'warning',
            title: i18n.t(
                'common.error.failed_open_instance_in_vrchat_falling_back_to_self_invite'
            )
        });
        toast.add({
            type: 'success',
            title: i18n.t('message.invite.self_sent')
        });
        return;
    }
    throw new Error(outcome.reason);
}

export async function selfInviteToInstance(
    location: string,
    shortName: string = ''
): Promise<void> {
    const parsed = parseLocation(location);
    if (!parsed.worldId || !parsed.instanceId) {
        throw new Error(
            'Cannot self invite: location is not a concrete instance.'
        );
    }
    const launchLocation = resolveLaunchLocation(location);
    const launchShortName = normalizeString(shortName || parsed.shortName);
    await sendSelfInviteToInstance(launchLocation, launchShortName);
}

function withoutProfileArgument(launchArguments: string): string {
    return launchArguments
        .split(/\s+/)
        .filter(
            (argument) => !argument.replace(/^"/, '').startsWith('--profile=')
        )
        .join(' ');
}

async function confirmLaunchProfile(argumentString: string) {
    const check = await commands.appCheckGameLaunchProfile(argumentString);
    if (check.status === 'alreadyRunning') {
        throw new Error(
            i18n.t('dialog.launch.profile.already_running', {
                profile: check.profile
            })
        );
    }
    if (check.status === 'available') {
        return true;
    }
    const result = await useModalStore.getState().confirm({
        title: i18n.t('host.launch_dialog.modal.launch_vrchat'),
        description: i18n.t(
            'host.launch_dialog.modal.vrchat_is_already_running_continue_launching_this_instance'
        ),
        confirmText: i18n.t('host.launch_dialog.modal.launch'),
        cancelText: i18n.t('common.actions.cancel')
    });
    return result.ok;
}

export async function launchVrchat(
    location: string,
    shortName: string = '',
    desktopMode: boolean = false,
    {
        profile = null,
        beforeLaunch
    }: {
        profile?: number | null;
        beforeLaunch?: () => Promise<void>;
    } = {}
): Promise<boolean> {
    requireHostCapabilitySupported('gameLaunch');
    const launchLocation = normalizeString(location);
    const launchShortName = normalizeString(shortName);
    const launchUrl = await commands.appVrchatInstanceLaunchUrl(
        launchLocation,
        launchShortName
    );
    const args = [launchUrl];
    const configuredArguments = normalizeString(
        await configRepository.getString('launchArguments', '')
    );
    const launchArguments =
        profile === null
            ? configuredArguments
            : withoutProfileArgument(configuredArguments);
    const launchPathOverride = normalizeString(
        await configRepository.getString('vrcLaunchPathOverride', '')
    );

    if (launchArguments) {
        args.push(launchArguments);
    }
    if (profile !== null) {
        args.push(`--profile=${profile}`);
    }
    if (desktopMode) {
        args.push('--no-vr');
    }

    const argumentString = args.join(' ');
    if (!(await confirmLaunchProfile(argumentString))) {
        return false;
    }
    await beforeLaunch?.();
    const launched = launchPathOverride
        ? await commands.appStartGameFromPath(
              launchPathOverride,
              argumentString
          )
        : await commands.appStartGame(argumentString);
    if (!launched) {
        throw new Error(
            launchPathOverride
                ? 'Failed to launch VRChat from the configured custom path.'
                : 'Failed to find VRChat. Configure a custom launch path in launch options.'
        );
    }
    toast.add({
        type: 'success',
        title: i18n.t('common.label.vrchat_launched')
    });
    return true;
}
