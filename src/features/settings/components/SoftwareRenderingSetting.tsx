import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { commands } from '@/platform/tauri/bindings';
import { restartApplication } from '@/services/shellIntegrationService';
import { toast } from '@/services/toastService';
import { useCriticalTaskStore } from '@/state/criticalTaskStore';
import { markRestartPending } from '@/state/restartPendingStore';
import { Switch } from '@/ui/shadcn/switch';

import { Field } from './SettingsField';

/** Windows only: WebView2 `--disable-gpu`, read once at startup. */
export function SoftwareRenderingSetting() {
    const { t } = useTranslation();
    const [enabled, setEnabled] = useState<boolean | null | undefined>(
        undefined
    );
    const [busy, setBusy] = useState(false);
    const [failed, setFailed] = useState(false);
    const critical = useCriticalTaskStore(
        (state) => state.activeTasks.length > 0
    );

    useEffect(() => {
        let active = true;
        commands
            .appGetSoftwareRendering()
            .then((result) => {
                if (active) setEnabled(result);
            })
            .catch(() => {
                if (active) setFailed(true);
            });
        return () => {
            active = false;
        };
    }, []);

    async function change(value: boolean) {
        setBusy(true);
        setFailed(false);
        try {
            setEnabled(await commands.appSetSoftwareRendering(value));
            markRestartPending();
            toast.add({
                title: t('software_rendering.saved'),
                actionProps: {
                    children: t('software_rendering.restart_now'),
                    onClick: () => {
                        void restartApplication();
                    }
                }
            });
        } catch {
            setFailed(true);
        } finally {
            setBusy(false);
        }
    }

    if (enabled === null) return null;
    return (
        <Field
            settingId="system.window.software-rendering"
            label={t('software_rendering.title')}
            description={t('software_rendering.description')}
            error={failed ? t('software_rendering.failed') : undefined}
        >
            <Switch
                checked={enabled === true}
                disabled={busy || critical || enabled === undefined}
                onCheckedChange={(value) => {
                    void change(value);
                }}
            />
        </Field>
    );
}
