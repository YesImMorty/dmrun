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
    pub ack_seq: Option<u32>,
    pub sight_solid_opaque: Option<String>,
    pub visible_lights: Option<Vec<super::VisibleLight>>,
    pub eye_step_frac: Option<[f32; 2]>,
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

impl DecodedView {
    /// World sprites include the integral step in their pixel offsets. Replace
    /// just that contribution on the output copy so delta slots stay intact.
    pub(super) fn with_fractional_eye(self) -> Self {
        self.with_fractional_eye_tracked().0
    }

    /// Same as [`Self::with_fractional_eye`], also returning `(index, original_row)` whenever
    /// the eye row was modified so `ViewAppearances` can share `Arc<DecodedView>` without
    /// corrupting delta pose state on subsequent frames.
    pub(super) fn with_fractional_eye_tracked(mut self) -> (Self, Option<(usize, AtomRow)>) {
        let mut unpatched = None;
        if let (Some(id), Some(step)) = (self.eye_id.or(self.mob_id), self.eye_step_frac) {
            if let Some((idx, row)) = self.atoms.iter_mut().enumerate().find(|(_, a)| a.id == id) {
                let old = row.app.step.unwrap_or_default();
                if old != step {
                    unpatched = Some((idx, row.clone()));
                    let app = Arc::make_mut(&mut row.app);
                    app.x = Some(app.x.unwrap_or_default() + (step[0] - old[0]));
                    app.y = Some(app.y.unwrap_or_default() + (step[1] - old[1]));
                    app.step = Some(step);
                }
            }
        }
        (self, unpatched)
    }

