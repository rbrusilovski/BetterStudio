//! macOS. Decision 0020 proposes `sandbox-exec` with a profile of our own; it isn't switched on yet.

use super::Holder;

/// What holds Blender on macOS.
pub(super) fn holder() -> Option<&'static dyn Holder> {
    None
}
