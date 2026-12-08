//! Mutual circles of people outside the friends list
//! (`mutualFriendsStrangers.ts`): the friend ids a stranger shares with the
//! user, the named circle holding most of them, and the circles a room's
//! players share. Consumers of the player list and the user dialog read
//! these; the graph page itself does not.

#![allow(dead_code)]

use std::collections::HashMap;

use super::community::Community;
use super::model::{is_valid_id, normalize_id};

/// `ROOM_CIRCLE_MIN_MEMBERS` and `ROOM_CIRCLE_LIMIT`.
const ROOM_CIRCLE_MIN_MEMBERS: usize = 2;
const ROOM_CIRCLE_LIMIT: usize = 2;

/// `mutualFriendIdsOf`: the usable ids once each, in order.
pub fn mutual_friend_ids_of<'a>(ids: impl IntoIterator<Item = Option<&'a str>>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    ids.into_iter()
        .flatten()
        .map(normalize_id)
        .filter(|id| is_valid_id(id))
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

/// `namedCommunityOf`: the community at `index`, when it is named.
pub fn named_community_of(index: Option<usize>, communities: &[Community]) -> Option<&Community> {
    communities.get(index?).filter(|c| c.is_named)
}

/// `dominantMutualFriendCommunity`: the named circle holding most of
/// `friend_ids`; on a tie the one with the lower index.
pub fn dominant_mutual_friend_community<'a>(
    friend_ids: &[String],
    community_index_by_id: &HashMap<String, usize>,
    communities: &'a [Community],
) -> Option<&'a Community> {
    let mut counts: Vec<(usize, usize)> = Vec::new();
    for id in friend_ids {
        let Some(community) =
            named_community_of(community_index_by_id.get(id).copied(), communities)
        else {
            continue;
        };
        match counts
            .iter_mut()
            .find(|(index, _)| *index == community.index)
        {
            Some((_, count)) => *count += 1,
            None => counts.push((community.index, 1)),
        }
    }
    let mut best: Option<(usize, usize)> = None;
    for (index, count) in counts {
        let better = match best {
            None => true,
            Some((best_index, best_count)) => {
                count > best_count || (count == best_count && index < best_index)
            }
        };
        if better {
            best = Some((index, count));
        }
    }
    best.and_then(|(index, _)| communities.get(index))
}

/// `summarizeRoomMutualCircles`: at most two circles shared by at least two
/// players, the most shared first.
pub fn summarize_room_mutual_circles<'a>(dominant: &[Option<&'a Community>]) -> Vec<&'a Community> {
    let mut counts: Vec<(&'a Community, usize)> = Vec::new();
    for community in dominant.iter().flatten() {
        match counts.iter_mut().find(|(c, _)| c.index == community.index) {
            Some((_, count)) => *count += 1,
            None => counts.push((community, 1)),
        }
    }
    counts.retain(|(_, count)| *count >= ROOM_CIRCLE_MIN_MEMBERS);
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.index.cmp(&b.0.index)));
    counts
        .into_iter()
        .take(ROOM_CIRCLE_LIMIT)
        .map(|(community, _)| community)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mutual_graph::model::EMPTY_USER_ID;

    fn community(index: usize, is_named: bool) -> Community {
        Community {
            index,
            size: 10 - index,
            label: format!("anchor_{index}"),
            is_named,
        }
    }

    fn communities() -> Vec<Community> {
        vec![community(0, true), community(1, true), community(2, false)]
    }

    fn index_by_id() -> HashMap<String, usize> {
        [
            ("usr_a", 0),
            ("usr_b", 1),
            ("usr_c", 1),
            ("usr_d", 2),
            ("usr_e", 2),
            ("usr_f", 2),
        ]
        .into_iter()
        .map(|(id, index)| (id.to_string(), index))
        .collect()
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn keeps_disclosed_mutual_friend_ids_once_in_response_order() {
        let rows = [
            Some(" usr_b "),
            Some(EMPTY_USER_ID),
            Some("usr_a"),
            Some("usr_b"),
            None,
        ];
        assert_eq!(mutual_friend_ids_of(rows), ids(&["usr_b", "usr_a"]));
    }

    #[test]
    fn picks_the_named_circle_holding_most_of_the_shared_friends() {
        let all = communities();
        let picked = dominant_mutual_friend_community(
            &ids(&["usr_a", "usr_b", "usr_c", "usr_d", "usr_e", "usr_f"]),
            &index_by_id(),
            &all,
        );
        assert_eq!(picked, Some(&all[1]));
    }

    #[test]
    fn breaks_ties_toward_the_lower_circle_and_ignores_unnamed_ones() {
        let all = communities();
        let tie = dominant_mutual_friend_community(
            &ids(&["usr_b", "usr_a", "usr_d"]),
            &index_by_id(),
            &all,
        );
        assert_eq!(tie, Some(&all[0]));
        let none =
            dominant_mutual_friend_community(&ids(&["usr_d", "usr_unknown"]), &index_by_id(), &all);
        assert_eq!(none, None);
    }

    #[test]
    fn lists_at_most_two_circles_shared_by_at_least_two_players() {
        let all = communities();
        let extra = community(3, true);
        let summary = summarize_room_mutual_circles(&[
            Some(&all[1]),
            Some(&all[0]),
            Some(&all[1]),
            Some(&all[0]),
            Some(&all[1]),
            Some(&extra),
            None,
        ]);
        assert_eq!(summary, vec![&all[1], &all[0]]);
        assert!(summarize_room_mutual_circles(&[Some(&all[0]), Some(&all[1]), None]).is_empty());
    }
}