    /// Older masks may only contain turf or movable bits. Merge both
    /// without confusing the independent visibility mask (e.g. smoke).
    pub fn solid_mask(&self) -> Option<std::borrow::Cow<'_, str>> {
        let solid = self.sight_solid_opaque.as_deref().filter(|s| !s.is_empty());
        let turf = self.sight_turf_opaque.as_deref();
        if let (Some(s), Some(t)) = (solid, turf) {
            if s != t && s.len() == t.len() {
                return Some(std::borrow::Cow::Owned(
                    s.chars()
                        .zip(t.chars())
                        .map(|(a, b)| {
                            char::from_digit(
                                a.to_digit(16).unwrap_or(0) | b.to_digit(16).unwrap_or(0),
                                16,
                            )
                            .unwrap()
                        })
                        .collect(),
                ));
            }
        }
        solid.or(turf).map(std::borrow::Cow::Borrowed)
    }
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
    /// Shared snapshot returned by `decode_dmrb_frame_shared` / `decode_view_json_shared`
    /// so the live WS decoder retains the latest frame by `Arc::clone` instead of duplicating
    /// all ~1,500-2,000 `AtomRow`s and `ScreenObjRow`s into a second `Vec`.
    shared_view: Option<Arc<DecodedView>>,
    /// Original pre-`with_fractional_eye` eye atom `(index, row)` when `shared_view` was patched.
    unpatched_eye: Option<(usize, AtomRow)>,
    /// Shared empty `Arc<str>` avoiding per-row heap allocations for nameless atoms/screens.
    empty_str: Arc<str>,
    last_edge_guard: Vec<u64>,
    last_edge_forget: Vec<[i32; 2]>,
    // Reusable delta reconstruction scratch buffers (zero 4k-entry HashMap/Vec churn at 20 Hz!).
    scratch_indices: HashMap<u64, usize>,
    scratch_changed: HashMap<u64, usize>,
    scratch_atom_pool: Vec<Option<AtomRow>>,
    scratch_atom_next: Vec<AtomRow>,
    scratch_screen_pool: Vec<Option<ScreenObjRow>>,
    scratch_screen_next: Vec<ScreenObjRow>,
    scratch_poses_by_id: HashMap<u64, PoseDelta>,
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
            shared_view: None,
            unpatched_eye: None,
            empty_str: Arc::from(""),
            last_edge_guard: Vec::new(),
            last_edge_forget: Vec::new(),
            scratch_indices: HashMap::new(),
            scratch_changed: HashMap::new(),
            scratch_atom_pool: Vec::new(),
            scratch_atom_next: Vec::new(),
            scratch_screen_pool: Vec::new(),
            scratch_screen_next: Vec::new(),
            scratch_poses_by_id: HashMap::new(),
        }
    }

    #[inline]
    pub(crate) fn empty_arc_str(&self) -> Arc<str> {
        Arc::clone(&self.empty_str)
    }

    #[inline]
    fn intern_opt_str(&self, s: &str) -> Arc<str> {
        if s.is_empty() {
            Arc::clone(&self.empty_str)
        } else {
            Arc::from(s)
        }
    }

    pub fn current_atoms(&self) -> &[AtomRow] {
        if let Some(ref shared) = self.shared_view {
            &shared.atoms
        } else {
            &self.current_atoms
        }
    }

    pub fn current_screen(&self) -> &[ScreenObjRow] {
        if let Some(ref shared) = self.shared_view {
            &shared.screen
        } else {
            &self.current_screen
        }
    }

    /// Borrow a layer slot without bumping and immediately dropping its `Arc` refcount.
    #[inline]
    pub(crate) fn get_layer_slot_ref(&self, slot: usize) -> Result<&App, DeltaError> {
        self.layers
            .get(slot)
            .and_then(|s| s.as_deref())
            .ok_or(DeltaError::UnknownLayerSlot(slot))
    }

    /// Materialize owned `current_atoms` / `current_screen` when transitioning from shared mode
    /// back to an owned-Vec mutation path.
    fn materialize_owned_from_shared(&mut self) {
        if let Some(shared) = self.shared_view.take() {
            self.current_atoms = shared.atoms.clone();
            if let Some((idx, orig)) = self.unpatched_eye.take() {
                if idx < self.current_atoms.len() {
                    self.current_atoms[idx] = orig;
                }
            }
            self.current_screen = shared.screen.clone();
        }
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
        self.shared_view = None;
        self.unpatched_eye = None;
        self.atom_ids.clear();
        self.atom_ids.extend(atoms.iter().map(|a| a.id));
        self.screen_ids.clear();
        self.screen_ids.extend(screen.iter().map(|s| s.id));
        self.current_atoms = atoms;
        self.current_screen = screen;
    }

    /// Build next `(atoms, screen)` rows directly from the current state (shared or owned)
    /// in a single pass using direct `OrderRun` slicing without building a full HashMap over
    /// all ~2,000 unchanged atoms or doing a second `to_vec()` clone.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_delta_rows_direct(
        &mut self,
        atom_runs: Option<&Option<Vec<OrderRun>>>,
        atom_order: &[u64],
        changed_atoms: Vec<AtomRow>,
        poses: &[PoseDelta],
        screen_runs: Option<&Option<Vec<OrderRun>>>,
        screen_order: &[u64],
        changed_screen: Vec<ScreenObjRow>,
    ) -> Result<(Vec<AtomRow>, Vec<ScreenObjRow>), DeltaError> {
        let (prev_atoms, prev_screen): (&[AtomRow], &[ScreenObjRow]) =
            if let Some(ref shared) = self.shared_view {
                (&shared.atoms, &shared.screen)
            } else {
                (&self.current_atoms, &self.current_screen)
            };
        let unpatched = self
            .unpatched_eye
            .as_ref()
            .map(|(idx, row)| (*idx, row));

        let mut next_atoms = reconstruct_rows_direct_runs(
            prev_atoms,
            unpatched,
            atom_runs,
            atom_order,
            changed_atoms,
            &mut self.scratch_changed,
            &mut self.scratch_indices,
        )?;
        apply_poses_in_place(&mut next_atoms, poses, &mut self.scratch_poses_by_id);

        let next_screen = reconstruct_rows_direct_runs(
            prev_screen,
            None,
            screen_runs,
            screen_order,
            changed_screen,
            &mut self.scratch_changed,
            &mut self.scratch_indices,
        )?;

        Ok((next_atoms, next_screen))
    }

    /// Commit a freshly constructed `DecodedView` into shared `Arc<DecodedView>` storage
    /// (zero extra clone of `atoms` or `screen`!), applying `with_fractional_eye_tracked`
    /// while preserving any unpatched eye row for future deltas.
    pub(crate) fn commit_shared_view(&mut self, view: DecodedView) -> Arc<DecodedView> {
        self.atom_ids.clear();
        self.atom_ids.extend(view.atoms.iter().map(|a| a.id));
        self.screen_ids.clear();
        self.screen_ids.extend(view.screen.iter().map(|s| s.id));
        let (patched, unpatched) = view.with_fractional_eye_tracked();
        let arc = Arc::new(patched);
        self.current_atoms.clear();
        self.current_screen.clear();
        self.shared_view = Some(Arc::clone(&arc));
        self.unpatched_eye = unpatched;
        arc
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
        self.materialize_owned_from_shared();
        if !matches!(atom_runs, Some(None)) {
            self.atom_ids = expand_order(&self.atom_ids, atom_runs, atom_order)?;
        }
        if !matches!(screen_runs, Some(None)) {
            self.screen_ids = expand_order(&self.screen_ids, screen_runs, screen_order)?;
        }
        apply_owned_rows_with_scratch(
            &mut self.current_atoms,
            changed_atoms,
            &self.atom_ids,
            &mut self.scratch_indices,
            &mut self.scratch_atom_pool,
            &mut self.scratch_atom_next,
        )?;
        apply_poses_in_place(&mut self.current_atoms, poses, &mut self.scratch_poses_by_id);
        apply_owned_rows_with_scratch(
            &mut self.current_screen,
            changed_screen,
            &self.screen_ids,
            &mut self.scratch_indices,
            &mut self.scratch_screen_pool,
            &mut self.scratch_screen_next,
        )?;
        Ok(())
    }

    /// Decode a raw JSON `"view"` or `"view_delta"` message into a shared `Arc<DecodedView>`,
    /// avoiding redundant deep clones of `current_atoms` and `current_screen` between the
    /// protocol accumulator and the render thread.
    pub fn decode_view_json_shared(&mut self, msg: &Value) -> Result<Arc<DecodedView>, DeltaError> {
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

        let (atom_runs, atom_order, screen_runs, screen_order) = if !is_delta {
            if ac {
                for slot in &mut self.slots {
                    *slot = None;
                }
                for layer in &mut self.layers {
                    *layer = None;
                }
            }
            (None, Vec::new(), None, Vec::new())
        } else {
            let ar = parse_order_runs_field(msg.get("atom_runs"))?;
            let ao = parse_u64_array(msg.get("atom_order"));
            let sr = parse_order_runs_field(msg.get("screen_runs"))?;
            let so = parse_u64_array(msg.get("screen_order"));
            (ar, ao, sr, so)
        };

        let mut decoded_atoms = Vec::with_capacity(raw_atoms.len());
        for row in raw_atoms {
            decoded_atoms.push(self.decode_atom_row(row, ac)?);
        }
        let mut decoded_screen = Vec::with_capacity(raw_screen.len());
        for row in raw_screen {
            decoded_screen.push(self.decode_screen_row(row, ac)?);
        }

        let (atoms, screen) = if !is_delta {
            (decoded_atoms, decoded_screen)
        } else {
            let poses = parse_poses(msg.get("poses"))?;
            self.build_delta_rows_direct(
                atom_runs.as_ref(),
                &atom_order,
                decoded_atoms,
                &poses,
                screen_runs.as_ref(),
                &screen_order,
                decoded_screen,
            )?
        };

        let view = self.finish_json_decoded_view(msg, is_delta, atoms, screen);
        Ok(self.commit_shared_view(view))
    }

    /// Decode a raw JSON `"view"` or `"view_delta"` message in wire order, updating
    /// internal appearance/layer dictionaries and returning the reconstructed view.
    pub fn decode_view_json(&mut self, msg: &Value) -> Result<DecodedView, DeltaError> {
        self.materialize_owned_from_shared();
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
            if !matches!(atom_runs, Some(None)) {
                self.atom_ids = expand_order(&self.atom_ids, atom_runs.as_ref(), &atom_order)?;
            }

            let screen_runs = parse_order_runs_field(msg.get("screen_runs"))?;
            let screen_order = parse_u64_array(msg.get("screen_order"));
            if !matches!(screen_runs, Some(None)) {
                self.screen_ids =
                    expand_order(&self.screen_ids, screen_runs.as_ref(), &screen_order)?;
            }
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
            apply_owned_rows_with_scratch(
                &mut self.current_atoms,
                decoded_atoms,
                &self.atom_ids,
                &mut self.scratch_indices,
                &mut self.scratch_atom_pool,
                &mut self.scratch_atom_next,
            )?;
            let poses = parse_poses(msg.get("poses"))?;
            apply_poses_in_place(&mut self.current_atoms, &poses, &mut self.scratch_poses_by_id);
            apply_owned_rows_with_scratch(
                &mut self.current_screen,
                decoded_screen,
                &self.screen_ids,
                &mut self.scratch_indices,
                &mut self.scratch_screen_pool,
                &mut self.scratch_screen_next,
            )?;
        }

        let atoms = self.current_atoms.clone();
        let screen = self.current_screen.clone();
        Ok(self
            .finish_json_decoded_view(msg, is_delta, atoms, screen)
            .with_fractional_eye())
    }

    fn finish_json_decoded_view(
        &mut self,
        msg: &Value,
        is_delta: bool,
        atoms: Vec<AtomRow>,
        screen: Vec<ScreenObjRow>,
    ) -> DecodedView {
        let edge_guard = parse_u64_array(msg.get("edgeGuard"));
        let edge_forget = parse_edge_forget(msg.get("edgeForget"));
        self.set_edge_updates(edge_guard, edge_forget);

        let eye_step_frac = msg
            .get("eyeStepFrac")
            .and_then(|v| serde_json::from_value::<[f32; 2]>(v.clone()).ok())
            .filter(|p| p.iter().all(|x| x.is_finite()))
            .map(|p| p.map(|x| x / 16.));
        let visible_lights = msg.get("lights").and_then(Value::as_array).map(|ls| {
            ls.iter()
                .take(64)
                .filter_map(|v| {
                    let value = if let Some(a) = v.as_array().filter(|a| a.len() == 9) {
                        serde_json::json!([a[0], a[1], a[2], a[3], &a[4..7], a[7], a[8]])
                    } else {
                        v.clone()
                    };
                    serde_json::from_value::<super::VisibleLight>(value).ok()
                })
                .filter(super::VisibleLight::valid)
                .collect()
        });
        let eye_step = msg
            .get("eyeStep")
            .and_then(Value::as_array)
            .and_then(|arr| Some([arr.first()?.as_f64()? as f32, arr.get(1)?.as_f64()? as f32]));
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

        DecodedView {
            is_delta,
            mob_id: msg.get("mobId").and_then(json_as_u64),
            eye_id: msg.get("eyeId").and_then(json_as_u64),
            ack_seq: msg
                .get("ackSeq")
                .and_then(json_as_u64)
                .and_then(|x| u32::try_from(x).ok()),
            sight_solid_opaque: msg
                .get("sightSolidOpaque")
                .and_then(Value::as_str)
                .filter(|s| s.len() <= 16384 && s.bytes().all(|c| c.is_ascii_hexdigit()))
                .map(str::to_owned),
            visible_lights,
            eye_step_frac,
            eye_step: eye_step_frac.or(eye_step),
            eye_pixel,
            client_anim,
            eye_glide: msg
                .get("eyeGlide")
                .and_then(Value::as_f64)
                .map(|v| v as f32),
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
            atoms,
            screen,
        }
    }

    fn decode_atom_row(&mut self, row: &Value, ac: bool) -> Result<AtomRow, DeltaError> {
        let arr = row
            .as_array()
            .ok_or(DeltaError::InvalidMessage("atom row must be an array"))?;
        if arr.len() < 6 {
            return Err(DeltaError::InvalidMessage("atom row shorter than 6 fields"));
        }
        let id = json_as_u64(&arr[0]).ok_or(DeltaError::InvalidMessage("atom row missing id"))?;
        let x = json_as_i64(&arr[1]).unwrap_or(0) as i32;
        let y = json_as_i64(&arr[2]).unwrap_or(0) as i32;
        let rank = json_as_u64(&arr[3]).unwrap_or(0) as u8;
        let name = self.intern_opt_str(arr[4].as_str().unwrap_or(""));
        let mut app = if ac {
            self.resolve_appearance(&arr[5])?
        } else {
            Arc::new(parse_app_value(&arr[5])?)
        };
        if let Some(d) = arr
            .get(12)
            .and_then(|v| v.as_bool().or_else(|| v.as_i64().map(|n| n != 0)))
        {
            Arc::make_mut(&mut app).density = Some(d);
        }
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
        let id = json_as_u64(&arr[0]).ok_or(DeltaError::InvalidMessage("screen row missing id"))?;
        let screen_loc = self.intern_opt_str(arr[1].as_str().unwrap_or(""));
        let name = self.intern_opt_str(arr[2].as_str().unwrap_or(""));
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
            Arc::new(self.resolve_layered_app_object(raw_app)?)
        } else {
            Arc::new(parse_app_value(raw_app)?)
        };

        self.slots[slot] = Some(Arc::clone(&app));
        Ok(app)
    }

    fn resolve_layered_app_object(&mut self, raw_app: &Value) -> Result<App, DeltaError> {
        let obj = raw_app.as_object().ok_or(DeltaError::InvalidMessage(
            "layered appearance must be object",
        ))?;
        // Preserve wire key order (`serde_json` `preserve_order` feature) so layer
        // slot redefinitions in `"o"` / `"u"` resolve identically to JS `Object.keys(app)`.
        let mut fields = serde_json::Map::with_capacity(obj.len());
        let (mut overlays, mut underlays) = (None, None);
        for (key, val) in obj {
            if matches!(key.as_str(), "o" | "u") && val.is_array() {
                let mut layers = Vec::new();
                for item in val.as_array().unwrap() {
                    layers.push((*self.resolve_layer(item)?).clone());
                }
                if key == "o" {
                    overlays = Some(layers);
                } else {
                    underlays = Some(layers);
                }
            } else {
                fields.insert(key.clone(), val.clone());
            }
        }
        let mut app: App = serde_json::from_value(Value::Object(fields))
            .map_err(|e| DeltaError::ParseApp(e.to_string()))?;
        if overlays.is_some() {
            app.o = overlays;
        }
        if underlays.is_some() {
            app.u = underlays;
        }
        Ok(app)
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
    use dmrun_client_core::view_delta::{self, OrderError};
    // Keep Native's named Range fields at the wire boundary.
    let converted = runs.and_then(Option::as_ref).map(|runs| {
        runs.iter()
            .map(|run| match *run {
                OrderRun::Id(id) => view_delta::OrderRun::Id(id),
                OrderRun::Range { start, len } => view_delta::OrderRun::Range(start, len),
            })
            .collect::<Vec<_>>()
    });
    view_delta::resolve_order(previous, runs.map(|_| converted.as_deref()), legacy).map_err(
        |error| match error {
            OrderError::InvalidRange {
                start,
                len,
                previous_len,
            } => DeltaError::InvalidOrderRange {
                start,
                len,
                previous_len,
            },
            OrderError::TooLarge => DeltaError::InvalidMessage("view order too large"),
        },
    )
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
    // Compatibility path for callers that retain their previous slice. Clone
    // only rows present in the requested output, never dropped or replaced rows.
    let by_id: HashMap<_, _> = previous
        .iter()
        .chain(&changes)
        .map(|r| (r.object_id(), r))
        .collect();
    order
        .iter()
        .map(|id| {
            by_id
                .get(id)
                .copied()
                .cloned()
                .ok_or(DeltaError::UnknownObjectId(*id))
        })
        .collect()
}

