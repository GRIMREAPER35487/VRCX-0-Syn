//! Native kit gallery: the same specimens as the web app's
//! `/kit-gallery.html`, so the two can be compared side by side.
//!
//!   cargo run -p vrcx-0-native-kit --bin kit-gallery [-- --dark] [--scroll PX]
//!       [--page menus|dialog|alert|forms|layout|table|table-states|long|
//!        collapsible|sheet|resizable|toast|command|combobox|misc|otp|
//!        calendar|calendar-locales|datetime|images|virtual-list|sidebar-list|
//!        tooltips|secret-input|text-menu|toolbar|table-parts|table-filter|
//!        table-compact|entity-dialog|entity-actions|entity-json|
//!        tiles|timeline|chips|avatar-group] [--tab N]
//!       [--keys "tab tab right"] [--drag "x0,y0>x1,y1;..."]
//!
//! A drag ending in `!` is held (no release); `r:x,y` is a right click;
//! `m:x,y` moves the pointer there.
//!
//! `--page` shows overlays held open, laid out like `?page=` on the web page.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use chrono::NaiveDate;
use gpui::{
    div, point, prelude::*, px, size, AnyElement, App, Bounds, Context, Entity, FontWeight,
    ScrollHandle, SharedString, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use gpui_component::input::{InputState, TextareaState};
use gpui_component::Root;
use vrcx_0_native_kit::calendar::{Calendar, CalendarState, DateRange, Selection};
use vrcx_0_native_kit::chat::{message, Bubble, BubbleVariant};
use vrcx_0_native_kit::code::CodeBlock;
use vrcx_0_native_kit::components::*;
use vrcx_0_native_kit::data_table::{
    header_label, log_filter_entries, table_cell, table_column_visibility_menu, table_empty_row,
    table_head, table_header_row, table_row, table_surface, Column, DataTable, DataTableState,
    LogFilterCommands, LogFilterTarget, Pagination, TableDensity,
};
use vrcx_0_native_kit::dates::CalendarLocale;
use vrcx_0_native_kit::entity_dialog::{
    entity_action_item, entity_action_sub, entity_dialog_scaffold, entity_dialog_tab_content,
    entity_fact_list, entity_info_section, entity_info_sections, entity_link_fact_row,
    EntityActionDropdown, EntityDialogTabs, EntityDialogTwoColumnLayout, EntityFactRow,
    EntityInfoBlock, EntityInfoGrid, EntityOverviewCard, EntityRawJson, LinkFact,
};
use vrcx_0_native_kit::extras::{
    field_list, focus_otp, Breadcrumb, InputOtp, Item, ItemSize, ItemVariant, OtpPattern, OtpState,
    Toggle, ToggleSize,
};
use vrcx_0_native_kit::forms::{
    field, field_description, field_error, field_group, field_row, label, NumberField, Slider,
};
use vrcx_0_native_kit::i18n;
use vrcx_0_native_kit::images::{EntityAvatar, EntityKind, EntitySize};
use vrcx_0_native_kit::input::{
    addon_icon, addon_text, input_state, secret_input_state, text_area, text_input, textarea_state,
    SecretInput, TextInput,
};
use vrcx_0_native_kit::layout::{Empty, ScrollArea, Table};
use vrcx_0_native_kit::overlay::{
    hint_tooltip, menubar, popover_header, tooltip_text, Align, ContextMenu, Dialog, DialogHandle,
    DropdownMenu, HoverCard, MenuItem, MenubarTrigger, Popover, Select, Side, Tooltip,
};
use vrcx_0_native_kit::panels::{
    CollapsibleSection, Combobox, ComboboxState, Command, CommandItem, CommandState,
    ResizablePanelGroup, ResizableState, Sheet, ToastKind, ToastOptions, ToastPosition, Toaster,
    Toasts,
};
use vrcx_0_native_kit::sidebar::{
    sidebar_folder, sidebar_menu_sub, Sidebar, SidebarMenuButton, SidebarMenuSubButton,
};
use vrcx_0_native_kit::sidebar_list::{
    favorite_group_label, history_group_label, sidebar_collection_row, sidebar_message,
    sidebar_section, sidebar_section_label, sidebar_skeleton, sidebar_spacer, SidebarLinkRow,
    SidebarList, SkeletonShape,
};
use vrcx_0_native_kit::sortable::{
    array_move, Axis, DragHandle, Draggable, Droppable, SortableArea, SortableItem, SortableState,
    Strategy,
};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, text_features, FONT};
use vrcx_0_native_kit::virtual_list::{row_content, VirtualList, VirtualListState};
use vrcx_0_native_kit::{set_mode, theme, Assets, Mode};

struct Gallery {
    switches: [bool; 4],
    checks: [bool; 3],
    tab: usize,
    toggle: Option<usize>,
    search: Entity<InputState>,
    filled: Entity<InputState>,
    disabled: Entity<InputState>,
    note: Entity<TextareaState>,
    scroll: ScrollHandle,
    page: Option<String>,
    status: usize,
    dialog: DialogHandle,
    alert: DialogHandle,
    form: [Entity<InputState>; 6],
    /// `secret-input` (masked, revealed, empty, disabled) and `text-menu`
    /// (a field, then a masked one).
    secrets: [Entity<InputState>; 6],
    /// The sortable pages' states and orders: list, grid, columns, drop, keys.
    sorts: Vec<(Entity<SortableState>, Order)>,
    /// The auto-scroll page's list.
    sort_scroll: gpui::ScrollHandle,
    start_with_windows: bool,
    log: Entity<DataTableState<LogRow>>,
    long: Entity<DataTableState<LogRow>>,
    /// `table-states`: selected and expanded rows, striped rows, empty.
    states: [Entity<DataTableState<LogRow>>; 3],
    sections: [bool; 2],
    sheet: DialogHandle,
    split: [Entity<ResizableState>; 2],
    toaster: Entity<Toaster>,
    command: Entity<CommandState>,
    combobox: Entity<ComboboxState>,
    /// `chips`: languages (dropdown) and friends (inline).
    chip_boxes: [Entity<vrcx_0_native_kit::chips_combobox::ChipsComboboxState>; 2],
    chips: [bool; 4],
    otp: [Entity<OtpState>; 3],
    /// `calendar` (range filter) and `datetime` (date-time range picker).
    calendars: [Entity<CalendarState>; 5],
    /// The nav sidebar's folders (Favorites, Social): open or not.
    nav_open: [bool; 2],
    /// `virtual-list`: 200 friend-log rows, and an empty list.
    lists: [VirtualListState; 3],
    /// `sidebar-list`: the rows, and which sections are open.
    side: VirtualListState,
    side_rows: Rc<RefCell<Vec<SideRow>>>,
    side_open: Rc<Cell<[bool; 4]>>,
}

/// `src/kit-gallery/sidebarList.tsx`'s rows.
#[derive(Clone)]
enum SideRow {
    Section(usize, bool),
    Favorite(usize),
    Friend(SharedString, String),
    Footer,
}

const SIDE_SECTIONS: [(&str, &str, usize); 4] = [
    ("online", "Online", 3),
    ("active", "Active", 2),
    ("favorites", "Favorites", 2),
    ("offline", "Offline", 40),
];

/// `buildRows`: each section, then its members while open.
fn side_rows(open: [bool; 4]) -> Vec<(SharedString, SideRow)> {
    const NAMES: [&str; 6] = ["Ayla", "Black Cat", "Mochi", "Rin", "Kestrel", "Juniper"];
    let mut rows = Vec::new();
    let mut n = 0;
    for (s, (id, _, count)) in SIDE_SECTIONS.iter().enumerate() {
        rows.push((format!("section:{id}").into(), SideRow::Section(s, open[s])));
        if !open[s] {
            n += count;
            continue;
        }
        if *id == "favorites" {
            rows.push(("fav:group-1".into(), SideRow::Favorite(*count)));
        }
        for i in 0..*count {
            let key: SharedString = format!("friend:{id}:{i}").into();
            rows.push((key.clone(), SideRow::Friend(key, NAMES[n % 6].into())));
            n += 1;
        }
    }
    rows.push(("footer".into(), SideRow::Footer));
    rows
}

fn set_side_rows(state: &VirtualListState, rows: &RefCell<Vec<SideRow>>, open: [bool; 4]) {
    let (keys, list): (Vec<_>, Vec<_>) = side_rows(open).into_iter().unzip();
    *rows.borrow_mut() = list;
    state.set_rows(keys, "friends");
}

/// A game-log row: date, type, name, detail.
struct LogRow([SharedString; 4]);

const NAMES: [&str; 8] = ["Ayla", "Bram", "Cyra", "Dax", "Eli", "Fen", "Gus", "Hana"];
const TYPES: [&str; 4] = ["Joined", "Left", "Location", "Avatar change"];
const WORLDS: [&str; 4] = ["The Great Pug", "Midnight Rooftop", "Black Cat", "Home"];

/// The web specimen's `LOG_ROWS` (`src/kit-gallery/table.tsx`) for 30
/// rows; longer logs are a minute a row, from 12/01 00:00.
fn log_rows(n: usize) -> Vec<LogRow> {
    (0..n)
        .map(|i| {
            let date = if n <= 30 {
                format!("12/05 {:02}:{:02}", 23 - i / 2, (i * 7) % 60)
            } else {
                // Minutes since 12/01 00:00, newest first.
                let m = n - 1 - i;
                format!("12/{:02} {:02}:{:02}", m / 1440 + 1, m / 60 % 24, m % 60)
            };
            LogRow([
                date.into(),
                TYPES[i % 4].into(),
                NAMES[(i * 3) % 8].into(),
                WORLDS[(i * 5) % 4].into(),
            ])
        })
        .collect()
}

/// `StatesTable` in `src/kit-gallery/table.tsx`: the first four rows, unsorted.
fn states_table(n: usize) -> DataTableState<LogRow> {
    let mut t = log_table(n);
    t.set_sort(0, None);
    t
}

fn log_table(n: usize) -> DataTableState<LogRow> {
    let col = |i: usize| move |r: &LogRow| r.0[i].clone();
    DataTableState::new(
        vec![
            Column::new("date", "Date", 120., col(0)),
            Column::new("type", "Type", 110., col(1)),
            Column::new("name", "Name", 100., col(2)).primary(),
            Column::new("detail", "Detail", 150., col(3))
                .min(120.)
                .unsortable(),
        ],
        log_rows(n),
    )
    .sort_by("date", true)
    .order_lock(false)
}

const STATUSES: [&str; 5] = ["Online", "Join me", "Ask me", "Busy", "Offline"];

fn friend_menu(menu: DropdownMenu) -> DropdownMenu {
    menu.width(192.)
        .label("Friend")
        .entry(MenuItem::new("View profile").shortcut("Ctrl P"))
        .entry(MenuItem::new("Invite"))
        .entry(MenuItem::new("Request invite"))
        .entry(MenuItem::new("Favorite").checked(true))
        .entry(MenuItem::new("Join").disabled(true))
        .separator()
        .entry(MenuItem::new("Unfriend").destructive())
}

/// `HighlightedCodeBlock`s (`size="sm"`): the web's `?page=code`.
/// `src/kit-gallery/virtualList.tsx`: the friend log's rows (date, type,
/// user) for row `i`.
fn virtual_row(i: usize) -> [String; 3] {
    const TYPES: [&str; 4] = ["Friend", "Unfriend", "Display name", "Trust level"];
    const NAMES: [&str; 5] = ["Ayla", "Black Cat", "Mochi", "Rin", "Kestrel"];
    [
        format!(
            "2026-12-{:02} {:02}:{:02}",
            5 - i / 48,
            23 - (i / 2) % 24,
            (i * 7) % 60
        ),
        TYPES[i % 4].into(),
        NAMES[i % 5].into(),
    ]
}

/// `grid` of `140px 110px minmax(0, 1fr)` cells, `px-3 truncate`.
fn virtual_cells(cells: [String; 3]) -> gpui::Div {
    cell_row(cells, &[Some(140.), Some(110.), None], 0.)
}

