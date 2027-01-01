use std::borrow::Cow;
use std::rc::Rc;
use dm::ast::{AssignOp, Expression};
use crate::fast::HashSet;
use crate::interp::*;
use crate::value::*;
use super::encoding::{byond_url_decode, byond_url_encode, url_decode};
use super::util::{arg, num};

pub(super) fn params_list(text: &str) -> Value {
    let mut list = DmList::default();
    for pair in text.split_terminator(['&', ';']) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode_param_text(k);
        let value = decode_param_text(v);
        let kkey = key.key();
        if let Some(existing) = list.assoc.get(&kkey) {
            if let Value::List(values) = existing {
                values.borrow_mut().items.push(value);
            } else {
                let first = existing.clone();
                list.assoc.insert(kkey, Value::list(vec![first, value]));
            }
        } else {
            list.items.push(key);
            list.assoc.insert(kkey, value);
        }
    }
    Value::List(crate::value::ListCell::new_rc(list))
}

fn decode_param_text(text: &str) -> Value {
    if text.contains(['%', '+']) {
        Value::Text(byond_url_decode(text))
    } else {
        Value::str(text)
    }
}

fn decode_param(text: &str) -> Cow<'_, str> {
    if text.contains(['%', '+']) { Cow::Owned(url_decode(text)) } else { Cow::Borrowed(text) }
}

fn push_param(out: &mut String, text: &str) {
    let clean = crate::text::strip_markers(text);
    if clean.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
        out.push_str(&clean);
    } else {
        out.push_str(&byond_url_encode(&clean, false));
    }
}

fn find_range(args: &[Value], len: usize) -> RtResult<Option<(usize, usize)>> {
    let start = num(args, 1, 1.0) as i64;
    let end = num(args, 2, 0.0) as i64;
    if end < 0 || end > len as i64 + 1 {
        return err("list index out of bounds");
    }
    let start_index = start.max(1) as usize - 1;
    let end_index = if end == 0 { len } else { end as usize - 1 };
    Ok((start >= 0 && start_index < end_index).then_some((start_index, end_index)))
}

impl Vm {
    fn join_list_range(&self, items: &[Value], args: &[Value]) -> Value {
        let len = items.len() as i64;
        let offset = |i: usize, default| {
            let pos = match args.get(i) {
                Some(Value::Num(pos)) => *pos,
                _ => default,
            } as i64;
            let pos = if pos <= 0 { len + pos + 1 } else { pos };
            (pos - 1).clamp(0, len) as usize
        };
        let range = offset(1, 1.0)..offset(2, 0.0);
        // BYOND ignores non-text glue arguments in List.Join() (uses "").
        let glue = match args.first() {
            Some(Value::Text(t)) => t.as_str(),
            _ => "",
        };
        self.join_flat_list(items.get(range).unwrap_or_default(), glue)
    }

