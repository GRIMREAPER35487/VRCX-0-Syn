// The side panel's virtual list (useVirtualSidebarRows as FriendsSidebar
// uses it): collapsible sections with counts, a favorite group label,
// placeholder friend rows, and below it the other row kinds (message,
// skeletons, the groups sidebar's labels, instance history's label).
// `?page=sidebar-list`.
import { useMemo, useState } from 'react';

import { ListSectionHeader } from '@/components/layout/ListSectionHeader';
import { handleSidebarRowArrowNavigation } from '@/components/sidebar/sidebarRowArrowNavigation';
import { useVirtualSidebarRows } from '@/components/sidebar/useVirtualSidebarRows';
import { Button } from '@/ui/shadcn/button';
import { Skeleton } from '@/ui/shadcn/skeleton';

export const SIDEBAR_LIST_PAGES = ['sidebar-list'];

const NAMES = ['Ayla', 'Black Cat', 'Mochi', 'Rin', 'Kestrel', 'Juniper'];

export type SpecimenRow =
    | {
          key: string;
          type: 'section';
          id: string;
          title: string;
          count: number;
          open: boolean;
      }
    | { key: string; type: 'favorite'; label: string; count: number }
    | { key: string; type: 'friend'; name: string }
    | { key: string; type: 'footer' };

export const SECTIONS: [string, string, number][] = [
    ['online', 'Online', 3],
    ['active', 'Active', 2],
    ['favorites', 'Favorites', 2],
    ['offline', 'Offline', 40]
];

export function buildRows(open: Record<string, boolean>): SpecimenRow[] {
    const rows: SpecimenRow[] = [];
    let n = 0;
    for (const [id, title, count] of SECTIONS) {
        rows.push({
            key: `section:${id}`,
            type: 'section',
            id,
            title,
            count,
            open: open[id]
        });
        if (!open[id]) {
            n += count;
            continue;
        }
        if (id === 'favorites') {
            rows.push({
                key: 'fav:group-1',
                type: 'favorite',
                label: 'Group 1',
                count
            });
        }
        for (let i = 0; i < count; i += 1, n += 1) {
            rows.push({
                key: `friend:${id}:${i}`,
                type: 'friend',
                name: NAMES[n % NAMES.length]
            });
        }
    }
    rows.push({ key: 'footer', type: 'footer' });
    return rows;
}

function estimate(row: SpecimenRow, index: number) {
    switch (row.type) {
        case 'section':
            return index === 0 ? 28 : 36;
        case 'favorite':
            return 24;
        case 'footer':
            return 16;
        default:
            return 28;
    }
}

function LinkRow({ label }: { label: string }) {
    return (
        <Button
            type="button"
            variant="ghost"
            size="sm"
            className="w-full justify-start"
        >
            <span className="min-w-0 flex-1 truncate text-left">{label}</span>
        </Button>
    );
}

function SidebarRows() {
    const [open, setOpen] = useState<Record<string, boolean>>({
        online: true,
        active: false,
        favorites: true,
        offline: true
    });
    const rows = useMemo(() => buildRows(open), [open]);
    const { getRowRef, viewportRef, virtualItems, totalSize } =
        useVirtualSidebarRows(rows, estimate);
    return (
        <div
            ref={viewportRef}
            role="presentation"
            className="relative h-full overflow-auto overflow-x-hidden"
            onKeyDown={handleSidebarRowArrowNavigation}
        >
            <div className="px-1.5 pt-1 pb-2.5">
                <div
                    className="relative w-full"
                    style={{ height: `${totalSize}px` }}
                >
                    {virtualItems.map((item) => (
                        <div
                            key={String(item.key)}
                            ref={getRowRef(item.key)}
                            data-sidebar-row=""
                            className="absolute top-0 left-0 w-full"
                            style={{ transform: `translateY(${item.start}px)` }}
                        >
                            {item.row.type === 'section' ? (
                                <ListSectionHeader
                                    id={item.row.id}
                                    title={item.row.title}
                                    count={item.row.count}
                                    open={item.row.open}
                                    isFirst={item.index === 0}
                                    onToggle={(id) =>
                                        setOpen((o) => ({ ...o, [id]: !o[id] }))
                                    }
                                />
                            ) : item.row.type === 'favorite' ? (
                                <div className="text-muted-foreground flex w-full items-center px-1.5 py-1 text-left text-xs">
                                    {item.row.label} - {item.row.count}
                                </div>
                            ) : item.row.type === 'friend' ? (
                                <LinkRow label={item.row.name} />
                            ) : (
                                <div className="h-4" />
                            )}
                        </div>
                    ))}
                </div>
            </div>
        </div>
    );
}

export function SidebarListSpecimens() {
    return (
        <div className="flex gap-6">
            <div className="bg-sidebar h-[440px] w-[240px] overflow-hidden rounded-lg border">
                <SidebarRows />
            </div>
            <div className="flex w-[240px] flex-col gap-2 rounded-lg border px-1.5 pt-1 pb-2.5">
                <div className="text-muted-foreground rounded-md border border-dashed p-3 text-xs">
                    No friends match the filter.
                </div>
                <div className="flex items-center gap-2 rounded-md px-1.5 py-1.5">
                    <Skeleton className="size-10 shrink-0 rounded-full" />
                    <div className="min-w-0 flex-1">
                        <Skeleton className="h-3.5 w-3/5" />
                        <Skeleton className="mt-2 h-3 w-4/5" />
                    </div>
                </div>
                <div className="flex items-center gap-2 rounded-md px-1.5 py-1.5">
                    <Skeleton className="size-10 shrink-0 rounded-[10px]" />
                    <div className="min-w-0 flex-1">
                        <Skeleton className="h-3.5 w-2/3" />
                        <Skeleton className="mt-2 h-3 w-4/5" />
                    </div>
                </div>
                <div className="h-[34px]">
                    <div className="text-muted-foreground flex h-full items-end px-2 pb-1 text-xs font-semibold uppercase">
                        Joined
                    </div>
                </div>
                <div className="h-[30px]">
                    <div className="flex h-full items-center justify-between px-2 text-sm font-medium">
                        <span className="truncate">Weekend crew</span>
                        <span className="text-muted-foreground text-xs">4</span>
                    </div>
                </div>
                <LinkRow label="VRChat Japan - 0" />
                <div className="text-muted-foreground px-2 pt-2 pb-1 text-[11px] font-semibold tracking-wide uppercase">
                    December 4
                </div>
            </div>
        </div>
    );
}
