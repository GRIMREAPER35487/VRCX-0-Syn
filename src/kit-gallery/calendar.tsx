// Calendar specimens, popovers held open on fixed dates (today is
// 2026-12-05, weeks start on Monday as the app's default):
// `?page=calendar` (the date range filter), `?page=calendar-locales` (en-US,
// ja, zh-CN) and `?page=datetime` (the date-time range picker). The native gallery draws the same layouts.
import { CalendarRangeIcon } from 'lucide-react';
import { useState } from 'react';
import type { DateRange } from 'react-day-picker';
import { enUS } from 'react-day-picker/locale/en-US';
import { ja } from 'react-day-picker/locale/ja';
import { zhCN } from 'react-day-picker/locale/zh-CN';

import { Button } from '@/ui/shadcn/button';
import { Calendar } from '@/ui/shadcn/calendar';
import { InputGroupButton } from '@/ui/shadcn/input-group';
import { Label } from '@/ui/shadcn/label';
import { Popover, PopoverContent, PopoverTrigger } from '@/ui/shadcn/popover';
import {
    Select,
    SelectContent,
    SelectGroup,
    SelectItem,
    SelectTrigger,
    SelectValue
} from '@/ui/shadcn/select';

const TODAY = new Date(2026, 11, 5);

function RangeFilterPage() {
    const [range, setRange] = useState<DateRange | undefined>({
        from: new Date(2026, 10, 24),
        to: new Date(2026, 11, 2)
    });
    return (
        <div className="flex w-[480px] justify-end">
            <Popover open>
                <PopoverTrigger
                    render={
                        <InputGroupButton variant="secondary" size="icon-xs" />
                    }
                >
                    <CalendarRangeIcon data-icon="icon" />
                </PopoverTrigger>
                <PopoverContent className="w-auto" align="end">
                    <Calendar
                        mode="range"
                        numberOfMonths={2}
                        defaultMonth={range?.from ?? TODAY}
                        selected={range}
                        disabled={{ after: TODAY }}
                        today={TODAY}
                        weekStartsOn={1}
                        onSelect={setRange}
                    />
                    <div className="flex items-center justify-between gap-4 px-3 pb-3">
                        <div className="text-muted-foreground min-w-0 text-xs">
                            2026-11-24 - 2026-12-02
                        </div>
                        <div className="flex justify-end gap-2">
                            <Button type="button" variant="outline" size="sm">
                                Clear
                            </Button>
                            <Button type="button" size="sm">
                                Confirm
                            </Button>
                        </div>
                    </div>
                </PopoverContent>
            </Popover>
        </div>
    );
}

const HOURS = Array.from({ length: 24 }, (_, i) => String(i).padStart(2, '0'));
const MINUTES = Array.from({ length: 60 }, (_, i) =>
    String(i).padStart(2, '0')
);

function TimeSelect({ value }: { value: string }) {
    const [hour, minute] = value.split(':');
    return (
        <div className="flex items-center gap-1">
            <Select value={hour}>
                <SelectTrigger size="sm" className="w-16">
                    <SelectValue />
                </SelectTrigger>
                <SelectContent>
                    <SelectGroup>
                        {HOURS.map((option) => (
                            <SelectItem key={option} value={option}>
                                {option}
                            </SelectItem>
                        ))}
                    </SelectGroup>
                </SelectContent>
            </Select>
            <span className="text-muted-foreground">:</span>
            <Select value={minute}>
                <SelectTrigger size="sm" className="w-16">
                    <SelectValue />
                </SelectTrigger>
                <SelectContent>
                    <SelectGroup>
                        {MINUTES.map((option) => (
                            <SelectItem key={option} value={option}>
                                {option}
                            </SelectItem>
                        ))}
                    </SelectGroup>
                </SelectContent>
            </Select>
        </div>
    );
}

function DateTimePage() {
    const [range, setRange] = useState<DateRange | undefined>({
        from: new Date(2026, 11, 1),
        to: new Date(2026, 11, 3)
    });
    return (
        <Popover open>
            <PopoverTrigger render={<Button variant="outline" size="sm" />}>
                Dec 1 00:00 - Dec 3 23:59
            </PopoverTrigger>
            <PopoverContent align="start" className="w-auto p-0">
                <Calendar
                    mode="range"
                    numberOfMonths={2}
                    defaultMonth={new Date(2026, 10, 1)}
                    selected={range}
                    today={TODAY}
                    weekStartsOn={1}
                    onSelect={setRange}
                />
                <div className="grid grid-cols-2 gap-3 px-3 pb-2">
                    <div className="flex flex-col gap-1.5">
                        <Label className="text-muted-foreground text-xs">
                            Start time
                        </Label>
                        <TimeSelect value="00:00" />
                    </div>
                    <div className="flex flex-col gap-1.5">
                        <Label className="text-muted-foreground text-xs">
                            End time
                        </Label>
                        <TimeSelect value="23:59" />
                    </div>
                </div>
                <div className="flex justify-end gap-2 px-3 pb-3">
                    <Button type="button" variant="outline" size="sm">
                        Clear
                    </Button>
                    <Button type="button" size="sm">
                        Confirm
                    </Button>
                </div>
            </PopoverContent>
        </Popover>
    );
}

/** Single-day calendars in the group calendar's locales. */
function LocalesPage() {
    return (
        // `text-sm`, like the popovers and dialogs calendars sit in.
        <div className="flex flex-col items-start gap-4 text-sm">
            {[enUS, ja, zhCN].map((locale) => (
                <Calendar
                    key={locale.code}
                    mode="single"
                    selected={TODAY}
                    defaultMonth={TODAY}
                    today={TODAY}
                    weekStartsOn={1}
                    locale={locale}
                    className="rounded-md border"
                />
            ))}
        </div>
    );
}

export function CalendarSpecimens({ page }: { page: string }) {
    if (page === 'calendar') return <RangeFilterPage />;
    if (page === 'calendar-locales') return <LocalesPage />;
    if (page === 'datetime') return <DateTimePage />;
    return null;
}

export const CALENDAR_PAGES = ['calendar', 'calendar-locales', 'datetime'];
