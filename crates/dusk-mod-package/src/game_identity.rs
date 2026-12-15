//! The fixed signature identifying a Dusk game executable to the launcher.
//! This is neither a mod API version nor a per-build id, and proves no authenticity.

/// Embedded by both the ordinary game and launcher-generated native game executables.
pub const MARK: [u8; 21] = *b"dusk-game-executable;";
