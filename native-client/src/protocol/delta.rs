use crate::protocol::types::{
    AnimTrack, App, AtomRow, OrderRun, PoseDelta, ScreenObjRow, json_as_i64, json_as_u64,
};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

pub const APPEARANCE_SLOT_CAPACITY: usize = 1024;
pub const LAYER_SLOT_CAPACITY: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeltaError {
    InvalidMessage(&'static str),
    UnknownAppearanceSlot(usize),
    InvalidAppearanceSlot(i64),
    UnknownLayerSlot(usize),
    InvalidLayerSlot(i64),
    InvalidOrderRange {
        start: usize,
        len: usize,
        previous_len: usize,
    },
    UnknownObjectId(u64),
    ParseApp(String),
}

impl fmt::Display for DeltaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMessage(msg) => write!(f, "invalid view message: {msg}"),
            Self::UnknownAppearanceSlot(s) => write!(f, "unknown view appearance slot {s}"),
            Self::InvalidAppearanceSlot(s) => write!(f, "invalid view appearance slot {s}"),
            Self::UnknownLayerSlot(s) => write!(f, "unknown view layer slot {s}"),
            Self::InvalidLayerSlot(s) => write!(f, "invalid view layer slot {s}"),
            Self::InvalidOrderRange {
                start,
                len,
                previous_len,
            } => write!(
                f,
                "invalid view order range [{start}..+{len}] for previous len {previous_len}"
            ),
            Self::UnknownObjectId(id) => write!(f, "view delta references unknown object {id}"),
            Self::ParseApp(e) => write!(f, "failed to deserialize appearance: {e}"),
        }
    }
}

impl std::error::Error for DeltaError {}

/// Fully reconstructed view state ready for the scene graph & compositor.
#[derive(Debug, Clone)]
pub struct DecodedView {
    pub is_delta: bool,
    pub mob_id: Option<u64>,
    pub eye_id: Option<u64>,
    pub eye_step: Option<[f32; 2]>,
    pub eye_pixel: [f32; 2],
    pub client_anim: Option<Vec<AnimTrack>>,
    pub eye_glide: Option<f32>,
    pub eye_mount: Option<u64>,
    pub sight_shade: Option<String>,
    pub sight_opaque: Option<String>,
    pub sight_turf_opaque: Option<String>,
    pub sight_flags: u32,
    pub cx: i32,
    pub cy: i32,
    pub cz: Option<i32>,
    pub rx: i32,
    pub ry: i32,
    /// `world.time` in deciseconds.
    pub wt: Option<f64>,
    /// `world.tick_lag` in deciseconds (default `0.5` = 20 fps).
    pub tl: f64,
    pub pipeline: bool,
    pub atoms: Vec<AtomRow>,
    pub screen: Vec<ScreenObjRow>,
}

/// Stateful wire dictionary & view reconstructor matching `client/src/view-delta.ts`.
///
/// Holds the 1024-slot appearance dictionary, 2048-slot overlay/underlay layer
/// dictionary, previous frame ID orders (`atom_ids`, `screen_ids`), and full
/// reconstructed `atoms` / `screen` vectors across `view` + `view_delta` frames.
#[derive(Debug, Clone)]
pub struct ViewAppearances {
    slots: Vec<Option<Arc<App>>>,
    layers: Vec<Option<Arc<App>>>,
    atom_ids: Vec<u64>,
    screen_ids: Vec<u64>,
    current_atoms: Vec<AtomRow>,
    current_screen: Vec<ScreenObjRow>,
    last_edge_guard: Vec<u64>,
    last_edge_forget: Vec<[i32; 2]>,
}

impl Default for ViewAppearances {
    fn default() -> Self {
        Self::new()
    }
}

impl ViewAppearances {
    pub fn new() -> Self {
        Self {
            slots: vec![None; APPEARANCE_SLOT_CAPACITY],
            layers: vec![None; LAYER_SLOT_CAPACITY],
            atom_ids: Vec::new(),
            screen_ids: Vec::new(),
            current_atoms: Vec::new(),
            current_screen: Vec::new(),
            last_edge_guard: Vec::new(),
            last_edge_forget: Vec::new(),
        }
    }

    pub fn current_atoms(&self) -> &[AtomRow] {
        &self.current_atoms
    }

