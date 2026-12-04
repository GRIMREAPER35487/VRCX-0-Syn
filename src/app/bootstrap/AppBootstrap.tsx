import { useEffect } from 'react';

import { startAppIdleTracking } from '@/services/appIdleService';
import {
    startI18nLanguageSync,
    startReactRuntimeServices,
    startThemeModeSync
} from '@/services/runtimeBootstrapService';

export function AppBootstrap(): null {
    useEffect(() => startReactRuntimeServices(), []);
    useEffect(() => startI18nLanguageSync(), []);
    useEffect(() => startThemeModeSync(), []);
    useEffect(() => startAppIdleTracking(), []);
    return null;
}
