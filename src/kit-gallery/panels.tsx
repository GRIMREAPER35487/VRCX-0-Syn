import { Toast } from '@base-ui/react/toast';
// Panel specimens, held open for screenshots: `?page=collapsible`,
// `page=sheet`, `page=resizable`, `page=toast`, `page=command`,
// `page=combobox`. The native gallery draws the same layouts.
import { ChevronDownIcon } from 'lucide-react';
import { useEffect, useState } from 'react';

import { cn } from '@/lib/utils';
import { Badge } from '@/ui/shadcn/badge';
import { Button } from '@/ui/shadcn/button';
import {
    Collapsible,
    CollapsibleContent,
    CollapsibleTrigger
} from '@/ui/shadcn/collapsible';
import {
    Combobox,
    ComboboxContent,
    ComboboxEmpty,
    ComboboxInput,
    ComboboxItem,
    ComboboxList
} from '@/ui/shadcn/combobox';
import {
    Command,
    CommandEmpty,
    CommandGroup,
    CommandInput,
    CommandItem,
    CommandList,
    CommandSeparator,
    CommandShortcut
} from '@/ui/shadcn/command';
import {
    ResizableHandle,
    ResizablePanel,
    ResizablePanelGroup
} from '@/ui/shadcn/resizable';
import {
    Sheet,
    SheetContent,
    SheetDescription,
    SheetFooter,
    SheetHeader,
    SheetPanel,
    SheetTitle
} from '@/ui/shadcn/sheet';
import { ToastProvider } from '@/ui/shadcn/toast';

/** `ListSectionHeader` plus its content, as the friends list draws it. */
function Section({
    title,
    count,
    defaultOpen
}: {
    title: string;
    count: number;
    defaultOpen: boolean;
}) {
    const [open, setOpen] = useState(defaultOpen);
    return (
        <Collapsible open={open} onOpenChange={setOpen}>
            <CollapsibleTrigger
                render={
                    <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        className="aria-expanded:hover:text-foreground w-full justify-between aria-expanded:bg-transparent aria-expanded:text-inherit aria-expanded:hover:bg-(--state-hover-surface) dark:aria-expanded:bg-transparent"
                    >
                        <span className="min-w-0 flex-1 truncate text-left">
                            {title}
                        </span>
                        <Badge
                            variant="outline"
                            className="text-muted-foreground shrink-0 font-normal tabular-nums"
                        >
                            {count}
                        </Badge>
                        <ChevronDownIcon
                            data-icon="inline-end"
                            className={cn(
                                'transition-transform',
                                !open && '-rotate-90'
                            )}
                        />
                    </Button>
                }
            />
            <CollapsibleContent className="h-[var(--collapsible-panel-height)] overflow-hidden transition-[height] duration-150 ease-out data-[ending-style]:h-0 data-[starting-style]:h-0">
                <div className="flex flex-col gap-1 px-2 py-1 text-sm">
                    <div>Ayla</div>
                    <div>Dax</div>
                    <div>Gus</div>
                </div>
            </CollapsibleContent>
        </Collapsible>
    );
}

function CollapsiblePage() {
    return (
        <div className="flex w-[280px] flex-col gap-2">
            <Section title="Online" count={3} defaultOpen />
            <Section title="Offline" count={12} defaultOpen={false} />
        </div>
    );
}

function SheetPage() {
    return (
        <Sheet open modal={false}>
            <SheetContent side="right">
                <SheetHeader>
                    <SheetTitle>Filters</SheetTitle>
                    <SheetDescription>
                        Choose what the feed shows.
                    </SheetDescription>
                </SheetHeader>
                <SheetPanel>
                    <div className="text-sm">
                        Status changes, locations and avatar changes from
                        friends you favourited.
                    </div>
                </SheetPanel>
                <SheetFooter>
                    <Button variant="outline">Reset</Button>
                    <Button>Apply</Button>
                </SheetFooter>
            </SheetContent>
        </Sheet>
    );
}

