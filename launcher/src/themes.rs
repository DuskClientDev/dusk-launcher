//! The player's own look, on top of Dark, Light or System: an accent colour and a picture behind
//! Home.
//!
//! An accent is a hue, and the player may pick any of them; seven hues have names, as shortcuts.
//! Dusk's violet is the default. Another hue turns the violet tokens (`dusk_theme::Blocks`'
//! accent and the main action's face, bevel and lip) to it, keeping their saturation and
//! lightness, then darkens or lightens each just enough to read as well as the violet does: white
//! on the face at 4.5:1, the accent at 3:1 on every background.
use dusk_theme::night::{Land, Mood, Night, SkyArt};
use dusk_theme::{contrast, Blocks};
use std::path::{Path, PathBuf};

/// An accent: a hue in degrees, or none for Dusk's violet, whose tokens are the palette's own
/// and stay untouched; and for a colour typed as hex, that colour (the glass look wears it as
/// is, the light look takes its hue).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Accent {
    hue: Option<f32>,
    rgb: Option<u32>,
}

/// The accent a launcher theme brings: a hue in degrees (First Light) or one exact colour (Nord's
/// frost).
#[derive(Clone, Copy, Debug)]
pub enum ThemeAccent {
    Hue(f32),
    Colour(u32),
}

impl ThemeAccent {
    pub fn accent(self) -> Accent {
        match self {
            Self::Hue(hue) => Accent::custom(hue),
            Self::Colour(rgb) => Accent::from_rgb(rgb),
        }
    }
}

/// How a theme with its own palette draws the launcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// The same glass pages as Dusk's own, over the pixel sunset in the accent's hue.
    Glass,
    /// The glass pages with a thin edge over the theme's own dark sky (true black for OLED
    /// screens) instead of the sunset, its plates frosting it.
    Oled,
    /// The glass pages over the theme's own painted sky (`sky.rs`, with its drifting
    /// [`Mood`](dusk_theme::night::Mood)) instead of the sunset, its plates frosting it.
    Painted,
    /// The square, solid Blocks look (Nord, kept as it was).
    Solid,
}

/// A launcher theme: free for everyone in Settings › Appearance, never sold or claimed. Each
/// has a sky (six stops, top to bottom) and the accent it brings. A theme that brings a whole
/// palette carries its one [`Night`] (there is no light and dark of a theme) and paints with it
/// as its [`Look`] says; the other themes only change the sky.
pub struct Theme {
    /// Its name in `Settings::theme`.
    pub id: &'static str,
    /// Its name in Settings, in English (through `tr`).
    pub name: &'static str,
    /// A short line under its name in Settings, in English (through `tr`; kept short, as it is
    /// translated into every language).
    pub description: &'static str,
    pub sky: [u32; 6],
    pub accent: ThemeAccent,
    /// The theme's own palette, for a theme that is more than a sky: every theme is one look.
    pub palette: Option<&'static Night>,
    /// How the palette is drawn; unused without one.
    pub look: Look,
}

