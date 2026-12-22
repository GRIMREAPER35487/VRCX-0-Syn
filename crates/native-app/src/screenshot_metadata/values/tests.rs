//! Ported from `screenshotMetadataValues.test.ts`, `screenshotTimeline.test.ts`,
//! `screenshotExportToastView.test.ts`, `useScreenshotPeopleSections.test.ts`,
//! `useScreenshotBrowseImages.test.ts` and the gallery view tests of the
//! year groups.

use serde_json::json;
use vrcx_0_core::screenshots::{
    AuthorDetail, PlayerDetail, ScreenshotExportProgress, ScreenshotMetadata, WorldDetail,
};

use super::*;

fn local_ms(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
    Local
        .with_ymd_and_hms(y, m, d, h, min, 0)
        .unwrap()
        .timestamp_millis()
}

fn folder(path: &str, parent: &str, name: &str, count: u32, latest: i64) -> ScreenshotFolderInfo {
    ScreenshotFolderInfo {
        path: path.into(),
        parent_path: (!parent.is_empty()).then(|| parent.to_string()),
        name: name.into(),
        image_count: count,
        total_image_count: count,
        latest_modified_at: Some(latest),
    }
}

#[test]
fn normalizes_screenshot_metadata() {
    let metadata = json!({
        "sourceFile": "D:\\VRChat\\VRChat_1920x1080_2026-04-15_22-10-05.123.png",
        "world": { "id": "wrld_1", "name": "Great World" },
        "author": { "id": "usr_author", "displayName": "Author" },
        "players": [{ "id": "usr_ava", "displayName": "Ava" }],
        "timestamp": "2026-04-16T01:02:03.000Z"
    });
    let extra = json!({
        "filePath": "D:\\VRChat\\renamed.png",
        "resolution": "1920x1080",
        "fileSizeBytes": 1536,
        "previousFilePath": "prev.png",
        "previousFolderPath": "previous-folder",
        "nextFilePath": "next.png",
        "nextFolderPath": "next-folder"
    });
    let m = normalize_metadata(&metadata, &extra);
    assert_eq!(m.file_path, "D:\\VRChat\\renamed.png");
    assert_eq!(m.file_name, "renamed.png");
    assert_eq!(m.previous_file_path, "prev.png");
    assert_eq!(m.next_folder_path, "next-folder");
    assert_eq!(m.resolution, "1920x1080");
    assert_eq!(m.file_size_bytes, 1536);
    assert_eq!(m.world_id, "wrld_1");
    assert_eq!(m.world_name, "Great World");
    assert_eq!(m.author_name, "Author");
    assert_eq!(m.players, vec![("usr_ava".into(), "Ava".into())]);
    assert_eq!(m.date_ms, Some(1776301323000));
}

#[test]
fn falls_back_to_the_file_name_date() {
    let metadata = json!({
        "sourceFile": "D:\\VRChat\\VRChat_2026-04-15_22-10-05.123_1920x1080.png"
    });
    let m = normalize_metadata(&metadata, &json!({}));
    assert_eq!(m.file_name, "VRChat_2026-04-15_22-10-05.123_1920x1080.png");
    let date = Local.timestamp_millis_opt(m.date_ms.unwrap()).unwrap();
    assert_eq!(date.format("%Y-%m-%d").to_string(), "2026-04-15");
}

fn row(path: &str, world: &str, players: usize, date: &str) -> SearchRow {
    SearchRow {
        file_path: path.into(),
        date_ms: parse_rfc3339_ms(date),
        date_label: String::new(),
        world: world.into(),
        author: String::new(),
        player_count: players,
        resolution: String::new(),
        match_text: String::new(),
    }
}

#[test]
fn sorts_search_rows_with_newest_first_ties() {
    let rows = vec![
        row("old", "zeta", 3, "2026-04-01T00:00:00Z"),
        row("new", "alpha", 1, "2026-04-03T00:00:00Z"),
        row("middle", "alpha", 2, "2026-04-02T00:00:00Z"),
    ];
    let paths =
        |sorted: Vec<SearchRow>| sorted.into_iter().map(|r| r.file_path).collect::<Vec<_>>();
    assert_eq!(
        paths(sort_search_rows(&rows, &SearchSort::default())),
        ["new", "middle", "old"]
    );
    assert_eq!(
        paths(sort_search_rows(
            &rows,
            &SearchSort {
                key: "world".into(),
                asc: true
            }
        )),
        ["new", "middle", "old"]
    );
}

