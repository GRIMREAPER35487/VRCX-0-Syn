import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle
} from '@/ui/shadcn/alert-dialog';
// Overlay specimens, held open for screenshots: `?theme=light&page=menus`,
// `page=dialog`, `page=alert`. The native gallery draws the same layout
// (`kit-gallery -- --page menus`).
import { Button } from '@/ui/shadcn/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle
} from '@/ui/shadcn/dialog';
import {
    DropdownMenu,
    DropdownMenuCheckboxItem,
    DropdownMenuContent,
    DropdownMenuGroup,
    DropdownMenuItem,
    DropdownMenuLabel,
    DropdownMenuSeparator,
    DropdownMenuShortcut,
    DropdownMenuTrigger
} from '@/ui/shadcn/dropdown-menu';
import {
    HoverCard,
    HoverCardContent,
    HoverCardTrigger
} from '@/ui/shadcn/hover-card';
import {
    Popover,
    PopoverContent,
    PopoverDescription,
    PopoverHeader,
    PopoverTitle,
    PopoverTrigger
} from '@/ui/shadcn/popover';
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue
} from '@/ui/shadcn/select';
import {
    Tooltip,
    TooltipContent,
    TooltipProvider,
    TooltipTrigger
} from '@/ui/shadcn/tooltip';

import { CALENDAR_PAGES, CalendarSpecimens } from './calendar';
import { CHAT_PAGES, ChatSpecimens } from './chat';
import { CODE_PAGES, CodeSpecimens } from './code';
import { EXTRA_PAGES, ExtraSpecimens } from './extras';
import { FormSpecimens } from './forms';
import { IMAGES_PAGES, ImagesSpecimens } from './images';
import { LayoutSpecimens } from './layout';
import { MENUBAR_PAGES, MenubarSpecimens } from './menubar';
import { PANEL_PAGES, PanelSpecimens } from './panels';
import { SIDEBAR_PAGES, SidebarSpecimens } from './sidebar';
import { SIDEBAR_LIST_PAGES, SidebarListSpecimens } from './sidebarList';
import { SORTABLE_PAGES, SortableSpecimens } from './sortable';
import { TableSpecimen, TableStatesSpecimen } from './table';
import { VIRTUAL_LIST_PAGES, VirtualListSpecimens } from './virtualList';
import { WRAPPER_PAGES, WrapperSpecimens } from './wrappers';

const STATUSES = ['Online', 'Join me', 'Ask me', 'Busy', 'Offline'];

function At({
    x,
    y,
    children
}: {
    x: number;
    y: number;
    children: React.ReactNode;
}) {
    return (
        <div className="absolute" style={{ left: x, top: y }}>
            {children}
        </div>
    );
}

