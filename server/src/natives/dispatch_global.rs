use crate::interp::*;
use crate::value::*;
use super::math::{dm_fract, dm_sqrt, dm_tan};
use super::util::{arg, num};

impl Vm {
    pub fn native_global(&mut self, f: &mut Frame, name: &str, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        // Pure leaf named-arg builtins never run DM code or trigger GC.
        match name {
            "rgb" => return Ok(self.native_rgb(args)),
            "rgb2num" => return self.native_rgb2num(args),
            "gradient" => return self.native_gradient(args),
            "vector" => return self.native_vector(args),
            "image" => return self.native_image(args),
            "sound" => return self.native_sound(args),
            "filter" => return self.native_filter(args),
            "icon" => return self.native_icon_named(args),
            "animate" => {
                let roots = crate::gc::TemporaryRoots::new(self);
                for (_, value) in &args {
                    if value.is_gc() {
                        self.gc_push_root(value.clone());
                    }
                }
                let result = self.native_animate(f, args);
                drop(roots);
                return result;
            }
            _ => {}
        }
        let a: smallvec::SmallVec<[Value; 8]> = args.into_iter().map(|x| x.1).collect();
        self.native_global_pos(f, name, &a)
    }

    fn native_sound_pos(&mut self, args: &[Value]) -> RtResult<Value> {
        const ORDER: [&str; 5] = ["file", "repeat", "wait", "channel", "volume"];
        let Some(ty) = self.find_type("/sound") else {
            return err("no builtin type /sound");
        };
        let id = self.instantiate(ty)?;
        for (i, raw) in args.iter().enumerate().take(ORDER.len()) {
            let mut value = raw.clone();
            let sym = if i == 0 {
                if let Value::Ref(source) = &value {
                    if let Some(sound) = self.obj(*source).filter(|o| self.type_path(o.ty) == "/sound") {
                        value = sound.vars.get_sym(sym::FILE).cloned().unwrap_or(Value::Null);
                    }
                }
                sym::FILE
            } else {
                self.intern(ORDER[i])
            };
            self.gc_retain(&value);
            if let Some(o) = self.obj_mut(id) {
                if let Some(old) = o.vars.insert_sym(sym, value.clone()) {
                    self.gc_release(&old);
                } else {
                    continue;
                }
            }
            self.gc_release(&value);
        }
        self.gc_queue_candidate(id);
        Ok(Value::Ref(id))
    }

    #[inline]
    fn root_pos_args(&mut self, a: &[Value]) -> crate::gc::TemporaryRoots {
        let roots = crate::gc::TemporaryRoots::new(self);
        for value in a {
            if value.is_gc() {
                self.gc_push_root(value.clone());
            }
        }
        roots
    }