#[test]
fn toggles_the_search_sort() {
    let sort = SearchSort::default();
    assert!(sort.toggled("dateTime").asc);
    assert_eq!(
        sort.toggled("world"),
        SearchSort {
            key: "world".into(),
            asc: true
        }
    );
}

#[test]
fn formats_file_details() {
    assert_eq!(file_name_from_path("D:\\VRChat\\shot.png"), "shot.png");
    assert_eq!(format_bytes(0.), "");
    assert_eq!(format_bytes(512.), "512 B");
    assert_eq!(format_bytes(1536.), "1.5 KB");
    assert_eq!(format_bytes(f64::NAN), "");
}

#[test]
fn normalizes_scroll_positions() {
    assert_eq!(normalize_scroll_top(-12.), 0);
    assert_eq!(normalize_scroll_top(12.6), 13);
    assert_eq!(normalize_scroll_top(f64::INFINITY), 0);
    let positions = normalize_scroll_positions(&json!({
        "D:\\A": 12.2,
        "D:\\B": -10,
        "": 99
    }));
    assert_eq!(
        positions,
        vec![("D:\\A".to_string(), 12), ("D:\\B".to_string(), 0)]
    );
    assert_eq!(
        serialize_scroll_positions(&[("".into(), 1.), ("D:\\A".into(), 4.7)]),
        json!({ "D:\\A": 5 })
    );
}

#[test]
fn resolves_the_path_after_a_delete() {
    let mut m = NormalizedMetadata {
        previous_file_path: "D:\\Photos\\a.png".into(),
        previous_folder_path: "D:\\Photos".into(),
        next_file_path: "D:\\Photos\\2026-05\\c.png".into(),
        next_folder_path: "D:\\Photos\\2026-05".into(),
        ..Default::default()
    };
    assert_eq!(
        path_after_delete(Some(&m)),
        Some((
            "D:\\Photos\\2026-05\\c.png".into(),
            "D:\\Photos\\2026-05".into()
        ))
    );
    m.next_file_path.clear();
    m.next_folder_path.clear();
    assert_eq!(
        path_after_delete(Some(&m)),
        Some(("D:\\Photos\\a.png".into(), "D:\\Photos".into()))
    );
    m.previous_file_path.clear();
    assert_eq!(path_after_delete(Some(&m)), None);
    assert_eq!(path_after_delete(None), None);
}

#[test]
fn prefers_the_file_name_capture_time() {
    let image = ScreenshotLibraryImage {
        file_name: "VRChat_2025-01-23_02-13-33.451_1920x1080.png".into(),
        modified_at: 1_743_452_760_000,
        ..Default::default()
    };
    assert_eq!(
        captured_time(&image),
        Local
            .with_ymd_and_hms(2025, 1, 23, 2, 13, 33)
            .unwrap()
            .timestamp_millis()
            + 451
    );
}

#[test]
fn turns_local_dates_into_a_range_and_back() {
    let scope = SearchScope {
        people: vec!["usr_ava".into()],
        people_match: ScreenshotPeopleMatch::Any,
        worlds: vec!["wrld_pier".into()],
        date_from: "2026-04-01".into(),
        date_to: "2026-04-02".into(),
        text: "  pier ".into(),
    };
    let filter = filter_from_scope(&scope);
    assert_eq!(filter.people, ["usr_ava"]);
    assert_eq!(filter.people_match, ScreenshotPeopleMatch::Any);
    assert_eq!(filter.world_ids, ["wrld_pier"]);
    assert_eq!(filter.from_ms, Some(local_ms(2026, 4, 1, 0, 0)));
    assert_eq!(filter.to_ms, Some(local_ms(2026, 4, 3, 0, 0)));
    assert_eq!(filter.text, "pier");
    assert_eq!(
        scope_from_filter(&filter),
        SearchScope {
            text: "pier".into(),
            ..scope.clone()
        }
    );
    assert!(!has_search(&SearchScope::default()));
    assert!(has_search(&scope));
}

#[test]
fn reads_a_filter_from_a_link() {
    let filter = parse_filter_param(
        &json!({ "people": ["usr_ava", 3], "fromMs": "x", "text": "pier" }).to_string(),
    )
    .unwrap();
    assert_eq!(
        filter,
        ScreenshotFilter {
            people: vec!["usr_ava".into()],
            people_match: ScreenshotPeopleMatch::All,
            world_ids: Vec::new(),
            from_ms: None,
            to_ms: None,
            text: "pier".into(),
        }
    );
    assert!(parse_filter_param("{not json").is_none());
    assert!(parse_filter_param("[]").is_none());
}

