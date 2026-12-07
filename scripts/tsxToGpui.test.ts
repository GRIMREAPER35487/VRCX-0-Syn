import { describe, expect, it } from 'vitest';

import {
    convertSource,
    gridColumns,
    kitFacts,
    lucideName,
    mapBaseClass,
    mapClasses,
    snake,
    splitVariants,
    todoKind,
    type KitFacts
} from './tsx-to-gpui';

const facts: KitFacts = {
    palette: new Set([
        'muted-foreground',
        'border',
        'state-hover-surface',
        'foreground',
        'primary'
    ]),
    icons: new Set(['chevron-down', 'search'])
};

function rust(source: string) {
    return convertSource(source, 'test.tsx', facts);
}

describe('tailwind classes', () => {
    it('maps the spacing scale and arbitrary lengths', () => {
        expect(
            mapClasses('p-2 gap-1.5 w-[120px] h-1/2 -mt-1', facts).calls
        ).toEqual([
            '.p(px(8.))',
            '.gap(px(6.))',
            '.w(px(120.))',
            '.h(relative(0.5))',
            '.mt(px(-4.))'
        ]);
    });

    it('uses the app text scale and named weights', () => {
        expect(mapClasses('text-xs font-medium', facts).calls).toEqual([
            '.text_size(px(text::XS))',
            '.line_height(px(text::XS_LINE))',
            '.font_weight(FontWeight::MEDIUM)'
        ]);
    });

    it('maps palette colours with alpha and rejects unknown ones', () => {
        expect(
            mapClasses('text-muted-foreground bg-primary/50', facts).calls
        ).toEqual([
            '.text_color(p.get("muted-foreground"))',
            '.bg(p.alpha("primary", 50.))'
        ]);
        expect(mapBaseClass('text-rose-300', facts).kind).toBe('unmapped');
    });

    it('wraps hover and group-hover and flags the need for an id', () => {
        const r = mapClasses(
            'group hover:bg-state-hover-surface group-hover:visible',
            facts
        );
        expect(r.calls).toEqual([
            '.group("group")',
            '.hover(|s| s.bg(p.get("state-hover-surface")))',
            '.group_hover("group", |s| s.visible())'
        ]);
        expect(r.needsId).toBe(true);
    });

    it('reports border width without colour so the default border colour is added', () => {
        const r = mapClasses('border-t rounded-md', facts);
        expect(r.calls).toEqual(['.border_t_1()', '.rounded(radius_md())']);
        expect(r.hasBorderWidth).toBe(true);
        expect(r.hasBorderColor).toBe(false);
    });

    it('drops web-only classes and keeps responsive ones as TODOs', () => {
        const r = mapClasses(
            'select-none transition-colors sm:flex-row',
            facts
        );
        expect(r.calls).toEqual([]);
        expect(r.todos).toEqual(['sm:flex-row']);
    });

    it('splits variants outside brackets only', () => {
        expect(splitVariants('data-[state=open]:bg-x')).toEqual({
            variants: ['data-[state=open]'],
            base: 'bg-x'
        });
        expect(splitVariants('w-[calc(1px:2px)]')).toEqual({
            variants: [],
            base: 'w-[calc(1px:2px)]'
        });
    });

    it('describes arbitrary grid templates in pixels', () => {
        expect(
            gridColumns('grid-cols-[4.75rem_1rem_minmax(0,16rem)_5rem]')
        ).toBe('76px | 16px | 0..256px | 80px');
    });
});

describe('names', () => {
    it('converts component and icon names', () => {
        expect(snake('GameLogToolbar')).toBe('game_log_toolbar');
        expect(snake('HTMLView')).toBe('html_view');
        expect(lucideName('ChevronDownIcon')).toBe('chevron-down');
        expect(lucideName('LucideSearch')).toBe('search');
    });
});

