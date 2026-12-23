//! Smoothed FPS and frame-time readout in the top-right corner of the HUD.
use mod_api::{
    ClientHost, GuiRenderPostEvent, Hooks, RenderFramePreEvent,
};
use std::sync::atomic::{AtomicU32, Ordering};

const MARGIN: f32 = 4.0;
const PADDING: f32 = 4.0;
const PANEL_HEIGHT: f32 = 13.0;
const TEXT_COLOR: u32 = 0xFFFF_FFFF;
const BACKGROUND: u32 = 0x9000_0000;

#[derive(Default)]
struct Mod {
    /// Exponentially smoothed frame time in milliseconds, stored as `f32` bits.
    frame_ms_bits: AtomicU32,
}

impl Mod {
    fn frame_ms(&self) -> Option<f32> {
        let bits = self.frame_ms_bits.load(Ordering::Relaxed);
        let value = f32::from_bits(bits);
        (bits != 0 && value.is_finite() && value > 0.0).then_some(value)
    }
}

#[mod_api::dusk_mod]
impl Hooks for Mod {
    fn render_frame_pre(&self, _host: &mut dyn ClientHost, event: &mut RenderFramePreEvent) {
        let ms = event.elapsed.as_secs_f32() * 1000.0;
        if !ms.is_finite() || ms <= 0.0 {
            return;
        }
        let next = match self.frame_ms() {
            Some(previous) => previous * 0.9 + ms * 0.1,
            None => ms,
        };
        self.frame_ms_bits.store(next.to_bits(), Ordering::Relaxed);
    }

    fn gui_render_post(&self, host: &dyn ClientHost, event: &mut GuiRenderPostEvent<'_>) {
        if event.gui_hidden || !host.playing() || host.debug_overlay_visible() {
            return;
        }
        let Some(ms) = self.frame_ms() else {
            return;
        };
        let fps = 1000.0 / ms;
        let line = format!("{fps:.1} FPS  {ms:.1} ms");
        let text_width = event.batch.text_width(&line);
        let [screen_width, _] = event.batch.size();
        let width = text_width + PADDING * 2.0;
        let x = (screen_width - width - MARGIN).max(MARGIN);
        event
            .batch
            .fill([x, MARGIN, width, PANEL_HEIGHT], BACKGROUND);
        event.batch.text(
            &line,
            [x + PADDING, MARGIN + PADDING - 1.0],
            TEXT_COLOR,
            true,
        );
    }
}
