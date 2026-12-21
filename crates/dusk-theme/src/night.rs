//! The launcher's night look ("Night" in `docs/design-system.md`): a pixel night sky that turns to
//! a sunset at the bottom, plates over it only where text needs them, one violet for the main
//! action, focus and progress, and Bricolage Grotesque (SIL OFL 1.1, `fonts/OFL-BricolageGrotesque.txt`).
//! Light players get the same look at dawn ([`DAWN`]). The game's menus don't use it.
use crate::{step, Blocks, Step, Web};

/// The UI family (optical size 14: Regular, Medium, SemiBold, Bold) and the display family
/// (Bold at optical size 72, for page and instance names). Mono stays [`crate::MONO`].
pub const FONT: &str = "Bricolage Grotesque";
pub const DISPLAY_FONT: &str = "Bricolage Grotesque Display";

/// Instance names and page titles, in [`DISPLAY_FONT`].
pub const DISPLAY: Step = step(
    "night-display",
    56.,
    Web::Fluid(40., 72.),
    1.,
    -0.035,
    700,
    false,
);
/// Section and card heads.
pub const TITLE: Step = step("night-title", 20., Web::Fixed, 1.25, -0.01, 700, false);
/// Text, rows, buttons and navigation.
pub const UI: Step = step("night-ui", 14., Web::Fixed, 1.45, -0.005, 500, false);
/// One-line states and details under a name ("Ready · 26.3").
pub const CAPTION: Step = step("night-caption", 12., Web::Fixed, 1.4, 0., 400, false);
/// A screen uses two or three of these, plus [`crate::MICRO`] for paths and counts.
pub const TYPE: [Step; 4] = [DISPLAY, TITLE, UI, CAPTION];

/// Corners. The night look is square: plates, buttons, fields and focus rings have no rounded
/// corners and no stepped cuts. [`PIXEL_CORNER`] stays for the cut helpers' tests and callers;
/// zero draws a plain rectangle.
pub const PIXEL_CORNER: f32 = 0.;
pub const RADIUS_CONTROL: f32 = 0.;
/// The main action (Play) is taller than the other controls.
pub const PLAY: f32 = 56.;

/// How many of the sky's stops, from the top, can sit behind text without a plate: the night's
/// lower stops (the sunset) are too bright for light text, so text there always has a plate.
pub const UNCARDED_STOPS: usize = 3;

/// What drifts or glows over a theme's sky besides the clouds, in the colours the theme gives it
/// (`launcher/scenery/src/sky.rs` draws it, a few steps a second; nothing under reduced motion or in
/// performance mode).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mood {
    Plain,
    /// Light shafts from the surface (colour) and rising bubbles (rim, shine).
    Water([u32; 3]),
    /// Falling leaves in three tones.
    Leaves([u32; 3]),
    /// Falling petals in two tones.
    Petals([u32; 2]),
    /// Curtains of light in three tones.
    Aurora([u32; 3]),
    /// A glow over the dusk and a grid floor scrolling toward the viewer (glow, grid).
    Neon([u32; 2]),
    /// Snow falling softly: the flakes and the shade under each.
    Snow([u32; 2]),
}

/// How the skylines and the sun are cut. Baked with the sky, so it stays in performance mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Land {
    /// Plain silhouettes under a round sun sliced by the sky.
    Plain,
    /// A line of light along each skyline's top (far, near).
    Neon([u32; 2]),
    /// Grass along each skyline's top (far, near), leafy trees, and a square sun or moon.
    Blocks { grass: [u32; 2], leaves: u32 },
    /// Spruce woods on snowy hills: snow along each skyline's top (far, near), trees capped too.
    Taiga { snow: [u32; 2] },
}

/// The sky's hand-drawn art (the clouds, the sun and the two skylines): the colours a launcher
/// theme paints them with, beside the sky's own bands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyArt {
    /// The sun's three bands, from its rim to its middle.
    pub sun: [u32; 3],
    /// The far and the near skyline.
    pub far: u32,
    pub near: u32,
    /// The clouds far to near, and each layer's lit band.
    pub cloud: [u32; 3],
    pub lit: [u32; 3],
    pub shade: u32,
    pub star: u32,
    pub mood: Mood,
    pub land: Land,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Night {
    /// The sky from the top of the window to the dusk, drawn in bands.
    pub sky: [u32; 6],
    /// Behind everything before the sky is drawn, and the sidebar.
    pub page: u32,
    pub side: u32,
    /// Plates over the sky (rows, cards, dialogs), with their opacity, and a raised or selected
    /// one.
    pub card: u32,
    pub card_alpha: f32,
    pub card_hi: u32,
    pub card_hi_alpha: f32,
    /// The plates' 1 px inner stroke and the rules between rows: this colour at these opacities.
    pub stroke: u32,
    pub stroke_alpha: f32,
    pub rule_alpha: f32,
    pub ink: u32,
    pub ink_soft: u32,
    pub muted: u32,
    /// The one main action's fill and progress; its label is `on_accent`.
    pub accent: u32,
    /// The accent as text and as the focus ring, readable on every plate.
    pub accent_hi: u32,
    pub on_accent: u32,
    pub success: u32,
    pub warn: u32,
    pub danger: u32,
    pub dark: bool,
    /// The sky's clouds, sun and skylines.
    pub art: SkyArt,
}

