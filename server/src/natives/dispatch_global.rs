use crate::interp::*;
use crate::value::*;
use super::util::arg;

impl Vm {
    pub fn native_global(&mut self, f: &mut Frame, name: &str, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        // Native callbacks can run arbitrary DM before returning. Keep their
        // inputs alive without counting refcount()'s own stack argument.
        let roots = (name != "refcount").then(|| crate::gc::TemporaryRoots::new(self));
        if roots.is_some() {
            for value in args.iter().filter(|(_, value)| matches!(value, Value::Ref(_) | Value::Icon(_) | Value::List(_) | Value::Pointer(_))).map(|(_, value)| value.clone()) {
                self.gc_push_root(value);
            }
        }
        let result = self.native_global_inner(f, name, args);
        drop(roots);
        result
    }

    pub fn native_global_pos(&mut self, f: &mut Frame, name: &str, a: &[Value]) -> RtResult<Value> {
        let roots = (name != "refcount").then(|| crate::gc::TemporaryRoots::new(self));
        if roots.is_some() {
            for value in a.iter().filter(|v| v.is_gc()).cloned() {
                self.gc_push_root(value);
            }
        }
        let result = self.native_global_slice(f, name, a);
        drop(roots);
        result
    }

    fn native_global_inner(&mut self, f: &mut Frame, name: &str, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        if matches!(name, "vector" | "image" | "animate" | "filter" | "rgb" | "sound" | "gradient" | "rgb2num" | "icon") {
            return match name {
                "vector" => self.native_vector(args),
                "image" => self.native_image(args),
                "animate" => self.native_animate(f, args),
                "filter" => self.native_filter(args),
                "rgb" => Ok(self.native_rgb(args)),
                "sound" => self.native_sound(args),
                "gradient" => Ok(self.native_gradient(args)),
                "icon" => self.native_icon_named(args),
                _ => self.native_rgb2num(args),
            };
        }
        let a: Vec<Value> = args.into_iter().map(|x| x.1).collect();
        self.native_global_slice_body(f, name, &a)
    }

    fn native_global_slice(&mut self, f: &mut Frame, name: &str, a: &[Value]) -> RtResult<Value> {
        if matches!(name, "vector" | "image" | "animate" | "filter" | "rgb" | "sound" | "gradient" | "rgb2num" | "icon") {
            let args = a.iter().cloned().map(|v| (None, v)).collect();
            return self.native_global_inner(f, name, args);
        }
        self.native_global_slice_body(f, name, a)
    }