/// Dusk: The signature Dusk experience: deep teal skies, quiet forests and a warm fading horizon.
pub const DUSK_DEFAULT_NIGHT: Night = Night {
    sky: [0x071923, 0x0a2830, 0x104044, 0x17615b, 0x398a76, 0xe9a36e],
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

pub const DUSK_DEFAULT: Theme = Theme {
    id: "dusk_default",
    name: "Dusk",
    description: "The signature Dusk experience: deep teal skies, quiet forests and a warm fading horizon.",
    sky: DUSK_DEFAULT_NIGHT.sky,
    accent: ThemeAccent::Colour(0x00d4aa),
    palette: Some(&DUSK_DEFAULT_NIGHT),
    look: Look::Glass,
};

/// Neon Afterdark: A midnight cityscape illuminated by electric signs and artificial light.
pub const NEON_AFTERDARK_NIGHT: Night = Night {
    sky: [0x030509, 0x080b16, 0x111329, 0x20173a, 0x321a45, 0xff398b],
    page: 0x05060a,
    side: 0x020307,
    card: 0x10121b,
    card_alpha: 0.96,
    card_hi: 0x191d2b,
    card_hi_alpha: 1.0,
    stroke: 0x00bfae,
    stroke_alpha: 0.25,
    rule_alpha: 0.10,
    ink: 0xf0f7ff,
    ink_soft: 0xb6c5d9,
    muted: 0x8794aa,
    accent: 0x00f5d4,
    accent_hi: 0x7ffff0,
    on_accent: 0x001b19,
    success: 0x00e6a8,
    warn: 0xffca68,
    danger: 0xff537a,
    dark: true,
    art: SkyArt {
        sun: [0xff398b, 0xff65a5, 0xffc2d9],
        far: 0x211b3b,
        near: 0x090b18,
        cloud: [0x171a35, 0x25264b, 0x373052],
        lit: [0x3c315c, 0x75416e, 0xa64a78],
        shade: 0x03040a,
        star: 0xb8f9f1,
        mood: Mood::Neon([0x00f5d4, 0xff398b]),
        land: Land::Neon([0x00f5d4, 0xff398b]),
    },
};

pub const NEON_AFTERDARK: Theme = Theme {
    id: "neon_afterdark",
    name: "Neon Afterdark",
    description: "A midnight cityscape illuminated by electric signs and artificial light.",
    sky: NEON_AFTERDARK_NIGHT.sky,
    accent: ThemeAccent::Colour(0x00f5d4),
    palette: Some(&NEON_AFTERDARK_NIGHT),
    look: Look::Oled,
};

/// Ember Cabin: A peaceful woodland evening warmed by lantern light and autumn sunsets.
pub const EMBER_CABIN_NIGHT: Night = Night {
    sky: [0x17151d, 0x29202a, 0x49302f, 0x754536, 0xb76543, 0xf5b36d],
    page: 0x191411,
    side: 0x120f0d,
    card: 0x29201a,
    card_alpha: 0.9,
    card_hi: 0x362920,
    card_hi_alpha: 0.97,
    stroke: 0xb77b50,
    stroke_alpha: 0.2,
    rule_alpha: 0.10,
    ink: 0xfff1df,
    ink_soft: 0xe2c8aa,
    muted: 0xa88c73,
    accent: 0xf2a45e,
    accent_hi: 0xffc98a,
    on_accent: 0x241309,
    success: 0x9fc47b,
    warn: 0xf2b45e,
    danger: 0xe87961,
    dark: true,
    art: SkyArt {
        sun: [0xc66b43, 0xf2a45e, 0xffe0a0],
        far: 0x49352c,
        near: 0x211914,
        cloud: [0x514044, 0x735044, 0x93604b],
        lit: [0x91604a, 0xc17a52, 0xe6a16a],
        shade: 0x17100d,
        star: 0xf7d9a8,
        mood: Mood::Leaves([0xc66b43, 0xe9a15b, 0xd58a43]),
        land: Land::Taiga { snow: [0x4b382b, 0x211914] },
    },
};

pub const EMBER_CABIN: Theme = Theme {
    id: "ember_cabin",
    name: "Ember Cabin",
    description: "A peaceful woodland evening warmed by lantern light and autumn sunsets.",
    sky: EMBER_CABIN_NIGHT.sky,
    accent: ThemeAccent::Colour(0xf2a45e),
    palette: Some(&EMBER_CABIN_NIGHT),
    look: Look::Painted,
};

/// Verdant Wilds: A deep forest at night, filled with moss, towering trees and hidden paths.
pub const VERDANT_WILDS_NIGHT: Night = Night {
    sky: [0x071713, 0x0b251b, 0x123725, 0x245039, 0x426b42, 0xa4b879],
    page: 0x0b1711,
    side: 0x07110c,
    card: 0x14251a,
    card_alpha: 0.9,
    card_hi: 0x1d3323,
    card_hi_alpha: 0.96,
    stroke: 0x62845a,
    stroke_alpha: 0.18,
    rule_alpha: 0.10,
    ink: 0xeaf3df,
    ink_soft: 0xc0d1ad,
    muted: 0x82977a,
    accent: 0x9bd66a,
    accent_hi: 0xc8f08a,
    on_accent: 0x13200d,
    success: 0x9bd66a,
    warn: 0xe8bb69,
    danger: 0xe47b70,
    dark: true,
    art: SkyArt {
        sun: [0xb1a66c, 0xd5c58a, 0xf1e3b4],
        far: 0x25432d,
        near: 0x0c2016,
        cloud: [0x263d32, 0x38513b, 0x526648],
        lit: [0x526a48, 0x78875a, 0xa0a16b],
        shade: 0x06120c,
        star: 0xddebc8,
        mood: Mood::Leaves([0x9bd66a, 0x668f50, 0xd1b879]),
        land: Land::Taiga { snow: [0x28462e, 0x193322] },
    },
};

pub const VERDANT_WILDS: Theme = Theme {
    id: "verdant_wilds",
    name: "Verdant Wilds",
    description: "A deep forest at night, filled with moss, towering trees and hidden paths.",
    sky: VERDANT_WILDS_NIGHT.sky,
    accent: ThemeAccent::Colour(0x9bd66a),
    palette: Some(&VERDANT_WILDS_NIGHT),
    look: Look::Painted,
};

/// Frostbound: A silent alpine night of snow-covered peaks and crisp blue moonlight.
pub const FROSTBOUND_NIGHT: Night = Night {
    sky: [0x081629, 0x10243c, 0x193653, 0x315577, 0x6688a8, 0xb8d9e8],
    page: 0x0a1421,
    side: 0x07101a,
    card: 0x142438,
    card_alpha: 0.88,
    card_hi: 0x1d3048,
    card_hi_alpha: 0.95,
    stroke: 0x6a9ab7,
    stroke_alpha: 0.2,
    rule_alpha: 0.10,
    ink: 0xecf7ff,
    ink_soft: 0xc1d9e8,
    muted: 0x829db2,
    accent: 0x83ddf5,
    accent_hi: 0xb8f0ff,
    on_accent: 0x071b25,
    success: 0x78d6b0,
    warn: 0xebc477,
    danger: 0xf08086,
    dark: true,
    art: SkyArt {
        sun: [0x8cbbd6, 0xb9d8e8, 0xe8f7ff],
        far: 0x304c68,
        near: 0x102337,
        cloud: [0x344b66, 0x4a6581, 0x6d88a1],
        lit: [0x6686a2, 0x91b0c4, 0xc4dde8],
        shade: 0x071321,
        star: 0xe4f6ff,
        mood: Mood::Snow([0xeaf7ff, 0x102337]),
        land: Land::Plain,
    },
};

pub const FROSTBOUND: Theme = Theme {
    id: "frostbound",
    name: "Frostbound",
    description: "A silent alpine night of snow-covered peaks and crisp blue moonlight.",
    sky: FROSTBOUND_NIGHT.sky,
    accent: ThemeAccent::Colour(0x83ddf5),
    palette: Some(&FROSTBOUND_NIGHT),
    look: Look::Glass,
};

/// Aurora Drift: Flowing northern lights ripple above a dark, peaceful wilderness.
pub const AURORA_DRIFT_NIGHT: Night = Night {
    sky: [0x061522, 0x09243a, 0x10394a, 0x145a5a, 0x247a72, 0x8ccbb1],
    page: 0x08151d,
    side: 0x050f16,
    card: 0x10232b,
    card_alpha: 0.84,
    card_hi: 0x18343b,
    card_hi_alpha: 0.93,
    stroke: 0x4a9c91,
    stroke_alpha: 0.2,
    rule_alpha: 0.10,
    ink: 0xe9f8f4,
    ink_soft: 0xb9dad2,
    muted: 0x7fa59e,
    accent: 0x56e6c1,
    accent_hi: 0x98f5d8,
    on_accent: 0x06201b,
    success: 0x56e6c1,
    warn: 0xe9c477,
    danger: 0xf07d83,
    dark: true,
    art: SkyArt {
        sun: [0x6accb1, 0xa3e2c5, 0xd7f4d9],
        far: 0x173e43,
        near: 0x0a222b,
        cloud: [0x1b3945, 0x28535a, 0x3c6c69],
        lit: [0x397b72, 0x5ea68e, 0x91c5a4],
        shade: 0x04121b,
        star: 0xddf9ee,
        mood: Mood::Aurora([0x28ddb4, 0x45a9d6, 0x9b83e8]),
        land: Land::Taiga { snow: [0x1b4140, 0x0a2028] },
    },
};

pub const AURORA_DRIFT: Theme = Theme {
    id: "aurora_drift",
    name: "Aurora Drift",
    description: "Flowing northern lights ripple above a dark, peaceful wilderness.",
    sky: AURORA_DRIFT_NIGHT.sky,
    accent: ThemeAccent::Colour(0x56e6c1),
    palette: Some(&AURORA_DRIFT_NIGHT),
    look: Look::Glass,
};

/// Sakura Night: Blossoms drift through a quiet moonlit garden beneath a rose-colored sky.
pub const SAKURA_NIGHT_NIGHT: Night = Night {
    sky: [0x171426, 0x28203a, 0x49304c, 0x70445f, 0xa65f79, 0xf1a9b9],
    page: 0x17121d,
    side: 0x100d16,
    card: 0x251d2c,
    card_alpha: 0.9,
    card_hi: 0x332638,
    card_hi_alpha: 0.97,
    stroke: 0xa76b88,
    stroke_alpha: 0.19,
    rule_alpha: 0.10,
    ink: 0xfff0f5,
    ink_soft: 0xe5c6d3,
    muted: 0xaa8a9b,
    accent: 0xf08db8,
    accent_hi: 0xffc0da,
    on_accent: 0x260d1b,
    success: 0x8fd2a8,
    warn: 0xe9b66d,
    danger: 0xef788c,
    dark: true,
    art: SkyArt {
        sun: [0xd77c9d, 0xf0a9b9, 0xffe0d8],
        far: 0x49314c,
        near: 0x211927,
        cloud: [0x49334e, 0x69445c, 0x89576d],
        lit: [0x9a617d, 0xc47b91, 0xe9a5b0],
        shade: 0x130f19,
        star: 0xffe5ee,
        mood: Mood::Petals([0xf08db8, 0xe9a6c5]),
        land: Land::Plain,
    },
};

pub const SAKURA_NIGHT: Theme = Theme {
    id: "sakura_night",
    name: "Sakura Night",
    description: "Blossoms drift through a quiet moonlit garden beneath a rose-colored sky.",
    sky: SAKURA_NIGHT_NIGHT.sky,
    accent: ThemeAccent::Colour(0xf08db8),
    palette: Some(&SAKURA_NIGHT_NIGHT),
    look: Look::Painted,
};

/// Sunset Harbor: The last golden light settles over a calm sea and distant coastal silhouettes.
pub const SUNSET_HARBOR_NIGHT: Night = Night {
    sky: [0x101b2a, 0x1b2b3c, 0x334252, 0x5a5960, 0xa16d61, 0xf3b36b],
    page: 0x111923,
    side: 0x0b121a,
    card: 0x202a34,
    card_alpha: 0.88,
    card_hi: 0x2d3943,
    card_hi_alpha: 0.95,
    stroke: 0xa17e68,
    stroke_alpha: 0.18,
    rule_alpha: 0.10,
    ink: 0xf7f1e8,
    ink_soft: 0xd7c9b8,
    muted: 0x9b9187,
    accent: 0xf3b36b,
    accent_hi: 0xffd49a,
    on_accent: 0x251608,
    success: 0x83c9a0,
    warn: 0xf3b36b,
    danger: 0xe87972,
    dark: true,
    art: SkyArt {
        sun: [0xd9855e, 0xf3b36b, 0xffe3a5],
        far: 0x344653,
        near: 0x172631,
        cloud: [0x46515d, 0x69616a, 0x8c6d6a],
        lit: [0xa77868, 0xca906e, 0xe8b17d],
        shade: 0x0a141e,
        star: 0xf7e5c8,
        mood: Mood::Water([0x4d9fa0, 0x73b9b1, 0xf3b36b]),
        land: Land::Plain,
    },
};

pub const SUNSET_HARBOR: Theme = Theme {
    id: "sunset_harbor",
    name: "Sunset Harbor",
    description: "The last golden light settles over a calm sea and distant coastal silhouettes.",
    sky: SUNSET_HARBOR_NIGHT.sky,
    accent: ThemeAccent::Colour(0xf3b36b),
    palette: Some(&SUNSET_HARBOR_NIGHT),
    look: Look::Painted,
};

/// Tempest: A dramatic storm front rolls across a dark landscape beneath distant lightning.
pub const TEMPEST_NIGHT: Night = Night {
    sky: [0x080d19, 0x11182a, 0x202a40, 0x35445c, 0x56647a, 0xa7b9d2],
    page: 0x0b101a,
    side: 0x070b13,
    card: 0x171f2d,
    card_alpha: 0.94,
    card_hi: 0x222d3e,
    card_hi_alpha: 1.0,
    stroke: 0x637a9a,
    stroke_alpha: 0.2,
    rule_alpha: 0.10,
    ink: 0xedf2fa,
    ink_soft: 0xc0cbdd,
    muted: 0x8997ac,
    accent: 0xa9c7f5,
    accent_hi: 0xd4e6ff,
    on_accent: 0x101d33,
    success: 0x78cda9,
    warn: 0xe9bb70,
    danger: 0xf0787e,
    dark: true,
    art: SkyArt {
        sun: [0x7186a8, 0xa9c7f5, 0xe5eeff],
        far: 0x27364c,
        near: 0x111a29,
        cloud: [0x202b3c, 0x354156, 0x4c596b],
        lit: [0x52647b, 0x71839a, 0xa0adc0],
        shade: 0x060b14,
        star: 0xdce8ff,
        mood: Mood::Plain,
        land: Land::Plain,
    },
};

pub const TEMPEST: Theme = Theme {
    id: "tempest",
    name: "Tempest",
    description: "A dramatic storm front rolls across a dark landscape beneath distant lightning.",
    sky: TEMPEST_NIGHT.sky,
    accent: ThemeAccent::Colour(0xa9c7f5),
    palette: Some(&TEMPEST_NIGHT),
    look: Look::Solid,
};

/// Frostlight: A clear blue winter night with moonlit peaks and a distant frozen settlement.
pub const FROSTLIGHT_NIGHT: Night = Night {
    sky: [0x07152b, 0x0c2340, 0x15375b, 0x24527b, 0x4b83ae, 0xa9d9f2],
    page: 0x091522,
    side: 0x060f19,
    card: 0x13263a,
    card_alpha: 0.94,
    card_hi: 0x1c344b,
    card_hi_alpha: 1.0,
    stroke: 0x5488b2,
    stroke_alpha: 0.18,
    rule_alpha: 0.10,
    ink: 0xedf7ff,
    ink_soft: 0xc2dded,
    muted: 0x829eb7,
    accent: 0x69bfff,
    accent_hi: 0xa8deff,
    on_accent: 0x071a2b,
    success: 0x70d2b0,
    warn: 0xe9c477,
    danger: 0xf17f8b,
    dark: true,
    art: SkyArt {
        sun: [0x77b6df, 0xb5ddf3, 0xf0faff],
        far: 0x294a6a,
        near: 0x10263d,
        cloud: [0x263f5c, 0x385878, 0x54779a],
        lit: [0x5b83a8, 0x82accb, 0xb7d8e9],
        shade: 0x06111e,
        star: 0xe5f5ff,
        mood: Mood::Snow([0xeaf7ff, 0x10263d]),
        land: Land::Blocks { grass: [0x315b7d, 0x1d3f60], leaves: 0x102840 },
    },
};

pub const FROSTLIGHT: Theme = Theme {
    id: "frostlight",
    name: "Frostlight",
    description: "A clear blue winter night with moonlit peaks and a distant frozen settlement.",
    sky: FROSTLIGHT_NIGHT.sky,
    accent: ThemeAccent::Colour(0x69bfff),
    palette: Some(&FROSTLIGHT_NIGHT),
    look: Look::Solid,
};

/// Dusk's own theme's line in Settings.
pub const DUSK_DESCRIPTION: &str = "Deep teal skies, quiet forests, warm horizon";

pub const THEMES: [Theme; 10] = [
    DUSK_DEFAULT,
    NEON_AFTERDARK,
    EMBER_CABIN,
    VERDANT_WILDS,
    FROSTBOUND,
    AURORA_DRIFT,
    SAKURA_NIGHT,
    SUNSET_HARBOR,
    TEMPEST,
    FROSTLIGHT,
];

/// Dusk's own theme's key in `Settings::theme_accents`.
pub const DUSK: &str = "dusk";

/// A theme's key in `Settings::theme_accents`: its id, or [`DUSK`].
pub fn accent_key(id: Option<&str>) -> &str {
    theme(id).map_or(DUSK, |t| t.id)
}

/// Dusk's default accent: muted sea-green, matching the dusk sky.
pub const DUSK_ACCENT: u32 = 0x00d4aa;

/// The accent a theme starts with: the one last picked under it, else its own (sea-green for
/// Dusk's).
pub fn starting_accent(
    id: Option<&str>,
    kept: &std::collections::BTreeMap<String, Accent>,
) -> Accent {
    kept.get(accent_key(id))
        .copied()
        .unwrap_or_else(|| theme(id).map_or_else(|| Accent::from_rgb(DUSK_ACCENT), |t| t.accent.accent()))
}

/// The theme named `id` (`Settings::theme`); None for Dusk's own sky or a name this launcher
/// doesn't know.
pub fn theme(id: Option<&str>) -> Option<&'static Theme> {
    THEMES.iter().find(|t| Some(t.id) == id)
}