describe('components', () => {
    it('converts a layout tree with conditionals, lists and translations', () => {
        const { rust: out, stats } = rust(`
            export function Row({ items, title, open }) {
                const { t } = useTranslation();
                return (
                    <div className="flex items-center gap-2">
                        <span className="truncate">{t('view.title')}</span>
                        {open && <span>Open</span>}
                        {title ? <b>{title}</b> : null}
                        {items.map((item) => <span key={item.id}>{item.name}</span>)}
                    </div>
                );
            }
        `);
        expect(out).toContain(
            'pub fn row(items: TodoType, title: TodoType, open: TodoType, cx: &App) -> AnyElement {'
        );
        expect(out).toContain('// data: const { t } = useTranslation();');
        expect(out).toContain(
            '.child(div().truncate().child(t("view.title", cx)))'
        );
        expect(out).toContain(
            '.when(open, |el| el.child(div().child("Open")))'
        );
        expect(out).toContain(
            '.when_some(title, |el, title| el.child(div().child(title)))'
        );
        expect(out).toContain(
            '.children(items.iter().map(|item| div().child(item.name)))'
        );
        expect(stats.components).toBe(1);
        expect(stats.todos).toBe(0);
    });

    it('turns early returns into if blocks', () => {
        const { rust: out } = rust(`
            function Empty({ rows }) {
                if (!rows.length) return <p>none</p>;
                return <div />;
            }
        `);
        expect(out).toContain('if rows.is_empty() {');
        expect(out).toContain('return div().child("none").into_any_element();');
    });

    it('maps Button with variant, icons and handler', () => {
        const { rust: out, stats } = rust(`
            function Toolbar({ busy, onRefresh }) {
                return (
                    <Button variant={busy ? 'secondary' : 'outline'} size="sm" onClick={onRefresh}>
                        <SearchIcon />
                        Refresh
                        <ChevronDownIcon data-icon="inline-end" />
                    </Button>
                );
            }
        `);
        expect(out).toContain('Button::new("toolbar-button-1", "Refresh")');
        expect(out).toContain(
            '.variant(if busy { ButtonVariant::Secondary } else { ButtonVariant::Outline })'
        );
        expect(out).toContain('.size(ButtonSize::Sm)');
        expect(out).toContain('.icon("search")');
        expect(out).toContain('.icon_end("chevron-down")');
        expect(stats.handlers).toBe(1);
    });

    it('maps DropdownMenu with checkbox items and a mapped list', () => {
        const { rust: out } = rust(`
            function Menu({ options, value, onPick }) {
                return (
                    <DropdownMenu>
                        <DropdownMenuTrigger render={<Button variant="outline" />}>Type</DropdownMenuTrigger>
                        <DropdownMenuContent className="w-56">
                            <DropdownMenuLabel>Types</DropdownMenuLabel>
                            <DropdownMenuSeparator />
                            {options.map((option) => (
                                <DropdownMenuCheckboxItem checked={value} closeOnClick={false} onCheckedChange={onPick}>
                                    {option.label}
                                </DropdownMenuCheckboxItem>
                            ))}
                        </DropdownMenuContent>
                    </DropdownMenu>
                );
            }
        `);
        expect(out).toContain(
            'DropdownMenu::new("menu-menu-2", Button::new("menu-button-1", "Type").variant(ButtonVariant::Outline))'
        );
        expect(out).toContain('.width(224.)');
        expect(out).toContain('.label("Types")');
        expect(out).toContain('.separator()');
        expect(out).toContain(
            '.map(|menu| options.iter().fold(menu, |menu, option| menu.entry(MenuItem::new(option.label).checked(value).keep_open()'
        );
    });

    it('maps lucide icons with size and colour from classes', () => {
        const { rust: out } = rust(
            `function I() { return <SearchIcon className="size-3.5 text-muted-foreground" />; }`
        );
        expect(out).toContain('icon("search", 14., p.get("muted-foreground"))');
    });

    it('calls components from the same input with props in signature order', () => {
        const { rust: out } = rust(`
            function Cell({ value, onOpen }) { return <span>{value}</span>; }
            function Row({ row }) { return <div><Cell onOpen={() => open(row)} value={row.name} /></div>; }
        `);
        expect(out).toContain(
            'cell(row.name, move |_window, _cx| { /* () => open(row) */ }, cx)'
        );
    });

    it('marks unmapped components and classes with TODOs and counts them', () => {
        const { rust: out, stats } = rust(`
            import { WidgetFrame } from '@/components/WidgetFrame';
            function P() { return <WidgetFrame className="sm:flex-row"><div className="x-weird" /></WidgetFrame>; }
        `);
        expect(out).toContain(
            '/* TODO(tsx-to-gpui): <WidgetFrame className> has no kit mapping */'
        );
        expect(out).toContain('/* TODO(tsx-to-gpui): classes x-weird */');
        expect(stats.unmapped).toEqual({ WidgetFrame: 1 });
        expect(stats.unmappedFrom.WidgetFrame).toBe('@/components/WidgetFrame');
        expect(stats.todoKinds['unmapped component']).toBe(1);
    });

    it('converts cn() conditionals into when / when_else', () => {
        const { rust: out } = rust(`
            function C({ active, dim }) {
                return <div className={cn('flex', active && 'bg-primary', dim ? 'opacity-50' : 'opacity-100')} />;
            }
        `);
        expect(out).toContain('.when(active, |el| el.bg(p.get("primary")))');
        expect(out).toContain(
            '.when_else(dim, |el| el.opacity(0.5), |el| el.opacity(1.))'
        );
    });

    it('falls back to todo!() for JS it cannot translate', () => {
        const { rust: out, stats } = rust(
            `function C({ a }) { return <div>{a?.b ?? (() => 1)()}</div>; }`
        );
        expect(out).toContain('todo!(');
        expect(stats.todoKinds['js expression']).toBeGreaterThan(0);
    });
});