    pub fn current_screen(&self) -> &[ScreenObjRow] {
        &self.current_screen
    }

    /// Store the latest decoded `edgeGuard` atom IDs and `edgeForget` tile coords
    /// from either a JSON view frame or a `DMRB` binary view frame.
    pub fn set_edge_updates(&mut self, edge_guard: Vec<u64>, edge_forget: Vec<[i32; 2]>) {
        self.last_edge_guard = edge_guard;
        self.last_edge_forget = edge_forget;
    }

    /// Latest `edgeGuard` atom IDs decoded from the most recent view frame.
    pub fn last_edge_guard(&self) -> &[u64] {
        &self.last_edge_guard
    }

    /// Latest `edgeForget` tile coordinates decoded from the most recent view frame.
    pub fn last_edge_forget(&self) -> &[[i32; 2]] {
        &self.last_edge_forget
    }

    pub fn reset_dictionaries(&mut self) {
        for slot in &mut self.slots {
            *slot = None;
        }
        for layer in &mut self.layers {
            *layer = None;
        }
    }

    pub fn set_appearance_slot(&mut self, slot: usize, app: Arc<App>) -> Result<(), DeltaError> {
        if slot >= APPEARANCE_SLOT_CAPACITY {
            return Err(DeltaError::InvalidAppearanceSlot(slot as i64));
        }
        self.slots[slot] = Some(app);
        Ok(())
    }

    pub fn get_appearance_slot(&self, slot: usize) -> Result<Arc<App>, DeltaError> {
        self.slots
            .get(slot)
            .and_then(|s| s.as_ref())
            .cloned()
            .ok_or(DeltaError::UnknownAppearanceSlot(slot))
    }

    pub fn set_layer_slot(&mut self, slot: usize, app: Arc<App>) -> Result<(), DeltaError> {
        if slot >= LAYER_SLOT_CAPACITY {
            return Err(DeltaError::InvalidLayerSlot(slot as i64));
        }
        self.layers[slot] = Some(app);
        Ok(())
    }

    pub fn get_layer_slot(&self, slot: usize) -> Result<Arc<App>, DeltaError> {
        self.layers
            .get(slot)
            .and_then(|s| s.as_ref())
            .cloned()
            .ok_or(DeltaError::UnknownLayerSlot(slot))
    }

    /// Commit a fully decoded non-delta view's rows and update frame ID ordering.
    pub fn apply_decoded_full(&mut self, atoms: Vec<AtomRow>, screen: Vec<ScreenObjRow>) {
        self.atom_ids = atoms.iter().map(|a| a.id).collect();
        self.screen_ids = screen.iter().map(|s| s.id).collect();
        self.current_atoms = atoms;
        self.current_screen = screen;
    }

