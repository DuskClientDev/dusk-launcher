//! The resource pack formats vanilla doesn't read (OptiFine's, Polytone's) on the engine's
//! extension points ([`dusk_client_render::pack_hooks`]). Platform code (docs/layers.md): the
//! startup installs it ([`install`]) before any pack loads, and nothing in the engine names it.

mod colors;
mod custom_sky;
mod item_bars;
#[cfg(test)]
mod lightmap_tests;
mod lightmaps;

use dusk_client_render::resource_source::ResourceSource;
use std::sync::Arc;

use dusk_client_render::pack_hooks::PackFormats;

/// OptiFine's and Polytone's formats.
pub struct Formats;

impl PackFormats for Formats {
    fn colors(
        &self,
        root: &ResourceSource,
    ) -> Option<dusk_client_render::pack_palette::PackColors> {
        Some(colors::read(root))
    }

    fn emissive_suffix(&self, root: &ResourceSource) -> Option<String> {
        Some(dusk_optifine::emissive::suffix(root))
    }

    fn custom_sky(
        &self,
        root: &dusk_client_render::resource_source::ResourceSource,
    ) -> Option<Arc<dyn dusk_client_render::custom_sky::SkyLayers>> {
        let sky = custom_sky::CustomSky::load(root);
        (!sky.is_empty()).then(|| Arc::new(sky) as _)
    }

    fn lightmaps(
        &self,
        root: &ResourceSource,
    ) -> Option<Arc<dyn dusk_client_render::pack_hooks::Lightmaps>> {
        lightmaps::load(root)
    }

    fn item_bars(
        &self,
        root: &ResourceSource,
    ) -> Option<Arc<dyn dusk_client_render::pack_palette::ItemBars>> {
        item_bars::read(root)
    }

    fn mob_textures(
        &self,
        root: &ResourceSource,
    ) -> Option<dusk_client_render::pack_hooks::MobPackTextures> {
        Some(dusk_optifine::mob_textures::scan(root).into())
    }
}

/// Installs these formats ([`dusk_client_render::pack_hooks::install`]); the game does at startup.
pub fn install() {
    dusk_client_render::pack_hooks::install(&Formats);
}
