//! Windows. Decision 0020 proposes a less privileged AppContainer; it isn't switched on yet.

use super::Holder;

/// What holds Blender on Windows.
pub(super) fn holder() -> Option<&'static dyn Holder> {
    None
}