/// The glass look's colour for each of [`Accent::ALL`]: the mockup's swatches.
pub const SWATCHES: [u32; 7] = [
    0x6b4bff, 0x2563eb, 0x0f766e, 0x15803d, 0xc2410c, 0xdc2626, 0xbe185d,
];

/// [`Accent::ALL`]'s names, in its order.
const NAMES: [&str; 7] = ["violet", "blue", "teal", "green", "amber", "red", "pink"];

impl Accent {
    pub const VIOLET: Accent = Accent {
        hue: None,
        rgb: None,
    };
    pub const BLUE: Accent = Accent {
        hue: Some(212.),
        rgb: None,
    };
    pub const TEAL: Accent = Accent {
        hue: Some(176.),
        rgb: None,
    };
    pub const GREEN: Accent = Accent {
        hue: Some(140.),
        rgb: None,
    };
    pub const AMBER: Accent = Accent {
        hue: Some(36.),
        rgb: None,
    };
    pub const RED: Accent = Accent {
        hue: Some(356.),
        rgb: None,
    };
    pub const PINK: Accent = Accent {
        hue: Some(322.),
        rgb: None,
    };

    pub const ALL: [Accent; 7] = [
        Self::VIOLET,
        Self::BLUE,
        Self::TEAL,
        Self::GREEN,
        Self::AMBER,
        Self::RED,
        Self::PINK,
    ];