    /// Commit a decoded delta view's order runs, sparse changed rows, and compact pose deltas.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_decoded_delta(
        &mut self,
        atom_runs: Option<&Option<Vec<OrderRun>>>,
        atom_order: &[u64],
        changed_atoms: Vec<AtomRow>,
        poses: &[PoseDelta],
        screen_runs: Option<&Option<Vec<OrderRun>>>,
        screen_order: &[u64],
        changed_screen: Vec<ScreenObjRow>,
    ) -> Result<(), DeltaError> {
        self.atom_ids = expand_order(&self.atom_ids, atom_runs, atom_order)?;
        self.screen_ids = expand_order(&self.screen_ids, screen_runs, screen_order)?;
        let merged_atoms = apply_rows(&self.current_atoms, changed_atoms, &self.atom_ids)?;
        self.current_atoms = apply_poses(merged_atoms, poses);
        self.current_screen = apply_rows(&self.current_screen, changed_screen, &self.screen_ids)?;
        Ok(())
    }

    /// Decode a raw JSON `"view"` or `"view_delta"` message in wire order, updating
    /// internal appearance/layer dictionaries and returning the reconstructed view.
    pub fn decode_view_json(&mut self, msg: &Value) -> Result<DecodedView, DeltaError> {
        let tag = msg
            .get("t")
            .and_then(Value::as_str)
            .ok_or(DeltaError::InvalidMessage("missing 't'"))?;
        let is_delta = match tag {
            "view" => false,
            "view_delta" => true,
            _ => return Err(DeltaError::InvalidMessage("expected 'view' or 'view_delta'")),
        };

        let ac = msg.get("ac").and_then(json_as_u64) == Some(1);
        let raw_atoms = msg
            .get("atoms")
            .and_then(Value::as_array)
            .ok_or(DeltaError::InvalidMessage("missing 'atoms' array"))?;
        let raw_screen = msg
            .get("screen")
            .and_then(Value::as_array)
            .ok_or(DeltaError::InvalidMessage("missing 'screen' array"))?;

        if !is_delta {
            if ac {
                for slot in &mut self.slots {
                    *slot = None;
                }
                for layer in &mut self.layers {
                    *layer = None;
                }
            }
            self.atom_ids = raw_atoms
                .iter()
                .map(|r| r.get(0).and_then(json_as_u64).unwrap_or(0))
                .collect();
            self.screen_ids = raw_screen
                .iter()
                .map(|r| r.get(0).and_then(json_as_u64).unwrap_or(0))
                .collect();
        } else {
            let atom_runs = parse_order_runs_field(msg.get("atom_runs"))?;
            let atom_order = parse_u64_array(msg.get("atom_order"));
            self.atom_ids = expand_order(&self.atom_ids, atom_runs.as_ref(), &atom_order)?;

            let screen_runs = parse_order_runs_field(msg.get("screen_runs"))?;
            let screen_order = parse_u64_array(msg.get("screen_order"));
            self.screen_ids = expand_order(&self.screen_ids, screen_runs.as_ref(), &screen_order)?;
        }

        let mut decoded_atoms = Vec::with_capacity(raw_atoms.len());
        for row in raw_atoms {
            decoded_atoms.push(self.decode_atom_row(row, ac)?);
        }

        let mut decoded_screen = Vec::with_capacity(raw_screen.len());
        for row in raw_screen {
            decoded_screen.push(self.decode_screen_row(row, ac)?);
        }

        if !is_delta {
            self.current_atoms = decoded_atoms;
            self.current_screen = decoded_screen;
        } else {
            let merged_atoms = apply_rows(&self.current_atoms, decoded_atoms, &self.atom_ids)?;
            let poses = parse_poses(msg.get("poses"))?;
            self.current_atoms = apply_poses(merged_atoms, &poses);
            self.current_screen =
                apply_rows(&self.current_screen, decoded_screen, &self.screen_ids)?;
        }

        let edge_guard = parse_u64_array(msg.get("edgeGuard"));
        let edge_forget = parse_edge_forget(msg.get("edgeForget"));
        self.set_edge_updates(edge_guard, edge_forget);

        let eye_step = msg
            .get("eyeStep")
            .and_then(Value::as_array)
            .and_then(|arr| {
                Some([
                    arr.first()?.as_f64()? as f32,
                    arr.get(1)?.as_f64()? as f32,
                ])
            });
        let eye_pixel = msg
            .get("eyePixel")
            .and_then(Value::as_array)
            .and_then(|arr| {
                let x = arr.first()?.as_f64().filter(|v| v.is_finite())? as f32;
                let y = arr.get(1)?.as_f64().filter(|v| v.is_finite())? as f32;
                Some([x, y])
            })
            .unwrap_or([0.0, 0.0]);
        let client_anim = msg
            .get("clientAnim")
            .filter(|v| !v.is_null())
            .and_then(|v| serde_json::from_value::<Vec<AnimTrack>>(v.clone()).ok())
            .filter(|tracks| !tracks.is_empty());

        Ok(DecodedView {
            is_delta,
            mob_id: msg.get("mobId").and_then(json_as_u64),
            eye_id: msg.get("eyeId").and_then(json_as_u64),
            eye_step,
            eye_pixel,
            client_anim,
            eye_glide: msg.get("eyeGlide").and_then(Value::as_f64).map(|v| v as f32),
            eye_mount: msg.get("eyeMount").and_then(json_as_u64),
            sight_shade: msg
                .get("sightShade")
                .and_then(Value::as_str)
                .map(str::to_owned),
            sight_opaque: msg
                .get("sightOpaque")
                .and_then(Value::as_str)
                .map(str::to_owned),
            sight_turf_opaque: msg
                .get("sightTurfOpaque")
                .and_then(Value::as_str)
                .map(str::to_owned),
            sight_flags: msg
                .get("sightFlags")
                .and_then(json_as_u64)
                .unwrap_or(0) as u32,
            cx: msg.get("cx").and_then(json_as_i64).unwrap_or(0) as i32,
            cy: msg.get("cy").and_then(json_as_i64).unwrap_or(0) as i32,
            cz: msg.get("cz").and_then(json_as_i64).map(|v| v as i32),
            rx: msg.get("rx").and_then(json_as_i64).unwrap_or(7) as i32,
            ry: msg.get("ry").and_then(json_as_i64).unwrap_or(7) as i32,
            wt: msg.get("wt").and_then(Value::as_f64),
            tl: msg.get("tl").and_then(Value::as_f64).unwrap_or(0.5),
            pipeline: msg.get("pipeline").and_then(Value::as_bool).unwrap_or(true),
            atoms: self.current_atoms.clone(),
            screen: self.current_screen.clone(),
        })
    }

    fn decode_atom_row(&mut self, row: &Value, ac: bool) -> Result<AtomRow, DeltaError> {
        let arr = row
            .as_array()
            .ok_or(DeltaError::InvalidMessage("atom row must be an array"))?;
        if arr.len() < 6 {
            return Err(DeltaError::InvalidMessage("atom row shorter than 6 fields"));
        }
        let id = json_as_u64(&arr[0])
            .ok_or(DeltaError::InvalidMessage("atom row missing id"))?;
        let x = json_as_i64(&arr[1]).unwrap_or(0) as i32;
        let y = json_as_i64(&arr[2]).unwrap_or(0) as i32;
        let rank = json_as_u64(&arr[3]).unwrap_or(0) as u8;
        let name = arr[4].as_str().unwrap_or("").to_string();
        let app = if ac {
            self.resolve_appearance(&arr[5])?
        } else {
            Arc::new(parse_app_value(&arr[5])?)
        };
        let glide = arr.get(6).and_then(Value::as_f64).map(|v| v as f32);
        let loc = arr.get(7).and_then(json_as_u64);
        let anchor_x = arr.get(8).and_then(Value::as_f64).map(|v| v as f32);
        let anchor_y = arr.get(9).and_then(Value::as_f64).map(|v| v as f32);
        let loc_mouse = arr.get(10).and_then(json_as_u64).map(|v| v as u8);
        // Bug 8 invariant: index 11 is locPlane for FLOAT_PLANE images!
        let loc_plane = arr.get(11).and_then(json_as_i64).map(|v| v as i32);

        Ok(AtomRow {
            id,
            x,
            y,
            rank,
            name,
            app,
            glide,
            loc,
            anchor_x,
            anchor_y,
            loc_mouse,
            loc_plane,
        })
    }

    fn decode_screen_row(&mut self, row: &Value, ac: bool) -> Result<ScreenObjRow, DeltaError> {
        let arr = row
            .as_array()
            .ok_or(DeltaError::InvalidMessage("screen row must be an array"))?;
        if arr.len() < 4 {
            return Err(DeltaError::InvalidMessage("screen row shorter than 4 fields"));
        }
        let id = json_as_u64(&arr[0])
            .ok_or(DeltaError::InvalidMessage("screen row missing id"))?;
        let screen_loc = arr[1].as_str().unwrap_or("").to_string();
        let name = arr[2].as_str().unwrap_or("").to_string();
        let app = if ac {
            self.resolve_appearance(&arr[3])?
        } else {
            Arc::new(parse_app_value(&arr[3])?)
        };
        Ok(ScreenObjRow {
            id,
            screen_loc,
            name,
            app,
        })
    }

    fn resolve_appearance(&mut self, val: &Value) -> Result<Arc<App>, DeltaError> {
        if let Some(slot_i64) = json_as_i64(val) {
            let slot = usize::try_from(slot_i64)
                .map_err(|_| DeltaError::InvalidAppearanceSlot(slot_i64))?;
            return self
                .slots
                .get(slot)
                .and_then(|s| s.as_ref())
                .cloned()
                .ok_or(DeltaError::UnknownAppearanceSlot(slot));
        }

        let Some(arr) = val.as_array() else {
            return Ok(Arc::new(parse_app_value(val)?));
        };

        let slot_i64 = arr
            .first()
            .and_then(json_as_i64)
            .ok_or(DeltaError::InvalidAppearanceSlot(-1))?;
        if slot_i64 < 0 || (slot_i64 as usize) >= APPEARANCE_SLOT_CAPACITY {
            return Err(DeltaError::InvalidAppearanceSlot(slot_i64));
        }
        let slot = slot_i64 as usize;
        let raw_app = arr
            .get(1)
            .ok_or(DeltaError::InvalidMessage("appearance tuple missing object"))?;
        let layered = arr.get(2).and_then(json_as_u64) == Some(1);

        let app = if layered {
            let resolved_obj = self.resolve_layered_app_object(raw_app)?;
            Arc::new(parse_app_value(&resolved_obj)?)
        } else {
            Arc::new(parse_app_value(raw_app)?)
        };

        self.slots[slot] = Some(Arc::clone(&app));
        Ok(app)
    }

    fn resolve_layered_app_object(&mut self, raw_app: &Value) -> Result<Value, DeltaError> {
        let obj = raw_app
            .as_object()
            .ok_or(DeltaError::InvalidMessage("layered appearance must be object"))?;
        // Preserve wire key order (`serde_json` `preserve_order` feature) so layer
        // slot redefinitions in `"o"` / `"u"` resolve identically to JS `Object.keys(app)`.
        let mut out = serde_json::Map::with_capacity(obj.len());
        for (k, v) in obj {
            if (k == "o" || k == "u") && v.is_array() {
                let items = v.as_array().expect("checked is_array");
                let mut resolved_items = Vec::with_capacity(items.len());
                for item in items {
                    let layer_app = self.resolve_layer(item)?;
                    resolved_items.push(
                        serde_json::to_value(layer_app.as_ref())
                            .map_err(|e| DeltaError::ParseApp(e.to_string()))?,
                    );
                }
                out.insert(k.clone(), Value::Array(resolved_items));
            } else {
                out.insert(k.clone(), v.clone());
            }
        }
        Ok(Value::Object(out))
    }

    fn resolve_layer(&mut self, val: &Value) -> Result<Arc<App>, DeltaError> {
        if let Some(slot_i64) = json_as_i64(val) {
            let slot = usize::try_from(slot_i64)
                .map_err(|_| DeltaError::InvalidLayerSlot(slot_i64))?;
            return self
                .layers
                .get(slot)
                .and_then(|s| s.as_ref())
                .cloned()
                .ok_or(DeltaError::UnknownLayerSlot(slot));
        }

        let Some(arr) = val.as_array() else {
            return Ok(Arc::new(parse_app_value(val)?));
        };

        let slot_i64 = arr
            .first()
            .and_then(json_as_i64)
            .ok_or(DeltaError::InvalidLayerSlot(-1))?;
        if slot_i64 < 0 || (slot_i64 as usize) >= LAYER_SLOT_CAPACITY {
            return Err(DeltaError::InvalidLayerSlot(slot_i64));
        }
        let slot = slot_i64 as usize;
        let raw_layer = arr
            .get(1)
            .ok_or(DeltaError::InvalidMessage("layer tuple missing object"))?;
        let app = Arc::new(parse_app_value(raw_layer)?);
        self.layers[slot] = Some(Arc::clone(&app));
        Ok(app)
    }
}

