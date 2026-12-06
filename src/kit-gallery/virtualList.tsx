// VirtualHistoryList as the friend log uses it: a header strip, 200
// striped rows, the footer after them, the "3 new" pill; and the empty
// state. `?page=virtual-list`.
import '@/services/i18nService';
import { useTranslation } from 'react-i18next';

import { VirtualHistoryList } from '@/components/data-table/VirtualHistoryList';

export const VIRTUAL_LIST_PAGES = ['virtual-list'];

const TYPES = ['Friend', 'Unfriend', 'Display name', 'Trust level'];
const NAMES = ['Ayla', 'Black Cat', 'Mochi', 'Rin', 'Kestrel'];
const GRID = { gridTemplateColumns: '140px 110px minmax(0, 1fr)' };

export const VIRTUAL_ROWS = Array.from({ length: 200 }, (_, i) => ({
    key: `row-${i}`,
    date: `2026-12-${String(5 - Math.floor(i / 48)).padStart(2, '0')} ${String(23 - (Math.floor(i / 2) % 24)).padStart(2, '0')}:${String((i * 7) % 60).padStart(2, '0')}`,
    type: TYPES[i % TYPES.length],
    name: NAMES[i % NAMES.length]
}));

function Header() {
    return (
        <div
            className="grid h-8 items-center text-xs font-medium text-[var(--vrcx-0-table-header-foreground)]"
            style={GRID}
        >
            {['Date', 'Type', 'User'].map((label) => (
                <div key={label} className="truncate px-3">
                    {label}
                </div>
            ))}
        </div>
    );
}

export function VirtualListSpecimens() {
    const { t } = useTranslation();
    const footer = (
        <span>
            {VIRTUAL_ROWS.length} {t('view.friend_log.rows')} ·{' '}
            {t('common.no_more')}
        </span>
    );
    return (
        <div className="is-striped-table flex w-[480px] flex-col gap-6">
            <div className="flex h-[360px] flex-col overflow-hidden rounded-lg border">
                <VirtualHistoryList
                    rows={VIRTUAL_ROWS}
                    estimatedRowHeight={40}
                    resetKey="all"
                    minWidth={0}
                    header={<Header />}
                    renderRow={(row) => (
                        <div
                            data-vrcx-0-list-row=""
                            className="grid h-10 items-center border-b border-[var(--vrcx-0-table-divider)] text-sm hover:bg-[var(--vrcx-0-table-row-hover-surface)]"
                            style={GRID}
                        >
                            <div className="truncate px-3">{row.date}</div>
                            <div className="truncate px-3">{row.type}</div>
                            <div className="truncate px-3">{row.name}</div>
                        </div>
                    )}
                    footer={footer}
                    hasMore={false}
                    loadingOlder={false}
                    onLoadOlder={() => {}}
                    hasUnloadedLatest
                    onReloadLatest={() => {}}
                    latestLabel={t('view.friend_log.latest')}
                    newCount={3}
                />
            </div>
            <div className="flex h-[140px] flex-col overflow-hidden rounded-lg border">
                <VirtualHistoryList
                    rows={[]}
                    estimatedRowHeight={40}
                    resetKey="none"
                    minWidth={0}
                    header={<Header />}
                    renderRow={() => null}
                    footer={null}
                    emptyState={<span>No entries match the filters.</span>}
                    hasMore={false}
                    loadingOlder={false}
                    onLoadOlder={() => {}}
                    latestLabel={t('view.friend_log.latest')}
                />
            </div>
        </div>
    );
}
