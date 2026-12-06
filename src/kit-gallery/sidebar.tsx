// The app's navigation sidebar, built from the same sidebar parts and
// classes as AppSidebar / AppNavMenuSections / AppNavMenuEntryItems, with a
// fixed menu: `?page=sidebar` shows it expanded and collapsed side by side.
// The native gallery draws the same layout.
import type { LucideIcon } from 'lucide-react';
import {
    ActivityIcon,
    BellIcon,
    ChevronRightIcon,
    ContactRoundIcon,
    FootprintsIcon,
    Gamepad2Icon,
    HistoryIcon,
    LogsIcon,
    MapPinIcon,
    MapPinnedIcon,
    PanelLeftIcon,
    PersonStandingIcon,
    RssIcon,
    SearchIcon,
    SettingsIcon,
    ShieldUserIcon,
    StarIcon,
    TextSearchIcon,
    UserRoundCheckIcon,
    UserStarIcon,
    UsersRoundIcon,
    WaypointsIcon,
    WrenchIcon
} from 'lucide-react';
import type { CSSProperties } from 'react';

import { navMenuLucideClassName } from '@/components/layout/app-nav-menu/AppNavMenuIcons';
import { cn } from '@/lib/utils';
import {
    Sidebar,
    SidebarContent,
    SidebarFooter,
    SidebarGroup,
    SidebarGroupContent,
    SidebarMenu,
    SidebarMenuButton,
    SidebarMenuItem,
    SidebarMenuSub,
    SidebarMenuSubButton,
    SidebarMenuSubItem,
    SidebarProvider
} from '@/ui/shadcn/sidebar';

type Entry = {
    label: string;
    icon: LucideIcon;
    active?: boolean;
    notified?: boolean;
    children?: Entry[];
    open?: boolean;
};

const MENU: Entry[] = [
    { label: 'Feed', icon: RssIcon },
    { label: 'Friend Locations', icon: MapPinIcon },
    { label: 'Game Log', icon: HistoryIcon },
    { label: 'Instance History', icon: TextSearchIcon },
    { label: 'Current Players', icon: Gamepad2Icon },
    { label: 'Search', icon: SearchIcon },
    { label: 'View history', icon: FootprintsIcon },
    {
        label: 'Favorites',
        icon: StarIcon,
        open: true,
        children: [
            { label: 'Favorite Friends', icon: UserStarIcon },
            { label: 'Saved Groups', icon: UsersRoundIcon },
            { label: 'Favorite Worlds', icon: MapPinnedIcon, active: true },
            { label: 'Favorite Avatars', icon: PersonStandingIcon }
        ]
    },
    {
        label: 'Social',
        icon: ContactRoundIcon,
        children: [
            { label: 'Friend History', icon: LogsIcon },
            { label: 'Friends', icon: UserRoundCheckIcon },
            { label: 'Moderation', icon: ShieldUserIcon }
        ]
    },
    { label: 'Notifications', icon: BellIcon, notified: true },
    { label: 'My Avatars', icon: PersonStandingIcon },
    { label: 'Activity', icon: ActivityIcon },
    { label: 'Mutual Friend Graph', icon: WaypointsIcon },
    { label: 'Tools', icon: WrenchIcon }
];

function NavIcon({ entry }: { entry: Entry }) {
    const Icon = entry.icon;
    return (
        <span className="relative inline-flex size-4 shrink-0 items-center justify-center">
            <Icon />
            {entry.notified ? (
                <span
                    className="bg-destructive absolute -top-0.5 -right-0.5 size-1.5 rounded-full"
                    aria-hidden="true"
                />
            ) : null}
        </span>
    );
}

function MenuEntry({ entry }: { entry: Entry }) {
    const children = entry.children;
    if (!children) {
        return (
            <SidebarMenuItem>
                <SidebarMenuButton
                    isActive={Boolean(entry.active)}
                    className={navMenuLucideClassName}
                >
                    <NavIcon entry={entry} />
                    <span>{entry.label}</span>
                </SidebarMenuButton>
            </SidebarMenuItem>
        );
    }
    const active = children.some((child) => child.active);
    return (
        <SidebarMenuItem>
            <SidebarMenuButton
                isActive={active}
                className={navMenuLucideClassName}
            >
                <NavIcon entry={entry} />
                <span>{entry.label}</span>
                <ChevronRightIcon
                    className={cn(
                        'ml-auto transition-transform',
                        entry.open && 'rotate-90'
                    )}
                />
            </SidebarMenuButton>
            {entry.open ? (
                <SidebarMenuSub>
                    {children.map((child) => (
                        <SidebarMenuSubItem key={child.label}>
                            <SidebarMenuSubButton
                                isActive={Boolean(child.active)}
                                className={navMenuLucideClassName}
                            >
                                <NavIcon entry={child} />
                                <span>{child.label}</span>
                            </SidebarMenuSubButton>
                        </SidebarMenuSubItem>
                    ))}
                </SidebarMenuSub>
            ) : null}
        </SidebarMenuItem>
    );
}

function NavSidebar({ open }: { open: boolean }) {
    return (
        <SidebarProvider
            open={open}
            className="vrcx-0-sidebar-layout relative overflow-hidden"
            style={
                {
                    '--sidebar-width': '240px',
                    width: open ? 240 : 48,
                    height: 760,
                    minHeight: 0,
                    flex: 'none'
                } as CSSProperties
            }
            instantSidebarTransition
        >
            <Sidebar
                side="left"
                variant="sidebar"
                collapsible="icon"
                className="absolute h-auto"
            >
                <SidebarContent className="text-sidebar-foreground/65 pt-2">
                    <SidebarGroup>
                        <SidebarGroupContent>
                            <SidebarMenu>
                                {MENU.map((entry) => (
                                    <MenuEntry
                                        key={entry.label}
                                        entry={entry}
                                    />
                                ))}
                            </SidebarMenu>
                        </SidebarGroupContent>
                    </SidebarGroup>
                </SidebarContent>
                <SidebarFooter className="text-sidebar-foreground/65 px-2 py-3">
                    <SidebarMenu>
                        <SidebarMenuItem>
                            <SidebarMenuButton
                                className={navMenuLucideClassName}
                            >
                                <span className="relative inline-flex size-4 items-center justify-center">
                                    <SettingsIcon />
                                </span>
                                <span>Settings</span>
                            </SidebarMenuButton>
                        </SidebarMenuItem>
                        <SidebarMenuItem>
                            <SidebarMenuButton
                                className={navMenuLucideClassName}
                            >
                                <PanelLeftIcon />
                                <span>
                                    {open
                                        ? 'Collapse Navigation'
                                        : 'Expand Navigation'}
                                </span>
                            </SidebarMenuButton>
                        </SidebarMenuItem>
                    </SidebarMenu>
                </SidebarFooter>
            </Sidebar>
        </SidebarProvider>
    );
}

export function SidebarSpecimens() {
    return (
        <div className="flex items-start gap-6">
            <NavSidebar open />
            <NavSidebar open={false} />
        </div>
    );
}

export const SIDEBAR_PAGES = ['sidebar'];