/// Optional run encoding:
/// - `None` (field absent): fall back to `legacy` (`atom_order` / `screen_order`)
/// - `Some(None)` (field explicitly `null`): order unchanged, reuse `previous`
/// - `Some(Some(runs))`: expand IDs and `[start, len]` slices from `previous`
pub fn expand_order(
    previous: &[u64],
    runs: Option<&Option<Vec<OrderRun>>>,
    legacy: &[u64],
) -> Result<Vec<u64>, DeltaError> {
    let Some(runs_opt) = runs else {
        return Ok(legacy.to_vec());
    };
    let Some(runs_slice) = runs_opt else {
        return Ok(previous.to_vec());
    };

    let mut next = Vec::with_capacity(previous.len());
    for run in runs_slice {
        match *run {
            OrderRun::Id(id) => next.push(id),
            OrderRun::Range { start, len } => {
                if len == 0 || start.checked_add(len).is_none_or(|end| end > previous.len()) {
                    return Err(DeltaError::InvalidOrderRange {
                        start,
                        len,
                        previous_len: previous.len(),
                    });
                }
                next.extend_from_slice(&previous[start..start + len]);
            }
        }
    }
    Ok(next)
}

pub trait HasObjectId {
    fn object_id(&self) -> u64;
}

impl HasObjectId for AtomRow {
    fn object_id(&self) -> u64 {
        self.id
    }
}

