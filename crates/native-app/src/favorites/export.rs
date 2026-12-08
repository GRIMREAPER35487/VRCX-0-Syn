//! `favoritesExport.ts`: the CSV of the favourites the export dialog shows.

use super::model::Item;
use super::Kind;

pub const EXPORT_ALL_VALUE: &str = "__all__";
pub const EXPORT_NONE_VALUE: &str = "__none__";

/// `FavoriteExportField`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Id,
    Name,
    Status,
    Author,
    Thumbnail,
    Group,
    Source,
}

/// `FavoriteExportFieldOption`.
#[derive(Clone, Copy, Debug)]
pub struct FieldOption {
    pub label: &'static str,
    pub value: Field,
}

const FRIEND_FIELDS: [FieldOption; 5] = [
    FieldOption {
        label: "ID",
        value: Field::Id,
    },
    FieldOption {
        label: "Name",
        value: Field::Name,
    },
    FieldOption {
        label: "Status",
        value: Field::Status,
    },
    FieldOption {
        label: "Group",
        value: Field::Group,
    },
    FieldOption {
        label: "Source",
        value: Field::Source,
    },
];

const ENTITY_FIELDS: [FieldOption; 6] = [
    FieldOption {
        label: "ID",
        value: Field::Id,
    },
    FieldOption {
        label: "Name",
        value: Field::Name,
    },
    FieldOption {
        label: "Author",
        value: Field::Author,
    },
    FieldOption {
        label: "Thumbnail",
        value: Field::Thumbnail,
    },
    FieldOption {
        label: "Group",
        value: Field::Group,
    },
    FieldOption {
        label: "Source",
        value: Field::Source,
    },
];

/// `getFavoriteExportFieldOptions`.
pub fn field_options(kind: Kind) -> &'static [FieldOption] {
    if kind == Kind::Friend {
        &FRIEND_FIELDS
    } else {
        &ENTITY_FIELDS
    }
}

/// What the CSV reads of an item (`FavoriteExportItem`). `author_name` is
/// `None` when the item has none, so the subtitle stands in.
#[derive(Clone, Debug, Default)]
pub struct ExportItem {
    pub id: String,
    pub source: String,
    pub title: String,
    pub subtitle: String,
    pub author_name: Option<String>,
    pub status_label: String,
    pub image_url: String,
    pub group_key: String,
    pub group_label: String,
}

impl From<&Item> for ExportItem {
    fn from(item: &Item) -> Self {
        Self {
            id: item.id.clone(),
            source: item.source.key().to_string(),
            title: item.title.clone(),
            subtitle: item.subtitle.clone(),
            author_name: (item.kind != Kind::Friend).then(|| item.author_name.clone()),
            status_label: item.status_label.clone(),
            image_url: item.image_url.clone(),
            group_key: item.group_key.clone(),
            group_label: item.group_label.clone(),
        }
    }
}

/// `needsCsvQuotes`.
fn needs_quotes(text: &str) -> bool {
    text.contains(',') || text.contains('"') || text.chars().any(|c| (c as u32) <= 31)
}

/// `formatCsvField`.
pub fn format_field(text: &str) -> String {
    if needs_quotes(text) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

fn value_of(item: &ExportItem, field: Field) -> String {
    let or = |first: &str, second: &str| {
        if first.is_empty() {
            second.to_string()
        } else {
            first.to_string()
        }
    };
    match field {
        Field::Id => item.id.clone(),
        Field::Name => item.title.clone(),
        Field::Status => or(&item.status_label, &item.subtitle),
        Field::Author => item
            .author_name
            .clone()
            .unwrap_or_else(|| item.subtitle.clone()),
        Field::Thumbnail => item.image_url.clone(),
        Field::Group => or(&item.group_label, &item.group_key),
        Field::Source => item.source.clone(),
    }
}

/// `buildFavoriteExportCsv`: the labels row and one row per item; with no
/// (valid) fields chosen, every field of the kind.
pub fn build_csv(items: &[ExportItem], kind: Kind, selected: Option<&[Field]>) -> String {
    let options = field_options(kind);
    let chosen: Vec<Field> = match selected {
        Some(fields) if !fields.is_empty() => fields.to_vec(),
        _ => options.iter().map(|o| o.value).collect(),
    };
    let fields: Vec<Field> = chosen
        .into_iter()
        .filter(|f| options.iter().any(|o| o.value == *f))
        .collect();
    let label_of = |field: Field| {
        options
            .iter()
            .find(|o| o.value == field)
            .map_or("", |o| o.label)
    };
    let mut lines = vec![fields
        .iter()
        .map(|f| label_of(*f))
        .collect::<Vec<_>>()
        .join(",")];
    for item in items {
        lines.push(
            fields
                .iter()
                .map(|f| format_field(&value_of(item, *f)))
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(kind: Kind) -> Vec<Field> {
        field_options(kind).iter().map(|o| o.value).collect()
    }

    #[test]
    fn friend_and_entity_fields() {
        assert_eq!(
            values(Kind::Friend),
            [
                Field::Id,
                Field::Name,
                Field::Status,
                Field::Group,
                Field::Source
            ]
        );
        assert_eq!(
            values(Kind::World),
            [
                Field::Id,
                Field::Name,
                Field::Author,
                Field::Thumbnail,
                Field::Group,
                Field::Source
            ]
        );
    }

    #[test]
    fn exports_friends_with_labels_and_csv_escaping() {
        let item = ExportItem {
            id: "usr_1".into(),
            title: "Maple, Test".into(),
            status_label: "online".into(),
            group_label: "Best Friends".into(),
            source: "remote".into(),
            ..Default::default()
        };
        assert_eq!(
            build_csv(
                &[item],
                Kind::Friend,
                Some(&[Field::Name, Field::Status, Field::Group])
            ),
            "Name,Status,Group\n\"Maple, Test\",online,Best Friends"
        );
    }

    #[test]
    fn exports_worlds_with_author_and_thumbnail() {
        let item = ExportItem {
            id: "wrld_1".into(),
            title: "Hangout".into(),
            subtitle: "World Author".into(),
            image_url: "https://example.test/thumb.png".into(),
            group_key: "worlds1".into(),
            source: "local".into(),
            ..Default::default()
        };
        assert_eq!(
            build_csv(&[item], Kind::World, None),
            "ID,Name,Author,Thumbnail,Group,Source\nwrld_1,Hangout,World Author,https://example.test/thumb.png,worlds1,local"
        );
    }

    #[test]
    fn prefers_author_name_and_keeps_unavailable_authors_empty() {
        let items = [
            ExportItem {
                id: "wrld_1".into(),
                author_name: Some("Real Author".into()),
                subtitle: "Real Author".into(),
                ..Default::default()
            },
            ExportItem {
                id: "wrld_2".into(),
                author_name: Some(String::new()),
                subtitle: "World details unavailable".into(),
                ..Default::default()
            },
        ];
        assert_eq!(
            build_csv(&items, Kind::World, Some(&[Field::Id, Field::Author])),
            "ID,Author\nwrld_1,Real Author\nwrld_2,"
        );
    }

    #[test]
    fn quotes_fields_with_quotes_and_control_characters() {
        assert_eq!(format_field("a\"b"), "\"a\"\"b\"");
        assert_eq!(format_field("a\nb"), "\"a\nb\"");
        assert_eq!(format_field("plain"), "plain");
    }

    #[test]
    fn drops_fields_the_kind_does_not_have() {
        assert_eq!(
            build_csv(&[], Kind::Friend, Some(&[Field::Author, Field::Id])),
            "ID"
        );
    }
}
