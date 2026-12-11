//! `vrchatDefaultEmojis` (`shared/constants/vrchatDefaultEmojis.ts`): the
//! default boop emoji, by id, with their name and the preview on the VRChat
//! wiki (`defaultEmojiName`, `defaultEmojiPreviewUrl`).

/// `defaultEmojiCatalog`: name and preview file.
const CATALOG: &[(&str, &str)] = &[
    ("Angry", "Angry.webp"),
    ("Blushing", "Blush.webp"),
    ("Crying", "Crying.webp"),
    ("Frown", "Frown.webp"),
    ("Hand Wave", "Handwave.webp"),
    ("Hang Ten", "Summer_Hangten.webp"),
    ("In Love", "Inlove.webp"),
    ("Jack O Lantern", "Fall_Jackolantern.webp"),
    ("Kiss", "Kiss.webp"),
    ("Laugh", "Laugh.webp"),
    ("Skull", "Fall_Skull.webp"),
    ("Smile", "Smile.webp"),
    ("Spooky Ghost", "Fall_Ghost.webp"),
    ("Stoic", "Stoic.webp"),
    ("Sunglasses", "Sunglasses.webp"),
    ("Thinking", "Thinking.webp"),
    ("Thumbs Down", "Dislike.webp"),
    ("Thumbs Up", "Like.webp"),
    ("Tongue Out", "Tongue.webp"),
    ("Wow", "Wow.webp"),
    ("Arrow Point", "Accessibility_Arrow.webp"),
    ("Can't see", "Accessibility_Blind.webp"),
    ("Hourglass", "Accessibility_Hourglass.webp"),
    ("Keyboard", "Accessibility_Keyboard.webp"),
    ("No Headphones", "Accessibility_Deafened.webp"),
    ("No Mic", "Accessibility_Muted.webp"),
    ("Portal", "Accessibility_Portal.webp"),
    ("Shush", "Accessibility_Shush.webp"),
    ("Bats", "Fall_Bat.webp"),
    ("Cloud", "Cloud.webp"),
    ("Fire", "Fire.webp"),
    ("Snow Fall", "Winter_Snowflake.webp"),
    ("Snowball", "Snowball_-_emoji_animation_type.gif"),
    ("Splash", "Summer_Splash.webp"),
    ("Web", "Fall_Web.webp"),
    ("Beer", "Beer.webp"),
    ("Candy", "Fall_Candy.webp"),
    ("Candy Cane", "Winter_Candycane.webp"),
    ("Candy Corn", "Fall_CandyCorn.webp"),
    ("Champagne", "Winter_Champagneclink.webp"),
    ("Drink", "Summer_Coconut_Drink.webp"),
    ("Gingerbread", "Winter_Gingerbreadman.webp"),
    ("Ice Cream", "Summer_Icecream.webp"),
    ("Pineapple", "Summer_Pineapple.webp"),
    ("Pizza", "Pizza.webp"),
    ("Tomato", "Tomato.webp"),
    ("Beachball", "Summer_Beachball.webp"),
    ("Coal", "Winter_Coal.webp"),
    ("Confetti", "Winter_ConfettiPopper.webp"),
    ("Gift", "Gift.webp"),
    ("Gifts", "Winter_Gifts.webp"),
    ("Life Ring", "Lifering.webp"),
    ("Mistletoe", "Winter_Mistletoe.webp"),
    ("Money", "Money.webp"),
    ("Neon Shades", "Summer_Neonshades.webp"),
    ("Sun Lotion", "Summer_Sunlotion.webp"),
    ("Boo", "Fall_BOO.webp"),
    ("Broken Heart", "Brokenheart.webp"),
    ("Exclamation", "Exclaim.webp"),
    ("Go", "Go.webp"),
    ("Heart", "Love.webp"),
    ("Music Note", "Music.webp"),
    ("Question", "Question.webp"),
    ("Stop", "Stop.webp"),
    ("Zzz", "ZZZZ.webp"),
];

/// `defaultEmojiId`.
fn id_of(name: &str) -> String {
    format!("default_{}", name.replace(' ', "_").to_lowercase())
}

fn find(emoji_id: &str) -> Option<&'static (&'static str, &'static str)> {
    CATALOG.iter().find(|(name, _)| id_of(name) == emoji_id)
}

/// `defaultEmojiName`: the catalog's name, else the id without `default_`
/// and with spaces.
pub(super) fn name(emoji_id: &str) -> String {
    match find(emoji_id) {
        Some((name, _)) => (*name).to_string(),
        None => emoji_id
            .strip_prefix("default_")
            .unwrap_or(emoji_id)
            .replace('_', " "),
    }
}

/// `defaultEmojiPreviewUrl`: empty for an unknown id.
pub(super) fn preview_url(emoji_id: &str) -> String {
    find(emoji_id)
        .map(|(_, file)| format!("https://wiki-files.vrchat.com/{file}"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_follow_the_name() {
        assert_eq!(id_of("Can't see"), "default_can't_see");
        assert_eq!(id_of("Hand Wave"), "default_hand_wave");
    }

    #[test]
    fn known_emoji_have_a_name_and_a_preview() {
        assert_eq!(name("default_hand_wave"), "Hand Wave");
        assert_eq!(
            preview_url("default_heart"),
            "https://wiki-files.vrchat.com/Love.webp"
        );
    }

    #[test]
    fn unknown_emoji_fall_back_to_the_id() {
        assert_eq!(name("default_mystery_face"), "mystery face");
        assert_eq!(preview_url("default_mystery_face"), "");
    }
}