pub const NIGHT: Night = Night {
    // Dusk default (from dusk_themes.zip): deep teal skies, quiet forest, warm fading horizon.
    sky: [0x1A0F33, 0x241A4F, 0x2E1A4F, 0x3A154F, 0x45104F, 0x4F0A4F],
    page: 0x09151b,
    side: 0x071116,
    card: 0x102329,
    card_alpha: 0.86,
    card_hi: 0x173138,
    card_hi_alpha: 0.94,
    stroke: 0x4d8980,
    stroke_alpha: 0.16,
    rule_alpha: 0.10,
    ink: 0xe6f4ef,
    ink_soft: 0xb3cec5,
    muted: 0x78968e,
    accent: 0xD98E4A,
    accent_hi: 0x7ff0d0,
    on_accent: 0x061c19,
    success: 0x55d6a0,
    warn: 0xf0b66a,
    danger: 0xf07878,
    dark: true,
    art: SkyArt {
        sun: [0xe99c72, 0xe9b17d, 0xffe0a9],
        far: 0x183d3b,
        near: 0x0b2427,
        cloud: [0x23434a, 0x31575a, 0x54746b],
        lit: [0x446a65, 0x77927b, 0xb38c73],
        shade: 0x07151a,
        star: 0xd5e9d8,
        mood: Mood::Plain,
        land: Land::Plain,
    },
};

// The default dusk backdrop: a deep twilight indigo fading to a crimson horizon, the
// after-sunset hour Dusk starts on when no other theme is picked.
pub const DEFAULT_BACKDROP_NIGHT: Night = Night {
    // Deep indigo/crimson gradient: twilight sky fading to crimson at the horizon.
    sky: [0x0B0A20, 0x151032, 0x241342, 0x3B164B, 0x5A1A4C, 0x9E2A45],
    page: 0x0C0A1A,
    side: 0x0A0816,
    card: 0x17142B,
    card_alpha: 0.88,
    card_hi: 0x221C3D,
    card_hi_alpha: 0.94,
    stroke: 0x8a6cb0,
    stroke_alpha: 0.18,
    rule_alpha: 0.10,
    ink: 0xf3ecf7,
    ink_soft: 0xc9bcd8,
    muted: 0x9486a8,
    accent: 0xD98E4A,
    accent_hi: 0xffb591,
    on_accent: 0x1a0b10,
    success: 0x55d6a0,
    warn: 0xf0b66a,
    danger: 0xf07878,
    dark: true,
    art: SkyArt {
        sun: [0x8E2A56, 0xD24A64, 0xFF9A8C],
        far: 0x1C1238,
        near: 0x0E0920,
        cloud: [0x241845, 0x34215A, 0x4A2A6E],
        lit: [0x5E2A68, 0x8A3773, 0xC45A7E],
        shade: 0x0C081A,
        star: 0xF2D7E6,
        mood: Mood::Plain,
        land: Land::Plain,
    },
};

/// The light appearance: the same sky at dawn, pale blue to peach, with the night's violet.
pub const DAWN: Night = Night {
    sky: [0xc9d3f2, 0xdcd8f3, 0xead5ec, 0xf5d3d8, 0xf9d6bd, 0xfbe4c6],
    page: 0xe9e6f6,
    side: 0xe1ddf1,
    card: 0xfdfcff,
    card_alpha: 0.86,
    card_hi: 0xffffff,
    card_hi_alpha: 0.94,
    stroke: 0x3b2f78,
    stroke_alpha: 0.12,
    rule_alpha: 0.10,
    ink: 0x1b1530,
    ink_soft: 0x3b3354,
    muted: 0x585071,
    accent: 0x5b3fd6,
    accent_hi: 0x5333c9,
    on_accent: 0xffffff,
    success: 0x136336,
    warn: 0x7a4f00,
    danger: 0xa3301d,
    dark: false,
    art: SkyArt {
        sun: [0xfffbea, 0xffeac2, 0xffd3a1],
        far: 0xdcd3ee,
        near: 0xbaafdd,
        cloud: [0xeef0fb, 0xfbeef3, 0xfff1e4],
        lit: [0xffffff; 3],
        shade: 0xd9cbe8,
        star: 0xffffff,
        mood: Mood::Plain,
        land: Land::Plain,
    },
};

/// `top` at `alpha` over `under`, as the GPU blends them.
pub fn over(top: u32, alpha: f32, under: u32) -> u32 {
    [16, 8, 0].iter().fold(0, |out, s| {
        let (a, b) = (((top >> s) & 255) as f32, ((under >> s) & 255) as f32);
        out | ((a * alpha + b * (1. - alpha)).round() as u32) << s
    })
}