/// A row of `px-3 truncate` cells: a fixed width where `widths` has one,
/// else `flex-1` with a `fill_min` minimum width.
fn cell_row(
    cells: impl IntoIterator<Item = String>,
    widths: &[Option<f32>],
    fill_min: f32,
) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .w_full()
        .children(cells.into_iter().zip(widths).map(|(text, w)| {
            div()
                .px(px(12.))
                .min_w(px(0.))
                .truncate()
                .map(|el| match w {
                    Some(w) => el.w(px(*w)).flex_none(),
                    None => el.flex_1().min_w(px(fill_min)),
                })
                .child(text)
        }))
}

/// The wide specimen: `140px 110px 200px minmax(190px, 1fr)`, the fourth
/// column a detail (`Detail` in the header).
fn wide_cells(cells: [String; 3], i: usize) -> gpui::Div {
    let detail = if i == usize::MAX {
        "Detail".to_string()
    } else {
        format!("Changed from {} to {}", i, i + 1)
    };
    cell_row(
        cells.into_iter().chain([detail]),
        &[Some(140.), Some(110.), Some(200.), None],
        190.,
    )
}

/// `src/kit-gallery/images.tsx`: entity avatars with images, without and
/// with a broken one.
fn images_page(cx: &App) -> AnyElement {
    const WORLD: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAEAAAAAwCAIAAAAuKetIAAAAWElEQVR42u3VIQ0AIBRAQUpQgBSkoSkSRyCGogAW8cdtr8Cpl2pfoUsAAAAAAM8Be+ZrAAAAAAB/AJwYAAAAAAAAAADgDaCMFjoAAAAAAAAAAAAAAICwgAM+sSStMAUNPQAAAABJRU5ErkJggg==";
    const AVATAR: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAADAAAAAwCAIAAADYYG7QAAAAVElEQVR42u3WsQ0AIAgEQMZzAYdzA4ezt3UBLI0Fl1CScNXzsdpIZ/adzuv9AAICKgf6dfi2DwQEVA8kqYGAgPQhrwMISB+S1EBAQPqQ1wEEVBp0AM5x5XFIPEHRAAAAAElFTkSuQmCC";
    const BROKEN: &str = "data:image/png;base64,AAAA";
    let row = |caption: &str, size: EntitySize, url: Option<&'static str>| {
        section(caption, cx).child(
            div().flex().items_center().gap(px(12.)).children(
                [
                    (EntityKind::World, WORLD),
                    (EntityKind::Avatar, AVATAR),
                    (EntityKind::Group, AVATAR),
                ]
                .map(|(kind, image)| EntityAvatar::new(kind, url.unwrap_or(image)).size(size)),
            ),
        )
    };
    div()
        .flex()
        .flex_col()
        .gap(px(24.))
        .w(px(460.))
        .child(row("Images (lg)", EntitySize::Lg, None))
        .child(row("Images (xl)", EntitySize::Xl, None))
        .child(row("No image", EntitySize::Lg, Some("")))
        .child(row("Broken image", EntitySize::Lg, Some(BROKEN)))
        .into_any_element()
}

fn code_page(cx: &App) -> AnyElement {
    const JSON: &str = r#"{
  "id": "usr_c1644b5b-3ca4-45b4-97c6-a2a0de70d469",
  "displayName": "Ayla",
  "ageVerified": true,
  "accountDeletionDate": null,
  "friendCount": 128,
  "tags": ["system_trust_basic", "language_eng"]
}"#;
    const BASH: &str = r#"claude mcp add --transport http vrcx-0 http://127.0.0.1:39421/mcp --header "Authorization: Bearer 3f9c2a""#;
    const TOML: &str = r#"[mcp_servers.vrcx-0]
url = "http://127.0.0.1:39421/mcp"
http_headers = { "Authorization" = "Bearer 3f9c2a" }"#;
    div()
        .flex()
        .flex_col()
        .gap(px(24.))
        .w(px(460.))
        .child(
            section("Raw data (JSON)", cx).child(CodeBlock::new("code-json", JSON, "json").small()),
        )
        .child(
            section("Claude Code (bash, wrapped)", cx)
                .child(CodeBlock::new("code-bash", BASH, "bash").small().wrap()),
        )
        .child(
            section("Codex (TOML)", cx)
                .child(CodeBlock::new("code-toml", TOML, "toml").small().wrap()),
        )
        .into_any_element()
}

/// The title bar with `AppMenuBar`, one menu open: the web's
/// `?page=menubar` (VRCX-0) and `?page=menubar-help`.
fn title_bar(help_open: bool, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let app = DropdownMenu::new("menu-app", MenubarTrigger::new("menu-app-t", "VRCX-0"))
        .menubar()
        .default_open(!help_open)
        .entry(MenuItem::new("Settings"))
        .entry(MenuItem::new("Themes"))
        .entry(MenuItem::new("Check for Updates"))
        .entry(MenuItem::new("Restart VRCX-0"))
        .entry(MenuItem::new("Switch to Background Mode"))
        .separator()
        .entry(MenuItem::new("Sign Out").destructive())
        .entry(MenuItem::new("Quit VRCX-0").destructive());
    let help = DropdownMenu::new(
        "menu-help",
        MenubarTrigger::new("menu-help-t", "Help").narrow(),
    )
    .menubar()
    .width(232.)
    .default_open(help_open)
    .entry(MenuItem::new("Changelog"))
    .entry(MenuItem::new("Keyboard Shortcuts"))
    .separator()
    .entry(MenuItem::new("Send Feedback"))
    .entry(MenuItem::new("Report Issue on GitHub"))
    .separator()
    .label("Community")
    .entry(MenuItem::new("GitHub"))
    .entry(MenuItem::new("Discord"))
    .separator()
    .entry(MenuItem::new("About VRCX-0").shortcut("v2026.12.05"));
    div()
        .flex()
        .items_center()
        .w(px(560.))
        .h(px(32.))
        .bg(p.get("vrcx-0-titlebar-surface"))
        .text_color(p.get("foreground"))
        .child(menubar([app.into_any_element(), help.into_any_element()]))
        .into_any_element()
}

fn instance_popover(popover: Popover) -> Popover {
    popover.align(Align::Start).content(|close, _, cx| {
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(popover_header("Instance", "Friends+ · 12 / 32 players", cx))
            .child(
                Button::new("join", "Join")
                    .size(ButtonSize::Sm)
                    .on_click(move |_, w, cx| close(w, cx)),
            )
    })
}

fn friend_card(card: HoverCard) -> HoverCard {
    card.content(|_, cx| {
        let p = theme(cx).palette().clone();
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().font_weight(FontWeight::MEDIUM).child("Ayla"))
            .child(
                div()
                    .text_color(p.get("muted-foreground"))
                    .child("In The Great Pug · 4 friends here"),
            )
    })
}

fn edit_note(handle: &DialogHandle) -> Dialog {
    let (cancel, save) = (handle.clone(), handle.clone());
    Dialog::new(handle, "Edit note")
        .description("Notes are stored on this computer only.")
        .body(div().child("Met at the meetup on Saturday."))
        .footer(
            Button::new("cancel", "Cancel")
                .variant(ButtonVariant::Outline)
                .on_click(move |_, w, cx| cancel.close(w, cx)),
        )
        .footer(Button::new("save", "Save").on_click(move |_, w, cx| save.close(w, cx)))
}

fn unfriend(handle: &DialogHandle) -> Dialog {
    let (cancel, ok) = (handle.clone(), handle.clone());
    Dialog::alert(handle, "Unfriend Ayla?")
        .description("You can send a new friend request later.")
        .footer(
            Button::new("a-cancel", "Cancel")
                .variant(ButtonVariant::Outline)
                .on_click(move |_, w, cx| cancel.close(w, cx)),
        )
        .footer(
            Button::new("a-ok", "Unfriend")
                .variant(ButtonVariant::Destructive)
                .on_click(move |_, w, cx| ok.close(w, cx)),
        )
}

const FRIENDS: [&str; 12] = [
    "Ayla", "Bram", "Cyra", "Dax", "Eli", "Fen", "Gus", "Hana", "Ivo", "Juno", "Kai", "Lumi",
];

/// `?page=layout`: scroll area, empty state, table.
fn layout_page(cx: &App) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(32.))
        .child(
            ScrollArea::new("friends")
                .h(px(160.))
                .w(px(320.))
                .rounded(px(10.))
                .border_1()
                .child(
                    div()
                        .p(px(8.))
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .children(FRIENDS.map(|name| div().px(px(8.)).py(px(6.)).child(name))),
                ),
        )
        .child(
            ScrollArea::new("chips")
                .horizontal()
                .w(px(320.))
                .rounded(px(10.))
                .border_1()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(8.))
                        .p(px(8.))
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .children(FRIENDS.map(|name| {
                            div()
                                .flex_none()
                                .px(px(12.))
                                .py(px(6.))
                                .rounded(px(8.))
                                .bg(theme(cx).palette().get("muted"))
                                .child(name)
                        })),
                ),
        )
        .child(
            Empty::new("No events")
                .icon("calendar")
                .description("This group has no upcoming events.")
                .bordered()
                .w(px(320.))
                .min_h(px(128.)),
        )
        .child(
            Table::new("table", ["Name", "Status", "World"])
                .strong_column(0)
                .row(["Ayla", "Online", "The Great Pug"])
                .row(["Bram", "Join me", "Midnight Rooftop"])
                .row(["Cyra", "Busy", "Private"])
                .row(["Dax", "Offline", ""])
                .selected(Some(1)),
        )
}

fn at(x: f32, y: f32, child: impl IntoElement) -> gpui::Div {
    div().absolute().left(px(x)).top(px(y)).child(child)
}

/// `page=tooltips`: tooltips held open on each side and alignment, wrapping,
/// `whitespace-pre-line`, mixed content, a narrower `max-w-40`, and one at
/// the top that flips below the title bar.
type Order = Rc<RefCell<Vec<SharedString>>>;

const ROLES: [&str; 5] = ["Owner", "Moderators", "Event staff", "Members", "Visitors"];
const MANY_ROLES: [&str; 20] = [
    "Role 1", "Role 2", "Role 3", "Role 4", "Role 5", "Role 6", "Role 7", "Role 8", "Role 9",
    "Role 10", "Role 11", "Role 12", "Role 13", "Role 14", "Role 15", "Role 16", "Role 17",
    "Role 18", "Role 19", "Role 20",
];
const TILES: [&str; 6] = ["Ayla", "Bram", "Cass", "Dov", "Esme", "Finn"];
const COLUMNS: [&str; 3] = ["Friends", "Notifications", "Moderation"];

/// A sortable page's state, reordering its list on drop like the
/// consumers' `onDragEnd` (`arrayMove`).
fn sortable(
    strategy: Strategy,
    ids: &[&str],
    f: impl FnOnce(SortableState) -> SortableState,
    cx: &mut App,
) -> (Entity<SortableState>, Order) {
    let order: Order = Rc::new(RefCell::new(
        ids.iter().map(|id| SharedString::from(*id)).collect(),
    ));
    let o = order.clone();
    let state = cx.new(|_| {
        f(SortableState::new(strategy).distance(6.)).on_drag_end(move |end, window, _| {
            let mut list = o.borrow_mut();
            if let Some((from, to)) = end.moved(&list) {
                array_move(&mut list, from, to);
                window.refresh();
            }
        })
    });
    (state, order)
}

/// `GroupRolesDialog`'s rows: a grip handle, the name, `opacity-50` while
/// dragged; `Members` selected (`bg-accent`).
fn role_list((state, order): &(Entity<SortableState>, Order), cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let ids = order.borrow().clone();
    let s = state.read(cx);
    let rows: Vec<_> = ids
        .iter()
        .map(|id| {
            let row = div()
                .flex()
                .items_start()
                .gap(px(4.))
                .rounded(radius_md())
                .px(px(4.))
                .py(px(6.))
                .when(id.as_ref() == "Members", |el| el.bg(p.get("accent")))
                .when(s.is_dragging(id), |el| el.opacity(0.5))
                .child(DragHandle::new(
                    state,
                    id.clone(),
                    div().mt(px(2.)).flex_shrink_0().child(icon(
                        "grip-vertical",
                        16.,
                        p.get("muted-foreground"),
                    )),
                ))
                .child(
                    div().min_w_0().flex_1().child(
                        div()
                            .truncate()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(id.clone()),
                    ),
                );
            SortableItem::new(state, id.clone(), row)
        })
        .collect();
    SortableArea::new(state, ids)
        .flex()
        .flex_col()
        .gap(px(2.))
        .w(px(288.))
        .children(rows)
        .into_any_element()
}

