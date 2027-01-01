//! Opt-in census of VM allocations. Sizes are payload estimates based on
//! capacity and do not include allocator rounding or retained free pages.

use std::mem::size_of;
use std::rc::Rc;
use std::sync::Arc;

use dm::objtree::NodeIndex;

use crate::fast::{HashMap, HashSet};
use crate::gc::{ExpressionCounts, StoredObjCounts};
use crate::generator::Gen;
use crate::interp::{Frame, Obj, Place, PointerTarget, TypeDefaults, VarLayout, VarStore, Vm};
use crate::text::{Text, TextHeap};
use crate::value::{DmList, Key, Value};
use crate::vm_code::{CProc, ConstVal};

const RC_HEADER: usize = size_of::<[usize; 2]>();

fn map_bytes<K, V>(map: &HashMap<K, V>) -> usize {
    map.capacity() * (size_of::<(K, V)>() + 1)
}

#[derive(Default)]
struct Census {
    text: TextHeap,
    pending: Vec<Value>,
    lists: HashSet<usize>,
    pointers: HashSet<usize>,
    assoc_tables: HashSet<usize>,
    defaults: HashSet<usize>,
    default_slices: HashSet<usize>,
    var_layouts: HashSet<usize>,
    compiled: HashSet<usize>,
    list_items: usize,
    list_bytes: usize,
    borrowed_lists: usize,
    assoc_entries: usize,
    assoc_bytes: usize,
    empty_assoc_tables: usize,
    default_entries: usize,
    default_bytes: usize,
    compiled_bytes: usize,
}

impl Census {
    fn value(&mut self, value: &Value) {
        match value {
            Value::Text(text) => self.text.text(text),
            Value::List(list) if self.lists.insert(Rc::as_ptr(list) as usize) => {
                self.pending.push(value.clone());
            }
            Value::Pointer(ptr) if self.pointers.insert(Rc::as_ptr(ptr) as usize) => {
                self.pending.push(value.clone());
            }
            _ => {}
        }
    }

    fn list(&mut self, list: &DmList) {
        self.list_items += list.items.len();
        self.list_bytes += list.approx_heap_bytes();
        for value in &list.items {
            self.value(value);
        }
        if let Some(identity) = list.assoc.heap_identity() {
            self.empty_assoc_tables += usize::from(list.assoc.len() == 0);
            if self.assoc_tables.insert(identity) {
                self.assoc_entries += list.assoc.len();
                self.assoc_bytes += list.assoc.approx_heap_bytes();
                for (key, value) in list.assoc.stored_pairs() {
                    if let Key::Text(text) = key {
                        self.text.text(text.as_text());
                    }
                    self.value(value);
                }
            }
        }
    }

    fn drain(&mut self) {
        // Each visit can discover more work, including cycles through lists.
        while let Some(value) = self.pending.pop() {
            match value {
                Value::List(list) => match list.try_borrow() {
                    Ok(list) => self.list(&list),
                    Err(_) => self.borrowed_lists += 1,
                },
                Value::Pointer(ptr) => match &ptr.place {
                    Place::ListIdx(list, index) => {
                        self.value(&Value::List(list.clone()));
                        self.value(index);
                    }
                    Place::ListLen(list) => self.value(&Value::List(list.clone())),
                    Place::Deref(inner) => self.value(&Value::Pointer(inner.clone())),
                    Place::Var(target, _) => self.value(target),
                    Place::OverloadIdx(target, index) => {
                        self.value(target);
                        self.value(index);
                    }
                    _ => {}
                },
                _ => unreachable!(),
            }
        }
        self.list_bytes += self.lists.len() * (RC_HEADER + size_of::<crate::value::ListCell>());
    }

    fn defaults(&mut self, defaults: &Rc<TypeDefaults>) {
        if self.defaults.insert(Rc::as_ptr(defaults) as usize) {
            self.default_entries += defaults.len();
            self.default_bytes += RC_HEADER
                + size_of::<TypeDefaults>()
                + self.default_slice_bytes(&defaults.syms)
                + self.default_slice_bytes(defaults.low_slots())
                + self.default_slice_bytes(defaults.high_table())
                + std::mem::size_of_val(&*defaults.blocks);
            for block in &defaults.blocks {
                let bytes = self.default_slice_bytes(block);
                self.default_bytes += bytes;
                if bytes > 0 {
                    for value in block.iter() { self.value(value); }
                }
            }
        }
    }