function ResizablePage() {
    return (
        <ResizablePanelGroup
            orientation="horizontal"
            className="max-w-[500px] rounded-lg border"
            style={{ height: 240 }}
        >
            <ResizablePanel defaultSize="40%">
                <div className="flex h-full items-center justify-center p-6 text-sm font-medium">
                    Friends
                </div>
            </ResizablePanel>
            <ResizableHandle withHandle />
            <ResizablePanel defaultSize="60%">
                <ResizablePanelGroup orientation="vertical">
                    <ResizablePanel defaultSize="30%">
                        <div className="flex h-full items-center justify-center p-6 text-sm font-medium">
                            Profile
                        </div>
                    </ResizablePanel>
                    <ResizableHandle />
                    <ResizablePanel defaultSize="70%">
                        <div className="flex h-full items-center justify-center p-6 text-sm font-medium">
                            Activity
                        </div>
                    </ResizablePanel>
                </ResizablePanelGroup>
            </ResizablePanel>
        </ResizablePanelGroup>
    );
}

const toasts = Toast.createToastManager();

function ToastPage() {
    useEffect(() => {
        toasts.add({
            title: 'Friend request sent',
            type: 'success',
            timeout: 0
        });
        toasts.add({
            title: 'Could not reach VRChat',
            description: 'Retrying in 30 seconds.',
            type: 'error',
            timeout: 0
        });
        toasts.add({
            title: 'Ayla is online',
            description: 'In The Great Pug',
            type: 'info',
            timeout: 0,
            actionProps: { children: 'View' },
            data: { closeButton: true }
        });
        return () => toasts.closeAll?.();
    }, []);
    return <ToastProvider position="bottom-right" toastManager={toasts} />;
}

function CommandPage() {
    return (
        <Command className="h-auto w-[400px] rounded-lg border shadow-md">
            <CommandInput placeholder="Search friends and pages…" />
            <CommandList>
                <CommandEmpty>No results.</CommandEmpty>
                <CommandGroup heading="Friends">
                    <CommandItem>Ayla</CommandItem>
                    <CommandItem>Dax</CommandItem>
                    <CommandItem>Gus</CommandItem>
                </CommandGroup>
                <CommandSeparator />
                <CommandGroup heading="Pages">
                    <CommandItem>
                        Feed
                        <CommandShortcut>⌘F</CommandShortcut>
                    </CommandItem>
                    <CommandItem>
                        Game log
                        <CommandShortcut>⌘G</CommandShortcut>
                    </CommandItem>
                </CommandGroup>
            </CommandList>
        </Command>
    );
}

const WORLDS = [
    'The Great Pug',
    'Midnight Rooftop',
    'Black Cat',
    'Home',
    'Just B Club'
];

function ComboboxPage() {
    return (
        <Combobox items={WORLDS} defaultValue="Black Cat" open>
            <ComboboxInput placeholder="Pick a world" className="w-[240px]" />
            <ComboboxContent>
                <ComboboxEmpty>No worlds found.</ComboboxEmpty>
                <ComboboxList>
                    {(item: string) => (
                        <ComboboxItem key={item} value={item}>
                            {item}
                        </ComboboxItem>
                    )}
                </ComboboxList>
            </ComboboxContent>
        </Combobox>
    );
}

export function PanelSpecimens({ page }: { page: string }) {
    if (page === 'collapsible') return <CollapsiblePage />;
    if (page === 'sheet') return <SheetPage />;
    if (page === 'resizable') return <ResizablePage />;
    if (page === 'toast') return <ToastPage />;
    if (page === 'command') return <CommandPage />;
    if (page === 'combobox') return <ComboboxPage />;
    return null;
}

export const PANEL_PAGES = [
    'collapsible',
    'sheet',
    'resizable',
    'toast',
    'command',
    'combobox'
];