    /// Any hue the player picks.
    pub fn custom(hue: f32) -> Self {
        Self {
            hue: Some(hue.rem_euclid(360.)),
            rgb: None,
        }
    }

    /// A colour (`0xrrggbb`): one of the swatches is its named accent.
    pub fn from_rgb(rgb: u32) -> Self {
        let rgb = rgb & 0xff_ffff;
        match SWATCHES.iter().position(|&c| c == rgb) {
            Some(i) => Self::ALL[i],
            None => Self {
                hue: Some(hsl(rgb).0),
                rgb: Some(rgb),
            },
        }
    }

    /// The colour the glass look wears: the one typed, a named accent's swatch, else the hue at
    /// the violet's saturation and lightness.
    pub fn rgb(self) -> u32 {
        if let Some(rgb) = self.rgb {
            return rgb;
        }
        match (Self::ALL.iter().position(|a| *a == self), self.hue) {
            (Some(i), _) => SWATCHES[i],
            (None, Some(hue)) => {
                let (_, s, l) = hsl(SWATCHES[0]);
                from_hsl(hue, s, l)
            }
            (None, None) => SWATCHES[0],
        }
    }

    /// [`rgb`](Self::rgb) as `#rrggbb`.
    pub fn hex(self) -> String {
        format!("#{:06x}", self.rgb())
    }

