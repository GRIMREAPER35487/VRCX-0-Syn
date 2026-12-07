//! The app's dialogs (`src/components/dialogs/`). Each dialog lives in its
//! own file and plugs into the `EntityActions` hook that opens it, so
//! callers keep using `entity::actions::open_user`, `boop` and the rest.

use crate::entity::actions::EntityActions;

/// Sets each dialog's `EntityActions` hook. `Shell::new` calls this once,
/// before it installs the global. A new dialog adds its `mod` line above
/// and one assignment here, such as
/// `actions.open_user = Some(Rc::new(user::open));`.
pub fn register(actions: &mut EntityActions) {
    let _ = actions;
}