function Menus() {
    return (
        <div className="relative h-[940px]">
            <At x={24} y={56}>
                <TooltipProvider>
                    <Tooltip open>
                        <TooltipTrigger render={<Button variant="outline" />}>
                            Tooltip
                        </TooltipTrigger>
                        <TooltipContent>Copy the world link</TooltipContent>
                    </Tooltip>
                </TooltipProvider>
            </At>
            <At x={24} y={120}>
                <DropdownMenu open modal={false}>
                    <DropdownMenuTrigger render={<Button variant="outline" />}>
                        Menu
                    </DropdownMenuTrigger>
                    <DropdownMenuContent className="w-48">
                        <DropdownMenuGroup>
                            <DropdownMenuLabel>Friend</DropdownMenuLabel>
                            <DropdownMenuItem>
                                View profile
                                <DropdownMenuShortcut>
                                    Ctrl P
                                </DropdownMenuShortcut>
                            </DropdownMenuItem>
                            <DropdownMenuItem>Invite</DropdownMenuItem>
                            <DropdownMenuItem>Request invite</DropdownMenuItem>
                            <DropdownMenuCheckboxItem checked>
                                Favorite
                            </DropdownMenuCheckboxItem>
                            <DropdownMenuItem disabled>Join</DropdownMenuItem>
                        </DropdownMenuGroup>
                        <DropdownMenuSeparator />
                        <DropdownMenuItem variant="destructive">
                            Unfriend
                        </DropdownMenuItem>
                    </DropdownMenuContent>
                </DropdownMenu>
            </At>
            <At x={300} y={120}>
                <Select open modal={false} defaultValue="Ask me">
                    <SelectTrigger className="w-40">
                        <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                        {STATUSES.map((status) => (
                            <SelectItem key={status} value={status}>
                                {status}
                            </SelectItem>
                        ))}
                    </SelectContent>
                </Select>
            </At>
            <At x={24} y={480}>
                <Popover open modal={false}>
                    <PopoverTrigger render={<Button variant="outline" />}>
                        Popover
                    </PopoverTrigger>
                    <PopoverContent align="start">
                        <PopoverHeader>
                            <PopoverTitle>Instance</PopoverTitle>
                            <PopoverDescription>
                                Friends+ · 12 / 32 players
                            </PopoverDescription>
                        </PopoverHeader>
                        <Button size="sm">Join</Button>
                    </PopoverContent>
                </Popover>
            </At>
            <At x={24} y={700}>
                <HoverCard open>
                    <HoverCardTrigger render={<Button variant="link" />}>
                        Hover card
                    </HoverCardTrigger>
                    <HoverCardContent align="start">
                        <div className="flex flex-col gap-1">
                            <div className="font-medium">Ayla</div>
                            <div className="text-muted-foreground">
                                In The Great Pug · 4 friends here
                            </div>
                        </div>
                    </HoverCardContent>
                </HoverCard>
            </At>
        </div>
    );
}

function DialogPage() {
    return (
        <Dialog open modal={false}>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>Edit note</DialogTitle>
                    <DialogDescription>
                        Notes are stored on this computer only.
                    </DialogDescription>
                </DialogHeader>
                <div>Met at the meetup on Saturday.</div>
                <DialogFooter>
                    <Button variant="outline">Cancel</Button>
                    <Button>Save</Button>
                </DialogFooter>
            </DialogContent>
        </Dialog>
    );
}

function AlertPage() {
    return (
        <AlertDialog open>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>Unfriend Ayla?</AlertDialogTitle>
                    <AlertDialogDescription>
                        You can send a new friend request later.
                    </AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>Cancel</AlertDialogCancel>
                    <AlertDialogAction variant="destructive">
                        Unfriend
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}

export function OverlaySpecimens({ page }: { page: string }) {
    if (page === 'dialog') return <DialogPage />;
    if (page === 'alert') return <AlertPage />;
    if (page === 'forms') return <FormSpecimens />;
    if (page === 'layout') return <LayoutSpecimens />;
    if (page === 'table') return <TableSpecimen />;
    if (page === 'table-states') return <TableStatesSpecimen />;
    if (PANEL_PAGES.includes(page)) return <PanelSpecimens page={page} />;
    if (EXTRA_PAGES.includes(page)) return <ExtraSpecimens page={page} />;
    if (CALENDAR_PAGES.includes(page)) return <CalendarSpecimens page={page} />;
    if (SIDEBAR_PAGES.includes(page)) return <SidebarSpecimens />;
    if (MENUBAR_PAGES.includes(page)) return <MenubarSpecimens page={page} />;
    if (CODE_PAGES.includes(page)) return <CodeSpecimens />;
    if (CHAT_PAGES.includes(page)) return <ChatSpecimens />;
    if (IMAGES_PAGES.includes(page)) return <ImagesSpecimens />;
    if (VIRTUAL_LIST_PAGES.includes(page)) return <VirtualListSpecimens />;
    if (SIDEBAR_LIST_PAGES.includes(page)) return <SidebarListSpecimens />;
    if (WRAPPER_PAGES.includes(page)) return <WrapperSpecimens page={page} />;
    if (SORTABLE_PAGES.includes(page)) return <SortableSpecimens page={page} />;
    return <Menus />;
}
