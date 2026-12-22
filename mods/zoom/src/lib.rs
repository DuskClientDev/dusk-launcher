use mod_api::{self, ClientHost, ComputeFovEvent, Hooks, KeyRegistration, Registrar, RegistrationContext, Zoom, ZoomEvent};

/// Extreme zoom-in target FOV in degrees (lower = farther zoom). 
const ZOOM_IN_FOV: f32 = 1.0;
/// Zoom-out target FOV in degrees.
const ZOOM_OUT_FOV: f32 = 170.0;

#[derive(Default)]
struct Mod;

#[mod_api::dusk_mod]
impl Hooks for Mod {
    fn register(&self, registrar: &mut dyn Registrar, _cx: &RegistrationContext) {
        registrar.register_key_mapping(
            KeyRegistration::new("zoom_in", "key.keyboard.c").label("Zoom In (Far)"),
        );
        registrar.register_key_mapping(
            KeyRegistration::new("zoom_out", "key.keyboard.v").label("Zoom Out (Far)"),
        );
    }

    /// Provides turn-scaling when zooming in far (the engine also applies FOV
    /// scaling from this, but we override the final FOV in `compute_fov` for
    /// an extreme range).
    fn zoom(&self, host: &dyn ClientHost, _event: &mut ZoomEvent) -> Option<Zoom> {
        if host.is_down("zoom", "zoom_in") {
            Some(Zoom {
                factor: 10.0,
                smooth: true,
                turn: 0.1,
            })
        } else {
            None
        }
    }

    /// Applies extreme zoom in/out by overriding the final world FOV.
    fn compute_fov(&self, host: &dyn ClientHost, event: &mut ComputeFovEvent) {
        if host.is_down("zoom", "zoom_in") {
            event.degrees = ZOOM_IN_FOV;
        } else if host.is_down("zoom", "zoom_out") {
            event.degrees = ZOOM_OUT_FOV;
        }
    }
}
