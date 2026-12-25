//! Writes a made-up profile of a very large account, to time the app on:
//!
//! ```text
//! cargo run -p vrcx-0-persistence --example big_profile -- <new-dir> [scale]
//! ```
//!
//! `scale` (default 1) multiplies the history: 1 is five years with 4,000
//! friends, about 5 million rows. No real person, world or picture is in it,
//! and the profile's proxy is a closed port of this computer, so an app
//! started on it reaches no server. `vrcx-0-native --harness <out> --big
//! --data-dir <dir>` opens it.

use std::collections::HashMap;
use std::path::PathBuf;

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use rusqlite::{params, Connection};
use serde_json::json;
use vrcx_0_persistence::{maintenance, migration, migrations, DatabaseService};

const USER: &str = "usr_00000000-0000-4000-8000-00000000c0de";
const FRIENDS: u64 = 4_000;
const STRANGERS: u64 = 120_000;
const WORLDS: u64 = 9_000;
const DAYS: i64 = 5 * 365;

type Error = Box<dyn std::error::Error>;

/// splitmix64: the same profile every time.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    /// Below `n`, the low ones far more often: a few friends and worlds make
    /// up most of a history.
    fn skewed(&mut self, n: u64) -> u64 {
        let x = self.below(1 << 24) as f64 / (1u64 << 24) as f64;
        (x * x * x * n as f64) as u64
    }

    fn pick<'a>(&mut self, list: &[&'a str]) -> &'a str {
        list[self.below(list.len() as u64) as usize]
    }
}

fn friend(n: u64) -> String {
    format!("usr_00000000-0000-4000-8000-00000000f{:03x}", n + 1)
}

fn stranger(n: u64) -> String {
    format!("usr_00000000-0000-4000-8000-0001{n:08x}")
}

fn world(n: u64) -> String {
    format!("wrld_00000000-0000-4000-8000-{:012x}", 0xa001 + n)
}

fn avatar(n: u64) -> String {
    format!("avtr_00000000-0000-4000-8000-{:012x}", 0xb001 + n)
}

const FIRST: [&str; 24] = [
    "Aria", "Bram", "Cleo", "Dax", "Elin", "Finn", "Gwen", "Hugo", "Iris", "Jonas", "Kira", "Leo",
    "Mika", "ノア", "ゆき", "하늘", "小雨", "Zoë", "Øystein", "Łucja", "✨Nova", "xX_Vex", "Qu",
    "Tomás",
];
const LAST: [&str; 20] = [
    "Vale",
    "Okoye",
    "Hart",
    "Moreno",
    "Sato",
    "Larsen",
    "Ito",
    "Berg",
    "Wen",
    "Pike",
    "Moon",
    "Marsh",
    "さくら",
    "Fox",
    "of the Long Name",
    "VR",
    "ツ",
    "Night",
    "_Xx",
    "Winter",
];

fn person(n: u64) -> String {
    let (a, b) = (n % 24, (n / 24) % 20);
    format!("{} {} {n}", FIRST[a as usize], LAST[b as usize])
}

fn world_name(n: u64) -> String {
    const KIND: [&str; 12] = [
        "Lounge",
        "Plaza",
        "Garden",
        "Café",
        "Rooftop",
        "Arcade",
        "の部屋",
        "Cinema",
        "Test Grounds",
        "Island",
        "Club",
        "Very Long World Name That Has To Be Cut Off Somewhere",
    ];
    format!(
        "{} {} {n}",
        FIRST[(n % 24) as usize],
        KIND[(n / 24 % 12) as usize]
    )
}

fn instance(rng: &mut Rng, w: u64) -> String {
    let id = rng.below(99_999);
    let region = rng.pick(&["us", "use", "eu", "jp"]);
    let access = match rng.below(6) {
        0 => String::new(),
        1 | 2 => format!("~hidden({})", friend(rng.skewed(FRIENDS))),
        3 => format!("~friends({})", friend(rng.skewed(FRIENDS))),
        4 => format!("~private({})~canRequestInvite", friend(rng.skewed(FRIENDS))),
        _ => format!(
            "~group(grp_00000000-0000-4000-8000-{:012x})~groupAccessType(plus)",
            0xd001 + rng.skewed(300)
        ),
    };
    format!("{}:{id:05}{access}~region({region})", world(w))
}