    /// Its name in `settings.json` and on the command line: a named hue's, a typed colour's
    /// `#rrggbb`, else its degrees.
    pub fn name(self) -> String {
        if self.rgb.is_some() {
            return self.hex();
        }
        let named = Self::ALL
            .iter()
            .position(|a| *a == self)
            .map(|i| NAMES[i].to_owned());
        named.unwrap_or_else(|| match self.hue {
            None => "violet".to_owned(),
            Some(hue) => format!("{hue}"),
        })
    }

    /// A name, `#rrggbb`, or a hue in degrees.
    pub fn parse(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_lowercase();
        if let Some(hex) = name.strip_prefix('#') {
            return (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| u32::from_str_radix(hex, 16).ok())
                .flatten()
                .map(Self::from_rgb);
        }
        let name = if name == "purple" || name == "default" {
            "violet"
        } else {
            &name
        };
        if let Some(i) = NAMES.iter().position(|n| *n == name) {
            return Some(Self::ALL[i]);
        }
        name.parse::<f32>()
            .ok()
            .filter(|hue| hue.is_finite())
            .map(Self::custom)
    }

    /// Its hue in degrees; None for the violet, whose tokens stay as they are.
    pub fn hue(self) -> Option<f32> {
        self.hue
    }

    /// `palette` with this accent.
    pub fn apply(self, mut p: Blocks) -> Blocks {
        let Some(hue) = self.hue else {
            return p;
        };
        let turn = |c: u32| {
            let (_, s, l) = hsl(c);
            (hue, s, l)
        };
        // The face holds its label: white on a dark face, Nord's ink on a light one. Move the
        // face away from the label until the two read.
        let step = if contrast(p.on_face, 0x000000) < contrast(p.on_face, 0xffffff) {
            1.
        } else {
            -1.
        };
        let face = fit(turn(p.face), |c| contrast(p.on_face, c) >= 4.5, step);
        let (_, _, face_l) = hsl(face);
        let (h, s, l) = turn(p.face_bevel);
        p.face_bevel = from_hsl(h, s, l.max(face_l + 0.08).min(0.92));
        let (h, s, l) = turn(p.face_lip);
        p.face_lip = from_hsl(h, s, l.min(face_l - 0.12).max(0.05));
        p.face = face;
        // The accent marks things on every background: lighter on dark, darker on light.
        let grounds = [p.page, p.raised, p.button, p.panel, p.well];
        let reads = |c: u32| grounds.iter().all(|&g| contrast(c, g) >= 3.2);
        p.accent = fit(turn(p.accent), reads, if p.dark { 1. } else { -1. });
        p
    }
}

