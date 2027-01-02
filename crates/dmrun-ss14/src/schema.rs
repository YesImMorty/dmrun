//! Deterministic OpenDream 299.2.2 wire schema loader & fast lookup tables.
//!
//! Parses the embedded [`crate::OPENDREAM_SCHEMA_299_2_2_JSON`] once via
//! [`OnceLock`] so every `NetMessage` ID, `NetSerializer` TypeID, and
//! `ComponentFactory` NetID used by the pure-Rust server matches the pinned
//! `OpenDreamClient` + `RobustToolbox 299.2.2` build with zero drift.

use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;

/// Well-known fixed string table ID for `MsgStringTableEntries` (`0`).
pub const MSG_STRING_TABLE_ENTRIES_ID: u8 = 0;

/// Metadata for a single concrete `NetMessage` registered in the schema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetMessageEntry {
    /// Deterministic wire ID (`0` for `MsgStringTableEntries`, `1..=83` for the rest).
    pub id: u8,
    /// Non-empty string table name (uses `msg_name` when present, falling back
    /// to `class_name` for the 4 raw handshake messages).
    pub name: String,
    /// Raw `NetMessage.MsgName` from the assembly (empty for raw handshake packets).
    pub msg_name: String,
    /// Simple C# class name (e.g. `"MsgState"`, `"MsgLoginStart"`).
    pub class_name: String,
    /// Fully qualified C# type name.
    pub full_name: String,
    /// Defining assembly name.
    pub assembly: String,
    /// RobustToolbox `MsgGroups` name.
    pub msg_group: String,
    /// RobustToolbox `MsgGroups` numeric value.
    pub msg_group_id: Option<u8>,
    /// Lidgren `NetDeliveryMethod` name.
    pub delivery_method: Option<String>,
    /// Lidgren `NetDeliveryMethod` numeric value.
    pub delivery_method_id: Option<u8>,
    /// Lidgren sequence channel.
    pub sequence_channel: i32,
    /// Whether this packet is sent raw during the login handshake without a leading `msg_id` byte.
    pub is_handshake_raw: bool,
}

/// Metadata for a networked ECS component from `ComponentFactory.GenerateNetIds()`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ComponentNetIdInfo {
    pub net_id: u16,
    pub name: String,
    pub component_type: String,
    pub assembly: String,
    #[serde(default)]
    pub auto_generated_state: bool,
    pub state_type: Option<String>,
    pub state_type_id: Option<u32>,
    #[serde(default)]
    pub state_types: Option<Vec<String>>,
    #[serde(default)]
    pub delta_state_types: Option<Vec<String>>,
}

/// Metadata for a serialized field of a `NetSerializer` type.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SerializedFieldInfo {
    pub order: usize,
    pub name: String,
    pub type_name: String,
    pub type_id: Option<u32>,
    pub declaring_type: String,
    pub is_value_type: bool,
    pub is_sealed: bool,
    pub delta_field_index: Option<u32>,
}

/// Metadata for an entry in `NetSerializer.Serializer.GetTypeMap()`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct NetSerializerTypeInfo {
    pub type_id: u32,
    pub full_name: String,
    pub assembly: String,
    pub base_type: Option<String>,
    pub is_value_type: bool,
    pub is_sealed: bool,
    pub is_enum: bool,
    pub underlying_type: Option<String>,
    pub serializer_kind: String,
    #[serde(default)]
    pub is_net_serializable_root: bool,
    pub element_type: Option<String>,
    pub element_type_id: Option<u32>,
    pub key_type: Option<String>,
    pub key_type_id: Option<u32>,
    pub value_type: Option<String>,
    pub value_type_id: Option<u32>,
    #[serde(default)]
    pub fields: Vec<SerializedFieldInfo>,
}

