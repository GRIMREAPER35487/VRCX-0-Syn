//! The harness cases: every route, every settings tab, the login page, the
//! notification center, every dialog, sheet and drawer in [`DIALOGS`] (one
//! entry per tab for the entity dialogs, one per key for the tools), and a few
//! routes again at other zoom levels.

use gpui::{App, AppContext as _, Entity, Window};
use serde_json::{json, Value};
use vrcx_0_contracts::vrchat_requests::InviteMessageType;

use super::fixture::{ids, AVATAR_ID, GROUP_ID, USER_ID, WORLD_ID};
use crate::dialogs::settings_activity_filters::FilterSurface;
use crate::entity::actions::{AvatarTarget, WorldTarget};
use crate::session::Session;
use crate::settings::state::Prefs;
use crate::sidepanel_tabs::{TabItem, TabKind, WorldRooms};

/// Opens one dialog on the fixture session.
pub type Opener = fn(&Entity<Session>, &mut Window, &mut App);

#[derive(Clone, Copy)]
pub enum Case {
    /// A main-area route (`app_window::ROUTES`).
    Route(&'static str),
    /// A settings tab (`settings::manifest::TABS`).
    SettingsTab(&'static str),
    /// The signed-out login page.
    Login,
    /// The notification center drawer over the feed.
    NotificationCenter,
    /// A dialog from [`DIALOGS`], over the feed.
    Dialog(&'static str, Opener),
    /// A route at a page zoom level (percent).
    Zoomed(&'static str, i64),
}

impl Case {
    pub fn name(&self) -> String {
        match self {
            Case::Route(route) => format!("route:{route}"),
            Case::SettingsTab(tab) => format!("settings:{tab}"),
            Case::Login => "login".into(),
            Case::NotificationCenter => "notification-center".into(),
            Case::Dialog(name, _) => format!("dialog:{name}"),
            Case::Zoomed(route, level) => format!("zoom{level}:{route}"),
        }
    }
}

/// Opens a tool dialog by its key (`dialogs::tools::open_dialog`).
macro_rules! tool {
    ($key:literal) => {
        (concat!("tool:", $key), |s, w, cx| {
            crate::dialogs::tools::open_dialog(s, $key, w, cx);
        })
    };
}

/// Every dialog, sheet and drawer the harness opens, with an opener that
/// needs only the fixture session. Names are `family:variant`. Dialogs for an
/// entity open on the fixture's records; the entity dialogs that have tabs
/// open once per tab.
///
/// Left out on purpose, because opening them acts outward: `launch::quick_launch`
/// (starts VRChat), `direct_access::open_from_clipboard` (reads the
/// clipboard and resolves it), the tray shortcut recorder (installs a global
/// keyboard hook), `platform::app_update::open_or_install_latest`,
/// `screenshot_share::quick_send` (can send to webhooks), and the
/// `entity::modal` confirm/prompt dialogs (the runner's reset does not close
/// them). The dialogs only a page or another dialog's entity can open
/// (favorites, my avatars' tags, the group and world editors, the theme
/// detail, the feed columns manager) have no opener that takes only the
/// session.
pub const DIALOGS: &[(&str, Opener)] = &[
    // -- Entity dialogs (the hooks `dialogs::register` installs).
    ("user:info", |_, w, cx| {
        crate::entity::actions::open_user((ids().friend, "Fixture Friend".into()), w, cx)
    }),
    ("user:self", |_, w, cx| {
        crate::entity::actions::open_user((ids().user, "Fixture User".into()), w, cx)
    }),
    ("world:instances", |_, w, cx| {
        world_tab("instances", false, w, cx)
    }),
    ("world:visit-history", |_, w, cx| {
        world_tab("visit-history", false, w, cx)
    }),
    ("world:screenshots", |_, w, cx| {
        world_tab("screenshots", false, w, cx)
    }),
    ("world:info", |_, w, cx| world_tab("info", false, w, cx)),
    ("world:store", |_, w, cx| world_tab("store", true, w, cx)),
    ("world:json", |_, w, cx| world_tab("json", false, w, cx)),
    ("world:new-instance", |_, w, cx| {
        set_last_world_tab("instances");
        crate::dialogs::world::open_seeded(
            WorldTarget {
                target: ids().world,
                title: "Fixture World".into(),
                new_instance: Some(false),
                defaults: None,
            },
            seed_unless_live(world_seed(false)),
            w,
            cx,
        );
    }),
    ("world:instance", |_, w, cx| {
        set_last_world_tab("instances");
        crate::dialogs::world::open_seeded(
            WorldTarget {
                target: ids().instance,
                title: "Fixture World".into(),
                ..Default::default()
            },
            seed_unless_live(world_seed(false)),
            w,
            cx,
        );
    }),
    ("group:overview", |_, w, cx| {
        group_tab("overview", false, w, cx)
    }),
    ("group:events", |_, w, cx| group_tab("events", false, w, cx)),
    ("group:posts", |_, w, cx| group_tab("posts", false, w, cx)),
    ("group:members", |_, w, cx| {
        group_tab("members", false, w, cx)
    }),
    ("group:photos", |_, w, cx| group_tab("photos", false, w, cx)),
    ("group:instance-history", |_, w, cx| {
        group_tab("instance-history", false, w, cx)
    }),
    ("group:store", |_, w, cx| group_tab("store", true, w, cx)),
    ("group:json", |_, w, cx| group_tab("json", false, w, cx)),
    ("avatar:info", |_, w, cx| {
        crate::dialogs::avatar::open(
            AvatarTarget {
                avatar_id: ids().avatar,
                title: "Fixture Avatar".into(),
                seed: seed_unless_live(avatar_seed()),
            },
            w,
            cx,
        )
    }),
    ("avatar:edit-details", |_, w, cx| {
        crate::dialogs::avatar::open_details(avatar_seed(), avatar_saved(), w, cx)
    }),
    ("avatar:content-tags", |_, w, cx| {
        crate::dialogs::avatar::open_content_tags(avatar_seed(), avatar_saved(), w, cx)
    }),
    ("avatar:crop", |_, w, cx| crop(false, w, cx)),
    ("avatar:crop-fields", |_, w, cx| crop(true, w, cx)),
    // -- The user dialog's own dialogs.
    ("user:group-invite", |_, w, cx| {
        crate::dialogs::user::group_invite::open(ids().friend, "Fixture Friend".into(), w, cx)
    }),
    ("user:group-moderation", |_, w, cx| {
        crate::dialogs::user::group_moderation::open(
            ids().friend,
            "Fixture Friend".into(),
            String::new(),
            w,
            cx,
        )
    }),
    ("user:report", |_, w, cx| {
        crate::dialogs::user::report::open(ids().friend, "Fixture Friend".into(), w, cx)
    }),
    ("user:note-memo", |_, w, cx| {
        crate::dialogs::user::note_memo::open(
            ids().friend,
            "Fixture Friend".into(),
            "A note on this friend".into(),
            "A local memo".into(),
            std::rc::Rc::new(|_: &str, _: Option<String>, _: Option<String>, _: &mut App| {}),
            w,
            cx,
        )
    }),
    ("user:vrchat-account", |_, w, cx| {
        crate::dialogs::user::vrchat_account::open(w, cx)
    }),
    // The synthetic fixture's `currentUserSnapshot` is the signed-in user.
    ("user:profile-edit", |_, w, cx| {
        crate::dialogs::user::profile_edit::open(w, cx)
    }),
    ("user:social-status", |_, w, cx| {
        crate::dialogs::social_status::open(w, cx)
    }),
    // -- Other entity-level dialogs.
    ("boop:send", |_, w, cx| {
        crate::entity::actions::boop((ids().friend, "Fixture Friend".into()), w, cx)
    }),
    ("calendar-link:assign", |_, w, cx| {
        crate::dialogs::calendar_link::open_with(
            (ids().instance, ids().group, String::new()),
            None,
            w,
            cx,
        )
    }),
    ("instance:previous-list", |_, w, cx| {
        crate::entity::actions::previous_instances(
            (ids().instance, "Fixture World".into(), false),
            w,
            cx,
        )
    }),
    ("instance:previous-exact", |_, w, cx| {
        crate::entity::actions::previous_instances(
            (ids().instance, "Fixture World".into(), true),
            w,
            cx,
        )
    }),
    ("instance:invite", |s, w, cx| {
        crate::dialogs::instance_invite::open(
            s,
            crate::dialogs::instance_invite::InviteTarget {
                location: ids().instance,
                world_name: "Fixture World".into(),
                ..Default::default()
            },
            w,
            cx,
        )
    }),
    ("launch:instance", |s, w, cx| {
        crate::dialogs::launch::open(s, &ids().instance, w, cx)
    }),
    ("image:viewer", |_, w, cx| {
        let _ = crate::dialogs::image_viewer::open_with(
            crate::dialogs::image_viewer::Content::default(),
            None,
            w,
            cx,
        );
    }),
    ("invite-message:pick-message", |s, w, cx| {
        pick_invite_message(s, InviteMessageType::Message, w, cx)
    }),
    ("invite-message:pick-request", |s, w, cx| {
        pick_invite_message(s, InviteMessageType::Request, w, cx)
    }),
    ("invite-message:pick-request-response", |s, w, cx| {
        pick_invite_message(s, InviteMessageType::RequestResponse, w, cx)
    }),
    ("invite-message:pick-response", |s, w, cx| {
        pick_invite_message(s, InviteMessageType::Response, w, cx)
    }),
    ("entity:direct-access", |_, w, cx| {
        crate::entity::actions::direct_access(String::new(), w, cx)
    }),
    // -- Search, assistant, sheets.
    ("search:quick", |_, w, cx| {
        crate::dialogs::quick_search::open(std::rc::Rc::new(|_: &str, _: &mut App| {}), w, cx)
    }),
    ("assistant:chat", |s, w, cx| {
        crate::dialogs::assistant::open(s, w, cx)
    }),
    ("shortcuts:sheet", |_, w, cx| {
        crate::dialogs::shortcuts::toggle(w, cx)
    }),
    // -- Screenshot sharing.
    ("screenshot-share:print", |s, w, cx| {
        crate::dialogs::screenshot_share::open_print(s, vec![SCREENSHOT.into()], w, cx)
    }),
    ("screenshot-share:targets", |s, w, cx| {
        crate::dialogs::screenshot_share::open_targets(s, w, cx)
    }),
    ("screenshot-share:share", |s, w, cx| {
        crate::dialogs::screenshot_share::open_share_dialog(s, vec![SCREENSHOT.into()], None, w, cx)
    }),
    // -- System dialogs.
    ("system:about", |s, w, cx| {
        crate::dialogs::system::open_about(s, w, cx)
    }),
    ("system:changelog", |s, w, cx| {
        crate::dialogs::system::open_changelog(s, "", w, cx)
    }),
    ("system:open-source", |_, w, cx| {
        crate::dialogs::system::open_open_source_notice(w, cx)
    }),
    ("system:updater", |_, w, cx| {
        crate::dialogs::system::open_updater(w, cx)
    }),
    ("system:database-maintenance", |_, w, cx| {
        crate::dialogs::system::database_upgrade::set_maintenance_active(true, w, cx)
    }),
    // -- Layout and page dialogs.
    ("nav:custom", |s, w, cx| {
        crate::dialogs::custom_nav::open(s, w, cx)
    }),
    ("sidebar:tabs", |s, w, cx| sidebar_tabs(s, w, cx)),
    ("sidebar:group-order", |_, w, cx| {
        crate::dialogs::side_panel_group_order::open(
            vec![
                ("group_0".into(), "Best friends".into()),
                ("group_1".into(), "Regulars".into()),
                ("group_2".into(), "Acquaintances".into()),
            ],
            Vec::new(),
            std::rc::Rc::new(|_: Vec<String>, _: &mut App| {}),
            std::rc::Rc::new(|_: &mut App| {}),
            w,
            cx,
        )
    }),
    ("dashboard:panel-selector", |_, w, cx| {
        crate::dashboard::selector::open("__none__".into(), |_, _, _| {}, w, cx)
    }),
    ("group-moderation:ban-import", |s, w, cx| {
        crate::group_moderation_page::ban_import::open(s, &ids().group, |_| {}, w, cx)
    }),
    ("my-avatars:local-test", |s, w, cx| {
        crate::my_avatars::local_test::open(s, w, cx)
    }),
    // -- Settings dialogs.
    ("settings-dialog:proxy", |s, w, cx| {
        crate::dialogs::settings_proxy::open(s, w, cx)
    }),
    ("settings-dialog:purge", |s, w, cx| {
        crate::dialogs::settings_purge::open(s, w, cx)
    }),
    ("settings-dialog:translation-api", |s, w, cx| {
        crate::dialogs::settings_translation_api::open(s, w, cx)
    }),
    ("settings-dialog:youtube-api", |s, w, cx| {
        crate::dialogs::settings_youtube_api::open(s, w, cx)
    }),
    ("settings-dialog:integration-info", |s, w, cx| {
        crate::dialogs::settings_integration_info::open(s, w, cx)
    }),
    ("settings-dialog:webhook-fields", |s, w, cx| {
        crate::dialogs::settings_webhook_fields::open(&Prefs::new(s.clone()), w, cx)
    }),
    ("settings-dialog:activity-filters-wrist", |s, w, cx| {
        activity_filters(s, FilterSurface::Wrist, w, cx)
    }),
    ("settings-dialog:activity-filters-vr", |s, w, cx| {
        activity_filters(s, FilterSurface::Vr, w, cx)
    }),
    ("settings-dialog:activity-filters-hmd", |s, w, cx| {
        activity_filters(s, FilterSurface::Hmd, w, cx)
    }),
    ("settings-dialog:activity-filters-desktop", |s, w, cx| {
        activity_filters(s, FilterSurface::Desktop, w, cx)
    }),
    ("settings-dialog:activity-filters-widget", |s, w, cx| {
        activity_filters(s, FilterSurface::Widget, w, cx)
    }),
    ("settings-dialog:activity-filters-webhook", |s, w, cx| {
        activity_filters(s, FilterSurface::Webhook, w, cx)
    }),
    ("settings-dialog:activity-filters-tts", |s, w, cx| {
        activity_filters(s, FilterSurface::Tts, w, cx)
    }),
    ("settings-dialog:avatar-provider", |s, w, cx| {
        let model = cx.new(|cx| {
            crate::dialogs::settings_avatar_provider::AvatarProviderModel::new(s.clone(), cx)
        });
        crate::dialogs::settings_avatar_provider::open(&model, w, cx)
    }),
    ("settings-dialog:data-dir-migration-empty", |s, w, cx| {
        data_dir_migration(s, "empty", w, cx)
    }),
    ("settings-dialog:data-dir-migration-existing", |s, w, cx| {
        data_dir_migration(s, "existingProfile", w, cx)
    }),
    ("settings-dialog:data-dir-migration-foreign", |s, w, cx| {
        data_dir_migration(s, "foreignContent", w, cx)
    }),
    ("settings-dialog:gamelog-import", |s, w, cx| {
        crate::dialogs::settings_gamelog_import::open(s, &gamelog_files(), w, cx)
    }),
    ("settings-dialog:mcp-connect", |s, w, cx| {
        crate::dialogs::settings_mcp_connect::open(s, mcp_snippets(), false, w, cx)
    }),
    ("settings-dialog:page-sizes", |s, w, cx| {
        crate::settings::interface::open_page_sizes(&Prefs::new(s.clone()), w, cx)
    }),
    ("settings-dialog:table-limits", |s, w, cx| {
        crate::settings::interface::open_table_limits(&Prefs::new(s.clone()), w, cx)
    }),
    ("settings-dialog:custom-font", |s, w, cx| {
        crate::settings::interface::open_custom_font(&Prefs::new(s.clone()), w, cx)
    }),
    // -- The tools (`dialogs::tools::open_dialog`, one per key).
    tool!("profile-backup"),
    tool!("offline-record"),
    tool!("llm-endpoints"),
    tool!("app-launcher"),
    tool!("presence-schedule"),
    tool!("presence-room-rules"),
    tool!("presence-invite-requests"),
    tool!("group-calendar"),
    tool!("export-discord-names"),
    tool!("export-friends-list"),
    tool!("export-avatars-list"),
    tool!("note-export"),
    tool!("edit-invite-messages"),
    tool!("moderation-reports"),
    tool!("purchase-history"),
    tool!("vrchat-config"),
    tool!("launch-options"),
    tool!("registry-backup"),
];

/// A screenshot path that does not exist (the share dialogs only read it).
const SCREENSHOT: &str =
    r"C:\Users\fixture\Pictures\VRChat\VRChat_2026-01-01_00-00-00.000_1920x1080.png";

/// The world record the world dialog shows without a backend.
fn world_seed(store: bool) -> Value {
    let mut world = json!({
        "id": WORLD_ID,
        "name": "Fixture World",
        "authorId": USER_ID,
        "authorName": "Fixture User",
        "description": "A world the screenshot harness opens.",
        "capacity": 32,
        "recommendedCapacity": 16,
        "releaseStatus": "public",
        "tags": ["author_tag_fixture"],
        "visits": 1200,
        "favorites": 340,
        "popularity": 5,
        "heat": 2,
        "created_at": "2025-01-01T00:00:00.000Z",
        "updated_at": "2026-01-01T00:00:00.000Z",
    });
    if store {
        world["storeId"] = json!("store_00000000-0000-4000-8000-00000000e001");
    }
    world
}

/// A fixture record, or nothing in a `--live` run (the dialog fetches the
/// real one).
fn seed_unless_live(record: Value) -> Option<Value> {
    (!super::fixture::is_live()).then_some(record)
}

fn set_last_world_tab(tab: &str) {
    if let Ok(mut last) = crate::dialogs::world::LAST_TAB.lock() {
        *last = tab.to_string();
    }
}

/// The world dialog on `tab` (the dialog opens on the last tab it showed).
fn world_tab(tab: &str, store: bool, window: &mut Window, cx: &mut App) {
    set_last_world_tab(tab);
    crate::dialogs::world::open_seeded(
        WorldTarget {
            target: ids().world,
            title: "Fixture World".into(),
            ..Default::default()
        },
        seed_unless_live(world_seed(store)),
        window,
        cx,
    );
}

/// The group dialog on `tab`.
fn group_tab(tab: &str, store: bool, window: &mut Window, cx: &mut App) {
    if let Ok(mut last) = crate::dialogs::group::LAST_TAB.lock() {
        *last = tab.to_string();
    }
    let mut group = json!({
        "id": GROUP_ID,
        "name": "Fixture Group",
        "shortCode": "FIXT",
        "discriminator": "0001",
        "description": "A group the screenshot harness opens.",
        "ownerId": USER_ID,
        "privacy": "default",
        "joinState": "open",
        "memberCount": 42,
        "onlineMemberCount": 7,
        "tags": [],
        "languages": ["eng"],
        "links": [],
        "createdAt": "2025-01-01T00:00:00.000Z",
    });
    if store {
        group["storeId"] = json!("store_00000000-0000-4000-8000-00000000e002");
    }
    crate::dialogs::group::open_seeded(
        (ids().group, "Fixture Group".into()),
        seed_unless_live(group),
        window,
        cx,
    );
}

fn avatar_seed() -> Value {
    json!({
        "id": AVATAR_ID,
        "name": "Fixture Avatar",
        "authorId": USER_ID,
        "authorName": "Fixture User",
        "description": "An avatar the screenshot harness opens.",
        "releaseStatus": "public",
        "tags": ["author_tag_fixture"],
        "created_at": "2025-01-01T00:00:00.000Z",
        "updated_at": "2026-01-01T00:00:00.000Z",
        "unityPackages": [],
    })
}

fn avatar_saved() -> crate::dialogs::avatar::Saved {
    std::rc::Rc::new(|_: Value, _: &mut App| {})
}

/// The avatar crop dialog on a generated picture.
fn crop(with_fields: bool, window: &mut Window, cx: &mut App) {
    use crate::dialogs::avatar::crop_dialog::{self, BorderField, CropRequest, NoteField};
    let (width, height) = (640u32, 480u32);
    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            bgra.extend([(x * 255 / width) as u8, (y * 255 / height) as u8, 160, 255]);
        }
    }
    crop_dialog::open(
        CropRequest {
            title: "Crop avatar image".into(),
            bytes: crate::dialogs::avatar::crop_image::encode_png(width, height, &bgra),
            aspect: 4. / 3.,
            note_field: with_fields.then(|| NoteField {
                label: "Note".into(),
                placeholder: "Add a note".into(),
                max_length: 64,
            }),
            crop_white_border_field: with_fields.then(|| BorderField {
                label: "Crop white border".into(),
                default_checked: true,
            }),
            on_confirm: std::rc::Rc::new(|_, _, _, _| {}),
            on_close: None,
        },
        window,
        cx,
    );
}

fn pick_invite_message(
    session: &Entity<Session>,
    message_type: InviteMessageType,
    window: &mut Window,
    cx: &mut App,
) {
    use crate::dialogs::invite_messages::pick::{self, OnUse, PickOptions};
    let on_use: OnUse = std::rc::Rc::new(|_, _| gpui::Task::ready(Ok(true)));
    pick::open(
        session,
        PickOptions {
            message_type,
            target_label: Some("Fixture Friend".into()),
            allow_edit: true,
            allow_image_upload: false,
            on_use,
        },
        window,
        cx,
    );
}

fn sidebar_tabs(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let tab = |id: &str, kind: TabKind, icon: &str| TabItem {
        id: id.into(),
        kind,
        icon: icon.into(),
        visible: true,
    };
    let layout = vec![
        tab("friends", TabKind::Friends, "users"),
        tab("groups", TabKind::Groups, "shield"),
        tab(
            "favorites-0",
            TabKind::Favorites {
                name: "Best friends".into(),
                sources: vec!["group_0".into()],
            },
            "star",
        ),
        tab(
            "world-rooms-0",
            TabKind::WorldRooms {
                world_id: ids().world,
                name: "Fixture World".into(),
            },
            "",
        ),
    ];
    crate::dialogs::side_panel_tabs::open(
        layout,
        vec![("group_0".into(), "Best friends".into())],
        session.clone(),
        WorldRooms::default(),
        std::rc::Rc::new(|_: Vec<TabItem>, _: &mut App| {}),
        window,
        cx,
    );
}

fn activity_filters(
    session: &Entity<Session>,
    surface: FilterSurface,
    window: &mut Window,
    cx: &mut App,
) {
    crate::dialogs::settings_activity_filters::open(
        surface,
        &Prefs::new(session.clone()),
        window,
        cx,
    );
}

fn data_dir_migration(
    session: &Entity<Session>,
    target_state: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let plan = json!({
        "targetPath": r"D:\VRCX-0-data",
        "requiredBytes": 1_500_000_000u64,
        "availableBytes": 250_000_000_000u64,
        "targetState": target_state,
    });
    crate::dialogs::settings_data_dir_migration::open_then(session, &plan, |_| {}, window, cx);
}

/// What `game_log_inspect` returns: one file per import status.
fn gamelog_files() -> Value {
    let file = |name: &str, status: &str| {
        json!({
            "path": format!(r"C:\Users\fixture\AppData\LocalLow\VRChat\VRChat\{name}"),
            "fileName": name,
            "status": status,
            "imported": false,
            "insertedCount": 0,
        })
    };
    json!([
        file("output_log_2026-01-01_00-00-00.txt", "ready"),
        file("output_log_2026-01-02_00-00-00.txt", "accountUnverified"),
        file("output_log_2026-01-03_00-00-00.txt", "accountMismatch"),
        file("output_log_2026-01-04_00-00-00.txt", "liveFile"),
        file("output_log_2026-01-05_00-00-00.txt", "unreadable"),
    ])
}

fn mcp_snippets() -> vrcx_0_mcp::ClientConfigSnippets {
    vrcx_0_mcp::ClientConfigSnippets {
        claude_code_command: "claude mcp add vrcx-0 http://127.0.0.1:0/mcp".into(),
        mcp_remote_json: r#"{"mcpServers":{"vrcx-0":{"command":"npx","args":["mcp-remote","http://127.0.0.1:0/mcp"]}}}"#.into(),
        generic_json: r#"{"mcpServers":{"vrcx-0":{"url":"http://127.0.0.1:0/mcp"}}}"#.into(),
        codex_toml: "[mcp_servers.vrcx-0]\nurl = \"http://127.0.0.1:0/mcp\"".into(),
        opencode_json: r#"{"mcp":{"vrcx-0":{"type":"remote","url":"http://127.0.0.1:0/mcp"}}}"#.into(),
    }
}

/// Every case, in run order.
pub fn all() -> Vec<Case> {
    let mut cases: Vec<Case> = crate::app_window::ROUTES
        .iter()
        .map(|route| Case::Route(route))
        .collect();
    cases.extend(
        crate::settings::manifest::TABS
            .iter()
            .map(|(id, _)| Case::SettingsTab(id)),
    );
    cases.push(Case::Login);
    cases.push(Case::NotificationCenter);
    cases.extend(DIALOGS.iter().map(|(name, open)| Case::Dialog(name, *open)));
    for level in [50, 150, 200] {
        cases.push(Case::Zoomed("feed", level));
        cases.push(Case::Zoomed("settings", level));
    }
    cases
}

/// Left out of a `--live` run: the login case clears the signed-in user,
/// and the maintenance overlay pauses database access for later cases.
pub fn live_safe(case: &Case) -> bool {
    !matches!(case, Case::Login)
        && !matches!(case, Case::Dialog(name, _) if *name == "system:database-maintenance")
}

/// The cases `--only` keeps, with their indexes in [`all`].
pub fn selected(only: Option<&str>) -> Vec<(usize, Case)> {
    all()
        .into_iter()
        .enumerate()
        .filter(|(_, case)| only.is_none_or(|text| case.name().contains(text)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn case_names_are_unique() {
        let names: Vec<String> = all().iter().map(Case::name).collect();
        let unique: HashSet<&String> = names.iter().collect();
        assert_eq!(unique.len(), names.len());
    }

    #[test]
    fn dialog_names_are_unique_family_variant_kebab() {
        let mut seen = HashSet::new();
        for (name, _) in DIALOGS {
            assert!(seen.insert(*name), "duplicate dialog name {name}");
            let (family, variant) = name
                .split_once(':')
                .unwrap_or_else(|| panic!("{name} is not family:variant"));
            for part in [family, variant] {
                assert!(
                    !part.is_empty()
                        && !part.starts_with('-')
                        && !part.ends_with('-')
                        && !part.contains("--")
                        && part
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                    "{name} is not kebab-case with one colon"
                );
            }
        }
    }

    #[test]
    fn only_filters_by_name_and_keeps_indexes() {
        let picked = selected(Some("settings:"));
        assert!(!picked.is_empty());
        assert!(picked
            .iter()
            .all(|(_, c)| c.name().starts_with("settings:")));
        let all = all();
        for (i, case) in &picked {
            assert_eq!(all[*i].name(), case.name());
        }
    }
}