    fn native_global_slice_body(&mut self, f: &mut Frame, name: &str, a: &[Value]) -> RtResult<Value> {
        match name {
            "dmrun_pixel_movement_enabled" => {
                if let [Value::Text(probe)] = a {
                    if probe.as_str() == "pixel_ops_version" {
                        return Ok(Value::Num(4.0));
                    }
                }
                return Ok(Value::bool(crate::world::player_pixel_movement_enabled()));
            }
            "dmrun_grid_dist" => return Ok(self.native_grid_dist(a)),
            "dmrun_grid_dir" => return Ok(self.native_grid_dir(a)),
            "dmrun_native_icon_alpha_box" => return Ok(self.native_icon_alpha_box(a)),
            "dmrun_native_atom_transform_box" => return Ok(self.native_atom_transform_box(a)),
            "dmrun_native_sprite_box_overlap" => return Ok(self.native_sprite_box_overlap(a)),
            "dmrun_native_sprite_ray_hit" => return Ok(self.native_sprite_ray_hit(a)),
            "dmrun_native_oversized_atoms" => return Ok(self.native_oversized_atoms(a)),
            "dmrun_begin_move_trace" => {
                let [Value::Ref(client), Value::Ref(body)] = a else { return Ok(Value::Null); };
                if f.src.as_ref() != Some(*client) { return Ok(Value::Null); }
                return Ok(self.begin_move_trace(*client, *body).map_or(Value::Null, |seq| Value::Num(seq as f32)));
            }
            "dmrun_finish_move_trace" => {
                let [Value::Ref(client), Value::Num(token), Value::Num(pixel), Value::Num(accepted)] = a else {
                    return Ok(Value::Null);
                };
                if f.src.as_ref() != Some(*client) || !token.is_finite() || token.fract() != 0.0 || *token < 1.0 {
                    return Ok(Value::Null);
                }
                use crate::world::move_trace::MoveRoute;
                let route = if *pixel == 0.0 { MoveRoute::Grid } else { MoveRoute::Pixel };
                self.finish_move_trace(*client, *token as u32, route, *accepted != 0.0);
                return Ok(Value::Null);
            }
            "dmrun_queue_input_observer_view" => {
                if let [Value::Ref(client), Value::Ref(observer)] = a {
                    if f.src.as_ref() == Some(*client) { self.queue_input_observer_view(*client, *observer); }
                }
                return Ok(Value::Null);
            }
            "dmrun_publish_input_observer_views" => {
                if f.src.as_ref().and_then(|id| self.obj(id)).is_some_and(|obj|
                    self.find_type("/datum/controller/subsystem/verb_manager/input")
                        .is_some_and(|ty| self.is_subtype(obj.ty, ty)))
                {
                    self.publish_input_observer_views();
                }
                return Ok(Value::Null);
            }
            "dmrun_publish_observer_step" => {
                let [Value::Ref(client), Value::Ref(observer), Value::Num(direction)] = a else {
                    return Ok(Value::bool(false));
                };
                if !direction.is_finite() || direction.fract() != 0.0 { return Ok(Value::bool(false)); }
                return Ok(Value::bool(self.publish_observer_step(*client, *observer, *direction as i32)));
            }
            "dmrun_set_player_step" => {
                let ok = if let [Value::Ref(id), Value::Num(x), Value::Num(y)] = a {
                    self.set_player_step(*id, *x, *y)
                } else {
                    false
                };
                return Ok(Value::bool(ok));
            }
            "dmrun_set_cell_step" => {
                let ok = if let [Value::Ref(id), Value::Num(x), Value::Num(y)] = a {
                    self.set_cell_step(*id, *x, *y)
                } else {
                    false
                };
                return Ok(Value::bool(ok));
            }
            "icon" => return self.native_icon(a),
            "fcopy_rsc" => return Ok(self.copy_resource(arg(a, 0))),
            "get_dir" | "get_dist" if self.is_pixloc(&arg(a, 0)) || self.is_pixloc(&arg(a, 1)) => {
                return Ok(self.pixloc_dir_dist(name == "get_dir", &arg(a, 0), &arg(a, 1)));
            }
            "pixloc" => return self.native_pixloc(a),
            "bound_pixloc" => return self.native_bound_pixloc(a),
            "min" | "max" | "round" | "floor" | "ceil" | "trunc" | "fract" => {
                if let Some(result) = self.spatial_math(name, a) { return result; }
            }
            _ => {}
        }
        // Compat switch: plain string procs count characters instead of bytes.
        let char_name;
        let name = if !self.compat.byte_string_indices && matches!(name, "length" | "findtext" | "findtextEx" | "copytext") {
            char_name = format!("{name}_char");
            char_name.as_str()
        } else {
            name
        };
        if let Some(v) = self.global_text(f, name, a)? { return Ok(v); }
        if let Some(v) = self.global_predicates(name, a)? { return Ok(v); }
        if let Some(v) = self.global_math(name, a)? { return Ok(v); }
        if let Some(v) = self.global_identity(name, a)? { return Ok(v); }
        if let Some(v) = self.global_output(name, a)? { return Ok(v); }
        if let Some(v) = self.global_more(name, a)? { return Ok(v); }
        if let Some(v) = self.global_typesof(name, a)? { return Ok(v); }
        if let Some(v) = self.global_movement(f, name, a)? { return Ok(v); }
        if let Some(v) = self.global_sleep(name, a)? { return Ok(v); }
        if let Some(v) = self.global_ui(name, a)? { return Ok(v); }
        if let Some(v) = self.global_refs(name, a)? { return Ok(v); }
        if let Some(v) = self.native_ext(f, name, a)? {
            return Ok(v);
        }
        if self.lenient {
            self.warn_once(&format!("g:{name}"), &format!("lenient: native {name}() missing, returned null"));
            Ok(Value::Null)
        } else {
            err(format!("undefined proc {name}()"))
        }
    }
}
