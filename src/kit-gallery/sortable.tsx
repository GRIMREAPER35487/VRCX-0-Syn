// Drag-and-drop as the app's @dnd-kit consumers use it, each page with a drag
// held mid-way (synthetic pointer events at load, the native gallery's
// `--drag "x0,y0>x1,y1!"`):
//
// - `?page=sortable-list`: group-roles rows with grip handles, a vertical
//   list; row 1 picked up by its grip at 32,42 and held at 32,118
//   (`--drag "32,42>32,118!"`);
// - `?page=sortable-grid`: favorites tiles, `rectSortingStrategy` with a
//   `DragOverlay`, the item left at `opacity-40`; tile 1 held over the last one
//   (`--drag "80,60>300,140!"`);
// - `?page=sortable-columns`: feed columns, a horizontal list kept on its
//   axis, `opacity-60`; column 1 held past column 2 (`--drag "80,40>290,90!"`);
// - `?page=sortable-drop`: a catalog chip dragged onto the quick-access drop
//   zone, which lights up (`--drag "60,40>140,150!"`);
// - `?page=dashed-borders`: `border-dashed` and `outline-dashed` boxes,
//   square and rounded, 1px and 2px, and a circle (the tools page's drop
//   zone and the app's dashed placeholders);
// - `?page=sortable-scroll`: twenty roles in a 200px scroll area, row 1
//   held at its bottom edge until it has scrolled to the end
//   (`--drag "32,42>32,214!"`);
// - `?page=sortable-keys`: the list picked up with Space on row 2's grip and
//   moved down one row with the arrow key (`--keys "tab tab space down"`).
import {
    DndContext,
    DragOverlay,
    KeyboardSensor,
    PointerSensor,
    closestCenter,
    useDraggable,
    useDroppable,
    useSensor,
    useSensors
} from '@dnd-kit/core';
import type { DragEndEvent, DragStartEvent } from '@dnd-kit/core';
import { restrictToHorizontalAxis } from '@dnd-kit/modifiers';
import {
    SortableContext,
    arrayMove,
    horizontalListSortingStrategy,
    rectSortingStrategy,
    sortableKeyboardCoordinates,
    useSortable,
    verticalListSortingStrategy
} from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import { GripVerticalIcon } from 'lucide-react';
import type { ReactNode } from 'react';
import { useEffect, useState } from 'react';

import { cn } from '@/lib/utils';

export const SORTABLE_PAGES = [
    'sortable-list',
    'sortable-grid',
    'sortable-columns',
    'sortable-drop',
    'sortable-keys',
    'dashed-borders',
    'sortable-scroll'
];

function sleep(ms: number) {
    return new Promise((r) => setTimeout(r, ms));
}

