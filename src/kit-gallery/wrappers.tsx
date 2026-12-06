// The shared UI wrappers: `?page=tooltips` (tooltips held open on every
// side and alignment, wrapping, `whitespace-pre-line`, mixed content, a
// narrower `max-w-40`, one that flips below the title bar, and `Hint`, which
// opens once the pointer rests), `?page=secret-input` (masked, revealed,
// empty and disabled) and `?page=text-menu` (the text fields' right-click
// menu, opened at load on a masked field with its text selected, at 64,84).
// The native gallery draws the same layouts; its text menu is opened with
// `--drag "40,84>200,84;r:64,84"`.
import { InfoIcon } from 'lucide-react';
import type { ReactNode } from 'react';
import { useEffect, useRef } from 'react';

import { HintTooltip } from '@/ui/hint-tooltip';
import { SecretInput } from '@/ui/secret-input';
import { Button } from '@/ui/shadcn/button';
import { Input } from '@/ui/shadcn/input';
import {
    Tooltip,
    TooltipContent,
    TooltipProvider,
    TooltipTrigger
} from '@/ui/shadcn/tooltip';

function At({ x, y, children }: { x: number; y: number; children: ReactNode }) {
    return (
        <div className="absolute" style={{ left: x, top: y }}>
            {children}
        </div>
    );
}

function Tip({
    x,
    y,
    label,
    side,
    align,
    className,
    children
}: {
    x: number;
    y: number;
    label: string;
    side?: 'top' | 'bottom' | 'left' | 'right';
    align?: 'start' | 'center' | 'end';
    className?: string;
    children: ReactNode;
}) {
    return (
        <At x={x} y={y}>
            <Tooltip open>
                <TooltipTrigger render={<Button variant="outline" />}>
                    {label}
                </TooltipTrigger>
                <TooltipContent side={side} align={align} className={className}>
                    {children}
                </TooltipContent>
            </Tooltip>
        </At>
    );
}

function TooltipsPage() {
    return (
        <TooltipProvider>
            <div className="relative h-[900px]">
                <Tip x={0} y={0} label="Edge">
                    Flips below the title bar
                </Tip>
                <Tip x={200} y={100} label="Top">
                    Copy the world link
                </Tip>
                <Tip x={200} y={180} label="Bottom" side="bottom">
                    Open in VRChat
                </Tip>
                <Tip x={110} y={300} label="Left" side="left">
                    Previous
                </Tip>
                <Tip x={300} y={300} label="Right" side="right">
                    Next
                </Tip>
                <Tip x={0} y={400} label="Start" side="bottom" align="start">
                    Aligned to the start
                </Tip>
                <Tip x={380} y={400} label="End" side="bottom" align="end">
                    Aligned to the end
                </Tip>
                <Tip x={0} y={520} label="Long" side="bottom">
                    A longer hint that wraps onto more than one line once it
                    reaches the tooltip&apos;s maximum width.
                </Tip>
                <Tip
                    x={360}
                    y={520}
                    label="Lines"
                    side="bottom"
                    className="whitespace-pre-line"
                >
                    {'First line\nSecond   line'}
                </Tip>
                <Tip x={0} y={720} label="Rich" side="bottom">
                    <InfoIcon className="size-3.5" />
                    Friends only
                </Tip>
                <Tip
                    x={200}
                    y={720}
                    label="Narrow"
                    side="bottom"
                    className="max-w-40"
                >
                    Wraps sooner with a smaller maximum width
                </Tip>
                <At x={400} y={720}>
                    <HintTooltip label="Opens once the pointer rests">
                        <Button variant="outline">Hint</Button>
                    </HintTooltip>
                </At>
            </div>
        </TooltipProvider>
    );
}

function SecretInputPage() {
    const revealed = useRef<HTMLDivElement>(null);
    useEffect(() => {
        revealed.current?.querySelector('button')?.click();
    }, []);
    return (
        <div className="flex w-64 flex-col gap-3">
            <SecretInput defaultValue="vrc-api-key-1234" />
            <div ref={revealed}>
                <SecretInput defaultValue="vrc-api-key-1234" />
            </div>
            <SecretInput placeholder="Paste your key" />
            <SecretInput defaultValue="vrc-api-key-1234" disabled />
        </div>
    );
}

function TextMenuPage() {
    const secret = useRef<HTMLDivElement>(null);
    useEffect(() => {
        const input = secret.current?.querySelector('input');
        if (!input) return;
        input.focus();
        input.select();
        input.dispatchEvent(
            new MouseEvent('contextmenu', {
                bubbles: true,
                cancelable: true,
                clientX: 64,
                clientY: 84,
                button: 2
            })
        );
    }, []);
    return (
        <div className="flex w-64 flex-col gap-3">
            <Input defaultValue="Ayla's world link" />
            <div ref={secret}>
                <SecretInput defaultValue="vrc-api-key-1234" />
            </div>
        </div>
    );
}

export function WrapperSpecimens({ page }: { page: string }) {
    if (page === 'tooltips') return <TooltipsPage />;
    if (page === 'secret-input') return <SecretInputPage />;
    if (page === 'text-menu') return <TextMenuPage />;
    return null;
}

export const WRAPPER_PAGES = ['tooltips', 'secret-input', 'text-menu'];
