//! Motion (REQ-VIS-6): short, optional, and off when reduced motion is set.

/// The longest any interface animation may run, in milliseconds.
pub const MAX_MOTION_MS: u32 = 200;

/// The duration to use for an animation that asks for `requested_ms`: zero when reduced motion is
/// set (`appearance.reduced_motion`), otherwise capped at [`MAX_MOTION_MS`].
pub fn motion_duration_ms(requested_ms: u32, reduced_motion: bool) -> u32 {
    if reduced_motion {
        0
    } else {
        requested_ms.min(MAX_MOTION_MS)
    }
}