/** Presses at `from`, moves to `to` in ten steps and holds. */
function useHeldDrag(from: [number, number], to: [number, number]) {
    useEffect(() => {
        let gone = false;
        (async () => {
            await sleep(600);
            const target = document.elementFromPoint(from[0], from[1]);
            if (!target || gone) return;
            const init = (x: number, y: number): PointerEventInit => ({
                bubbles: true,
                cancelable: true,
                clientX: x,
                clientY: y,
                button: 0,
                buttons: 1,
                pointerId: 1,
                pointerType: 'mouse',
                isPrimary: true
            });
            target.dispatchEvent(
                new PointerEvent('pointerdown', init(from[0], from[1]))
            );
            for (let step = 1; step <= 10; step++) {
                await sleep(30);
                const t = step / 10;
                const x = from[0] + (to[0] - from[0]) * t;
                const y = from[1] + (to[1] - from[1]) * t;
                document.dispatchEvent(
                    new PointerEvent('pointermove', init(x, y))
                );
            }
        })();
        return () => {
            gone = true;
        };
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []);
}

function useGallerySensors(distance: number) {
    return useSensors(
        useSensor(PointerSensor, { activationConstraint: { distance } }),
        useSensor(KeyboardSensor, {
            coordinateGetter: sortableKeyboardCoordinates
        })
    );
}

function useOrder(initial: string[]) {
    const [ids, setIds] = useState(initial);
    const onDragEnd = ({ active, over }: DragEndEvent) => {
        if (!over || active.id === over.id) return;
        setIds((list) =>
            arrayMove(
                list,
                list.indexOf(String(active.id)),
                list.indexOf(String(over.id))
            )
        );
    };
    return { ids, onDragEnd };
}

const ROLES = ['Owner', 'Moderators', 'Event staff', 'Members', 'Visitors'];

function RoleRow({ id, selected }: { id: string; selected: boolean }) {
    const {
        attributes,
        listeners,
        setNodeRef,
        transform,
        transition,
        isDragging
    } = useSortable({ id });
    return (
        <div
            ref={setNodeRef}
            style={{ transform: CSS.Transform.toString(transform), transition }}
            className={cn(
                'flex items-start gap-1 rounded-md px-1 py-1.5',
                selected && 'bg-accent',
                isDragging && 'opacity-50'
            )}
        >
            <span
                {...attributes}
                {...listeners}
                className="text-muted-foreground mt-0.5 shrink-0 cursor-grab"
            >
                <GripVerticalIcon className="size-4" />
            </span>
            <div className="min-w-0 flex-1 text-left">
                <span className="block truncate text-sm font-medium">{id}</span>
            </div>
        </div>
    );
}

function RoleList({ roles = ROLES }: { roles?: string[] }) {
    const sensors = useGallerySensors(6);
    const { ids, onDragEnd } = useOrder(roles);
    return (
        <DndContext
            sensors={sensors}
            collisionDetection={closestCenter}
            onDragEnd={onDragEnd}
        >
            <SortableContext items={ids} strategy={verticalListSortingStrategy}>
                <div className="flex w-72 flex-col gap-0.5">
                    {ids.map((id) => (
                        <RoleRow key={id} id={id} selected={id === 'Members'} />
                    ))}
                </div>
            </SortableContext>
        </DndContext>
    );
}

function ListPage() {
    useHeldDrag([32, 42], [32, 118]);
    return <RoleList />;
}

const MANY_ROLES = Array.from({ length: 20 }, (_, i) => `Role ${i + 1}`);

function ScrollPage() {
    useHeldDrag([32, 42], [32, 214]);
    return (
        <div className="h-[200px] w-72 [scrollbar-width:none] overflow-y-auto">
            <RoleList roles={MANY_ROLES} />
        </div>
    );
}

function KeysPage() {
    useEffect(() => {
        (async () => {
            await sleep(600);
            const grips = document.querySelectorAll<HTMLElement>(
                '[aria-roledescription="sortable"]'
            );
            const grip = grips[1];
            grip.focus({ focusVisible: true } as FocusOptions);
            const key = (code: string) =>
                grip.dispatchEvent(
                    new KeyboardEvent('keydown', {
                        code,
                        key: code === 'Space' ? ' ' : code,
                        bubbles: true,
                        cancelable: true
                    })
                );
            key('Space');
            await sleep(60);
            // The sensor listens on the document once a drag has started.
            document.dispatchEvent(
                new KeyboardEvent('keydown', {
                    code: 'ArrowDown',
                    key: 'ArrowDown',
                    bubbles: true,
                    cancelable: true
                })
            );
        })();
    }, []);
    return <RoleList />;
}

const TILES = ['Ayla', 'Bram', 'Cass', 'Dov', 'Esme', 'Finn'];

function Tile({ id, ghost }: { id: string; ghost?: boolean }) {
    return (
        <div
            className={cn(
                'bg-card text-card-foreground flex h-16 flex-col justify-center rounded-lg border px-3 text-sm',
                ghost && 'shadow-md'
            )}
        >
            <span className="font-medium">{id}</span>
            <span className="text-muted-foreground text-xs">Online</span>
        </div>
    );
}

function SortableTile({ id }: { id: string }) {
    const {
        attributes,
        listeners,
        setNodeRef,
        transform,
        transition,
        isDragging
    } = useSortable({ id });
    return (
        <div
            ref={setNodeRef}
            className={cn('min-h-0 min-w-0', isDragging && 'opacity-40')}
            style={{
                padding: '4px',
                transform: CSS.Translate.toString(transform),
                transition
            }}
            {...attributes}
            {...listeners}
        >
            <Tile id={id} />
        </div>
    );
}

function GridPage() {
    useHeldDrag([80, 60], [300, 140]);
    const sensors = useGallerySensors(6);
    const { ids, onDragEnd } = useOrder(TILES);
    const [active, setActive] = useState<string | null>(null);
    return (
        <DndContext
            sensors={sensors}
            collisionDetection={closestCenter}
            onDragStart={(e: DragStartEvent) => setActive(String(e.active.id))}
            onDragEnd={(e) => {
                setActive(null);
                onDragEnd(e);
            }}
            onDragCancel={() => setActive(null)}
        >
            <SortableContext items={ids} strategy={rectSortingStrategy}>
                <div className="grid w-[408px] grid-cols-3">
                    {ids.map((id) => (
                        <SortableTile key={id} id={id} />
                    ))}
                </div>
            </SortableContext>
            <DragOverlay className="cursor-grabbing [&_*]:cursor-grabbing">
                {active ? (
                    <div style={{ padding: '4px' }}>
                        <Tile id={active} ghost />
                    </div>
                ) : null}
            </DragOverlay>
        </DndContext>
    );
}

const COLUMNS = ['Friends', 'Notifications', 'Moderation'];

function Column({ id }: { id: string }) {
    const {
        attributes,
        listeners,
        setNodeRef,
        transform,
        transition,
        isDragging
    } = useSortable({ id });
    return (
        <div
            ref={setNodeRef}
            style={{ transform: CSS.Transform.toString(transform), transition }}
            className={cn(
                'bg-card flex h-32 w-40 shrink-0 flex-col rounded-md border',
                isDragging && 'z-10 opacity-60'
            )}
        >
            <div
                {...attributes}
                {...listeners}
                className="flex h-9 cursor-grab items-center border-b px-2 text-sm font-medium"
            >
                {id}
            </div>
        </div>
    );
}

function ColumnsPage() {
    useHeldDrag([80, 40], [290, 90]);
    const sensors = useSensors(
        useSensor(PointerSensor, { activationConstraint: { distance: 6 } })
    );
    const { ids, onDragEnd } = useOrder(COLUMNS);
    return (
        <DndContext
            sensors={sensors}
            collisionDetection={closestCenter}
            modifiers={[restrictToHorizontalAxis]}
            onDragEnd={onDragEnd}
        >
            <SortableContext
                items={ids}
                strategy={horizontalListSortingStrategy}
            >
                <div className="flex gap-2">
                    {ids.map((id) => (
                        <Column key={id} id={id} />
                    ))}
                </div>
            </SortableContext>
        </DndContext>
    );
}

function CatalogChip({ id }: { id: string }) {
    const { attributes, listeners, setNodeRef, transform, isDragging } =
        useDraggable({ id });
    return (
        <div
            ref={setNodeRef}
            style={{ transform: CSS.Translate.toString(transform) }}
            className={cn(
                'bg-background w-fit cursor-grab rounded-md border px-2 py-1 text-sm',
                isDragging && 'opacity-50'
            )}
            {...attributes}
            {...listeners}
        >
            {id}
        </div>
    );
}

function DropZone({ children }: { children: ReactNode }) {
    const { isOver, setNodeRef } = useDroppable({ id: 'quick-access' });
    return (
        <div
            ref={setNodeRef}
            className={cn(
                'outline-muted-foreground/50 h-24 w-72 overflow-hidden rounded-lg outline-2 -outline-offset-1 outline-dashed',
                isOver && 'outline-primary/70 bg-primary/5'
            )}
        >
            {children}
        </div>
    );
}

function DropPage() {
    useHeldDrag([60, 40], [140, 150]);
    const sensors = useGallerySensors(6);
    return (
        <DndContext sensors={sensors} collisionDetection={closestCenter}>
            <div className="flex flex-col gap-6">
                <div className="flex gap-2">
                    <CatalogChip id="Screenshots" />
                    <CatalogChip id="Gallery" />
                </div>
                <DropZone>
                    <div className="text-muted-foreground p-3 text-sm">
                        Quick access
                    </div>
                </DropZone>
            </div>
        </DndContext>
    );
}

function DashedPage() {
    return (
        <div className="flex flex-col gap-5">
            <div className="h-14 w-72 rounded-md border border-dashed" />
            <div className="border-muted-foreground/50 h-14 w-72 rounded-lg border-2 border-dashed" />
            <div className="h-14 w-72 border border-dashed border-black" />
            <div className="h-14 w-72 border-2 border-dashed border-black" />
            <div className="border-muted-foreground/50 size-12 rounded-full border-2 border-dashed" />
            <div className="outline-muted-foreground/50 h-24 w-72 rounded-lg outline-2 -outline-offset-1 outline-dashed" />
        </div>
    );
}

export function SortableSpecimens({ page }: { page: string }) {
    if (page === 'dashed-borders') return <DashedPage />;
    if (page === 'sortable-scroll') return <ScrollPage />;
    if (page === 'sortable-grid') return <GridPage />;
    if (page === 'sortable-columns') return <ColumnsPage />;
    if (page === 'sortable-drop') return <DropPage />;
    if (page === 'sortable-keys') return <KeysPage />;
    return <ListPage />;
}