    fn join_flat_list<'a>(&self, items: impl IntoIterator<Item = &'a Value>, glue: &str) -> Value {
        let mut out = String::new();
        for (i, item) in items.into_iter().enumerate() {
            if i != 0 {
                out.push_str(glue);
            }
            match item {
                Value::Text(text) => out.push_str(text.as_str()),
                value => out.push_str(self.to_text(value).as_str()),
            }
        }
        Value::str(&out)
    }

    fn plain_list_cut_range(&mut self, l: &ListRef, start: usize, end: usize) {
        if start >= end {
            return;
        }
        let mode = self.gc_list_mode(l);
        let tracked = mode != crate::gc::GcListMode::None;
        let mut released = Vec::new();
        {
            let mut list = l.borrow_mut();
            let (items, assoc) = list.entries_mut();
            let has_assoc = !assoc.is_empty();
            for item in items.drain(start..end) {
                if has_assoc {
                    if let Some(association) = assoc.remove_value(&item) {
                        if tracked && association.is_gc() {
                            released.push(association);
                        }
                    }
                }
                if tracked && item.is_gc() {
                    released.push(item);
                }
            }
        }
        for old in released {
            self.gc_release_in_mode(mode, &old);
        }
    }

    fn plain_list_cut(&mut self, l: &ListRef, args: &[Value]) -> RtResult<Value> {
        let len = l.borrow().items.len();
        let (sf, ef) = (num(args, 0, 1.0), num(args, 1, 0.0));
        let (s0, e0) = (sf as i64, ef as i64);
        if !sf.is_finite() || !ef.is_finite() || s0 < 0 || e0 < 0 || s0 > len as i64 + 1 || e0 > len as i64 + 1 {
            return err("list index out of bounds");
        }
        let start = (sf.max(1.0) as usize - 1).min(len);
        let end = match e0 {
            e if e <= 0 => len,
            e => (e as usize - 1).min(len),
        };
        self.plain_list_cut_range(l, start, end.max(start));
        Ok(Value::bool(true))
    }

    fn plain_list_insert_at(&mut self, l: &ListRef, at: usize, values: &[Value]) -> usize {
        if values.is_empty() {
            return at;
        }
        if values.iter().all(|v| !matches!(v, Value::List(_))) {
            let mode = self.gc_list_mode(l);
            if mode != crate::gc::GcListMode::None {
                for v in values {
                    if v.is_gc() {
                        self.gc_retain_in_mode(l, mode, v);
                    }
                }
            }
            l.borrow_mut().items.insert_many(at, values.iter().cloned());
            return at + values.len();
        }
        // BYOND reserves one slot per argument first. A self-insert sees
        // those slots and any earlier arguments when it copies the list.
        l.borrow_mut().items.insert_many(at, std::iter::repeat_n(Value::Null, values.len()));
        let mut pos = at;
        for value in values {
            match value {
                Value::List(other) => {
                    let resolved = self.resolve_args_list(other);
                    let src = resolved.as_ref().unwrap_or(other);
                    self.prune_alist_dead_refs(src);
                    let items = self.list_items_vec(src);
                    for item in &items {
                        self.gc_list_retain_item(l, item);
                    }
                    let count = items.len();
                    let mut list = l.borrow_mut();
                    list.items.remove(pos);
                    list.items.insert_many(pos, items);
                    pos += count;
                }
                _ => {
                    self.gc_list_retain_item(l, value);
                    l.borrow_mut().items[pos] = value.clone();
                    pos += 1;
                }
            }
        }
        pos
    }

    fn remove_all_from_list(&mut self, l: &ListRef, args: &[Value]) -> usize {
        let mode = self.gc_list_mode(l);
        let tracked = mode != crate::gc::GcListMode::None;
        let mut removed = 0usize;
        let mut released = Vec::new();
        for a in args {
            match a {
                Value::List(o) if Rc::ptr_eq(l, o) => {
                    let mut lm = l.borrow_mut();
                    let (items, assoc) = lm.entries_mut();
                    removed += items.len();
                    if tracked {
                        for item in items.drain(..) {
                            if item.is_gc() {
                                released.push(item);
                            }
                        }
                        for val in assoc.values() {
                            if val.is_gc() {
                                released.push(val.clone());
                            }
                        }
                        assoc.clear();
                    } else {
                        items.clear();
                        assoc.clear();
                    }
                }
                Value::List(o) => {
                    let resolved = self.resolve_args_list(o);
                    let src = resolved.as_ref().unwrap_or(o);
                    self.prune_alist_dead_refs(src);
                    let snapshot;
                    let targets: &[Value] = if src.borrow().contents_of().is_some() {
                        snapshot = self.list_items_vec(src);
                        &snapshot
                    } else {
                        snapshot = Vec::new();
                        &snapshot
                    };
                    let ob = (src.borrow().contents_of().is_none()).then(|| src.borrow());
                    let targets: &[Value] = match &ob {
                        Some(b) => &b.items,
                        None => targets,
                    };
                    if targets.is_empty() {
                        continue;
                    }
                    let mut lm = l.borrow_mut();
                    let (items, assoc) = lm.entries_mut();
                    let before = items.len();
                    let has_assoc = !assoc.is_empty();
                    if targets.len() > 8 && items.len() > 8 {
                        let key_set: HashSet<Key> = targets.iter().map(Value::key).collect();
                        items.retain(|item| {
                            let keep = !key_set.contains(&item.key());
                            if !keep {
                                if has_assoc {
                                    if let Some(association) = assoc.remove_value(item) {
                                        if tracked && association.is_gc() {
                                            released.push(association);
                                        }
                                    }
                                }
                                if tracked && item.is_gc() {
                                    released.push(item.clone());
                                }
                            }
                            keep
                        });
                    } else {
                        items.retain(|item| {
                            let keep = !targets.iter().any(|t| item.list_eq(t));
                            if !keep {
                                if has_assoc {
                                    if let Some(association) = assoc.remove_value(item) {
                                        if tracked && association.is_gc() {
                                            released.push(association);
                                        }
                                    }
                                }
                                if tracked && item.is_gc() {
                                    released.push(item.clone());
                                }
                            }
                            keep
                        });
                    }
                    removed += before - items.len();
                }
                target => {
                    let mut lm = l.borrow_mut();
                    let (items, assoc) = lm.entries_mut();
                    let before = items.len();
                    let has_assoc = !assoc.is_empty();
                    items.retain(|item| {
                        let keep = !item.list_eq(target);
                        if !keep {
                            if has_assoc {
                                if let Some(association) = assoc.remove_value(item) {
                                    if tracked && association.is_gc() {
                                        released.push(association);
                                    }
                                }
                            }
                            if tracked && item.is_gc() {
                                released.push(item.clone());
                            }
                        }
                        keep
                    });
                    removed += before - items.len();
                }
            }
        }
        for old in released {
            self.gc_release_in_mode(mode, &old);
        }
        removed
    }

    #[inline(never)]
    fn plain_list_copy_slice(&self, lb: &DmList, args: &[Value]) -> RtResult<Value> {
        let len = lb.items.len();
        let (sf, ef) = (num(args, 0, 1.0), num(args, 1, 0.0));
        let (s0, e0) = (sf as i64, ef as i64);
        if !sf.is_finite() || !ef.is_finite() || s0 < 0 || e0 < 0 || s0 > len as i64 + 1 || e0 > len as i64 + 1 {
            return err("list index out of bounds");
        }
        let start = (sf.max(1.0) as usize - 1).min(len);
        let end = match e0 {
            e if e <= 0 => len,
            e => (e as usize - 1).min(len),
        };
        let end = end.max(start);
        if start == 0 && end == len {
            return Ok(Value::List(ListCell::new_rc(lb.copy())));
        }
        let mut c = DmList::default();
        c.items.extend(lb.items[start..end].iter().cloned());
        if !lb.assoc.is_empty() {
            let (items, associations) = c.entries_mut();
            for item in items.iter() {
                if let Some(v) = lb.assoc.get_value(item) {
                    associations.insert(item.key(), v.clone());
                }
            }
        }
        Ok(Value::List(ListCell::new_rc(c)))
    }

    /// Zero-allocation positional list method dispatch for VM IC and AST callers.
    pub(crate) fn call_list_method_pos(&mut self, l: &ListRef, sym: Sym, args: &[Value]) -> RtResult<Value> {
        if sym == sym::ADD && args.len() == 1 && !matches!(args[0], Value::List(_)) && !args[0].is_gc() {
            if l.borrow_mut().try_push_plain(args[0].clone()).is_ok() {
                return Ok(Value::Null);
            }
        }
        if l.borrow().is_plain() {
            return match sym {
                sym::ADD => {
                    if args.len() == 1 && !matches!(args[0], Value::List(_)) {
                        let a = &args[0];
                        if a.is_gc() {
                            self.gc_list_retain_item(l, a);
                        }
                        l.borrow_mut().items.push(a.clone());
                        return Ok(Value::Null);
                    }
                    let mode = self.gc_list_mode(l);
                    for a in args {
                        match a {
                            Value::List(o) => {
                                let resolved = self.resolve_args_list(o);
                                if let Some(src) = resolved {
                                    self.prune_alist_dead_refs(&src);
                                    self.gc_list_add_all(l, &Value::List(src));
                                } else {
                                    self.prune_alist_dead_refs(o);
                                    self.gc_list_add_all(l, a);
                                }
                            }
                            _ => {
                                if a.is_gc() {
                                    self.gc_retain_in_mode(l, mode, a);
                                }
                                l.borrow_mut().items.push(a.clone());
                            }
                        }
                    }
                    Ok(Value::Null)
                }
                sym::FIND => {
                    let lb = l.borrow();
                    let target = args.first().unwrap_or(&Value::Null);
                    if args.len() <= 1 {
                        return Ok(Value::Num(lb.find(target) as f32));
                    }
                    let len = lb.items.len();
                    let Some((start, end)) = find_range(args, len)? else {
                        return Ok(Value::Num(0.0));
                    };
                    if start == 0 && end == len {
                        Ok(Value::Num(lb.find(target) as f32))
                    } else {
                        let at = lb.items[start..end].iter().position(|item| item.dm_eq(target));
                        Ok(Value::Num(at.map_or(0, |i| start + i + 1) as f32))
                    }
                }
                sym::COPY => {
                    let lb = l.borrow();
                    if args.is_empty() {
                        return Ok(Value::List(ListCell::new_rc(lb.copy())));
                    }
                    self.plain_list_copy_slice(&lb, args)
                }
                sym::CUT => self.plain_list_cut(l, args),
                sym::REMOVE => {
                    let mode = self.gc_list_mode(l);
                    let tracked = mode != crate::gc::GcListMode::None;
                    if args.len() == 1 && !matches!(args[0], Value::List(_)) {
                        if !tracked {
                            return Ok(Value::bool(l.borrow_mut().remove_one(&args[0])));
                        }
                        let mut released = Vec::new();
                        let any = l.borrow_mut().remove_one_collecting(&args[0], Some(&mut released));
                        for old in released {
                            self.gc_release_in_mode(mode, &old);
                        }
                        return Ok(Value::bool(any));
                    }
                    let mut any = false;
                    let mut released = Vec::new();
                    for a in args {
                        let rel = tracked.then_some(&mut released);
                        any |= match a {
                            Value::List(o) if Rc::ptr_eq(l, o) => {
                                let items = o.borrow().items.to_vec();
                                l.borrow_mut().remove_all_slice(&items, rel)
                            }
                            Value::List(o) => {
                                let resolved = self.resolve_args_list(o);
                                let src = resolved.as_ref().unwrap_or(o);
                                self.prune_alist_dead_refs(src);
                                if src.borrow().contents_of().is_some() {
                                    let items = self.list_items_vec(src);
                                    l.borrow_mut().remove_all_slice(&items, rel)
                                } else {
                                    l.borrow_mut().remove_all_slice(&src.borrow().items, rel)
                                }
                            }
                            v => l.borrow_mut().remove_one_collecting(v, rel),
                        };
                    }
                    for old in released {
                        self.gc_release_in_mode(mode, &old);
                    }
                    Ok(Value::bool(any))
                }
                sym::REMOVE_ALL => Ok(Value::Num(self.remove_all_from_list(l, args) as f32)),
                sym::INSERT => {
                    let len = l.borrow().items.len();
                    let index = num(args, 0, 1.0) as i64;
                    if index > len as i64 + 1 {
                        return err("list index out of bounds");
                    }
                    let at = if index <= 0 { len } else { index as usize - 1 };
                    let pos = self.plain_list_insert_at(l, at, args.get(1..).unwrap_or(&[]));
                    Ok(Value::Num((pos + 1) as f32))
                }
                sym::JOIN => {
                    let lb = l.borrow();
                    Ok(self.join_list_range(&lb.items, args))
                }
                sym::SWAP => {
                    let (i, j) = (num(args, 0, 1.0) as usize, num(args, 1, 1.0) as usize);
                    let mut lm = l.borrow_mut();
                    if i == 0 || j == 0 || i > lm.items.len() || j > lm.items.len() {
                        return err("list index out of bounds");
                    }
                    lm.items.swap(i - 1, j - 1);
                    Ok(Value::Null)
                }
                sym::SPLICE => {
                    if args.len() <= 2 {
                        self.plain_list_cut(l, args)?;
                    } else {
                        let after_last = l.borrow().items.len() as i64 + 1;
                        let bound = |n: i64| {
                            let n = if n <= 0 { after_last + n } else { n };
                            n.clamp(1, after_last)
                        };
                        let start = match args[0] {
                            Value::Num(n) => bound(n as i64),
                            _ => 1,
                        };
                        let end = bound(num(args, 1, 0.0) as i64);
                        let (start, end) = (start.min(end), start.max(end));
                        self.plain_list_cut_range(l, (start - 1) as usize, (end - 1) as usize);
                        self.plain_list_insert_at(l, (start - 1) as usize, &args[2..]);
                    }
                    Ok(Value::Null)
                }
                _ => err(format!("undefined list proc {}()", self.sym_str(sym))),
            };
        }
        self.call_list_method_special(l, sym, args)
    }

    pub fn call_value_method(&mut self, val: Value, name: &str, args: Vec<Value>) -> RtResult<Value> {
        // global.f(): the global proc f.
        if matches!(val, Value::Global) {
            let mut f = Frame::new(Value::Null, Value::Null);
            return self.call_global_pub(&mut f, name, args.into_iter().map(|v| (None, v)).collect());
        }
        let Value::List(l) = &val else { return err(format!("cannot call {}.{name}()", val.type_name())) };
        let sym = match name {
            "Add" => sym::ADD,
            "Find" => sym::FIND,
            "Copy" => sym::COPY,
            "Cut" => sym::CUT,
            "Remove" => sym::REMOVE,
            "RemoveAll" => sym::REMOVE_ALL,
            "Insert" => sym::INSERT,
            "Join" => sym::JOIN,
            "Swap" => sym::SWAP,
            "Splice" => sym::SPLICE,
            _ => return err(format!("undefined list proc {name}()")),
        };
        self.call_list_method_pos(l, sym, &args)
    }

    fn call_list_method_special(&mut self, l: &ListRef, sym: Sym, args: &[Value]) -> RtResult<Value> {
        let name = match sym {
            sym::ADD => "Add",
            sym::FIND => "Find",
            sym::COPY => "Copy",
            sym::CUT => "Cut",
            sym::REMOVE => "Remove",
            sym::REMOVE_ALL => "RemoveAll",
            sym::INSERT => "Insert",
            sym::JOIN => "Join",
            sym::SWAP => "Swap",
            sym::SPLICE => "Splice",
            _ => return err(format!("undefined list proc {}()", self.sym_str(sym))),
        };
        let backing = self.resolve_args_list(l);
        let l = backing.as_ref().unwrap_or(l);
        self.prune_alist_dead_refs(l);
        if l.borrow().args_of().is_some() || l.borrow().is_vars_proxy() {
            // BYOND exposes args and vars proxies as fixed-size special lists.
            // Copy/Find/Join read the live view; structural edits report these errors.
            if let Some(message) = match name {
                "Add" | "Insert" => Some("cannot append to list"),
                "Remove" | "RemoveAll" => Some("cannot remove from list"),
                "Cut" => Some("special list may not be cut"),
                "Splice" if args.len() <= 2 => Some("special list may not be cut"),
                "Splice" => Some("special list may not be spliced"),
                "Swap" => Some("swap not allowed for this list"),
                _ => None,
            } {
                return err(message);
            }
        }
        if l.borrow().alist {
            let some_items = || {
                let (start, end) = (num(args, 0, 1.0), num(args, 1, 0.0));
                if !start.is_finite() || !end.is_finite() {
                    return true;
                }
                let (s, e) = (start as i64, end as i64);
                !(0..=1).contains(&s) || e != 0
            };
            if let Some(message) = match name {
                "Insert" if args.len() < 2 => Some("not enough arguments"),
                "Insert" => Some("insert not allowed for this list"),
                "Swap" => Some("swap not allowed for this list"),
                "Splice" if args.len() > 2 => Some("special list may not be spliced"),
                // An alist is only copied or cut as a whole.
                "Copy" | "Cut" | "Splice" if some_items() => Some("list index out of bounds"),
                _ => None,
            } {
                return err(message);
            }
        }
        if name == "Splice" {
            let list = l.borrow();
            if list.filters_of().is_some() || list.is_vars_proxy() {
                return err(if args.len() <= 2 { "special list may not be cut" } else { "special list may not be spliced" });
            }
        }
        let args: Vec<Value> = if matches!(name, "Add" | "Remove" | "Insert") {
            args.iter().map(|value| match value {
                Value::List(list) => Value::List(self.resolve_args_list(list).unwrap_or_else(|| list.clone())),
                other => other.clone(),
            }).collect()
        } else {
            args.to_vec()
        };
        if name == "Add" && l.borrow().client_list().is_some() {
            for arg in &args {
                self.append_client_display_list(l, arg)?;
            }
            return Ok(Value::Null);
        }
        let mut args: Vec<Value> = if matches!(name, "Insert" | "Splice") {
            args
        } else {
            args.iter().map(|a| DmList::detach(l, a)).collect()
        };
        let val = Value::List(l.clone());
        let savedir = l.borrow().savedir_of();
        if let Some(sf) = savedir.filter(|_| matches!(name, "Add" | "Remove")) {
            let op = if name == "Add" { AssignOp::AddAssign } else { AssignOp::SubAssign };
            let changed = self.savefile_dir_edit(l, sf, op, &args)?;
            return Ok(if name == "Add" { Value::Null } else { Value::bool(changed) });
        }
        if l.borrow().vis_contents_of().is_some() || l.borrow().vis_locs_of().is_some() {
            match name {
                "Add" => {
                    for a in &args {
                        self.vis_add_all(l, a);
                    }
                    return Ok(Value::Null);
                }
                "Remove" => {
                    let mut any = false;
                    for a in &args {
                        let items: Vec<Value> = match a {
                            Value::List(o) => self.list_items_vec(o),
                            v => vec![v.clone()],
                        };
                        for it in &items {
                            if self.vis_remove_value(l, it) {
                                any = true;
                            }
                        }
                    }
                    return Ok(Value::bool(any));
                }
                "RemoveAll" => {
                    let mut removed = 0;
                    for a in &args {
                        match a {
                            Value::List(o) => {
                                for it in self.list_items_vec(o) {
                                    if self.vis_remove_value(l, &it) {
                                        removed += 1;
                                    }
                                }
                            }
                            v => {
                                if self.vis_remove_value(l, v) {
                                    removed += 1;
                                }
                            }
                        }
                    }
                    return Ok(Value::Num(removed as f32));
                }
                "Cut" => {
                    let len = l.borrow().items.len();
                    let (sf, ef) = (num(&args, 0, 1.0), num(&args, 1, 0.0));
                    let (s0, e0) = (sf as i64, ef as i64);
                    if !sf.is_finite() || !ef.is_finite() || s0 < 0 || e0 < 0 || s0 > len as i64 + 1 || e0 > len as i64 + 1 {
                        return err("list index out of bounds");
                    }
                    let start = (num(&args, 0, 1.0).max(1.0) as usize - 1).min(len);
                    let end = match num(&args, 1, 0.0) as i64 {
                        e if e <= 0 => len,
                        e => (e as usize - 1).min(len),
                    };
                    self.vis_cut(l, start, end.max(start));
                    return Ok(Value::bool(true));
                }
                "Insert" => {
                    let len = l.borrow().items.len();
                    let index = num(&args, 0, 1.0) as i64;
                    let mut pos = if index == 0 { len } else { (index.max(1) as usize - 1).min(len) };
                    for value in args.iter().skip(1) {
                        self.vis_insert_value(l, value, &mut pos);
                    }
                    return Ok(Value::Num((pos + 1) as f32));
                }
                _ => {}
            }
        }
        // Contents lists: live lazy proxies over `owner`'s contents.
        let contents_owner = l.borrow().contents_of();
        if let Some(owner) = contents_owner {
            if owner == self.world {
                if let Some(message) = match name {
                    "Add" | "Insert" => Some("cannot append to list"),
                    "Remove" | "RemoveAll" => Some("cannot remove from list"),
                    "Cut" => Some("special list may not be cut"),
                    "Splice" if args.len() <= 2 => Some("special list may not be cut"),
                    "Splice" => Some("special list may not be spliced"),
                    "Swap" => Some("swap not allowed for this list"),
                    _ => None,
                } {
                    return err(message);
                }
            }
            return Ok(match name {
                "Add" => {
                    for a in &args {
                        let items: Vec<Value> = match a {
                            Value::List(o) => self.list_items_vec(o),
                            v => vec![v.clone()],
                        };
                        self.contents_add_all(owner, &items)?;
                    }
                    Value::Null
                }
                "Remove" => {
                    let mut any = false;
                    for a in &args {
                        let items: Vec<Value> = match a {
                            Value::List(o) => self.list_items_vec(o),
                            v => vec![v.clone()],
                        };
                        for it in &items {
                            if self.contents_remove(owner, it) {
                                any = true;
                            }
                        }
                    }
                    Value::bool(any)
                }
                "RemoveAll" => {
                    let mut removed = 0;
                    for a in &args {
                        match a {
                            Value::List(o) => {
                                for it in self.list_items_vec(o) {
                                    if self.contents_remove(owner, &it) {
                                        removed += 1;
                                    }
                                }
                            }
                            v => {
                                if self.contents_remove(owner, v) {
                                    removed += 1;
                                }
                            }
                        }
                    }
                    Value::Num(removed as f32)
                }
                "Find" => {
                    let len = self.atom_contents_len(owner);
                    let Some((start, end)) = find_range(&args, len)? else {
                        return Ok(Value::Num(0.0));
                    };
                    Value::Num(self.atom_contents_find(owner, &arg(&args, 0), start, Some(end)) as f32)
                }
                "Copy" | "Cut" => {
                    let len = self.atom_contents_len(owner);
                    let (sf, ef) = (num(&args, 0, 1.0), num(&args, 1, 0.0));
                    let (s0, e0) = (sf as i64, ef as i64);
                    if !sf.is_finite() || !ef.is_finite() || s0 < 0 || e0 < 0 || s0 > len as i64 + 1 || e0 > len as i64 + 1 {
                        return err("list index out of bounds");
                    }
                    let start = (num(&args, 0, 1.0).max(1.0) as usize - 1).min(len);
                    let end = match num(&args, 1, 0.0) as i64 {
                        e if e <= 0 => len,
                        e => (e as usize - 1).min(len),
                    };
                    let end = end.max(start);
                    if name == "Copy" {
                        let items: Vec<Value> = self
                            .atom_contents(owner)
                            .into_iter()
                            .skip(start)
                            .take(end - start)
                            .map(Value::Ref)
                            .collect();
                        Value::list(items)
                    } else {
                        self.contents_cut(owner, start, end);
                        Value::bool(true)
                    }
                }
                "Insert" => return err("cannot append to list"),
                "Splice" => {
                    let insert = args.len() > 2;
                    self.call_value_method(val.clone(), "Cut", args)?;
                    if insert {
                        return err("cannot append to list");
                    }
                    Value::Null
                }
                "Swap" => return err("swap not allowed for this list"),
                "Join" => {
                    let items = self.list_items_vec(l);
                    self.join_list_range(&items, &args)
                }
                _ => return err(format!("undefined list proc {name}()")),
            });
        }
        // Overlay lists: what is added or removed becomes an appearance, and
        // Insert() appends (BYOND keeps no positions there).
        let owner = l.borrow().appearances();
        let name = match (owner, name) {
            (Some(owner), "Add" | "Remove" | "Insert") => {
                let skip = usize::from(name == "Insert");
                let mut conv = Vec::new();
                for a in args.iter().skip(skip) {
                    conv.push(self.overlay_items(owner, a)?);
                }
                args = conv;
                if name == "Insert" { "Add" } else { name }
            }
            (Some(owner), "Cut" | "Swap") if self.obj(owner).is_some_and(|o| o.kind == Kind::Appearance) => {
                return err("Cannot modify an appearance");
            }
            _ => name,
        };
        if l.borrow().filters_of().is_some() {
            match name {
                "Add" | "Insert" => {
                    let insert = name == "Insert";
                    for arg in args.iter().skip(usize::from(insert)) {
                        self.append_filters(l, arg)?;
                    }
                    self.bump_appearance_rev_for_list(l);
                    return Ok(if insert { Value::Num(l.borrow().items.len() as f32) } else { Value::Null });
                }
                "Remove" => {
                    let removed = self.remove_filters_from(l, &Value::list(args), false) > 0;
                    self.bump_appearance_rev_for_list(l);
                    return Ok(Value::bool(removed));
                }
                "RemoveAll" => {
                    let removed = self.remove_filters_from(l, &Value::list(args), true);
                    self.bump_appearance_rev_for_list(l);
                    return Ok(Value::Num(removed as f32));
                }
                "Find" => return err("operation not supported by this list"),
                "Cut" => return err("special list may not be cut"),
                _ => {}
            }
        }
        if l.borrow().verbs_of().is_some() {
            match name {
                "Add" => {
                    for a in &args {
                        self.verb_list_add_unique(l, a)?;
                    }
                    return Ok(Value::Null);
                }
                "Insert" => {
                    if args.len() < 2 {
                        return err("not enough arguments");
                    }
                    let index = num(&args, 0, 0.0) as i64;
                    let len = self.verb_list_insert_unique(l, 0, &args[1..])?;
                    return Ok(Value::Num(if index <= 0 { 0.0 } else { len as f32 }));
                }
                "Remove" => {
                    let mut any = false;
                    for a in &args {
                        if self.verb_list_remove_all(l, a) {
                            any = true;
                        }
                    }
                    return Ok(Value::bool(any));
                }
                "Swap" => return err("swap not allowed for this list"),
                _ => {}
            }
        }
        let result = match name {
            "Add" => {
                for a in &args {
                    self.gc_list_add_all(l, a);
                }
                Value::Null
            }
            "Remove" => {
                // Remove(list) removes each of its items.
                let mode = self.gc_list_mode(l);
                let tracked = mode != crate::gc::GcListMode::None;
                let mut any = false;
                let mut released = Vec::new();
                for a in &args {
                    let rel = tracked.then_some(&mut released);
                    any |= match a {
                        Value::List(o) if Rc::ptr_eq(l, o) => {
                            let items = o.borrow().items.to_vec();
                            l.borrow_mut().remove_all_slice(&items, rel)
                        }
                        Value::List(o) if o.borrow().contents_of().is_some() => {
                            let items = self.list_items_vec(o);
                            l.borrow_mut().remove_all_slice(&items, rel)
                        }
                        Value::List(o) => l.borrow_mut().remove_all_slice(&o.borrow().items, rel),
                        v => l.borrow_mut().remove_one_collecting(v, rel),
                    };
                }
                for old in released {
                    self.gc_release_in_mode(mode, &old);
                }
                Value::bool(any)
            }
            // Find(elem, start = 1, end = 0): the first index in [start, end); 0 ends at the list's end.
            "Find" => {
                let l = l.borrow();
                let target = args.first().unwrap_or(&Value::Null);
                if l.alist {
                    Value::bool(l.contains(target))
                } else {
                    let len = l.items.len();
                    let Some((start, end)) = find_range(&args, len)? else {
                        return Ok(Value::Num(0.0));
                    };
                    if start == 0 && end == len {
                        Value::Num(l.find(target) as f32)
                    } else {
                        let at = l.items[start..end].iter().position(|item| item.dm_eq(target));
                        Value::Num(at.map_or(0, |i| start + i + 1) as f32)
                    }
                }
            }
            "RemoveAll" => Value::Num(self.remove_all_from_list(l, &args) as f32),
            "Copy" | "Cut" => {
                let len = l.borrow().items.len();
                // Non-finite, negative, and > len + 1 bounds are errors in BYOND.
                let (sf, ef) = (num(&args, 0, 1.0), num(&args, 1, 0.0));
                let (s0, e0) = (sf as i64, ef as i64);
                if !sf.is_finite() || !ef.is_finite() || s0 < 0 || e0 < 0 || s0 > len as i64 + 1 || e0 > len as i64 + 1 {
                    return err("list index out of bounds");
                }
                let start = (num(&args, 0, 1.0).max(1.0) as usize - 1).min(len);
                let end = match num(&args, 1, 0.0) as i64 {
                    e if e <= 0 => len,
                    e => (e as usize - 1).min(len),
                };
                let end = end.max(start);
                if name == "Copy" {
                    let (items, live_vars, has_assoc, is_alist, src_epoch) = {
                        let lb = l.borrow();
                        let src_items = if lb.alist { lb.iter_order() } else { lb.items.to_vec() };
                        (
                            src_items[start..end].to_vec(),
                            lb.is_vars_proxy(),
                            !lb.assoc.is_empty(),
                            lb.alist,
                            lb.pruned_del_epoch,
                        )
                    };
                    let mut c = DmList::default();
                    let mut has_refs = false;
                    if is_alist {
                        c.items.reserve(items.len());
                        let lb = l.borrow();
                        for item in items {
                            if matches!(item, Value::Ref(_)) {
                                has_refs = true;
                            }
                            let v = if has_assoc {
                                lb.assoc.get_value(&item).cloned().unwrap_or(Value::Null)
                            } else {
                                Value::Null
                            };
                            c.assoc.insert(item.key(), v);
                            c.items.push(item);
                        }
                        c.init_alist(has_refs, src_epoch);
                    } else {
                        c.items = items.into();
                        if live_vars || has_assoc {
                            let (items, associations) = c.entries_mut();
                            for item in items.iter() {
                                if live_vars && matches!(item, Value::Text(_)) {
                                    let v = self.list_get(l, item)?;
                                    associations.insert(item.key(), v);
                                } else if has_assoc {
                                    if let Some(v) = l.borrow().assoc.get_value(item).cloned() {
                                        associations.insert(item.key(), v);
                                    }
                                }
                            }
                        }
                    }
                    let lr = crate::value::ListCell::new_rc(c);
                    if is_alist && has_refs {
                        let ref_keys: Vec<Value> = lr.borrow().items.iter().filter(|v| matches!(v, Value::Ref(_))).cloned().collect();
                        for k in &ref_keys {
                            self.register_alist_ref_key(&lr, k);
                        }
                    }
                    Value::List(lr)
                } else {
                    let mode = self.gc_list_mode(l);
                    let tracked = mode != crate::gc::GcListMode::None;
                    let mut released = Vec::new();
                    {
                        let mut list = l.borrow_mut();
                        let (items, assoc) = list.entries_mut();
                        let has_assoc = !assoc.is_empty();
                        for item in items.drain(start..end) {
                            // Cutting a key clears its association even when a
                            // duplicate key remains elsewhere in the list.
                            if has_assoc {
                                if let Some(association) = assoc.remove_value(&item) {
                                    if tracked && association.is_gc() {
                                        released.push(association);
                                    }
                                }
                            }
                            if tracked && item.is_gc() {
                                released.push(item);
                            }
                        }
                        list.clear_alist_if_empty(self.obj_del_epoch);
                    }
                    for old in released {
                        self.gc_release_in_mode(mode, &old);
                    }
                    Value::bool(true)
                }
            }
            "Insert" => {
                let len = l.borrow().items.len();
                let index = num(&args, 0, 1.0) as i64;
                if index > len as i64 + 1 {
                    return err("list index out of bounds");
                }
                let at = if index <= 0 { len } else { index as usize - 1 };
                // BYOND reserves one slot per argument first. A self-insert sees
                // those slots and any earlier arguments when it copies the list.
                let count = args.len().saturating_sub(1);
                l.borrow_mut().items.insert_many(at, std::iter::repeat_n(Value::Null, count));
                let mut pos = at;
                for value in args.iter().skip(1) {
                    match value {
                        Value::List(other) => {
                            let items = self.list_items_vec(other);
                            for item in &items {
                                self.gc_list_retain_item(l, item);
                            }
                            let count = items.len();
                            let mut list = l.borrow_mut();
                            list.items.remove(pos);
                            list.items.insert_many(pos, items);
                            pos += count;
                        }
                        _ => {
                            self.gc_list_retain_item(l, value);
                            l.borrow_mut().items[pos] = value.clone();
                            pos += 1;
                        }
                    }
                }
                Value::Num((pos + 1) as f32)
            }
            "Splice" => {
                if args.len() <= 2 {
                    // Without insertion arguments, BYOND uses Cut's checked bounds.
                    self.call_value_method(val.clone(), "Cut", args)?;
                } else {
                    let after_last = l.borrow().items.len() as i64 + 1;
                    let bound = |n: i64| {
                        let n = if n <= 0 { after_last + n } else { n };
                        n.clamp(1, after_last)
                    };
                    let start = match args[0] {
                        Value::Num(n) => bound(n as i64),
                        _ => 1,
                    };
                    let end = bound(num(&args, 1, 0.0) as i64);
                    let (start, end) = (start.min(end), start.max(end));
                    let start = Value::Num(start as f32);
                    self.call_value_method(val.clone(), "Cut", vec![start.clone(), Value::Num(end as f32)])?;
                    let mut insert = args;
                    insert.remove(0);
                    insert[0] = start;
                    self.call_value_method(val.clone(), "Insert", insert)?;
                }
                Value::Null
            }
            "Swap" => {
                let (i, j) = (num(&args, 0, 1.0) as usize, num(&args, 1, 1.0) as usize);
                let mut lm = l.borrow_mut();
                if i == 0 || j == 0 || i > lm.items.len() || j > lm.items.len() {
                    return err("list index out of bounds");
                }
                lm.items.swap(i - 1, j - 1);
                Value::Null
            }
            "Join" => {
                let lb = l.borrow();
                if lb.alist {
                    let ordered = lb.iter_order();
                    self.join_list_range(&ordered, &args)
                } else {
                    self.join_list_range(&lb.items, &args)
                }
            }
            _ => return err(format!("undefined list proc {name}()")),
        };
        if !matches!(name, "Find" | "Copy" | "Join") {
            self.bump_appearance_rev_for_list(l);
        }
        Ok(result)
    }

    pub fn locate(&mut self, f: &mut Frame, args: &'static [Expression], in_list: Option<&'static Expression>) -> RtResult<Value> {
        // `var/obj/item/x = locate() in L`: the type comes from the declaration.
        let implied = f.implied;
        let vals = self.eval_args(f, args)?;
        if vals.len() == 3 {
            let coord = |i: usize| vals[i].1.as_num().unwrap_or(0.0) as i32;
            let (x, y, z) = (coord(0), coord(1), coord(2));
            return Ok(self.grid.get(&(x, y, z)).map(|t| Value::Ref(*t)).unwrap_or(Value::Null));
        }
        let implied = implied.map(Value::Path);
        let first = vals.first().map(|(_, value)| value).or(implied.as_ref());
        // BYOND also accepts locate(type, container), in addition to the
        // documented locate(type) in container form. An explicit null is an
        // empty container, not the default world.
        let container = if let Some(e) = in_list {
            Some(self.eval(f, e)?)
        } else {
            vals.get(1).map(|(_, value)| value.clone())
        };
        let container = match container {
            Some(Value::List(list)) => Some(Value::List(self.resolve_args_list(&list).unwrap_or(list))),
            other => other,
        };
        if let Some(Value::Text(t)) = first {
            let t = t.as_str();
            // locate("[0x1f]"): resolve a \ref string.
            if let Some(val) = self.locate_ref(t) {
                return Ok(if self.locate_container_has(&container, &val) { val } else { Value::Null });
            }
            // locate("tag") or locate("[tag]"): the object with that tag.
            let tag = match t.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
                Some(inner) => decode_param(inner),
                None => Cow::Borrowed(t),
            };
            if let Some(&id) = self.tags.get(tag.as_ref()) {
                let live = self.obj(id).is_some_and(|o| matches!(o.vars.get_sym(sym::TAG), Some(Value::Text(x)) if x.as_str() == tag));
                return Ok(if live && self.locate_container_has(&container, &Value::Ref(id)) { Value::Ref(id) } else { Value::Null });
            }
            if let Some(list) = self.locate_tagged_list(tag.as_ref()) {
                let v = Value::List(list);
                return Ok(if self.locate_container_has(&container, &v) { v } else { Value::Null });
            }
            return Ok(Value::Null);
        }
        let world = container.is_none() || matches!(container, Some(Value::Ref(id)) if id == self.world);
        let t = match first {
            Some(Value::Path(t)) if world => return Ok(self.locate_world_type(*t)),
            Some(Value::Path(t)) => *t,
            // An instance supplies a prototype only in a container search.
            // An explicit world.contents list is also such a container.
            _ if world => return Ok(Value::Null),
            Some(Value::Ref(id)) => match self.obj(*id) {
                Some(obj) => obj.ty,
                None => return Ok(Value::Null),
            },
            Some(Value::List(l)) if l.borrow().filters_of().is_none() => self.list_type(l),
            Some(value @ Value::Num(_)) => {
                let found = matches!(&container, Some(Value::List(list)) if list.borrow().items.iter().any(|item| item.dm_eq(value)));
                return Ok(if found { value.clone() } else { Value::Null });
            }
            _ => return Ok(Value::Null),
        };
        // A type search does not mutate the container, so avoid cloning all
        // its contents (often a large area) just to find the first match.
        let found = match container {
            Some(Value::List(l)) => {
                if let Some(owner) = l.borrow().contents_of() {
                    self.locate_first_in_atom_contents(owner, t).map(Value::Ref)
                } else {
                    l.borrow().items.iter().find(|v| self.locate_matches_type(v, t)).cloned()
                }
            }
            Some(Value::Ref(id)) => self.locate_first_in_atom_contents(id, t).map(Value::Ref),
            _ => None,
        };
        Ok(found.unwrap_or(Value::Null))
    }

    fn locate_container_has(&self, container: &Option<Value>, val: &Value) -> bool {
        match container {
            None => true,
            Some(Value::Ref(world)) if *world == self.world => true,
            Some(Value::Ref(owner)) => matches!(val, Value::Ref(id) if self.in_contents(*id, *owner)),
            Some(Value::List(list)) => {
                if let Some(owner) = list.borrow().contents_of() {
                    if owner == self.world {
                        self.kind(val).is_some_and(|k| k.is_atom())
                    } else {
                        val.as_ref().is_some_and(|id| self.in_contents(id, owner))
                    }
                } else {
                    list.borrow().items.iter().any(|item| item.dm_eq(val))
                }
            }
            _ => false,
        }
    }

    // -----------------------------------------------------------------------
    // Output
    pub(crate) fn ext_params(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "params2list" => match a.first() {
                Some(Value::Text(text)) => params_list(text.as_str()),
                _ => Value::list(Vec::new()),
            },
            "list2params" => {
                let Value::List(l) = arg(a, 0) else { return Ok(Some(Value::str(""))) };
                let backing = self.resolve_args_list(&l);
                let l = backing.as_ref().unwrap_or(&l);
                self.prune_alist_dead_refs(l);
                let l = l.borrow();
                let ordered;
                let items: &[Value] = if l.alist {
                    ordered = l.iter_order();
                    &ordered
                } else {
                    &l.items
                };
                let has_assoc = !l.assoc.is_empty();
                let mut out = String::new();
                let mut first = true;
                let append = |out: &mut String, value: &Value| match value {
                    Value::Text(text) => push_param(out, text.as_str()),
                    v => push_param(out, self.to_text(v).as_str()),
                };
                for key in items {
                    let assoc = if has_assoc { l.assoc.get_value(key) } else { None };
                    match assoc {
                        Some(Value::List(sub)) => {
                            let sub_b = sub.borrow();
                            let sub_ord;
                            let sub_items: &[Value] = if sub_b.alist {
                                sub_ord = sub_b.iter_order();
                                &sub_ord
                            } else {
                                &sub_b.items
                            };
                            if sub_items.is_empty() {
                                if !first { out.push('&'); }
                                first = false;
                                append(&mut out, key);
                            } else {
                                for val in sub_items {
                                    if !first { out.push('&'); }
                                    first = false;
                                    append(&mut out, key);
                                    if !matches!(val, Value::Null) {
                                        out.push('=');
                                        append(&mut out, val);
                                    }
                                }
                            }
                        }
                        Some(Value::Null) | None => {
                            if !first { out.push('&'); }
                            first = false;
                            append(&mut out, key);
                        }
                        Some(value) => {
                            if !first { out.push('&'); }
                            first = false;
                            append(&mut out, key);
                            out.push('=');
                            append(&mut out, value);
                        }
                    }
                }
                Value::str(&out)
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_values(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "values_sum" => Value::Num(a.first().unwrap_or(&Value::Null).values_sum()),
            "values_dot" => match (arg(a, 0), arg(a, 1)) {
                (Value::List(left), Value::List(right)) => {
                    let left = left.borrow();
                    let right = right.borrow();
                    let mut seen = HashSet::default();
                    let mut sum = 0.0;
                    for item in &left.items {
                        let key = item.key();
                        if !seen.insert(key.clone()) {
                            continue;
                        }
                        if let (Some(Value::Num(x)), Some(Value::Num(y))) = (left.assoc.get(&key), right.assoc.get(&key)) {
                            sum += x * y;
                        }
                    }
                    Value::Num(sum)
                }
                _ => Value::Num(0.0),
            },
            "values_cut_over" => match arg(a, 0) {
                Value::List(list) => {
                    let max = num(a, 1, 0.0);
                    let inclusive = arg(a, 2).truthy();
                    let mut released = Vec::new();
                    let removed = {
                        let mut list = list.borrow_mut();
                        let (items, assoc) = list.entries_mut();
                        let mut removed = 0;
                        items.retain(|item| {
                            let cut = match assoc.get_value(item) {
                                Some(Value::Num(value)) => value.is_nan() || *value > max || (inclusive && *value == max),
                                _ => true,
                            };
                            if cut {
                                if let Some(association) = assoc.remove_value(item) {
                                    released.push(association);
                                }
                                released.push(item.clone());
                                removed += 1;
                            }
                            !cut
                        });
                        removed
                    };
                    for old in released {
                        self.gc_list_release_item(&list, &old);
                    }
                    Value::Num(removed as f32)
                }
                _ => Value::Num(0.0),
            },
            "values_product" => match arg(a, 0) {
                Value::List(list) => {
                    let list = list.borrow();
                    let mut seen = HashSet::default();
                    let product = list.items.iter().filter_map(|i| {
                        let key = i.key();
                        if !seen.insert(key.clone()) {
                            return None;
                        }
                        match list.assoc.get(&key) {
                            Some(Value::Num(n)) => Some(*n),
                            _ => None,
                        }
                    }).product::<f32>();
                    Value::Num(product)
                }
                _ => Value::Num(1.0),
            },
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_pointer_newlist(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "ispointer" => Value::bool(matches!(arg(a, 0), Value::Pointer(_))),
            "newlist" => {
                let mut items = Vec::new();
                for v in a {
                    if let Value::Path(t) = v {
                        items.push(Value::Ref(self.create(*t, Vec::new(), Value::Null)?));
                    }
                }
                Value::list(items)
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_cut_under(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "values_cut_under" => match arg(a, 0) {
                Value::List(list) => {
                    let min = num(a, 1, 0.0);
                    let inclusive = arg(a, 2).truthy();
                    let mut released = Vec::new();
                    let removed = {
                        let mut list = list.borrow_mut();
                        let (items, assoc) = list.entries_mut();
                        let mut removed = 0;
                        items.retain(|item| {
                            let cut = match assoc.get_value(item) {
                                Some(Value::Num(value)) => value.is_nan() || *value < min || (inclusive && *value == min),
                                _ => true,
                            };
                            if cut {
                                if let Some(association) = assoc.remove_value(item) {
                                    released.push(association);
                                }
                                released.push(item.clone());
                                removed += 1;
                            }
                            !cut
                        });
                        removed
                    };
                    for old in released {
                        self.gc_list_release_item(&list, &old);
                    }
                    Value::Num(removed as f32)
                }
                _ => Value::Num(0.0),
            },
            _ => return Ok(None),
        }))
    }

}
