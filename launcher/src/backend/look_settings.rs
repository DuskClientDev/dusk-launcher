//! The launcher look's part of `settings.json`: the accent kept per theme, the effects and reduced
//! motion, each dropped alone when it isn't one, and an old light appearance moved to the Taiga
//! theme.
use super::{Appearance, Settings};
use serde_json::{Map, Value};

/// Drops the look's fields that aren't what they say, each alone, before the rest is read.
pub(super) fn tidy(fields: &mut Map<String, Value>) {
    // An accent per theme that isn't one is dropped alone; a map that isn't one, whole.
    match fields.get_mut("theme_accents") {
        Some(Value::Object(accents)) => accents
            .retain(|_, a| serde_json::from_value::<crate::themes::Accent>(a.clone()).is_ok()),
        Some(_) => {
            fields.remove("theme_accents");
        }
        None => {}
    }
    // Effects keep their flags that are true or false; one that isn't stays on.
    match fields.get_mut("effects") {
        Some(Value::Object(flags)) => flags.retain(|_, v| v.is_boolean()),
        Some(_) => {
            fields.remove("effects");
        }
        None => {}
    }
    if fields
        .get("reduce_motion")
        .is_some_and(|v| !v.is_boolean() && !v.is_null())
    {
        fields.remove("reduce_motion");
    }
    // A malformed marker means "older than the remade palettes": drop it so `settle` clears the
    // stale per-theme accents once.
    if fields
        .get("palette_version")
        .is_some_and(|v| !v.is_u64())
    {
        fields.remove("palette_version");
    }
}

/// A theme is one look now: light appearance is migrated away, and saved theme/accents are kept.
/// Palette version is bumped when shipped theme palettes change, so stale per-theme accents don't
/// override the new defaults.
pub(super) fn settle(settings: &mut Settings) {
    if settings.palette_version.unwrap_or(0) < 3 {
        settings.theme_accents.clear();
        // A file from before the remade palettes still carries old per-theme accents; clear
        // them once and let the current theme use its own accent again. The top-level accent
        // is the player's own pick (Dusk's own), so it stays unless a theme is set.
        if settings.theme.is_some() {
            settings.accent =
                crate::themes::starting_accent(settings.theme.as_deref(), &settings.theme_accents);
        }
        settings.palette_version = Some(3);
    }
    if settings.appearance == Appearance::Light {
        // Light mode is no longer a separate appearance; keep the selected theme (or default).
        settings.appearance = Appearance::Dark;
    }
}

#[cfg(test)]
mod tests {
    use super::Settings;

    /// A wrong accent under one theme, or a motion choice that isn't one, loses only itself.
    #[test]
    fn theme_accents_and_motion_survive_bad_entries() {
        let s = Settings::parse(
            r##"{"palette_version": 3,
                "theme_accents": {"sunrise": "#c2366f", "nord": 12, "dusk": "teal"},
                "reduce_motion": "yes", "game_args": "--x"}"##,
        );
        assert_eq!(s.game_args, "--x");
        assert_eq!(s.reduce_motion, None);
        assert_eq!(s.theme_accents.len(), 2);
        assert_eq!(s.theme_accents["dusk"], crate::themes::Accent::TEAL);
        let s = Settings::parse(
            r#"{"palette_version": 1, "theme_accents": [1], "reduce_motion": true}"#,
        );
        assert!(s.theme_accents.is_empty());
        assert_eq!(s.reduce_motion, Some(true));
        let saved = serde_json::to_string(&Settings::default()).unwrap();
        assert!(!saved.contains("palette_version") && !saved.contains("theme_accents") && !saved.contains("reduce_motion"));
    }

    /// Old files had the previous palettes' accents saved under each theme; they must not win over
    /// the remade colours. The marker makes this happen once, not every start.
    #[test]
    fn old_theme_accents_are_cleared_once() {
        let old = Settings::parse(
            r##"{"theme":"hypr_neon","accent":"#3fe0ff",
                "theme_accents":{"hypr_neon":"#3fe0ff","dusk":"#7fb59a"},"game_args":"--x"}"##,
        );
        assert!(old.theme_accents.is_empty());
        assert_eq!(
            old.accent,
            crate::themes::starting_accent(Some("hypr_neon"), &Default::default())
        );
        assert_ne!(old.accent, crate::themes::Accent::from_rgb(0x3fe0ff));
        assert_eq!(old.palette_version, Some(3));
        assert_eq!(old.game_args, "--x");

        let kept = Settings {
            theme: old.theme.clone(),
            accent: old.accent,
            palette_version: old.palette_version,
            theme_accents: [( "hypr_neon".to_string(), crate::themes::Accent::PINK )].into(),
            ..Default::default()
        };
        let saved = serde_json::to_string(&kept).unwrap();
        let reread = Settings::parse(&saved);
        assert_eq!(reread.theme_accents["hypr_neon"], crate::themes::Accent::PINK);
    }

    #[test]
    fn effects_keep_their_good_flags_and_a_bad_effects_loses_nothing_else() {
        let s =
            Settings::parse(r#"{"effects": {"glow": false, "sheen": "no"}, "game_args": "--x"}"#);
        assert_eq!(s.game_args, "--x");
        assert!(!s.effects.glow && s.effects.gradients && s.effects.sheen);
        let s = Settings::parse(r#"{"effects": 3, "game_args": "--x"}"#);
        assert_eq!(
            (s.game_args.as_str(), s.effects),
            ("--x", crate::effects::Effects::ALL)
        );
    }
}
