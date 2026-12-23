//! Compact HUD overlay with coordinates, facing, biome and world time.
use mod_api::{ClientHost, Clock, GuiRenderPostEvent, Hooks};

const PANEL_X: f32 = 4.0;
const PANEL_Y: f32 = 4.0;
const PADDING: f32 = 4.0;
const LINE_HEIGHT: f32 = 11.0;
const TEXT_COLOR: u32 = 0xFFFF_FFFF;
const BACKGROUND: u32 = 0x9000_0000;

#[derive(Default)]
struct Mod;

#[mod_api::dusk_mod]
impl Hooks for Mod {
    fn gui_render_post(&self, host: &dyn ClientHost, event: &mut GuiRenderPostEvent<'_>) {
        if event.gui_hidden || !host.playing() || host.debug_overlay_visible() {
            return;
        }
        let Some(player) = host.local_player() else {
            return;
        };
        let entity = player.entity();
        let Some(position) = entity.position(host) else {
            return;
        };
        let block = entity.block_position(host).unwrap_or([
            position[0].floor() as i32,
            position[1].floor() as i32,
            position[2].floor() as i32,
        ]);
        let yaw = host
            .local_rotation()
            .or_else(|| entity.rotation(host))
            .map(|rotation| rotation[0])
            .unwrap_or(0.0);
        let biome = host
            .client_session()
            .client_level()
            .and_then(|level| level.client_biome(host, block))
            .map(|id| friendly_id(&id))
            .unwrap_or_else(|| "unknown".to_owned());
        let time = host
            .clock()
            .map(describe_time)
            .unwrap_or_else(|| "unknown".to_owned());

        let lines = [
            format!("XYZ: {:.1} / {:.1} / {:.1}", position[0], position[1], position[2]),
            format!(
                "Block: {} {} {}  Facing: {} ({:.0}°)",
                block[0],
                block[1],
                block[2],
                facing(yaw),
                yaw.rem_euclid(360.0)
            ),
            format!("Biome: {biome}"),
            format!("Day {time}"),
        ];

        let width = lines
            .iter()
            .map(|line| event.batch.text_width(line))
            .fold(0.0_f32, f32::max);
        let height = lines.len() as f32 * LINE_HEIGHT;
        event.batch.fill(
            [
                PANEL_X,
                PANEL_Y,
                width + PADDING * 2.0,
                height + PADDING * 2.0,
            ],
            BACKGROUND,
        );
        for (index, line) in lines.iter().enumerate() {
            event.batch.text(
                line,
                [
                    PANEL_X + PADDING,
                    PANEL_Y + PADDING + index as f32 * LINE_HEIGHT,
                ],
                TEXT_COLOR,
                true,
            );
        }
    }
}

/// Eight-point compass label from Minecraft yaw (0 = south, 90 = west).
fn facing(yaw: f32) -> &'static str {
    const DIRECTIONS: [&str; 8] = ["S", "SW", "W", "NW", "N", "NE", "E", "SE"];
    let index = ((yaw.rem_euclid(360.0) + 22.5) / 45.0).floor() as usize % DIRECTIONS.len();
    DIRECTIONS[index]
}

/// Formats day count from game time and 24-hour time of day.
fn describe_time(clock: Clock) -> String {
    let day = clock.game_time.div_euclid(24_000) + 1;
    let time_of_day = clock.day_time.rem_euclid(24_000);
    let hours = ((time_of_day / 1_000 + 6) % 24) as u32;
    let minutes = ((time_of_day % 1_000) * 60 / 1_000) as u32;
    format!("{day} {hours:02}:{minutes:02}")
}

/// Shortens vanilla namespace ids and replaces underscores with spaces.
fn friendly_id(id: &str) -> String {
    id.strip_prefix("minecraft:").unwrap_or(id).replace('_', " ")
}