#[test]
fn builds_a_result_row_naming_the_matched_people() {
    let image = ScreenshotLibraryImage {
        path: "C:\\VRChat\\shot.png".into(),
        width: Some(1920),
        height: Some(1080),
        world_name: Some("Night Pier".into()),
        captured_at_ms: 1776301323000,
        metadata: Some(ScreenshotMetadata {
            version: 1,
            author: AuthorDetail {
                id: "usr_me".into(),
                display_name: Some("Me".into()),
            },
            world: WorldDetail {
                id: "wrld_pier".into(),
                name: Some("Night Pier".into()),
                instance_id: String::new(),
            },
            players: vec![
                PlayerDetail {
                    id: "usr_ava".into(),
                    display_name: "Ava Star".into(),
                    pos: None,
                },
                PlayerDetail {
                    id: "usr_ben".into(),
                    display_name: "Ben".into(),
                    pos: None,
                },
            ],
            ..Default::default()
        }),
        ..Default::default()
    };
    let scope = SearchScope {
        people: vec!["usr_ben".into()],
        text: "ava".into(),
        ..Default::default()
    };
    let row = library_image_search_row(&image, &scope, |ms| ms.to_string());
    assert_eq!(row.file_path, "C:\\VRChat\\shot.png");
    assert_eq!(row.world, "Night Pier");
    assert_eq!(row.author, "Me");
    assert_eq!(row.player_count, 2);
    assert_eq!(row.resolution, "1920x1080");
    assert_eq!(row.match_text, "Ava Star, Ben");
}

fn grid_rows() -> Vec<GridRow> {
    let keys = ["2026-07-04", "2026-07-04", "2026-07-01", "2026-06-30"];
    let section_of = |i: usize| (keys[i].to_string(), keys[i].to_string());
    build_grid_rows(4, 1, 100., 10., Some(&section_of)).0
}

#[test]
fn keys_days_in_local_time() {
    assert_eq!(day_key(local_ms(2026, 7, 4, 23, 59)), "2026-07-04");
    assert_eq!(day_key(0), "");
}

#[test]
fn finds_the_section_scrolled_past() {
    let rows = grid_rows();
    assert_eq!(find_current_section(&rows, 0.).unwrap().key, "2026-07-04");
    let second = rows
        .iter()
        .find(|r| matches!(&r.kind, GridRowKind::Header(s) if s.key == "2026-07-01"))
        .unwrap();
    assert_eq!(
        find_current_section(&rows, second.top + 20.).unwrap().key,
        "2026-07-01"
    );
}

#[test]
fn lays_out_grid_rows() {
    let (rows, total) = build_grid_rows(5, 2, 100., 10., None);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].height, 110.);
    assert_eq!(rows[2].height, 100.);
    assert_eq!(total, 320.);
    assert_eq!(grid_columns(1000., 208., 12.), 4);
    assert_eq!(grid_columns(10., 208., 12.), 1);
}

#[test]
fn keeps_months_under_a_year_only_when_there_are_two() {
    let tree = ScreenshotFolderTree {
        root_path: "R".into(),
        folders: vec![
            folder("R", "", "R", 0, 0),
            folder("R\\2025-01", "R", "2025-01", 1, 0),
            folder("R\\2025-02", "R", "2025-02", 2, 0),
            folder("R\\2024-05", "R", "2024-05", 4, 0),
            folder("R\\misc", "R", "misc", 1, 0),
        ],
    };
    let root = build_folder_tree(Some(&tree), &[]).remove(0);
    let names: Vec<(&str, bool)> = root
        .children
        .iter()
        .map(|c| (c.name.as_str(), c.synthetic))
        .collect();
    assert_eq!(names, [("2025", true), ("2024-05", false), ("misc", false)]);
    let year = &root.children[0];
    assert_eq!(year.path, "R::year:2025");
    assert_eq!(year.image_count, 3);
    assert_eq!(year.children[0].name, "2025-02");
    assert!(folder_contains(&root, "R\\2025-01"));
    assert!(!folder_contains(&root, ""));
}

