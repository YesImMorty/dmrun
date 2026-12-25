use super::*;

/// Cache key for the compiled multi-plane SS13 DAG topology & offscreen slot allocation.
///
/// Keyed by `(view_rev, active_planes_sig, plane_masters_sig, target_size, quality_tier)` so
/// 60–240 Hz camera glide frames reuse the compiled execution order, identity aliases, and
/// register-allocated texture slots in O(1) without rebuilding the 23–26 plane DAG every frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PlaneDagCacheKey {
    pub view_rev: u64,
    pub active_planes_sig: u64,
    pub plane_masters_sig: u64,
    pub target_size: (u32, u32),
    pub quality_tier: (u8, u8, bool, bool, bool, bool, bool, usize, bool),
}

/// Scalar outputs of a compiled multi-plane DAG plan cached alongside `MultiPlaneScratch`'s
/// `world`, `hud`, `referenced_targets`, `target_slot_map`, `sprite_target_slots`, and
/// `identity_aliases` tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CachedPlaneDagPlan {
    pub active_game_plate: Option<i32>,
    pub lighting_plane_id: Option<i32>,
    pub emissive_plane_id: Option<i32>,
    pub specular_plane_id: Option<i32>,
    pub use_world_hud_split: bool,
    pub scratch_base: usize,
    pub depth_cap: usize,
    pub total_slots: usize,
}

#[inline]
fn dag_mix_u64(h: &mut u64, v: u64) {
    *h ^= v;
    *h = h.wrapping_mul(0x0000_0100_0000_01B3);
}

#[inline]
fn dag_mix_str(h: &mut u64, s: &str) {
    dag_mix_u64(h, s.len() as u64);
    for chunk in s.as_bytes().chunks(8) {
        let mut word = 0u64;
        for (i, &b) in chunk.iter().enumerate() {
            word |= u64::from(b) << (i * 8);
        }
        dag_mix_u64(h, word);
    }
}

fn hash_plane_items_dag_sig(items: &[PlaneDrawItem], h: &mut u64) {
    let mut has_sprites = false;
    for item in items {
        match item {
            PlaneDrawItem::Sprites { .. } => {
                has_sprites = true;
            }
            PlaneDrawItem::Relay {
                source_target,
                blend,
                alpha,
                composed_cm,
                offset_xy,
                transform,
                is_fullscreen,
                ..
            } => {
                dag_mix_u64(h, 1);
                dag_mix_str(h, source_target);
                let flags = u64::from(*blend)
                    | (u64::from(*alpha > 0.0) << 8)
                    | (u64::from(*alpha >= 0.999) << 9)
                    | (u64::from(composed_cm.is_some()) << 10)
                    | (u64::from(*is_fullscreen) << 11)
                    | (u64::from(offset_xy[0].abs() < 0.01 && offset_xy[1].abs() < 0.01) << 12)
                    | (u64::from(transform.is_some()) << 13);
                dag_mix_u64(h, flags);
            }
            PlaneDrawItem::Group(g) => {
                dag_mix_u64(h, 2);
                if let Some(t) = g.target.as_deref() {
                    dag_mix_u64(h, 1);
                    dag_mix_str(h, t);
                } else {
                    dag_mix_u64(h, 0);
                }
                dag_mix_u64(h, g.filters.len() as u64);
                for f in &g.filters {
                    if let Some(rs) = f.render_source.as_deref() {
                        dag_mix_u64(h, 1);
                        dag_mix_str(h, rs);
                    } else {
                        dag_mix_u64(h, 0);
                    }
                }
                hash_plane_items_dag_sig(&g.items, h);
                dag_mix_u64(h, 3);
            }
        }
    }
    dag_mix_u64(h, u64::from(has_sprites));
}

fn compute_active_planes_sig(
    plane_items: &HashMap<i32, Vec<PlaneDrawItem>>,
    plane_has_world: &HashSet<i32>,
    plane_has_screen: &HashSet<i32>,
    scratch_pids: &mut Vec<i32>,
) -> u64 {
    scratch_pids.clear();
    for (&pid, items) in plane_items {
        if !items.is_empty() {
            scratch_pids.push(pid);
        }
    }
    scratch_pids.sort_unstable();
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    dag_mix_u64(&mut h, scratch_pids.len() as u64);
    for &pid in scratch_pids.iter() {
        dag_mix_u64(&mut h, pid as u32 as u64);
        let ws_bits = u64::from(plane_has_world.contains(&pid))
            | (u64::from(plane_has_screen.contains(&pid)) << 1);
        dag_mix_u64(&mut h, ws_bits);
        if let Some(items) = plane_items.get(&pid) {
            hash_plane_items_dag_sig(items, &mut h);
        }
    }
    h
}

fn compute_plane_masters_sig(
    masters: &HashMap<i32, Arc<PlaneMasterInfo>>,
    reduce_plane_filters: bool,
    scratch_pids: &mut Vec<i32>,
) -> u64 {
    scratch_pids.clear();
    scratch_pids.extend(masters.keys().copied());
    scratch_pids.sort_unstable();
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    dag_mix_u64(&mut h, scratch_pids.len() as u64);
    for &pid in scratch_pids.iter() {
        dag_mix_u64(&mut h, pid as u32 as u64);
        if let Some(m) = masters.get(&pid) {
            dag_mix_u64(&mut h, u64::from(m.alpha.to_bits()));
            let flags = u64::from(m.blend_mode)
                | (u64::from(m.transform.is_some()) << 8)
                | (u64::from(m.color.is_some()) << 9)
                | (u64::from(plane_has_active_filters(&m.filters, reduce_plane_filters)) << 10);
            dag_mix_u64(&mut h, flags);
            if let Some(rt) = m.render_target.as_deref() {
                dag_mix_u64(&mut h, 1);
                dag_mix_str(&mut h, rt);
            } else {
                dag_mix_u64(&mut h, 0);
            }
            dag_mix_u64(&mut h, m.filters.len() as u64);
            for f in &m.filters {
                if let Some(ft) = f.filter_type.as_deref() {
                    dag_mix_u64(&mut h, 1);
                    dag_mix_str(&mut h, ft);
                } else {
                    dag_mix_u64(&mut h, 0);
                }
                if let Some(rs) = f.render_source.as_deref() {
                    dag_mix_u64(&mut h, 1);
                    dag_mix_str(&mut h, rs);
                } else {
                    dag_mix_u64(&mut h, 0);
                }
            }
        }
    }
    h
}

/// Compile or O(1)-reuse the multi-plane SS13 DAG topology, execution orders, identity aliases,
/// and register-allocated offscreen texture slots.
///
/// Always clears per-frame execution runtime state (`evaluated`, `rendered_nonempty`,
/// `named_target_*`, `slot_dirty_rect`, etc.) while preserving the cached compiled DAG tables
/// across identical glide frames. Returns `(plan, cache_hit)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn compile_or_reuse_plane_dag(
    mp: &mut MultiPlaneScratch,
    plane_items: &HashMap<i32, Vec<PlaneDrawItem>>,
    plane_has_world: &HashSet<i32>,
    plane_has_screen: &HashSet<i32>,
    masters: &HashMap<i32, Arc<PlaneMasterInfo>>,
    view_rev: u64,
    target_size: (u32, u32),
    memory_tier: GpuMemoryTier,
    group_depth_limit: usize,
    has_game_plate: bool,
    preset: GraphicsPreset,
    reduce_plane_filters_setting: bool,
    smooth_lighting: bool,
    gi_enabled: bool,
    has_fog: bool,
    post_enabled: bool,
) -> (CachedPlaneDagPlan, bool) {
    // Always reset per-frame runtime execution tables (even on DAG cache hit!).
    mp.evaluated.clear();
    mp.raw_light = None;
    mp.rendered_nonempty.clear();
    mp.named_target_slots.clear();
    mp.named_target_origins.clear();
    mp.named_target_pivots.clear();
    mp.rendered_sprite_targets.clear();
    mp.slot_dirty_rect.clear();
    mp.pending_scene_composites.clear();

    let reduce_plane_filters =
        reduce_plane_filters_setting || preset == GraphicsPreset::Performance;
    let active_planes_sig = compute_active_planes_sig(
        plane_items,
        plane_has_world,
        plane_has_screen,
        &mut mp.dag_sig_planes,
    );
    let plane_masters_sig =
        compute_plane_masters_sig(masters, reduce_plane_filters, &mut mp.dag_sig_planes);
    let dag_key = PlaneDagCacheKey {
        view_rev,
        active_planes_sig,
        plane_masters_sig,
        target_size,
        quality_tier: (
            memory_tier as u8,
            preset as u8,
            reduce_plane_filters,
            smooth_lighting,
            gi_enabled,
            has_fog,
            post_enabled,
            group_depth_limit,
            has_game_plate,
        ),
    };

    if view_rev != 0
        && mp.dag_cache_key.as_ref() == Some(&dag_key)
        && mp.dag_cached_plan.is_some()
    {
        mp.dag_cache_hits = mp.dag_cache_hits.wrapping_add(1);
        return (mp.dag_cached_plan.unwrap(), true);
    }

    mp.dag_cache_misses = mp.dag_cache_misses.wrapping_add(1);

    // Retire only the previous frame's sprite targets, which may come from animated appearances.
    for name in &mp.sprite_target_names {
        if !mp
            .target_to_plane
            .get(name)
            .and_then(|id| masters.get(id))
            .is_some_and(|m| m.render_target.as_ref() == Some(name))
        {
            mp.target_to_plane.remove(name);
        }
    }
    mp.all_planes.clear();
    for deps in mp.deps_of.values_mut() {
        deps.clear();
    }
    mp.live.clear();
    mp.bfs.clear();
    mp.referenced_targets.clear();
    mp.in_deg.clear();
    for adj in mp.rev_adj.values_mut() {
        adj.clear();
    }
    mp.rem_consumers.clear();
    mp.ready.clear();
    mp.order.clear();
    mp.placed.clear();
    mp.target_slot_map.clear();
    mp.sprite_target_names.clear();
    mp.referenced_source_names.clear();
    mp.filter_referenced_source_names.clear();
    mp.sprite_target_slots.clear();
    mp.identity_aliases.clear();

    let mut max_depth = 0usize;
    for (&pid, items) in plane_items {
        if !items.is_empty() {
            mp.all_planes.insert(pid);
            max_depth = max_depth.max(max_group_depth(items));
            collect_sprite_targets_in_items(
                pid,
                items,
                &mut mp.target_to_plane,
                &mut mp.sprite_target_names,
            );
        }
    }
    mp.all_planes.extend(masters.keys().copied());
    mp.deps_of.retain(|pid, _| mp.all_planes.contains(pid));
    mp.rev_adj.retain(|pid, _| mp.all_planes.contains(pid));

    for &pid in &mp.all_planes {
        let deps = mp.deps_of.entry(pid).or_default();
        if let Some(items) = plane_items.get(&pid) {
            collect_item_source_deps(pid, items, &mp.target_to_plane, deps);
        }
        if let Some(pm) = masters.get(&pid) {
            for f in &pm.filters {
                if let Some(rs) = &f.render_source {
                    if let Some(&src_pid) = mp.target_to_plane.get(rs) {
                        if src_pid != pid && !deps.contains(&src_pid) {
                            deps.push(src_pid);
                        }
                    }
                }
            }
        }
    }

    // 2. Backward reachability BFS from non-empty visible non-star planes.
    for &pid in &mp.all_planes {
        let pm = masters.get(&pid);
        let is_star = pm
            .and_then(|m| m.render_target.as_deref())
            .is_some_and(|rt| rt.starts_with('*'));
        let alpha = pm.map_or(1.0, |m| m.alpha);
        let has_items = plane_items.get(&pid).is_some_and(|v| !v.is_empty());
        if !is_star && alpha > 0.0 && has_items && mp.live.insert(pid) {
            mp.bfs.push_back(pid);
        }
    }
    while let Some(pid) = mp.bfs.pop_front() {
        if let Some(deps) = mp.deps_of.get(&pid) {
            for &dep in deps {
                mp.referenced_targets.insert(dep);
                if mp.live.insert(dep) {
                    mp.bfs.push_back(dep);
                }
            }
        }
    }

    // 2b. Identify the active Z-level's `*Game rendering plate`, lighting plane, and emissive plane.
    let want_world_fx = gi_enabled || has_fog || post_enabled;
    let active_game_plate: Option<i32> = if want_world_fx && has_game_plate {
        mp.relays.clear();
        for (&pid, items) in plane_items {
            collect_plate_relay_ops(pid, items, &mut mp.relays);
        }
        select_active_game_color_plate(&mp.target_to_plane, &mp.relays, &mp.plate_masters)
            .filter(|pid| mp.live.contains(pid))
    } else {
        None
    };

    let (lighting_plane_id, emissive_plane_id) =
        find_lighting_and_emissive_planes(active_game_plate, mp, masters, plane_items);
    let specular_plane_id = find_specular_plane(mp, masters, lighting_plane_id);
    if gi_enabled || post_enabled {
        for pid in [lighting_plane_id, emissive_plane_id].into_iter().flatten() {
            if Some(pid) != active_game_plate {
                mp.referenced_targets.insert(pid);
            }
        }
    }

    // 3. Topological sort (Kahn) with dependency-freeing tie-breaking.
    toposort_plane_dag(mp, masters);

    // 4. Partition execution order into world vs pure-HUD BEFORE liveness slot assignment.
    let use_world_hud_split = want_world_fx && active_game_plate.is_none();
    let mut world_order = std::mem::take(&mut mp.world);
    let mut hud_order = std::mem::take(&mut mp.hud);
    world_order.clear();
    hud_order.clear();
    world_order.extend(
        mp.order
            .iter()
            .copied()
            .filter(|p| mp.referenced_targets.contains(p)),
    );
    for &pid in &mp.all_planes {
        if !mp.live.contains(&pid) {
            continue;
        }
        let pm = masters.get(&pid);
        let blend = pm.map_or(0, |m| m.blend_mode);
        if pm
            .and_then(|m| m.render_target.as_deref())
            .is_some_and(|rt| rt.starts_with('*'))
        {
            continue;
        }
        if Some(pid) == lighting_plane_id
            && blend <= 1
            && mp.referenced_targets.contains(&pid)
            && mp.deps_of.values().any(|deps| deps.contains(&pid))
        {
            continue;
        }
        if use_world_hud_split
            && blend <= 1
            && plane_has_screen.contains(&pid)
            && !plane_has_world.contains(&pid)
        {
            hud_order.push(pid);
        } else {
            world_order.push(pid);
        }
    }

    // 5. Liveness interval coloring (register allocation) for referenced plane targets.
    let total_exec = world_order.len() + hud_order.len();
    let prod_pos = &mut mp.prod_pos;
    prod_pos.clear();
    for (pos, &pid) in world_order.iter().chain(hud_order.iter()).enumerate() {
        prod_pos.entry(pid).or_insert(pos);
    }
    let last_use = &mut mp.last_use;
    last_use.clear();
    for (pos, &pid) in world_order.iter().chain(hud_order.iter()).enumerate() {
        if prod_pos.get(&pid) != Some(&pos) {
            last_use.insert(pid, pos);
            continue;
        }
        if let Some(deps) = mp.deps_of.get(&pid) {
            for &dep in deps {
                let e = last_use.entry(dep).or_insert(pos);
                if pos > *e {
                    *e = pos;
                }
            }
        }
    }
    if gi_enabled || post_enabled {
        let gi_end = if use_world_hud_split {
            world_order.len()
        } else if let Some(agp) = active_game_plate {
            prod_pos.get(&agp).copied().unwrap_or(total_exec)
        } else {
            total_exec
        };
        for extra_pid in [lighting_plane_id, emissive_plane_id].into_iter().flatten() {
            let e = last_use.entry(extra_pid).or_insert(gi_end);
            if gi_end > *e {
                *e = gi_end;
            }
        }
    }

    // Zero-copy identity relay aliases resolved before interval coloring.
    for (pos, &pid) in world_order.iter().chain(hud_order.iter()).enumerate() {
        if !mp.referenced_targets.contains(&pid)
            || prod_pos.get(&pid) != Some(&pos)
            || active_game_plate == Some(pid)
            || (smooth_lighting
                && (lighting_plane_id == Some(pid) || specular_plane_id == Some(pid)))
        {
            continue;
        }
        let pm = masters.get(&pid);
        let pm_ok = pm.is_none_or(|m| {
            m.alpha >= 0.999
                && m.transform.is_none()
                && m.color.is_none()
                && !plane_has_active_filters(&m.filters, reduce_plane_filters)
        });
        if !pm_ok {
            continue;
        }
        let Some(items) = plane_items.get(&pid) else {
            continue;
        };
        if items.is_empty() {
            continue;
        }
        let mut single_src: Option<i32> = None;
        let mut valid = true;
        for item in items {
            let PlaneDrawItem::Relay {
                source_target,
                blend,
                alpha,
                composed_cm,
                offset_xy,
                transform,
                is_fullscreen,
                ..
            } = item
            else {
                valid = false;
                break;
            };
            if mp.sprite_target_names.contains(source_target) {
                valid = false;
                break;
            }
            let src_pid = mp.target_to_plane.get(source_target).copied();
            let src_live = src_pid.is_some_and(|sp| {
                mp.live.contains(&sp)
                    && plane_items.get(&sp).is_some_and(|v| !v.is_empty())
                    && masters.get(&sp).map_or(1.0, |m| m.alpha) > 0.0
            });
            if !src_live {
                continue;
            }
            let sp = src_pid.unwrap();
            if single_src.is_some()
                || sp == pid
                || !mp.referenced_targets.contains(&sp)
                || !prod_pos.get(&sp).is_some_and(|&spos| spos < pos)
                || composed_cm.is_some()
                || *blend > 2
                || *alpha < 0.999
                || !*is_fullscreen
                || offset_xy[0].abs() >= 0.01
                || offset_xy[1].abs() >= 0.01
                || transform.is_some()
            {
                valid = false;
                break;
            }
            single_src = Some(sp);
        }
        if valid {
            if let Some(src_pid) = single_src {
                let root = mp.identity_aliases.get(&src_pid).copied().unwrap_or(src_pid);
                mp.identity_aliases.insert(pid, root);
                let alias_end = last_use.get(&pid).copied().unwrap_or(pos);
                let root_end = last_use.entry(root).or_insert(alias_end);
                if alias_end > *root_end {
                    *root_end = alias_end;
                }
            }
        }
    }

    let has_raw_light_slot = gi_enabled && smooth_lighting && lighting_plane_id.is_some();
    let slot_budget = PlaneSlotBudget::for_tier(
        memory_tier,
        has_raw_light_slot,
        max_depth.min(group_depth_limit),
    );
    let mut next_slot = assign_referenced_plane_slots(
        mp,
        &world_order,
        &hud_order,
        plane_items,
        masters,
        use_world_hud_split,
        slot_budget,
    );

    for &pid in &mp.live {
        if let Some(items) = plane_items.get(&pid) {
            collect_referenced_source_names_in_items(items, &mut mp.referenced_source_names);
            collect_filter_source_names_in_items(items, &mut mp.filter_referenced_source_names);
        }
        if let Some(pm) = masters.get(&pid) {
            for f in &pm.filters {
                if let Some(rs) = f.render_source.as_deref().filter(|s| !s.is_empty()) {
                    mp.referenced_source_names.insert(rs.to_string());
                    mp.filter_referenced_source_names.insert(rs.to_string());
                }
            }
        }
    }
    next_slot = assign_sprite_target_slots(mp, slot_budget, next_slot);
    let scratch_base = next_slot;
    let (depth_cap, total_slots) =
        slot_budget.finalize(scratch_base, max_depth, group_depth_limit);

    mp.world = world_order;
    mp.hud = hud_order;
    let plan = CachedPlaneDagPlan {
        active_game_plate,
        lighting_plane_id,
        emissive_plane_id,
        specular_plane_id,
        use_world_hud_split,
        scratch_base,
        depth_cap,
        total_slots,
    };
    mp.dag_cache_key = (view_rev != 0).then_some(dag_key);
    mp.dag_cached_plan = (view_rev != 0).then_some(plan);
    (plan, false)
}

#[inline]
fn union_scissor(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    if a[2] == 0 || a[3] == 0 {
        return b;
    }
    if b[2] == 0 || b[3] == 0 {
        return a;
    }
    let x0 = a[0].min(b[0]);
    let y0 = a[1].min(b[1]);
    let x1 = a[0].saturating_add(a[2]).max(b[0].saturating_add(b[2]));
    let y1 = a[1].saturating_add(a[3]).max(b[1].saturating_add(b[3]));
    [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
}

#[inline]
fn clamp_scissor_rect(rect: [u32; 4], full_w: u32, full_h: u32) -> Option<[u32; 4]> {
    let x = rect[0].min(full_w);
    let y = rect[1].min(full_h);
    let w = rect[2].min(full_w.saturating_sub(x));
    let h = rect[3].min(full_h.saturating_sub(y));
    (w > 0 && h > 0).then_some([x, y, w, h])
}

/// Decide whether writing `slot` with `scissor` can skip a full-viewport `LoadOp::Clear` by
/// wiping only the previous dirty scissor rect with `fs_clear_transparent` (`BlendState::REPLACE`).
/// Always falls back to `LoadOp::Clear(TRANSPARENT)` on first use each frame or after an unscissored write.
#[inline]
fn prepare_slot_clear(
    slot_dirty: &mut Vec<Option<Option<[u32; 4]>>>,
    slot: usize,
    scissor: Option<[u32; 4]>,
    full_w: u32,
    full_h: u32,
) -> (wgpu::LoadOp<wgpu::Color>, Option<[u32; 4]>) {
    if slot >= slot_dirty.len() {
        slot_dirty.resize(slot + 1, None);
    }
    let prev = slot_dirty[slot];
    slot_dirty[slot] = Some(scissor);
    if let (Some(_cur), Some(Some(prev_rect))) = (scissor, prev) {
        let Some(clamped) = clamp_scissor_rect(prev_rect, full_w, full_h) else {
            return (wgpu::LoadOp::Load, None);
        };
        let prev_area = u64::from(clamped[2]) * u64::from(clamped[3]);
        let full_area = u64::from(full_w.max(1)) * u64::from(full_h.max(1));
        if prev_area * 4 <= full_area {
            return (wgpu::LoadOp::Load, Some(clamped));
        }
    }
    (wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), None)
}

