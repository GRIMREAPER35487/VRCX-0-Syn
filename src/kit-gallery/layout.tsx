// Layout specimens: `?theme=light&page=layout`. The native gallery draws the
// same layout (`kit-gallery -- --page layout`).
import { CalendarIcon } from 'lucide-react';

import {
    Empty,
    EmptyDescription,
    EmptyHeader,
    EmptyMedia,
    EmptyTitle
} from '@/ui/shadcn/empty';
import { ScrollArea, ScrollBar } from '@/ui/shadcn/scroll-area';
import {
    Table,
    TableBody,
    TableCell,
    TableHead,
    TableHeader,
    TableRow
} from '@/ui/shadcn/table';

export const FRIENDS = [
    'Ayla',
    'Bram',
    'Cyra',
    'Dax',
    'Eli',
    'Fen',
    'Gus',
    'Hana',
    'Ivo',
    'Juno',
    'Kai',
    'Lumi'
];

const ROWS = [
    ['Ayla', 'Online', 'The Great Pug'],
    ['Bram', 'Join me', 'Midnight Rooftop'],
    ['Cyra', 'Busy', 'Private'],
    ['Dax', 'Offline', '']
];

export function LayoutSpecimens() {
    return (
        <div className="flex flex-col gap-8">
            <ScrollArea className="h-40 w-80 rounded-lg border">
                <div className="p-2">
                    {FRIENDS.map((name) => (
                        <div key={name} className="px-2 py-1.5 text-sm">
                            {name}
                        </div>
                    ))}
                </div>
            </ScrollArea>
            <ScrollArea className="w-80 rounded-lg border">
                <div className="flex w-max gap-2 p-2">
                    {FRIENDS.map((name) => (
                        <div
                            key={name}
                            className="bg-muted rounded-md px-3 py-1.5 text-sm"
                        >
                            {name}
                        </div>
                    ))}
                </div>
                <ScrollBar orientation="horizontal" />
            </ScrollArea>
            <Empty className="min-h-32 w-80 border">
                <EmptyHeader>
                    <EmptyMedia variant="icon">
                        <CalendarIcon />
                    </EmptyMedia>
                    <EmptyTitle>No events</EmptyTitle>
                    <EmptyDescription>
                        This group has no upcoming events.
                    </EmptyDescription>
                </EmptyHeader>
            </Empty>
            <Table>
                <TableHeader>
                    <TableRow>
                        <TableHead>Name</TableHead>
                        <TableHead>Status</TableHead>
                        <TableHead>World</TableHead>
                    </TableRow>
                </TableHeader>
                <TableBody>
                    {ROWS.map(([name, status, world], index) => (
                        <TableRow
                            key={name}
                            data-state={index === 1 ? 'selected' : undefined}
                        >
                            <TableCell className="font-medium">
                                {name}
                            </TableCell>
                            <TableCell>{status}</TableCell>
                            <TableCell>{world}</TableCell>
                        </TableRow>
                    ))}
                </TableBody>
            </Table>
        </div>
    );
}
