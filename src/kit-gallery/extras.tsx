// Smaller kit pieces, laid out as the app uses them: `?page=misc` (toggle
// chips, the dialog breadcrumb, an approval item) and `?page=otp` (code
// inputs). The native gallery draws the same layouts.
import { REGEXP_ONLY_DIGITS } from 'input-otp';
import { ArrowLeftIcon, ShieldQuestionMarkIcon } from 'lucide-react';
import { Fragment } from 'react';

import {
    Breadcrumb,
    BreadcrumbItem,
    BreadcrumbLink,
    BreadcrumbList,
    BreadcrumbPage,
    BreadcrumbSeparator
} from '@/ui/shadcn/breadcrumb';
import { Button } from '@/ui/shadcn/button';
import {
    InputOTP,
    InputOTPGroup,
    InputOTPSeparator,
    InputOTPSlot
} from '@/ui/shadcn/input-otp';
import {
    Item,
    ItemActions,
    ItemContent,
    ItemDescription,
    ItemFooter,
    ItemMedia,
    ItemTitle
} from '@/ui/shadcn/item';
import { Toggle } from '@/ui/shadcn/toggle';

function Caption({ children }: { children: string }) {
    return (
        <div className="text-muted-foreground text-xs font-medium">
            {children}
        </div>
    );
}

const CHIPS: [string, boolean][] = [
    ['Joins', true],
    ['Leaves', false],
    ['Status', true],
    ['Avatar', false]
];

const CRUMBS = ['Ayla', 'The Great Pug', 'Black Cat'];

const FIELDS: [string, string][] = [
    ['Group', 'Favorites 1'],
    ['Worlds', 'The Great Pug, Black Cat, Midnight Rooftop']
];

function MiscPage() {
    return (
        <div className="flex flex-col gap-6">
            <section className="flex flex-col gap-2">
                <Caption>Toggle</Caption>
                <div className="flex items-center gap-1">
                    {CHIPS.map(([label, pressed]) => (
                        <Toggle
                            key={label}
                            size="sm"
                            pressed={pressed}
                            className="text-muted-foreground data-pressed:text-foreground shrink-0 text-xs"
                        >
                            {label}
                        </Toggle>
                    ))}
                </div>
            </section>
            <section className="flex flex-col gap-2">
                <Caption>Breadcrumb</Caption>
                <div className="flex min-w-0 items-center gap-1.5">
                    <Button type="button" variant="ghost" size="icon-sm">
                        <ArrowLeftIcon data-icon="inline-start" />
                    </Button>
                    <Breadcrumb className="min-w-0">
                        <BreadcrumbList>
                            {CRUMBS.map((crumb, index) => (
                                <Fragment key={crumb}>
                                    <BreadcrumbItem>
                                        {index < CRUMBS.length - 1 ? (
                                            <BreadcrumbLink className="cursor-pointer">
                                                {crumb}
                                            </BreadcrumbLink>
                                        ) : (
                                            <BreadcrumbPage>
                                                {crumb}
                                            </BreadcrumbPage>
                                        )}
                                    </BreadcrumbItem>
                                    {index < CRUMBS.length - 1 ? (
                                        <BreadcrumbSeparator />
                                    ) : null}
                                </Fragment>
                            ))}
                        </BreadcrumbList>
                    </Breadcrumb>
                </div>
            </section>
            <section className="flex flex-col gap-2">
                <Caption>Item</Caption>
                <Item variant="outline" size="sm" role="group">
                    <ItemMedia variant="icon">
                        <ShieldQuestionMarkIcon />
                    </ItemMedia>
                    <ItemContent>
                        <ItemTitle>Allow: move favorites</ItemTitle>
                        <ItemDescription>
                            The assistant wants to change your account.
                        </ItemDescription>
                    </ItemContent>
                    <ItemActions>
                        <Button size="sm" variant="outline">
                            Deny
                        </Button>
                        <Button size="sm">Approve</Button>
                    </ItemActions>
                    <ItemFooter>
                        <dl className="grid w-full grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 text-xs">
                            {FIELDS.map(([name, value]) => (
                                <div key={name} className="contents">
                                    <dt className="text-muted-foreground">
                                        {name}
                                    </dt>
                                    <dd className="max-h-40 overflow-auto font-mono break-words whitespace-pre-wrap">
                                        {value}
                                    </dd>
                                </div>
                            ))}
                        </dl>
                    </ItemFooter>
                </Item>
            </section>
        </div>
    );
}

function slots(count: number, offset = 0, masked = false, big = false) {
    return Array.from({ length: count }, (_, index) => (
        <InputOTPSlot
            key={offset + index}
            index={offset + index}
            masked={masked}
            className={big ? 'size-10 text-base' : undefined}
        />
    ));
}

function OtpPage() {
    return (
        <div className="flex flex-col gap-6">
            <section className="flex flex-col gap-2">
                <Caption>Two-factor code (focused)</Caption>
                <InputOTP
                    value="123"
                    maxLength={6}
                    pattern={REGEXP_ONLY_DIGITS}
                    autoFocus
                    onChange={() => {}}
                >
                    <InputOTPGroup>{slots(6)}</InputOTPGroup>
                </InputOTP>
            </section>
            <section className="flex flex-col gap-2">
                <Caption>Recovery code</Caption>
                <InputOTP value="ab12cd" maxLength={8} onChange={() => {}}>
                    <InputOTPGroup>{slots(4)}</InputOTPGroup>
                    <InputOTPSeparator />
                    <InputOTPGroup>{slots(4, 4)}</InputOTPGroup>
                </InputOTP>
            </section>
            <section className="flex flex-col gap-2">
                <Caption>Lock code</Caption>
                <InputOTP
                    value="12"
                    maxLength={4}
                    pattern={REGEXP_ONLY_DIGITS}
                    onChange={() => {}}
                >
                    <InputOTPGroup>{slots(4, 0, true, true)}</InputOTPGroup>
                </InputOTP>
            </section>
        </div>
    );
}

export function ExtraSpecimens({ page }: { page: string }) {
    if (page === 'misc') return <MiscPage />;
    if (page === 'otp') return <OtpPage />;
    return null;
}

export const EXTRA_PAGES = ['misc', 'otp'];