fn iso(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn image(n: u64) -> String {
    format!("https://api.example.invalid/api/1/file/file_00000000-0000-4000-8000-{n:012x}/1/file")
}

const STATUS: [&str; 4] = ["active", "join me", "ask me", "busy"];
const TRUST: [&str; 5] = ["New User", "User", "Known User", "Trusted User", "Visitor"];

/// Fills `count` rows spread over the whole history, oldest first.
fn spread(
    db: &mut Connection,
    rng: &mut Rng,
    (label, sql): (&str, &str),
    count: u64,
    mut row: impl FnMut(&mut Rng, &mut rusqlite::Statement<'_>, String) -> rusqlite::Result<()>,
) -> Result<(), Error> {
    let start = Utc::now() - Duration::days(DAYS);
    let step = DAYS as u64 * 86_400_000 / count.max(1);
    let tx = db.transaction()?;
    {
        let mut statement = tx.prepare(sql)?;
        for i in 0..count {
            let at = start + Duration::milliseconds((i * step + rng.below(step)) as i64);
            row(rng, &mut statement, iso(at))?;
        }
    }
    tx.commit()?;
    println!("{label}: {count}");
    Ok(())
}

fn main() -> Result<(), Error> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().ok_or("usage: big_profile <new-dir> [scale]")?);
    let scale: f64 = args.next().map_or(Ok(1.), |s| s.parse())?;
    // Never into a profile that exists.
    if dir.exists() {
        return Err(format!("{} exists already", dir.display()).into());
    }
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("VRCX-0.json"),
        json!({ "VRCX_ProxyEnabled": "true", "VRCX_ProxyServer": "http://127.0.0.1:9" })
            .to_string(),
    )?;
    let file = dir.join("VRCX-0.sqlite3");
    {
        let db = DatabaseService::new(&file)?;
        maintenance::ensure_required_database_schema(&db)?;
        let tables = maintenance::user_tables_ensure(&db, USER.into())?;
        println!("user tables: {}", tables.user_prefix);
        migration::run(&db, &migrations::migrations(), &migration::NoopProgress)?;
    }
    let mut db = Connection::open(&file)?;
    // The app creates this one when it is first used.
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS browse_history (owner_user_id TEXT NOT NULL, entity_kind TEXT NOT NULL CHECK(entity_kind IN ('user', 'world', 'avatar', 'group')), entity_id TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', image_url TEXT NOT NULL DEFAULT '', first_viewed_at TEXT NOT NULL, last_viewed_at TEXT NOT NULL, view_count INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (owner_user_id, entity_kind, entity_id))",
    )?;
    db.pragma_update(None, "synchronous", "OFF")?;
    db.pragma_update(None, "cache_size", -500_000)?;
    let p: String = db.query_row(
        "SELECT name FROM sqlite_master WHERE name LIKE '%\\_feed\\_gps' ESCAPE '\\'",
        [],
        |row| row.get::<_, String>(0),
    )?;
    let p = p.trim_end_matches("_feed_gps").to_string();
    db.execute_batch(&format!("CREATE TABLE IF NOT EXISTS {p}_profile_bio (user_id TEXT PRIMARY KEY, bio TEXT NOT NULL DEFAULT '', checked_at TEXT NOT NULL DEFAULT '')"))?;
    db.execute("INSERT OR IGNORE INTO owners (user_id) VALUES (?1)", [USER])?;
    let owner: i64 = db.query_row("SELECT id FROM owners WHERE user_id = ?1", [USER], |r| {
        r.get(0)
    })?;
    let rng = &mut Rng(7);
    let n = |count: u64| (count as f64 * scale) as u64;

    spread(
        &mut db,
        rng,
        ("feed gps", &format!("INSERT INTO {p}_feed_gps (created_at, user_id, display_name, location, world_name, previous_location, time, group_name) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)")),
        n(1_500_000),
        |rng, sql, at| {
            let (f, w, was) = (rng.skewed(FRIENDS), rng.skewed(WORLDS), rng.skewed(WORLDS));
            let (to, from) = (instance(rng, w), instance(rng, was));
            sql.execute(params![at, friend(f), person(f), to, world_name(w), from, rng.below(7_200_000) as i64, ""])?;
            Ok(())
        },
    )?;
    spread(
        &mut db,
        rng,
        ("feed online/offline", &format!("INSERT INTO {p}_feed_online_offline (created_at, user_id, display_name, type, location, world_name, time, group_name) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)")),
        n(1_000_000),
        |rng, sql, at| {
            let (f, w) = (rng.skewed(FRIENDS), rng.skewed(WORLDS));
            let online = rng.below(2) == 0;
            let at_place = instance(rng, w);
            sql.execute(params![at, friend(f), person(f), if online { "Online" } else { "Offline" }, at_place, world_name(w), if online { 0 } else { rng.below(20_000_000) as i64 }, ""])?;
            Ok(())
        },
    )?;
    spread(
        &mut db,
        rng,
        ("feed status", &format!("INSERT INTO {p}_feed_status (created_at, user_id, display_name, status, status_description, previous_status, previous_status_description) VALUES (?1,?2,?3,?4,?5,?6,?7)")),
        n(400_000),
        |rng, sql, at| {
            let f = rng.skewed(FRIENDS);
            sql.execute(params![at, friend(f), person(f), rng.pick(&STATUS), world_name(rng.below(500)), rng.pick(&STATUS), world_name(rng.below(500))])?;
            Ok(())
        },
    )?;
    spread(
        &mut db,
        rng,
        ("feed avatar", &format!("INSERT INTO {p}_feed_avatar (created_at, user_id, display_name, owner_id, avatar_name, current_avatar_image_url, current_avatar_thumbnail_image_url, previous_current_avatar_image_url, previous_current_avatar_thumbnail_image_url) VALUES (?1,?2,?3,?4,?5,?6,?6,?7,?7)")),
        n(600_000),
        |rng, sql, at| {
            let (f, a, b) = (rng.skewed(FRIENDS), rng.below(50_000), rng.below(50_000));
            sql.execute(params![at, friend(f), person(f), stranger(a), format!("Avatar {a}"), image(a), image(b)])?;
            Ok(())
        },
    )?;
    spread(
        &mut db,
        rng,
        ("feed bio", &format!("INSERT INTO {p}_feed_bio (created_at, user_id, display_name, bio, previous_bio) VALUES (?1,?2,?3,?4,?5)")),
        n(60_000),
        |rng, sql, at| {
            let f = rng.skewed(FRIENDS);
            let mut bio = || format!("{}\n{}\n", world_name(rng.below(9000)), person(rng.below(9000))).repeat(6);
            let (now, was) = (bio(), bio());
            sql.execute(params![at, friend(f), person(f), now, was])?;
            Ok(())
        },
    )?;

    // Your own visits, one after the other within an evening, each with the
    // people met there.
    {
        let tx = db.transaction()?;
        let (mut visits, mut meets) = (0u64, 0u64);
        {
            let mut place = tx.prepare("INSERT OR IGNORE INTO gamelog_location (created_at, location, world_id, world_name, time, group_name, owner_id) VALUES (?1,?2,?3,?4,?5,'',?6)")?;
            let mut meet = tx.prepare("INSERT OR IGNORE INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time, owner_id) VALUES (?1,?2,?3,?4,?5,?6,?7)")?;
            let start = Utc::now() - Duration::days(DAYS);
            for day in 0..DAYS {
                if rng.below(10) < 2 {
                    continue;
                }
                let mut at = start
                    + Duration::days(day)
                    + Duration::minutes(17 * 60 + rng.below(180) as i64);
                for _ in 0..1 + rng.below(n(14)) {
                    let w = rng.skewed(WORLDS);
                    let here = instance(rng, w);
                    let stay = 60_000 + rng.below(5_000_000) as i64;
                    place.execute(params![iso(at), here, world(w), world_name(w), stay, owner])?;
                    visits += 1;
                    for _ in 0..rng.below(70) {
                        let known = rng.below(4) == 0;
                        let (id, name) = if known {
                            let f = rng.skewed(FRIENDS);
                            (friend(f), person(f))
                        } else {
                            let s = rng.skewed(STRANGERS);
                            (stranger(s), format!("Stranger {s}"))
                        };
                        let joined = at + Duration::milliseconds(rng.below(stay as u64) as i64);
                        let left_after = rng.below(stay as u64) as i64;
                        meet.execute(params![
                            iso(joined),
                            "OnPlayerJoined",
                            name,
                            here,
                            id,
                            0,
                            owner
                        ])?;
                        meet.execute(params![
                            iso(joined + Duration::milliseconds(left_after)),
                            "OnPlayerLeft",
                            name,
                            here,
                            id,
                            left_after,
                            owner
                        ])?;
                        meets += 2;
                    }
                    at += Duration::milliseconds(stay + 20_000);
                }
            }
        }
        tx.commit()?;
        println!("visits: {visits}, joins and leaves: {meets}");
    }
    spread(
        &mut db,
        rng,
        ("video plays", "INSERT OR IGNORE INTO gamelog_video_play (created_at, video_url, video_name, video_id, location, display_name, user_id, owner_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)"),
        n(40_000),
        |rng, sql, at| {
            let (v, f, w) = (rng.below(9_000), rng.skewed(FRIENDS), rng.skewed(WORLDS));
            let here = instance(rng, w);
            sql.execute(params![at, format!("https://video.example.invalid/watch?v={v}"), world_name(v), format!("{v}"), here, person(f), friend(f), owner])?;
            Ok(())
        },
    )?;
    spread(
        &mut db,
        rng,
        ("portals", "INSERT OR IGNORE INTO gamelog_portal_spawn (created_at, display_name, location, user_id, instance_id, world_name, owner_id) VALUES (?1,?2,?3,?4,?5,?6,?7)"),
        n(20_000),
        |rng, sql, at| {
            let (f, w, to) = (rng.skewed(FRIENDS), rng.skewed(WORLDS), rng.skewed(WORLDS));
            let (here, there) = (instance(rng, w), instance(rng, to));
            sql.execute(params![at, person(f), here, friend(f), there, world_name(to), owner])?;
            Ok(())
        },
    )?;
    spread(
        &mut db,
        rng,
        ("resource loads", "INSERT OR IGNORE INTO gamelog_resource_load (created_at, resource_url, resource_type, location, owner_id) VALUES (?1,?2,?3,?4,?5)"),
        n(80_000),
        |rng, sql, at| {
            let (r, w) = (rng.below(20_000), rng.skewed(WORLDS));
            let here = instance(rng, w);
            sql.execute(params![at, format!("https://img.example.invalid/{r}.png"), rng.pick(&["StringLoad", "ImageLoad"]), here, owner])?;
            Ok(())
        },
    )?;
    spread(
        &mut db,
        rng,
        (
            "events",
            "INSERT OR IGNORE INTO gamelog_event (created_at, data, owner_id) VALUES (?1,?2,?3)",
        ),
        n(10_000),
        |rng, sql, at| {
            sql.execute(params![
                at,
                format!("Vote kick {}", person(rng.below(FRIENDS))),
                owner
            ])?;
            Ok(())
        },
    )?;
    spread(
        &mut db,
        rng,
        ("notifications", &format!("INSERT INTO {p}_notifications (id, created_at, type, sender_user_id, sender_username, receiver_user_id, message, world_id, world_name, image_url, invite_message, request_message, response_message, location, expired, seen) VALUES (?1,?2,?3,?4,?5,?6,'',?7,?8,'',?9,'','',?10,1,1)")),
        n(60_000),
        |rng, sql, at| {
            let (f, w) = (rng.skewed(FRIENDS), rng.skewed(WORLDS));
            let here = instance(rng, w);
            let id = format!("not_{:016x}", rng.next());
            sql.execute(params![id, at, rng.pick(&["invite", "requestInvite", "friendRequest", "inviteResponse", "boop"]), friend(f), person(f), USER, world(w), world_name(w), "Come over", here])?;
            Ok(())
        },
    )?;
    spread(
        &mut db,
        rng,
        ("group notifications", &format!("INSERT INTO {p}_notifications_v2 (id, created_at, updated_at, expires_at, type, link, link_text, message, title, image_url, seen, sender_user_id, sender_username, data, responses, details) VALUES (?1,?2,?2,?2,?3,'','',?4,?5,'',1,?6,'','{{}}','[]','{{}}')")),
        n(30_000),
        |rng, sql, at| {
            let g = rng.skewed(300);
            let id = format!("not_{:016x}", rng.next());
            sql.execute(params![id, at, rng.pick(&["group.announcement", "group.invite", "group.event.created"]), world_name(rng.below(900)).repeat(4), format!("Group {g}"), format!("grp_00000000-0000-4000-8000-{:012x}", 0xd001 + g)])?;
            Ok(())
        },
    )?;
    spread(
        &mut db,
        rng,
        ("friend log", &format!("INSERT INTO {p}_friend_log_history (created_at, type, user_id, display_name, previous_display_name, trust_level, previous_trust_level, friend_number) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)")),
        n(30_000),
        |rng, sql, at| {
            let f = rng.below(FRIENDS);
            sql.execute(params![at, rng.pick(&["Friend", "Unfriend", "DisplayName", "TrustLevel", "FriendRequest"]), friend(f), person(f), format!("Old {f}"), rng.pick(&TRUST), rng.pick(&TRUST), f as i64])?;
            Ok(())
        },
    )?;
    spread(
        &mut db,
        rng,
        ("avatar wear log", &format!("INSERT INTO {p}_avatar_wear_log (started_at, avatar_id, ended_at, time) VALUES (?1,?2,?1,?3)")),
        n(12_000),
        |rng, sql, at| {
            sql.execute(params![at, avatar(rng.skewed(1_500)), rng.below(7_200_000) as i64])?;
            Ok(())
        },
    )?;
    spread(
        &mut db,
        rng,
        ("own profile log", &format!("INSERT INTO {p}_self_profile_log (created_at, field, value, previous_value) VALUES (?1,?2,?3,?4)")),
        n(6_000),
        |rng, sql, at| {
            sql.execute(params![at, rng.pick(&["status", "statusDescription", "bio"]), rng.pick(&STATUS), rng.pick(&STATUS)])?;
            Ok(())
        },
    )?;

    let now = iso(Utc::now());
    let mut roster = Vec::new();
    {
        let tx = db.transaction()?;
        for f in 0..FRIENDS {
            let trust = rng.pick(&TRUST);
            tx.execute(
                &format!("INSERT INTO {p}_friend_log_current (user_id, display_name, trust_level, friend_number) VALUES (?1,?2,?3,?4)"),
                params![friend(f), person(f), trust, f as i64 + 1],
            )?;
            tx.execute(
                &format!(
                    "INSERT INTO {p}_profile_bio (user_id, bio, checked_at) VALUES (?1,?2,?3)"
                ),
                params![friend(f), world_name(f).repeat(8), now],
            )?;
            if f % 5 == 0 {
                tx.execute(
                    &format!("INSERT INTO {p}_notes (user_id, display_name, note, created_at) VALUES (?1,?2,?3,?4)"),
                    params![friend(f), person(f), format!("Note about {f}"), now],
                )?;
                tx.execute(
                    "INSERT INTO memos (user_id, edited_at, memo) VALUES (?1,?2,?3)",
                    params![friend(f), now, format!("Memo about {f}")],
                )?;
            }
            // Friends of friends, most within their own circle.
            tx.execute(
                &format!("INSERT INTO {p}_mutual_graph_friends (friend_id) VALUES (?1)"),
                [friend(f)],
            )?;
            let links = 10 + rng.skewed(150);
            for _ in 0..links {
                let other = if rng.below(5) == 0 {
                    rng.below(FRIENDS)
                } else {
                    f / 80 * 80 + rng.below(80)
                };
                tx.execute(
                    &format!("INSERT OR IGNORE INTO {p}_mutual_graph_links (friend_id, mutual_id) VALUES (?1,?2)"),
                    params![friend(f), friend(other.min(FRIENDS - 1))],
                )?;
            }
            tx.execute(
                &format!("INSERT INTO {p}_mutual_graph_meta (friend_id, last_fetched_at, opted_out, total_count) VALUES (?1,?2,0,?3)"),
                params![friend(f), now, links as i64],
            )?;
            let state = match rng.below(10) {
                0..=2 => "online",
                3 => "active",
                _ => "offline",
            };
            let w = rng.skewed(60);
            // Friends gather: a few hundred instances among those online.
            let room = Rng(w * 1000 + rng.below(4)).next();
            let location = match rng.below(3) {
                0 => "private".to_string(),
                _ => instance(&mut Rng(room), w),
            };
            roster.push(json!({
                "id": friend(f), "displayName": person(f), "state": state,
                "location": if state == "online" { location.as_str() } else { "offline" },
                "status": rng.pick(&STATUS), "statusDescription": world_name(rng.below(900)),
                "lastSeen": iso(Utc::now() - Duration::minutes(rng.below(400_000) as i64)),
            }));
        }
        for (table, count, id) in [
            ("cache_world", WORLDS, world as fn(u64) -> String),
            ("cache_avatar", 30_000, avatar as fn(u64) -> String),
        ] {
            for i in 0..count {
                tx.execute(
                    &format!("INSERT INTO {table} (id, added_at, author_id, author_name, created_at, description, image_url, name, release_status, thumbnail_image_url, updated_at, version) VALUES (?1,?2,?3,?4,?2,?5,?6,?7,'public',?6,?2,1)"),
                    params![id(i), now, stranger(i), format!("Stranger {i}"), world_name(i).repeat(5), image(i), if table == "cache_world" { world_name(i) } else { format!("Avatar {i}") }],
                )?;
            }
        }
        for a in 0..1_500 {
            tx.execute(
                &format!("INSERT INTO {p}_avatar_history (avatar_id, created_at, time) VALUES (?1,?2,?3)"),
                params![avatar(a), iso(Utc::now() - Duration::hours(a as i64 * 20)), rng.below(90_000_000) as i64],
            )?;
        }
        for i in 0..5_000u64 {
            let (kind, id, title) = match i % 3 {
                0 => ("user", friend(i % FRIENDS), person(i % FRIENDS)),
                1 => ("world", world(i), world_name(i)),
                _ => ("avatar", avatar(i), format!("Avatar {i}")),
            };
            tx.execute(
                "INSERT OR IGNORE INTO browse_history (owner_user_id, entity_kind, entity_id, title, image_url, first_viewed_at, last_viewed_at, view_count) VALUES (?1,?2,?3,?4,'',?5,?5,3)",
                params![USER, kind, id, title, iso(Utc::now() - Duration::minutes(i as i64 * 37))],
            )?;
        }
        // Local favorites: 20 groups of 100 of each kind.
        let kinds: HashMap<&str, fn(u64) -> String> = HashMap::from([
            ("friend", friend as fn(u64) -> String),
            ("world", world),
            ("avatar", avatar),
        ]);
        for (kind, id) in kinds {
            for g in 0..20 {
                tx.execute(
                    "INSERT INTO vrcx0_favorite_group (kind, owner_id, name, sort_order, created_at) VALUES (?1,?2,?3,?4,?5)",
                    params![kind, owner, format!("Local {kind}s {g}"), g, now],
                )?;
                let group = tx.last_insert_rowid();
                for i in 0..100u64 {
                    tx.execute(
                        "INSERT OR IGNORE INTO vrcx0_favorite_item (group_id, entity_id, sort_order, created_at) VALUES (?1,?2,?3,?4)",
                        params![group, id((g as u64 * 131 + i) % 1_400), i as i64, now],
                    )?;
                }
            }
        }
        tx.commit()?;
    }
    std::fs::write(dir.join("roster.json"), serde_json::to_vec(&roster)?)?;
    db.execute_batch("ANALYZE; PRAGMA wal_checkpoint(TRUNCATE);")?;
    println!("{:.0} MB", std::fs::metadata(&file)?.len() as f64 / 1e6);
    Ok(())
}
