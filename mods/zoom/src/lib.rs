//! Adjustable zoom: hold C, then scroll or use Up/Down arrow keys to zoom in/out.
use mod_api::{
    self, ClientHost, ClientTickPreEvent, ComputeFovEvent, Flow, Hooks, InputKeyEvent,
    KeyAction, KeyRegistration, MouseScrollingEvent, Registrar, RegistrationContext, Zoom,
    ZoomEvent,
};
use std::sync::atomic::{AtomicI32, Ordering};

/// Minimum zoom factor (slight zoom).
const MIN_FACTOR: f32 = 1.5;
/// Maximum zoom factor (very far zoom).
const MAX_FACTOR: f32 = 60.0;
/// Default zoom factor when C is first held.
const DEFAULT_FACTOR: f32 = 8.0;
/// Scroll / arrow step multiplier.
const STEP: f32 = 1.25;

#[derive(Default)]
struct Mod {
    /// Current zoom factor stored as hundredths (e.g. 800 = 8.00x). 0 means inactive.
    factor_hundredths: AtomicI32,
}

impl Mod {
    fn factor(&self) -> f32 {
        self.factor_hundredths.load(Ordering::Relaxed) as f32 / 100.0
    }

    fn set_factor(&self, factor: f32) {
        let clamped = factor.clamp(MIN_FACTOR, MAX_FACTOR);
        self.factor_hundredths
            .store((clamped * 100.0).round() as i32, Ordering::Relaxed);
    }

    fn adjust(&self, direction: f32) {
        let current = self.factor();
        let next = if direction > 0.0 {
            (current * STEP).min(MAX_FACTOR)
        } else {
            (current / STEP).max(MIN_FACTOR)
        };
        self.set_factor(next);
    }

    fn ensure_active(&self) {
        if self.factor_hundredths.load(Ordering::Relaxed) == 0 {
            self.set_factor(DEFAULT_FACTOR);
        }
    }

    fn reset(&self) {
        self.factor_hundredths.store(0, Ordering::Relaxed);
    }

    fn active(&self, host: &dyn ClientHost) -> bool {
        host.is_down("zoom", "zoom")
    }
}

#[mod_api::dusk_mod]
impl Hooks for Mod {
    fn register(&self, registrar: &mut dyn Registrar, _cx: &RegistrationContext) {
        registrar.register_key_mapping(
            KeyRegistration::new("zoom", "key.keyboard.c").label("Zoom"),
        );
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPreEvent) {
        if !self.active(host) {
            self.reset();
            return;
        }
        self.ensure_active();
    }

    fn input_key(&self, host: &mut dyn ClientHost, event: &mut InputKeyEvent<'_>) {
        if !self.active(host) || !host.playing() {
            return;
        }
        if !matches!(event.action, KeyAction::Press | KeyAction::Repeat) {
            return;
        }
        match event.key {
            "key.keyboard.up" => {
                self.ensure_active();
                self.adjust(1.0);
            }
            "key.keyboard.down" => {
                self.ensure_active();
                self.adjust(-1.0);
            }
            _ => {}
        }
    }

    fn mouse_scrolling(
        &self,
        host: &mut dyn ClientHost,
        event: &mut MouseScrollingEvent,
    ) -> Flow {
        if !self.active(host) || !host.playing() {
            return Flow::Continue;
        }
        self.ensure_active();
        let delta = event.scroll[1];
        if delta > 0.0 {
            self.adjust(1.0);
            Flow::Cancel
        } else if delta < 0.0 {
            self.adjust(-1.0);
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn zoom(&self, host: &dyn ClientHost, _event: &mut ZoomEvent) -> Option<Zoom> {
        if !self.active(host) {
            return None;
        }
        let factor = self.factor();
        (factor > 1.0).then_some(Zoom {
            factor,
            smooth: true,
            turn: (1.0 / factor).clamp(0.05, 1.0),
        })
    }

    fn compute_fov(&self, host: &dyn ClientHost, event: &mut ComputeFovEvent) {
        if !self.active(host) {
            return;
        }
        let factor = self.factor();
        if factor > 1.0 {
            event.degrees = (event.degrees / factor).clamp(1.0, 170.0);
        }
    }
}
