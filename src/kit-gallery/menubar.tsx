// The title bar's menubar (AppMenuBar): `?page=menubar` shows the VRCX-0
// menu open, `?page=menubar-help` the Help menu with its group label and
// version shortcut. The native gallery draws the same layouts.
import type { ComponentProps, ReactNode } from 'react';

import { cn } from '@/lib/utils';
import {
    Menubar,
    MenubarContent,
    MenubarGroup,
    MenubarItem,
    MenubarLabel,
    MenubarMenu,
    MenubarSeparator,
    MenubarShortcut,
    MenubarTrigger
} from '@/ui/shadcn/menubar';

function MenuItem({ className, ...props }: ComponentProps<typeof MenubarItem>) {
    return (
        <MenubarItem
            className={cn('min-h-7 min-w-48 text-xs', className)}
            {...props}
        />
    );
}

function MenuGroupLabel({ children }: { children: ReactNode }) {
    return (
        <MenubarLabel className="text-muted-foreground px-2 py-1.5 text-[11px] font-medium uppercase">
            {children}
        </MenubarLabel>
    );
}

function TitleBar({ open }: { open: 'app' | 'help' }) {
    return (
        <div className="vrcx-0-titlebar text-foreground relative flex h-8 w-[560px] shrink-0 items-center select-none">
            <div className="flex h-full min-w-0 flex-1 items-center gap-2 pr-3">
                <div className="h-full shrink-0">
                    <Menubar className="h-full border-0 bg-transparent p-0! shadow-none">
                        <MenubarMenu open={open === 'app'} modal={false}>
                            <MenubarTrigger className="text-muted-foreground hover:text-foreground aria-expanded:text-foreground h-full rounded-none px-3 py-0! text-xs">
                                <span className="vrcx-0-brand">VRCX-0</span>
                            </MenubarTrigger>
                            <MenubarContent align="start">
                                <MenubarGroup>
                                    <MenuItem>Settings</MenuItem>
                                    <MenuItem>Themes</MenuItem>
                                    <MenuItem>Check for Updates</MenuItem>
                                    <MenuItem>Restart VRCX-0</MenuItem>
                                    <MenuItem>
                                        Switch to Background Mode
                                    </MenuItem>
                                </MenubarGroup>
                                <MenubarSeparator />
                                <MenubarGroup>
                                    <MenuItem variant="destructive">
                                        Sign Out
                                    </MenuItem>
                                    <MenuItem variant="destructive">
                                        Quit VRCX-0
                                    </MenuItem>
                                </MenubarGroup>
                            </MenubarContent>
                        </MenubarMenu>
                        <MenubarMenu open={open === 'help'} modal={false}>
                            <MenubarTrigger className="text-muted-foreground hover:text-foreground aria-expanded:text-foreground h-full rounded-none px-2 !py-0 text-xs">
                                <span className="flex min-w-0 items-center gap-1.5">
                                    <span>Help</span>
                                </span>
                            </MenubarTrigger>
                            <MenubarContent align="start">
                                <MenubarGroup>
                                    <MenuItem>Changelog</MenuItem>
                                    <MenuItem>Keyboard Shortcuts</MenuItem>
                                </MenubarGroup>
                                <MenubarSeparator />
                                <MenubarGroup>
                                    <MenuItem>Send Feedback</MenuItem>
                                    <MenuItem>Report Issue on GitHub</MenuItem>
                                </MenubarGroup>
                                <MenubarSeparator />
                                <MenubarGroup>
                                    <MenuGroupLabel>Community</MenuGroupLabel>
                                    <MenuItem>GitHub</MenuItem>
                                    <MenuItem>Discord</MenuItem>
                                </MenubarGroup>
                                <MenubarSeparator />
                                <MenubarGroup>
                                    <MenuItem className="min-w-56">
                                        About VRCX-0
                                        <MenubarShortcut className="font-mono tracking-normal tabular-nums">
                                            v2026.12.05
                                        </MenubarShortcut>
                                    </MenuItem>
                                </MenubarGroup>
                            </MenubarContent>
                        </MenubarMenu>
                    </Menubar>
                </div>
            </div>
        </div>
    );
}

export function MenubarSpecimens({ page }: { page: string }) {
    return <TitleBar open={page === 'menubar-help' ? 'help' : 'app'} />;
}

export const MENUBAR_PAGES = ['menubar', 'menubar-help'];
