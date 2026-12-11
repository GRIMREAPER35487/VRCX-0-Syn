// Dev-only page (`npm run dev`, then /kit-gallery.html): the real shadcn
// components in the specimens the native kit gallery draws, so the two can be
// compared side by side. Also exports the resolved theme colours for the
// native theme (`window.exportNativeTheme()`).
import '@/styles/globals.css';
import type { ReactNode } from 'react';
import { createRoot } from 'react-dom/client';

import { Alert, AlertDescription, AlertTitle } from '@/ui/shadcn/alert';
import { Avatar, AvatarFallback } from '@/ui/shadcn/avatar';
import { Badge } from '@/ui/shadcn/badge';
import { Button } from '@/ui/shadcn/button';
import {
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle
} from '@/ui/shadcn/card';
import { Checkbox } from '@/ui/shadcn/checkbox';
import { Input } from '@/ui/shadcn/input';
import { Kbd, KbdGroup } from '@/ui/shadcn/kbd';
import { Progress } from '@/ui/shadcn/progress';
import { Select, SelectTrigger, SelectValue } from '@/ui/shadcn/select';
import { Separator } from '@/ui/shadcn/separator';
import { Skeleton } from '@/ui/shadcn/skeleton';
import { Spinner } from '@/ui/shadcn/spinner';
import { Switch } from '@/ui/shadcn/switch';
import { Tabs, TabsList, TabsTab } from '@/ui/shadcn/tabs';
import { Textarea } from '@/ui/shadcn/textarea';
import { ToggleGroup, ToggleGroupItem } from '@/ui/shadcn/toggle-group';

import { exportNativeTheme } from './exportTheme';
import { OverlaySpecimens } from './overlays';

function Section({ title, children }: { title: string; children: ReactNode }) {
    return (
        <section className="flex flex-col gap-2">
            <div className="text-muted-foreground text-xs font-medium">
                {title}
            </div>
            <div className="flex flex-wrap items-center gap-2">{children}</div>
        </section>
    );
}

function Specimens() {
    return (
        <div className="flex flex-col gap-5">
            <Section title="Button">
                <Button>Default</Button>
                <Button variant="outline">Outline</Button>
                <Button variant="secondary">Secondary</Button>
                <Button variant="ghost">Ghost</Button>
                <Button variant="destructive">Destructive</Button>
                <Button variant="link">Link</Button>
            </Section>
            <Section title="Button sizes">
                <Button size="xs">Extra small</Button>
                <Button size="sm">Small</Button>
                <Button>Default</Button>
                <Button size="lg">Large</Button>
                <Button disabled>Disabled</Button>
                <Button variant="outline" disabled>
                    Disabled
                </Button>
            </Section>
            <Section title="Badge">
                <Badge>Default</Badge>
                <Badge variant="secondary">Secondary</Badge>
                <Badge variant="destructive">Destructive</Badge>
                <Badge variant="outline">Outline</Badge>
            </Section>
            <Section title="Input">
                <Input className="w-44" placeholder="Search friends" />
                <Input className="w-44" defaultValue="VRChat" />
                <Input className="w-44" placeholder="Disabled" disabled />
            </Section>
            <Section title="Textarea">
                <Textarea className="w-full" placeholder="Write a note" />
            </Section>
            <Section title="Switch and checkbox">
                <Switch />
                <Switch defaultChecked />
                <Switch defaultChecked disabled />
                <Switch size="sm" defaultChecked />
                <Checkbox />
                <Checkbox defaultChecked />
                <Checkbox defaultChecked disabled />
            </Section>
            <Section title="Select">
                <Select defaultValue="online">
                    <SelectTrigger className="w-40">
                        <SelectValue>{() => 'Online'}</SelectValue>
                    </SelectTrigger>
                </Select>
                <Select defaultValue="online">
                    <SelectTrigger size="sm" className="w-40">
                        <SelectValue>{() => 'Online'}</SelectValue>
                    </SelectTrigger>
                </Select>
            </Section>
            <Section title="Tabs">
                <Tabs defaultValue="friends">
                    <TabsList>
                        <TabsTab value="friends">Friends</TabsTab>
                        <TabsTab value="worlds">Worlds</TabsTab>
                        <TabsTab value="avatars">Avatars</TabsTab>
                    </TabsList>
                </Tabs>
            </Section>
            <Section title="Toggle group">
                <ToggleGroup defaultValue={['week']} variant="outline">
                    <ToggleGroupItem value="day">Day</ToggleGroupItem>
                    <ToggleGroupItem value="week">Week</ToggleGroupItem>
                    <ToggleGroupItem value="month">Month</ToggleGroupItem>
                </ToggleGroup>
            </Section>
            <Section title="Progress, spinner, skeleton">
                <Progress className="w-40" value={40} />
                <Spinner />
                <Skeleton className="h-4 w-24" />
                <Skeleton className="size-8 rounded-full" />
            </Section>
            <Section title="Avatar and kbd">
                <Avatar size="sm">
                    <AvatarFallback>AB</AvatarFallback>
                </Avatar>
                <Avatar>
                    <AvatarFallback>AB</AvatarFallback>
                </Avatar>
                <Avatar size="lg">
                    <AvatarFallback>AB</AvatarFallback>
                </Avatar>
                <KbdGroup>
                    <Kbd>Ctrl</Kbd>
                    <Kbd>K</Kbd>
                </KbdGroup>
            </Section>
            <Separator />
            <Section title="Card">
                <Card className="w-full">
                    <CardHeader>
                        <CardTitle>Card title</CardTitle>
                        <CardDescription>
                            A short description under the title.
                        </CardDescription>
                    </CardHeader>
                    <CardContent>Card content goes here.</CardContent>
                </Card>
            </Section>
            <Section title="Alert">
                <Alert>
                    <AlertTitle>Session restored</AlertTitle>
                    <AlertDescription>
                        You were signed in again automatically.
                    </AlertDescription>
                </Alert>
                <Alert variant="destructive">
                    <AlertTitle>Session expired</AlertTitle>
                    <AlertDescription>
                        Sign in again to continue.
                    </AlertDescription>
                </Alert>
            </Section>
        </div>
    );
}

