use super::*;

static NEXT_VM_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl Vm {
    pub fn new(ctx: &'static dm::Context, tree: &'static ObjectTree, rsc_root: PathBuf, catalogs: HashMap<String, Catalog>) -> Vm {
        Self::from_context(VmContext::Boot(ctx),tree,rsc_root,catalogs)
    }
    pub(crate) fn from_context(ctx:VmContext,tree:&'static ObjectTree,rsc_root:PathBuf,catalogs:HashMap<String,Catalog>)->Vm{
        let find = |p: &str| tree.find(p).map(|t| t.index()).unwrap_or(NodeIndex::end());
        let mut syms = SymTable::new();
        let sym_anchored = syms.intern("anchored");
        let global_decl_names = tree[tree.root().index()].vars.keys().map(|name| syms.intern(name.as_str())).collect();
        let mut static_member_names = HashSet::default();
        for ty in tree.iter_types() {
            for (name, var) in &tree[ty.index()].vars {
                if var.declaration.as_ref().is_some_and(|decl| decl.var_type.flags.is_static()) {
                    static_member_names.insert(syms.intern(name.as_str()));
                }
            }
        }
        register_vm_for_text_refs();
        let mut vm = Vm {
            headless: false,
            ctx,
            tree,
            syms,
            sym_anchored,
            type_flags: Vec::new(),
            ty_image: None,
            ty_turf: None,
            ty_dm_filter: None,
            ty_mutable_appearance: None,
            ty_icon: None,
            ty_particles: None,
            ty_pixloc: None,
            ty_vector: None,
            ty_matrix: None,
            ty_savefile: None,
            ty_generator: None,
            ty_database: None,
            ty_regex: None,
            ty_sound: None,
            any_op_stringify: false,
            any_op_overload: false,
            del_in_progress: HashSet::default(),
            alist_ref_keys: HashMap::default(),
            objs: ObjTable::new(),
            #[cfg(test)]
            test_high_objs: HashMap::default(),
            flight_counts: crate::flight_recorder::enabled().then(Default::default),
            empty_name: Text::plain(""),
            deleted_count: 0,
            interned_appearance_changes: 0,
            world_atom_count: 0,
            world_by_kind: Default::default(),
            contents_lists: HashMap::default(),
            vis_contents_lists: HashMap::default(),
            vis_locs_lists: HashMap::default(),
            vis_image_holders: HashMap::default(),
            gc_pending: Vec::new(),
            gc_heap: std::collections::BinaryHeap::new(),
            gc_survivors: HashSet::default(),
            gc_budget_tick: 0,
            gc_budget_spent: std::time::Duration::ZERO,
            gc_exhausted_tick: 0,
            gc_collecting: HashSet::default(),
            gc_roots: Default::default(),
            gc_task_roots: HashMap::default(),
            active_root_task: None,
            active_roots: Default::default(),
            gc_counts: None,
            gc_expr_counts: None,
            gc_defer_census: 0,
            gc_deferred_invalidate: false,
            gc_list_gen: 1,
            gc_lists: Default::default(),
            gc_list_links: Default::default(),
            gc_pointers: HashMap::default(),
            gc_expr_pointers: Default::default(),
            globals: HashMap::default(),
            proc_statics: HashMap::default(),
            statics: HashMap::default(),
            global_decl_names,
            static_member_names,
            world: ObjId(0),
            hub_password_written: false,
            grid: Default::default(),
            opacity_rev: 1,
            maxx: 0,
            prefab_overrides: Vec::new(),
            last_obstacle: None,
            builtin_overridden: HashMap::default(),
            maxy: 0,
            maxz: 0,
            resizing_world: false,
            icon_size: (32, 32),
            areas: HashMap::default(),
            map_preinit: false,
            startup_maps: Default::default(),
            time: 0.0,
            clock_tick: 0,
            clock_tick_lag: 1.0,
            spawns: Vec::new(),
            spawn_seq: 0,
            tpl_cache: HashMap::default(),
            str_cache: HashMap::default(),
            res_cache: HashMap::default(),
            compiled_resources: None,
            standby_mode:false,
            finishing_world: false,
            file_refs: std::cell::RefCell::default(),
            resource_refs: std::cell::RefCell::default(),
            proc_refs: std::cell::RefCell::default(),
            list_refs: std::cell::RefCell::default(),
            list_refs_gc_at: std::cell::Cell::new(4096),
            var_inits: HashMap::default(),
            type_defaults: HashMap::default(),
            clients: HashMap::default(),
            deleting_clients: Vec::new(),
            mouse_down: HashMap::default(),
            catalogs,
            rsc_root,
            boot_time: std::time::SystemTime::now(),
            warned: HashSet::default(),
            depth: 0,
            call_stack: Vec::new(),
            frame_stack: Vec::new(),
            area_var_coords_cache: RefCell::default(),
            non_default_bounds: HashSet::default(),
            world_tick_cache: None,
            stat_collect: None,
            stat_defined: None,
            stat_for: None,
            callee_depth: HashMap::default(),
            tick_count: 0,
            tick_start: std::time::Instant::now(),
            tick_usage_samples: Default::default(),
            last_tick_ms: 0.0,
            avg_tick_ms: 0.0,
            avg_map_ms: 0.0,
            try_depth: 0,
            error_reach: ErrorReach::Log,
            out_of_memory_logged: Default::default(),
            prompts: HashMap::default(),
            wingets: HashMap::default(),
            prompt_seq: 0,
            export_dot_next: false,
            suspend_dot: None,
            parked: HashMap::default(),
            in_error_handler: false,
            outer_try: false,
            ended_callers: Default::default(),
            stack_floor: 0,
            slow_mark: (std::time::Instant::now(), 0),
            yielders: Vec::new(),
            same_tick_spawns: std::collections::VecDeque::new(),
            same_tick_tasks: std::collections::VecDeque::new(),
            same_tick_active: false,
            defer_same_tick_sleep: std::cell::Cell::new(false),
            sleep_seq: 0,
            world_tick_ran_tick: 0,
            tasks: Vec::new(),
            spare_stacks: Vec::new(),
            task_seq: 0,
            task_count: 0,
            no_wait_cache: HashMap::default(),
            del_may_sleep_cache: HashMap::default(),
            budget: 0,
            lenient: false,
            compat: crate::compat::Compat::default(),
            overrides: HashMap::default(),
            ext: Default::default(),
            root_kinds: [
                (find("/area"), Kind::Area),
                (find("/turf"), Kind::Turf),
                (find("/obj"), Kind::Obj),
                (find("/mob"), Kind::Mob),
                (find("/client"), Kind::Client),
                (find("/world"), Kind::World),
                (find("/atom/movable"), Kind::Movable),
                (find("/atom"), Kind::Atom),
            ],
            caches: Caches::default(),
            native_stats: HashMap::default(),
            proc_stats: HashMap::default(),
            profile: Profile::default(),
            child_ns: 0,
            vm_enabled: !crate::settings::env_var_os("DMRUN_VM").is_some_and(|v| v == "off" || v == "0"),
            user_proc_names: HashSet::default(),
            builtin_method_names: HashSet::default(),
            root_user_procs: HashMap::default(),
            hot_statics: HashMap::default(),
            hot_procs: HashMap::default(),
            hot_proc_chains: HashMap::default(),
            hot_proc_types: HashSet::default(),
            hot_var_decls: HashMap::default(),
            hot_var_types: HashSet::default(),
            hot_static_names: HashMap::default(),
            post_reload_hook_error: None,
            rollback_watched_procs: HashMap::default(),
            rollback_error_hits: Vec::new(),
            compiled_procs: HashMap::default(),
            proc_ids: HashMap::default(),
            proc_dispatch: HashMap::default(),
            proc_dispatch_l1: Box::new([(u32::MAX, 0, 0); PROC_DISPATCH_L1_SIZE]),
            proc_entries: Vec::new(),
            value_vec_pool: Vec::new(),
            vm_stats: Default::default(),
            appearance_cache: HashMap::default(),
            snapshot_stack: Vec::new(),
            float_fields_cache: None,
            appearance_key_buf: Vec::new(),
            appearance_json_cache: HashMap::default(),
            appearance_json_inherited_cache: HashMap::default(),
            atom_app_cache: HashMap::default(),
            tags: HashMap::default(),
            log_sink: None,
            vm_id: NEXT_VM_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            gc_verify_override: None,
            gc_verify_seq: 0,
            gc_last_clean: None,
        };
        let n_types = tree.iter_types().map(|t| t.index().index() + 1).max().unwrap_or(0);
        vm.caches.children = vec![Vec::new(); n_types];
        vm.caches.type_by_path.reserve(n_types);
        vm.type_flags = vec![0; n_types];
        let root_idx = tree.root().index();
        for t in tree.iter_types() {
            let ti = t.index();
            vm.caches.type_by_path.insert(tree[ti].path.as_str(), ti);
            if let Some(p) = t.parent_type_index() {
                vm.caches.children[p.index()].push(ti);
            }
            for k in t.vars.keys() {
                vm.syms.intern(k);
            }
            for (k, pv) in &tree[ti].procs {
                let sym = vm.syms.intern(k);
                if ti != root_idx && pv.value.iter().any(|v| v.code.is_none() && v.location.is_builtins()) {
                    vm.builtin_method_names.insert(sym);
                }
                if ti == root_idx {
                    let idx = pv.value.iter().position(|v| v.is_declaration && !v.location.is_builtins())
                        .or_else(|| pv.value.iter().position(|v| v.code.is_some() || !v.location.is_builtins()));
                    if let Some(idx) = idx {
                        vm.user_proc_names.insert(sym);
                        vm.root_user_procs.insert(sym, (idx, k.as_str(), u32::MAX));
                    }
                } else if pv.value.iter().any(|v| v.code.is_some() || !v.location.is_builtins()) {
                    vm.user_proc_names.insert(sym);
                    if k.as_str() == "operator\"\"" {
                        vm.any_op_stringify = true;
                    }
                    if k.as_str().starts_with("operator") {
                        vm.any_op_overload = true;
                    }
                }
            }
        }
        for children in &mut vm.caches.children {
            children.shrink_to_fit();
        }
        let mut visits: Vec<_> = tree.iter_types()
            .filter(|ty| ty.parent_type_index().is_none())
            .map(|ty| (ty.index(), false))
            .collect();
        vm.caches.subtree_ranges = vec![0..0; n_types];
        vm.caches.method_layout = vec![root_idx; n_types];
        vm.caches.declaration_layout = vec![root_idx; n_types];
        let mut next = 0;
        while let Some((ty, exiting)) = visits.pop() {
            let i = ty.index();
            if exiting {
                vm.caches.subtree_ranges[i].end = next;
            } else {
                // A type that only changes defaults inherits the complete
                // method or declaration lookup result of its nearest owner.
                let parent = tree[ty].parent_type_index();
                vm.caches.method_layout[i] = parent.filter(|_| tree[ty].procs.is_empty())
                    .map_or(ty, |p| vm.caches.method_layout[p.index()]);
                vm.caches.declaration_layout[i] = parent.filter(|_| tree[ty].vars.values().all(|v| v.declaration.is_none()))
                    .map_or(ty, |p| vm.caches.declaration_layout[p.index()]);
                vm.caches.subtree_ranges[i].start = next;
                next += 1;
                visits.push((ty, true));
                visits.extend(vm.caches.children[i].iter().map(|child| (*child, false)));
            }
        }
        vm.caches.kinds = vec![Kind::Datum; n_types];
        for ty in tree.iter_types().map(|t| t.index()) {
            if let Some((_, kind)) = vm.root_kinds.iter().find(|(root, _)| {
                *root != NodeIndex::end() && vm.is_subtype(ty, *root)
            }) {
                vm.caches.kinds[ty.index()] = *kind;
            }
        }
        let ty_atom = find("/atom");
        let ty_movable = find("/atom/movable");
        vm.ty_image = vm.find_type("/image");
        vm.ty_turf = vm.find_type("/turf");
        vm.ty_dm_filter = vm.find_type("/dm_filter");
        vm.ty_mutable_appearance = vm.find_type("/mutable_appearance");
        vm.ty_icon = vm.find_type("/icon");
        vm.ty_particles = vm.find_type("/particles");
        vm.ty_pixloc = vm.find_type("/pixloc");
        vm.ty_vector = vm.find_type("/vector");
        vm.ty_matrix = vm.find_type("/matrix");
        vm.ty_savefile = vm.find_type("/savefile");
        vm.ty_generator = vm.find_type("/generator");
        vm.ty_database = vm.find_type("/database");
        vm.ty_regex = vm.find_type("/regex");
        vm.ty_sound = vm.find_type("/sound");
        let ty_exception = vm.find_type("/exception");
        let ty_datum = vm.find_type("/datum");
        let ty_callee = vm.find_type("/callee");
        let mut mark_subtree = |root: Option<NodeIndex>, flag: u16| {
            let Some(root) = root else { return };
            let mut stack = vec![root];
            while let Some(t) = stack.pop() {
                vm.type_flags[t.index()] |= flag;
                stack.extend(vm.caches.children[t.index()].iter().copied());
            }
        };
        mark_subtree((ty_atom != NodeIndex::end()).then_some(ty_atom), tflags::ATOM);
        mark_subtree((ty_movable != NodeIndex::end()).then_some(ty_movable), tflags::MOVABLE);
        mark_subtree(vm.ty_image, tflags::IMAGE);
        mark_subtree(vm.ty_dm_filter, tflags::DM_FILTER);
        mark_subtree(vm.ty_mutable_appearance, tflags::MUTABLE_APPEARANCE);
        mark_subtree(vm.ty_icon, tflags::ICON);
        mark_subtree(vm.ty_particles, tflags::PARTICLES);
        mark_subtree(vm.ty_pixloc, tflags::PIXLOC);
        mark_subtree(vm.ty_vector, tflags::VECTOR);
        mark_subtree(vm.ty_matrix, tflags::MATRIX);
        mark_subtree(vm.ty_savefile, tflags::SAVEFILE);
        mark_subtree(vm.ty_generator, tflags::GENERATOR);
        mark_subtree(ty_exception, tflags::EXCEPTION);
        mark_subtree(ty_datum, tflags::DATUM);
        mark_subtree(ty_callee, tflags::CALLEE);
        vm.objs.push(None); // ObjId(0) is never valid
        vm
    }

    pub(crate) fn audit_extension(&mut self, library: &str, func: &str, status: &'static str) {
        static AUDIT: std::sync::LazyLock<bool> =
            std::sync::LazyLock::new(|| crate::settings::env_var_os("DMRUN_AUDIT_EXTENSIONS").is_some());
        if *AUDIT {
            *self.ext.extension_counts.entry((library.to_owned(), func.to_owned(), status)).or_default() += 1;
        }
    }

    pub fn flush_extension_audit(&mut self) {
        for ((library, function, status), count) in self.ext.extension_counts.drain() {
            let call = serde_json::json!({ "library": library, "function": function, "status": status, "count": count });
            eprintln!("[extension] {call}");
        }
    }

    pub fn warn_once(&mut self, key: &str, msg: &str) {
        if self.warned.insert(key.to_string()) {
            eprintln!("[dmrun] {msg}");
        }
    }

    /// DMRUN_PROC_STATS=1: DM procs by self time (printed at exit).
    pub fn dump_proc_stats(&self) {
        let mut v: Vec<_> = self.proc_stats.iter().collect();
        v.sort_by(|a, b| b.1 .1.cmp(&a.1 .1));
        let total: u64 = v.iter().map(|x| x.1 .1).sum();
        eprintln!("[proc-stats] self_ms share calls proc  (total {:.0} ms)", total as f64 / 1e6);
        for ((t, n), (c, ns)) in v.iter().take(50) {
            eprintln!(
                "[proc-stats] {:8.1} {:5.1}% {:9} {}/{n}",
                *ns as f64 / 1e6,
                *ns as f64 * 100.0 / total.max(1) as f64,
                c,
                self.type_path(*t).trim_end_matches('/')
            );
        }
    }

    /// DMRUN_NATIVE_STATS=1: where builtin calls spend time (printed at exit).
    pub fn dump_native_stats(&self) {
        let mut v: Vec<_> = self.native_stats.iter().collect();
        v.sort_by(|a, b| b.1 .1.cmp(&a.1 .1));
        eprintln!("[native-stats] name calls total_ms");
        for (n, (c, d)) in v.iter().take(40) {
            eprintln!("[native-stats] {n} {c} {:.1}", d.as_secs_f64() * 1000.0);
        }
    }

    /// DMRUN_VM_STATS=1: bytecode compiler coverage and IC hit summary.
    pub fn dump_vm_stats(&self) {
        let s = &self.vm_stats;
        let fic_tot = s.field_ic_hits + s.field_ic_misses;
        let cic_tot = s.call_ic_hits + s.call_ic_misses;
        let fic_pct = if fic_tot > 0 { s.field_ic_hits as f64 * 100.0 / fic_tot as f64 } else { 0.0 };
        let cic_pct = if cic_tot > 0 { s.call_ic_hits as f64 * 100.0 / cic_tot as f64 } else { 0.0 };
        eprintln!(
            "[vm-stats] enabled={} compiled_ok={} fallback={} vm_calls={} field_ic={}/{} ({:.1}%) call_ic={}/{} ({:.1}%)",
            self.vm_enabled, s.compiled_ok, s.compiled_fallback, s.vm_calls,
            s.field_ic_hits, fic_tot, fic_pct, s.call_ic_hits, cic_tot, cic_pct
        );
    }

    #[inline]
    pub fn intern(&mut self, s: &str) -> Sym {
        self.syms.intern(s)
    }

    #[inline]
    pub fn sym_opt(&self, s: &str) -> Option<Sym> {
        self.syms.get(s)
    }

    #[inline]
    pub fn sym_str(&self, sym: Sym) -> &str {
        self.syms.resolve(sym)
    }

    #[inline]
    pub fn has_type_flag(&self, ty: NodeIndex, flag: u16) -> bool {
        self.type_flags.get(ty.index()).is_some_and(|f| (*f & flag) != 0)
    }

    #[inline]
    pub fn obj_has_type_flag(&self, v: &Value, flag: u16) -> bool {
        v.as_ref().and_then(|id| self.obj(id)).is_some_and(|o| self.has_type_flag(o.ty, flag))
    }

    #[inline]
    pub fn res_name(&mut self, s: &'static str) -> ResourceName {
        if let Some(cached) = self.res_cache.get(s) {
            cached.clone()
        } else {
            let name = ResourceName::from(s);
            self.res_cache.insert(s, name.clone());
            name
        }
    }
}