/// Pre-resolved fast-access `NetSerializer` TypeIDs for core RobustToolbox and
/// OpenDream wire types. Every field is guaranteed non-zero on load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoreTypeIds {
    // Primitives & polymorphic container types
    pub object: u32,
    pub string: u32,
    pub int32: u32,
    pub uint32: u32,
    pub boolean: u32,
    pub single: u32,
    pub double: u32,
    pub byte: u32,
    pub sbyte: u32,
    pub int16: u32,
    pub uint16: u32,
    pub int64: u32,
    pub byte_array: u32,
    pub uint32_array: u32,
    pub object_array: u32,
    pub hashset_uint16: u32,
    pub uint16_array: u32,
    pub hashset_string: u32,
    pub string_array: u32,
    pub dict_vec2i_chunk: u32,
    pub kvp_vec2i_chunk_array: u32,
    pub list_verb_info: u32,
    pub list_int32: u32,

    // RobustToolbox ECS & GameState types
    pub game_state: u32,
    pub entity_state: u32,
    pub component_change: u32,
    /// Alias for `session_state` (`SessionState` replaced `PlayerState` in RT 299.2.2).
    pub player_state: u32,
    pub session_state: u32,
    pub metadata_state: u32,
    pub transform_state: u32,
    pub transform_delta: u32,
    pub eye_state: u32,
    pub map_state: u32,
    pub map_grid_state: u32,
    pub map_grid_delta: u32,
    pub chunk_datum: u32,
    pub tile: u32,
    pub net_entity: u32,
    pub color: u32,

    // OpenDream component states & data structs
    pub dmi_sprite_state: u32,
    pub dream_mob_sight_state: u32,
    pub dream_particles_state: u32,
    pub particle_data: u32,
    pub immutable_appearance: u32,
    pub generator_vector3: u32,
    pub generator_vector2: u32,
    pub generator_square: u32,
    pub generator_sphere: u32,
    pub generator_num: u32,
    pub generator_cube: u32,
    pub generator_circle: u32,
    pub generator_box3: u32,
    pub generator_box2: u32,
    pub screen_location: u32,
    pub client_object_reference: u32,

    // OpenDream EntityEventArgs (S->C)
    pub new_appearances_event: u32,
    pub remove_appearances_event: u32,
    pub animation_event: u32,
    pub flick_event: u32,
    pub add_screen_object_event: u32,
    pub remove_screen_object_event: u32,
    pub add_client_image_event: u32,
    pub remove_client_image_event: u32,
    pub all_verbs_event: u32,
    pub register_verb_event: u32,
    pub update_client_verbs_event: u32,

    // OpenDream EntityEventArgs (C->S)
    pub atom_clicked_event: u32,
    pub atom_dragged_event: u32,
    pub stat_clicked_event: u32,
    pub mouse_entered_event: u32,
    pub mouse_exited_event: u32,
    pub mouse_move_event: u32,
    pub execute_verb_event: u32,
    pub register_repeat_verb_event: u32,
    pub unregister_repeat_verb_event: u32,
}

/// Pre-resolved fast-access `ComponentFactory` NetIDs for the minimal ECS set
/// required by OpenDreamClient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoreComponentIds {
    pub dmi_sprite: u16,
    pub dream_mob_sight: u16,
    pub dream_particles: u16,
    pub eye: u16,
    pub map: u16,
    pub map_grid: u16,
    pub metadata: u16,
    pub transform: u16,
}

/// Loaded deterministic OpenDream + RobustToolbox wire schema.
#[derive(Debug)]
pub struct ProtocolSchema {
    pub schema_version: u32,
    pub fork_id: String,
    pub engine_version: String,
    pub opendream_commit: String,
    pub robust_toolbox_commit: String,
    pub serializer_types_hash: String,
    pub component_net_ids_hash: String,

    net_messages: Vec<NetMessageEntry>,
    msg_name_to_id: HashMap<String, u8>,

    types_by_id: HashMap<u32, NetSerializerTypeInfo>,
    type_name_to_id: HashMap<String, u32>,

    components_by_id: HashMap<u16, ComponentNetIdInfo>,
    component_name_to_id: HashMap<String, u16>,

    pub core: CoreTypeIds,
    pub components: CoreComponentIds,
}

static SCHEMA_299_2_2: OnceLock<ProtocolSchema> = OnceLock::new();