// The app's default font, set where `themeService` sets it, so portalled
// popups (tooltips, menus) get it too rather than `body`'s `system-ui`.
document.documentElement.style.setProperty(
    '--vrcx-app-font-family',
    "'Geist Variable', 'Geist', system-ui"
);

const params = new URLSearchParams(location.search);
const theme = params.get('theme');
/** `?scroll=PX` opens the panel scrolled, for screenshots. */
const initialScroll = Number(params.get('scroll') ?? 0);
/** `?page=menus|dialog|alert|forms|layout|table|table-states|collapsible|sheet|resizable|toast|command|combobox`: overlays held open instead of the specimens. */
const page = params.get('page');

/** One theme per document, like the app: VRCX-0's derived colours are
 * resolved at the root, so a dark area inside a light page would be wrong. */
function Panel() {
    return (
        <div
            ref={(el) => {
                if (el && initialScroll) el.scrollTop = initialScroll;
            }}
            data-gallery-panel={theme}
            className="bg-background text-foreground h-full w-[560px] overflow-auto p-6"
            style={{ fontFamily: "'Geist Variable', system-ui" }}
        >
            {page ? <OverlaySpecimens page={page} /> : <Specimens />}
        </div>
    );
}

function SideBySide() {
    return (
        <div className="flex h-full">
            {['light', 'dark'].map((mode) => (
                // Dev-only gallery that embeds itself (same origin, needs its
                // scripts and storage), so no sandbox.
                // oxlint-disable-next-line react/iframe-missing-sandbox
                <iframe
                    key={mode}
                    title={mode}
                    src={`?theme=${mode}`}
                    className="h-full w-[560px] shrink-0 border-0"
                />
            ))}
        </div>
    );
}

if (theme) {
    document.documentElement.setAttribute('data-theme', theme);
    document.documentElement.classList.toggle('dark', theme === 'dark');
}
Object.assign(window, { exportNativeTheme });
const root = document.getElementById('root');
if (root) {
    createRoot(root).render(theme ? <Panel /> : <SideBySide />);
}
