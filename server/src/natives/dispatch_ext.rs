use crate::interp::*;
use crate::value::*;

impl Vm {
    /// Built-ins of the second batch. `Ok(None)` = not one of ours.
    pub fn native_ext(&mut self, f: &mut Frame, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        match name {
            "time2text" => Ok(Some(self.native_time2text(a))),
            "file" | "isfile" | "fexists" | "fdel" | "fcopy" | "flist" | "file2text"
            | "text2file" | "ftime" => self.ext_io(name, a),
            "json_encode" | "json_decode" | "md5" | "sha1" => self.ext_json(name, a),
            "regex" | "REGEX_QUOTE" | "REGEX_QUOTE_REPLACEMENT" => self.ext_regex(name, a),
            "text2path" => self.ext_path(name, a),
            "params2list" | "list2params" => self.ext_params(name, a),
            "url_encode" | "url_decode" | "html_encode" | "html_decode" => self.ext_url(name, a),
            "block" => self.ext_block(name, a),
            "turn" => {
                if let Some(target) = a.first().filter(|v| self.overload(v, "operator_turn")) {
                    return self.call_overload(target, "operator_turn", a[1..].to_vec()).map(Some);
                }
                if let Some(v) = self.native_matrix_turn(name, a)? {
                    return Ok(Some(v));
                }
                self.ext_turn(name, a)
            }
            "sign" | "fract" | "lerp" | "tan" | "arcsin" | "arccos" | "arctan" | "log"
            | "isinf" | "roll" => self.ext_math(name, a),
            "get_step_towards" | "step_towards" | "get_step_to" | "step_to"
            | "get_step_away" | "step_away" | "get_steps_to" => self.ext_steps(f, name, a),
            "noise_hash" => self.ext_noise(name, a),
            "bounds_dist" | "bounds" | "obounds" => self.ext_bounds(f, name, a),
            "stat" | "statpanel" => self.ext_stat(name, a),
            "missile" | "load_resource" => self.ext_hints(name, a),
            "get_step_rand" => self.ext_rand(name, a),
            "hascall" => self.ext_types(name, a),
            "findlasttext" | "findlasttextEx" | "findlasttext_char" | "findlasttextEx_char"
            | "trimtext" | "spantext" | "nonspantext" | "spantext_char" | "nonspantext_char"
            | "splicetext" | "splicetext_char" | "text2ascii_char" | "addtext" => {
                self.ext_text(name, a)
            }
            "values_sum" | "values_dot" | "values_cut_over" | "values_product" => {
                self.ext_values(name, a)
            }
            "cmptextEx" => self.ext_cmptext(name, a),
            "ispointer" | "newlist" => self.ext_pointer_newlist(name, a),
            "values_cut_under" => self.ext_cut_under(name, a),
            "astype" | "rand_seed" | "refcount" => self.ext_conversion(f, name, a),
            "matrix" => self.native_matrix(name, a),
            "icon_states" | "alert" | "winget" | "winclone" | "winshow" | "flick" => {
                self.ext_ui(f, name, a)
            }
            "walk" | "walk_to" | "walk_towards" | "walk_away" | "walk_rand" => self.ext_walk(name, a),
            "generator" => self.ext_generator(name, a),
            "shell" | "startup" | "load_ext" => self.ext_process(name, a),
            "ftp" | "run" | "link" => self.ext_transfer(name, a),
            "SpacemanDMM_unlint" => self.ext_unlint(name, a),
            "browse_rsc" => self.ext_rsc(name, a),
            "winexists" => self.ext_winexists(name, a),
            "shutdown" => self.ext_shutdown(name, a),
            "_dm_db_new_con" | "_dm_db_new_query" | "_dm_db_connect" | "_dm_db_is_connected"
            | "_dm_db_quote" | "_dm_db_execute" | "_dm_db_next_row" | "_dm_db_rows_affected"
            | "_dm_db_row_count" | "_dm_db_error_msg" | "_dm_db_columns" | "_dm_db_close" => {
                self.ext_dm_db(name, a)
            }
            _ => Ok(None),
        }
    }
}