#[test]
fn groups_people_in_order() {
    let facet = |id: &str| ScreenshotFacet {
        id: id.into(),
        ..Default::default()
    };
    let facets = [
        facet("usr_me"),
        facet("usr_a"),
        facet("usr_b"),
        facet("usr_c"),
    ];
    let groups = group_people(
        &facets,
        "usr_me",
        &HashSet::from(["usr_a".to_string()]),
        &HashSet::from(["usr_b".to_string()]),
    );
    let ids = |g: &Vec<ScreenshotFacet>| g.iter().map(|f| f.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&groups[0]), ["usr_a"]);
    assert_eq!(ids(&groups[1]), ["usr_b"]);
    assert_eq!(ids(&groups[2]), ["usr_c"]);
}

#[test]
fn orders_images_like_the_grid() {
    let image = |name: &str, modified: i64| ScreenshotLibraryImage {
        path: name.into(),
        file_name: name.into(),
        modified_at: modified,
        ..Default::default()
    };
    let images = [image("a", 1), image("b", 3), image("c", 2)];
    let paths = |sorted: Vec<ScreenshotLibraryImage>| {
        sorted.into_iter().map(|i| i.path).collect::<Vec<_>>()
    };
    assert_eq!(
        paths(sort_grid_images(&images, GridSort::CapturedDesc)),
        ["b", "c", "a"]
    );
    assert_eq!(
        paths(sort_grid_images(&images, GridSort::CapturedAsc)),
        ["a", "c", "b"]
    );
    assert_eq!(GridSort::parse("nope"), GridSort::CapturedDesc);
    assert_eq!(Density::parse("dense"), Density::Dense);
    assert_eq!(Density::parse(""), Density::Standard);
}

#[test]
fn selects_ranges() {
    let keys: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
    assert_eq!(selection_range_keys(&keys, 3, 1), ["b", "c", "d"]);
    assert_eq!(selection_range_keys(&keys, 2, 9), ["c", "d"]);
    assert!(selection_range_keys(&[], 0, 1).is_empty());
}

#[test]
fn navigates_within_search_and_browse_lists() {
    let browse: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
    let (prev, next) = navigation_targets(&browse, true, None, false, &[], "b");
    assert_eq!(prev.unwrap().path, "a");
    assert_eq!(next.unwrap().path, "c");
    let m = NormalizedMetadata {
        previous_file_path: "z".into(),
        previous_folder_path: "zf".into(),
        ..Default::default()
    };
    let (prev, next) = navigation_targets(&browse, true, Some(&m), false, &[], "a");
    assert_eq!(
        prev,
        Some(NavTarget {
            path: "z".into(),
            folder_path: "zf".into(),
            in_list: false
        })
    );
    assert_eq!(next.unwrap().path, "b");
    let (prev, _) = navigation_targets(&browse, false, Some(&m), false, &[], "a");
    assert!(prev.is_none());
    let search: Vec<String> = ["s1", "s2"].iter().map(|s| s.to_string()).collect();
    let (prev, next) = navigation_targets(&browse, true, None, false, &search, "s1");
    assert_eq!(prev.unwrap().path, "s2");
    assert_eq!(next.unwrap().path, "s2");
}

#[test]
fn centres_the_current_thumbnail() {
    assert_eq!(centred_offset(0, 40, 800.), 0.);
    // 12 + 20 * 106 + 50 is the middle of the 21st thumbnail.
    assert_eq!(centred_offset(20, 40, 800.), 2182. - 400.);
    // The strip is 12 + 40 * 106 - 6 + 12 wide.
    assert_eq!(centred_offset(39, 40, 800.), 4258. - 800.);
    assert_eq!(centred_offset(1, 2, 800.), 0.);
}

#[test]
fn windows_the_filmstrip() {
    assert_eq!(filmstrip_window(0, 10), (0, 10));
    assert_eq!(filmstrip_window(100, 500), (40, 160));
}

fn progress(
    written_bytes: u64,
    total_bytes: u64,
    written_files: u32,
    total_files: u32,
    finalizing: bool,
) -> ScreenshotExportProgress {
    ScreenshotExportProgress {
        running: true,
        finalizing,
        total_files,
        written_files,
        total_bytes,
        written_bytes,
        ..Default::default()
    }
}