impl TryFrom<String> for Accent {
    type Error = String;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        Self::parse(&name).ok_or_else(|| format!("{name}: a colour name or a hue in degrees"))
    }
}

impl From<Accent> for String {
    fn from(accent: Accent) -> Self {
        accent.name()
    }
}

/// The colour the hue picker shows for `hue`: a strip of them, at one saturation and lightness.
pub fn hue_colour(hue: f32) -> u32 {
    from_hsl(hue.rem_euclid(360.), 0.62, 0.55)
}

/// The colour's hue (degrees), saturation and lightness (0 to 1).
fn hsl(c: u32) -> (f32, f32, f32) {
    let [r, g, b] = [16, 8, 0].map(|s| ((c >> s) & 255) as f32 / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.;
    if max == min {
        return (0., 0., l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2. - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6. } else { 0. }
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    (h * 60., s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> u32 {
    let c = (1. - (2. * l - 1.).abs()) * s;
    let x = c * (1. - ((h / 60.) % 2. - 1.).abs());
    let m = l - c / 2.;
    let (r, g, b) = match (h.rem_euclid(360.) / 60.) as u32 {
        0 => (c, x, 0.),
        1 => (x, c, 0.),
        2 => (0., c, x),
        3 => (0., x, c),
        4 => (x, 0., c),
        _ => (c, 0., x),
    };
    let byte = |v: f32| ((v + m).clamp(0., 1.) * 255.).round() as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

/// The colour, made lighter (`step` 1) or darker (-1) a little at a time until `good` holds.
fn fit((h, s, l): (f32, f32, f32), good: impl Fn(u32) -> bool, step: f32) -> u32 {
    let mut l = l;
    for _ in 0..100 {
        let c = from_hsl(h, s, l);
        if good(c) || !(0.0..=1.0).contains(&l) {
            return c;
        }
        l += step * 0.01;
    }
    from_hsl(h, s, l.clamp(0., 1.))
}

/// The pictures Home can show: what the decoders read.
const PICTURES: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
/// A picture above this is refused: a screen's worth is far less.
const MAX_BYTES: u64 = 40 << 20;

/// Keeps `file` as Home's background in `dir` (`background-<hash>.<ext>`: a new picture gets a
/// new name, so the window doesn't show the one it cached), after checking it is a picture, and
/// returns the kept file's name. An older background goes.
pub fn keep_background(dir: &Path, file: &Path) -> Result<String, String> {
    let shown = file.display();
    let ext = file
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| PICTURES.contains(&e.as_str()))
        .ok_or_else(|| format!("{shown}: a PNG, JPEG or WebP picture, please."))?;
    let size = std::fs::metadata(file)
        .map_err(|e| format!("{shown}: {e}"))?
        .len();
    if size > MAX_BYTES {
        return Err(format!("{shown} is over 40 MB."));
    }
    let bytes = std::fs::read(file).map_err(|e| format!("{shown}: {e}"))?;
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .ok()
        .and_then(|r| r.into_dimensions().ok())
        .ok_or_else(|| format!("{shown} isn't a picture the launcher can read."))?;
    if w < 64 || h < 64 {
        return Err(format!("{shown} is {w}×{h}: too small to fill Home."));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let hash = crate::sources::sha1_hex(&bytes);
    let name = format!("background-{}.{ext}", &hash[..12]);
    std::fs::write(dir.join(&name), &bytes).map_err(|e| format!("{name}: {e}"))?;
    for old in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let other = old.file_name().to_string_lossy().into_owned();
        if other.starts_with("background-") && other != name {
            let _ = std::fs::remove_file(old.path());
        }
    }
    Ok(name)
}

/// Home's background, if the player keeps one and it is still there.
pub fn background(dir: &Path, name: Option<&str>) -> Option<PathBuf> {
    let name = name.filter(|n| n.starts_with("background-") && !n.contains(['/', '\\']))?;
    Some(dir.join(name)).filter(|p| p.is_file())
}

#[cfg(test)]
#[path = "themes/tests.rs"]
mod tests;