    fn default_slice_bytes<T>(&mut self, slice: &Rc<[T]>) -> usize {
        if self.default_slices.insert(slice.as_ptr() as usize) {
            RC_HEADER + std::mem::size_of_val(&**slice)
        } else {
            0
        }
    }

    fn var_layout_bytes(&mut self, layout: &Rc<VarLayout>) -> usize {
        if self.var_layouts.insert(Rc::as_ptr(layout) as usize) {
            RC_HEADER + size_of::<VarLayout>() + layout.approx_heap_bytes()
        } else {
            0
        }
    }

    fn compiled(&mut self, proc: &Rc<CProc>) {
        if self.compiled.insert(Rc::as_ptr(proc) as usize) {
            self.compiled_bytes += RC_HEADER + proc.approx_bytes();
            for constant in &proc.consts {
                if let ConstVal::Text(text) = constant {
                    self.text.text(text);
                }
            }
            for interp in &proc.interps {
                self.text.template(&interp.template);
            }
            for list in &proc.literal_lists {
                self.list(list);
            }
        }
    }

    fn frame(&mut self, frame: &Frame) {
        for value in frame
            .slot_locals
            .iter()
            .chain(&frame.args)
            .chain([&frame.src, &frame.usr, &frame.dot])
        {
            self.value(value);
        }
        if let Some(cold) = frame.cold() {
            for value in cold.locals.values() {
                self.value(value);
            }
            self.value(&cold.last_animation);
            if let Some(args) = &cold.args_backing {
                self.value(&Value::List(args.clone()));
            }
        }
        if let Ok(args) = frame.args_list.try_borrow() {
            if let Some(args) = args.as_ref() {
                self.value(&Value::List(args.clone()));
            }
        }
        if let Some(proc) = &frame.cproc {
            self.compiled(proc);
        }
    }

    fn vm_roots(&mut self, vm: &Vm) {
        for value in vm
            .globals
            .values()
            .chain(vm.statics.values())
            .chain(vm.proc_statics.values())
            .chain(vm.prefab_overrides.iter().map(|(_, value)| value))
            .chain(vm.suspend_dot.iter())
            .chain(vm.float_fields_cache.iter().flatten())
            .chain(vm.ext.walks.iter().map(|walk| &walk.target))
            .chain(vm.ext.sf.read_values())
        {
            self.value(value);
        }
        for roots in [&vm.gc_roots, &vm.active_roots]
            .into_iter()
            .chain(vm.gc_task_roots.values())
        {
            for value in roots.values.iter().chain(&roots.expression) {
                self.value(value);
            }
        }
        for (source, location, control) in vm.mouse_down.values() {
            self.value(source);
            self.value(location);
            self.value(control);
        }
        vm.ext.byond_api.visit_roots(|value| self.value(value));
        for generator in vm.ext.generators.values() {
            let mut inner = generator;
            loop {
                inner = match inner {
                    Gen::Base { a, b, .. } => {
                        self.value(a);
                        self.value(b);
                        break;
                    }
                    Gen::Turn(inner, _) => inner,
                    Gen::Op(inner, _, operand) => {
                        self.value(operand);
                        inner
                    }
                };
            }
        }
        for list in vm
            .contents_lists
            .values()
            .chain(vm.vis_contents_lists.values())
            .chain(vm.vis_locs_lists.values())
        {
            self.value(&Value::List(list.clone()));
        }
        for list in vm
            .list_refs
            .borrow()
            .lists()
            .values()
            .filter_map(|list| list.upgrade())
        {
            self.value(&Value::List(list));
        }
        for spawned in &vm.spawns {
            self.frame(&spawned.frame);
            if let Some((proc, _)) = &spawned.compiled {
                self.compiled(proc);
            }
        }
        for live in &vm.frame_stack {
            // As in the GC census, frames stay registered at stable addresses
            // while their coroutines are suspended. This walk never resumes DM.
            self.frame(unsafe { &*live.ptr });
            if let Some(args) = &live.args_backing {
                self.value(&Value::List(args.clone()));
            }
        }
        for defaults in vm.type_defaults.values() {
            self.defaults(defaults);
        }
        for proc in vm
            .compiled_procs
            .values()
            .flatten()
            .chain(vm.proc_entries.iter().filter_map(|p| p.compiled.as_ref()))
        {
            self.compiled(proc);
        }
        for text in vm.str_cache.values().chain(vm.ext.world_address.iter()) {
            self.text.text(text);
        }
        for tpl in vm.tpl_cache.values() {
            self.text.template(tpl);
        }
        for text in vm
            .appearance_json_cache
            .values()
            .flatten()
            .chain(
                vm.appearance_json_inherited_cache
                    .values()
                    .flatten()
                    .filter_map(|(_, text)| text.as_ref()),
            )
            .chain(
                vm.atom_app_cache
                    .values()
                    .filter_map(|(_, text)| text.as_ref()),
            )
        {
            self.text.string(text);
        }
    }
}