impl ProtocolSchema {
    /// Returns the lazily initialized embedded OpenDream `299.2.2` wire schema.
    pub fn opendream_299_2_2() -> &'static Self {
        SCHEMA_299_2_2.get_or_init(|| {
            Self::from_json(crate::OPENDREAM_SCHEMA_299_2_2_JSON)
                .expect("embedded OpenDream 299.2.2 wire schema JSON must be valid")
        })
    }

    /// Parses a wire schema JSON document and validates all core lookups.
    pub fn from_json(json: &str) -> Result<Self> {
        let raw: RawWireSchema =
            serde_json::from_str(json).context("failed to deserialize OpenDream wire schema JSON")?;

        if raw.net_messages.len() > u8::MAX as usize + 1 {
            bail!(
                "too many NetMessages ({}) to fit in u8 msg_id",
                raw.net_messages.len()
            );
        }

        // Deterministic msg_id assignment: MsgStringTableEntries = 0, rest = 1..=N-1 in schema order.
        let mut net_messages = Vec::with_capacity(raw.net_messages.len());
        let mut msg_name_to_id = HashMap::with_capacity(raw.net_messages.len());

        let string_table_pos = raw
            .net_messages
            .iter()
            .position(|m| m.wire_name() == "MsgStringTableEntries")
            .ok_or_else(|| anyhow!("schema missing MsgStringTableEntries"))?;

        let st_raw = &raw.net_messages[string_table_pos];
        let st_entry = st_raw.to_entry(MSG_STRING_TABLE_ENTRIES_ID);
        msg_name_to_id.insert(st_entry.name.clone(), MSG_STRING_TABLE_ENTRIES_ID);
        net_messages.push(st_entry);

        let mut next_id: u8 = 1;
        for (idx, m) in raw.net_messages.iter().enumerate() {
            if idx == string_table_pos {
                continue;
            }
            let entry = m.to_entry(next_id);
            if msg_name_to_id.insert(entry.name.clone(), next_id).is_some() {
                bail!("duplicate NetMessage name in schema: {}", entry.name);
            }
            net_messages.push(entry);
            next_id = next_id
                .checked_add(1)
                .ok_or_else(|| anyhow!("NetMessage ID overflow"))?;
        }

        let mut types_by_id = HashMap::with_capacity(raw.net_serializer_types.len());
        let mut type_name_to_id = HashMap::with_capacity(raw.net_serializer_types.len());
        for info in raw.net_serializer_types.into_values() {
            let tid = info.type_id;
            if tid == 0 {
                bail!("invalid NetSerializer TypeID 0 for {}", info.full_name);
            }
            type_name_to_id.insert(info.full_name.clone(), tid);
            types_by_id.insert(tid, info);
        }

        let mut components_by_id = HashMap::with_capacity(raw.component_net_ids.len());
        let mut component_name_to_id = HashMap::with_capacity(raw.component_net_ids.len());
        for info in raw.component_net_ids.into_values() {
            let net_id = info.net_id;
            component_name_to_id.insert(info.name.clone(), net_id);
            components_by_id.insert(net_id, info);
        }

        let req_type = |name: &str| -> Result<u32> {
            type_name_to_id
                .get(name)
                .copied()
                .ok_or_else(|| anyhow!("required NetSerializer type missing from schema: {name}"))
        };

        let session_state = req_type("Robust.Shared.GameStates.SessionState")?;
        let player_state = type_name_to_id
            .get("Robust.Shared.GameStates.PlayerState")
            .copied()
            .unwrap_or(session_state);

        let core = CoreTypeIds {
            object: req_type("System.Object")?,
            string: req_type("System.String")?,
            int32: req_type("System.Int32")?,
            uint32: req_type("System.UInt32")?,
            boolean: req_type("System.Boolean")?,
            single: req_type("System.Single")?,
            double: req_type("System.Double")?,
            byte: req_type("System.Byte")?,
            sbyte: req_type("System.SByte")?,
            int16: req_type("System.Int16")?,
            uint16: req_type("System.UInt16")?,
            int64: req_type("System.Int64")?,
            byte_array: req_type("System.Byte[]")?,
            uint32_array: req_type("System.UInt32[]")?,
            object_array: req_type("System.Object[]")?,
            hashset_uint16: req_type("System.Collections.Generic.HashSet<System.UInt16>")?,
            uint16_array: req_type("System.UInt16[]")?,
            hashset_string: req_type("System.Collections.Generic.HashSet<System.String>")?,
            string_array: req_type("System.String[]")?,
            dict_vec2i_chunk: req_type(
                "System.Collections.Generic.Dictionary<Robust.Shared.Maths.Vector2i, Robust.Shared.GameStates.ChunkDatum>",
            )?,
            kvp_vec2i_chunk_array: req_type(
                "System.Collections.Generic.KeyValuePair<Robust.Shared.Maths.Vector2i, Robust.Shared.GameStates.ChunkDatum>[]",
            )?,
            list_verb_info: req_type(
                "System.Collections.Generic.List<OpenDreamShared.Dream.VerbSystem+VerbInfo>",
            )?,
            list_int32: req_type("System.Collections.Generic.List<System.Int32>")?,

            game_state: req_type("Robust.Shared.GameStates.GameState")?,
            entity_state: req_type("Robust.Shared.GameObjects.EntityState")?,
            component_change: req_type("Robust.Shared.GameObjects.ComponentChange")?,
            player_state,
            session_state,
            metadata_state: req_type("Robust.Shared.GameObjects.MetaDataComponentState")?,
            transform_state: req_type("Robust.Shared.GameObjects.TransformComponentState")?,
            transform_delta: req_type("Robust.Shared.GameObjects.TransformComponentDeltaState")?,
            eye_state: req_type(
                "Robust.Shared.GameObjects.EyeComponent+EyeComponent_AutoState",
            )?,
            map_state: req_type("Robust.Shared.Map.Components.MapComponentState")?,
            map_grid_state: req_type("Robust.Shared.Map.Components.MapGridComponentState")?,
            map_grid_delta: req_type("Robust.Shared.Map.Components.MapGridComponentDeltaState")?,
            chunk_datum: req_type("Robust.Shared.GameStates.ChunkDatum")?,
            tile: req_type("Robust.Shared.Map.Tile")?,
            net_entity: req_type("Robust.Shared.GameObjects.NetEntity")?,
            color: req_type("Robust.Shared.Maths.Color")?,

            dmi_sprite_state: req_type(
                "OpenDreamShared.Rendering.SharedDMISpriteComponent+DMISpriteComponentState",
            )?,
            dream_mob_sight_state: req_type(
                "OpenDreamShared.Rendering.DreamMobSightComponentState",
            )?,
            dream_particles_state: req_type(
                "OpenDreamShared.Rendering.DreamParticlesComponent+DreamParticlesComponent_AutoState",
            )?,
            particle_data: req_type(
                "OpenDreamShared.Rendering.DreamParticlesComponent+ParticleData",
            )?,
            immutable_appearance: req_type("OpenDreamShared.Dream.ImmutableAppearance")?,
            generator_vector3: req_type("OpenDreamShared.Dream.GeneratorVector3")?,
            generator_vector2: req_type("OpenDreamShared.Dream.GeneratorVector2")?,
            generator_square: req_type("OpenDreamShared.Dream.GeneratorSquare")?,
            generator_sphere: req_type("OpenDreamShared.Dream.GeneratorSphere")?,
            generator_num: req_type("OpenDreamShared.Dream.GeneratorNum")?,
            generator_cube: req_type("OpenDreamShared.Dream.GeneratorCube")?,
            generator_circle: req_type("OpenDreamShared.Dream.GeneratorCircle")?,
            generator_box3: req_type("OpenDreamShared.Dream.GeneratorBox3")?,
            generator_box2: req_type("OpenDreamShared.Dream.GeneratorBox2")?,
            screen_location: req_type("OpenDreamShared.Dream.ScreenLocation")?,
            client_object_reference: req_type("OpenDreamShared.Dream.ClientObjectReference")?,

            new_appearances_event: req_type(
                "OpenDreamShared.Rendering.SharedAppearanceSystem+NewAppearancesEvent",
            )?,
            remove_appearances_event: req_type(
                "OpenDreamShared.Rendering.SharedAppearanceSystem+RemoveAppearancesEvent",
            )?,
            animation_event: req_type(
                "OpenDreamShared.Rendering.SharedAppearanceSystem+AnimationEvent",
            )?,
            flick_event: req_type(
                "OpenDreamShared.Rendering.SharedAppearanceSystem+FlickEvent",
            )?,
            add_screen_object_event: req_type(
                "OpenDreamShared.Rendering.SharedScreenOverlaySystem+AddScreenObjectEvent",
            )?,
            remove_screen_object_event: req_type(
                "OpenDreamShared.Rendering.SharedScreenOverlaySystem+RemoveScreenObjectEvent",
            )?,
            add_client_image_event: req_type(
                "OpenDreamShared.Rendering.SharedClientImagesSystem+AddClientImageEvent",
            )?,
            remove_client_image_event: req_type(
                "OpenDreamShared.Rendering.SharedClientImagesSystem+RemoveClientImageEvent",
            )?,
            all_verbs_event: req_type("OpenDreamShared.Dream.VerbSystem+AllVerbsEvent")?,
            register_verb_event: req_type("OpenDreamShared.Dream.VerbSystem+RegisterVerbEvent")?,
            update_client_verbs_event: req_type(
                "OpenDreamShared.Dream.VerbSystem+UpdateClientVerbsEvent",
            )?,

            atom_clicked_event: req_type(
                "OpenDreamShared.Input.SharedMouseInputSystem+AtomClickedEvent",
            )?,
            atom_dragged_event: req_type(
                "OpenDreamShared.Input.SharedMouseInputSystem+AtomDraggedEvent",
            )?,
            stat_clicked_event: req_type(
                "OpenDreamShared.Input.SharedMouseInputSystem+StatClickedEvent",
            )?,
            mouse_entered_event: req_type(
                "OpenDreamShared.Input.SharedMouseInputSystem+MouseEnteredEvent",
            )?,
            mouse_exited_event: req_type(
                "OpenDreamShared.Input.SharedMouseInputSystem+MouseExitedEvent",
            )?,
            mouse_move_event: req_type(
                "OpenDreamShared.Input.SharedMouseInputSystem+MouseMoveEvent",
            )?,
            execute_verb_event: req_type("OpenDreamShared.Dream.VerbSystem+ExecuteVerbEvent")?,
            register_repeat_verb_event: req_type(
                "OpenDreamShared.Dream.VerbSystem+RegisterRepeatVerbEvent",
            )?,
            unregister_repeat_verb_event: req_type(
                "OpenDreamShared.Dream.VerbSystem+UnregisterRepeatVerbEvent",
            )?,
        };

        let req_comp = |name: &str| -> Result<u16> {
            component_name_to_id
                .get(name)
                .copied()
                .ok_or_else(|| anyhow!("required networked component missing from schema: {name}"))
        };

        let components = CoreComponentIds {
            dmi_sprite: req_comp("DMISprite")?,
            dream_mob_sight: req_comp("DreamMobSight")?,
            dream_particles: req_comp("DreamParticles")?,
            eye: req_comp("Eye")?,
            map: req_comp("Map")?,
            map_grid: req_comp("MapGrid")?,
            metadata: req_comp("MetaData")?,
            transform: req_comp("Transform")?,
        };

        Ok(Self {
            schema_version: raw.schema_version,
            fork_id: raw.fork_id,
            engine_version: raw.engine_version,
            opendream_commit: raw.opendream_commit,
            robust_toolbox_commit: raw.robust_toolbox_commit,
            serializer_types_hash: raw.serializer_types_hash,
            component_net_ids_hash: raw.component_net_ids_hash,
            net_messages,
            msg_name_to_id,
            types_by_id,
            type_name_to_id,
            components_by_id,
            component_name_to_id,
            core,
            components,
        })
    }

    /// Ordered list of all concrete `NetMessage`s indexed by `msg_id` (`0..=83`).
    #[inline]
    pub fn net_messages(&self) -> &[NetMessageEntry] {
        &self.net_messages
    }

    /// Looks up the deterministic `u8` wire ID for a `NetMessage` name.
    #[inline]
    pub fn msg_id(&self, name: &str) -> Option<u8> {
        self.msg_name_to_id.get(name).copied()
    }

    /// Looks up the deterministic `u8` wire ID or returns an error.
    pub fn require_msg_id(&self, name: &str) -> Result<u8> {
        self.msg_id(name)
            .ok_or_else(|| anyhow!("unknown NetMessage '{name}' in schema"))
    }

    /// Looks up the `NetMessage` name for a wire ID.
    #[inline]
    pub fn msg_name(&self, id: u8) -> Option<&str> {
        self.net_messages.get(id as usize).map(|m| m.name.as_str())
    }

    /// Returns `(msg_id, name)` entries for `MsgStringTableEntries`.
    pub fn string_table_entries(&self) -> Vec<(i32, &str)> {
        self.net_messages
            .iter()
            .map(|m| (i32::from(m.id), m.name.as_str()))
            .collect()
    }

    /// Looks up the `NetSerializer` TypeID by full C# type name.
    #[inline]
    pub fn type_id(&self, full_name: &str) -> Option<u32> {
        self.type_name_to_id.get(full_name).copied()
    }

    /// Looks up the full C# type name by `NetSerializer` TypeID.
    #[inline]
    pub fn type_name(&self, id: u32) -> Option<&str> {
        self.types_by_id.get(&id).map(|t| t.full_name.as_str())
    }

    /// Looks up full metadata for a `NetSerializer` TypeID.
    #[inline]
    pub fn type_info(&self, id: u32) -> Option<&NetSerializerTypeInfo> {
        self.types_by_id.get(&id)
    }

    /// Total number of `NetSerializer` types in this schema (`345` for OpenDream 299.2.2).
    #[inline]
    pub fn type_count(&self) -> usize {
        self.types_by_id.len()
    }

    /// Looks up the `ComponentFactory` NetID by component registration name (e.g. `"DMISprite"`).
    #[inline]
    pub fn component_net_id(&self, name: &str) -> Option<u16> {
        self.component_name_to_id.get(name).copied()
    }

    /// Looks up the component registration name by `ComponentFactory` NetID.
    #[inline]
    pub fn component_name(&self, net_id: u16) -> Option<&str> {
        self.components_by_id
            .get(&net_id)
            .map(|c| c.name.as_str())
    }

    /// Looks up full metadata for a networked component by NetID.
    #[inline]
    pub fn component_info(&self, net_id: u16) -> Option<&ComponentNetIdInfo> {
        self.components_by_id.get(&net_id)
    }

    /// Total number of networked components in this schema (`31` for OpenDream 299.2.2).
    #[inline]
    pub fn component_count(&self) -> usize {
        self.components_by_id.len()
    }
}