#[inline]
fn expand_slot_dirty(
    slot_dirty: &mut Vec<Option<Option<[u32; 4]>>>,
    slot: usize,
    scissor: Option<[u32; 4]>,
) {
    if slot >= slot_dirty.len() {
        slot_dirty.resize(slot + 1, None);
    }
    slot_dirty[slot] = match (slot_dirty[slot], scissor) {
        (Some(Some(prev)), Some(cur)) => Some(Some(union_scissor(prev, cur))),
        _ => Some(None),
    };
}

#[inline]
fn mark_slot_full_dirty(slot_dirty: &mut Vec<Option<Option<[u32; 4]>>>, slot: usize) {
    if slot >= slot_dirty.len() {
        slot_dirty.resize(slot + 1, None);
    }
    slot_dirty[slot] = Some(None);
}

#[inline]
fn mark_slot_clean(slot_dirty: &mut Vec<Option<Option<[u32; 4]>>>, slot: usize) {
    if slot >= slot_dirty.len() {
        slot_dirty.resize(slot + 1, None);
    }
    slot_dirty[slot] = Some(Some([0, 0, 0, 0]));
}

/// Topological sort (Kahn) over `mp.live` with dependency-freeing tie-breaking.
///
/// Prefers ready referenced-target planes before unreferenced final visible planes, and among
/// ready planes chooses the one whose execution immediately frees the most currently live
/// producer slots (maximizing live referenced producers whose remaining consumer count drops
/// to `0`), breaking ties deterministically by `*`-star rank and `plane_id`.
pub(super) fn toposort_plane_dag(
    mp: &mut MultiPlaneScratch,
    masters: &HashMap<i32, Arc<PlaneMasterInfo>>,
) {
    mp.in_deg.clear();
    for adj in mp.rev_adj.values_mut() {
        adj.clear();
    }
    mp.rem_consumers.clear();
    mp.ready.clear();
    mp.order.clear();
    mp.placed.clear();

    for &pid in &mp.live {
        mp.in_deg.insert(pid, 0);
    }
    for &pid in &mp.live {
        if let Some(deps) = mp.deps_of.get(&pid) {
            for &dep in deps {
                if mp.live.contains(&dep) {
                    *mp.in_deg.entry(pid).or_insert(0) += 1;
                    mp.rev_adj.entry(dep).or_default().push(pid);
                }
            }
        }
    }
    for (&dep, consumers) in &mp.rev_adj {
        if !consumers.is_empty() {
            mp.rem_consumers.insert(dep, consumers.len());
        }
    }
    let star_rank = |pid: i32| -> u8 {
        let is_star = masters
            .get(&pid)
            .and_then(|m| m.render_target.as_deref())
            .is_some_and(|rt| rt.starts_with('*'));
        if is_star { 0 } else { 1 }
    };
    for (&pid, &deg) in &mp.in_deg {
        if deg == 0 {
            mp.ready.push(pid);
        }
    }
    while !mp.ready.is_empty() {
        let best_idx = mp
            .ready
            .iter()
            .enumerate()
            .min_by_key(|&(_, &pid)| {
                let non_ref = u8::from(!mp.referenced_targets.contains(&pid));
                let freed = mp.deps_of.get(&pid).map_or(0usize, |deps| {
                    deps.iter()
                        .filter(|&&dep| {
                            mp.referenced_targets.contains(&dep)
                                && mp.rem_consumers.get(&dep).copied() == Some(1)
                        })
                        .count()
                });
                (non_ref, std::cmp::Reverse(freed), star_rank(pid), pid)
            })
            .map(|(idx, _)| idx)
            .unwrap();
        let pid = mp.ready.swap_remove(best_idx);
        mp.order.push(pid);
        if let Some(deps) = mp.deps_of.get(&pid) {
            for &dep in deps {
                if let Some(rem) = mp.rem_consumers.get_mut(&dep) {
                    *rem = rem.saturating_sub(1);
                }
            }
        }
        if let Some(consumers) = mp.rev_adj.get(&pid) {
            for &c in consumers {
                if let Some(d) = mp.in_deg.get_mut(&c) {
                    *d = d.saturating_sub(1);
                    if *d == 0 {
                        mp.ready.push(c);
                    }
                }
            }
        }
    }
    if mp.order.len() < mp.live.len() {
        mp.placed.extend(mp.order.iter().copied());
        for &pid in &mp.all_planes {
            if mp.live.contains(&pid) && !mp.placed.contains(&pid) {
                mp.order.push(pid);
            }
        }
    }
}

/// Assign offscreen texture slots to live referenced core `render_target` planes using
/// liveness interval coloring, recycling slots immediately after their final consumer runs.
///
/// Reclaims slot `0` whenever `!use_world_hud_split` (since `scene_target_key` writes directly
/// to `BgTexKey::Output` instead of `BgTexKey::PlaneTarget(0)`). Returns the next unused slot.
#[allow(clippy::too_many_arguments)]
pub(super) fn assign_referenced_plane_slots(
    mp: &mut MultiPlaneScratch,
    world_order: &[i32],
    hud_order: &[i32],
    plane_items: &HashMap<i32, Vec<PlaneDrawItem>>,
    masters: &HashMap<i32, Arc<PlaneMasterInfo>>,
    use_world_hud_split: bool,
    slot_budget: PlaneSlotBudget,
) -> usize {
    let total_exec = world_order.len() + hud_order.len();
    let mut next_slot = usize::from(use_world_hud_split);
    mp.target_slot_map.clear();
    mp.free_slots.clear();
    mp.live_slots.clear();
    for (pos, &pid) in world_order.iter().chain(hud_order.iter()).enumerate() {
        // Allocate producer slot BEFORE expiring dependencies read at `pos` so a plane
        // never aliases the slot of any input dependency it consumes on the same step!
        if mp.referenced_targets.contains(&pid)
            && mp.prod_pos.get(&pid) == Some(&pos)
            && !mp.identity_aliases.contains_key(&pid)
        {
            let has_items = plane_items.get(&pid).is_some_and(|v| !v.is_empty());
            let alpha = masters.get(&pid).map_or(1.0, |m| m.alpha);
            if has_items && alpha > 0.0 {
                let slot = mp.free_slots.pop().or_else(|| {
                    if next_slot < slot_budget.max_plane_slot_end {
                        let s = next_slot;
                        next_slot += 1;
                        Some(s)
                    } else {
                        None
                    }
                });
                if let Some(slot) = slot {
                    mp.target_slot_map.insert(pid, slot);
                    let end_pos = mp
                        .last_use
                        .get(&pid)
                        .copied()
                        .filter(|&e| e >= pos)
                        .unwrap_or(total_exec);
                    mp.live_slots.push((slot, end_pos));
                }
            }
        }
        // Return slots whose final consumer has now executed.
        let mut k = 0;
        while k < mp.live_slots.len() {
            if mp.live_slots[k].1 <= pos {
                let (expired_slot, _) = mp.live_slots.swap_remove(k);
                mp.free_slots.push(expired_slot);
            } else {
                k += 1;
            }
        }
    }
    next_slot
}

/// Assign dedicated offscreen slots to live referenced sprite `render_target`s, prioritizing
/// filter-referenced targets (e.g. `makeHologram()`'s `*HoloScanline` alpha mask) so they are
/// never starved by `max_sprite_slot_end` when multi-Z plane targets fill the tier soft cap.
fn assign_sprite_target_slots(
    mp: &mut MultiPlaneScratch,
    slot_budget: PlaneSlotBudget,
    mut next_slot: usize,
) -> usize {
    let filter_slot_end = slot_budget
        .max_plane_slot_end
        .saturating_sub(slot_budget.reserved_depth * 3)
        .max(slot_budget.max_sprite_slot_end);
    let mut filter_targets: Vec<String> = Vec::new();
    let mut relay_targets: Vec<String> = Vec::new();
    for tname in &mp.sprite_target_names {
        if !mp.referenced_source_names.contains(tname.as_str())
            || !mp
                .target_to_plane
                .get(tname.as_str())
                .is_some_and(|pid| mp.live.contains(pid))
        {
            continue;
        }
        if mp.filter_referenced_source_names.contains(tname.as_str()) {
            filter_targets.push(tname.clone());
        } else {
            relay_targets.push(tname.clone());
        }
    }
    for tname in filter_targets {
        if next_slot >= filter_slot_end {
            break;
        }
        // Reserve deterministic per-target slots without publishing them until actually rendered
        // in the current frame; prevents consumers from sampling stale previous-frame contents.
        mp.sprite_target_slots.insert(tname, next_slot);
        next_slot += 1;
    }
    for tname in relay_targets {
        if next_slot >= slot_budget.max_sprite_slot_end {
            break;
        }
        mp.sprite_target_slots.insert(tname, next_slot);
        next_slot += 1;
    }
    next_slot
}

struct PreparedDirectRelay {
    direct_fullscreen: bool,
    pipe_idx: usize,
    src_key: BgTexKey,
    use_linear_bg: bool,
    uniform_offset: u32,
}

#[derive(Clone, Copy)]
struct InlineSpriteTarget {
    src_idx: u32,
    blend_bucket: u8,
    origin_xy: [f32; 2],
}

#[derive(Default)]
pub(super) struct InlineTargetScratch {
    non_inlineable: HashSet<String>,
    pub(super) producer_counts: HashMap<String, usize>,
    candidates: HashMap<String, InlineSpriteTarget>,
    pids: Vec<i32>,
}

fn collect_filter_source_names_in_items(items: &[PlaneDrawItem], out: &mut HashSet<String>) {
    for item in items {
        if let PlaneDrawItem::Group(g) = item {
            for f in &g.filters {
                if let Some(rs) = f.render_source.as_deref().filter(|s| !s.is_empty()) {
                    if !out.contains(rs) {
                        out.insert(rs.to_string());
                    }
                }
            }
            collect_filter_source_names_in_items(&g.items, out);
        }
    }
}

fn count_sprite_target_producers_in_items(
    items: &[PlaneDrawItem],
    counts: &mut HashMap<String, usize>,
) {
    for item in items {
        if let PlaneDrawItem::Group(g) = item {
            if let Some(rt) = g.target.as_deref().filter(|s| !s.is_empty()) {
                if let Some(c) = counts.get_mut(rt) {
                    *c += 1;
                } else {
                    counts.insert(rt.to_string(), 1);
                }
            }
            count_sprite_target_producers_in_items(&g.items, counts);
        }
    }
}

fn validate_inline_relays_in_items(
    items: &[PlaneDrawItem],
    candidates: &mut HashMap<String, InlineSpriteTarget>,
    instances: &[SpriteInstanceCompact],
) {
    for item in items {
        match item {
            PlaneDrawItem::Relay {
                source_target,
                alpha,
                composed_cm,
                transform,
                ..
            } => {
                if *alpha <= 0.0 {
                    continue;
                }
                let Some(&cand) = candidates.get(source_target) else {
                    continue;
                };
                let Some(src_inst) = instances.get(cand.src_idx as usize) else {
                    candidates.remove(source_target);
                    continue;
                };
                let has_clip = src_inst.clip_rect[2] > src_inst.clip_rect[0]
                    && src_inst.clip_rect[3] > src_inst.clip_rect[1];
                if transform.is_some() && has_clip {
                    candidates.remove(source_target);
                    continue;
                }
                if let Some(run) = composed_cm {
                    let src_alpha = f32::from_bits(src_inst.alpha_bits);
                    let existing_stages = if src_inst.cm_index > 0 {
                        ((src_inst.cm_index >> 20) as usize) + 1
                    } else if src_inst.tint_rgba != 0xFFFF_FFFF {
                        1
                    } else {
                        0
                    };
                    let ok = existing_stages + run.as_slice().len() <= 4096
                        && run.as_slice().iter().all(|cm| {
                            cm.cm_offset[3].abs() <= 1e-5
                                && (src_alpha >= 0.999 || cm_commutes_with_alpha(cm))
                        });
                    if !ok {
                        candidates.remove(source_target);
                    }
                }
            }
            PlaneDrawItem::Group(g) => {
                validate_inline_relays_in_items(&g.items, candidates, instances);
            }
            PlaneDrawItem::Sprites { .. } => {}
        }
    }
}