/// tailwind `shadow-md`.
fn shadow_md() -> Vec<gpui::BoxShadow> {
    let c = gpui::hsla(0., 0., 0., 0.1);
    vec![
        gpui::BoxShadow {
            color: c,
            offset: point(px(0.), px(4.)),
            blur_radius: px(3.),
            spread_radius: px(-1.),
            inset: false,
        },
        gpui::BoxShadow {
            color: c,
            offset: point(px(0.), px(2.)),
            blur_radius: px(2.),
            spread_radius: px(-2.),
            inset: false,
        },
    ]
}

/// A favorites tile.
fn tile(id: &SharedString, ghost: bool, cx: &App) -> gpui::Div {
    let p = theme(cx).palette();
    div()
        .flex()
        .flex_col()
        .justify_center()
        .h(px(64.))
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("card"))
        .text_color(p.get("card-foreground"))
        .px(px(12.))
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
        .when(ghost, |el| el.shadow(shadow_md()))
        .child(
            div()
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(id.clone()),
        )
        .child(
            div()
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .text_color(p.get("muted-foreground"))
                .child("Online"),
        )
}

/// `FavoritesPanels`: tiles in a grid with a drag overlay, the item left at
/// `opacity-40`.
fn tile_grid((state, order): &(Entity<SortableState>, Order), cx: &App) -> AnyElement {
    let ids = order.borrow().clone();
    let s = state.read(cx);
    let tiles: Vec<_> = ids
        .iter()
        .map(|id| {
            let cell = div()
                .min_w_0()
                .p(px(4.))
                .when(s.is_dragging(id), |el| el.opacity(0.4))
                .child(tile(id, false, cx));
            SortableItem::new(state, id.clone(), cell).whole()
        })
        .collect();
    SortableArea::new(state, ids)
        .grid()
        .grid_cols(3)
        .w(px(408.))
        .overlay(|id, _, cx| {
            div()
                .p(px(4.))
                .cursor(gpui::CursorStyle::ClosedHand)
                .child(tile(id, true, cx))
                .into_any_element()
        })
        .children(tiles)
        .into_any_element()
}

/// `FeedColumnsMode`: columns dragged by their headers along the row,
/// `opacity-60`.
fn columns_row((state, order): &(Entity<SortableState>, Order), cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let ids = order.borrow().clone();
    let s = state.read(cx);
    let cols: Vec<_> = ids
        .iter()
        .map(|id| {
            let col = div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .w(px(160.))
                .h(px(128.))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.get("card"))
                .when(s.is_dragging(id), |el| el.opacity(0.6))
                .child(DragHandle::new(
                    state,
                    id.clone(),
                    div()
                        .flex()
                        .items_center()
                        .h(px(36.))
                        .border_b_1()
                        .border_color(p.get("border"))
                        .px(px(8.))
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(id.clone()),
                ));
            SortableItem::new(state, id.clone(), col)
        })
        .collect();
    SortableArea::new(state, ids)
        .flex()
        .gap(px(8.))
        .children(cols)
        .into_any_element()
}

/// `ToolsPageContent`: catalog chips dragged onto the quick-access zone,
/// whose dashed outline lights up while one is over it.
fn drop_page((state, _): &(Entity<SortableState>, Order), cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let s = state.read(cx);
    let over = s.is_over("quick-access");
    let chip = |id: &'static str| {
        Draggable::new(
            state,
            id,
            div()
                .bg(p.get("background"))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .px(px(8.))
                .py(px(4.))
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .when(s.is_dragging(id), |el| el.opacity(0.5))
                .child(id),
        )
    };
    let outline = if over {
        p.alpha("primary", 70.)
    } else {
        p.alpha("muted-foreground", 50.)
    };
    let zone = div()
        .relative()
        .h(px(96.))
        .w(px(288.))
        .rounded(radius_lg())
        .when(over, |el| el.bg(p.alpha("primary", 5.)))
        .child(
            div()
                .p(px(12.))
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .text_color(p.get("muted-foreground"))
                .child("Quick access"),
        )
        // `outline-2 -outline-offset-1 outline-dashed`.
        .child(dashed_border(2., outline, f32::from(radius_lg()) + 1., 1.));
    SortableArea::new(state, Vec::<SharedString>::new())
        .flex()
        .flex_col()
        .gap(px(24.))
        .child(
            div()
                .flex()
                .gap(px(8.))
                .child(chip("Screenshots"))
                .child(chip("Gallery")),
        )
        .child(Droppable::new(state, "quick-access", zone))
        .into_any_element()
}

/// `border-dashed` and `outline-dashed`, as `sortable.tsx`'s dashed page.
fn dashed_page(cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let boxed = |w: f32, h: f32, width: f32, color: gpui::Hsla, radius: f32| {
        div()
            .relative()
            .w(px(w))
            .h(px(h))
            .border(px(width))
            .border_color(gpui::transparent_black())
            .child(dashed_border(width, color, radius, width))
    };
    let black = gpui::black();
    let soft = p.alpha("muted-foreground", 50.);
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .child(boxed(
            288.,
            56.,
            1.,
            p.get("border"),
            f32::from(radius_md()),
        ))
        .child(boxed(288., 56., 2., soft, f32::from(radius_lg())))
        .child(boxed(288., 56., 1., black, 0.))
        .child(boxed(288., 56., 2., black, 0.))
        .child(boxed(48., 48., 2., soft, 9999.))
        .child(div().relative().w(px(288.)).h(px(96.)).child(dashed_border(
            2.,
            soft,
            f32::from(radius_lg()) + 1.,
            1.,
        )))
        .into_any_element()
}

fn tooltips_page(cx: &App) -> AnyElement {
    let tip = |id: &'static str, label: &'static str, text: &'static str| {
        Tooltip::new(
            id,
            Button::new((id, 1usize), label).variant(ButtonVariant::Outline),
            text,
        )
        .open(true)
    };
    let fg = theme(cx).palette().get("background");
    div()
        .relative()
        .h(px(900.))
        .child(at(
            0.,
            0.,
            tip("t-edge", "Edge", "Flips below the title bar"),
        ))
        .child(at(200., 100., tip("t-top", "Top", "Copy the world link")))
        .child(at(
            200.,
            180.,
            tip("t-bottom", "Bottom", "Open in VRChat").side(Side::Bottom),
        ))
        .child(at(
            110.,
            300.,
            tip("t-left", "Left", "Previous").side(Side::Left),
        ))
        .child(at(
            300.,
            300.,
            tip("t-right", "Right", "Next").side(Side::Right),
        ))
        .child(at(
            0.,
            400.,
            tip("t-start", "Start", "Aligned to the start")
                .side(Side::Bottom)
                .align(Align::Start),
        ))
        .child(at(
            380.,
            400.,
            tip("t-end", "End", "Aligned to the end")
                .side(Side::Bottom)
                .align(Align::End),
        ))
        .child(at(
            0.,
            520.,
            tip(
                "t-long",
                "Long",
                "A longer hint that wraps onto more than one line once it \
                 reaches the tooltip's maximum width.",
            )
            .side(Side::Bottom),
        ))
        .child(at(
            360.,
            520.,
            tip("t-lines", "Lines", "First line\nSecond   line")
                .side(Side::Bottom)
                .pre_line(),
        ))
        .child(at(
            0.,
            720.,
            tip("t-rich", "Rich", "")
                .side(Side::Bottom)
                .content(move |_, _| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(icon("info", 14., fg))
                        .child(tooltip_text("Friends only"))
                }),
        ))
        .child(at(
            200.,
            720.,
            tip(
                "t-narrow",
                "Narrow",
                "Wraps sooner with a smaller maximum width",
            )
            .side(Side::Bottom)
            .max_width(Some(160.)),
        ))
        .child(at(
            400.,
            720.,
            hint_tooltip(
                "t-hint",
                Button::new("t-hint-b", "Hint").variant(ButtonVariant::Outline),
                "Opens once the pointer rests",
            ),
        ))
        .into_any_element()
}

