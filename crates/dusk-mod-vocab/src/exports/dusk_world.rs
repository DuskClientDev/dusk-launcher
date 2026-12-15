/// The structure box a piece's `bounding_box` answers, in world blocks.
pub use dusk_core::bounding_box::BoundingBox;
pub use dusk_core::equipment_slot::EquipmentSlot;
pub use dusk_core::identifier::Identifier;
/// A level's key (`LevelDimension::Custom`).
pub use dusk_core::level_key::LevelKey;
pub use dusk_core::nbt::Compound;
pub use dusk_core::nbt::Tag;
pub use dusk_core::use_animation::UseAnimation;
pub use {
    dusk_core::{
        connection_kind::ConnectionKind, dimension::Dimension as LevelDimension,
        neighbour_update::NeighbourUpdate,
    },
    dusk_mod_runtime::attachments::{
        AttachmentCodec, AttachmentError, AttachmentForm, AttachmentPolicy, AttachmentStore,
        AttachmentType, AttachmentValue, AttachmentWrite, Holder,
    },
};
// hidden: the game's maps behind the store, not part of the mod surface
#[doc(hidden)]
pub use dusk_mod_runtime::attachments::{AttachmentAccess, AttachmentHost, Attachments};