#[test]
fn reports_the_export_toast_view() {
    assert_eq!(
        export_toast_view(&progress(50, 200, 1, 4, false), 0),
        ExportToastView::Progress {
            percent: 25,
            written_files: 1
        }
    );
    assert_eq!(
        export_toast_view(&progress(0, 0, 1, 4, false), 0),
        ExportToastView::Progress {
            percent: 25,
            written_files: 1
        }
    );
    assert_eq!(
        export_toast_view(&progress(200, 200, 4, 4, true), 100),
        ExportToastView::Progress {
            percent: 100,
            written_files: 4
        }
    );
    assert_eq!(
        export_toast_view(&progress(200, 200, 4, 4, true), 600),
        ExportToastView::Spinner { written_files: 4 }
    );
    assert_eq!(
        export_toast_view(&progress(900, 200, 4, 4, false), 0),
        ExportToastView::Progress {
            percent: 100,
            written_files: 4
        }
    );
}

#[test]
fn resolves_the_gallery_folder() {
    let tree = ScreenshotFolderTree {
        root_path: "D:\\Root".into(),
        folders: vec![
            folder("D:\\Old", "D:\\Root", "Old", 2, 10),
            folder("D:\\New", "D:\\Root", "New", 1, 20),
            folder("D:\\Empty", "D:\\Root", "Empty", 0, 99),
        ],
    };
    assert_eq!(
        resolve_gallery_folder(Some(&tree), &["D:\\Missing", "D:\\Old"]),
        "D:\\Old"
    );
    assert_eq!(resolve_gallery_folder(Some(&tree), &[""]), "D:\\New");
    let bare = ScreenshotFolderTree {
        root_path: "D:\\Root".into(),
        folders: Vec::new(),
    };
    assert_eq!(resolve_gallery_folder(Some(&bare), &[""]), "D:\\Root");
    assert_eq!(
        resolve_gallery_folder(Some(&bare), &[FAVORITES_FOLDER, "D:\\Root"]),
        FAVORITES_FOLDER
    );
}

#[test]
fn builds_a_root_per_external_folder() {
    let tree = ScreenshotFolderTree {
        root_path: "R".into(),
        folders: vec![
            folder("R\\a", "R", "a", 1, 0),
            folder("E:\\Pics", "", "Pics", 2, 0),
            folder("E:\\Pics\\x", "E:\\Pics", "x", 3, 0),
        ],
    };
    let external = [ScreenshotExternalDirectory {
        path: "E:\\Pics".into(),
        online: false,
        overlaps_primary: false,
    }];
    let roots = build_folder_tree(Some(&tree), &external);
    let paths: Vec<&str> = roots.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, ["E:\\Pics", "R"]);
    assert!(roots[0].offline);
    assert_eq!(roots[0].children[0].name, "x");
    assert!(!roots[1].offline);
    assert_eq!(roots[1].children[0].name, "a");
    assert_eq!(
        find_folder(&roots, "E:\\Pics\\x").map(|f| f.name.as_str()),
        Some("x")
    );
    assert!(build_folder_tree(None, &external).is_empty());
}

#[test]
fn finds_the_external_folder_of_a_path() {
    let dir = |path: &str, overlaps: bool| ScreenshotExternalDirectory {
        path: path.into(),
        online: true,
        overlaps_primary: overlaps,
    };
    let directories = [dir("E:\\Pics\\", false), dir("/mnt/shots", false)];
    assert!(external_directory_for_path("e:/pics/a.png", &directories).is_some());
    assert!(external_directory_for_path("E:\\Pics", &directories).is_some());
    assert!(external_directory_for_path("E:\\Pictures\\a.png", &directories).is_none());
    assert!(external_directory_for_path("/mnt/shots/a.png", &directories).is_some());
    assert!(external_directory_for_path("/MNT/shots/a.png", &directories).is_none());
    let all = [dir("E:\\Pics", true), dir("F:\\", false)];
    let active = active_external_directories(&all);
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].path, "F:\\");
}

#[test]
fn marks_players_inferred_from_history() {
    let m = normalize_metadata(&json!({ "inferredFromHistory": true }), &json!({}));
    assert!(m.inferred_from_history);
    let m = normalize_metadata(&json!({ "inferredFromHistory": "true" }), &json!({}));
    assert!(!m.inferred_from_history);
}

#[test]
fn deleting_the_only_search_result_has_no_neighbor_to_open() {
    let only = ["a".to_string()];
    let (prev, next) = navigation_targets(&[], false, None, false, &only, "a");
    assert_eq!(neighbor_after_delete(prev, next, "a"), None);
    let two = ["a".to_string(), "b".to_string()];
    let (prev, next) = navigation_targets(&[], false, None, false, &two, "b");
    let neighbor = neighbor_after_delete(prev, next, "b");
    assert_eq!(neighbor.map(|t| t.path).as_deref(), Some("a"));
}