impl Gallery {
    fn new(page: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dialog = DialogHandle::new(page.as_deref() == Some("dialog"));
        let alert = DialogHandle::new(page.as_deref() == Some("alert"));
        let sheet = DialogHandle::new(page.as_deref() == Some("sheet"));
        let toaster = cx.new(|_| Toaster::new());
        if page.as_deref() == Some("toast") {
            toaster.update(cx, |t, cx| {
                t.add_with_timeout(ToastKind::Success, "Friend request sent", None, None, cx);
                t.add_with_timeout(
                    ToastKind::Error,
                    "Could not reach VRChat",
                    Some("Retrying in 30 seconds."),
                    None,
                    cx,
                );
                t.show(
                    ToastOptions::new(ToastKind::Info, "Ayla is online")
                        .description("In The Great Pug")
                        .timeout(None)
                        .position(ToastPosition::BottomRight)
                        .action("View", |_, _| {})
                        .close_button(),
                    cx,
                );
                t.show(
                    ToastOptions::new(ToastKind::Plain, "Zoom 110%")
                        .timeout(None)
                        .position(ToastPosition::BottomCenter),
                    cx,
                );
            });
        }
        let command = cx.new(|cx| {
            CommandState::new(
                "Search friends and pages…",
                vec![
                    (
                        "Friends".into(),
                        vec![
                            CommandItem::new("Ayla"),
                            CommandItem::new("Dax"),
                            CommandItem::new("Gus"),
                        ],
                    ),
                    (
                        "Pages".into(),
                        vec![
                            CommandItem::new("Feed").shortcut("⌘F"),
                            CommandItem::new("Game log").shortcut("⌘G"),
                        ],
                    ),
                ],
                window,
                cx,
            )
        });
        let combobox_open = page.as_deref() == Some("combobox");
        let combobox = cx.new(|cx| {
            let mut s = ComboboxState::new(
                "Pick a world",
                [
                    "The Great Pug",
                    "Midnight Rooftop",
                    "Black Cat",
                    "Home",
                    "Just B Club",
                ]
                .map(SharedString::from)
                .to_vec(),
                Some(2),
                window,
                cx,
            );
            s.set_open(combobox_open);
            s
        });
        let chip_boxes = {
            use vrcx_0_native_kit::chips_combobox::{ChipItem, ChipsComboboxState};
            let langs = [
                ("eng", "English"),
                ("jpn", "Japanese"),
                ("deu", "German"),
                ("fra", "French"),
                ("kor", "Korean"),
                ("spa", "Spanish"),
            ]
            .map(|(v, l)| ChipItem::new(v, l))
            .to_vec();
            let friends = [
                "usr_1:Kitsune",
                "usr_2:Midnight Owl",
                "usr_3:Pug Enjoyer",
                "usr_4:Black Cat",
                "usr_5:Rooftop Runner",
                "usr_6:Quiet Fox",
            ]
            .map(|s| {
                let (v, l) = s.split_once(':').unwrap();
                ChipItem::new(v.to_string(), l.to_string())
            })
            .to_vec();
            [
                cx.new(|cx| {
                    ChipsComboboxState::new(
                        "Add a language",
                        langs,
                        vec!["eng".into(), "jpn".into()],
                        window,
                        cx,
                    )
                    .auto_highlight(true)
                }),
                cx.new(|cx| {
                    ChipsComboboxState::new(
                        "Search friends",
                        friends,
                        vec!["usr_2".into(), "usr_4".into()],
                        window,
                        cx,
                    )
                }),
            ]
        };
        let otp = [
            (6, OtpPattern::Digits, "123"),
            (8, OtpPattern::DigitsAndChars, "ab12cd"),
            (4, OtpPattern::Digits, "12"),
        ]
        .map(|(length, pattern, value)| {
            cx.new(|cx| {
                let mut s = OtpState::new(length, pattern, cx);
                s.set_value(value);
                s
            })
        });
        if page.as_deref() == Some("otp") {
            focus_otp(&otp[0], window, cx);
        }
        let ymd = |m: u32, d: u32| NaiveDate::from_ymd_opt(2026, m, d).expect("date");
        let today = ymd(12, 5);
        let calendars = [
            cx.new(|cx| {
                CalendarState::new(
                    ymd(11, 24),
                    2,
                    today,
                    Selection::Range(Some(DateRange {
                        from: Some(ymd(11, 24)),
                        to: Some(ymd(12, 2)),
                    })),
                    cx,
                )
                .disabled_after(today)
            }),
            cx.new(|cx| {
                CalendarState::new(
                    ymd(11, 1),
                    2,
                    today,
                    Selection::Range(Some(DateRange {
                        from: Some(ymd(12, 1)),
                        to: Some(ymd(12, 3)),
                    })),
                    cx,
                )
            }),
            // `page=calendar-locales`: en-US, ja, zh-CN.
            cx.new(|cx| CalendarState::new(today, 1, today, Selection::Single(Some(today)), cx)),
            cx.new(|cx| {
                CalendarState::new(today, 1, today, Selection::Single(Some(today)), cx)
                    .locale(CalendarLocale::Ja)
            }),
            cx.new(|cx| {
                CalendarState::new(today, 1, today, Selection::Single(Some(today)), cx)
                    .locale(CalendarLocale::ZhCn)
            }),
        ];
        let side = VirtualListState::new(28.);
        let side_rows: Rc<RefCell<Vec<SideRow>>> = Default::default();
        let side_open = Rc::new(Cell::new([true, false, true, true]));
        set_side_rows(&side, &side_rows, side_open.get());
        let secrets = [
            secret_input_state("", "vrc-api-key-1234", window, cx),
            secret_input_state("", "vrc-api-key-1234", window, cx),
            secret_input_state("Paste your key", "", window, cx),
            secret_input_state("", "vrc-api-key-1234", window, cx),
            input_state("", "Ayla's world link", window, cx),
            secret_input_state("", "vrc-api-key-1234", window, cx),
        ];
        secrets[1].update(cx, |s, cx| s.set_masked(false, window, cx));
        let sort_scroll = gpui::ScrollHandle::new();
        let sorts = vec![
            sortable(Strategy::VerticalList, &ROLES, |s| s, cx),
            sortable(Strategy::Rect, &TILES, |s| s.overlay(), cx),
            sortable(
                Strategy::HorizontalList,
                &COLUMNS,
                |s| s.axis(Axis::Horizontal).keyboard(false),
                cx,
            ),
            sortable(Strategy::VerticalList, &[], |s| s, cx),
            sortable(Strategy::VerticalList, &ROLES, |s| s, cx),
            sortable(
                Strategy::VerticalList,
                &MANY_ROLES,
                |s| s.scroll(&sort_scroll),
                cx,
            ),
        ];
        Self {
            secrets,
            sorts,
            sort_scroll,
            calendars,
            nav_open: [true, false],
            lists: {
                let rows = VirtualListState::new(40.);
                rows.set_rows((0..200).map(|i| format!("row-{i}").into()).collect(), "all");
                let empty = VirtualListState::new(40.);
                empty.set_rows(Vec::new(), "none");
                let wide = VirtualListState::new(40.);
                wide.set_rows((0..20).map(|i| format!("row-{i}").into()).collect(), "all");
                [rows, empty, wide]
            },
            side,
            side_rows,
            side_open,
            chips: [true, false, true, false],
            otp,
            sections: [true, false],
            sheet,
            split: [
                cx.new(|_| ResizableState::new([40., 60.])),
                cx.new(|_| ResizableState::new([30., 70.])),
            ],
            toaster,
            command,
            combobox,
            chip_boxes,
            page,
            status: 2,
            dialog,
            alert,
            switches: [false, true, true, true],
            checks: [false, true, true],
            tab: 0,
            toggle: Some(1),
            search: input_state("Search friends", "", window, cx),
            filled: input_state("", "VRChat", window, cx),
            disabled: input_state("Disabled", "", window, cx),
            note: textarea_state("Write a note", window, cx),
            scroll: ScrollHandle::new(),
            form: [
                input_state("", "Ayla", window, cx),
                input_state("", "99999", window, cx),
                input_state("Search friends", "", window, cx),
                input_state("", "vrchat.com/home", window, cx),
                input_state("", "4", window, cx),
                input_state("", "16", window, cx),
            ],
            start_with_windows: true,
            log: cx.new(|_| log_table(30)),
            long: cx.new(|_| log_table(10_000)),
            states: [
                cx.new(|_| {
                    let mut t = states_table(4);
                    t.toggle_expanded(2);
                    t
                }),
                cx.new(|_| states_table(4)),
                cx.new(|_| states_table(0)),
            ],
        }
    }
}

fn section(title: &str, cx: &App) -> gpui::Div {
    let p = theme(cx).palette();
    div().flex().flex_col().gap(px(8.)).child(
        div()
            // 13px text sits 1px low in GPUI.
            .relative()
            .top(px(-1.))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.get("muted-foreground"))
            .child(SharedString::from(title.to_string())),
    )
}

/// `text-sm`.
fn text_sm_div() -> gpui::Div {
    div().text_size(px(text::SM)).line_height(px(text::SM_LINE))
}

fn row() -> gpui::Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}

impl Gallery {
    /// `page=toolbar`: `PageScaffold` and `ToolbarControls` pieces.
    fn toolbar_page(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use vrcx_0_native_kit::layout::EmptyVariant;
        use vrcx_0_native_kit::page::*;
        let view = cx.entity();
        let options = [
            SegmentOption::new("All").icon("list").count(120),
            SegmentOption::new("Online").icon("circle").count(14),
            SegmentOption::new("Offline").icon("eye-off").dimmed(true),
        ];
        let v1 = view.clone();
        let v2 = view.clone();
        let v3 = view.clone();
        let v4 = view.clone();
        let v5 = view;
        let chips_value: Vec<usize> = (0..4).filter(|&i| self.chips[i]).collect();
        page_scaffold(false)
            .child(
                page_toolbar()
                    .child(
                        page_header()
                            .child(page_back_button("back", "Back", |_, _, _| {}, cx))
                            .child(page_title("Game Log", cx))
                            .child(page_description("Everything that happened in game.", cx)),
                    )
                    .child(
                        page_toolbar_row()
                            .child(
                                toolbar_views()
                                    .child(
                                        ToolbarSearch::new("tsearch", &self.search)
                                            .trailing(search_date_range_trigger(
                                                "trange",
                                                "Date range",
                                                false,
                                            ))
                                            .trailing(search_scope_trigger(
                                                "tscope",
                                                "users",
                                                "Search scope",
                                                true,
                                            )),
                                    )
                                    .child(toolbar_segmented(
                                        "tseg",
                                        &options,
                                        self.toggle.or(Some(0)),
                                        false,
                                        move |i, _, cx| {
                                            v1.update(cx, |g, cx| {
                                                g.toggle = Some(i);
                                                cx.notify();
                                            })
                                        },
                                    ))
                                    .child(toolbar_segmented(
                                        "tseg-icons",
                                        &options,
                                        Some(1),
                                        true,
                                        |_, _, _| {},
                                    )),
                            )
                            .child(
                                toolbar_actions()
                                    .child(toolbar_status("120 rows", cx))
                                    .child(toolbar_toggle(
                                        "ttoggle",
                                        "star",
                                        "Favorites",
                                        self.chips[0],
                                        move |on, _, cx| {
                                            v2.update(cx, |g, cx| {
                                                g.chips[0] = on;
                                                cx.notify();
                                            })
                                        },
                                    ))
                                    .child(
                                        toolbar_filter_menu("tfilter", 2, cx).entry(
                                            MenuItem::new("Joins").checked(true).keep_open(),
                                        ),
                                    )
                                    .child(toolbar_icon_button(
                                        "tactive",
                                        "list-filter",
                                        "Active",
                                        true,
                                        false,
                                        false,
                                        |_, _, _| {},
                                    ))
                                    .child(toolbar_refresh_button(
                                        "trefresh",
                                        true,
                                        false,
                                        |_, _| {},
                                        cx,
                                    ))
                                    .child(
                                        toolbar_view_menu("tview", cx)
                                            .entry(MenuItem::new("Compact rows").checked(true)),
                                    )
                                    .child(
                                        toolbar_overflow_menu("tmore", cx)
                                            .entry(MenuItem::new("Export")),
                                    ),
                            ),
                    )
                    .child(
                        page_toolbar_row()
                            .child(toolbar_tabs(
                                "ttabs",
                                &options,
                                self.tab.min(2),
                                move |i, _, cx| {
                                    v3.update(cx, |g, cx| {
                                        g.tab = i;
                                        cx.notify();
                                    })
                                },
                            ))
                            .child(
                                ToolbarFilterChips::new(
                                    "tchips",
                                    ["Joins", "Leaves", "Status", "Avatar"],
                                    chips_value,
                                )
                                .leading(LeadingChip {
                                    label: "Favorites only".into(),
                                    icon: "star-filled".into(),
                                    pressed: true,
                                    disabled: false,
                                    on_pressed_change: std::rc::Rc::new(|_, _, _| {}),
                                })
                                .on_change(move |next, _, cx| {
                                    v4.update(cx, |g, cx| {
                                        for (i, on) in g.chips.iter_mut().enumerate() {
                                            *on = next.contains(&i);
                                        }
                                        cx.notify();
                                    })
                                }),
                            )
                            .child(Button::new("tchip-reset", "Reset chips").on_click(
                                move |_, _, cx| {
                                    v5.update(cx, |g, cx| {
                                        g.chips = [true, false, true, false];
                                        cx.notify();
                                    })
                                },
                            )),
                    ),
            )
            .child(
                page_body().child(
                    div()
                        .flex()
                        .gap(px(12.))
                        .child(
                            empty_state(
                                "No results",
                                Some("sqlite query failed: no such table"),
                                EmptyVariant::Table,
                                cx,
                            )
                            .bordered()
                            .flex_1(),
                        )
                        .child(
                            loading_state("tload", "Loading…", EmptyVariant::Table, cx)
                                .bordered()
                                .flex_1(),
                        ),
                ),
            )
            .child(
                page_footer(window, cx)
                    .child("Page 1 of 3")
                    .child("120 rows"),
            )
            .into_any_element()
    }