/// Single-pass direct `OrderRun` row reconstruction reading from an immutable previous slice
/// (typically held inside `Arc<DecodedView>`) without hashing unchanged ranges or staging
/// through an intermediate pool + second `to_vec()` copy.
#[allow(clippy::too_many_arguments)]
fn reconstruct_rows_direct_runs<T: HasObjectId + Clone>(
    prev: &[T],
    unpatched: Option<(usize, &T)>,
    runs: Option<&Option<Vec<OrderRun>>>,
    legacy: &[u64],
    changes: Vec<T>,
    scratch_changed: &mut HashMap<u64, usize>,
    scratch_indices: &mut HashMap<u64, usize>,
) -> Result<Vec<T>, DeltaError> {
    use dmrun_client_core::view_delta::MAX_ORDER_IDS;

    #[inline]
    fn prev_at<'a, T>(prev: &'a [T], unpatched: Option<(usize, &'a T)>, idx: usize) -> &'a T {
        if let Some((ui, row)) = unpatched {
            if idx == ui {
                return row;
            }
        }
        &prev[idx]
    }

    match runs {
        Some(None) => {
            if prev.len() > MAX_ORDER_IDS {
                return Err(DeltaError::InvalidMessage("view order too large"));
            }
            if changes.is_empty() {
                let mut out = prev.to_vec();
                if let Some((ui, row)) = unpatched {
                    if ui < out.len() {
                        out[ui] = row.clone();
                    }
                }
                return Ok(out);
            }
            if changes.len() <= 16 {
                let mut dedup: Vec<T> = Vec::with_capacity(changes.len());
                for ch in changes {
                    let cid = ch.object_id();
                    if let Some(existing) = dedup.iter_mut().find(|r| r.object_id() == cid) {
                        *existing = ch;
                    } else {
                        dedup.push(ch);
                    }
                }
                let mut out: Vec<T> = Vec::with_capacity(prev.len());
                for i in 0..prev.len() {
                    let row = prev_at(prev, unpatched, i);
                    let rid = row.object_id();
                    if let Some(ch) = dedup.iter().find(|r| r.object_id() == rid) {
                        out.push(ch.clone());
                    } else {
                        out.push(row.clone());
                    }
                }
                return Ok(out);
            }
            scratch_changed.clear();
            let mut changed_pool: Vec<Option<T>> = Vec::with_capacity(changes.len());
            for (idx, row) in changes.into_iter().enumerate() {
                scratch_changed.insert(row.object_id(), idx);
                changed_pool.push(Some(row));
            }
            let changed_len = changed_pool.len();
            let mut out: Vec<T> = Vec::with_capacity(prev.len());
            for i in 0..prev.len() {
                let row = prev_at(prev, unpatched, i);
                if let Some(slot) = scratch_changed.get_mut(&row.object_id()) {
                    let picked = if *slot >= changed_len {
                        out[*slot - changed_len].clone()
                    } else {
                        changed_pool[*slot].take().unwrap()
                    };
                    *slot = changed_len + out.len();
                    out.push(picked);
                } else {
                    out.push(row.clone());
                }
            }
            scratch_changed.clear();
            Ok(out)
        }
        Some(Some(run_list)) => {
            let mut total = 0usize;
            for &run in run_list {
                let len = match run {
                    OrderRun::Id(_) => 1,
                    OrderRun::Range { start, len } => {
                        if len == 0 || len > prev.len().saturating_sub(start) {
                            return Err(DeltaError::InvalidOrderRange {
                                start,
                                len,
                                previous_len: prev.len(),
                            });
                        }
                        len
                    }
                };
                total = total
                    .checked_add(len)
                    .filter(|&n| n <= MAX_ORDER_IDS)
                    .ok_or(DeltaError::InvalidMessage("view order too large"))?;
            }

            scratch_changed.clear();
            let mut changed_pool: Vec<Option<T>> = Vec::with_capacity(changes.len());
            for (idx, row) in changes.into_iter().enumerate() {
                scratch_changed.insert(row.object_id(), idx);
                changed_pool.push(Some(row));
            }
            let changed_len = changed_pool.len();

            // Fast check: only build `scratch_indices` over `prev` if some `OrderRun::Id`
            // references an existing row from `prev` rather than a newly supplied `changed` row.
            let mut need_prev_index = false;
            for &run in run_list {
                if let OrderRun::Id(id) = run {
                    if !scratch_changed.contains_key(&id) {
                        need_prev_index = true;
                        break;
                    }
                }
            }
            if need_prev_index {
                scratch_indices.clear();
                if scratch_indices.capacity() < prev.len() {
                    scratch_indices.reserve(prev.len() - scratch_indices.capacity());
                }
                for (i, row) in prev.iter().enumerate() {
                    scratch_indices.insert(row.object_id(), i);
                }
                for &run in run_list {
                    if let OrderRun::Id(id) = run {
                        if !scratch_changed.contains_key(&id) && !scratch_indices.contains_key(&id)
                        {
                            scratch_indices.clear();
                            scratch_changed.clear();
                            return Err(DeltaError::UnknownObjectId(id));
                        }
                    }
                }
            }

            let mut out: Vec<T> = Vec::new();
            out.try_reserve_exact(total)
                .map_err(|_| DeltaError::InvalidMessage("view order too large"))?;
            for &run in run_list {
                match run {
                    OrderRun::Id(id) => {
                        if let Some(slot) = scratch_changed.get_mut(&id) {
                            let picked = if *slot >= changed_len {
                                out[*slot - changed_len].clone()
                            } else {
                                changed_pool[*slot].take().unwrap()
                            };
                            *slot = changed_len + out.len();
                            out.push(picked);
                        } else {
                            let pi = scratch_indices[&id];
                            out.push(prev_at(prev, unpatched, pi).clone());
                        }
                    }
                    OrderRun::Range { start, len } => {
                        let range_has_unpatched = unpatched
                            .is_some_and(|(ui, _)| ui >= start && ui < start + len);
                        if scratch_changed.is_empty() && !range_has_unpatched {
                            out.extend_from_slice(&prev[start..start + len]);
                        } else {
                            for i in start..start + len {
                                let row = prev_at(prev, unpatched, i);
                                if !scratch_changed.is_empty() {
                                    if let Some(slot) = scratch_changed.get_mut(&row.object_id()) {
                                        let picked = if *slot >= changed_len {
                                            out[*slot - changed_len].clone()
                                        } else {
                                            changed_pool[*slot].take().unwrap()
                                        };
                                        *slot = changed_len + out.len();
                                        out.push(picked);
                                        continue;
                                    }
                                }
                                out.push(row.clone());
                            }
                        }
                    }
                }
            }
            scratch_changed.clear();
            if need_prev_index {
                scratch_indices.clear();
            }
            Ok(out)
        }
        None => {
            if legacy.len() > MAX_ORDER_IDS {
                return Err(DeltaError::InvalidMessage("view order too large"));
            }
            scratch_indices.clear();
            let total_entries = prev.len().saturating_add(changes.len());
            if scratch_indices.capacity() < total_entries {
                scratch_indices.reserve(total_entries - scratch_indices.capacity());
            }
            for (i, row) in prev.iter().enumerate() {
                scratch_indices.insert(row.object_id(), i);
            }
            let prev_len = prev.len();
            let mut changed_pool: Vec<Option<T>> = Vec::with_capacity(changes.len());
            for (j, row) in changes.into_iter().enumerate() {
                scratch_indices.insert(row.object_id(), prev_len + j);
                changed_pool.push(Some(row));
            }
            for id in legacy {
                if !scratch_indices.contains_key(id) {
                    scratch_indices.clear();
                    return Err(DeltaError::UnknownObjectId(*id));
                }
            }
            let combined_len = prev_len + changed_pool.len();
            let mut out: Vec<T> = Vec::new();
            out.try_reserve_exact(legacy.len())
                .map_err(|_| DeltaError::InvalidMessage("view order too large"))?;
            for id in legacy {
                let slot = scratch_indices.get_mut(id).unwrap();
                let picked = if *slot >= combined_len {
                    out[*slot - combined_len].clone()
                } else if *slot < prev_len {
                    prev_at(prev, unpatched, *slot).clone()
                } else {
                    let row = changed_pool[*slot - prev_len].take().unwrap();
                    *slot = combined_len + out.len();
                    row
                };
                out.push(picked);
            }
            scratch_indices.clear();
            Ok(out)
        }
    }
}

fn apply_owned_rows_with_scratch<T: HasObjectId + Clone>(
    previous: &mut Vec<T>,
    changes: Vec<T>,
    order: &[u64],
    indices: &mut HashMap<u64, usize>,
    pool: &mut Vec<Option<T>>,
    next: &mut Vec<T>,
) -> Result<(), DeltaError> {
    // Most pose-only and small in-place appearance deltas preserve row order.
    let same_order = previous.len() == order.len()
        && previous
            .iter()
            .zip(order)
            .all(|(r, &id)| r.object_id() == id);
    if same_order {
        if changes.is_empty() {
            return Ok(());
        }
        if changes.len() <= 16 {
            // Deduplicate `changes` keeping the last row per ID (matches HashMap::insert).
            let mut dedup: Vec<T> = Vec::with_capacity(changes.len());
            for ch in changes {
                let cid = ch.object_id();
                if let Some(existing) = dedup.iter_mut().find(|r| r.object_id() == cid) {
                    *existing = ch;
                } else {
                    dedup.push(ch);
                }
            }
            for row in previous.iter_mut() {
                let rid = row.object_id();
                if let Some(ch) = dedup.iter().find(|r| r.object_id() == rid) {
                    *row = ch.clone();
                }
            }
            return Ok(());
        }
    }
    // Index before draining so malformed frames leave the previous rows intact.
    indices.clear();
    let total_entries = previous.len().saturating_add(changes.len());
    if indices.capacity() < total_entries {
        indices.reserve(total_entries - indices.capacity());
    }
    for (i, row) in previous.iter().chain(&changes).enumerate() {
        indices.insert(row.object_id(), i);
    }
    for id in order {
        if !indices.contains_key(id) {
            indices.clear();
            return Err(DeltaError::UnknownObjectId(*id));
        }
    }
    pool.clear();
    if pool.capacity() < total_entries {
        pool.reserve(total_entries - pool.capacity());
    }
    pool.extend(previous.drain(..).chain(changes).map(Some));
    next.clear();
    if next.capacity() < order.len() {
        next.reserve(order.len() - next.capacity());
    }
    let pool_len = pool.len();
    for id in order {
        let i = indices.get_mut(id).unwrap();
        let row = if *i >= pool_len {
            next[*i - pool_len].clone()
        } else {
            pool[*i].take().unwrap()
        };
        *i = pool_len + next.len();
        next.push(row);
    }
    pool.clear();
    indices.clear();
    std::mem::swap(previous, next);
    next.clear();
    Ok(())
}

#[cfg(test)]
fn apply_owned_rows<T: HasObjectId + Clone>(
    previous: &mut Vec<T>,
    changes: Vec<T>,
    order: &[u64],
) -> Result<Vec<T>, DeltaError> {
    let mut indices = HashMap::new();
    let mut pool = Vec::new();
    let mut next = Vec::new();
    apply_owned_rows_with_scratch(previous, changes, order, &mut indices, &mut pool, &mut next)?;
    Ok(std::mem::take(previous))
}

fn apply_poses_in_place(
    atoms: &mut [AtomRow],
    poses: &[PoseDelta],
    by_id: &mut HashMap<u64, PoseDelta>,
) {
    if poses.is_empty() {
        return;
    }
    let apply_one = |row: &mut AtomRow, p: PoseDelta| {
        let pose = dmrun_client_core::view_delta::apply_pose_delta(
            dmrun_client_core::Pose {
                pixel_x: row.app.x,
                pixel_y: row.app.y,
                step: row.app.step,
                ..Default::default()
            },
            p,
        );
        let app = Arc::make_mut(&mut row.app);
        app.d = Some(pose.dir);
        app.step = pose.step;
        app.x = pose.pixel_x;
        app.y = pose.pixel_y;
        row.x = pose.x;
        row.y = pose.y;
        row.glide = pose.glide;
    };
    if poses.len() <= 8 {
        for row in atoms.iter_mut() {
            if let Some(&p) = poses.iter().rfind(|p| p.id == row.id) {
                apply_one(row, p);
            }
        }
        return;
    }
    by_id.clear();
    for &p in poses {
        by_id.insert(p.id, p);
    }
    for row in atoms.iter_mut() {
        if let Some(&p) = by_id.get(&row.id) {
            apply_one(row, p);
        }
    }
    by_id.clear();
}

/// Apply compact `PoseDelta` movement updates to unchanged appearances, preserving
/// base `pixel_x` / `pixel_y` relative to previous `step`, matching `applyPoses`
/// in `client/src/view-delta.ts`.
pub fn apply_poses(mut atoms: Vec<AtomRow>, poses: &[PoseDelta]) -> Vec<AtomRow> {
    let mut by_id = HashMap::new();
    apply_poses_in_place(&mut atoms, poses, &mut by_id);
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

    #[test]
    fn apply_owned_rows_in_place_small_changes_and_linear_poses_match_general_path() {
        let mk_atom = |id: u64, x: i32, y: i32, name: &str| AtomRow {
            id,
            x,
            y,
            rank: 1,
            name: name.into(),
            app: Arc::new(App::default()),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        };
        let initial = vec![
            mk_atom(1, 1, 1, "a"),
            mk_atom(2, 2, 2, "b"),
            mk_atom(3, 3, 3, "c"),
            mk_atom(4, 4, 4, "d"),
        ];
        // Duplicate change for ID 2: last entry ("b_final") must win just like HashMap::insert!
        let changes = vec![
            mk_atom(2, 2, 2, "b_mid"),
            mk_atom(2, 2, 2, "b_final"),
            mk_atom(4, 4, 4, "d_new"),
        ];
        let order = [1, 2, 3, 4];
        let general = apply_rows(&initial, changes.clone(), &order).unwrap();
        let mut owned_prev = initial;
        let fast = apply_owned_rows(&mut owned_prev, changes, &order).unwrap();
        assert_eq!(fast.len(), general.len());
        for (a, b) in fast.iter().zip(&general) {
            assert_eq!(a.id, b.id);
            assert_eq!(a.name, b.name);
        }
        assert_eq!(fast[1].name.as_ref(), "b_final");
        assert_eq!(fast[3].name.as_ref(), "d_new");

        // Linear <= 8 poses path: duplicate pose for ID 3 must apply last pose cleanly.
        let poses = vec![
            PoseDelta {
                id: 3,
                x: 5,
                y: 6,
                dir: 2,
                glide: 8.0,
                sx: 0.0,
                sy: 0.0,
            },
            PoseDelta {
                id: 3,
                x: 7,
                y: 8,
                dir: 4,
                glide: 12.0,
                sx: 4.0,
                sy: -2.0,
            },
        ];
        let posed = apply_poses(fast, &poses);
        assert_eq!((posed[2].x, posed[2].y, posed[2].app.d), (7, 8, Some(4)));
        assert_eq!(posed[2].glide, Some(12.0));
        assert_eq!(posed[2].app.step, Some([4.0, -2.0]));
    }

    #[test]
    fn view_appearances_reuses_scratch_buffers_across_order_changing_deltas() {
        let mut state = ViewAppearances::new();
        let full = serde_json::json!({
            "t": "view",
            "cx": 10, "cy": 10, "rx": 5, "ry": 5,
            "atoms": [
                [1, 10, 10, 0, "a", { "i": "turf.dmi" }],
                [2, 11, 10, 0, "b", { "i": "turf.dmi" }],
                [3, 12, 10, 2, "ghost", { "i": "mob.dmi" }]
            ],
            "screen": [
                [100, "1,1", "hud1", { "i": "turf.dmi" }]
            ]
        });
        let v1 = state.decode_view_json(&full).expect("full view");
        assert_eq!(v1.atoms.len(), 3);

        // Order-changing delta drops id=1, adds id=4, and moves id=3 via poses.
        let d1 = serde_json::json!({
            "t": "view_delta",
            "cx": 11, "cy": 10, "rx": 5, "ry": 5,
            "atom_order": [2, 3, 4],
            "atoms": [[4, 13, 10, 0, "d", { "i": "turf.dmi" }]],
            "poses": [[3, 13, 10, 0.0, 0.0, 4, 8.0]],
            "screen_order": [100],
            "screen": []
        });
        let v2 = state.decode_view_json(&d1).expect("delta 1");
        let ids2: Vec<u64> = v2.atoms.iter().map(|a| a.id).collect();
        assert_eq!(ids2, vec![2, 3, 4]);
        assert_eq!((v2.atoms[1].x, v2.atoms[1].app.d), (13, Some(4)));
        assert!(state.scratch_indices.capacity() > 0);
        assert!(state.scratch_atom_pool.capacity() > 0);
        let idx_cap = state.scratch_indices.capacity();

        // Second order-changing delta reuses existing scratch capacity without reallocating!
        let d2 = serde_json::json!({
            "t": "view_delta",
            "cx": 12, "cy": 10, "rx": 5, "ry": 5,
            "atom_order": [4, 2, 3],
            "atoms": [],
            "poses": [[3, 14, 10, 2.0, -1.0, 4, 8.0]],
            "screen_order": [100],
            "screen": []
        });
        let v3 = state.decode_view_json(&d2).expect("delta 2");
        let ids3: Vec<u64> = v3.atoms.iter().map(|a| a.id).collect();
        assert_eq!(ids3, vec![4, 2, 3]);
        assert_eq!(v3.atoms[2].x, 14);
        assert_eq!(v3.atoms[2].app.step, Some([2.0, -1.0]));
        assert_eq!(state.scratch_indices.capacity(), idx_cap);
    }

    #[test]
    fn shared_arc_delta_row_sharing_preserves_exact_decoded_view_equality() {
        use crate::protocol::binary::{
            DmrbAppRef, DmrbAtomSpec, DmrbFrameSpec, DmrbOrderSpec, DmrbScreenSpec,
            decode_dmrb_frame, decode_dmrb_frame_shared, encode_dmrb_frame,
        };

        let floor_app = App {
            i: Some("icons/turf/floors.dmi".into()),
            s: Some("floor".into()),
            p: Some(-4),
            l: Some(2.0),
            ..Default::default()
        };
        let mob_app = App {
            i: Some("icons/mob/human.dmi".into()),
            s: Some("human".into()),
            d: Some(2),
            p: Some(-4),
            l: Some(4.0),
            x: Some(0.0),
            y: Some(0.0),
            ..Default::default()
        };
        let hud_app = App {
            i: Some("icons/hud.dmi".into()),
            s: Some("btn".into()),
            p: Some(20),
            ..Default::default()
        };

        let mk_atom_spec = |id: u64, x: i32, y: i32, rank: u8, name: &str, app: App| DmrbAtomSpec {
            id,
            x,
            y,
            rank,
            name: name.into(),
            app: DmrbAppRef::Inline(app),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        };

        // Frame 1: Full DMRB with 4 atoms + 1 screen object.
        let full_spec = DmrbFrameSpec {
            is_delta: false,
            cx: 10,
            cy: 10,
            cz: Some(2),
            rx: 7,
            ry: 7,
            wt: Some(50.0),
            tl: 0.5,
            pipeline: true,
            mob_id: Some(100),
            eye_id: Some(100),
            atoms: vec![
                mk_atom_spec(1, 9, 10, 0, "", floor_app.clone()),
                mk_atom_spec(2, 10, 10, 0, "floor", floor_app.clone()),
                mk_atom_spec(3, 11, 10, 0, "floor", floor_app.clone()),
                mk_atom_spec(100, 10, 10, 2, "Crew", mob_app.clone()),
            ],
            screen: vec![DmrbScreenSpec {
                id: 9001,
                screen_loc: "1,1".into(),
                name: "hud".into(),
                app: DmrbAppRef::Inline(hud_app.clone()),
            }],
            ..Default::default()
        };
        let full_pkt = encode_dmrb_frame(&full_spec, false).unwrap();

        // Frame 2: Delta step east: drops id=1, keeps range [1..3] (ids 2,3,100), adds id=4,
        // updates id=100 via PoseDelta, omits screen (unchanged!).
        let delta_spec = DmrbFrameSpec {
            is_delta: true,
            cx: 11,
            cy: 10,
            cz: Some(2),
            rx: 7,
            ry: 7,
            wt: Some(50.5),
            tl: 0.5,
            pipeline: true,
            mob_id: Some(100),
            eye_id: Some(100),
            atoms: vec![mk_atom_spec(4, 12, 10, 0, "", floor_app.clone())],
            poses: vec![PoseDelta {
                id: 100,
                x: 11,
                y: 10,
                sx: 0.0,
                sy: 0.0,
                dir: 4,
                glide: 8.0,
            }],
            atom_order: DmrbOrderSpec::Runs(vec![
                OrderRun::Range { start: 1, len: 3 },
                OrderRun::Id(4),
            ]),
            screen_order: DmrbOrderSpec::Unchanged,
            ..Default::default()
        };
        let delta_pkt = encode_dmrb_frame(&delta_spec, false).unwrap();

        let mut owned_apps = ViewAppearances::new();
        let mut shared_apps = ViewAppearances::new();

        let owned_v1 = decode_dmrb_frame(&full_pkt, &mut owned_apps).unwrap();
        let shared_v1 = decode_dmrb_frame_shared(&full_pkt, &mut shared_apps).unwrap();
        assert_eq!(owned_v1.atoms, shared_v1.atoms);
        assert_eq!(owned_v1.screen, shared_v1.screen);

        let owned_v2 = decode_dmrb_frame(&delta_pkt, &mut owned_apps).unwrap();
        let shared_v2 = decode_dmrb_frame_shared(&delta_pkt, &mut shared_apps).unwrap();
        assert_eq!(owned_v2.atoms, shared_v2.atoms);
        assert_eq!(owned_v2.screen, shared_v2.screen);
        assert_eq!(owned_v2.eye_step_frac, shared_v2.eye_step_frac);
        // Unchanged atoms & screen share exact Arc<App> and Arc<str> allocations across deltas!
        assert!(Arc::ptr_eq(&shared_v1.atoms[1].app, &shared_v2.atoms[0].app));
        assert!(Arc::ptr_eq(&shared_v1.atoms[1].name, &shared_v2.atoms[0].name));
        assert!(Arc::ptr_eq(&shared_v1.screen[0].app, &shared_v2.screen[0].app));
        assert!(Arc::ptr_eq(
            &shared_v1.screen[0].screen_loc,
            &shared_v2.screen[0].screen_loc
        ));
        // Empty names share the interned empty Arc<str> (0 heap allocs for nameless turfs!).
        assert!(Arc::ptr_eq(&shared_v1.atoms[0].name, &shared_v2.atoms[3].name));

        // JSON shared vs owned delta parity as well.
        let mut json_owned = ViewAppearances::new();
        let mut json_shared = ViewAppearances::new();
        let j_full = serde_json::json!({
            "t": "view",
            "cx": 10, "cy": 10, "rx": 5, "ry": 5,
            "mobId": 10, "eyeId": 10, "eyeStepFrac": [8.0, 0.0],
            "atoms": [
                [1, 9, 10, 0, "", { "i": "t.dmi" }],
                [2, 10, 10, 0, "floor", { "i": "t.dmi" }],
                [10, 10, 10, 2, "mob", { "i": "m.dmi", "x": 0.0, "y": 0.0 }]
            ],
            "screen": [[50, "1,1", "btn", { "i": "h.dmi" }]]
        });
        let j_delta = serde_json::json!({
            "t": "view_delta",
            "cx": 11, "cy": 10, "rx": 5, "ry": 5,
            "mobId": 10, "eyeId": 10, "eyeStepFrac": [0.0, 0.0],
            "atom_runs": [[1, 2], 3],
            "atoms": [[3, 11, 10, 0, "", { "i": "t.dmi" }]],
            "poses": [[10, 11, 10, 0.0, 0.0, 4, 8.0]],
            "screen_runs": null,
            "screen": []
        });
        let jo1 = json_owned.decode_view_json(&j_full).unwrap();
        let js1 = json_shared.decode_view_json_shared(&j_full).unwrap();
        assert_eq!(jo1.atoms, js1.atoms);
        assert_eq!(jo1.screen, js1.screen);

        let jo2 = json_owned.decode_view_json(&j_delta).unwrap();
        let js2 = json_shared.decode_view_json_shared(&j_delta).unwrap();
        assert_eq!(jo2.atoms, js2.atoms);
        assert_eq!(jo2.screen, js2.screen);
        assert!(Arc::ptr_eq(&js1.atoms[1].app, &js2.atoms[0].app));
        assert!(Arc::ptr_eq(&js1.atoms[0].name, &js2.atoms[2].name));
        assert!(Arc::ptr_eq(&js1.screen[0].app, &js2.screen[0].app));
    }
}
