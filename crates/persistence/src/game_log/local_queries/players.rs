//! Per-player totals for one instance, built from its join/leave events.

use std::collections::HashMap;

use vrcx_0_contracts::game_log_query::GameLogInstancePlayerOutput;

pub(super) struct JoinLeaveEvent {
    pub row_id: i64,
    pub created_at: String,
    pub display_name: String,
    pub user_id: String,
    pub time: i64,
    pub kind: String,
}

/// Folds events (oldest first) into one row per player: first join, last
/// leave, summed time and join count. Players without a user id are kept per
/// event. Rows come back longest time first, ties in first-seen order.
pub(super) fn aggregate_instance_players(
    events: impl IntoIterator<Item = JoinLeaveEvent>,
) -> Vec<GameLogInstancePlayerOutput> {
    let mut players: Vec<GameLogInstancePlayerOutput> = Vec::new();
    let mut index_by_key: HashMap<String, usize> = HashMap::new();
    for event in events {
        let display_name = event.display_name.trim().to_string();
        let user_id = event.user_id.trim().to_string();
        let key = if user_id.is_empty() {
            let name = if display_name.is_empty() {
                "anonymous"
            } else {
                &display_name
            };
            format!("{name}:{}", event.row_id)
        } else {
            user_id.clone()
        };
        let left = event.kind == "OnPlayerLeft";
        let joined = event.kind == "OnPlayerJoined";
        let existing = index_by_key.get(&key).map(|&index| &players[index]);

        let mut time = event.time.max(0);
        let mut count = 0;
        let mut created_at = event.created_at.clone();
        let mut left_at = if left {
            event.created_at.clone()
        } else {
            String::new()
        };
        if let Some(previous) = existing {
            time += previous.time;
            count = previous.count;
            created_at = previous.created_at.clone();
            if !left {
                left_at = previous.left_at.clone();
            }
        }
        if joined {
            if count == 0 {
                created_at = event.created_at.clone();
            }
            count += 1;
        }
        let display_name = existing
            .map(|previous| previous.display_name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or(display_name);
        let row = GameLogInstancePlayerOutput {
            row_id: event.row_id,
            created_at,
            left_at,
            display_name,
            user_id,
            time,
            count,
        };
        match index_by_key.get(&key) {
            Some(&index) => players[index] = row,
            None => {
                index_by_key.insert(key, players.len());
                players.push(row);
            }
        }
    }
    players.sort_by(|left, right| right.time.cmp(&left.time));
    players
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(
        row_id: i64,
        at: &str,
        name: &str,
        user: &str,
        time: i64,
        kind: &str,
    ) -> JoinLeaveEvent {
        JoinLeaveEvent {
            row_id,
            created_at: at.into(),
            display_name: name.into(),
            user_id: user.into(),
            time,
            kind: kind.into(),
        }
    }

    #[test]
    fn keeps_first_join_and_last_leave_and_sums_time() {
        let players = aggregate_instance_players([
            event(1, "12:00", "Ava", "usr_ava", 0, "OnPlayerJoined"),
            event(2, "12:07", "Ava", "usr_ava", 420_000, "OnPlayerLeft"),
            event(3, "12:10", "Ava Renamed", "usr_ava", 0, "OnPlayerJoined"),
            event(4, "12:12", "Ava", "usr_ava", 120_000, "OnPlayerLeft"),
        ]);
        assert_eq!(players.len(), 1);
        let ava = &players[0];
        assert_eq!(ava.row_id, 4);
        assert_eq!(ava.created_at, "12:00");
        assert_eq!(ava.left_at, "12:12");
        assert_eq!(ava.time, 540_000);
        assert_eq!(ava.count, 2);
        assert_eq!(ava.display_name, "Ava");
    }

    #[test]
    fn rejoining_keeps_the_last_leave_time() {
        let players = aggregate_instance_players([
            event(1, "12:00", "Bo", "usr_bo", 0, "OnPlayerJoined"),
            event(2, "12:05", "Bo", "usr_bo", 300_000, "OnPlayerLeft"),
            event(3, "12:06", "Bo", "usr_bo", 0, "OnPlayerJoined"),
        ]);
        assert_eq!(players[0].left_at, "12:05");
        assert_eq!(players[0].count, 2);
    }

    #[test]
    fn players_without_ids_stay_separate_and_rows_sort_by_time() {
        let players = aggregate_instance_players([
            event(1, "12:00", " Anon ", "", 0, "OnPlayerJoined"),
            event(2, "12:01", "", "", 50, "OnPlayerLeft"),
            event(3, "12:02", "Cy", " usr_cy ", 900, "OnPlayerLeft"),
        ]);
        assert_eq!(players.len(), 3);
        assert_eq!(players[0].user_id, "usr_cy");
        assert_eq!(players[1].display_name, "");
        assert_eq!(players[2].display_name, "Anon");
    }
}