    /// `page=misc`: toggle chips, the dialog breadcrumb, an approval item.
    /// `src/kit-gallery/sidebarList.tsx`.
    fn sidebar_list_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let rows = self.side_rows.clone();
        let open = self.side_open.clone();
        let state = self.side.clone();
        let list = SidebarList::new("side", &self.side, move |ix, _, cx| {
            let row = rows.borrow()[ix].clone();
            match row {
                SideRow::Section(s, is_open) => {
                    let (id, title, count) = SIDE_SECTIONS[s];
                    let key = format!("section:{id}");
                    let focus = state.row_focus(&key, cx);
                    let (open, state, rows) = (open.clone(), state.clone(), rows.clone());
                    sidebar_section(
                        SharedString::from(key),
                        title,
                        Some(count),
                        is_open,
                        ix == 0,
                        Some(focus),
                        move |next, window, _| {
                            let mut all = open.get();
                            all[s] = next;
                            open.set(all);
                            set_side_rows(&state, &rows, all);
                            window.refresh();
                        },
                    )
                    .into_any_element()
                }
                SideRow::Favorite(count) => {
                    favorite_group_label("Group 1", count, cx).into_any_element()
                }
                SideRow::Friend(key, name) => SidebarLinkRow::new(key.clone(), name)
                    .focus_handle(state.row_focus(&key, cx))
                    .into_any_element(),
                SideRow::Footer => sidebar_spacer().into_any_element(),
            }
        });
        div()
            .flex()
            .gap(px(24.))
            .child(
                div()
                    .w(px(240.))
                    .h(px(440.))
                    .overflow_hidden()
                    .rounded(vrcx_0_native_kit::theme::radius_lg())
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.get("sidebar"))
                    .child(list),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .w(px(240.))
                    .px(px(6.))
                    .pt(px(4.))
                    .pb(px(10.))
                    .rounded(vrcx_0_native_kit::theme::radius_lg())
                    .border_1()
                    .border_color(p.get("border"))
                    .child(sidebar_message("No friends match the filter.", cx))
                    .child(sidebar_skeleton(
                        "sk-person",
                        SkeletonShape::Person { compact: false },
                        cx,
                    ))
                    .child(sidebar_skeleton("sk-entity", SkeletonShape::Entity, cx))
                    .child(sidebar_section_label("Joined", cx))
                    .child(sidebar_collection_row("Weekend crew", 4, cx))
                    .child(SidebarLinkRow::new("group-empty", "VRChat Japan - 0"))
                    .child(history_group_label("December 4", cx)),
            )
            .into_any_element()
    }

    /// `src/kit-gallery/virtualList.tsx`.
    fn virtual_list_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let header = || {
            virtual_cells(["Date".into(), "Type".into(), "User".into()])
                .h(px(32.))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("vrcx-0-table-header-foreground"))
        };
        let frame = |h: f32| {
            div()
                .flex()
                .flex_col()
                .h(px(h))
                .overflow_hidden()
                .rounded(vrcx_0_native_kit::theme::radius_lg())
                .border_1()
                .border_color(p.get("border"))
        };
        let footer = format!(
            "200 {} · {}",
            i18n::t("view.friend_log.rows", cx),
            i18n::t("common.no_more", cx)
        );
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .w(px(480.))
            .child(
                frame(360.).child(
                    VirtualList::new("vlist", &self.lists[0], |i, _, _| {
                        row_content(40.)
                            .child(virtual_cells(virtual_row(i)))
                            .into_any_element()
                    })
                    .header(32., header())
                    .striped(true)
                    .footer(footer)
                    .latest(i18n::t("view.friend_log.latest", cx), 3, true),
                ),
            )
            .child(
                frame(140.).child(
                    VirtualList::new("vlist-empty", &self.lists[1], |_, _, _| {
                        div().into_any_element()
                    })
                    .header(32., header())
                    .striped(true)
                    .empty("No entries match the filters."),
                ),
            )
            .child(
                // `minWidth={640}`: a fourth column, scrolled sideways.
                frame(200.).child(
                    VirtualList::new("vlist-wide", &self.lists[2], |i, _, _| {
                        row_content(40.)
                            .child(wide_cells(virtual_row(i), i))
                            .into_any_element()
                    })
                    .header(32., {
                        let cells = ["Date".into(), "Type".into(), "User".into()];
                        wide_cells(cells, usize::MAX)
                            .h(px(32.))
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.get("vrcx-0-table-header-foreground"))
                    })
                    .min_width(640.)
                    .striped(true)
                    .footer("20 entries"),
                ),
            )
            .into_any_element()
    }

    fn misc_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        let chips = ["Joins", "Leaves", "Status", "Avatar"]
            .into_iter()
            .enumerate()
            .map(|(i, label)| {
                let v = view.clone();
                Toggle::new(("chip", i), label)
                    .size(ToggleSize::Sm)
                    .muted()
                    .pressed(self.chips[i])
                    .on_change(move |on, _, cx| {
                        v.update(cx, |g, cx| {
                            g.chips[i] = on;
                            cx.notify();
                        })
                    })
            });
        let fields: Vec<(SharedString, SharedString)> = vec![
            ("Group".into(), "Favorites 1".into()),
            (
                "Worlds".into(),
                "The Great Pug, Black Cat, Midnight Rooftop".into(),
            ),
        ];
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(
                section("Toggle", cx)
                    .child(div().flex().items_center().gap(px(4.)).children(chips)),
            )
            .child(
                section("Breadcrumb", cx).child(
                    div()
                        .flex()
                        .min_w(px(0.))
                        .items_center()
                        .gap(px(6.))
                        .child(
                            Button::new("crumb-back", "")
                                .icon("arrow-left")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::IconSm),
                        )
                        .child(Breadcrumb::new(
                            "crumbs",
                            ["Ayla", "The Great Pug", "Black Cat"],
                        )),
                ),
            )
            .child(
                section("Item", cx).child(
                    Item::new()
                        .variant(ItemVariant::Outline)
                        .size(ItemSize::Sm)
                        .icon("shield-question-mark")
                        .title("Allow: move favorites")
                        .description("The assistant wants to change your account.")
                        .action(
                            Button::new("deny", "Deny")
                                .size(ButtonSize::Sm)
                                .variant(ButtonVariant::Outline),
                        )
                        .action(Button::new("approve", "Approve").size(ButtonSize::Sm))
                        .footer(field_list(&fields, cx)),
                ),
            )
            .into_any_element()
    }

    /// `page=calendar`: the date range filter's popover, held open.
    /// The app's nav sidebar (`AppNavMenuContent` + `AppNavFooter`),
    /// expanded and collapsed: the web's `?page=sidebar`.
    fn sidebar_page(&self, cx: &mut Context<Self>) -> AnyElement {
        const TOP: [(&str, &str); 7] = [
            ("Feed", "rss"),
            ("Friend Locations", "map-pin"),
            ("Game Log", "history"),
            ("Instance History", "text-search"),
            ("Current Players", "gamepad-2"),
            ("Search", "search"),
            ("View history", "footprints"),
        ];
        /// (label, icon) of a menu entry.
        type Entry = (&'static str, &'static str);
        const FOLDERS: [(&str, &str, [Entry; 4]); 2] = [
            (
                "Favorites",
                "star",
                [
                    ("Favorite Friends", "user-star"),
                    ("Saved Groups", "users-round"),
                    ("Favorite Worlds", "map-pinned"),
                    ("Favorite Avatars", "person-standing"),
                ],
            ),
            (
                "Social",
                "contact-round",
                [
                    ("Friend History", "logs"),
                    ("Friends", "user-round-check"),
                    ("Moderation", "shield-user"),
                    ("", ""),
                ],
            ),
        ];
        const BOTTOM: [(&str, &str); 5] = [
            ("Notifications", "bell"),
            ("My Avatars", "person-standing"),
            ("Activity", "activity"),
            ("Mutual Friend Graph", "waypoints"),
            ("Tools", "wrench"),
        ];
        // The active route: Favorite Worlds.
        let active = (0usize, 2usize);
        let entity = cx.entity();
        let rail = |side: usize, collapsed: bool| {
            let mut items: Vec<AnyElement> = TOP
                .iter()
                .enumerate()
                .map(|(i, (label, name))| {
                    SidebarMenuButton::new(("nav-top", side * 100 + i), *name, *label)
                        .collapsed(collapsed)
                        .into_any_element()
                })
                .collect();
            for (f, (label, name, children)) in FOLDERS.iter().enumerate() {
                let open = self.nav_open[f];
                let e = entity.clone();
                let button = SidebarMenuButton::new(("nav-folder", side * 100 + f), *name, *label)
                    .folder(open)
                    .active(active.0 == f)
                    .collapsed(collapsed)
                    .on_click(move |_, cx| {
                        e.update(cx, |g, cx| {
                            g.nav_open[f] = !g.nav_open[f];
                            cx.notify();
                        })
                    });
                let sub = (open && !collapsed).then(|| {
                    let subs = children
                        .iter()
                        .enumerate()
                        .filter(|(_, (l, _))| !l.is_empty())
                        .map(|(i, (l, n))| {
                            SidebarMenuSubButton::new(("nav-sub", side * 100 + f * 10 + i), *n, *l)
                                .active(active == (f, i))
                                .into_any_element()
                        });
                    sidebar_menu_sub(subs, cx)
                });
                items.push(sidebar_folder(button, sub));
            }
            items.extend(BOTTOM.iter().enumerate().map(|(i, (label, name))| {
                SidebarMenuButton::new(("nav-bottom", side * 100 + i), *name, *label)
                    .notified(i == 0)
                    .collapsed(collapsed)
                    .into_any_element()
            }));
            let footer = [
                SidebarMenuButton::new(("nav-settings", side), "settings", "Settings")
                    .collapsed(collapsed)
                    .into_any_element(),
                SidebarMenuButton::new(
                    ("nav-toggle", side),
                    "panel-left",
                    if collapsed {
                        "Expand Navigation"
                    } else {
                        "Collapse Navigation"
                    },
                )
                .collapsed(collapsed)
                .into_any_element(),
            ];
            div().h(px(760.)).child(
                Sidebar::new(("nav", side))
                    .collapsed(collapsed)
                    .content(items)
                    .footer(footer),
            )
        };
        div()
            .flex()
            .items_start()
            .gap(px(24.))
            .child(rail(0, false))
            .child(rail(1, true))
            .into_any_element()
    }

    fn range_filter_page(&self, _: &mut Context<Self>) -> AnyElement {
        let state = self.calendars[0].clone();
        let trigger = Button::new("range-trigger", "")
            .icon("calendar-range")
            .variant(ButtonVariant::Secondary)
            .size(ButtonSize::IconXs);
        div()
            .flex()
            .w(px(480.))
            .justify_end()
            .child(
                Popover::new("range", trigger)
                    .fit()
                    .align(Align::End)
                    .default_open(true)
                    .content(move |_, _, cx| {
                        let p = theme(cx).palette().clone();
                        let label = match state.read(cx).selection() {
                            Selection::Range(Some(r)) => format!(
                                "{} - {}",
                                r.from.map_or("...".into(), |d| d.to_string()),
                                r.to.map_or("...".into(), |d| d.to_string())
                            ),
                            _ => "... - ...".into(),
                        };
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(Calendar::new("range-calendar", &state))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(16.))
                                    .px(px(12.))
                                    .pb(px(12.))
                                    .child(
                                        div()
                                            .text_size(px(text::XS))
                                            .line_height(px(text::XS_LINE))
                                            .text_color(p.get("muted-foreground"))
                                            .child(label),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(8.))
                                            .child(
                                                Button::new("range-clear", "Clear")
                                                    .variant(ButtonVariant::Outline)
                                                    .size(ButtonSize::Sm),
                                            )
                                            .child(
                                                Button::new("range-confirm", "Confirm")
                                                    .size(ButtonSize::Sm),
                                            ),
                                    ),
                            )
                    }),
            )
            .into_any_element()
    }

    /// `page=calendar-locales`: single-day calendars in en-US, ja and zh-CN
    /// (captions and weekday names), each `rounded-md border`, stacked.
    fn calendar_locales_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(16.))
            .children(self.calendars[2..].iter().enumerate().map(|(i, state)| {
                div()
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("border"))
                    .child(Calendar::new(("cal-locale", i), state))
            }))
            .into_any_element()
    }

    /// `page=datetime`: the date-time range picker, held open on Dec 1-3
    /// with 15-minute steps (the game log's).
    fn date_time_page(&self, _: &mut Context<Self>) -> AnyElement {
        use vrcx_0_native_kit::date_time_range::{
            DateTimeRangePicker, DateTimeRangeValue, PickerLabels,
        };
        let day = |d: u32| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let value = DateTimeRangeValue {
            from: day(1).and_hms_opt(0, 0, 0),
            to: day(3).and_hms_milli_opt(23, 59, 59, 999),
        };
        let labels = PickerLabels {
            placeholder: "Date range".into(),
            start: "Start time".into(),
            end: "End time".into(),
            clear: "Clear".into(),
            confirm: "Confirm".into(),
        };
        div()
            .flex()
            .child(
                DateTimeRangePicker::new("datetime", value, labels, day(6), |state| {
                    Button::new("dt-trigger", state.label.clone())
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                })
                .format(|d| d.format("%b %-d %H:%M").to_string())
                .minute_step(15)
                .max_days(31)
                .disabled_after(day(6))
                .default_open(true),
            )
            .into_any_element()
    }

    /// The web page's `?page=` layouts, overlays held open.
    fn page(&self, page: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match page {
            "forms" => self.forms(cx).into_any_element(),
            "layout" => layout_page(cx).into_any_element(),
            // `src/kit-gallery/table.tsx`: `flex h-[600px] flex-col gap-3`.
            "table" => div()
                .h(px(600.))
                .flex()
                .child(
                    DataTable::new("log", &self.log)
                        .page_sizes([10, 25, 50])
                        .size_full(),
                )
                .into_any_element(),
            "table-states" => {
                let selected = log_rows(2)[1].0[0].clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(
                        DataTable::new("states-a", &self.states[0])
                            .unpaginated()
                            .selected(move |r| r.0[0] == selected)
                            .expandable(|r, _, _| {
                                format!("Joined from {}", r.0[3]).into_any_element()
                            }),
                    )
                    .child(
                        DataTable::new("states-b", &self.states[1])
                            .unpaginated()
                            .striped(true),
                    )
                    .child(
                        DataTable::new("states-c", &self.states[2])
                            .unpaginated()
                            .empty_text("No entries"),
                    )
                    .into_any_element()
            }
            // Table parts: the toolbar's column menu (held open), a table
            // built from the plain parts, and pagination on its own.
            "table-parts" => {
                let widths = [120., 110., 160.];
                let heads = ["Date", "Type", "User"];
                let rows = log_rows(3);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div().flex().justify_end().children(
                            table_column_visibility_menu("cols", &self.log, cx)
                                .map(|m| m.default_open(true)),
                        ),
                    )
                    .child(
                        table_surface()
                            .border_1()
                            .border_color(theme(cx).palette().get("border"))
                            .rounded(px(8.))
                            .child(table_header_row(cx).children(heads.iter().zip(widths).map(
                                |(h, w)| table_head(cx).w(px(w)).child(header_label(*h, cx)),
                            )))
                            .children(rows.iter().enumerate().map(|(i, r)| {
                                table_row(("part-row", i), i == 1, cx).children(
                                    widths
                                        .iter()
                                        .enumerate()
                                        .map(|(c, w)| table_cell(cx).w(px(*w)).child(r.0[c].clone())),
                                )
                            }))
                            .child(table_empty_row("No entries", cx)),
                    )
                    .child(
                        Pagination::new("pages", 1, 7)
                            .page_size(25, vec![10, 25, 50], |_, _, _| {})
                            .on_previous(|_, _| {})
                            .on_next(|_, _| {}),
                    )
                    .into_any_element()
            }
            // Entity dialog scaffold: the overview rail, underline tabs with
            // the actions menu, an info grid and fact rows; `entity-json`
            // shows the raw JSON tab.
            "entity-dialog" | "entity-actions" | "entity-json" => {
                let tab = if page == "entity-json" { "json" } else { "info" };
                let open = page == "entity-actions";
                let rail = EntityOverviewCard::new()
                    .media(
                        div()
                            .h(px(120.))
                            .rounded(px(8.))
                            .bg(theme(cx).palette().get("muted")),
                    )
                    .child(
                        entity_fact_list(cx)
                            .child(EntityFactRow::new("Joined").value("2021-04-02"))
                            .child(EntityFactRow::new("Language").value(""))
                            .child(entity_link_fact_row(
                                "link",
                                LinkFact {
                                    link: "https://www.twitter.com/someone/status/12345678".into(),
                                    host: "twitter.com".into(),
                                    path: "/someone/status\u{2026}".into(),
                                    favicon: Some("https://icons.duckduckgo.com/ip2/x.com.ico".into()),
                                    monochrome: false,
                                },
                                |_, _, _| {},
                                |_, _, _| {},
                                cx,
                            )),
                    );
                let actions = EntityActionDropdown::new("more")
                    .indicator(true)
                    .default_open(open)
                    .entry(entity_action_item("Refresh").icon("refresh-cw"))
                    .entry(
                        entity_action_item("Open cache")
                            .icon("folder-open")
                            .trailing_text("12.4 MB"),
                    )
                    .entry(entity_action_item("Invite").icon("send").trailing_icon("clock"))
                    .entry(vrcx_0_native_kit::overlay::MenuEntry::Separator)
                    .entry(entity_action_sub(
                        "Moderation",
                        [
                            entity_action_item("Block").icon("ban").destructive(),
                            entity_action_item("Mute").icon("eye-off"),
                        ],
                    ).icon("shield"))
                    .entry(entity_action_item("Delete").icon("trash-2").destructive());
                let body = if tab == "json" {
                    entity_dialog_tab_content("json", window, cx).child(EntityRawJson::new(
                        "raw",
                        serde_json::json!({
                            "displayName": "Ayla",
                            "id": "usr_00000000-0000-0000-0000-000000000000",
                            "$online": true,
                            "tags": ["system_trust_basic", "language_eng"],
                            "badges": [],
                            "bio": "Hello",
                            "isFriend": true,
                            "last_login": 1.5e9,
                            "note": null,
                            "presence": { "status": "active", "world": "wrld_1" }
                        })
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                    ))
                } else {
                    entity_dialog_tab_content("info", window, cx).child(
                        entity_info_sections()
                            .child(entity_info_section(
                                "Profile",
                                EntityInfoGrid::new("grid-a")
                                    .block(EntityInfoBlock::new("b1", "Status").value("Active"))
                                    .block(
                                        EntityInfoBlock::new("b2", "Last seen")
                                            .value("2 hours ago")
                                            .hint("12/05 21:03"),
                                    )
                                    .block(EntityInfoBlock::new("b3", "Pronouns").value(""))
                                    .block(
                                        EntityInfoBlock::new("b4", "Home world")
                                            .value("The Great Pug")
                                            .on_click(|_, _| {}),
                                    )
                                    .block(
                                        EntityInfoBlock::new("b5", "User ID")
                                            .value("usr_00000000-0000-0000-0000-000000000000")
                                            .mono(true)
                                            .wide(),
                                    )
                                    .item(vrcx_0_native_kit::entity_dialog::GridSpan::Full, {
                                        let memo = window.use_keyed_state("memo", cx, |w, cx| {
                                            vrcx_0_native_kit::input::quiet_textarea_state(
                                                "Click to add a memo",
                                                "Met at the rooftop event",
                                                w,
                                                cx,
                                            )
                                        });
                                        let memo = memo.read(cx).clone();
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.))
                                            .py(px(6.))
                                            .child(
                                                div()
                                                    .text_size(px(13.))
                                                    .text_color(theme(cx).palette().get("muted-foreground"))
                                                    .child("Memo"),
                                            )
                                            .child(vrcx_0_native_kit::input::quiet_text_area(
                                                &memo, false, window, cx,
                                            ))
                                    })
                                    .block(
                                        EntityInfoBlock::new("b6", "Bio")
                                            .value("A long bio that takes the whole row of the grid.")
                                            .full(),
                                    ),
                                cx,
                            ))
                            .child(entity_info_section(
                                "Activity",
                                EntityInfoGrid::new("grid-b")
                                    .block(EntityInfoBlock::new("c1", "Time together").value("31h"))
                                    .block(EntityInfoBlock::new("c2", "Joins").value("128")),
                                cx,
                            )),
                    )
                };
                entity_dialog_scaffold()
                    .h(px(640.))
                    .child(EntityDialogTwoColumnLayout::new(
                        "two",
                        rail,
                        EntityDialogTabs::new("tabs", tab)
                            .tab("info", "Info")
                            .tab("worlds", "Worlds")
                            .tab("json", "JSON")
                            .actions(actions)
                            .child(body),
                    ).rail_width(260.))
                    .into_any_element()
            }
            // Tiles: plain and selected shells, selectable tiles in each
            // state, a deferred context menu, and a dialog error.
            "tiles" => {
                use vrcx_0_native_kit::tile::{
                    dialog_error_state, tile_label, SelectableTile, TilePreview, TileShell,
                };
                let shell = |id: &'static str, selected: bool, cx: &App| {
                    div().w(px(160.)).h(px(110.)).child(
                        TileShell::new(id, selected, cx)
                            .on_activate(|_, _| {})
                            .flex()
                            .flex_col()
                            .p(px(10.))
                            .gap(px(4.))
                            .child(div().text_size(px(14.)).child("World"))
                            .child(tile_label("Midnight Rooftop")),
                    )
                };
                let st = |id: &'static str, label: &'static str| {
                    SelectableTile::new(id, label, TilePreview::Icon("palette".into()))
                        .on_click(|_, _| {})
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(
                        div()
                            .flex()
                            .gap(px(16.))
                            .child(shell("shell-a", false, cx))
                            .child(shell("shell-b", true, cx))
                            .child(div().w(px(160.)).h(px(110.)).child(
                                vrcx_0_native_kit::overlay::ContextMenu::deferred(
                                    "deferred",
                                    TileShell::new("shell-c", false, cx)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child("Right-click"),
                                    |_, _| {
                                        vec![
                                            MenuItem::new("Built on open").into(),
                                            MenuItem::new("Remove").destructive().into(),
                                        ]
                                    },
                                )
                                .fill()
                                .width(180.),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(12.))
                            .children([
                                div().w(px(96.)).child(st("t1", "Default")).into_any_element(),
                                div().w(px(96.)).child(st("t2", "Current").current(true)).into_any_element(),
                                div().w(px(96.)).child(st("t3", "Locked").locked(true, true).hint("Supporter")).into_any_element(),
                                div().w(px(96.)).child(st("t4", "Busy").busy(true)).into_any_element(),
                                div().w(px(96.)).child(st("t5", "Labelled").show_label(true).badge("NEW")).into_any_element(),
                                div().w(px(96.)).child(SelectableTile::new("t6", "Empty", TilePreview::Empty { fallback_icon: true }).on_click(|_, _| {})).into_any_element(),
                            ]),
                    )
                    .child(div().w(px(420.)).child(dialog_error_state(
                        "Couldn't load previous instances. Try again later.",
                        cx,
                    )))
                    .into_any_element()
            }
            // Avatar groups: the Game Log's sessions (size-5, -space-x-1),
            // the wear summary (size-8 with a +N count) and mutual friends.
            "avatar-group" => {
                use vrcx_0_native_kit::components::{
                    avatar_fallback, avatar_group_count, AvatarGroup, AvatarSize,
                };
                let names = ["KI", "MO", "PE", "BC", "RR"];
                let small = names.iter().fold(AvatarGroup::new().overlap(4.), |g, n| {
                    g.child(div().size(px(20.)).child(avatar_fallback(*n, AvatarSize::Sm, cx)))
                });
                let wear = names[..3]
                    .iter()
                    .fold(AvatarGroup::new(), |g, n| {
                        g.child(avatar_fallback(*n, AvatarSize::Default, cx))
                    })
                    .child(avatar_group_count("+4", AvatarSize::Default, cx));
                let mutual = names.iter().fold(AvatarGroup::new().overlap(6.), |g, n| {
                    g.child(avatar_fallback(*n, AvatarSize::Sm, cx))
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(small)
                    .child(wear)
                    .child(mutual)
                    .into_any_element()
            }
            // Chip comboboxes: the profile's languages (a dropdown list)
            // and the friend picker (`inline open`, chips capped at max-h-24).
            "chips" => {
                use vrcx_0_native_kit::chips_combobox::ChipsCombobox;
                div()
                    .relative()
                    .h(px(900.))
                    .flex()
                    .gap(px(48.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(320.))
                            .child(ChipsCombobox::new("langs", &self.chip_boxes[0])),
                    )
                    // Near the window's bottom: the list opens upward.
                    .child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .w(px(320.))
                            .child(ChipsCombobox::new("langs-low", &self.chip_boxes[0])),
                    )
                    .child(
                        div().flex_none().w(px(320.)).child(
                            ChipsCombobox::new("friends", &self.chip_boxes[1])
                                .inline()
                                .max_chips_height(96.)
                                .list_height(200.)
                                .remove_label("Remove"),
                        ),
                    )
                    .into_any_element()
            }
            // Timeline: reui's default geometry, and the user dialog's
            // friendship history (smaller dots on a closer axis).
            "timeline" => {
                use vrcx_0_native_kit::timeline::{
                    timeline_date, timeline_title, Timeline, TimelineGeometry,
                };
                let entries = [
                    ("Friend", "Dec 5, 2026"),
                    ("Display name", "Nov 30, 2026"),
                    ("Unfriend", "Oct 2, 2026"),
                ];
                let mut a = Timeline::new(2);
                let mut b = Timeline::new(0).geometry(TimelineGeometry {
                    indent: 20.,
                    gap: 12.,
                    indicator_size: 8.,
                    indicator_top: 4.,
                    axis: -14.,
                    line_top: 14.,
                    line_trim: 12.,
                    ..Default::default()
                });
                for (title, date) in entries {
                    a = a.item(div().child(timeline_date(date, cx)).child(timeline_title(title)));
                    b = b.item(
                        div()
                            .child(timeline_title(title).text_size(px(13.)))
                            .child(timeline_date(date, cx).mt(px(2.)).mb_0()),
                    );
                }
                div()
                    .flex()
                    .gap(px(48.))
                    .child(div().w(px(240.)).child(a))
                    .child(div().w(px(240.)).child(b))
                    .into_any_element()
            }
            // The log filter menu on each row (right-click a row with
            // `--drag "r:x,y"`).
            "table-filter" | "table-compact" => div()
                .h(px(600.))
                .flex()
                .child(
                    DataTable::new("log", &self.log)
                        .page_sizes([10, 25, 50])
                        .row_menu(|r: &LogRow, cx| {
                            let commands = LogFilterCommands {
                                only_user: Some(Rc::new(|_, _, _| {})),
                                add_user_to_scope: Some(Rc::new(|_, _, _| {})),
                                only_type: Some(Rc::new(|_, _, _| {})),
                                exclude_type: Some(Rc::new(|_, _, _| {})),
                                ..LogFilterCommands::default()
                            };
                            log_filter_entries(
                                &LogFilterTarget {
                                    user_id: format!("usr_{}", r.0[2]),
                                    user_name: r.0[2].to_string(),
                                    kind: r.0[1].to_string(),
                                    ..LogFilterTarget::default()
                                },
                                &commands,
                                cx,
                            )
                        })
                        .size_full(),
                )
                .into_any_element(),
            // Native only: 10,000 rows in one virtual list.
            "long" => div()
                .h(px(600.))
                .flex()
                .child(DataTable::new("long", &self.long).virtualized().size_full())
                .into_any_element(),
            "dialog" => edit_note(&self.dialog).into_any_element(),
            "collapsible" => {
                let view = cx.entity();
                let section = |i: usize, title: &'static str, count: usize| {
                    let v = view.clone();
                    CollapsibleSection::new(("section", i), title, self.sections[i])
                        .count(count)
                        .content(
                            text_sm_div()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .px(px(8.))
                                .py(px(4.))
                                .child("Ayla")
                                .child("Dax")
                                .child("Gus"),
                        )
                        .on_toggle(move |open, _, cx| {
                            v.update(cx, |g, cx| {
                                g.sections[i] = open;
                                cx.notify();
                            })
                        })
                };
                div()
                    .w(px(280.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(section(0, "Online", 3))
                    .child(section(1, "Offline", 12))
                    .into_any_element()
            }
            "sheet" => Sheet::new(&self.sheet, "Filters")
                .description("Choose what the feed shows.")
                .body(text_sm_div().child(
                    "Status changes, locations and avatar changes from friends you favourited.",
                ))
                .footer(Button::new("sheet-reset", "Reset").variant(ButtonVariant::Outline))
                .footer(Button::new("sheet-apply", "Apply"))
                .into_any_element(),
            "resizable" => {
                let p = theme(cx).palette().clone();
                let pane = |label: &'static str| {
                    text_sm_div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(px(24.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label)
                };
                ResizablePanelGroup::new("split", &self.split[0])
                    .w(px(500.))
                    .h(px(240.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(p.get("border"))
                    .panel(pane("Friends"))
                    .handle(true)
                    .panel(
                        ResizablePanelGroup::new("split-inner", &self.split[1])
                            .vertical()
                            .panel(pane("Profile"))
                            .handle(false)
                            .panel(pane("Activity")),
                    )
                    .into_any_element()
            }
            "toast" => Toasts::new(&self.toaster).into_any_element(),
            "command" => Command::new(&self.command)
                .bordered()
                .w(px(400.))
                .into_any_element(),
            "combobox" => Combobox::new("world", &self.combobox)
                .width(240.)
                .empty_text("No worlds found.")
                .into_any_element(),
            "misc" => self.misc_page(cx),
            "toolbar" => self.toolbar_page(window, cx),
            "calendar" => self.range_filter_page(cx),
            "calendar-locales" => self.calendar_locales_page(cx),
            "tooltips" => tooltips_page(cx),
            "sortable-list" => role_list(&self.sorts[0], cx),
            "sortable-keys" => role_list(&self.sorts[4], cx),
            "sortable-grid" => tile_grid(&self.sorts[1], cx),
            "sortable-columns" => columns_row(&self.sorts[2], cx),
            "sortable-drop" => drop_page(&self.sorts[3], cx),
            "dashed-borders" => dashed_page(cx),
            "sortable-scroll" => div()
                .id("sortable-scroll")
                .h(px(200.))
                .w(px(288.))
                .overflow_y_scroll()
                .track_scroll(&self.sort_scroll)
                .child(role_list(&self.sorts[5], cx))
                .into_any_element(),
            "secret-input" => div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .w(px(256.))
                .child(SecretInput::new("secret-0", &self.secrets[0]))
                .child(SecretInput::new("secret-1", &self.secrets[1]))
                .child(SecretInput::new("secret-2", &self.secrets[2]))
                .child(SecretInput::new("secret-3", &self.secrets[3]).disabled(true))
                .into_any_element(),
            "text-menu" => div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .w(px(256.))
                .child(TextInput::new(&self.secrets[4]))
                .child(SecretInput::new("secret-5", &self.secrets[5]))
                .into_any_element(),
            "sidebar" => self.sidebar_page(cx),
            "code" => code_page(cx),
            "images" => images_page(cx),
            "virtual-list" => self.virtual_list_page(cx),
            "sidebar-list" => self.sidebar_list_page(cx),
            "chat" => div()
                .flex()
                .flex_col()
                .gap(px(24.))
                .w(px(480.))
                .child(message(
                    true,
                    [Bubble::new(BubbleVariant::User)
                        .end()
                        .paragraph("Which of my friends are in public instances right now?")
                        .into_any_element()],
                ))
                .child(message(
                    false,
                    [Bubble::new(BubbleVariant::Ghost)
                        .paragraph(
                            "Three friends are in public instances: Ayla and Black Cat are in The Great Pug, and Mochi is in Midnight Rooftop.",
                        )
                        .paragraph("The Great Pug has 18 of 32 players.")
                        .into_any_element()],
                ))
                .child(message(
                    false,
                    [Bubble::new(BubbleVariant::Destructive)
                        .paragraph("The request timed out. Try again.")
                        .into_any_element()],
                ))
                .into_any_element(),
            "menubar" => title_bar(false, cx),
            "menubar-help" => title_bar(true, cx),
            "datetime" => self.date_time_page(cx),
            "otp" => div()
                .flex()
                .flex_col()
                .gap(px(24.))
                .child(section("Two-factor code (focused)", cx).child(InputOtp::new("otp-2fa", &self.otp[0])))
                .child(
                    section("Recovery code", cx)
                        .child(InputOtp::new("otp-recovery", &self.otp[1]).groups([4, 4])),
                )
                .child(
                    section("Lock code", cx)
                        .child(InputOtp::new("otp-lock", &self.otp[2]).masked().large()),
                )
                .into_any_element(),
            "alert" => unfriend(&self.alert).into_any_element(),
            _ => div()
                .relative()
                .h(px(940.))
                .child(at(
                    24.,
                    56.,
                    Tooltip::new(
                        "tip",
                        Button::new("tip-b", "Tooltip").variant(ButtonVariant::Outline),
                        "Copy the world link",
                    )
                    .open(true),
                ))
                .child(at(
                    24.,
                    120.,
                    friend_menu(DropdownMenu::new(
                        "menu",
                        Button::new("menu-b", "Menu").variant(ButtonVariant::Outline),
                    ))
                    .default_open(true),
                ))
                .child(at(
                    300.,
                    120.,
                    Select::new("status", STATUSES, 2, 160.).default_open(true),
                ))
                .child(at(
                    24.,
                    480.,
                    instance_popover(Popover::new(
                        "pop",
                        Button::new("pop-b", "Popover").variant(ButtonVariant::Outline),
                    ))
                    .default_open(true),
                ))
                .child(at(
                    24.,
                    700.,
                    friend_card(HoverCard::new(
                        "card",
                        Button::new("card-b", "Hover card").variant(ButtonVariant::Link),
                    ))
                    .open(true),
                ))
                .into_any_element(),
        }
    }

    /// `?page=forms`: field, input group, number field, slider.
    fn forms(&self, cx: &mut Context<Self>) -> gpui::Div {
        let view = cx.entity();
        let [name, port, search, url, count, players] = &self.form;
        let muted = theme(cx).palette().get("muted-foreground");
        div()
            .flex()
            .flex_col()
            .w(px(320.))
            .gap(px(32.))
            .child(
                field_group()
                    .child(
                        field()
                            .child(label("Display name", cx))
                            .child(TextInput::new(name))
                            .child(field_description("Shown to your friends.", cx)),
                    )
                    .child(
                        field()
                            .child(label("Port", cx))
                            .child(TextInput::new(port).invalid(true))
                            .child(field_error("Use a port below 65536.", cx)),
                    )
                    .child(
                        field_row()
                            .child(Switch::new("f-start", self.start_with_windows).on_change(
                                move |on, _, cx| {
                                    view.update(cx, |g, cx| {
                                        g.start_with_windows = on;
                                        cx.notify();
                                    })
                                },
                            ))
                            .child(label("Start with Windows", cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(TextInput::new(search).prefix(addon_icon("search", cx)))
                    .child(
                        TextInput::new(url)
                            .prefix(addon_text("https://", cx))
                            .suffix(
                                Button::new("copy", "")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::IconXs)
                                    .icon("copy")
                                    .text_color(muted),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(24.))
                    .child(NumberField::new("count", count))
                    .child(
                        NumberField::new("players", players)
                            .min(1.)
                            .max(80.)
                            .scrub_label("Players"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(Slider::new("volume", [40.]))
                    .child(Slider::new("range", [20., 80.])),
            )
    }

    /// Overlays to try: hover, click, right-click, keyboard.
    fn overlays(&self, cx: &mut Context<Self>) -> gpui::Div {
        let view = cx.entity();
        let (dialog, alert) = (self.dialog.clone(), self.alert.clone());
        let p = theme(cx).palette().clone();
        section("Overlays (try them)", cx)
            .child(
                row()
                    .child(Tooltip::new(
                        "i-tip",
                        Button::new("i-tip-b", "Tooltip").variant(ButtonVariant::Outline),
                        "Copy the world link",
                    ))
                    .child(friend_menu(DropdownMenu::new(
                        "i-menu",
                        Button::new("i-menu-b", "Menu").variant(ButtonVariant::Outline),
                    )))
                    .child(
                        Select::new("i-status", STATUSES, self.status, 160.).on_change(
                            move |i, _, cx| {
                                view.update(cx, |g, cx| {
                                    g.status = i;
                                    cx.notify();
                                })
                            },
                        ),
                    )
                    .child(instance_popover(Popover::new(
                        "i-pop",
                        Button::new("i-pop-b", "Popover").variant(ButtonVariant::Outline),
                    )))
                    .child(friend_card(HoverCard::new(
                        "i-card",
                        Button::new("i-card-b", "Hover card").variant(ButtonVariant::Link),
                    )))
                    .child(
                        Button::new("i-dialog", "Dialog")
                            .variant(ButtonVariant::Outline)
                            .on_click(move |_, w, cx| dialog.open(w, cx)),
                    )
                    .child(
                        Button::new("i-alert", "Alert dialog")
                            .variant(ButtonVariant::Outline)
                            .on_click(move |_, w, cx| alert.open(w, cx)),
                    ),
            )
            .child(
                ContextMenu::new(
                    "i-context",
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(72.))
                        .rounded(px(10.))
                        .border_1()
                        .border_dashed()
                        .border_color(p.get("border"))
                        .text_color(p.get("muted-foreground"))
                        .child("Right-click here"),
                )
                .label("World")
                .entry(MenuItem::new("Copy link").shortcut("Ctrl C"))
                .entry(MenuItem::new("Open in browser"))
                .separator()
                .entry(MenuItem::new("Remove from favorites").destructive()),
            )
            .child(edit_note(&self.dialog))
            .child(unfriend(&self.alert))
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let p = t.palette().clone();
        let dark = t.is_dark();
        let view = cx.entity();

        let mode_bar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(24.))
            .py(px(10.))
            .border_b_1()
            .border_color(p.get("border"))
            .child(
                Tabs::new("mode", ["Light", "Dark"])
                    .selected(usize::from(dark))
                    .on_select(|index, window, cx| {
                        set_mode(
                            if index == 1 { Mode::Dark } else { Mode::Light },
                            Some(window),
                            cx,
                        );
                    }),
            );

        let v = view.clone();
        let switches = (0..4).map(|i| {
            let v = v.clone();
            Switch::new(("switch", i), self.switches[i])
                .disabled(i == 2)
                .size(if i == 3 {
                    SwitchSize::Sm
                } else {
                    SwitchSize::Default
                })
                .on_change(move |on, _, cx| {
                    v.update(cx, |g, cx| {
                        g.switches[i] = on;
                        cx.notify();
                    })
                })
        });
        let checks = (0..3).map(|i| {
            let v = view.clone();
            Checkbox::new(("check", i), self.checks[i])
                .disabled(i == 2)
                .on_change(move |on, _, cx| {
                    v.update(cx, |g, cx| {
                        g.checks[i] = on;
                        cx.notify();
                    })
                })
        });
        let tab_view = view.clone();
        let toggle_view = view.clone();

        let specimens = div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                section("Button", cx).child(
                    row()
                        .child(Button::new("b1", "Default"))
                        .child(Button::new("b2", "Outline").variant(ButtonVariant::Outline))
                        .child(Button::new("b3", "Secondary").variant(ButtonVariant::Secondary))
                        .child(Button::new("b4", "Ghost").variant(ButtonVariant::Ghost))
                        .child(Button::new("b5", "Destructive").variant(ButtonVariant::Destructive))
                        .child(Button::new("b6", "Link").variant(ButtonVariant::Link)),
                ),
            )
            .child(
                section("Button sizes", cx).child(
                    row()
                        .child(Button::new("s1", "Extra small").size(ButtonSize::Xs))
                        .child(Button::new("s2", "Small").size(ButtonSize::Sm))
                        .child(Button::new("s3", "Default"))
                        .child(Button::new("s4", "Large").size(ButtonSize::Lg))
                        .child(Button::new("s5", "Disabled").disabled(true))
                        .child(
                            Button::new("s6", "Disabled")
                                .variant(ButtonVariant::Outline)
                                .disabled(true),
                        ),
                ),
            )
            .child(
                section("Badge", cx).child(
                    row()
                        .child(Badge::new("Default"))
                        .child(Badge::new("Secondary").variant(BadgeVariant::Secondary))
                        .child(Badge::new("Destructive").variant(BadgeVariant::Destructive))
                        .child(Badge::new("Outline").variant(BadgeVariant::Outline)),
                ),
            )
            .child(
                section("Input", cx).child(
                    row()
                        .child(text_input(&self.search, Some(176.), false, window, cx))
                        .child(text_input(&self.filled, Some(176.), false, window, cx))
                        .child(text_input(&self.disabled, Some(176.), true, window, cx)),
                ),
            )
            .child(section("Textarea", cx).child(text_area(&self.note, window, cx)))
            .child(
                section("Switch and checkbox", cx).child(row().children(switches).children(checks)),
            )
            .child(
                section("Select", cx).child(
                    row()
                        .child(SelectTrigger::new("sel1", "Online", 160.))
                        .child(SelectTrigger::new("sel2", "Online", 160.).small()),
                ),
            )
            .child(
                section("Tabs", cx).child(
                    row().child(
                        Tabs::new("tabs", ["Friends", "Worlds", "Avatars"])
                            .selected(self.tab)
                            .on_select(move |i, _, cx| {
                                tab_view.update(cx, |g, cx| {
                                    g.tab = i;
                                    cx.notify();
                                })
                            }),
                    ),
                ),
            )
            .child(
                section("Toggle group", cx).child(
                    row().child(
                        ToggleGroup::new("toggle", ["Day", "Week", "Month"])
                            .selected(self.toggle)
                            .on_select(move |i, _, cx| {
                                toggle_view.update(cx, |g, cx| {
                                    g.toggle = if g.toggle == Some(i) { None } else { Some(i) };
                                    cx.notify();
                                })
                            }),
                    ),
                ),
            )
            .child(
                section("Progress, spinner, skeleton", cx).child(
                    row()
                        .child(progress(40., 160., cx))
                        .child(spinner("spin", cx))
                        .child(skeleton("sk1", 96., 16., false, cx))
                        .child(skeleton("sk2", 32., 32., true, cx)),
                ),
            )
            .child(
                section("Avatar and kbd", cx).child(
                    row()
                        .child(avatar_fallback("AB", AvatarSize::Sm, cx))
                        .child(avatar_fallback("AB", AvatarSize::Default, cx))
                        .child(avatar_fallback("AB", AvatarSize::Lg, cx))
                        .child(
                            div()
                                .flex()
                                .gap(px(4.))
                                .child(kbd("Ctrl", cx))
                                .child(kbd("K", cx)),
                        ),
                ),
            )
            .child(separator(cx))
            .child(section("Card", cx).child(card(
                "Card title",
                "A short description under the title.",
                div().child("Card content goes here."),
                cx,
            )))
            .child(
                section("Alert", cx)
                    .child(alert(
                        "Session restored",
                        "You were signed in again automatically.",
                        AlertVariant::Default,
                        cx,
                    ))
                    .child(alert(
                        "Session expired",
                        "Sign in again to continue.",
                        AlertVariant::Destructive,
                        cx,
                    )),
            )
            .child(self.overlays(cx));

        if let Some(page) = self.page.clone() {
            return div()
                .size_full()
                .font_family(FONT)
                .font_features(text_features(&[]))
                .text_size(px(text::BASE))
                .bg(p.get("background"))
                .text_color(p.get("foreground"))
                .child(
                    div()
                        .w(px(if page == "toolbar" { 1100. } else { 560. }))
                        .p(px(24.))
                        .child(self.page(&page, window, cx)),
                )
                .into_any_element();
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(FONT)
            .font_features(text_features(&[]))
            .text_size(px(text::BASE))
            .bg(p.get("background"))
            .text_color(p.get("foreground"))
            .child(mode_bar)
            .child(
                div()
                    .id("scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().w(px(560.)).p(px(24.)).child(specimens)),
            )
            .into_any_element()
    }
}

/// The argument after `flag`.
fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = if args.iter().any(|a| a == "--dark") {
        Mode::Dark
    } else {
        Mode::Light
    };
    let scroll: f32 = flag_value(&args, "--scroll")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.);
    let tabs: usize = flag_value(&args, "--tab")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    // `--tab N` and `--keys "tab right enter"`: keystrokes pressed after the
    // first frame, one per frame, to see focus states in a screenshot.
    let mut keys: Vec<String> = vec!["tab".to_string(); tabs];
    if let Some(list) = flag_value(&args, "--keys") {
        keys.extend(list.split_whitespace().map(str::to_string));
    }
    // `--drag "200,400>240,400"`: left-button drags in window pixels, after
    // the keys, to check scrubbing and sliders without a mouse.
    // (right click, held, from, to)
    type Drag = (bool, bool, (f32, f32), (f32, f32));
    let drags: Vec<Drag> = flag_value(&args, "--drag")
        .map(|list| {
            list.split(';')
                .filter_map(|d| {
                    let pt = |s: &str| -> Option<(f32, f32)> {
                        let (x, y) = s.split_once(',')?;
                        Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
                    };
                    if let Some(at) = d.trim().strip_prefix("r:") {
                        let at = pt(at)?;
                        return Some((true, false, at, at));
                    }
                    // `m:x,y`: the pointer moves there, no button.
                    if let Some(at) = d.trim().strip_prefix("m:") {
                        let at = pt(at)?;
                        return Some((false, true, at, (f32::NAN, f32::NAN)));
                    }
                    let (held, d) = match d.trim().strip_suffix('!') {
                        Some(d) => (true, d),
                        None => (false, d),
                    };
                    let (a, b) = d.split_once('>')?;
                    Some((false, held, pt(a)?, pt(b)?))
                })
                .collect()
        })
        .unwrap_or_default();
    let page = flag_value(&args, "--page").cloned();
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            vrcx_0_native_kit::init(mode, cx);
            if page.as_deref() == Some("table-compact") {
                cx.set_global(TableDensity { compact: true });
            }
            // `--page` matches the web capture's window (820x1000 outside, Chrome).
            let (w, h) = if page.as_deref() == Some("toolbar") {
                (1150., 620.)
            } else if page.is_some() {
                (806., 962.)
            } else {
                (580., 1000.)
            };
            let bounds = Bounds {
                origin: point(px(80.), px(10.)),
                size: size(px(w), px(h)),
            };
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: Some(TitlebarOptions {
                            title: Some("VRCX-0 kit gallery (native)".into()),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    |window, cx| {
                        let gallery = cx.new(|cx| Gallery::new(page, window, cx));
                        gallery
                            .read(cx)
                            .scroll
                            .set_offset(point(px(0.), px(-scroll)));
                        cx.new(|cx| Root::new(gallery, window, cx))
                    },
                )
                .expect("window");
            let keys: Vec<gpui::Keystroke> = keys
                .iter()
                .filter_map(|k| {
                    gpui::Keystroke::parse_with_os(k, gpui::OperatingSystem::Windows).ok()
                })
                .collect();
            if !keys.is_empty() || !drags.is_empty() {
                cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(600))
                        .await;
                    for stroke in keys {
                        // Through the untyped handle: the typed one would
                        // hold the root view, which handles Tab itself.
                        let any: gpui::AnyWindowHandle = window.into();
                        let _ = any.update(cx, move |_, window, cx| {
                            window.dispatch_keystroke(stroke, cx);
                        });
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(60))
                            .await;
                    }
                    for (right, held, (x0, y0), (x1, y1)) in drags {
                        let any: gpui::AnyWindowHandle = window.into();
                        if x1.is_nan() {
                            let event = gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                                position: point(px(x0), px(y0)),
                                ..Default::default()
                            });
                            let _ = any.update(cx, move |_, window, cx| {
                                window.dispatch_event(event, cx);
                            });
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(300))
                                .await;
                            continue;
                        }
                        let button = if right {
                            gpui::MouseButton::Right
                        } else {
                            gpui::MouseButton::Left
                        };
                        let mut events =
                            vec![gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                                button,
                                position: point(px(x0), px(y0)),
                                click_count: 1,
                                ..Default::default()
                            })];
                        for step in 1..=10 {
                            let t = step as f32 / 10.;
                            events.push(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                                position: point(px(x0 + (x1 - x0) * t), px(y0 + (y1 - y0) * t)),
                                pressed_button: Some(button),
                                ..Default::default()
                            }));
                        }
                        if !held {
                            events.push(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                                button,
                                position: point(px(x1), px(y1)),
                                click_count: 1,
                                ..Default::default()
                            }));
                        }
                        for event in events {
                            let _ = any.update(cx, move |_, window, cx| {
                                window.dispatch_event(event, cx);
                            });
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(30))
                                .await;
                        }
                    }
                })
                .detach();
            }
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
}
