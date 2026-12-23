//! Fullbright toggle bound to G, with action-bar feedback.
use mod_api::{
    ClientHost, ClientTickPreEvent, Hooks, KeyConflictContext, KeyRegistration, Registrar,
    RegistrationContext, Text,
};

#[derive(Default)]
struct Mod;

#[mod_api::dusk_mod]
impl Hooks for Mod {
    fn register(&self, registrar: &mut dyn Registrar, _cx: &RegistrationContext) {
        registrar.register_key_mapping(
            KeyRegistration::new("toggle", "key.keyboard.g")
                .label("Toggle Fullbright")
                .context(KeyConflictContext::InGame),
        );
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPreEvent) {
        if !host.consume_click("fullbright_toggle", "toggle") || !host.playing() {
            return;
        }
        let next = !host.fullbright();
        let message = if host.set_fullbright(next) {
            if next {
                "Fullbright: ON"
            } else {
                "Fullbright: OFF"
            }
        } else {
            "Fullbright is locked on this server"
        };
        let _ = host.show_action_bar(Text::literal(message));
    }
}