    /// Single compiled jump dispatch for positional global native calls.
    /// Pure leaf non-reentrant natives skip `TemporaryRoots` and positional
    /// `Vec<(Option<String>, Value)>` re-boxing.
    pub fn native_global_pos(&mut self, f: &mut Frame, name: &str, a: &[Value]) -> RtResult<Value> {
        match name {
            // --- Hot pure leaf math (no TemporaryRoots) ---
            "sign" => self.native_sign(a),
            "lerp" => self.native_lerp(a),
            "trunc" => {
                if a.first().is_some_and(|v| matches!(v, Value::Ref(_))) {
                    if let Some(res) = self.spatial_math(name, a) {
                        return res;
                    }
                }
                self.native_trunc(a)
            }
            "fract" => {
                if a.first().is_some_and(|v| matches!(v, Value::Ref(_))) {
                    if let Some(res) = self.spatial_math(name, a) {
                        return res;
                    }
                }
                Ok(Value::Num(dm_fract(num(a, 0, 0.0))))
            }
            "tan" => Ok(Value::Num(dm_tan(num(a, 0, 0.0)))),
            "arctan" => Ok(self.native_arctan(a)),
            "log" => self.native_log(a),
            "sqrt" => dm_sqrt(num(a, 0, 0.0)).map(Value::Num),
            "isinf" => Ok(Value::bool(num(a, 0, 0.0).is_infinite())),
            "arcsin" => Ok(Value::Num(num(a, 0, 0.0).asin().to_degrees())),
            "arccos" => Ok(Value::Num(num(a, 0, 0.0).acos().to_degrees())),
            "round" | "floor" | "ceil" => {
                if a.first().is_some_and(|v| matches!(v, Value::Ref(_))) {
                    if let Some(res) = self.spatial_math(name, a) {
                        return res;
                    }
                }
                Ok(self.global_math(name, a)?.unwrap())
            }
            "abs" | "sin" | "cos" | "min" | "max" | "clamp" | "rand" | "prob" => {
                Ok(self.global_math(name, a)?.unwrap())
            }
            "roll" => Ok(self.ext_math(name, a)?.unwrap()),
            "noise_hash" => Ok(self.ext_noise(name, a)?.unwrap()),
            "rand_seed" => Ok(self.ext_conversion(f, name, a)?.unwrap()),

            // --- Hot pure leaf positional constructors & color/matrix/vector/time/hash ---
            "rgb" => Ok(self.native_rgb_pos(a)),
            "rgb2num" => self.native_rgb2num_pos(a),
            "gradient" => self.native_gradient_pos(a),
            "vector" => self.native_vector_pos(a),
            "matrix" => self.native_matrix_pos(a),
            "time2text" => Ok(self.native_time2text(a)),
            "md5" | "sha1" => Ok(self.native_hash(name, a)),
            "icon" => self.native_icon(a),
            "image" => self.native_image_pos(a),
            "sound" => self.native_sound_pos(a),
            "filter" => self.native_filter_pos(a),
            "pixloc" => self.native_pixloc(a),
            "bound_pixloc" => self.native_bound_pixloc(a),
            "generator" => self.native_generator(a),

            // --- Hot pure leaf predicates & reflection ---
            "hascall" => Ok(self.native_hascall(a)),
            "refcount" => Ok(self.native_refcount(a)),
            "astype" => Ok(self.ext_conversion(f, name, a)?.unwrap()),
            "isnull" | "isnum" | "istext" | "islist" | "ispath" | "istype" | "ismob"
            | "isobj" | "isturf" | "isarea" | "isloc" | "isicon" | "ismovable" | "isnan" => {
                Ok(self.global_predicates(name, a)?.unwrap())
            }
            "ispointer" => Ok(self.ext_pointer_newlist(name, a)?.unwrap()),
            "isfile" => Ok(self.ext_io(name, a)?.unwrap()),
            "typesof" => Ok(self.global_typesof(name, a)?.unwrap()),
            "ref" | "nameof" => Ok(self.global_refs(name, a)?.unwrap()),

            // --- Hot pure leaf text ---
            "length" => {
                let effective = if self.compat.byte_string_indices { "length" } else { "length_char" };
                Ok(self.global_text(f, effective, a)?.unwrap())
            }
            "lentext" | "length_char" | "lentext_char" | "uppertext" | "lowertext"
            | "num2text" | "text2num" => Ok(self.global_text(f, name, a)?.unwrap()),
            "findtext" => self.native_findtext(a, !self.compat.byte_string_indices, false),
            "findtextEx" => self.native_findtext(a, !self.compat.byte_string_indices, true),
            "findtext_char" => self.native_findtext(a, true, false),
            "findtextEx_char" => self.native_findtext(a, true, true),
            "copytext" => Ok(self.native_copytext(a, !self.compat.byte_string_indices)),
            "copytext_char" => Ok(self.native_copytext(a, true)),
            "jointext" => self.native_jointext(a),
            "splittext" => Ok(self.native_splittext(a, false)),
            "splittext_char" => Ok(self.native_splittext(a, true)),
            "replacetext" | "replacetextEx" | "replacetext_char" | "replacetextEx_char" => {
                let chars = name.ends_with("_char");
                let case_sensitive = name.contains("Ex");
                if matches!(a.get(2), Some(Value::ProcRef(_))) {
                    let roots = self.root_pos_args(a);
                    let res = self.native_replacetext(f, a, chars, case_sensitive);
                    drop(roots);
                    res
                } else {
                    self.native_replacetext(f, a, chars, case_sensitive)
                }
            }
            "text" => Ok(arg(a, 0)),
            "ckey" | "ckeyEx" | "cmptext" | "sorttext" | "sorttextEx" | "ascii2text"
            | "text2ascii" => Ok(self.global_more(name, a)?.unwrap()),
            "cmptextEx" => Ok(self.ext_cmptext(name, a)?.unwrap()),
            "text2path" => Ok(self.ext_path(name, a)?.unwrap()),
            "findlasttext" | "findlasttextEx" | "findlasttext_char" | "findlasttextEx_char"
            | "trimtext" | "spantext" | "nonspantext" | "spantext_char" | "nonspantext_char"
            | "splicetext" | "splicetext_char" | "text2ascii_char" | "addtext" => {
                Ok(self.ext_text(name, a)?.unwrap())
            }
            "regex" | "REGEX_QUOTE" | "REGEX_QUOTE_REPLACEMENT" => {
                Ok(self.ext_regex(name, a)?.unwrap())
            }

            // --- Pure leaf encoding / params / values ---
            "json_encode" | "json_decode" => Ok(self.ext_json(name, a)?.unwrap()),
            "url_encode" | "url_decode" | "html_encode" | "html_decode" => {
                Ok(self.ext_url(name, a)?.unwrap())
            }
            "params2list" | "list2params" => Ok(self.ext_params(name, a)?.unwrap()),
            "values_sum" | "values_dot" | "values_cut_over" | "values_product" => {
                Ok(self.ext_values(name, a)?.unwrap())
            }
            "values_cut_under" => Ok(self.ext_cut_under(name, a)?.unwrap()),

            // --- Pure leaf spatial queries ---
            "get_dir" | "get_dist" => {
                if a.first().is_some_and(|v| self.is_pixloc(v))
                    || a.get(1).is_some_and(|v| self.is_pixloc(v))
                {
                    return Ok(self.pixloc_dir_dist(name == "get_dir", &arg(a, 0), &arg(a, 1)));
                }
                Ok(self.global_movement(f, name, a)?.unwrap())
            }
            "get_step" | "view" | "oview" | "range" | "orange" | "viewers" | "oviewers"
            | "hearers" | "ohearers" => Ok(self.global_movement(f, name, a)?.unwrap()),
            "get_step_towards" | "get_step_away" | "get_step_to" | "get_steps_to" => {
                Ok(self.ext_steps(f, name, a)?.unwrap())
            }
            "get_step_rand" => Ok(self.ext_rand(name, a)?.unwrap()),
            "block" => Ok(self.ext_block(name, a)?.unwrap()),
            "bounds" | "obounds" | "bounds_dist" => Ok(self.ext_bounds(f, name, a)?.unwrap()),

            // --- Pure leaf I/O, resources, legacy DB, & dmrun intrinsics ---
            "fcopy_rsc" => Ok(self.copy_resource(arg(a, 0))),
            "file" | "fexists" | "fdel" | "fcopy" | "flist" | "file2text" | "text2file"
            | "ftime" => Ok(self.ext_io(name, a)?.unwrap()),
            "winexists" => Ok(self.ext_winexists(name, a)?.unwrap()),
            "icon_states" => Ok(self.ext_ui(f, name, a)?.unwrap()),
            "SpacemanDMM_unlint" => Ok(self.ext_unlint(name, a)?.unwrap()),
            "_dm_db_new_con" | "_dm_db_new_query" | "_dm_db_connect" | "_dm_db_is_connected"
            | "_dm_db_quote" | "_dm_db_execute" | "_dm_db_next_row" | "_dm_db_rows_affected"
            | "_dm_db_row_count" | "_dm_db_error_msg" | "_dm_db_columns" | "_dm_db_close" => {
                Ok(self.ext_dm_db(name, a)?.unwrap())
            }
            "dmrun_pixel_movement_enabled" => {
                if let [Value::Text(probe)] = a {
                    if probe.as_str() == "pixel_ops_version" {
                        return Ok(Value::Num(5.0));
                    }
                }
                Ok(Value::bool(crate::world::player_pixel_movement_enabled()))
            }
            "dmrun_grid_dist" => Ok(self.native_grid_dist(a)),
            "dmrun_grid_dir" => Ok(self.native_grid_dir(a)),
            "dmrun_native_icon_alpha_box" => Ok(self.native_icon_alpha_box(a)),
            "dmrun_native_atom_transform_box" => Ok(self.native_atom_transform_box(a)),
            "dmrun_native_sprite_box_overlap" => Ok(self.native_sprite_box_overlap(a)),
            "dmrun_native_sprite_ray_hit" => Ok(self.native_sprite_ray_hit(a)),
            "dmrun_native_oversized_atoms" => Ok(self.native_oversized_atoms(a)),
            "dmrun_native_sweep_circle_aabb" => Ok(self.native_sweep_circle_aabb(a)),
            "dmrun_native_sweep_circle_circle" => Ok(self.native_sweep_circle_circle(a)),
            "dmrun_native_ray_aabb" => Ok(self.native_ray_aabb(a)),
            "dmrun_begin_move_trace" => {
                let [Value::Ref(client), Value::Ref(body)] = a else { return Ok(Value::Null); };
                if f.src.as_ref() != Some(*client) { return Ok(Value::Null); }
                Ok(self.begin_move_trace(*client, *body).map_or(Value::Null, |seq| Value::Num(seq as f32)))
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
                Ok(Value::Null)
            }
            "dmrun_queue_input_observer_view" => {
                if let [Value::Ref(client), Value::Ref(observer)] = a {
                    if f.src.as_ref() == Some(*client) { self.queue_input_observer_view(*client, *observer); }
                }
                Ok(Value::Null)
            }
            "dmrun_publish_input_observer_views" => {
                if f.src.as_ref().and_then(|id| self.obj(id)).is_some_and(|obj|
                    self.find_type("/datum/controller/subsystem/verb_manager/input")
                        .is_some_and(|ty| self.is_subtype(obj.ty, ty)))
                {
                    self.publish_input_observer_views();
                }
                Ok(Value::Null)
            }
            "dmrun_publish_observer_step" => {
                let [Value::Ref(client), Value::Ref(observer), Value::Num(direction)] = a else {
                    return Ok(Value::bool(false));
                };
                if !direction.is_finite() || direction.fract() != 0.0 { return Ok(Value::bool(false)); }
                Ok(Value::bool(self.publish_observer_step(*client, *observer, *direction as i32)))
            }
            "dmrun_set_player_step" => {
                let ok = if let [Value::Ref(id), Value::Num(x), Value::Num(y)] = a {
                    self.set_player_step(*id, *x, *y)
                } else {
                    false
                };
                Ok(Value::bool(ok))
            }
            "dmrun_set_cell_step" => {
                let ok = if let [Value::Ref(id), Value::Num(x), Value::Num(y)] = a {
                    self.set_cell_step(*id, *x, *y)
                } else {
                    false
                };
                Ok(Value::bool(ok))
            }

            // --- Re-entrant / callback / sleeping natives (require TemporaryRoots) ---
            "animate" => {
                let roots = self.root_pos_args(a);
                let res = self.native_animate_pos(f, a);
                drop(roots);
                res
            }
            "turn" => {
                if let Some(target) = a.first().filter(|v| self.overload(v, "operator_turn")) {
                    let roots = self.root_pos_args(a);
                    let res = self.call_overload(target, "operator_turn", a[1..].to_vec());
                    drop(roots);
                    return res;
                }
                if let Some(v) = self.native_matrix_turn(name, a)? {
                    return Ok(v);
                }
                Ok(self.ext_turn(name, a)?.unwrap())
            }
            "step" | "step_rand" => {
                let roots = self.root_pos_args(a);
                let res = self.global_movement(f, name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "step_towards" | "step_away" | "step_to" => {
                let roots = self.root_pos_args(a);
                let res = self.ext_steps(f, name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "walk" | "walk_to" | "walk_towards" | "walk_away" | "walk_rand" => {
                let roots = self.root_pos_args(a);
                let res = self.ext_walk(name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "sleep" => {
                let roots = self.root_pos_args(a);
                let res = self.global_sleep(name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "newlist" => {
                let roots = self.root_pos_args(a);
                let res = self.ext_pointer_newlist(name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "output" => {
                let roots = self.root_pos_args(a);
                let res = self.global_output(name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "browse" | "winset" => {
                let roots = self.root_pos_args(a);
                let res = self.global_ui(name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "browse_rsc" => {
                let roots = self.root_pos_args(a);
                let res = self.ext_rsc(name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "alert" | "winget" | "winclone" | "winshow" | "flick" => {
                let roots = self.root_pos_args(a);
                let res = self.ext_ui(f, name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "stat" | "statpanel" => {
                let roots = self.root_pos_args(a);
                let res = self.ext_stat(name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "ftp" | "run" | "link" => {
                let roots = self.root_pos_args(a);
                let res = self.ext_transfer(name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "missile" | "load_resource" => {
                let roots = self.root_pos_args(a);
                let res = self.ext_hints(name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "shell" | "startup" | "load_ext" => {
                let roots = self.root_pos_args(a);
                let res = self.ext_process(name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            "shutdown" => {
                let roots = self.root_pos_args(a);
                let res = self.ext_shutdown(name, a).map(Option::unwrap);
                drop(roots);
                res
            }
            _ => {
                if self.lenient {
                    self.warn_once(&format!("g:{name}"), &format!("lenient: native {name}() missing, returned null"));
                    Ok(Value::Null)
                } else {
                    err(format!("undefined proc {name}()"))
                }
            }
        }
    }
}