#[derive(Deserialize)]
struct RawWireSchema {
    schema_version: u32,
    fork_id: String,
    engine_version: String,
    opendream_commit: String,
    robust_toolbox_commit: String,
    serializer_types_hash: String,
    component_net_ids_hash: String,
    net_messages: Vec<RawNetMessage>,
    component_net_ids: HashMap<String, ComponentNetIdInfo>,
    net_serializer_types: HashMap<String, NetSerializerTypeInfo>,
}

#[derive(Deserialize)]
struct RawNetMessage {
    msg_name: String,
    class_name: String,
    full_name: String,
    assembly: String,
    msg_group: String,
    msg_group_id: Option<u8>,
    delivery_method: Option<String>,
    delivery_method_id: Option<u8>,
    #[serde(default)]
    sequence_channel: i32,
    #[serde(default)]
    is_handshake_raw: bool,
}

impl RawNetMessage {
    fn wire_name(&self) -> &str {
        if self.msg_name.is_empty() {
            &self.class_name
        } else {
            &self.msg_name
        }
    }

    fn to_entry(&self, id: u8) -> NetMessageEntry {
        NetMessageEntry {
            id,
            name: self.wire_name().to_string(),
            msg_name: self.msg_name.clone(),
            class_name: self.class_name.clone(),
            full_name: self.full_name.clone(),
            assembly: self.assembly.clone(),
            msg_group: self.msg_group.clone(),
            msg_group_id: self.msg_group_id,
            delivery_method: self.delivery_method.clone(),
            delivery_method_id: self.delivery_method_id,
            sequence_channel: self.sequence_channel,
            is_handshake_raw: self.is_handshake_raw,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_embedded_opendream_299_2_2_schema_counts_and_hashes() {
        let s = ProtocolSchema::opendream_299_2_2();
        assert_eq!(s.schema_version, 1);
        assert_eq!(s.engine_version, "299.2.2");
        assert_eq!(s.opendream_commit, "15761a85e0a32943d79dd54337500de99b1e6ccc");
        assert_eq!(
            s.serializer_types_hash,
            "CF6A5FED1A1C6E8564DE196AE730479B4E47607CC1CB90A7E08C04FBAEF1435E"
        );
        assert_eq!(
            s.component_net_ids_hash,
            "FF7EBAC84ACB2A1533A168F24B8AC3F1FEEB604E2336D0282EC73982095B1CB5"
        );

        assert_eq!(s.net_messages().len(), 84);
        assert_eq!(s.component_count(), 31);
        assert_eq!(s.type_count(), 345);
    }

    #[test]
    fn verifies_all_84_net_messages_and_string_table_bootstrap_id_0() {
        let s = ProtocolSchema::opendream_299_2_2();
        assert_eq!(s.msg_id("MsgStringTableEntries"), Some(0));
        assert_eq!(s.msg_name(0), Some("MsgStringTableEntries"));

        for (idx, entry) in s.net_messages().iter().enumerate() {
            assert_eq!(entry.id as usize, idx);
            assert!(!entry.name.is_empty());
            assert_eq!(s.msg_id(&entry.name), Some(entry.id));
            assert_eq!(s.msg_name(entry.id), Some(entry.name.as_str()));
        }

        // Verify essential RobustToolbox & OpenDream messages exist.
        for name in [
            "MsgStringTableEntries",
            "MsgMapStrServerHandshake",
            "MsgMapStrClientHandshake",
            "MsgMapStrStrings",
            "MsgTransferInit",
            "MsgTransferAckInit",
            "MsgSyncTimeBase",
            "MsgConVars",
            "MsgPlayerListReq",
            "MsgPlayerList",
            "MsgState",
            "MsgStateAck",
            "MsgStateLeavePvs",
            "MsgStateRequestFull",
            "MsgEntity",
            "MsgLoadInterface",
            "MsgAckLoadInterface",
            "MsgUpdateClientInfo",
            "MsgAllAppearances",
            "MsgRequestResource",
            "MsgResource",
            "MsgNotifyResourceUpdate",
            "MsgLookupResource",
            "MsgLookupResourceResponse",
            "MsgOutput",
            "MsgUpdateStatPanels",
            "MsgSelectStatPanel",
            "MsgBrowse",
            "MsgBrowseResource",
            "MsgBrowseResourceRequest",
            "MsgBrowseResourceResponse",
            "MsgTopic",
            "MsgWinSet",
            "MsgWinGet",
            "MsgWinClone",
            "MsgWinExists",
            "MsgAlert",
            "MsgPrompt",
            "MsgPromptList",
            "MsgPromptResponse",
            "MsgLink",
            "MsgFtp",
            "MsgSound",
            "MsgSoundQuery",
            "MsgSoundQueryResponse",
            "MsgCommandRepeatStart",
            "MsgCommandRepeatStop",
            "MsgLoginStart",
            "MsgEncryptionRequest",
            "MsgEncryptionResponse",
            "MsgLoginSuccess",
        ] {
            assert!(s.msg_id(name).is_some(), "missing NetMessage {name}");
        }
    }

    #[test]
    fn verifies_all_31_component_net_ids_and_all_345_serializer_types() {
        let s = ProtocolSchema::opendream_299_2_2();

        // All 31 Component NetIDs 0..31 must be densely populated.
        for id in 0u16..31 {
            let name = s
                .component_name(id)
                .unwrap_or_else(|| panic!("missing component net_id {id}"));
            assert_eq!(s.component_net_id(name), Some(id));
        }
        assert_eq!(s.component_net_id("DMISprite"), Some(9));
        assert_eq!(s.component_net_id("DreamMobSight"), Some(10));
        assert_eq!(s.component_net_id("DreamParticles"), Some(11));
        assert_eq!(s.component_net_id("Eye"), Some(12));
        assert_eq!(s.component_net_id("Map"), Some(20));
        assert_eq!(s.component_net_id("MapGrid"), Some(21));
        assert_eq!(s.component_net_id("MetaData"), Some(23));
        assert_eq!(s.component_net_id("Transform"), Some(29));

        // All 345 NetSerializer TypeIDs 1..=345 must resolve both ways.
        for tid in 1u32..=345 {
            let name = s
                .type_name(tid)
                .unwrap_or_else(|| panic!("missing NetSerializer TypeID {tid}"));
            assert_eq!(s.type_id(name), Some(tid));
        }
    }

    #[test]
    fn verifies_every_core_type_id_matches_empirical_schema() {
        let s = ProtocolSchema::opendream_299_2_2();
        let c = &s.core;

        let all_ids = [
            c.object,
            c.string,
            c.int32,
            c.uint32,
            c.boolean,
            c.single,
            c.double,
            c.byte,
            c.sbyte,
            c.int16,
            c.uint16,
            c.int64,
            c.byte_array,
            c.uint32_array,
            c.object_array,
            c.hashset_uint16,
            c.uint16_array,
            c.hashset_string,
            c.string_array,
            c.dict_vec2i_chunk,
            c.kvp_vec2i_chunk_array,
            c.list_verb_info,
            c.list_int32,
            c.game_state,
            c.entity_state,
            c.component_change,
            c.player_state,
            c.session_state,
            c.metadata_state,
            c.transform_state,
            c.transform_delta,
            c.eye_state,
            c.map_state,
            c.map_grid_state,
            c.map_grid_delta,
            c.chunk_datum,
            c.tile,
            c.net_entity,
            c.color,
            c.dmi_sprite_state,
            c.dream_mob_sight_state,
            c.dream_particles_state,
            c.particle_data,
            c.immutable_appearance,
            c.generator_vector3,
            c.generator_vector2,
            c.generator_square,
            c.generator_sphere,
            c.generator_num,
            c.generator_cube,
            c.generator_circle,
            c.generator_box3,
            c.generator_box2,
            c.screen_location,
            c.client_object_reference,
            c.new_appearances_event,
            c.remove_appearances_event,
            c.animation_event,
            c.flick_event,
            c.add_screen_object_event,
            c.remove_screen_object_event,
            c.add_client_image_event,
            c.remove_client_image_event,
            c.all_verbs_event,
            c.register_verb_event,
            c.update_client_verbs_event,
            c.atom_clicked_event,
            c.atom_dragged_event,
            c.stat_clicked_event,
            c.mouse_entered_event,
            c.mouse_exited_event,
            c.mouse_move_event,
            c.execute_verb_event,
            c.register_repeat_verb_event,
            c.unregister_repeat_verb_event,
        ];
        for tid in all_ids {
            assert!(tid > 0 && s.type_name(tid).is_some());
        }

        // Spot-check exact empirical TypeIDs from schema/opendream_299.2.2.json.
        assert_eq!(c.string, 21);
        assert_eq!(c.net_entity, 28);
        assert_eq!(c.map_grid_state, 140);
        assert_eq!(c.dict_vec2i_chunk, 141);
        assert_eq!(c.kvp_vec2i_chunk_array, 142);
        assert_eq!(c.chunk_datum, 144);
        assert_eq!(c.tile, 146);
        assert_eq!(c.map_grid_delta, 152);
        assert_eq!(c.map_state, 153);
        assert_eq!(c.session_state, 162);
        assert_eq!(c.player_state, 162);
        assert_eq!(c.game_state, 164);
        assert_eq!(c.entity_state, 170);
        assert_eq!(c.hashset_uint16, 171);
        assert_eq!(c.uint16_array, 172);
        assert_eq!(c.component_change, 175);
        assert_eq!(c.transform_state, 194);
        assert_eq!(c.transform_delta, 195);
        assert_eq!(c.metadata_state, 210);
        assert_eq!(c.eye_state, 213);
        assert_eq!(c.remove_screen_object_event, 262);
        assert_eq!(c.add_screen_object_event, 263);
        assert_eq!(c.dmi_sprite_state, 264);
        assert_eq!(c.screen_location, 265);
        assert_eq!(c.remove_client_image_event, 269);
        assert_eq!(c.add_client_image_event, 270);
        assert_eq!(c.remove_appearances_event, 271);
        assert_eq!(c.new_appearances_event, 273);
        assert_eq!(c.flick_event, 274);
        assert_eq!(c.client_object_reference, 275);
        assert_eq!(c.animation_event, 277);
        assert_eq!(c.particle_data, 280);
        assert_eq!(c.immutable_appearance, 283);
        assert_eq!(c.dream_particles_state, 297);
        assert_eq!(c.dream_mob_sight_state, 298);
        assert_eq!(c.stat_clicked_event, 300);
        assert_eq!(c.mouse_move_event, 302);
        assert_eq!(c.mouse_exited_event, 303);
        assert_eq!(c.mouse_entered_event, 304);
        assert_eq!(c.atom_dragged_event, 305);
        assert_eq!(c.atom_clicked_event, 307);
        assert_eq!(c.update_client_verbs_event, 313);
        assert_eq!(c.unregister_repeat_verb_event, 315);
        assert_eq!(c.register_verb_event, 316);
        assert_eq!(c.register_repeat_verb_event, 317);
        assert_eq!(c.execute_verb_event, 318);
        assert_eq!(c.all_verbs_event, 319);
        assert_eq!(c.generator_vector3, 321);
        assert_eq!(c.generator_vector2, 323);
        assert_eq!(c.generator_square, 324);
        assert_eq!(c.generator_sphere, 325);
        assert_eq!(c.generator_num, 326);
        assert_eq!(c.generator_cube, 327);
        assert_eq!(c.generator_circle, 328);
        assert_eq!(c.generator_box3, 329);
        assert_eq!(c.generator_box2, 330);
    }
}