impl HasObjectId for ScreenObjRow {
    fn object_id(&self) -> u64 {
        self.id
    }
}

/// Reconstruct an ordered row list from previous rows, delta changes, and target ID order.
pub fn apply_rows<T: HasObjectId + Clone>(
    previous: &[T],
    changes: Vec<T>,
    order: &[u64],
) -> Result<Vec<T>, DeltaError> {
    let mut map: HashMap<u64, T> = HashMap::with_capacity(previous.len() + changes.len());
    for row in previous {
        map.insert(row.object_id(), row.clone());
    }
    for row in changes {
        map.insert(row.object_id(), row);
    }
    let mut next = Vec::with_capacity(order.len());
    for &id in order {
        let row = map.get(&id).ok_or(DeltaError::UnknownObjectId(id))?;
        next.push(row.clone());
    }
    Ok(next)
}

/// Apply compact `PoseDelta` movement updates to unchanged appearances, preserving
/// base `pixel_x` / `pixel_y` relative to previous `step`, matching `applyPoses`
/// in `client/src/view-delta.ts`.
pub fn apply_poses(mut atoms: Vec<AtomRow>, poses: &[PoseDelta]) -> Vec<AtomRow> {
    if poses.is_empty() {
        return atoms;
    }
    let by_id: HashMap<u64, PoseDelta> = poses.iter().copied().map(|p| (p.id, p)).collect();
    for row in &mut atoms {
        let Some(p) = by_id.get(&row.id) else {
            continue;
        };
        let old_step = row.app.step.unwrap_or([0.0, 0.0]);
        let base_px = row.app.x.unwrap_or(0.0) - old_step[0];
        let base_py = row.app.y.unwrap_or(0.0) - old_step[1];

        let mut updated_app = (*row.app).clone();
        updated_app.d = Some(p.dir);
        if p.sx != 0.0 || p.sy != 0.0 {
            updated_app.step = Some([p.sx, p.sy]);
        } else {
            updated_app.step = None;
        }
        let nx = base_px + p.sx;
        updated_app.x = if nx != 0.0 { Some(nx) } else { None };
        let ny = base_py + p.sy;
        updated_app.y = if ny != 0.0 { Some(ny) } else { None };

        row.x = p.x;
        row.y = p.y;
        row.app = Arc::new(updated_app);
        row.glide = if p.glide != 0.0 { Some(p.glide) } else { None };
    }
    atoms
}