fn build_inlined_relay_instance(
    cand: InlineSpriteTarget,
    blend: u8,
    alpha: f32,
    composed_cm: Option<&ColorRun>,
    offset_xy: [f32; 2],
    transform: Option<Affine2D>,
    instances: &mut Vec<SpriteInstanceCompact>,
    cms: &mut Vec<ColorMatrixGpu>,
) -> PlaneDrawItem {
    let mut inst = instances[cand.src_idx as usize];
    let delta = [
        offset_xy[0] - cand.origin_xy[0],
        offset_xy[1] - cand.origin_xy[1],
    ];
    let pivot = [cand.origin_xy[0] + 16.0, cand.origin_xy[1] + 16.0];
    if let Some([ga, gb, gc, gd, ge, gf]) = transform {
        let [sa, sb, sd, se] = inst.affine_abcd;
        let [x, y, w, h] = inst.pos_size;
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let dx = cx - pivot[0];
        let dy = cy - pivot[1];
        let new_cx = pivot[0] + (ga * dx + gb * dy) + delta[0] + gc;
        let new_cy = pivot[1] + (gd * dx + ge * dy) + delta[1] + gf;
        inst.pos_size[0] = new_cx - w * 0.5;
        inst.pos_size[1] = new_cy - h * 0.5;
        inst.affine_abcd = [
            ga * sa + gb * sd,
            ga * sb + gb * se,
            gd * sa + ge * sd,
            gd * sb + ge * se,
        ];
    } else {
        inst.pos_size[0] += delta[0];
        inst.pos_size[1] += delta[1];
        if inst.clip_rect[2] > inst.clip_rect[0] && inst.clip_rect[3] > inst.clip_rect[1] {
            inst.clip_rect[0] += delta[0];
            inst.clip_rect[1] += delta[1];
            inst.clip_rect[2] += delta[0];
            inst.clip_rect[3] += delta[1];
        }
    }
    if let Some(run) = composed_cm {
        let start = (cms.len() as u32) + 1;
        let mut count = 0u32;
        if inst.cm_index > 0 {
            let src_start = ((inst.cm_index & 0xFFFFF) - 1) as usize;
            let src_len = ((inst.cm_index >> 20) as usize) + 1;
            for k in 0..src_len {
                let cm = cms[src_start + k];
                cms.push(cm);
                count += 1;
            }
        } else if inst.tint_rgba != 0xFFFF_FFFF {
            cms.push(tint_rgba_to_cm(inst.tint_rgba));
            count += 1;
        }
        for &cm in run.as_slice() {
            cms.push(cm);
            count += 1;
        }
        if count > 0 {
            inst.tint_rgba = 0xFFFF_FFFF;
            inst.cm_index = start | ((count - 1) << 20);
        }
    }
    let combined_alpha = (f32::from_bits(inst.alpha_bits) * alpha.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    inst.alpha_bits = combined_alpha.to_bits();
    let new_idx = instances.len() as u32;
    instances.push(inst);
    let force_nearest = cand.blend_bucket & BLEND_BUCKET_FORCE_NEAREST;
    PlaneDrawItem::Sprites {
        blend_bucket: blend_mode_pipeline_index(blend) | force_nearest,
        range: new_idx..(new_idx + 1),
    }
}

#[inline]
fn push_coalesced_plane_item(out: &mut Vec<PlaneDrawItem>, item: PlaneDrawItem) {
    if let PlaneDrawItem::Sprites {
        blend_bucket,
        range,
    } = &item
    {
        if range.start >= range.end {
            return;
        }
        if let Some(PlaneDrawItem::Sprites {
            blend_bucket: last_b,
            range: last_r,
        }) = out.last_mut()
        {
            if *last_b == *blend_bucket && last_r.end == range.start {
                last_r.end = range.end;
                return;
            }
        }
    }
    out.push(item);
}

fn rewrite_inlined_items_in_place(
    items: &mut Vec<PlaneDrawItem>,
    inline_targets: &HashMap<String, InlineSpriteTarget>,
    top_level: bool,
    instances: &mut Vec<SpriteInstanceCompact>,
    cms: &mut Vec<ColorMatrixGpu>,
    rewrote: &mut bool,
) {
    let old = std::mem::take(items);
    items.reserve(old.len());
    for item in old {
        match item {
            PlaneDrawItem::Group(mut g) => {
                if top_level {
                    if let Some(tname) = g.target.as_deref() {
                        if inline_targets.contains_key(tname) {
                            *rewrote = true;
                            if !tname.starts_with('*') {
                                for child in g.items {
                                    push_coalesced_plane_item(items, child);
                                }
                            }
                            continue;
                        }
                    }
                }
                rewrite_inlined_items_in_place(
                    &mut g.items,
                    inline_targets,
                    false,
                    instances,
                    cms,
                    rewrote,
                );
                items.push(PlaneDrawItem::Group(g));
            }
            PlaneDrawItem::Relay {
                source_target,
                blend,
                alpha,
                composed_cm,
                offset_xy,
                pivot,
                transform,
                is_fullscreen,
            } => {
                if let Some(&cand) = inline_targets.get(&source_target) {
                    *rewrote = true;
                    if alpha > 0.0 {
                        let inlined = build_inlined_relay_instance(
                            cand,
                            blend,
                            alpha,
                            composed_cm.as_ref(),
                            offset_xy,
                            transform,
                            instances,
                            cms,
                        );
                        push_coalesced_plane_item(items, inlined);
                    }
                } else {
                    items.push(PlaneDrawItem::Relay {
                        source_target,
                        blend,
                        alpha,
                        composed_cm,
                        offset_xy,
                        pivot,
                        transform,
                        is_fullscreen,
                    });
                }
            }
            other => push_coalesced_plane_item(items, other),
        }
    }
}

/// Inline single-sprite `render_target` groups (such as TGStation emissive blockers `[0x...]`
/// and `*space_overlay_target0` starlight tiles) directly into instanced `SpriteInstanceCompact`
/// batches whenever no plane/group filter samples them and every consumer relay can fold its
/// transform/color/alpha/blend bit-exactly.
///
/// Reuses persistent scratch maps/sets and appends rewritten relay instances in-place (coalescing
/// contiguous ranges directly without copying all 10k untouched `scratch_instances`!).
pub(super) fn inline_simple_sprite_targets_impl(
    cached_plane_masters: &HashMap<i32, Arc<PlaneMasterInfo>>,
    plane_items: &mut HashMap<i32, Vec<PlaneDrawItem>>,
    instances: &mut Vec<SpriteInstanceCompact>,
    cms: &mut Vec<ColorMatrixGpu>,
    scratch: &mut InlineTargetScratch,
) -> bool {
    scratch.non_inlineable.clear();
    scratch.producer_counts.clear();
    scratch.candidates.clear();
    scratch.pids.clear();

    for items in plane_items.values() {
        count_sprite_target_producers_in_items(items, &mut scratch.producer_counts);
    }
    // Fast-path: if no plane defines a single-sprite render target group, skip immediately!
    if scratch.producer_counts.is_empty() {
        return false;
    }

    for pm in cached_plane_masters.values() {
        if let Some(rt) = pm.render_target.as_deref().filter(|s| !s.is_empty()) {
            if !scratch.non_inlineable.contains(rt) {
                scratch.non_inlineable.insert(rt.to_string());
            }
        }
        for f in &pm.filters {
            if let Some(rs) = f.render_source.as_deref().filter(|s| !s.is_empty()) {
                if !scratch.non_inlineable.contains(rs) {
                    scratch.non_inlineable.insert(rs.to_string());
                }
            }
        }
    }
    for items in plane_items.values() {
        collect_filter_source_names_in_items(items, &mut scratch.non_inlineable);
    }

    for items in plane_items.values() {
        for item in items {
            let PlaneDrawItem::Group(g) = item else {
                continue;
            };
            let Some(tname) = g.target.as_deref().filter(|s| !s.is_empty()) else {
                continue;
            };
            if scratch.non_inlineable.contains(tname)
                || scratch.producer_counts.get(tname).copied() != Some(1)
            {
                continue;
            }
            let is_star = tname.starts_with('*');
            // Star (`*`) sprite targets are never drawn directly onto their producer plane; they
            // only render into a fresh transparent target (`dst == 0`), where `BLEND_ADD` (2 /
            // pipeline bucket 1) produces identical pixels to src-over (`src + 0 == src`)!
            let max_group_blend = if is_star { 2 } else { 1 };
            let max_base_bucket = if is_star { 1 } else { 0 };
            if !g.filters.is_empty()
                || g.composed_cm.is_some()
                || g.transform.is_some()
                || g.alpha < 0.999
                || g.blend > max_group_blend
                || g.items.len() != 1
            {
                continue;
            }
            if let PlaneDrawItem::Sprites {
                blend_bucket,
                range,
            } = &g.items[0]
            {
                let base_blend = *blend_bucket & !BLEND_BUCKET_FORCE_NEAREST;
                if base_blend <= max_base_bucket && range.end == range.start.saturating_add(1) {
                    scratch.candidates.insert(
                        tname.to_string(),
                        InlineSpriteTarget {
                            src_idx: range.start,
                            blend_bucket: *blend_bucket,
                            origin_xy: g.origin_xy,
                        },
                    );
                }
            }
        }
    }
    if scratch.candidates.is_empty() {
        return false;
    }

    for items in plane_items.values() {
        validate_inline_relays_in_items(items, &mut scratch.candidates, instances);
        if scratch.candidates.is_empty() {
            return false;
        }
    }

    let mut rewrote = false;
    scratch.pids.extend(plane_items.keys().copied());
    scratch.pids.sort_unstable();
    for &pid in &scratch.pids {
        if let Some(items) = plane_items.get_mut(&pid) {
            rewrite_inlined_items_in_place(
                items,
                &scratch.candidates,
                true,
                instances,
                cms,
                &mut rewrote,
            );
        }
    }
    rewrote
}

impl WgpuCompositor {
    pub(super) fn inline_simple_sprite_targets(&mut self) {
        let mut scratch = std::mem::take(&mut self.mp_scratch.inline_scratch);
        inline_simple_sprite_targets_impl(
            &self.cached_plane_masters,
            &mut self.scratch_plane_items,
            &mut self.scratch_instances,
            &mut self.scratch_cms,
            &mut scratch,
        );
        self.mp_scratch.inline_scratch = scratch;
    }

    fn ensure_clear_transparent_pipeline(&mut self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        self.world_pipelines
            .entry("fs_clear_transparent")
            .or_insert_with(|| {
                let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("dmrun_clear_transparent_layout"),
                    bind_group_layouts: &[],
                    push_constant_ranges: &[],
                });
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("dmrun_clear_transparent_pipeline"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader_module,
                        entry_point: Some("vs_quad"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader_module,
                        entry_point: Some("fs_clear_transparent"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: TARGET_FORMAT,
                            blend: Some(wgpu::BlendState::REPLACE),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleStrip,
                        ..Default::default()
                    },
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview: None,
                    cache: None,
                })
            })
            .clone()
    }

    fn flush_pending_scene_composites(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene_target_key: BgTexKey,
        scene_cleared: &mut bool,
        pending: &mut Vec<(usize, usize, u32)>,
        draw_calls: &mut usize,
    ) {
        if pending.is_empty() {
            return;
        }
        // Re-ensure every pending slot's bind group right before starting the render pass so a
        // mid-frame `post_buf` growth (which clears `cached_post_bgs`) can never cause a missing
        // key or bind an outdated buffer. `post_staging` retains all prior slots `0..cursor`, so
        // the end-of-frame upload populates these offsets in the current `post_buf`.
        for &(src_slot, _, _) in pending.iter() {
            let src_key = BgTexKey::PlaneTarget(src_slot);
            self.ensure_post_bg(device, src_key, src_key);
        }
        let load_op = if *scene_cleared {
            wgpu::LoadOp::Load
        } else {
            *scene_cleared = true;
            wgpu::LoadOp::Clear(wgpu::Color::BLACK)
        };
        let scene_view = self.resolve_bg_tex_view(scene_target_key);
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("dmrun_ss13_plane_hw_composite_batch"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: scene_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: load_op,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        let mut last_pipe: Option<usize> = None;
        for (src_slot, pipe_idx, offset) in pending.drain(..) {
            if last_pipe != Some(pipe_idx) {
                rpass.set_pipeline(&self.plane_composite_pipelines[pipe_idx]);
                last_pipe = Some(pipe_idx);
            }
            let src_key = BgTexKey::PlaneTarget(src_slot);
            let bg = &self.cached_post_bgs[&(src_key, src_key)];
            rpass.set_bind_group(0, bg, &[offset]);
            rpass.draw(0..4, 0..1);
            *draw_calls += 1;
        }
        drop(rpass);
        self.record_render_pass();
    }
    /// Execute the real SS13 multi-plane + `KEEP_TOGETHER` group + 14-filter composition DAG
    /// (`PLANE_MASTER`, `BLEND_MULTIPLY`/`ADD`/`SUBTRACT`/`INSET`, `*` plane & sprite render targets,
    /// positioned/transformed `render_source` relays, and all 14 BYOND filters on BOTH planes and
    /// sprite groups) using cached BindGroups, hardware ROP blending, and disjoint depth-indexed
    /// scratch pools!
    ///
    /// When Radiance Cascades 2D GI or GPU 2D DDA Fog-of-War is enabled, both passes execute
    /// strictly on the **WORLD** plate (`*Game rendering plate` on tg/NovaSector, or all non-HUD
    /// planes on custom worlds) BEFORE HUD / screen overlays are composited onto `output_target`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_multi_plane_ss13(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: Option<&DecodedView>,
        camera: &CameraFollow,
        assets: &AssetManager,
        settings: &RenderSettings,
        logical_size: [f32; 2],
        now_ms: f64,
        extras: Option<&SceneExtras>,
        use_linear: bool,
        gi_enabled: bool,
        has_fog: bool,
        gpu_particles_active: u32,
        post_slot_cursor: &mut usize,
        color_slot_cursor: &mut usize,
        draw_calls: &mut usize,
        sprite_draw_calls: &mut usize,
    ) -> (BgTexKey, bool, f32, bool) {
        self.flushed_post_slots = 0;
        self.flushed_color_slots = 0;
        self.unsubmitted_passes = usize::from(gpu_particles_active > 0);
        self.submitted_passes = 0;

        // 1. Compile or O(1)-reuse the multi-plane DAG topology + slot allocation across glide frames!
        let mut mp = std::mem::take(&mut self.mp_scratch);
        let (plan, _dag_hit) = compile_or_reuse_plane_dag(
            &mut mp,
            &self.scratch_plane_items,
            &self.scratch_plane_has_world,
            &self.scratch_plane_has_screen,
            &self.cached_plane_masters,
            self.incoming_view_rev,
            (self.output_target.width, self.output_target.height),
            self.memory_tier,
            self.max_group_depth,
            self.has_game_plate,
            settings.preset,
            settings.reduce_plane_filters,
            settings.smooth_lighting,
            gi_enabled,
            has_fog,
            settings.post_enabled(),
        );
        let active_game_plate = plan.active_game_plate;
        let lighting_plane_id = plan.lighting_plane_id;
        let emissive_plane_id = plan.emissive_plane_id;
        let specular_plane_id = plan.specular_plane_id;
        let use_world_hud_split = plan.use_world_hud_split;
        let scratch_base = plan.scratch_base;
        let depth_cap = plan.depth_cap;
        let total_slots = plan.total_slots;
        let world_order = std::mem::take(&mut mp.world);
        let hud_order = std::mem::take(&mut mp.hud);
        self.ensure_plane_targets(device, total_slots);

        let scene_target_key = if use_world_hud_split {
            BgTexKey::PlaneTarget(0)
        } else {
            BgTexKey::Output
        };
        let mut scene_cleared = false;
        let mut world_fx_applied = false;
        let mut rc_encode_ms = 0.0f32;
        let mut fog_active = false;

        // 6. Execute world planes (and in tg `*Game rendering plate` mode, apply GI + DDA Fog
        //    directly onto the active game plate before it is relayed beneath HUD planes!).
        self.execute_plane_slice(
            device,
            queue,
            encoder,
            view,
            camera,
            assets,
            settings,
            &world_order,
            scene_target_key,
            &mut scene_cleared,
            active_game_plate,
            lighting_plane_id,
            emissive_plane_id,
            specular_plane_id,
            scratch_base,
            depth_cap,
            logical_size,
            now_ms,
            extras,
            use_linear,
            gi_enabled,
            has_fog,
            &mut mp,
            post_slot_cursor,
            color_slot_cursor,
            draw_calls,
            sprite_draw_calls,
            &mut world_fx_applied,
            &mut rc_encode_ms,
            &mut fog_active,
        );

        // Ensure scene target is cleared to crisp black if zero visible planes drew anything.
        if !scene_cleared {
            let scene_view = self.resolve_bg_tex_view(scene_target_key);
            let _clr = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_ss13_empty_scene_clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            drop(_clr);
            self.record_render_pass();
        }

        // Draw any synthetic GPU compute particles (from `extras.extra_emitters`) onto the world.
        if gpu_particles_active > 0 {
            let scene_view = self.resolve_bg_tex_view(scene_target_key);
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_ss13_particles_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if self
                .particles
                .as_ref()
                .is_some_and(|p| p.render_in_pass(&mut rpass))
            {
                *draw_calls += 1;
            }
            drop(rpass);
            self.record_render_pass();
        }

        // 7. Non-tg multi-plane world-only GI & GPU 2D DDA Fog -> `BgTexKey::Output`,
        //    followed by pure HUD planes composited cleanly ON TOP of `BgTexKey::Output`!
        let mut final_key = scene_target_key;
        if use_world_hud_split {
            self.submit_long_frame(
                device,
                queue,
                encoder,
                *post_slot_cursor,
                *color_slot_cursor,
            );
            let mut cur_key = BgTexKey::PlaneTarget(0);
            if gi_enabled {
                let rc_t0 = Instant::now();
                let grid = self.radiance_grid(view, camera, extras, now_ms, settings);
                let dst_key = if has_fog || settings.post_enabled() {
                    BgTexKey::PlaneTarget(scratch_base)
                } else {
                    BgTexKey::Output
                };
                let lighting_slot = mp.raw_light.or_else(|| {
                    lighting_plane_id.and_then(|lp| mp.rendered_nonempty.get(&lp).copied())
                });
                let emissive_slot =
                    emissive_plane_id.and_then(|ep| mp.rendered_nonempty.get(&ep).copied());
                let src_view = resolve_view_from(
                    &self.plane_targets,
                    &self.transient_pool,
                    &self.output_target,
                    cur_key,
                );
                let dst_view = resolve_view_from(
                    &self.plane_targets,
                    &self.transient_pool,
                    &self.output_target,
                    dst_key,
                );
                let lighting_view = lighting_slot.map(|s| &self.plane_targets[s].view);
                let emissive_view = emissive_slot.map(|s| &self.plane_targets[s].view);
                let shader = &self.shader_module;
                let rc_pass = self.radiance_cascades.get_or_insert_with(|| {
                    RadianceCascadesPass::new(device, shader, TARGET_FORMAT)
                });
                let (reused, rc_passes) = rc_pass.execute_with_scene_counted(
                    device,
                    queue,
                    encoder,
                    &grid,
                    src_view,
                    dst_view,
                    lighting_view,
                    emissive_view,
                    true,
                    logical_size,
                    settings.gi_intensity,
                );
                self.reuse_static_gi = reused;
                self.record_passes(rc_passes);
                self.rc_grid.cached = Some(grid);
                *draw_calls += 1;
                cur_key = dst_key;
                rc_encode_ms = rc_t0.elapsed().as_secs_f32() * 1000.0;
                world_fx_applied = true;
            }
            if settings.post_enabled() {
                let dst = if has_fog {
                    BgTexKey::PlaneTarget(scratch_base + 1)
                } else {
                    BgTexKey::Output
                };
                self.world_post(
                    device,
                    queue,
                    encoder,
                    settings,
                    logical_size,
                    cur_key,
                    emissive_plane_id.and_then(|p| mp.rendered_nonempty.get(&p).copied()),
                    dst,
                    post_slot_cursor,
                    draw_calls,
                );
                cur_key = dst;
                world_fx_applied = true;
            }
            if has_fog && self.cached_fog_grid.is_some() {
                let eye_tile = camera.eye_grid_pos(now_ms);
                let q_cam = self
                    .raster_motion(camera.camera_offset_at(now_ms, self.anim.world_time()))
                    .camera;
                if self.encode_two_pass_fog(
                    device,
                    queue,
                    encoder,
                    cur_key,
                    BgTexKey::Output,
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    logical_size,
                    q_cam,
                    eye_tile,
                    post_slot_cursor,
                    draw_calls,
                ) {
                    cur_key = BgTexKey::Output;
                    fog_active = true;
                    world_fx_applied = true;
                }
            }
            if cur_key != BgTexKey::Output {
                let offset = self.stage_post_slot(
                    device,
                    queue,
                    post_slot_cursor,
                    PostUniformRaw {
                        logical_size,
                        offset_xy: [0.0, 0.0],
                        p0: [COMPOSITE_MODE_DIRECT_COPY, 1.0, 0.0, 0.0],
                        p1: [0.0; 4],
                        color: [1.0; 4],
                    },
                );
                self.ensure_post_bg(device, cur_key, cur_key);
                let bg = &self.cached_post_bgs[&(cur_key, cur_key)];
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_ss13_world_to_output_copy"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.output_target.view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                rpass.set_pipeline(&self.composite_pipeline);
                rpass.set_bind_group(0, bg, &[offset]);
                rpass.draw(0..4, 0..1);
                drop(rpass);
                *draw_calls += 1;
                self.record_render_pass();
            }
            final_key = BgTexKey::Output;

            if !hud_order.is_empty() {
                mp.slot_dirty_rect.clear();
                let mut hud_cleared = true;
                let mut unused_fx = false;
                let mut unused_rc = 0.0;
                let mut unused_fog = false;
                self.execute_plane_slice(
                    device,
                    queue,
                    encoder,
                    view,
                    camera,
                    assets,
                    settings,
                    &hud_order,
                    BgTexKey::Output,
                    &mut hud_cleared,
                    None,
                    None,
                    None,
                    None,
                    scratch_base,
                    depth_cap,
                    logical_size,
                    now_ms,
                    extras,
                    use_linear,
                    false,
                    false,
                    &mut mp,
                    post_slot_cursor,
                    color_slot_cursor,
                    draw_calls,
                    sprite_draw_calls,
                    &mut unused_fx,
                    &mut unused_rc,
                    &mut unused_fog,
                );
            }
        } else if active_game_plate.is_some() {
            // Active game plate path writes directly into `BgTexKey::Output`; prevent fallback
            // passes from running on top of HUD even if the plate had zero items this frame.
            world_fx_applied = true;
        }

        mp.world = world_order;
        mp.hud = hud_order;
        self.mp_scratch = mp;
        (final_key, world_fx_applied, rc_encode_ms, fog_active)
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_plane_slice(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: Option<&DecodedView>,
        camera: &CameraFollow,
        assets: &AssetManager,
        settings: &RenderSettings,
        plane_slice: &[i32],
        scene_target_key: BgTexKey,
        scene_cleared: &mut bool,
        active_game_plate: Option<i32>,
        lighting_plane_id: Option<i32>,
        emissive_plane_id: Option<i32>,
        specular_plane_id: Option<i32>,
        scratch_base: usize,
        depth_cap: usize,
        logical_size: [f32; 2],
        now_ms: f64,
        extras: Option<&SceneExtras>,
        use_linear: bool,
        gi_enabled: bool,
        has_fog: bool,
        mp: &mut MultiPlaneScratch,
        post_slot_cursor: &mut usize,
        color_slot_cursor: &mut usize,
        draw_calls: &mut usize,
        sprite_draw_calls: &mut usize,
        world_fx_applied: &mut bool,
        rc_encode_ms: &mut f32,
        fog_active: &mut bool,
    ) {
        let reduce_plane_filters =
            settings.reduce_plane_filters || settings.preset == GraphicsPreset::Performance;
        let mut pending_composites = std::mem::take(&mut mp.pending_scene_composites);
        pending_composites.clear();
        let order_len = plane_slice.len();
        let mut idx = 0usize;
        while idx < order_len {
            if self.should_submit_long_frame() {
                self.flush_pending_scene_composites(
                    device,
                    encoder,
                    scene_target_key,
                    scene_cleared,
                    &mut pending_composites,
                    draw_calls,
                );
                self.submit_long_frame(
                    device,
                    queue,
                    encoder,
                    *post_slot_cursor,
                    *color_slot_cursor,
                );
            }
            let pid = plane_slice[idx];
            let is_simple = |p: i32| -> bool {
                if active_game_plate == Some(p)
                    || mp.referenced_targets.contains(&p)
                    || (settings.smooth_lighting
                        && (lighting_plane_id == Some(p) || specular_plane_id == Some(p)))
                {
                    return false;
                }
                let pm = self.cached_plane_masters.get(&p);
                if let Some(m) = pm {
                    if m.render_target
                        .as_deref()
                        .is_some_and(|rt| rt.starts_with('*'))
                        || m.blend_mode >= 2
                        || m.alpha < 0.999
                        || m.transform.is_some()
                        || m.color.is_some()
                        || plane_has_active_filters(&m.filters, reduce_plane_filters)
                    {
                        return false;
                    }
                }
                self.scratch_plane_items.get(&p).is_some_and(|items| {
                    !items.is_empty()
                        && items
                            .iter()
                            .all(|it| matches!(it, PlaneDrawItem::Sprites { .. }))
                })
            };

            if is_simple(pid) {
                let start_idx = idx;
                while idx < order_len && is_simple(plane_slice[idx]) {
                    idx += 1;
                }
                self.flush_pending_scene_composites(
                    device,
                    encoder,
                    scene_target_key,
                    scene_cleared,
                    &mut pending_composites,
                    draw_calls,
                );
                let load_op = if *scene_cleared {
                    wgpu::LoadOp::Load
                } else {
                    *scene_cleared = true;
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                };
                let scene_view = self.resolve_bg_tex_view(scene_target_key);
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_ss13_coalesced_world_planes"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: load_op,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                rpass.set_bind_group(0, &self.atlas_scene_bg, &[]);
                let mut cur_linear: Option<bool> = None;

                let mut pending_run: Option<(u8, Range<u32>)> = None;
                for &spid in &plane_slice[start_idx..idx] {
                    if let Some(items) = self.scratch_plane_items.get(&spid) {
                        for item in items {
                            if let PlaneDrawItem::Sprites {
                                blend_bucket,
                                range,
                            } = item
                            {
                                match pending_run.as_mut() {
                                    Some((pb, pr))
                                        if *pb == *blend_bucket && pr.end == range.start =>
                                    {
                                        pr.end = range.end;
                                    }
                                    Some((pb, pr)) => {
                                        let force_nearest = (*pb & BLEND_BUCKET_FORCE_NEAREST) != 0;
                                        let pipe_idx = (*pb & !BLEND_BUCKET_FORCE_NEAREST) as usize;
                                        let want_linear = use_linear && !force_nearest;
                                        if cur_linear != Some(want_linear) {
                                            rpass.set_bind_group(
                                                1,
                                                self.mega_atlas.bind_group(want_linear),
                                                &[],
                                            );
                                            cur_linear = Some(want_linear);
                                        }
                                        rpass.set_pipeline(&self.atlas_pipelines[pipe_idx]);
                                        rpass.draw(0..6, pr.clone());
                                        *draw_calls += 1;
                                        *sprite_draw_calls += 1;
                                        pending_run = Some((*blend_bucket, range.clone()));
                                    }
                                    None => {
                                        pending_run = Some((*blend_bucket, range.clone()));
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some((pb, pr)) = pending_run {
                    let force_nearest = (pb & BLEND_BUCKET_FORCE_NEAREST) != 0;
                    let pipe_idx = (pb & !BLEND_BUCKET_FORCE_NEAREST) as usize;
                    let want_linear = use_linear && !force_nearest;
                    if cur_linear != Some(want_linear) {
                        rpass.set_bind_group(1, self.mega_atlas.bind_group(want_linear), &[]);
                    }
                    rpass.set_pipeline(&self.atlas_pipelines[pipe_idx]);
                    rpass.draw(0..6, pr);
                    *draw_calls += 1;
                    *sprite_draw_calls += 1;
                }
                drop(rpass);
                self.record_render_pass();
                continue;
            }

            idx += 1;
            let pm = self.cached_plane_masters.get(&pid).cloned();
            let mut pm_alpha = pm.as_ref().map_or(1.0, |m| m.alpha);
            if pm_alpha <= 0.0 {
                // Even when a plane master is muted (`alpha == 0`), populate any live `*` sprite
                // render targets hosted on it (e.g. `makeHologram()`'s `*HoloScanline` overlay)
                // so consumers on visible planes still find their alpha mask populated.
                let has_pending_star = self.scratch_plane_items.get(&pid).is_some_and(|items| {
                    items.iter().any(|it| {
                        matches!(it, PlaneDrawItem::Group(g) if g.target.as_deref().is_some_and(|t| {
                            t.starts_with('*')
                                && mp.sprite_target_slots.contains_key(t)
                                && !mp.rendered_sprite_targets.contains(t)
                        }))
                    })
                });
                if has_pending_star {
                    if pending_composites.iter().any(|&(s, _, _)| s >= scratch_base) {
                        self.flush_pending_scene_composites(
                            device,
                            encoder,
                            scene_target_key,
                            scene_cleared,
                            &mut pending_composites,
                            draw_calls,
                        );
                    }
                    let plane_items = self
                        .scratch_plane_items
                        .get_mut(&pid)
                        .map(std::mem::take)
                        .unwrap_or_default();
                    let depth_base = scratch_base + 2;
                    let mut dummy_cleared = false;
                    for item in &plane_items {
                        if let PlaneDrawItem::Group(group) = item {
                            if group.target.as_deref().is_some_and(|t| {
                                t.starts_with('*')
                                    && mp.sprite_target_slots.contains_key(t)
                                    && !mp.rendered_sprite_targets.contains(t)
                            }) {
                                self.submit_long_frame(
                                    device,
                                    queue,
                                    encoder,
                                    *post_slot_cursor,
                                    *color_slot_cursor,
                                );
                                self.execute_group_item(
                                    device,
                                    queue,
                                    encoder,
                                    assets,
                                    group,
                                    depth_base,
                                    &mut dummy_cleared,
                                    0,
                                    scratch_base,
                                    depth_cap,
                                    logical_size,
                                    use_linear,
                                    mp,
                                    post_slot_cursor,
                                    color_slot_cursor,
                                    draw_calls,
                                    sprite_draw_calls,
                                );
                            }
                        }
                    }
                    self.scratch_plane_items.insert(pid, plane_items);
                }
                continue;
            }
            let replay = mp.referenced_targets.contains(&pid) && !mp.evaluated.insert(pid);
            let (plane_cur, pm_alpha) = if replay {
                let Some(&slot) = mp.rendered_nonempty.get(&pid) else {
                    continue;
                };
                (slot, 1.)
            } else if let Some(&root_pid) = mp.identity_aliases.get(&pid) {
                if let Some(&slot) = mp.rendered_nonempty.get(&root_pid) {
                    mp.rendered_nonempty.insert(pid, slot);
                    if let Some(rt) = pm
                        .as_ref()
                        .and_then(|m| m.render_target.as_ref())
                        .filter(|name| mp.sprite_target_names.contains(*name))
                    {
                        mp.named_target_slots.insert(rt.clone(), slot);
                        mp.named_target_origins.insert(rt.clone(), [0.0, 0.0]);
                        mp.named_target_pivots.remove(rt);
                    }
                }
                continue;
            } else {
                let plane_items = self
                    .scratch_plane_items
                    .get_mut(&pid)
                    .map(std::mem::take)
                    .unwrap_or_default();
                if plane_items.is_empty() {
                    continue;
                }

                // Fast-cull check: if a plane has a non-inverse `alpha` filter referencing an unrendered
                // `render_source` (and no `icon=` mask), skip rendering the plane completely!
                let mut masked_empty = false;
                if let Some(master) = &pm {
                    for f in &master.filters {
                        if f.filter_type.as_deref() == Some("alpha") && f.icon.is_none() {
                            if let Some(rs) = f.render_source.as_deref() {
                                let inverse = (f.flags.unwrap_or(0) & 1) != 0;
                                let resolved = resolve_named_target_slot(mp, rs);
                                if resolved.is_none() && !inverse {
                                    masked_empty = true;
                                    break;
                                }
                            }
                        }
                    }
                }
                if masked_empty {
                    self.scratch_plane_items.insert(pid, plane_items);
                    continue;
                }

                let is_active_game_plate = active_game_plate == Some(pid);
                let ded_slot = mp.target_slot_map.get(&pid).copied();
                let has_post = pm.as_ref().is_some_and(|m| {
                    plane_has_active_filters(&m.filters, reduce_plane_filters)
                        || m.transform.is_some()
                        || m.color.is_some()
                });

                // Direct-to-scene fast path for final visible relay-only planes (e.g. TGStation root
                // plane relaying `*Game rendering plate` + `*Non-Game rendering plate`): composite
                // each direct fullscreen relay straight into `scene_target_key` without an extra
                // scratch render pass + full-screen copy!
                let direct_relays_to_scene = ded_slot.is_none()
                    && !mp.referenced_targets.contains(&pid)
                    && !is_active_game_plate
                    && !has_post
                    && pm_alpha >= 0.999
                    && pm.as_ref().map_or(0, |m| m.blend_mode) <= 1
                    && !(lighting_plane_id == Some(pid) && settings.smooth_lighting)
                    && !(specular_plane_id == Some(pid) && settings.smooth_lighting)
                    && plane_items.iter().all(|it| {
                        if let PlaneDrawItem::Relay {
                            source_target,
                            composed_cm: None,
                            offset_xy,
                            transform: None,
                            is_fullscreen: true,
                            ..
                        } = it
                        {
                            let src_origin = mp
                                .named_target_origins
                                .get(source_target)
                                .copied()
                                .unwrap_or([0.0, 0.0]);
                            (offset_xy[0] - src_origin[0]).abs() < 0.01
                                && (offset_xy[1] - src_origin[1]).abs() < 0.01
                        } else {
                            false
                        }
                    });
                if direct_relays_to_scene {
                    for item in &plane_items {
                        if let PlaneDrawItem::Relay {
                            source_target,
                            blend,
                            alpha,
                            ..
                        } = item
                        {
                            if *alpha <= 0.0 {
                                continue;
                            }
                            let Some(src_slot) = resolve_named_target_slot(mp, source_target)
                            else {
                                continue;
                            };
                            let pipe_idx = blend_mode_pipeline_index(*blend) as usize;
                            let offset = self.stage_post_slot(
                                device,
                                queue,
                                post_slot_cursor,
                                PostUniformRaw {
                                    logical_size,
                                    offset_xy: [0.0, 0.0],
                                    p0: [COMPOSITE_MODE_DIRECT_COPY, *alpha, 0.0, 0.0],
                                    p1: [0.0; 4],
                                    color: [1.0; 4],
                                },
                            );
                            pending_composites.push((src_slot, pipe_idx, offset));
                        }
                    }
                    self.scratch_plane_items.insert(pid, plane_items);
                    continue;
                }

                // Flush batched scene composites before evaluating any plane that could overwrite
                // a queued scratch slot (`>= scratch_base`) or recycled dedicated slot (`ded_slot`).
                if pending_composites
                    .iter()
                    .any(|&(s, _, _)| s >= scratch_base || Some(s) == ded_slot)
                {
                    self.flush_pending_scene_composites(
                        device,
                        encoder,
                        scene_target_key,
                        scene_cleared,
                        &mut pending_composites,
                        draw_calls,
                    );
                }
                let direct_to_ded = ded_slot.is_some()
                    && pm_alpha >= 0.999
                    && !(lighting_plane_id == Some(pid) && settings.smooth_lighting)
                    && !(specular_plane_id == Some(pid) && settings.smooth_lighting)
                    && !has_post
                    && !(is_active_game_plate
                        && (gi_enabled || has_fog || settings.post_enabled()));

                let depth_base = scratch_base + 2;
                let initial_slot = if direct_to_ded {
                    ded_slot.unwrap()
                } else {
                    depth_base
                };

                let rendered = self.execute_plane_items(
                    device,
                    queue,
                    encoder,
                    assets,
                    &plane_items,
                    initial_slot,
                    0,
                    scratch_base,
                    depth_cap,
                    logical_size,
                    use_linear,
                    None,
                    mp,
                    post_slot_cursor,
                    color_slot_cursor,
                    draw_calls,
                    sprite_draw_calls,
                );
                // Put items back into scratch map to preserve Vec allocations across frames.
                self.scratch_plane_items.insert(pid, plane_items);

                if !rendered {
                    continue;
                }

                let mut plane_cur = initial_slot;
                let is_lighting_plane =
                    lighting_plane_id == Some(pid) && settings.smooth_lighting;
                let is_smooth_specular =
                    specular_plane_id == Some(pid) && settings.smooth_lighting;
                if is_lighting_plane || is_smooth_specular {
                    let src = BgTexKey::PlaneTarget(initial_slot);
                    let mut u = PostUniformRaw {
                        logical_size,
                        offset_xy: [0.; 2],
                        p0: [COMPOSITE_MODE_DIRECT_COPY, 1., 0., 0.],
                        p1: [0.; 4],
                        color: [1.; 4],
                    };
                    // Legacy GPU peak extraction needs the original unsmoothed
                    // light field only when smooth_lighting overwrites it; otherwise
                    // GI reuses `ded_slot` directly with zero extra fullscreen copy.
                    if is_lighting_plane && gi_enabled && settings.smooth_lighting {
                        let raw = scratch_base + 2 + (depth_cap + 1) * 3;
                        let pipe = self.composite_pipeline.clone();
                        self.draw_fx(
                            device,
                            queue,
                            encoder,
                            &pipe,
                            src,
                            src,
                            BgTexKey::PlaneTarget(raw),
                            u,
                            false,
                            post_slot_cursor,
                            draw_calls,
                        );
                        mark_slot_full_dirty(&mut mp.slot_dirty_rect, raw);
                        mp.raw_light = Some(raw);
                    }
                    if settings.smooth_lighting {
                        let walls = self.cached_fog_grid.is_some();
                        if walls {
                            self.sync_fog_texture(device, queue);
                        }
                        u.p0[0] = u8::from(walls) as f32;
                        u.offset_xy = self
                            .raster_motion(camera.camera_offset_at(now_ms, self.anim.world_time()))
                            .camera;
                        let dst = depth_base + 1;
                        let pipe = self.world_pipe(device, "fs_smooth_light");
                        self.draw_fx(
                            device,
                            queue,
                            encoder,
                            &pipe,
                            src,
                            if walls { BgTexKey::Fog } else { src },
                            BgTexKey::PlaneTarget(dst),
                            u,
                            true,
                            post_slot_cursor,
                            draw_calls,
                        );
                        mark_slot_full_dirty(&mut mp.slot_dirty_rect, dst);
                        plane_cur = dst;
                    }
                }
                if let Some(master) = &pm {
                    let plane_cm = master.color.map(|m| ColorMatrixGpu::from_byond_matrix(&m));
                    if plane_has_active_filters(&master.filters, reduce_plane_filters)
                        || plane_cm.is_some()
                    {
                        let Some(filtered_slot) = self.execute_filter_chain(
                            device,
                            queue,
                            encoder,
                            assets,
                            plane_cur,
                            depth_base,
                            scratch_base,
                            &master.filters,
                            plane_cm,
                            true,
                            reduce_plane_filters,
                            None,
                            None,
                            logical_size,
                            mp,
                            post_slot_cursor,
                            color_slot_cursor,
                            draw_calls,
                        ) else {
                            continue;
                        };
                        plane_cur = filtered_slot;
                    }
                }

                if let Some(tr) = pm.as_ref().and_then(|m| m.transform) {
                    let dst = if plane_cur == depth_base {
                        depth_base + 1
                    } else {
                        depth_base
                    };
                    let u = build_transformed_relay_uniform_aa(
                        logical_size,
                        [0.; 2],
                        logical_size.map(|v| v * 0.5),
                        Some(tr),
                        pm_alpha,
                        use_linear,
                    );
                    self.ensure_transformed_relay_pipeline(device, 0);
                    let pipe = self.transformed_relay_pipelines[0]
                        .as_ref()
                        .unwrap()
                        .clone();
                    let key = BgTexKey::PlaneTarget(plane_cur);
                    self.draw_fx(
                        device,
                        queue,
                        encoder,
                        &pipe,
                        key,
                        key,
                        BgTexKey::PlaneTarget(dst),
                        u,
                        use_linear,
                        post_slot_cursor,
                        draw_calls,
                    );
                    mark_slot_full_dirty(&mut mp.slot_dirty_rect, dst);
                    plane_cur = dst;
                    pm_alpha = 1.;
                }

                // World-only Radiance Cascades 2D GI & GPU 2D DDA Fog-of-War on tg's `*Game rendering plate`:
                // Runs strictly BEFORE the game plate is snapshotted and relayed beneath HUD / screen planes!
                if is_active_game_plate && (gi_enabled || has_fog || settings.post_enabled()) {
                    if gi_enabled {
                        let rc_t0 = Instant::now();
                        let grid = self.radiance_grid(view, camera, extras, now_ms, settings);
                        let alt_slot = if plane_cur == depth_base {
                            depth_base + 1
                        } else {
                            depth_base
                        };
                        let lighting_slot = mp.raw_light.or_else(|| {
                            lighting_plane_id.and_then(|lp| mp.rendered_nonempty.get(&lp).copied())
                        });
                        let emissive_slot =
                            emissive_plane_id.and_then(|ep| mp.rendered_nonempty.get(&ep).copied());
                        let src_view = &self.plane_targets[plane_cur].view;
                        let dst_view = &self.plane_targets[alt_slot].view;
                        let lighting_view = lighting_slot.map(|s| &self.plane_targets[s].view);
                        let emissive_view = emissive_slot.map(|s| &self.plane_targets[s].view);
                        let shader = &self.shader_module;
                        let rc_pass = self.radiance_cascades.get_or_insert_with(|| {
                            RadianceCascadesPass::new(device, shader, TARGET_FORMAT)
                        });
                        let (reused, rc_passes) = rc_pass.execute_with_scene_counted(
                            device,
                            queue,
                            encoder,
                            &grid,
                            src_view,
                            dst_view,
                            lighting_view,
                            emissive_view,
                            true,
                            logical_size,
                            settings.gi_intensity,
                        );
                        self.reuse_static_gi = reused;
                        self.record_passes(rc_passes);
                        self.rc_grid.cached = Some(grid);
                        mark_slot_full_dirty(&mut mp.slot_dirty_rect, alt_slot);
                        plane_cur = alt_slot;
                        *draw_calls += 1;
                        *rc_encode_ms = rc_t0.elapsed().as_secs_f32() * 1000.0;
                        *world_fx_applied = true;
                    }
                    if settings.post_enabled() {
                        let dst = if plane_cur == depth_base {
                            depth_base + 1
                        } else {
                            depth_base
                        };
                        self.world_post(
                            device,
                            queue,
                            encoder,
                            settings,
                            logical_size,
                            BgTexKey::PlaneTarget(plane_cur),
                            emissive_plane_id.and_then(|p| mp.rendered_nonempty.get(&p).copied()),
                            BgTexKey::PlaneTarget(dst),
                            post_slot_cursor,
                            draw_calls,
                        );
                        mark_slot_full_dirty(&mut mp.slot_dirty_rect, dst);
                        plane_cur = dst;
                        *world_fx_applied = true;
                    }
                    if has_fog && self.cached_fog_grid.is_some() {
                        let eye_tile = camera.eye_grid_pos(now_ms);
                        let q_cam = self
                            .raster_motion(camera.camera_offset_at(now_ms, self.anim.world_time()))
                            .camera;
                        let alt_slot = if plane_cur == depth_base {
                            depth_base + 1
                        } else {
                            depth_base
                        };
                        if self.encode_two_pass_fog(
                            device,
                            queue,
                            encoder,
                            BgTexKey::PlaneTarget(plane_cur),
                            BgTexKey::PlaneTarget(alt_slot),
                            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            logical_size,
                            q_cam,
                            eye_tile,
                            post_slot_cursor,
                            draw_calls,
                        ) {
                            mark_slot_full_dirty(&mut mp.slot_dirty_rect, alt_slot);
                            plane_cur = alt_slot;
                            *fog_active = true;
                            *world_fx_applied = true;
                        }
                    }
                }

                // Snapshot into `ded_slot` if this plane is referenced as a `render_target`.
                if let Some(ds) = ded_slot {
                    if plane_cur != ds {
                        let offset = self.stage_post_slot(
                            device,
                            queue,
                            post_slot_cursor,
                            PostUniformRaw {
                                logical_size,
                                offset_xy: [0.0, 0.0],
                                p0: [COMPOSITE_MODE_DIRECT_COPY, pm_alpha, 0.0, 0.0],
                                p1: [0.0; 4],
                                color: [1.0; 4],
                            },
                        );
                        let src_key = BgTexKey::PlaneTarget(plane_cur);
                        self.ensure_post_bg(device, src_key, src_key);
                        let bg = &self.cached_post_bgs[&(src_key, src_key)];
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_ss13_target_snapshot"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[ds].view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        rpass.set_pipeline(&self.composite_pipeline);
                        rpass.set_bind_group(0, bg, &[offset]);
                        rpass.draw(0..4, 0..1);
                        drop(rpass);
                        *draw_calls += 1;
                        self.record_render_pass();
                        mark_slot_full_dirty(&mut mp.slot_dirty_rect, ds);
                    }
                    mp.rendered_nonempty.insert(pid, ds);
                    // Unambiguous plane names resolve via rendered_nonempty.
                    if let Some(rt) = pm
                        .as_ref()
                        .and_then(|m| m.render_target.as_ref())
                        .filter(|name| mp.sprite_target_names.contains(*name))
                    {
                        mp.named_target_slots.insert(rt.clone(), ds);
                        mp.named_target_origins.insert(rt.clone(), [0.0, 0.0]);
                        mp.named_target_pivots.remove(rt);
                    }
                }

                if mp.referenced_targets.contains(&pid) {
                    continue;
                }
                (plane_cur, pm_alpha)
            };
            // Queue visible non-star plane composite onto `scene_target_key` so consecutive
            // pre-evaluated / distinct-slot planes merge into a single hardware-ROP RenderPass.
            {
                let blend_mode = pm.as_ref().map_or(0, |m| m.blend_mode);
                let pipe_idx = blend_mode_pipeline_index(blend_mode) as usize;
                let offset = self.stage_post_slot(
                    device,
                    queue,
                    post_slot_cursor,
                    PostUniformRaw {
                        logical_size,
                        offset_xy: [0.0, 0.0],
                        p0: [COMPOSITE_MODE_DIRECT_COPY, pm_alpha, 0.0, 0.0],
                        p1: [0.0; 4],
                        color: [1.0; 4],
                    },
                );
                pending_composites.push((plane_cur, pipe_idx, offset));
            }
        }
        self.flush_pending_scene_composites(
            device,
            encoder,
            scene_target_key,
            scene_cleared,
            &mut pending_composites,
            draw_calls,
        );
        mp.pending_scene_composites = pending_composites;
    }

    /// Recursively execute `PlaneDrawItem`s (`Sprites`, positioned/transformed `Relay`s, and nested
    /// `KEEP_TOGETHER`/filtered/targeted `Group`s) into `dst_slot`. Returns `true` if anything drew.
    #[allow(clippy::too_many_arguments)]
    fn execute_plane_items(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        assets: &AssetManager,
        items: &[PlaneDrawItem],
        dst_slot: usize,
        depth: usize,
        scratch_base: usize,
        depth_cap: usize,
        logical_size: [f32; 2],
        use_linear: bool,
        scissor: Option<[u32; 4]>,
        mp: &mut MultiPlaneScratch,
        post_slot_cursor: &mut usize,
        color_slot_cursor: &mut usize,
        draw_calls: &mut usize,
        sprite_draw_calls: &mut usize,
    ) -> bool {
        let mut dst_cleared = false;
        self.execute_plane_items_into(
            device,
            queue,
            encoder,
            assets,
            items,
            dst_slot,
            &mut dst_cleared,
            depth,
            scratch_base,
            depth_cap,
            logical_size,
            use_linear,
            scissor,
            mp,
            post_slot_cursor,
            color_slot_cursor,
            draw_calls,
            sprite_draw_calls,
        );
        dst_cleared
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_plane_items_into(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        assets: &AssetManager,
        items: &[PlaneDrawItem],
        dst_slot: usize,
        dst_cleared_in: &mut bool,
        depth: usize,
        scratch_base: usize,
        depth_cap: usize,
        logical_size: [f32; 2],
        use_linear: bool,
        scissor: Option<[u32; 4]>,
        mp: &mut MultiPlaneScratch,
        post_slot_cursor: &mut usize,
        color_slot_cursor: &mut usize,
        draw_calls: &mut usize,
        sprite_draw_calls: &mut usize,
    ) {
        let mut dst_cleared = *dst_cleared_in;
        let depth_base = scratch_base + 2;
        let relay_cm_slot = depth_base + depth.min(depth_cap) * 3 + 2;

        // Pass 0: Pre-render `*`-star sprite target producers on this plane (e.g. `GLOB.starlight_objects[1]`
        // on `LIGHTING_PLANE` with `screen = true`, producing `*space_overlay_target0`) BEFORE same-plane
        // consumers (`GLOB.starlight_overlays[1]` with `screen = false`) read from them. Eliminates
        // same-plane read-before-write & previous-frame slot-churn flicker during smooth-camera glides.
        for item in items {
            if let PlaneDrawItem::Group(group) = item {
                if group
                    .target
                    .as_deref()
                    .is_some_and(|t| t.starts_with('*') && !mp.rendered_sprite_targets.contains(t))
                {
                    self.submit_long_frame(
                        device,
                        queue,
                        encoder,
                        *post_slot_cursor,
                        *color_slot_cursor,
                    );
                    self.execute_group_item(
                        device,
                        queue,
                        encoder,
                        assets,
                        group,
                        dst_slot,
                        &mut dst_cleared,
                        depth,
                        scratch_base,
                        depth_cap,
                        logical_size,
                        use_linear,
                        mp,
                        post_slot_cursor,
                        color_slot_cursor,
                        draw_calls,
                        sprite_draw_calls,
                    );
                }
            }
        }

        let out_w = self.output_target.width.max(1);
        let out_h = self.output_target.height.max(1);
        let item_count = items.len();
        let mut i = 0usize;

        while i < item_count {
            self.submit_long_frame(
                device,
                queue,
                encoder,
                *post_slot_cursor,
                *color_slot_cursor,
            );
            match &items[i] {
                PlaneDrawItem::Sprites { .. }
                | PlaneDrawItem::Relay {
                    composed_cm: None, ..
                } => {
                    // Merge consecutive `Sprites` and direct (`composed_cm: None`) `Relay` items
                    // targeting the same `dst_slot` into a single RenderPass!
                    let start = i;
                    let mut has_direct_relay = false;
                    let mut has_sprite = false;
                    while i < item_count {
                        match &items[i] {
                            PlaneDrawItem::Sprites { .. } => {
                                has_sprite = true;
                                i += 1;
                            }
                            PlaneDrawItem::Relay {
                                composed_cm: None, ..
                            } => {
                                has_direct_relay = true;
                                i += 1;
                            }
                            _ => break,
                        }
                    }

                    // Pre-stage uniforms, pipelines, and bind groups for any direct relays in this run.
                    let mut prepared_relays: Vec<(usize, PreparedDirectRelay)> = Vec::new();
                    if has_direct_relay {
                        for (rel_idx, item) in items[start..i].iter().enumerate() {
                            let PlaneDrawItem::Relay {
                                source_target,
                                blend,
                                alpha,
                                composed_cm: None,
                                offset_xy,
                                pivot,
                                transform,
                                is_fullscreen,
                            } = item
                            else {
                                continue;
                            };
                            let Some(src_slot) = resolve_named_target_slot(mp, source_target)
                            else {
                                continue;
                            };
                            let src_origin = mp
                                .named_target_origins
                                .get(source_target)
                                .copied()
                                .unwrap_or([0.0, 0.0]);
                            let delta = [offset_xy[0] - src_origin[0], offset_xy[1] - src_origin[1]];
                            let direct_fullscreen = *is_fullscreen
                                && delta[0].abs() < 0.01
                                && delta[1].abs() < 0.01
                                && transform.is_none();
                            let src_key = BgTexKey::PlaneTarget(src_slot);
                            let pipe_idx = blend_mode_pipeline_index(*blend) as usize;
                            let (uniform_offset, use_linear_bg) = if direct_fullscreen {
                                let offset = self.stage_post_slot(
                                    device,
                                    queue,
                                    post_slot_cursor,
                                    PostUniformRaw {
                                        logical_size,
                                        offset_xy: [0.0, 0.0],
                                        p0: [COMPOSITE_MODE_DIRECT_COPY, *alpha, 0.0, 0.0],
                                        p1: [0.0; 4],
                                        color: [1.0; 4],
                                    },
                                );
                                (offset, false)
                            } else {
                                let eff_pivot = mp
                                    .named_target_pivots
                                    .get(source_target)
                                    .copied()
                                    .unwrap_or(*pivot);
                                let u = build_transformed_relay_uniform_aa(
                                    logical_size,
                                    delta,
                                    eff_pivot,
                                    *transform,
                                    *alpha,
                                    use_linear,
                                );
                                let offset = self.stage_post_slot(device, queue, post_slot_cursor, u);
                                self.ensure_transformed_relay_pipeline(device, pipe_idx);
                                (offset, use_linear)
                            };
                            prepared_relays.push((
                                start + rel_idx,
                                PreparedDirectRelay {
                                    direct_fullscreen,
                                    pipe_idx,
                                    src_key,
                                    use_linear_bg,
                                    uniform_offset,
                                },
                            ));
                        }
                    }

                    if !has_sprite && prepared_relays.is_empty() {
                        continue;
                    }

                    // Populate post BindGroups strictly AFTER all `stage_post_slot` calls in this
                    // batch so a mid-batch `post_buf` grow can never evict an earlier relay's BG.
                    for (_, rel) in &prepared_relays {
                        if !rel.direct_fullscreen && rel.use_linear_bg {
                            self.ensure_post_bg_linear(device, rel.src_key, rel.src_key);
                        } else {
                            self.ensure_post_bg(device, rel.src_key, rel.src_key);
                        }
                    }

                    let eff_scissor = if prepared_relays.is_empty() {
                        scissor
                    } else {
                        None
                    };
                    let (load_op, clear_rect) = if dst_cleared {
                        expand_slot_dirty(&mut mp.slot_dirty_rect, dst_slot, eff_scissor);
                        (wgpu::LoadOp::Load, None)
                    } else {
                        dst_cleared = true;
                        prepare_slot_clear(
                            &mut mp.slot_dirty_rect,
                            dst_slot,
                            eff_scissor,
                            out_w,
                            out_h,
                        )
                    };
                    let clear_pipe = clear_rect
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));

                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_ss13_plane_sprites"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[dst_slot].view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                        rpass.set_scissor_rect(cx, cy, cw, ch);
                        rpass.set_pipeline(pipe);
                        rpass.draw(0..4, 0..1);
                    }
                    if let Some([sx, sy, sw, sh]) = eff_scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    } else if clear_rect.is_some() {
                        rpass.set_scissor_rect(0, 0, out_w, out_h);
                    }

                    let mut atlas_bg_bound = false;
                    let mut cur_linear: Option<bool> = None;
                    let mut relay_cursor = 0usize;
                    for (offset_idx, item) in items[start..i].iter().enumerate() {
                        let abs_idx = start + offset_idx;
                        match item {
                            PlaneDrawItem::Sprites {
                                blend_bucket,
                                range,
                            } => {
                                if !atlas_bg_bound {
                                    rpass.set_bind_group(0, &self.atlas_scene_bg, &[]);
                                    atlas_bg_bound = true;
                                }
                                let force_nearest = (*blend_bucket & BLEND_BUCKET_FORCE_NEAREST) != 0;
                                let pipe_idx = (*blend_bucket & !BLEND_BUCKET_FORCE_NEAREST) as usize;
                                let want_linear = use_linear && !force_nearest;
                                if cur_linear != Some(want_linear) {
                                    rpass.set_bind_group(
                                        1,
                                        self.mega_atlas.bind_group(want_linear),
                                        &[],
                                    );
                                    cur_linear = Some(want_linear);
                                }
                                rpass.set_pipeline(&self.atlas_pipelines[pipe_idx]);
                                rpass.draw(0..6, range.clone());
                                *draw_calls += 1;
                                *sprite_draw_calls += 1;
                            }
                            PlaneDrawItem::Relay { .. } => {
                                if let Some((_, rel)) = prepared_relays
                                    .get(relay_cursor)
                                    .filter(|(idx, _)| *idx == abs_idx)
                                {
                                    relay_cursor += 1;
                                    atlas_bg_bound = false;
                                    cur_linear = None;
                                    if rel.direct_fullscreen {
                                        let bg = &self.cached_post_bgs[&(rel.src_key, rel.src_key)];
                                        rpass.set_pipeline(
                                            &self.plane_composite_pipelines[rel.pipe_idx],
                                        );
                                        rpass.set_bind_group(0, bg, &[rel.uniform_offset]);
                                    } else {
                                        let bg = if rel.use_linear_bg {
                                            &self.cached_post_linear_bgs
                                                [&(rel.src_key, rel.src_key)]
                                        } else {
                                            &self.cached_post_bgs[&(rel.src_key, rel.src_key)]
                                        };
                                        rpass.set_pipeline(
                                            self.transformed_relay_pipelines[rel.pipe_idx]
                                                .as_ref()
                                                .expect("transformed_relay_pipeline ensured"),
                                        );
                                        rpass.set_bind_group(0, bg, &[rel.uniform_offset]);
                                    }
                                    rpass.draw(0..4, 0..1);
                                    *draw_calls += 1;
                                }
                            }
                            PlaneDrawItem::Group(_) => unreachable!(),
                        }
                    }
                    drop(rpass);
                    self.record_render_pass();
                }
                PlaneDrawItem::Relay {
                    source_target,
                    blend,
                    alpha,
                    composed_cm: Some(run),
                    offset_xy,
                    pivot,
                    transform,
                    is_fullscreen,
                } => {
                    i += 1;
                    let Some(src_slot) = resolve_named_target_slot(mp, source_target) else {
                        continue;
                    };
                    let src_origin = mp
                        .named_target_origins
                        .get(source_target)
                        .copied()
                        .unwrap_or([0.0, 0.0]);

                    let delta = [offset_xy[0] - src_origin[0], offset_xy[1] - src_origin[1]];
                    let direct_fullscreen = *is_fullscreen
                        && delta[0].abs() < 0.01
                        && delta[1].abs() < 0.01
                        && transform.is_none();
                    let can_write_direct =
                        !dst_cleared && direct_fullscreen && *alpha >= 0.999 && *blend <= 2;

                    let run_slice = run.as_slice();
                    let mut eff_src_slot = src_slot;
                    let mut wrote_directly = false;
                    for (idx, &cm_gpu) in run_slice.iter().enumerate() {
                        self.submit_long_frame(
                            device,
                            queue,
                            encoder,
                            *post_slot_cursor,
                            *color_slot_cursor,
                        );
                        let is_last = idx + 1 == run_slice.len();
                        let direct_last = can_write_direct && is_last && eff_src_slot != dst_slot;
                        let dst = if direct_last {
                            wrote_directly = true;
                            dst_slot
                        } else if eff_src_slot == relay_cm_slot {
                            scratch_base
                        } else {
                            relay_cm_slot
                        };
                        let cm_off = self.stage_plane_color_slot(
                            device,
                            queue,
                            color_slot_cursor,
                            cm_gpu,
                            idx != 0,
                            !is_last,
                        );
                        let src_key = BgTexKey::PlaneTarget(eff_src_slot);
                        self.ensure_plane_color_bg(device, src_key);
                        let cm_bg = &self.cached_plane_color_bgs[&src_key];
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_ss13_relay_color_matrix"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[dst].view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        rpass.set_pipeline(&self.plane_color_pipeline);
                        rpass.set_bind_group(0, cm_bg, &[cm_off]);
                        rpass.draw(0..4, 0..1);
                        drop(rpass);
                        *draw_calls += 1;
                        self.record_render_pass();
                        mark_slot_full_dirty(&mut mp.slot_dirty_rect, dst);
                        eff_src_slot = dst;
                    }
                    if wrote_directly {
                        dst_cleared = true;
                        continue;
                    }

                    let src_key = BgTexKey::PlaneTarget(eff_src_slot);
                    let pipe_idx = blend_mode_pipeline_index(*blend) as usize;
                    let load_op = if dst_cleared {
                        expand_slot_dirty(&mut mp.slot_dirty_rect, dst_slot, None);
                        wgpu::LoadOp::Load
                    } else {
                        dst_cleared = true;
                        mark_slot_full_dirty(&mut mp.slot_dirty_rect, dst_slot);
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    };

                    if direct_fullscreen {
                        let offset = self.stage_post_slot(
                            device,
                            queue,
                            post_slot_cursor,
                            PostUniformRaw {
                                logical_size,
                                offset_xy: [0.0, 0.0],
                                p0: [COMPOSITE_MODE_DIRECT_COPY, *alpha, 0.0, 0.0],
                                p1: [0.0; 4],
                                color: [1.0; 4],
                            },
                        );
                        self.ensure_post_bg(device, src_key, src_key);
                        let bg = &self.cached_post_bgs[&(src_key, src_key)];
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_ss13_relay_hw_composite"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[dst_slot].view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: load_op,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        rpass.set_pipeline(&self.plane_composite_pipelines[pipe_idx]);
                        rpass.set_bind_group(0, bg, &[offset]);
                        rpass.draw(0..4, 0..1);
                        drop(rpass);
                        *draw_calls += 1;
                        self.record_render_pass();
                    } else {
                        let eff_pivot = mp
                            .named_target_pivots
                            .get(source_target)
                            .copied()
                            .unwrap_or(*pivot);
                        let u = build_transformed_relay_uniform_aa(
                            logical_size,
                            delta,
                            eff_pivot,
                            *transform,
                            *alpha,
                            use_linear,
                        );
                        let offset = self.stage_post_slot(device, queue, post_slot_cursor, u);
                        self.ensure_transformed_relay_pipeline(device, pipe_idx);
                        let bg = if use_linear {
                            self.ensure_post_bg_linear(device, src_key, src_key);
                            &self.cached_post_linear_bgs[&(src_key, src_key)]
                        } else {
                            self.ensure_post_bg(device, src_key, src_key);
                            &self.cached_post_bgs[&(src_key, src_key)]
                        };
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_ss13_relay_transformed_composite"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[dst_slot].view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: load_op,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        rpass.set_pipeline(
                            self.transformed_relay_pipelines[pipe_idx]
                                .as_ref()
                                .expect("transformed_relay_pipeline ensured"),
                        );
                        rpass.set_bind_group(0, bg, &[offset]);
                        rpass.draw(0..4, 0..1);
                        drop(rpass);
                        *draw_calls += 1;
                        self.record_render_pass();
                    }
                }
                PlaneDrawItem::Group(group) => {
                    i += 1;
                    if group.target.as_deref().is_some_and(|t| {
                        t.starts_with('*') && mp.rendered_sprite_targets.contains(t)
                    }) {
                        continue;
                    }
                    self.execute_group_item(
                        device,
                        queue,
                        encoder,
                        assets,
                        group,
                        dst_slot,
                        &mut dst_cleared,
                        depth,
                        scratch_base,
                        depth_cap,
                        logical_size,
                        use_linear,
                        mp,
                        post_slot_cursor,
                        color_slot_cursor,
                        draw_calls,
                        sprite_draw_calls,
                    );
                }
            }
        }
        *dst_cleared_in = dst_cleared;
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_group_item(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        assets: &AssetManager,
        group: &PlaneGroupItem,
        dst_slot: usize,
        dst_cleared: &mut bool,
        depth: usize,
        scratch_base: usize,
        depth_cap: usize,
        logical_size: [f32; 2],
        use_linear: bool,
        mp: &mut MultiPlaneScratch,
        post_slot_cursor: &mut usize,
        color_slot_cursor: &mut usize,
        draw_calls: &mut usize,
        sprite_draw_calls: &mut usize,
    ) {
        if group.alpha <= 0.0 {
            return;
        }
        // Compute tight padded physical scissor rect for this `KEEP_TOGETHER` / filtered group:
        // cuts per-sprite filtered group GPU fragment work by 50x-200x and culls offscreen groups!
        let out_w = self.output_target.width.max(1);
        let out_h = self.output_target.height.max(1);
        let group_scissor: Option<[u32; 4]> =
            compute_group_logical_aabb(group, &self.scratch_instances)
                .map(|aabb| logical_aabb_to_scissor_rect(aabb, logical_size, out_w, out_h));
        if let Some([_, _, sw, sh]) = group_scissor {
            if (sw == 0 || sh == 0) && group.target.is_none() {
                return;
            }
        }
        let active_scissor = group_scissor.filter(|&[_, _, sw, sh]| sw > 0 && sh > 0);
        let depth_base = scratch_base + 2;
        let child_depth = depth + 1;
        let child_base = depth_base + child_depth * 3;
        // Graceful fallback when `plane_targets` cap limits nested group recursion depth:
        // inline non-star group items directly into `dst_slot` instead of aliasing or overflowing.
        if child_depth > depth_cap || child_base + 2 >= self.plane_targets.len() {
            if group.target.as_deref().is_some_and(|t| t.starts_with('*')) {
                return;
            }
            self.execute_plane_items_into(
                device,
                queue,
                encoder,
                assets,
                &group.items,
                dst_slot,
                dst_cleared,
                depth,
                scratch_base,
                depth_cap,
                logical_size,
                use_linear,
                active_scissor,
                mp,
                post_slot_cursor,
                color_slot_cursor,
                draw_calls,
                sprite_draw_calls,
            );
            return;
        }
        let rendered = self.execute_plane_items(
            device,
            queue,
            encoder,
            assets,
            &group.items,
            child_base,
            child_depth,
            scratch_base,
            depth_cap,
            logical_size,
            use_linear,
            active_scissor,
            mp,
            post_slot_cursor,
            color_slot_cursor,
            draw_calls,
            sprite_draw_calls,
        );
        if !rendered && group.filters.is_empty() {
            return;
        }
        // If a filter like `rays` / `layer` operates on an empty group, ensure cleared.
        if !rendered {
            let _clr = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_ss13_empty_group_clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.plane_targets[child_base].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            drop(_clr);
            self.record_render_pass();
            mark_slot_clean(&mut mp.slot_dirty_rect, child_base);
        }

        let mut grp_cur = child_base;
        let grp_s0 = child_base;
        let grp_s1 = child_base + 1;
        let next_grp_alt = |c: usize| -> usize { if c == grp_s0 { grp_s1 } else { grp_s0 } };
        let mut group_alpha_applied = false;
        let mut group_transform_applied = false;

        // BYOND & Web appearance evaluation order:
        //   1. Render group items (already in `grp_cur = child_base`)
        //   2. Apply appearance color matrix (`group.composed_cm`)
        //   3. If `group.filters` is non-empty: apply `group.alpha` and `group.transform`
        //      BEFORE filters so filters run in final transformed space, anchored at
        //      `Some(filter_origin)` (`group.pivot`) instead of viewport center.
        if let Some(run) = &group.composed_cm {
            for (idx, &cm_gpu) in run.as_slice().iter().enumerate() {
                self.submit_long_frame(
                    device,
                    queue,
                    encoder,
                    *post_slot_cursor,
                    *color_slot_cursor,
                );
                let alt = next_grp_alt(grp_cur);
                let offset = self.stage_plane_color_slot(
                    device,
                    queue,
                    color_slot_cursor,
                    cm_gpu,
                    idx != 0,
                    idx + 1 < run.as_slice().len(),
                );
                let src_key = BgTexKey::PlaneTarget(grp_cur);
                self.ensure_plane_color_bg(device, src_key);
                let (load_op, clear_rect) = prepare_slot_clear(
                    &mut mp.slot_dirty_rect,
                    alt,
                    active_scissor,
                    out_w,
                    out_h,
                );
                let clear_pipe = clear_rect
                    .is_some()
                    .then(|| self.ensure_clear_transparent_pipeline(device));
                let bg = &self.cached_plane_color_bgs[&src_key];
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_group_color_matrix"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.plane_targets[alt].view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: load_op,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                    rpass.set_scissor_rect(cx, cy, cw, ch);
                    rpass.set_pipeline(pipe);
                    rpass.draw(0..4, 0..1);
                }
                rpass.set_pipeline(&self.plane_color_pipeline);
                if let Some([sx, sy, sw, sh]) = active_scissor {
                    rpass.set_scissor_rect(sx, sy, sw, sh);
                }
                rpass.set_bind_group(0, bg, &[offset]);
                rpass.draw(0..4, 0..1);
                drop(rpass);
                *draw_calls += 1;
                self.record_render_pass();
                grp_cur = alt;
            }
        }

        if !group.filters.is_empty() {
            if group.transform.is_some() || group.alpha < 0.999 {
                let alt = next_grp_alt(grp_cur);
                let src_key = BgTexKey::PlaneTarget(grp_cur);
                let use_tr = group.transform.is_some();
                let offset = if use_tr {
                    self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_transformed_relay_uniform_aa(
                            logical_size,
                            [0.0, 0.0],
                            group.pivot,
                            group.transform,
                            group.alpha,
                            use_linear,
                        ),
                    )
                } else {
                    self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        PostUniformRaw {
                            logical_size,
                            offset_xy: [0.0, 0.0],
                            p0: [COMPOSITE_MODE_DIRECT_COPY, group.alpha, 0.0, 0.0],
                            p1: [0.0; 4],
                            color: [1.0; 4],
                        },
                    )
                };
                if use_tr {
                    self.ensure_transformed_relay_pipeline(device, 0);
                }
                let (load_op, clear_rect) = prepare_slot_clear(
                    &mut mp.slot_dirty_rect,
                    alt,
                    active_scissor,
                    out_w,
                    out_h,
                );
                let clear_pipe = clear_rect
                    .is_some()
                    .then(|| self.ensure_clear_transparent_pipeline(device));
                let bg = if use_tr && use_linear {
                    self.ensure_post_bg_linear(device, src_key, src_key);
                    &self.cached_post_linear_bgs[&(src_key, src_key)]
                } else {
                    self.ensure_post_bg(device, src_key, src_key);
                    &self.cached_post_bgs[&(src_key, src_key)]
                };
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_group_pre_filter_transform"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.plane_targets[alt].view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: load_op,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                    rpass.set_scissor_rect(cx, cy, cw, ch);
                    rpass.set_pipeline(pipe);
                    rpass.draw(0..4, 0..1);
                }
                if use_tr {
                    rpass.set_pipeline(
                        self.transformed_relay_pipelines[0]
                            .as_ref()
                            .expect("transformed_relay_pipeline[0] ensured"),
                    );
                } else {
                    rpass.set_pipeline(&self.composite_pipeline);
                }
                if let Some([sx, sy, sw, sh]) = active_scissor {
                    rpass.set_scissor_rect(sx, sy, sw, sh);
                }
                rpass.set_bind_group(0, bg, &[offset]);
                rpass.draw(0..4, 0..1);
                drop(rpass);
                *draw_calls += 1;
                self.record_render_pass();
                grp_cur = alt;
                group_alpha_applied = true;
                group_transform_applied = true;
            }

            let filter_origin = match group.transform {
                Some(tr) if group_transform_applied => {
                    [group.pivot[0] + tr[2], group.pivot[1] + tr[5]]
                }
                _ => group.pivot,
            };
            let Some(filtered_slot) = self.execute_filter_chain(
                device,
                queue,
                encoder,
                assets,
                grp_cur,
                child_base,
                scratch_base,
                &group.filters,
                None,
                false,
                false,
                Some(filter_origin),
                active_scissor,
                logical_size,
                mp,
                post_slot_cursor,
                color_slot_cursor,
                draw_calls,
            ) else {
                return;
            };
            grp_cur = filtered_slot;
        }

        let final_alpha = if group_alpha_applied {
            1.0
        } else {
            group.alpha
        };
        let final_transform = if group_transform_applied {
            None
        } else {
            group.transform
        };

        // Publish to dedicated sprite render target slot if `render_target` is set!
        let mut is_star_target = false;
        if let Some(tname) = &group.target {
            is_star_target = tname.starts_with('*');
            if let Some(&tslot) = mp.sprite_target_slots.get(tname) {
                let src_key = BgTexKey::PlaneTarget(grp_cur);
                let use_tr = final_transform.is_some();
                let offset = if use_tr {
                    self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_transformed_relay_uniform_aa(
                            logical_size,
                            [0.0, 0.0],
                            group.pivot,
                            final_transform,
                            final_alpha,
                            use_linear,
                        ),
                    )
                } else {
                    self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        PostUniformRaw {
                            logical_size,
                            offset_xy: [0.0, 0.0],
                            p0: [COMPOSITE_MODE_DIRECT_COPY, final_alpha, 0.0, 0.0],
                            p1: [0.0; 4],
                            color: [1.0; 4],
                        },
                    )
                };
                if use_tr {
                    self.ensure_transformed_relay_pipeline(device, 0);
                }
                let (load_op_t, clear_rect_t) = prepare_slot_clear(
                    &mut mp.slot_dirty_rect,
                    tslot,
                    active_scissor,
                    out_w,
                    out_h,
                );
                let clear_pipe_t = clear_rect_t
                    .is_some()
                    .then(|| self.ensure_clear_transparent_pipeline(device));
                let bg = if use_tr && use_linear {
                    self.ensure_post_bg_linear(device, src_key, src_key);
                    &self.cached_post_linear_bgs[&(src_key, src_key)]
                } else {
                    self.ensure_post_bg(device, src_key, src_key);
                    &self.cached_post_bgs[&(src_key, src_key)]
                };
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_ss13_sprite_target_snapshot"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.plane_targets[tslot].view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: load_op_t,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect_t, clear_pipe_t.as_ref())
                {
                    rpass.set_scissor_rect(cx, cy, cw, ch);
                    rpass.set_pipeline(pipe);
                    rpass.draw(0..4, 0..1);
                }
                if use_tr {
                    rpass.set_pipeline(
                        self.transformed_relay_pipelines[0]
                            .as_ref()
                            .expect("transformed_relay_pipeline[0] ensured"),
                    );
                } else {
                    rpass.set_pipeline(&self.composite_pipeline);
                }
                if let Some([sx, sy, sw, sh]) = active_scissor {
                    rpass.set_scissor_rect(sx, sy, sw, sh);
                }
                rpass.set_bind_group(0, bg, &[offset]);
                rpass.draw(0..4, 0..1);
                drop(rpass);
                *draw_calls += 1;
                self.record_render_pass();
                mp.named_target_slots.insert(tname.clone(), tslot);
                mp.named_target_origins
                    .insert(tname.clone(), group.origin_xy);
                let published_pivot = match group.transform {
                    Some(tr) => [group.pivot[0] + tr[2], group.pivot[1] + tr[5]],
                    None => group.pivot,
                };
                mp.named_target_pivots
                    .insert(tname.clone(), published_pivot);
                if is_star_target {
                    mp.rendered_sprite_targets.insert(tname.clone());
                }
            }
        }

        if is_star_target {
            return;
        }

        // Composite the finished `KEEP_TOGETHER` / filtered group into `dst_slot`!
        let src_key = BgTexKey::PlaneTarget(grp_cur);
        let pipe_idx = blend_mode_pipeline_index(group.blend) as usize;
        let (load_op, clear_rect) = if *dst_cleared {
            expand_slot_dirty(&mut mp.slot_dirty_rect, dst_slot, active_scissor);
            (wgpu::LoadOp::Load, None)
        } else {
            *dst_cleared = true;
            prepare_slot_clear(
                &mut mp.slot_dirty_rect,
                dst_slot,
                active_scissor,
                out_w,
                out_h,
            )
        };
        let clear_pipe = clear_rect
            .is_some()
            .then(|| self.ensure_clear_transparent_pipeline(device));

        if final_transform.is_some() {
            let offset = self.stage_post_slot(
                device,
                queue,
                post_slot_cursor,
                build_transformed_relay_uniform_aa(
                    logical_size,
                    [0.0, 0.0],
                    group.pivot,
                    final_transform,
                    final_alpha,
                    use_linear,
                ),
            );
            self.ensure_transformed_relay_pipeline(device, pipe_idx);
            let bg = if use_linear {
                self.ensure_post_bg_linear(device, src_key, src_key);
                &self.cached_post_linear_bgs[&(src_key, src_key)]
            } else {
                self.ensure_post_bg(device, src_key, src_key);
                &self.cached_post_bgs[&(src_key, src_key)]
            };
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_ss13_group_transformed_composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.plane_targets[dst_slot].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: load_op,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                rpass.set_scissor_rect(cx, cy, cw, ch);
                rpass.set_pipeline(pipe);
                rpass.draw(0..4, 0..1);
            }
            rpass.set_pipeline(
                self.transformed_relay_pipelines[pipe_idx]
                    .as_ref()
                    .expect("transformed_relay_pipeline ensured"),
            );
            if let Some([sx, sy, sw, sh]) = active_scissor {
                rpass.set_scissor_rect(sx, sy, sw, sh);
            }
            rpass.set_bind_group(0, bg, &[offset]);
            rpass.draw(0..4, 0..1);
            drop(rpass);
            *draw_calls += 1;
            self.record_render_pass();
        } else {
            let offset = self.stage_post_slot(
                device,
                queue,
                post_slot_cursor,
                PostUniformRaw {
                    logical_size,
                    offset_xy: [0.0, 0.0],
                    p0: [COMPOSITE_MODE_DIRECT_COPY, final_alpha, 0.0, 0.0],
                    p1: [0.0; 4],
                    color: [1.0; 4],
                },
            );
            self.ensure_post_bg(device, src_key, src_key);
            let bg = &self.cached_post_bgs[&(src_key, src_key)];
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_ss13_group_hw_composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.plane_targets[dst_slot].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: load_op,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                rpass.set_scissor_rect(cx, cy, cw, ch);
                rpass.set_pipeline(pipe);
                rpass.draw(0..4, 0..1);
            }
            rpass.set_pipeline(&self.plane_composite_pipelines[pipe_idx]);
            if let Some([sx, sy, sw, sh]) = active_scissor {
                rpass.set_scissor_rect(sx, sy, sw, sh);
            }
            rpass.set_bind_group(0, bg, &[offset]);
            rpass.draw(0..4, 0..1);
            drop(rpass);
            *draw_calls += 1;
            self.record_render_pass();
        }
    }

    /// Execute ALL 14 BYOND appearance filters + optional trailing 4×5 color matrix on a plane or
    /// `KEEP_TOGETHER`/sprite surface using disjoint 2-slot ping-pong (`level_base..level_base+2`)
    /// plus 2 shared non-recursive filter scratch slots (`filter_scratch_base..filter_scratch_base+2`).
    /// `filter_origin` is `Some(group.pivot)` for sprite/group filters (anchoring spatial filters
    /// on the sprite center instead of viewport center) and `None` for plane masters.
    /// Returns `Some(final_slot)` or `None` if an `alpha` mask culled the surface to empty.
    #[allow(clippy::too_many_arguments)]
    fn execute_filter_chain(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        assets: &AssetManager,
        initial_slot: usize,
        level_base: usize,
        filter_scratch_base: usize,
        filters: &[AppearanceFilter],
        leading_cm: Option<ColorMatrixGpu>,
        is_plane: bool,
        reduce_plane_filters: bool,
        filter_origin: Option<[f32; 2]>,
        scissor: Option<[u32; 4]>,
        logical_size: [f32; 2],
        mp: &mut MultiPlaneScratch,
        post_slot_cursor: &mut usize,
        color_slot_cursor: &mut usize,
        draw_calls: &mut usize,
    ) -> Option<usize> {
        let out_w = self.output_target.width.max(1);
        let out_h = self.output_target.height.max(1);
        let mut cur = initial_slot;
        let s0 = level_base;
        let s1 = level_base + 1;
        let s2 = filter_scratch_base;
        let s3 = filter_scratch_base + 1;
        let next_alt = |c: usize| -> usize { if c == s0 { s1 } else { s0 } };
        let origin_shift = filter_origin_shift(logical_size, filter_origin);

        // Look ahead to the next effective pass. Skipped cosmetic passes and
        // malformed colors must not discard a straight-RGBA intermediate.
        let mut passes = filters
            .iter()
            .filter_map(|f| {
                let kind = f.filter_type.as_deref()?;
                if is_plane && should_skip_plane_filter(kind, reduce_plane_filters) {
                    return None;
                }
                let color = if kind == "color" {
                    Some(build_color_filter_uniform(f)?)
                } else {
                    None
                };
                Some((kind, f, color))
            })
            .peekable();
        if let Some(cm_gpu) = leading_cm {
            let alt = next_alt(cur);
            let offset = self.stage_plane_color_slot(
                device,
                queue,
                color_slot_cursor,
                cm_gpu,
                false,
                passes.peek().is_some_and(|(_, _, color)| color.is_some()),
            );
            let src_key = BgTexKey::PlaneTarget(cur);
            self.ensure_plane_color_bg(device, src_key);
            let (load_op, clear_rect) =
                prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
            let clear_pipe = clear_rect
                .is_some()
                .then(|| self.ensure_clear_transparent_pipeline(device));
            let bg = &self.cached_plane_color_bgs[&src_key];
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_filter_leading_cm"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.plane_targets[alt].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: load_op,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                rpass.set_scissor_rect(cx, cy, cw, ch);
                rpass.set_pipeline(pipe);
                rpass.draw(0..4, 0..1);
            }
            rpass.set_pipeline(&self.plane_color_pipeline);
            if let Some([sx, sy, sw, sh]) = scissor {
                rpass.set_scissor_rect(sx, sy, sw, sh);
            }
            rpass.set_bind_group(0, bg, &[offset]);
            rpass.draw(0..4, 0..1);
            drop(rpass);
            *draw_calls += 1;
            self.record_render_pass();
            cur = alt;
        }

        let mut straight = leading_cm.is_some();
        while let Some((kind, f, color)) = passes.next() {
            self.submit_long_frame(
                device,
                queue,
                encoder,
                *post_slot_cursor,
                *color_slot_cursor,
            );
            let straight_in = straight;
            straight = false;
            let alt = next_alt(cur);
            match kind {
                "alpha" => {
                    let flags = f.flags.unwrap_or(0);
                    let inverse = (flags & 1) != 0;
                    let (mask_res, mask_shift): (Option<(BgTexKey, [f32; 2])>, [f32; 2]) =
                        if let Some(rs) = f.render_source.as_deref().filter(|s| !s.is_empty()) {
                            let shift = mp
                                .named_target_pivots
                                .get(rs)
                                .copied()
                                .map_or([0.0, 0.0], |src_pivot| {
                                    sprite_source_filter_shift(
                                        logical_size,
                                        filter_origin,
                                        src_pivot,
                                    )
                                });
                            (
                                resolve_named_target_slot(mp, rs)
                                    .map(|slot| (BgTexKey::PlaneTarget(slot), logical_size)),
                                shift,
                            )
                        } else if let Some(icon) = f.icon.as_deref().filter(|s| !s.is_empty()) {
                            (
                                self.ensure_filter_icon_texture(device, queue, assets, icon),
                                origin_shift,
                            )
                        } else {
                            continue;
                        };
                    let Some((mask_key, mask_size)) = mask_res else {
                        if !inverse {
                            return None;
                        }
                        continue;
                    };
                    let offset = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_alpha_mask_uniform(logical_size, f, mask_size, mask_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_post_bg(device, src_key, mask_key);
                    let (load_op, clear_rect) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                    let clear_pipe = clear_rect
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg = &self.cached_post_bgs[&(src_key, mask_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_alpha"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                        rpass.set_scissor_rect(cx, cy, cw, ch);
                        rpass.set_pipeline(pipe);
                        rpass.draw(0..4, 0..1);
                    }
                    rpass.set_pipeline(&self.alpha_mask_pipeline);
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    drop(rpass);
                    *draw_calls += 1;
                    self.record_render_pass();
                    cur = alt;
                }
                "color" => {
                    let Some(mut u) = color else {
                        continue;
                    };
                    straight = passes.peek().is_some_and(|(_, _, color)| color.is_some());
                    u.params[1] = u8::from(straight_in) as f32;
                    u.params[2] = u8::from(straight) as f32;
                    let offset =
                        self.stage_color_filter_slot(device, queue, color_slot_cursor, u);
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_color_filter_pipeline(device);
                    self.ensure_color_filter_bg(device, src_key);
                    let (load_op, clear_rect) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                    let clear_pipe = clear_rect
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg = &self.cached_color_filter_bgs[&src_key];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_color"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                        rpass.set_scissor_rect(cx, cy, cw, ch);
                        rpass.set_pipeline(pipe);
                        rpass.draw(0..4, 0..1);
                    }
                    rpass.set_pipeline(
                        self.color_filter_pipeline
                            .as_ref()
                            .expect("color_filter_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    drop(rpass);
                    *draw_calls += 1;
                    self.record_render_pass();
                    cur = alt;
                }
                "blur" => {
                    let kernel = compute_gaussian_kernel(f.size.unwrap_or(1.0));
                    if kernel.radius == 0 {
                        continue;
                    }
                    self.ensure_blur_pipeline(device);
                    // Pass 1: Horizontal (`cur` -> `s2`)
                    let off_h = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_blur_uniform(logical_size, kernel, 0),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_post_bg(device, src_key, src_key);
                    let (load_op_h, clear_rect_h) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, s2, scissor, out_w, out_h);
                    let clear_pipe_h = clear_rect_h
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg_h = &self.cached_post_bgs[&(src_key, src_key)];
                    {
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_blur_h"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[s2].view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: load_op_h,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        if let (Some([cx, cy, cw, ch]), Some(pipe)) =
                            (clear_rect_h, clear_pipe_h.as_ref())
                        {
                            rpass.set_scissor_rect(cx, cy, cw, ch);
                            rpass.set_pipeline(pipe);
                            rpass.draw(0..4, 0..1);
                        }
                        rpass.set_pipeline(
                            self.blur_pipeline.as_ref().expect("blur_pipeline ensured"),
                        );
                        if let Some([sx, sy, sw, sh]) = scissor {
                            rpass.set_scissor_rect(sx, sy, sw, sh);
                        }
                        rpass.set_bind_group(0, bg_h, &[off_h]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }
                    self.record_render_pass();
                    // Pass 2: Vertical (`s2` -> `alt`)
                    let off_v = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_blur_uniform(logical_size, kernel, 1),
                    );
                    let s2_key = BgTexKey::PlaneTarget(s2);
                    self.ensure_post_bg(device, s2_key, s2_key);
                    let (load_op_v, clear_rect_v) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                    let clear_pipe_v = clear_rect_v
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg_v = &self.cached_post_bgs[&(s2_key, s2_key)];
                    {
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_blur_v"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[alt].view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: load_op_v,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        if let (Some([cx, cy, cw, ch]), Some(pipe)) =
                            (clear_rect_v, clear_pipe_v.as_ref())
                        {
                            rpass.set_scissor_rect(cx, cy, cw, ch);
                            rpass.set_pipeline(pipe);
                            rpass.draw(0..4, 0..1);
                        }
                        rpass.set_pipeline(
                            self.blur_pipeline.as_ref().expect("blur_pipeline ensured"),
                        );
                        if let Some([sx, sy, sw, sh]) = scissor {
                            rpass.set_scissor_rect(sx, sy, sw, sh);
                        }
                        rpass.set_bind_group(0, bg_v, &[off_v]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }
                    self.record_render_pass();
                    cur = alt;
                }
                "drop_shadow" => {
                    let size = f.size.unwrap_or(1.0);
                    let dilate_r = f.offset.unwrap_or(0.0).max(0.0).round().min(12.0) as u32;
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_drop_shadow_pipeline(device);

                    // Compact half-logical-res fast path for full-plane soft/dilated drop shadows
                    // (and large scissored dilated targets): runs dilation & separable Gaussian blur
                    // on `filter_half_targets`, cutting shadow texel fetches by 16x-64x and preventing
                    // Windows 2s GPU TDR timeouts while matching logical-pixel radius across HiDPI!
                    if should_use_half_res_drop_shadow(scissor, out_w, out_h, size, dilate_r) {
                        let (hw, hh) = self.ensure_filter_half_targets(device, logical_size);
                        let down_ratio = (hw as f32 / logical_size[0].max(1.0))
                            .min(hh as f32 / logical_size[1].max(1.0))
                            .clamp(0.15, 1.0);
                        let half_kernel = compute_gaussian_kernel(size * down_ratio);
                        let half0_key = BgTexKey::FilterHalf(0);
                        let half1_key = BgTexKey::FilterHalf(1);
                        let blur_out_key = if dilate_r > 0 {
                            // Step 0: Linearly downsample full-res `src_key` alpha into `half[0]`.
                            let identity_kernel = crate::render::filters::GaussianKernelParams {
                                radius: 0,
                                ratio: 0.0,
                                total_weight: 1.0,
                            };
                            let mut u_down = build_drop_shadow_uniform(
                                logical_size,
                                f,
                                identity_kernel,
                                3,
                                None,
                            );
                            u_down.p1[1] = 1.0 / (hw.max(1) as f32);
                            u_down.p1[2] = if out_h > hh.saturating_mul(2) {
                                0.25 / (hh.max(1) as f32)
                            } else {
                                0.0
                            };
                            let off_down =
                                self.stage_post_slot(device, queue, post_slot_cursor, u_down);
                            self.ensure_post_bg_linear(device, src_key, src_key);
                            let bg_down = &self.cached_post_linear_bgs[&(src_key, src_key)];
                            {
                                let half0_view = &self
                                    .filter_half_targets
                                    .as_ref()
                                    .expect("filter_half_targets ensured")[0]
                                    .view;
                                let mut rpass =
                                    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                        label: Some("dmrun_filter_shadow_half_downsample"),
                                        color_attachments: &[Some(
                                            wgpu::RenderPassColorAttachment {
                                                view: half0_view,
                                                resolve_target: None,
                                                ops: wgpu::Operations {
                                                    load: wgpu::LoadOp::Clear(
                                                        wgpu::Color::TRANSPARENT,
                                                    ),
                                                    store: wgpu::StoreOp::Store,
                                                },
                                            },
                                        )],
                                        depth_stencil_attachment: None,
                                        timestamp_writes: None,
                                        occlusion_query_set: None,
                                    });
                                rpass.set_pipeline(
                                    self.drop_shadow_pipeline
                                        .as_ref()
                                        .expect("drop_shadow_pipeline ensured"),
                                );
                                rpass.set_bind_group(0, bg_down, &[off_down]);
                                rpass.draw(0..4, 0..1);
                                *draw_calls += 1;
                            }
                            self.record_render_pass();

                            // Step 1: Circular alpha dilation on compact `half[0]` -> `half[1]`,
                            // scaled by `down_ratio` and clamped to <= 6 px (TDR-proof!).
                            let half_dilate_r = ((dilate_r as f32) * down_ratio)
                                .round()
                                .clamp(1.0, FULL_RES_MAX_DROP_SHADOW_DILATE_R as f32)
                                as u32;
                            let off_dil = self.stage_post_slot(
                                device,
                                queue,
                                post_slot_cursor,
                                build_drop_shadow_uniform(
                                    [hw as f32, hh as f32],
                                    f,
                                    half_kernel,
                                    0,
                                    Some(half_dilate_r),
                                ),
                            );
                            self.ensure_post_bg(device, half0_key, half0_key);
                            let bg_dil = &self.cached_post_bgs[&(half0_key, half0_key)];
                            {
                                let half1_view = &self
                                    .filter_half_targets
                                    .as_ref()
                                    .expect("filter_half_targets ensured")[1]
                                    .view;
                                let mut rpass =
                                    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                        label: Some("dmrun_filter_shadow_half_dilate"),
                                        color_attachments: &[Some(
                                            wgpu::RenderPassColorAttachment {
                                                view: half1_view,
                                                resolve_target: None,
                                                ops: wgpu::Operations {
                                                    load: wgpu::LoadOp::Clear(
                                                        wgpu::Color::TRANSPARENT,
                                                    ),
                                                    store: wgpu::StoreOp::Store,
                                                },
                                            },
                                        )],
                                        depth_stencil_attachment: None,
                                        timestamp_writes: None,
                                        occlusion_query_set: None,
                                    });
                                rpass.set_pipeline(
                                    self.drop_shadow_pipeline
                                        .as_ref()
                                        .expect("drop_shadow_pipeline ensured"),
                                );
                                rpass.set_bind_group(0, bg_dil, &[off_dil]);
                                rpass.draw(0..4, 0..1);
                                *draw_calls += 1;
                            }
                            self.record_render_pass();

                            // Step 2: Optional separable H/V blur on `half[1]` -> `half[0]` -> `half[1]`.
                            if half_kernel.radius > 0 {
                                self.ensure_blur_pipeline(device);
                                let off_bh = self.stage_post_slot(
                                    device,
                                    queue,
                                    post_slot_cursor,
                                    build_blur_uniform([hw as f32, hh as f32], half_kernel, 0),
                                );
                                self.ensure_post_bg(device, half1_key, half1_key);
                                let bg_bh = &self.cached_post_bgs[&(half1_key, half1_key)];
                                {
                                    let half0_view = &self
                                        .filter_half_targets
                                        .as_ref()
                                        .expect("filter_half_targets ensured")[0]
                                        .view;
                                    let mut rpass =
                                        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                            label: Some("dmrun_filter_shadow_half_dil_blur_h"),
                                            color_attachments: &[Some(
                                                wgpu::RenderPassColorAttachment {
                                                    view: half0_view,
                                                    resolve_target: None,
                                                    ops: wgpu::Operations {
                                                        load: wgpu::LoadOp::Clear(
                                                            wgpu::Color::TRANSPARENT,
                                                        ),
                                                        store: wgpu::StoreOp::Store,
                                                    },
                                                },
                                            )],
                                            depth_stencil_attachment: None,
                                            timestamp_writes: None,
                                            occlusion_query_set: None,
                                        });
                                    rpass.set_pipeline(
                                        self.blur_pipeline
                                            .as_ref()
                                            .expect("blur_pipeline ensured"),
                                    );
                                    rpass.set_bind_group(0, bg_bh, &[off_bh]);
                                    rpass.draw(0..4, 0..1);
                                    *draw_calls += 1;
                                }
                                self.record_render_pass();

                                let off_bv = self.stage_post_slot(
                                    device,
                                    queue,
                                    post_slot_cursor,
                                    build_blur_uniform([hw as f32, hh as f32], half_kernel, 1),
                                );
                                self.ensure_post_bg(device, half0_key, half0_key);
                                let bg_bv = &self.cached_post_bgs[&(half0_key, half0_key)];
                                {
                                    let half1_view = &self
                                        .filter_half_targets
                                        .as_ref()
                                        .expect("filter_half_targets ensured")[1]
                                        .view;
                                    let mut rpass =
                                        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                            label: Some("dmrun_filter_shadow_half_dil_blur_v"),
                                            color_attachments: &[Some(
                                                wgpu::RenderPassColorAttachment {
                                                    view: half1_view,
                                                    resolve_target: None,
                                                    ops: wgpu::Operations {
                                                        load: wgpu::LoadOp::Clear(
                                                            wgpu::Color::TRANSPARENT,
                                                        ),
                                                        store: wgpu::StoreOp::Store,
                                                    },
                                                },
                                            )],
                                            depth_stencil_attachment: None,
                                            timestamp_writes: None,
                                            occlusion_query_set: None,
                                        });
                                    rpass.set_pipeline(
                                        self.blur_pipeline
                                            .as_ref()
                                            .expect("blur_pipeline ensured"),
                                    );
                                    rpass.set_bind_group(0, bg_bv, &[off_bv]);
                                    rpass.draw(0..4, 0..1);
                                    *draw_calls += 1;
                                }
                                self.record_render_pass();
                            }
                            half1_key
                        } else {
                            let mut u_h =
                                build_drop_shadow_uniform(logical_size, f, half_kernel, 3, None);
                            u_h.p1[1] = 1.0 / (hw.max(1) as f32);
                            u_h.p1[2] = if out_h > hh.saturating_mul(2) {
                                0.25 / (hh.max(1) as f32)
                            } else {
                                0.0
                            };
                            let off_h =
                                self.stage_post_slot(device, queue, post_slot_cursor, u_h);
                            self.ensure_post_bg_linear(device, src_key, src_key);
                            let bg_h = &self.cached_post_linear_bgs[&(src_key, src_key)];
                            {
                                let half0_view = &self
                                    .filter_half_targets
                                    .as_ref()
                                    .expect("filter_half_targets ensured")[0]
                                    .view;
                                let mut rpass =
                                    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                        label: Some("dmrun_filter_shadow_half_h"),
                                        color_attachments: &[Some(
                                            wgpu::RenderPassColorAttachment {
                                                view: half0_view,
                                                resolve_target: None,
                                                ops: wgpu::Operations {
                                                    load: wgpu::LoadOp::Clear(
                                                        wgpu::Color::TRANSPARENT,
                                                    ),
                                                    store: wgpu::StoreOp::Store,
                                                },
                                            },
                                        )],
                                        depth_stencil_attachment: None,
                                        timestamp_writes: None,
                                        occlusion_query_set: None,
                                    });
                                rpass.set_pipeline(
                                    self.drop_shadow_pipeline
                                        .as_ref()
                                        .expect("drop_shadow_pipeline ensured"),
                                );
                                rpass.set_bind_group(0, bg_h, &[off_h]);
                                rpass.draw(0..4, 0..1);
                                *draw_calls += 1;
                            }
                            self.record_render_pass();

                            if half_kernel.radius > 0 {
                                self.ensure_blur_pipeline(device);
                                let off_v = self.stage_post_slot(
                                    device,
                                    queue,
                                    post_slot_cursor,
                                    build_blur_uniform([hw as f32, hh as f32], half_kernel, 1),
                                );
                                self.ensure_post_bg(device, half0_key, half0_key);
                                let bg_v = &self.cached_post_bgs[&(half0_key, half0_key)];
                                let half1_view = &self
                                    .filter_half_targets
                                    .as_ref()
                                    .expect("filter_half_targets ensured")[1]
                                    .view;
                                let mut rpass =
                                    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                        label: Some("dmrun_filter_shadow_half_v"),
                                        color_attachments: &[Some(
                                            wgpu::RenderPassColorAttachment {
                                                view: half1_view,
                                                resolve_target: None,
                                                ops: wgpu::Operations {
                                                    load: wgpu::LoadOp::Clear(
                                                        wgpu::Color::TRANSPARENT,
                                                    ),
                                                    store: wgpu::StoreOp::Store,
                                                },
                                            },
                                        )],
                                        depth_stencil_attachment: None,
                                        timestamp_writes: None,
                                        occlusion_query_set: None,
                                    });
                                rpass.set_pipeline(
                                    self.blur_pipeline
                                        .as_ref()
                                        .expect("blur_pipeline ensured"),
                                );
                                rpass.set_bind_group(0, bg_v, &[off_v]);
                                rpass.draw(0..4, 0..1);
                                drop(rpass);
                                *draw_calls += 1;
                                self.record_render_pass();
                                half1_key
                            } else {
                                half0_key
                            }
                        };

                        let off_comp = self.stage_post_slot(
                            device,
                            queue,
                            post_slot_cursor,
                            build_drop_shadow_uniform(logical_size, f, half_kernel, 4, None),
                        );
                        self.ensure_post_bg_linear(device, blur_out_key, src_key);
                        let (load_op_c, clear_rect_c) =
                            prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                        let clear_pipe_c = clear_rect_c
                            .is_some()
                            .then(|| self.ensure_clear_transparent_pipeline(device));
                        let bg_c = &self.cached_post_linear_bgs[&(blur_out_key, src_key)];
                        {
                            let mut rpass =
                                encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                    label: Some("dmrun_filter_shadow_half_comp"),
                                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                        view: &self.plane_targets[alt].view,
                                        resolve_target: None,
                                        ops: wgpu::Operations {
                                            load: load_op_c,
                                            store: wgpu::StoreOp::Store,
                                        },
                                    })],
                                    depth_stencil_attachment: None,
                                    timestamp_writes: None,
                                    occlusion_query_set: None,
                                });
                            if let (Some([cx, cy, cw, ch]), Some(pipe)) =
                                (clear_rect_c, clear_pipe_c.as_ref())
                            {
                                rpass.set_scissor_rect(cx, cy, cw, ch);
                                rpass.set_pipeline(pipe);
                                rpass.draw(0..4, 0..1);
                            }
                            rpass.set_pipeline(
                                self.drop_shadow_pipeline
                                    .as_ref()
                                    .expect("drop_shadow_pipeline ensured"),
                            );
                            if let Some([sx, sy, sw, sh]) = scissor {
                                rpass.set_scissor_rect(sx, sy, sw, sh);
                            } else if clear_rect_c.is_some() {
                                rpass.set_scissor_rect(0, 0, out_w, out_h);
                            }
                            rpass.set_bind_group(0, bg_c, &[off_comp]);
                            rpass.draw(0..4, 0..1);
                            *draw_calls += 1;
                        }
                        self.record_render_pass();
                        cur = alt;
                        continue;
                    }

                    let kernel = compute_gaussian_kernel(size);
                    // Clamp full-res dilation radius strictly to <= 6 px (matching WGSL `mode == 0`)
                    // so worst-case dilation never exceeds Windows' 2s GPU TDR timeout.
                    let full_dilate_r = dilate_r.min(FULL_RES_MAX_DROP_SHADOW_DILATE_R);

                    // Optional Pass 0: Circular alpha dilation (`cur` -> `s2`)
                    let blur_in = if full_dilate_r > 0 {
                        let off_d = self.stage_post_slot(
                            device,
                            queue,
                            post_slot_cursor,
                            build_drop_shadow_uniform(
                                logical_size,
                                f,
                                kernel,
                                0,
                                Some(full_dilate_r),
                            ),
                        );
                        self.ensure_post_bg(device, src_key, src_key);
                        let (load_op_d, clear_rect_d) =
                            prepare_slot_clear(&mut mp.slot_dirty_rect, s2, scissor, out_w, out_h);
                        let clear_pipe_d = clear_rect_d
                            .is_some()
                            .then(|| self.ensure_clear_transparent_pipeline(device));
                        let bg_d = &self.cached_post_bgs[&(src_key, src_key)];
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_shadow_dilate"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[s2].view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: load_op_d,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        if let (Some([cx, cy, cw, ch]), Some(pipe)) =
                            (clear_rect_d, clear_pipe_d.as_ref())
                        {
                            rpass.set_scissor_rect(cx, cy, cw, ch);
                            rpass.set_pipeline(pipe);
                            rpass.draw(0..4, 0..1);
                        }
                        rpass.set_pipeline(
                            self.drop_shadow_pipeline
                                .as_ref()
                                .expect("drop_shadow_pipeline ensured"),
                        );
                        if let Some([sx, sy, sw, sh]) = scissor {
                            rpass.set_scissor_rect(sx, sy, sw, sh);
                        }
                        rpass.set_bind_group(0, bg_d, &[off_d]);
                        rpass.draw(0..4, 0..1);
                        drop(rpass);
                        *draw_calls += 1;
                        self.record_render_pass();
                        BgTexKey::PlaneTarget(s2)
                    } else {
                        src_key
                    };

                    // Pass 1: Horizontal alpha blur (`blur_in` -> `s3`)
                    let off_h = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_drop_shadow_uniform(logical_size, f, kernel, 1, None),
                    );
                    self.ensure_post_bg(device, blur_in, src_key);
                    let (load_op_h, clear_rect_h) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, s3, scissor, out_w, out_h);
                    let clear_pipe_h = clear_rect_h
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg_h = &self.cached_post_bgs[&(blur_in, src_key)];
                    {
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_shadow_h"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[s3].view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: load_op_h,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        if let (Some([cx, cy, cw, ch]), Some(pipe)) =
                            (clear_rect_h, clear_pipe_h.as_ref())
                        {
                            rpass.set_scissor_rect(cx, cy, cw, ch);
                            rpass.set_pipeline(pipe);
                            rpass.draw(0..4, 0..1);
                        }
                        rpass.set_pipeline(
                            self.drop_shadow_pipeline
                                .as_ref()
                                .expect("drop_shadow_pipeline ensured"),
                        );
                        if let Some([sx, sy, sw, sh]) = scissor {
                            rpass.set_scissor_rect(sx, sy, sw, sh);
                        }
                        rpass.set_bind_group(0, bg_h, &[off_h]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }
                    self.record_render_pass();

                    // Pass 2: Vertical alpha blur + offset + composite behind `aux = cur` (`s3`, `cur` -> `alt`)
                    let off_v = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_drop_shadow_uniform(logical_size, f, kernel, 2, None),
                    );
                    let s3_key = BgTexKey::PlaneTarget(s3);
                    self.ensure_post_bg(device, s3_key, src_key);
                    let (load_op_v, clear_rect_v) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                    let clear_pipe_v = clear_rect_v
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg_v = &self.cached_post_bgs[&(s3_key, src_key)];
                    {
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_shadow_v_comp"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[alt].view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: load_op_v,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        if let (Some([cx, cy, cw, ch]), Some(pipe)) =
                            (clear_rect_v, clear_pipe_v.as_ref())
                        {
                            rpass.set_scissor_rect(cx, cy, cw, ch);
                            rpass.set_pipeline(pipe);
                            rpass.draw(0..4, 0..1);
                        }
                        rpass.set_pipeline(
                            self.drop_shadow_pipeline
                                .as_ref()
                                .expect("drop_shadow_pipeline ensured"),
                        );
                        if let Some([sx, sy, sw, sh]) = scissor {
                            rpass.set_scissor_rect(sx, sy, sw, sh);
                        }
                        rpass.set_bind_group(0, bg_v, &[off_v]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }
                    self.record_render_pass();
                    cur = alt;
                }
                "outline" => {
                    if f.size.is_some_and(|s| !s.is_finite() || s <= 0.0) {
                        continue;
                    }
                    let offset = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_outline_uniform(logical_size, f),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_outline_pipeline(device);
                    self.ensure_post_bg(device, src_key, src_key);
                    let (load_op, clear_rect) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                    let clear_pipe = clear_rect
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg = &self.cached_post_bgs[&(src_key, src_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_outline"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                        rpass.set_scissor_rect(cx, cy, cw, ch);
                        rpass.set_pipeline(pipe);
                        rpass.draw(0..4, 0..1);
                    }
                    rpass.set_pipeline(
                        self.outline_pipeline
                            .as_ref()
                            .expect("outline_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    drop(rpass);
                    *draw_calls += 1;
                    self.record_render_pass();
                    cur = alt;
                }
                "bloom" => {
                    if f.alpha.is_some_and(|a| a <= 0.) {
                        continue;
                    }
                    let thresh = parse_bloom_threshold(f);
                    let (hw, hh) = self.ensure_filter_half_targets(device, logical_size);
                    let down_ratio = (hw as f32 / logical_size[0].max(1.0))
                        .min(hh as f32 / logical_size[1].max(1.0))
                        .clamp(0.15, 1.0);
                    let extract_r = f.offset.unwrap_or(0.0).max(0.).round().min(12.0);
                    let kernel = compute_gaussian_kernel(f.size.unwrap_or(1.0) * down_ratio);
                    let glow_alpha = (f.alpha.unwrap_or(255.0) / 255.0).clamp(0.0, 1.0);
                    let glow_only = (f.flags.unwrap_or(0) & 1) != 0;
                    let src_key = BgTexKey::PlaneTarget(cur);
                    let half0_key = BgTexKey::FilterHalf(0);
                    let half1_key = BgTexKey::FilterHalf(1);
                    let half_scissor = scissor.and_then(|[sx, sy, sw, sh]| {
                        let rx = hw as f32 / out_w as f32;
                        let ry = hh as f32 / out_h as f32;
                        let hx0 = ((sx as f32) * rx).floor().max(0.0) as u32;
                        let hy0 = ((sy as f32) * ry).floor().max(0.0) as u32;
                        let hx1 = ((((sx + sw) as f32) * rx).ceil() as u32)
                            .saturating_add(1)
                            .min(hw);
                        let hy1 = ((((sy + sh) as f32) * ry).ceil() as u32)
                            .saturating_add(1)
                            .min(hh);
                        let hx0 = hx0.saturating_sub(1).min(hx1);
                        let hy0 = hy0.saturating_sub(1).min(hy1);
                        let hsw = hx1.saturating_sub(hx0);
                        let hsh = hy1.saturating_sub(hy0);
                        (hsw > 0 && hsh > 0).then_some([hx0, hy0, hsw, hsh])
                    });
                    self.ensure_bloom_extract_pipeline(device);
                    self.ensure_bloom_composite_pipeline(device);
                    if kernel.radius > 0 {
                        self.ensure_blur_pipeline(device);
                    }

                    // Pass 0: Threshold + circular extract into half-res target (`cur` -> `half[0]`)
                    let off_ext = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        PostUniformRaw {
                            logical_size,
                            offset_xy: [0.0, 0.0],
                            p0: [thresh[0], thresh[1], thresh[2], extract_r],
                            p1: [0.0; 4],
                            color: [1.0; 4],
                        },
                    );
                    self.ensure_post_bg(device, src_key, src_key);
                    let bg_ext = &self.cached_post_bgs[&(src_key, src_key)];
                    {
                        let half_view = &self
                            .filter_half_targets
                            .as_ref()
                            .expect("filter_half_targets ensured")[0]
                            .view;
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_bloom_extract"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: half_view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        rpass.set_pipeline(
                            self.bloom_extract_pipeline
                                .as_ref()
                                .expect("bloom_extract_pipeline ensured"),
                        );
                        if let Some([hx, hy, hsw, hsh]) = half_scissor {
                            rpass.set_scissor_rect(hx, hy, hsw, hsh);
                        }
                        rpass.set_bind_group(0, bg_ext, &[off_ext]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }
                    self.record_render_pass();

                    // Pass 1 & 2: Separable Gaussian blur on compact half-res targets (`half[0]` -> `half[1]` -> `half[0]`)
                    if kernel.radius > 0 {
                        let off_h = self.stage_post_slot(
                            device,
                            queue,
                            post_slot_cursor,
                            build_blur_uniform([hw as f32, hh as f32], kernel, 0),
                        );
                        self.ensure_post_bg(device, half0_key, half0_key);
                        let bg_h = &self.cached_post_bgs[&(half0_key, half0_key)];
                        {
                            let half1_view = &self
                                .filter_half_targets
                                .as_ref()
                                .expect("filter_half_targets ensured")[1]
                                .view;
                            let mut rpass =
                                encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                    label: Some("dmrun_filter_bloom_h"),
                                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                        view: half1_view,
                                        resolve_target: None,
                                        ops: wgpu::Operations {
                                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                            store: wgpu::StoreOp::Store,
                                        },
                                    })],
                                    depth_stencil_attachment: None,
                                    timestamp_writes: None,
                                    occlusion_query_set: None,
                                });
                            rpass.set_pipeline(
                                self.blur_pipeline.as_ref().expect("blur_pipeline ensured"),
                            );
                            if let Some([hx, hy, hsw, hsh]) = half_scissor {
                                rpass.set_scissor_rect(hx, hy, hsw, hsh);
                            }
                            rpass.set_bind_group(0, bg_h, &[off_h]);
                            rpass.draw(0..4, 0..1);
                            *draw_calls += 1;
                        }
                        self.record_render_pass();
                        let off_v = self.stage_post_slot(
                            device,
                            queue,
                            post_slot_cursor,
                            build_blur_uniform([hw as f32, hh as f32], kernel, 1),
                        );
                        self.ensure_post_bg(device, half1_key, half1_key);
                        let bg_v = &self.cached_post_bgs[&(half1_key, half1_key)];
                        {
                            let half0_view = &self
                                .filter_half_targets
                                .as_ref()
                                .expect("filter_half_targets ensured")[0]
                                .view;
                            let mut rpass =
                                encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                    label: Some("dmrun_filter_bloom_v"),
                                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                        view: half0_view,
                                        resolve_target: None,
                                        ops: wgpu::Operations {
                                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                            store: wgpu::StoreOp::Store,
                                        },
                                    })],
                                    depth_stencil_attachment: None,
                                    timestamp_writes: None,
                                    occlusion_query_set: None,
                                });
                            rpass.set_pipeline(
                                self.blur_pipeline.as_ref().expect("blur_pipeline ensured"),
                            );
                            if let Some([hx, hy, hsw, hsh]) = half_scissor {
                                rpass.set_scissor_rect(hx, hy, hsw, hsh);
                            }
                            rpass.set_bind_group(0, bg_v, &[off_v]);
                            rpass.draw(0..4, 0..1);
                            *draw_calls += 1;
                        }
                        self.record_render_pass();
                    }

                    // Pass 3: Additive bilinear-upsampled bloom composite (`half[0]` over `aux = cur` -> `alt`)
                    let off_comp = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        PostUniformRaw {
                            logical_size,
                            offset_xy: [0.0, 0.0],
                            p0: [glow_alpha, if glow_only { 1.0 } else { 0.0 }, 0.0, 0.0],
                            p1: [0.0; 4],
                            color: [1.0; 4],
                        },
                    );
                    self.ensure_post_bg_linear(device, half0_key, src_key);
                    let (load_op, clear_rect) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                    let clear_pipe = clear_rect
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg_c = &self.cached_post_linear_bgs[&(half0_key, src_key)];
                    {
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_bloom_comp"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[alt].view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: load_op,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        if let (Some([cx, cy, cw, ch]), Some(pipe)) =
                            (clear_rect, clear_pipe.as_ref())
                        {
                            rpass.set_scissor_rect(cx, cy, cw, ch);
                            rpass.set_pipeline(pipe);
                            rpass.draw(0..4, 0..1);
                        }
                        rpass.set_pipeline(
                            self.bloom_composite_pipeline
                                .as_ref()
                                .expect("bloom_composite_pipeline ensured"),
                        );
                        if let Some([sx, sy, sw, sh]) = scissor {
                            rpass.set_scissor_rect(sx, sy, sw, sh);
                        }
                        rpass.set_bind_group(0, bg_c, &[off_comp]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }
                    self.record_render_pass();
                    cur = alt;
                }
                "displace" => {
                    let (mask_res, mask_shift): (Option<(BgTexKey, [f32; 2])>, [f32; 2]) =
                        if let Some(rs) = f.render_source.as_deref().filter(|s| !s.is_empty()) {
                            let shift = mp
                                .named_target_pivots
                                .get(rs)
                                .copied()
                                .map_or([0.0, 0.0], |src_pivot| {
                                    sprite_source_filter_shift(
                                        logical_size,
                                        filter_origin,
                                        src_pivot,
                                    )
                                });
                            (
                                resolve_named_target_slot(mp, rs)
                                    .map(|slot| (BgTexKey::PlaneTarget(slot), logical_size)),
                                shift,
                            )
                        } else if let Some(icon) = f.icon.as_deref().filter(|s| !s.is_empty()) {
                            (
                                self.ensure_filter_icon_texture(device, queue, assets, icon),
                                origin_shift,
                            )
                        } else {
                            (None, [0.0, 0.0])
                        };
                    let Some((mask_key, mask_size)) = mask_res else {
                        continue;
                    };
                    let offset = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_displace_uniform(logical_size, f, mask_size, mask_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_displace_pipeline(device);
                    self.ensure_post_bg_linear(device, src_key, mask_key);
                    let (load_op, clear_rect) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                    let clear_pipe = clear_rect
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg = &self.cached_post_linear_bgs[&(src_key, mask_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_displace"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                        rpass.set_scissor_rect(cx, cy, cw, ch);
                        rpass.set_pipeline(pipe);
                        rpass.draw(0..4, 0..1);
                    }
                    rpass.set_pipeline(
                        self.displace_pipeline
                            .as_ref()
                            .expect("displace_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    drop(rpass);
                    *draw_calls += 1;
                    self.record_render_pass();
                    cur = alt;
                }
                "wave" => {
                    let offset = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_wave_uniform(logical_size, f, origin_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_wave_pipeline(device);
                    self.ensure_post_bg_linear(device, src_key, src_key);
                    let (load_op, clear_rect) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                    let clear_pipe = clear_rect
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg = &self.cached_post_linear_bgs[&(src_key, src_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_wave"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                        rpass.set_scissor_rect(cx, cy, cw, ch);
                        rpass.set_pipeline(pipe);
                        rpass.draw(0..4, 0..1);
                    }
                    rpass.set_pipeline(self.wave_pipeline.as_ref().expect("wave_pipeline ensured"));
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    drop(rpass);
                    *draw_calls += 1;
                    self.record_render_pass();
                    cur = alt;
                }
                "ripple" => {
                    let offset = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_ripple_uniform(logical_size, f, origin_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_ripple_pipeline(device);
                    self.ensure_post_bg_linear(device, src_key, src_key);
                    let (load_op, clear_rect) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                    let clear_pipe = clear_rect
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg = &self.cached_post_linear_bgs[&(src_key, src_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_ripple"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                        rpass.set_scissor_rect(cx, cy, cw, ch);
                        rpass.set_pipeline(pipe);
                        rpass.draw(0..4, 0..1);
                    }
                    rpass.set_pipeline(
                        self.ripple_pipeline
                            .as_ref()
                            .expect("ripple_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    drop(rpass);
                    *draw_calls += 1;
                    self.record_render_pass();
                    cur = alt;
                }
                "rays" => {
                    let offset = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_rays_uniform(logical_size, f, is_plane, origin_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_rays_pipeline(device);
                    self.ensure_post_bg(device, src_key, src_key);
                    let (load_op, clear_rect) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                    let clear_pipe = clear_rect
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg = &self.cached_post_bgs[&(src_key, src_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_rays"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                        rpass.set_scissor_rect(cx, cy, cw, ch);
                        rpass.set_pipeline(pipe);
                        rpass.draw(0..4, 0..1);
                    }
                    rpass.set_pipeline(self.rays_pipeline.as_ref().expect("rays_pipeline ensured"));
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    drop(rpass);
                    *draw_calls += 1;
                    self.record_render_pass();
                    cur = alt;
                }
                "layer" => {
                    let (layer_res, layer_shift): (Option<(BgTexKey, [f32; 2])>, [f32; 2]) =
                        if let Some(rs) = f.render_source.as_deref().filter(|s| !s.is_empty()) {
                            let shift = mp
                                .named_target_pivots
                                .get(rs)
                                .copied()
                                .map_or([0.0, 0.0], |src_pivot| {
                                    sprite_source_layer_shift(
                                        logical_size,
                                        filter_origin,
                                        src_pivot,
                                        f.transform,
                                    )
                                });
                            (
                                resolve_named_target_slot(mp, rs)
                                    .map(|slot| (BgTexKey::PlaneTarget(slot), logical_size)),
                                shift,
                            )
                        } else if let Some(icon) = f.icon.as_deref().filter(|s| !s.is_empty()) {
                            (
                                self.ensure_filter_icon_texture(device, queue, assets, icon),
                                origin_shift,
                            )
                        } else {
                            (None, [0.0, 0.0])
                        };
                    let Some((layer_key, layer_size)) = layer_res else {
                        continue;
                    };
                    let offset = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_layer_filter_uniform(logical_size, f, layer_size, layer_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_layer_filter_pipeline(device);
                    self.ensure_post_bg_linear(device, src_key, layer_key);
                    let (load_op, clear_rect) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                    let clear_pipe = clear_rect
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg = &self.cached_post_linear_bgs[&(src_key, layer_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_layer"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                        rpass.set_scissor_rect(cx, cy, cw, ch);
                        rpass.set_pipeline(pipe);
                        rpass.draw(0..4, 0..1);
                    }
                    rpass.set_pipeline(
                        self.layer_filter_pipeline
                            .as_ref()
                            .expect("layer_filter_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    drop(rpass);
                    *draw_calls += 1;
                    self.record_render_pass();
                    cur = alt;
                }
                "angular_blur" | "radial_blur" | "motion_blur" => {
                    let mode = match kind {
                        "angular_blur" => 0,
                        "radial_blur" => 1,
                        _ => 2,
                    };
                    let offset = self.stage_post_slot(
                        device,
                        queue,
                        post_slot_cursor,
                        build_directional_blur_uniform(logical_size, f, mode, origin_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_directional_blur_pipeline(device);
                    self.ensure_post_bg_linear(device, src_key, src_key);
                    let (load_op, clear_rect) =
                        prepare_slot_clear(&mut mp.slot_dirty_rect, alt, scissor, out_w, out_h);
                    let clear_pipe = clear_rect
                        .is_some()
                        .then(|| self.ensure_clear_transparent_pipeline(device));
                    let bg = &self.cached_post_linear_bgs[&(src_key, src_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_dir_blur"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    if let (Some([cx, cy, cw, ch]), Some(pipe)) = (clear_rect, clear_pipe.as_ref()) {
                        rpass.set_scissor_rect(cx, cy, cw, ch);
                        rpass.set_pipeline(pipe);
                        rpass.draw(0..4, 0..1);
                    }
                    rpass.set_pipeline(
                        self.directional_blur_pipeline
                            .as_ref()
                            .expect("directional_blur_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    drop(rpass);
                    *draw_calls += 1;
                    self.record_render_pass();
                    cur = alt;
                }
                _ => {}
            }
        }

        Some(cur)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_slot_clear_reuses_small_dirty_rect_and_falls_back_on_first_or_large_use() {
        let mut dirty: Vec<Option<Option<[u32; 4]>>> = Vec::new();
        let (w, h) = (1000, 1000);

        // First use of slot 2 in a frame must perform a full LoadOp::Clear.
        let (op1, rect1) = prepare_slot_clear(&mut dirty, 2, Some([10, 20, 64, 64]), w, h);
        assert!(matches!(op1, wgpu::LoadOp::Clear(_)));
        assert_eq!(rect1, None);

        // Second small scissored use clears ONLY the previous 64x64 dirty rect in-pass.
        let (op2, rect2) = prepare_slot_clear(&mut dirty, 2, Some([300, 400, 80, 80]), w, h);
        assert!(matches!(op2, wgpu::LoadOp::Load));
        assert_eq!(rect2, Some([10, 20, 64, 64]));

        // Expanding dirty rect with a second draw widens what the next reuse clears.
        expand_slot_dirty(&mut dirty, 2, Some([350, 450, 50, 50]));
        let (op3, rect3) = prepare_slot_clear(&mut dirty, 2, Some([100, 100, 32, 32]), w, h);
        assert!(matches!(op3, wgpu::LoadOp::Load));
        assert_eq!(rect3, Some([300, 400, 100, 100]));

        // Large dirty rect (>25% of viewport) falls back to hardware LoadOp::Clear.
        mark_slot_full_dirty(&mut dirty, 2);
        let (op4, rect4) = prepare_slot_clear(&mut dirty, 2, Some([10, 10, 32, 32]), w, h);
        assert!(matches!(op4, wgpu::LoadOp::Clear(_)));
        assert_eq!(rect4, None);

        // Unscissored draw always does LoadOp::Clear and marks the full texture dirty.
        let (op5, rect5) = prepare_slot_clear(&mut dirty, 2, None, w, h);
        assert!(matches!(op5, wgpu::LoadOp::Clear(_)));
        assert_eq!(rect5, None);
        assert_eq!(dirty[2], Some(None));
    }

    fn dummy_sprite(x: f32, y: f32) -> SpriteInstanceCompact {
        SpriteInstanceCompact {
            pos_size: [x, y, 32.0, 32.0],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            affine_abcd: [1.0, 0.0, 0.0, 1.0],
            clip_rect: [0.0; 4],
            tint_rgba: 0xFFFF_FFFF,
            atlas_layer: 0,
            cm_index: 0,
            alpha_bits: 1.0f32.to_bits(),
        }
    }

    #[test]
    fn inline_simple_sprite_targets_flattens_emissive_blockers_and_starlight_add() {
        let masters: HashMap<i32, Arc<PlaneMasterInfo>> = HashMap::new();
        let mut instances = vec![
            dummy_sprite(32.0, 64.0),  // 0: world sprite before blocker
            dummy_sprite(64.0, 64.0),  // 1: emissive blocker producer `[0x42]`
            dummy_sprite(96.0, 64.0),  // 2: world sprite after blocker
            dummy_sprite(0.0, 0.0),    // 3: `*space_overlay_target0` starlight producer
        ];
        let mut scratch = InlineTargetScratch::default();
        let mut cms = vec![ColorMatrixGpu::identity()];
        let blocker_cm = ColorMatrixGpu {
            cm0: [0.0; 4],
            cm1: [0.0; 4],
            cm2: [0.0; 4],
            cm3: [0.0, 0.0, 0.0, 1.0],
            cm_offset: [0.0; 4],
        };

        let mut plane_items: HashMap<i32, Vec<PlaneDrawItem>> = HashMap::new();
        plane_items.insert(
            -4,
            vec![
                PlaneDrawItem::Sprites { blend_bucket: 0, range: 0..1 },
                PlaneDrawItem::Group(Box::new(PlaneGroupItem {
                    alpha: 1.0,
                    blend: 0,
                    composed_cm: None,
                    transform: None,
                    pivot: [80.0, 80.0],
                    filters: Vec::new(),
                    target: Some("[0x42]".into()),
                    origin_xy: [64.0, 64.0],
                    items: vec![PlaneDrawItem::Sprites { blend_bucket: 0, range: 1..2 }],
                })),
                PlaneDrawItem::Sprites { blend_bucket: 0, range: 2..3 },
            ],
        );
        plane_items.insert(
            -46,
            vec![PlaneDrawItem::Relay {
                source_target: "[0x42]".into(),
                blend: 0,
                alpha: 1.0,
                composed_cm: Some(ColorRun::One(blocker_cm)),
                offset_xy: [64.0, 64.0],
                pivot: [80.0, 80.0],
                transform: None,
                is_fullscreen: false,
            }],
        );
        plane_items.insert(
            10,
            vec![
                PlaneDrawItem::Group(Box::new(PlaneGroupItem {
                    alpha: 1.0,
                    blend: 2, // BLEND_ADD starlight object
                    composed_cm: None,
                    transform: None,
                    pivot: [16.0, 16.0],
                    filters: Vec::new(),
                    target: Some("*space_overlay_target0".into()),
                    origin_xy: [0.0, 0.0],
                    items: vec![PlaneDrawItem::Sprites { blend_bucket: 1, range: 3..4 }],
                })),
                PlaneDrawItem::Relay {
                    source_target: "*space_overlay_target0".into(),
                    blend: 2,
                    alpha: 0.75,
                    composed_cm: None,
                    offset_xy: [128.0, 160.0],
                    pivot: [16.0, 16.0],
                    transform: None,
                    is_fullscreen: false,
                },
                PlaneDrawItem::Relay {
                    source_target: "*space_overlay_target0".into(),
                    blend: 2,
                    alpha: 0.5,
                    composed_cm: None,
                    offset_xy: [160.0, 160.0],
                    pivot: [16.0, 16.0],
                    transform: None,
                    is_fullscreen: false,
                },
            ],
        );

        assert!(inline_simple_sprite_targets_impl(
            &masters,
            &mut plane_items,
            &mut instances,
            &mut cms,
            &mut scratch,
        ));

        // Plane -4 merged all 3 sprites into 1 contiguous instanced draw!
        assert_eq!(plane_items[&-4].len(), 1);
        assert!(matches!(plane_items[&-4][0], PlaneDrawItem::Sprites { blend_bucket: 0, ref range } if range.len() == 3));
        // Plane -46 converted `[0x42]` relay into 1 sprite instance carrying `blocker_cm`!
        assert_eq!(plane_items[&-46].len(), 1);
        let PlaneDrawItem::Sprites { range: em_r, .. } = &plane_items[&-46][0] else {
            panic!("expected inlined emissive blocker sprite");
        };
        assert_eq!(em_r.len(), 1);
        assert!(instances[em_r.start as usize].cm_index > 0);
        // Plane 10 dropped the `*` producer and coalesced both BLEND_ADD starlight relays into 1 batch!
        assert_eq!(plane_items[&10].len(), 1);
        let PlaneDrawItem::Sprites { blend_bucket: st_b, range: st_r } = &plane_items[&10][0] else {
            panic!("expected coalesced starlight batch");
        };
        assert_eq!(*st_b, 1);
        assert_eq!(st_r.len(), 2);
        assert_eq!(instances[st_r.start as usize].pos_size[0], 128.0);
        assert_eq!(instances[st_r.start as usize + 1].pos_size[0], 160.0);
    }

    #[test]
    fn inline_simple_sprite_targets_keeps_filter_referenced_targets_offscreen() {
        let mut masters: HashMap<i32, Arc<PlaneMasterInfo>> = HashMap::new();
        masters.insert(
            22,
            Arc::new(PlaneMasterInfo {
                plane_id: 22,
                render_target: None,
                blend_mode: 0,
                alpha: 1.0,
                color: None,
                transform: None,
                filters: vec![AppearanceFilter {
                    filter_type: Some("alpha".into()),
                    render_source: Some("*mask_target".into()),
                    ..Default::default()
                }],
            }),
        );
        let mut instances = vec![dummy_sprite(0.0, 0.0)];
        let mut scratch = InlineTargetScratch::default();
        let mut cms = vec![ColorMatrixGpu::identity()];
        let mut plane_items: HashMap<i32, Vec<PlaneDrawItem>> = HashMap::new();
        plane_items.insert(
            1,
            vec![PlaneDrawItem::Group(Box::new(PlaneGroupItem {
                alpha: 1.0,
                blend: 0,
                composed_cm: None,
                transform: None,
                pivot: [16.0, 16.0],
                filters: Vec::new(),
                target: Some("*mask_target".into()),
                origin_xy: [0.0, 0.0],
                items: vec![PlaneDrawItem::Sprites { blend_bucket: 0, range: 0..1 }],
            }))],
        );

        assert!(!inline_simple_sprite_targets_impl(
            &masters,
            &mut plane_items,
            &mut instances,
            &mut cms,
            &mut scratch,
        ));
        assert!(matches!(plane_items[&1][0], PlaneDrawItem::Group(_)));
    }

    #[test]
    fn assign_sprite_target_slots_prioritizes_filter_masks_past_low_tier_soft_cap() {
        let budget = PlaneSlotBudget::for_tier(GpuMemoryTier::Low, true, 2);
        let mut mp = MultiPlaneScratch::default();
        mp.live.insert(-4);
        mp.live.insert(-3);
        mp.sprite_target_names.insert("*HoloScanline 0".into());
        mp.sprite_target_names.insert("HOLOGRAM 0".into());
        mp.target_to_plane.insert("*HoloScanline 0".into(), -4);
        mp.target_to_plane.insert("HOLOGRAM 0".into(), -3);
        mp.referenced_source_names.insert("*HoloScanline 0".into());
        mp.referenced_source_names.insert("HOLOGRAM 0".into());
        mp.filter_referenced_source_names
            .insert("*HoloScanline 0".into());

        // Even when multi-Z plane targets already reached `max_sprite_slot_end`, the alpha-mask
        // sprite target `*HoloScanline 0` must still receive a slot while leaving room for depth >= 2.
        let next = assign_sprite_target_slots(&mut mp, budget, budget.max_sprite_slot_end);
        assert_eq!(
            mp.sprite_target_slots.get("*HoloScanline 0").copied(),
            Some(budget.max_sprite_slot_end),
            "filter-referenced *HoloScanline 0 must not be starved by tier soft cap"
        );
        assert!(
            !mp.sprite_target_slots.contains_key("HOLOGRAM 0"),
            "relay-only target stays bounded by tier soft cap"
        );
        let (depth_cap, total_slots) = budget.finalize(next, 2, 4);
        assert!(depth_cap >= 2);
        assert!(total_slots <= budget.hard_ceiling);

        // Even under heavy filter-referenced sprite target pressure, `filter_slot_end` stops
        // `reserved_depth * 3` slots before `max_plane_slot_end` so depth-2 groups are never crowded out.
        let mut mp_full = MultiPlaneScratch::default();
        mp_full.live.insert(-4);
        for idx in 0..8 {
            let name = format!("*Mask{idx}");
            mp_full.sprite_target_names.insert(name.clone());
            mp_full.target_to_plane.insert(name.clone(), -4);
            mp_full.referenced_source_names.insert(name.clone());
            mp_full.filter_referenced_source_names.insert(name);
        }
        let next_full = assign_sprite_target_slots(
            &mut mp_full,
            budget,
            budget.max_plane_slot_end.saturating_sub(8),
        );
        let (depth_full, total_full) = budget.finalize(next_full, 2, 4);
        assert!(
            depth_full >= 2,
            "optional * sprite targets must never crowd out depth-2 nested groups (got depth_cap={depth_full})"
        );
        assert!(total_full <= budget.hard_ceiling);
    }

    #[test]
    fn compute_group_logical_aabb_excludes_star_offscreen_child_targets() {
        let instances = vec![
            dummy_sprite(0.0, 0.0),     // `*HoloScanline 0` shifted to [0..32, 0..32]
            dummy_sprite(240.0, 180.0), // `holo_pad_hologram` at [240..272, 180..212]
        ];
        let holo_group = PlaneGroupItem {
            alpha: 1.0,
            blend: 0,
            composed_cm: None,
            transform: None,
            pivot: [256.0, 196.0],
            filters: vec![AppearanceFilter {
                filter_type: Some("alpha".into()),
                render_source: Some("*HoloScanline 0".into()),
                ..Default::default()
            }],
            target: Some("HOLOGRAM 0".into()),
            origin_xy: [240.0, 180.0],
            items: vec![
                PlaneDrawItem::Sprites {
                    blend_bucket: 0,
                    range: 1..2,
                },
                PlaneDrawItem::Group(Box::new(PlaneGroupItem {
                    alpha: 1.0,
                    blend: 0,
                    composed_cm: None,
                    transform: None,
                    pivot: [16.0, 16.0],
                    filters: Vec::new(),
                    target: Some("*HoloScanline 0".into()),
                    origin_xy: [0.0, 0.0],
                    items: vec![PlaneDrawItem::Sprites {
                        blend_bucket: 0,
                        range: 0..1,
                    }],
                })),
            ],
        };
        // `compute_group_logical_aabb` pads by 2px (`[240-2, 180-2, 272+2, 212+2]`); if `*HoloScanline 0`
        // at `[0..32, 0..32]` were not excluded, `min_x/min_y` would collapse to `-2.0`.
        assert_eq!(
            compute_group_logical_aabb(&holo_group, &instances),
            Some([238.0, 178.0, 274.0, 214.0])
        );
    }
}