impl Night {
    /// These colours in the parts of the Blocks look the launcher still draws until each screen is
    /// rebuilt: plates come out opaque over the page, with soft strokes instead of dark outlines.
    pub fn blocks(&self) -> Blocks {
        let shade = |a: f32, under: u32| over(if self.dark { 0 } else { self.stroke }, a, under);
        let panel = over(self.card, self.card_alpha, self.page);
        let raised = over(self.card_hi, self.card_hi_alpha, self.page);
        Blocks {
            page: self.page,
            side: self.side,
            panel,
            raised,
            button: over(self.stroke, 0.10, raised),
            button_bevel: over(self.stroke, 0.24, raised),
            well: if self.dark {
                shade(0.3, self.side)
            } else {
                over(self.card, 0.7, self.side)
            },
            bevel: over(self.stroke, self.stroke_alpha * 1.5, panel),
            lip: shade(if self.dark { 0.45 } else { 0.18 }, self.page),
            outline: shade(if self.dark { 0.6 } else { 0.28 }, self.page),
            rule: over(self.stroke, self.rule_alpha, panel),
            ink: self.ink,
            ink_soft: self.ink_soft,
            muted: self.muted,
            accent: self.accent_hi,
            face: self.accent,
            face_bevel: over(0xffffff, 0.22, self.accent),
            face_lip: over(0, 0.35, self.accent),
            on_face: self.on_accent,
            danger: self.danger,
            success: self.success,
            warn: self.warn,
            dark: self.dark,
        }
    }

    /// Every colour by its CSS name (`--night-<name>`); plates carry their opacity.
    pub fn css(&self) -> String {
        let rgba = |c: u32, a: f32| {
            format!(
                "rgba({}, {}, {}, {})",
                c >> 16 & 255,
                c >> 8 & 255,
                c & 255,
                (a * 100.).round() / 100.
            )
        };
        let mut lines: Vec<(String, String)> = self
            .sky
            .iter()
            .enumerate()
            .map(|(i, c)| (format!("sky-{i}"), format!("#{c:06x}")))
            .collect();
        for (name, c) in [
            ("page", self.page),
            ("side", self.side),
            ("ink", self.ink),
            ("ink-soft", self.ink_soft),
            ("muted", self.muted),
            ("accent", self.accent),
            ("accent-hi", self.accent_hi),
            ("on-accent", self.on_accent),
            ("success", self.success),
            ("warn", self.warn),
            ("danger", self.danger),
        ] {
            lines.push((name.into(), format!("#{c:06x}")));
        }
        lines.push(("card".into(), rgba(self.card, self.card_alpha)));
        lines.push(("card-hi".into(), rgba(self.card_hi, self.card_hi_alpha)));
        lines.push(("stroke".into(), rgba(self.stroke, self.stroke_alpha)));
        lines.push(("rule".into(), rgba(self.stroke, self.rule_alpha)));
        lines
            .into_iter()
            .map(|(name, value)| format!("  --night-{name}: {value};\n"))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contrast;

    /// Every text colour reaches WCAG AA (4.5:1) on both plates over every stop of the sky, and
    /// the sky's upper stops, the page and the sidebar hold the text drawn there without a plate.
    /// The focus ring is `accent_hi`, so it is held to text contrast too.
    #[test]
    fn night_text_meets_wcag_aa_over_the_sky() {
        for p in [NIGHT, DAWN] {
            let look = if p.dark { "night" } else { "dawn" };
            let texts = [
                ("ink", p.ink),
                ("ink_soft", p.ink_soft),
                ("muted", p.muted),
                ("accent_hi", p.accent_hi),
                ("success", p.success),
                ("warn", p.warn),
                ("danger", p.danger),
            ];
            for (i, &sky) in p.sky.iter().enumerate() {
                for (plate, top, alpha) in [
                    ("card", p.card, p.card_alpha),
                    ("card_hi", p.card_hi, p.card_hi_alpha),
                ] {
                    let bg = over(top, alpha, sky);
                    for (tn, fg) in texts {
                        let ratio = contrast(fg, bg);
                        assert!(
                            ratio >= 4.5,
                            "{look} {tn} on {plate} over sky {i}: {ratio:.2}"
                        );
                    }
                }
            }
            let bare = p.sky[..UNCARDED_STOPS]
                .iter()
                .enumerate()
                .map(|(i, &c)| (format!("sky {i}"), c))
                .chain([("page".into(), p.page), ("side".into(), p.side)]);
            for (bn, bg) in bare {
                for (tn, fg) in &texts[..4] {
                    let ratio = contrast(*fg, bg);
                    assert!(ratio >= 4.5, "{look} {tn} on {bn}: {ratio:.2}");
                }
            }
            let label = contrast(p.on_accent, p.accent);
            assert!(label >= 4.5, "{look} the main action's label: {label:.2}");
        }
    }

    #[test]
    fn over_blends_like_the_gpu() {
        assert_eq!(over(0xffffff, 1., 0x000000), 0xffffff);
        assert_eq!(over(0xffffff, 0.5, 0x000000), 0x808080);
        assert_eq!(over(0x123456, 0., 0xabcdef), 0xabcdef);
    }
}