fn parse_app_value(val: &Value) -> Result<App, DeltaError> {
    serde_json::from_value::<App>(val.clone()).map_err(|e| DeltaError::ParseApp(e.to_string()))
}

fn parse_u64_array(val: Option<&Value>) -> Vec<u64> {
    val.and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(json_as_u64).collect())
        .unwrap_or_default()
}

fn parse_edge_forget(val: Option<&Value>) -> Vec<[i32; 2]> {
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let pair = item.as_array()?;
                    let x = json_as_i64(pair.first()?)? as i32;
                    let y = json_as_i64(pair.get(1)?)? as i32;
                    Some([x, y])
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_order_runs_field(val: Option<&Value>) -> Result<Option<Option<Vec<OrderRun>>>, DeltaError> {
    let Some(v) = val else {
        return Ok(None);
    };
    if v.is_null() {
        return Ok(Some(None));
    }
    let arr = v
        .as_array()
        .ok_or(DeltaError::InvalidMessage("order runs must be array or null"))?;
    let mut runs = Vec::with_capacity(arr.len());
    for elem in arr {
        if let Some(id) = json_as_u64(elem) {
            runs.push(OrderRun::Id(id));
        } else if let Some(pair) = elem.as_array() {
            if pair.len() != 2 {
                return Err(DeltaError::InvalidMessage("order range must have 2 elements"));
            }
            let start = json_as_u64(&pair[0])
                .ok_or(DeltaError::InvalidMessage("order range start must be integer"))?
                as usize;
            let len = json_as_u64(&pair[1])
                .ok_or(DeltaError::InvalidMessage("order range len must be integer"))?
                as usize;
            runs.push(OrderRun::Range { start, len });
        } else {
            return Err(DeltaError::InvalidMessage("invalid order run entry"));
        }
    }
    Ok(Some(Some(runs)))
}

fn parse_poses(val: Option<&Value>) -> Result<Vec<PoseDelta>, DeltaError> {
    let Some(arr) = val.and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let tuple = item
            .as_array()
            .ok_or(DeltaError::InvalidMessage("pose delta must be array"))?;
        if tuple.len() < 7 {
            return Err(DeltaError::InvalidMessage("pose delta shorter than 7 elements"));
        }
        out.push(PoseDelta {
            id: json_as_u64(&tuple[0]).unwrap_or(0),
            x: json_as_i64(&tuple[1]).unwrap_or(0) as i32,
            y: json_as_i64(&tuple[2]).unwrap_or(0) as i32,
            sx: tuple[3].as_f64().unwrap_or(0.0) as f32,
            sy: tuple[4].as_f64().unwrap_or(0.0) as f32,
            dir: json_as_u64(&tuple[5]).unwrap_or(2) as u8,
            glide: tuple[6].as_f64().unwrap_or(0.0) as f32,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_view_decode_captures_edge_guard_and_edge_forget() {
        let mut apps = ViewAppearances::new();
        let msg = serde_json::json!({
            "t": "view",
            "cx": 20,
            "cy": 30,
            "rx": 7,
            "ry": 7,
            "edgeGuard": [42, 99],
            "edgeForget": [[12, 14], [13, 14]],
            "atoms": [],
            "screen": []
        });
        let view = apps.decode_view_json(&msg).expect("json view decodes");
        assert_eq!(view.cx, 20);
        assert_eq!(apps.last_edge_guard(), &[42, 99]);
        assert_eq!(apps.last_edge_forget(), &[[12, 14], [13, 14]]);
        assert_eq!(view.eye_pixel, [0.0, 0.0]);
        assert!(view.client_anim.is_none());
    }

    #[test]
    fn json_view_and_delta_decode_eye_pixel_and_client_anim() {
        let mut apps = ViewAppearances::new();
        let full = serde_json::json!({
            "t": "view",
            "cx": 20,
            "cy": 30,
            "rx": 7,
            "ry": 7,
            "wt": 100.0,
            "eyePixel": [128.0, -64.0],
            "clientAnim": [{
                "s": 100.0,
                "st": [{"t": 5.0, "e": 2, "v": [["x", 0.0, 128.0], ["y", 0.0, -64.0]]}]
            }],
            "atoms": [],
            "screen": []
        });
        let v1 = apps.decode_view_json(&full).expect("full view decodes");
        assert_eq!(v1.eye_pixel, [128.0, -64.0]);
        let anim1 = v1.client_anim.as_ref().expect("full view has client_anim");
        assert_eq!(anim1.len(), 1);
        assert_eq!(anim1[0].s, 100.0);
        assert_eq!(anim1[0].st[0].t, 5.0);
        assert_eq!(anim1[0].st[0].e, 2);

        let delta = serde_json::json!({
            "t": "view_delta",
            "cx": 20,
            "cy": 30,
            "rx": 7,
            "ry": 7,
            "wt": 102.5,
            "eyePixel": [96.0, 32.0],
            "clientAnim": [{
                "s": 102.0,
                "st": [{"t": 4.0, "e": 2, "v": [["w", 0.0, 96.0], ["z", 0.0, 32.0]]}]
            }],
            "atom_runs": null,
            "screen_runs": null,
            "atoms": [],
            "screen": []
        });
        let v2 = apps.decode_view_json(&delta).expect("delta view decodes");
        assert!(v2.is_delta);
        assert_eq!(v2.eye_pixel, [96.0, 32.0]);
        let anim2 = v2.client_anim.as_ref().expect("delta view has client_anim");
        assert_eq!(anim2[0].s, 102.0);

        let reset_delta = serde_json::json!({
            "t": "view_delta",
            "cx": 20,
            "cy": 30,
            "rx": 7,
            "ry": 7,
            "atom_runs": null,
            "screen_runs": null,
            "atoms": [],
            "screen": []
        });
        let v3 = apps
            .decode_view_json(&reset_delta)
            .expect("delta without eyePixel decodes");
        assert_eq!(v3.eye_pixel, [0.0, 0.0]);
        assert!(v3.client_anim.is_none());
    }
}