fn smaps_rollup() -> Option<[usize; 3]> {
    #[cfg(target_os = "linux")]
    {
        let snapshot = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
        let bytes = |field| {
            let value = snapshot.lines().find_map(|line| line.strip_prefix(field))?;
            Some(value.split_whitespace().next()?.parse::<usize>().ok()? * 1024)
        };
        Some([bytes("Rss:")?, bytes("Pss:")?, bytes("Anonymous:")?])
    }
    #[cfg(not(target_os = "linux"))]
    None
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct IconMemoryCensus {
    pub live_icon_objects: usize,
    pub live_icon_pixel_bytes: usize,
    pub decoded_icon_cache_bytes: usize,
    pub decoded_icon_cache_limit_bytes: usize,
    pub decoded_icon_cache_entries: usize,
    pub decoded_icon_cache_weak_entries: usize,
    pub decoded_icon_cache_weak_live: usize,
    pub decoded_icon_cache_hits: u64,
    pub decoded_icon_cache_weak_hits: u64,
    pub decoded_icon_cache_misses: u64,
    pub decoded_icon_cache_evictions: u64,
}

pub(crate) fn icon_memory_census(vm: &Vm) -> IconMemoryCensus {
    let mut seen_pixels = HashSet::default();
    let mut live_icon_pixel_bytes = 0;
    for icon in vm.ext.icons.values() {
        if let crate::icons::IconSrc::Data(icon) = &icon.src {
            for (_, state) in &icon.states {
                for pixels in &state.images {
                    if seen_pixels.insert(Rc::as_ptr(pixels) as usize) {
                        live_icon_pixel_bytes += RC_HEADER
                            + size_of::<Vec<lodepng::RGBA>>()
                            + pixels.capacity() * size_of::<lodepng::RGBA>();
                    }
                }
            }
        }
    }
    let cache = crate::icons::decoded_cache_stats();
    IconMemoryCensus {
        live_icon_objects: vm.ext.icons.len(),
        live_icon_pixel_bytes,
        decoded_icon_cache_bytes: cache.strong_bytes,
        decoded_icon_cache_limit_bytes: cache.limit_bytes,
        decoded_icon_cache_entries: cache.strong_entries,
        decoded_icon_cache_weak_entries: cache.weak_entries,
        decoded_icon_cache_weak_live: cache.weak_live,
        decoded_icon_cache_hits: cache.strong_hits,
        decoded_icon_cache_weak_hits: cache.weak_hits,
        decoded_icon_cache_misses: cache.misses,
        decoded_icon_cache_evictions: cache.evictions,
    }
}

fn format_icon_census_line(icons: &IconMemoryCensus) -> String {
    format!(
        "[heap-icons] live_icon_objects={} live_icon_pixel_bytes={} decoded_icon_cache_bytes={} decoded_icon_cache_limit_bytes={} decoded_icon_cache_entries={} decoded_icon_cache_weak_entries={} decoded_icon_cache_weak_live={} decoded_icon_cache_hits={} decoded_icon_cache_weak_hits={} decoded_icon_cache_misses={} decoded_icon_cache_evictions={}",
        icons.live_icon_objects,
        icons.live_icon_pixel_bytes,
        icons.decoded_icon_cache_bytes,
        icons.decoded_icon_cache_limit_bytes,
        icons.decoded_icon_cache_entries,
        icons.decoded_icon_cache_weak_entries,
        icons.decoded_icon_cache_weak_live,
        icons.decoded_icon_cache_hits,
        icons.decoded_icon_cache_weak_hits,
        icons.decoded_icon_cache_misses,
        icons.decoded_icon_cache_evictions,
    )
}

pub(crate) fn dump(vm: &Vm) {
    // Capture process memory before allocating the census's working sets.
    let smaps = smaps_rollup();
    #[cfg(windows)]
    let process = crate::metrics::sample_proc_self();
    let mut census = Census::default();
    let mut types: HashMap<NodeIndex, usize> = HashMap::default();
    let mut live_objs = 0;
    let mut own_vars = 0;
    let mut own_var_bytes = 0;
    let mut own_vars_slack_bytes = 0;
    let mut lazy_empty_in_own = 0;
    let mut contents_hist = [0usize; 5];
    let mut contents_bytes = 0;
    for (_, obj) in vm.objs.iter_live() {
        live_objs += 1;
        *types.entry(obj.ty).or_default() += 1;
        own_vars += obj.vars.own.len();
        own_var_bytes += obj.vars.own.approx_heap_bytes();
        own_vars_slack_bytes += obj.vars.own.slack_bytes();
        own_var_bytes += census.var_layout_bytes(obj.vars.own.layout());
        let clen = obj.contents.len();
        contents_hist[clen.min(4)] += 1;
        // Inline contents are part of the Obj allocation.
        contents_bytes += obj.contents.approx_bytes();
        census.defaults(&obj.vars.defaults);
        census.text.text(&obj.initial_name);
        for (_, value) in &obj.vars.own {
            if matches!(value, Value::LazyEmptyList) {
                lazy_empty_in_own += 1;
            }
            census.value(value);
        }
    }
    own_var_bytes += vm.caches.var_layout_heap_bytes(|layout| census.var_layout_bytes(layout));
    census.vm_roots(vm);
    census.drain();
    let text_intern_bytes = census.text.short_interner();

    let mut types: Vec<_> = types.into_iter().collect();
    types.sort_unstable_by_key(|(ty, count)| (std::cmp::Reverse(*count), ty.index()));
    let top: Vec<_> = types
        .iter()
        .take(12)
        .map(|(ty, n)| format!("{}:{n}", vm.type_path(*ty)))
        .collect();
    eprintln!(
        "[heap] slots={} live={} free={} own_vars={} lists={} list_items={} lists_borrowed={} assoc_tables={} empty_assoc_refs={} assoc_entries={} text_nodes={} text_strings={} text_templates={} type_defaults={} default_entries={} symbols={} appearances={} icons={} tasks={} top={}",
        vm.objs.len(), live_objs, vm.deleted_count, own_vars, census.lists.len(), census.list_items,
        census.borrowed_lists, census.assoc_tables.len(), census.empty_assoc_tables, census.assoc_entries,
        census.text.nodes, census.text.strings, census.text.templates, census.defaults.len(), census.default_entries,
        vm.syms.len(), vm.appearance_cache.len(), vm.ext.icons.len(), vm.tasks.len(), top.join(","),
    );

    let slot_bytes = vm.objs.approx_slot_bytes();
    let obj_bytes = live_objs * size_of::<Obj>();
    let list_bytes = census.list_bytes + census.assoc_bytes;
    let pointer_bytes = census.pointers.len() * (RC_HEADER + size_of::<PointerTarget>());
    let global_bytes =
        map_bytes(&vm.globals) + map_bytes(&vm.statics) + map_bytes(&vm.proc_statics);
    let default_bytes = census.default_bytes + map_bytes(&vm.type_defaults);
    let gc_bytes = vm
        .gc_counts
        .as_ref()
        .map_or(0, StoredObjCounts::approx_heap_bytes)
        + vm.gc_expr_counts
            .as_ref()
            .map_or(0, ExpressionCounts::approx_heap_bytes)
        + vm.gc_lists.approx_heap_bytes()
        + map_bytes(&vm.gc_pointers)
        + vm.gc_expr_pointers.approx_heap_bytes();
    let icon_census = icon_memory_census(vm);
    let pixel_bytes = icon_census.live_icon_pixel_bytes;
    let decoded_icon_cache_bytes = icon_census.decoded_icon_cache_bytes;
    let mut resources = HashSet::default();
    let rsc_bytes: usize = vm
        .ext
        .rsc_cache
        .lock()
        .unwrap()
        .values()
        .flat_map(|m| m.values())
        .filter_map(|file| match file {
            crate::net::CachedFile::Bytes(bytes)
                if resources.insert(Arc::as_ptr(bytes).cast::<u8>() as usize) =>
            {
                Some(RC_HEADER + file.mem_bytes())
            }
            _ => None,
        })
        .sum();
    let symbols = vm.syms.heap_bytes();
    let text_bytes = census.text.bytes + text_intern_bytes;
    let tracked = slot_bytes
        + obj_bytes
        + own_var_bytes
        + contents_bytes
        + list_bytes
        + pointer_bytes
        + global_bytes
        + default_bytes
        + gc_bytes
        + census.compiled_bytes
        + pixel_bytes
        + decoded_icon_cache_bytes
        + rsc_bytes
        + symbols
        + text_bytes;
    let mib = |bytes: usize| bytes as f64 / (1024.0 * 1024.0);
    eprintln!(
        "[heap-bytes] tracked_mib={:.2} slots_mib={:.2} objs_mib={:.2} own_vars_mib={:.2} contents_mib={:.2} lists_mib={:.2} assoc_mib={:.2} pointers_mib={:.2} globals_mib={:.2} type_defaults_mib={:.2} text_mib={:.2} symbols_mib={:.2} gc_mib={:.2} cproc_mib={:.2} icons_px_mib={:.2} decoded_icon_cache_mib={:.2} rsc_cache_mib={:.2}",
        mib(tracked), mib(slot_bytes), mib(obj_bytes), mib(own_var_bytes), mib(contents_bytes),
        mib(census.list_bytes), mib(census.assoc_bytes), mib(pointer_bytes), mib(global_bytes), mib(default_bytes),
        mib(text_bytes), mib(symbols), mib(gc_bytes), mib(census.compiled_bytes), mib(pixel_bytes), mib(decoded_icon_cache_bytes), mib(rsc_bytes),
    );
    eprintln!("{}", format_icon_census_line(&icon_census));
    // VarStore lives inline in Obj, so its size is reported for layout
    // diagnostics and its inline bytes are only charged to Obj.
    eprintln!(
        "[heap-layout] vm={} obj_slot={} obj={} var_store={} type_defaults={} dm_list={} value={} text={}",
        size_of::<Vm>(), size_of::<Option<Box<Obj>>>(), size_of::<Obj>(), size_of::<VarStore>(),
        size_of::<TypeDefaults>(), size_of::<DmList>(), size_of::<Value>(), size_of::<Text>(),
    );
    #[cfg(windows)]
    eprintln!("[heap-rss] rss_mib={:.2} handles={} threads={} rss_minus_tracked_mib={:.2}",
        mib(process.rss_bytes as usize), process.open_fds, process.threads, mib(process.rss_bytes as usize) - mib(tracked));
    if let Some([rss, pss, anon]) = smaps {
        eprintln!(
            "[heap-rss] rss_mib={:.2} pss_mib={:.2} anon_mib={:.2} rss_minus_tracked_mib={:.2} anon_minus_tracked_mib={:.2}",
            mib(rss), mib(pss), mib(anon), mib(rss) - mib(tracked), mib(anon) - mib(tracked),
        );
    }
    let caches_bytes = vm.caches.approx_extra_heap_bytes();
    let mut seen_inits = HashSet::default();
    let mut var_inits_bytes = map_bytes(&vm.var_inits);
    for inits in vm.var_inits.values() {
        if seen_inits.insert(Rc::as_ptr(inits) as usize) {
            var_inits_bytes += RC_HEADER + size_of::<Vec<crate::interp::VarInit>>()
                + inits.capacity() * size_of::<crate::interp::VarInit>();
        }
    }
    let vm_tables_bytes = var_inits_bytes
        + map_bytes(&vm.compiled_procs)
        + map_bytes(&vm.proc_ids)
        + map_bytes(&vm.proc_dispatch)
        + vm.proc_entries.capacity() * size_of::<crate::interp::CompiledProcEntry>()
        + map_bytes(&vm.appearance_cache)
        + map_bytes(&vm.appearance_json_cache)
        + map_bytes(&vm.appearance_json_inherited_cache)
        + map_bytes(&vm.atom_app_cache)
        + map_bytes(&vm.contents_lists)
        + map_bytes(&vm.vis_contents_lists)
        + map_bytes(&vm.vis_locs_lists)
        + map_bytes(&vm.vis_image_holders)
        + map_bytes(&vm.areas)
        + map_bytes(&vm.tags)
        + map_bytes(vm.list_refs.borrow().lists())
        + map_bytes(vm.list_refs.borrow().numbers())
        + map_bytes(&vm.str_cache)
        + map_bytes(&vm.tpl_cache)
        + vm.world_by_kind.iter().map(|c| c.approx_bytes()).sum::<usize>();
    let ext_bytes = map_bytes(&vm.ext.icons)
        + map_bytes(&vm.ext.cached_icon_files.borrow())
        + map_bytes(&vm.ext.icon_file_refs)
        + map_bytes(&vm.ext.regexes)
        + map_bytes(&vm.ext.generators)
        + map_bytes(&vm.ext.bound_locs)
        + map_bytes(&vm.ext.animations)
        + map_bytes(&vm.ext.chains);
    eprintln!(
        "[heap-extra] caches_mib={:.2} vm_tables_mib={:.2} ext_mib={:.2} own_vars_slack_mib={:.2} lazy_empty_in_own={} cprocs={} tree_types={} contents_hist={}/{}/{}/{}/{}",
        mib(caches_bytes), mib(vm_tables_bytes), mib(ext_bytes), mib(own_vars_slack_bytes),
        lazy_empty_in_own, census.compiled.len(), vm.total_type_count(),
        contents_hist[0], contents_hist[1], contents_hist[2], contents_hist[3], contents_hist[4],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::{ObjContents, Sym};
    use crate::value::ObjId;

    #[test]
    fn census_counts_shared_defaults_lists_and_text_once() {
        let text = Text::plain("shared census text");
        let Value::List(child) = Value::list(vec![Value::Text(text.clone())]) else {
            unreachable!()
        };
        let Value::List(parent) = Value::list(vec![Value::List(child.clone())]) else {
            unreachable!()
        };
        parent
            .borrow_mut()
            .assoc
            .insert(Value::Text(text.clone()).key(), Value::List(child.clone()));
        let assoc_bytes = parent.borrow().assoc.approx_heap_bytes();
        let Value::List(copy) = Value::list(vec![]) else {
            unreachable!()
        };
        copy.borrow_mut().assoc = parent.borrow().assoc.clone();
        child.borrow_mut().items.push(Value::List(parent.clone()));
        let defaults = Rc::new(TypeDefaults::from_pairs(vec![(
            Sym(0),
            Value::List(parent),
        )], &mut HashMap::default()));

        let mut census = Census::default();
        census.defaults(&defaults);
        census.defaults(&defaults.clone());
        census.value(&Value::List(copy));
        census.value(&Value::Text(text));
        census.drain();

        child.borrow_mut().items.clear();
        assert_eq!(census.defaults.len(), 1);
        assert_eq!(census.lists.len(), 3);
        assert_eq!(census.list_items, 3);
        assert_eq!(census.assoc_tables.len(), 1);
        assert_eq!(census.assoc_entries, 1);
        assert_eq!(census.assoc_bytes, assoc_bytes);
        assert_eq!(census.text.nodes, 1);
        assert_eq!(census.text.strings, 1);
    }

    #[test]
    fn census_counts_detached_association_storage_and_key_text() {
        let mut single = DmList::default();
        single
            .assoc
            .insert(Value::str("association key only").key(), Value::Null);
        let mut small = DmList::default();
        small.assoc = single.assoc.clone();
        small.assoc.insert(Value::Num(0.0).key(), Value::Null);
        let mut table = DmList::default();
        table.assoc = small.assoc.clone();
        for n in 1..=8 {
            table.assoc.insert(Value::Num(n as f32).key(), Value::Null);
        }

        let mut census = Census::default();
        for list in [&single, &small, &table] {
            census.list(list);
        }
        assert_eq!(census.assoc_tables.len(), 3);
        assert_eq!(census.assoc_entries, 13);
        assert_eq!(
            census.assoc_bytes,
            [&single, &small, &table]
                .iter()
                .map(|list| list.assoc.approx_heap_bytes())
                .sum::<usize>()
        );
        assert_eq!(census.text.nodes, 1);
        assert_eq!(census.text.strings, 1);
    }

    #[test]
    fn iterating_split_values_preserves_their_storage() {
        let ctx = Box::leak(Box::new(dm::Context::default()));
        let tree = Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins()));
        let mut vm = Vm::new(ctx, tree, ".".into(), HashMap::default());
        let ty = tree.find("/datum").unwrap().index();
        let first = vm.instantiate(ty).unwrap();
        let second = vm.instantiate(ty).unwrap();
        let field = vm.syms.intern("census_test_field");
        for id in [first, second] {
            vm.obj_mut(id).unwrap().vars.insert_sym(field, Value::Num(1.0));
        }

        let first_vars = &vm.obj(first).unwrap().vars.own;
        let second_vars = &vm.obj(second).unwrap().vars.own;
        let mut census = Census::default();
        assert_eq!(first_vars.approx_heap_bytes(), size_of::<Value>());
        assert_eq!(second_vars.approx_heap_bytes(), size_of::<Value>());
        assert!(census.var_layout_bytes(first_vars.layout()) > 0);
        assert_eq!(census.var_layout_bytes(second_vars.layout()), 0);

        assert_eq!(first_vars.iter().len(), 1);
        assert_eq!(first_vars.approx_heap_bytes(), size_of::<Value>());
        vm.obj_mut(first)
            .unwrap()
            .vars
            .insert_sym(field, Value::Num(2.0));
        assert_eq!(
            vm.obj(first).unwrap().vars.own.approx_heap_bytes(),
            size_of::<Value>()
        );
    }

    #[test]
    fn census_charges_contents_only_after_inline_storage_spills() {
        let mut contents = ObjContents::default();
        for id in 1..=2 {
            contents.push(ObjId(id));
            assert_eq!(contents.approx_bytes(), 0);
        }
        contents.push(ObjId(3));
        assert!(contents.approx_bytes() > 3 * size_of::<ObjId>());
    }

    #[test]
    fn census_reports_decoded_icon_cache_and_live_icon_pixels() {
        crate::icons::reset_round();
        let root = tempfile::tempdir().unwrap();
        let icon_path = root.path().join("census_icon.dmi");
        crate::gags::write_test_icon(&icon_path);
        let path_str = icon_path.to_string_lossy().replace('\\', "/");

        // Populate thread-local decoded icon cache with one miss and one strong hit.
        let loaded = crate::icons::load(&path_str).unwrap();
        let loaded_again = crate::icons::load(&path_str).unwrap();
        assert!(Rc::ptr_eq(&loaded, &loaded_again));

        let ctx = Box::leak(Box::new(dm::Context::default()));
        let tree = Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins()));
        let mut vm = Vm::new(ctx, tree, root.path().into(), HashMap::default());
        let icon_ty = tree.find("/icon").unwrap().index();
        let icon_id = vm.instantiate(icon_ty).unwrap();
        vm.icon_init(icon_id, &[Value::str(&path_str)]).unwrap();
        // Force materialization into IconSrc::Data so live `/icon` pixel bytes are counted.
        vm.icon_method(
            icon_id,
            "DrawBox",
            &[
                Value::str("#ff0000"),
                Value::Num(1.0),
                Value::Num(1.0),
                Value::Num(1.0),
                Value::Num(1.0),
            ],
        )
        .unwrap();

        let icons = icon_memory_census(&vm);
        assert_eq!(icons.live_icon_objects, 1);
        assert!(icons.live_icon_pixel_bytes > 0);
        assert!(icons.decoded_icon_cache_bytes > 0);
        assert!(icons.decoded_icon_cache_limit_bytes >= icons.decoded_icon_cache_bytes);
        assert_eq!(icons.decoded_icon_cache_entries, 1);
        assert_eq!(icons.decoded_icon_cache_weak_entries, 0);
        assert_eq!(icons.decoded_icon_cache_weak_live, 0);
        assert!(icons.decoded_icon_cache_hits >= 1);
        assert_eq!(icons.decoded_icon_cache_weak_hits, 0);
        assert!(icons.decoded_icon_cache_misses >= 1);
        assert_eq!(icons.decoded_icon_cache_evictions, 0);

        let line = format_icon_census_line(&icons);
        for key in [
            "[heap-icons]",
            "live_icon_objects=1",
            "live_icon_pixel_bytes=",
            "decoded_icon_cache_bytes=",
            "decoded_icon_cache_limit_bytes=",
            "decoded_icon_cache_entries=1",
            "decoded_icon_cache_weak_live=0",
            "decoded_icon_cache_hits=",
            "decoded_icon_cache_weak_hits=0",
            "decoded_icon_cache_evictions=0",
        ] {
            assert!(line.contains(key), "missing {key} in {line}");
        }

        drop(loaded_again);
        drop(loaded);
        crate::icons::reset_round();
    }
}
