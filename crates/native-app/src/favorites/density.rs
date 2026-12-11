//! `favoritesDensity.ts`: the card sizes of the standard and compact
//! densities.

use super::Kind;

/// Extra height of a card that shows its group label.
const GROUP_LABEL_EXTRA_HEIGHT: f32 = 16.;

/// `FavoritesDensity`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Standard,
    Compact,
}

impl Density {
    pub fn key(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Compact => "compact",
        }
    }

    /// `labelKey` of `FAVORITES_DENSITY_OPTIONS`.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Standard => "view.friends_locations.density_options.standard",
            Self::Compact => "view.friends_locations.density_options.compact",
        }
    }

    /// `DEFAULT_FAVORITES_DENSITY_BY_KIND`.
    pub fn default_for(kind: Kind) -> Self {
        match kind {
            Kind::Friend => Self::Compact,
            Kind::World | Kind::Avatar => Self::Standard,
        }
    }

    /// `sanitizeFavoritesDensity`. The density is kept as a value, not as
    /// the web's stored text, so only the tests read text.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn sanitize(kind: Kind, value: &str) -> Self {
        match value.trim() {
            "standard" => Self::Standard,
            "compact" => Self::Compact,
            _ => Self::default_for(kind),
        }
    }
}

/// `FavoritesDensityConfig`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Config {
    /// A cover image over the text.
    Cover {
        value: Density,
        grid_min_width: f32,
        grid_gap: f32,
        text_area_height: f32,
        image_aspect_ratio: f32,
    },
    /// A media tile beside the text.
    Row {
        value: Density,
        grid_min_width: f32,
        grid_gap: f32,
        row_height: f32,
        media_width: f32,
        media_height: f32,
    },
}

impl Config {
    pub fn value(&self) -> Density {
        match self {
            Self::Cover { value, .. } | Self::Row { value, .. } => *value,
        }
    }

    pub fn grid_min_width(&self) -> f32 {
        match self {
            Self::Cover { grid_min_width, .. } | Self::Row { grid_min_width, .. } => {
                *grid_min_width
            }
        }
    }

    pub fn grid_gap(&self) -> f32 {
        match self {
            Self::Cover { grid_gap, .. } | Self::Row { grid_gap, .. } => *grid_gap,
        }
    }
}

/// `getFavoritesDensityConfig`.
pub fn config(kind: Kind, density: Density) -> Config {
    match (kind, density) {
        (Kind::Friend, Density::Standard) => Config::Row {
            value: density,
            grid_min_width: 260.,
            grid_gap: 10.,
            row_height: 72.,
            media_width: 44.,
            media_height: 44.,
        },
        (Kind::Friend, Density::Compact) => Config::Row {
            value: density,
            grid_min_width: 260.,
            grid_gap: 8.,
            row_height: 52.,
            media_width: 36.,
            media_height: 36.,
        },
        (_, Density::Standard) => Config::Cover {
            value: density,
            grid_min_width: 220.,
            grid_gap: 10.,
            text_area_height: 60.,
            image_aspect_ratio: 4. / 3.,
        },
        (_, Density::Compact) => Config::Row {
            value: density,
            grid_min_width: 240.,
            grid_gap: 8.,
            row_height: 60.,
            media_width: 64.,
            media_height: 48.,
        },
    }
}

/// `getFavoritesCardHeight`.
pub fn card_height(config: &Config, column_width: f32, show_group_label: bool) -> f32 {
    let extra = if show_group_label {
        GROUP_LABEL_EXTRA_HEIGHT
    } else {
        0.
    };
    match config {
        Config::Cover {
            image_aspect_ratio,
            text_area_height,
            ..
        } => (column_width / image_aspect_ratio).round() + text_area_height + extra,
        Config::Row { row_height, .. } => row_height + extra,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_by_kind() {
        assert_eq!(Density::default_for(Kind::Friend), Density::Compact);
        assert_eq!(Density::default_for(Kind::World), Density::Standard);
        assert_eq!(Density::sanitize(Kind::Friend, "bogus"), Density::Compact);
        assert_eq!(
            Density::sanitize(Kind::World, " compact "),
            Density::Compact
        );
    }

    #[test]
    fn card_heights() {
        let cover = config(Kind::World, Density::Standard);
        assert_eq!(card_height(&cover, 220., false), 165. + 60.);
        assert_eq!(card_height(&cover, 220., true), 165. + 60. + 16.);
        let row = config(Kind::World, Density::Compact);
        assert_eq!(card_height(&row, 240., false), 60.);
        let friend = config(Kind::Friend, Density::Standard);
        assert_eq!(card_height(&friend, 260., true), 88.);
    }

    #[test]
    fn grid_sizes() {
        let friend = config(Kind::Friend, Density::Compact);
        assert_eq!((friend.grid_min_width(), friend.grid_gap()), (260., 8.));
        let world = config(Kind::Avatar, Density::Compact);
        assert_eq!((world.grid_min_width(), world.grid_gap()), (240., 8.));
    }
}