describe('todo kinds', () => {
    it('buckets notes', () => {
        expect(todoKind('<X> has no kit mapping')).toBe('unmapped component');
        expect(todoKind('classes sm:flex-row')).toBe('unmapped classes');
        expect(todoKind('classes from SOME_CONST')).toBe('dynamic classes');
        expect(todoKind('InputState entity')).toBe('state wiring');
    });
});

describe('kit facts', () => {
    it('loads the palette and icon names from the kit', () => {
        const real = kitFacts();
        expect(real.palette.has('muted-foreground')).toBe(true);
        expect(real.icons.has('chevron-down')).toBe(true);
    });

    it('maps the shared pieces onto kit and app calls', () => {
        const { rust: out } = rust(`
            function P() {
                return (
                    <PageBody>
                        <ToolbarRefreshButton loading={busy} onRefresh={reload} />
                        <EmptyState title={t('x.empty')} variant="table" />
                        <NumberField min={0} max={10} disabled />
                        <TimestampText value={row.created_at} format="short" />
                    </PageBody>
                );
            }
        `);
        expect(out).toContain('page_body()');
        expect(out).toMatch(
            /toolbar_refresh_button\("p-toolbar-refresh-button-\d+", busy, false, move \|_, _\| \{ \/\* reload \*\/ \}, cx\)/
        );
        expect(out).toContain(
            'empty_state(t("x.empty", cx), None, EmptyVariant::Table, cx)'
        );
        expect(out).toContain('.min(0.)');
        expect(out).toContain('.disabled(true)');
        expect(out).toContain('.format("short")');
    });

    it('maps dropdown submenus to SubMenu entries', () => {
        const { rust: out } = rust(`
            function M() {
                return (
                    <DropdownMenu>
                        <DropdownMenuTrigger>x</DropdownMenuTrigger>
                        <DropdownMenuContent>
                            <DropdownMenuSub>
                                <DropdownMenuSubTrigger>More</DropdownMenuSubTrigger>
                                <DropdownMenuSubContent>
                                    <DropdownMenuItem>One</DropdownMenuItem>
                                    <DropdownMenuSeparator />
                                </DropdownMenuSubContent>
                            </DropdownMenuSub>
                        </DropdownMenuContent>
                    </DropdownMenu>
                );
            }
        `);
        expect(out).toContain(
            '.entry(SubMenu::new("More", vec![MenuItem::new("One").into(), MenuEntry::Separator]))'
        );
    });

    it('maps loose shadcn parts, code blocks and avatar groups', () => {
        const { rust: out, stats } = rust(`
            function P() {
                return (
                    <div>
                        <DialogFooter className="mt-2"><span>x</span></DialogFooter>
                        <HighlightedCodeBlock code={json} language="json" size="sm" wrap />
                        <AvatarGroup className="-space-x-1"><span>a</span></AvatarGroup>
                    </div>
                );
            }
        `);
        expect(out).toContain('.flex_col_reverse()');
        expect(out).toContain('.mt(px(8.))');
        expect(out).toMatch(
            /CodeBlock::new\("p-code-\d+", json, "json"\)\.small\(\)\.wrap\(\)/
        );
        expect(out).toContain('AvatarGroup::new().overlap(4.)');
        expect(stats.unmapped).toEqual({});
    });
});
