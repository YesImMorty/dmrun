use crate::interp::*;
use crate::value::*;

impl Vm {
    /// Built-ins of the second batch. `Ok(None)` = not one of ours.
    pub fn native_ext(&mut self, f: &mut Frame, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        if let Some(v) = self.ext_time(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_io(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_json(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_regex(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_path(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_params(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_url(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_block(name, a)? { return Ok(Some(v)); }
        if name == "turn" {
            if let Some(target) = a.first().filter(|v| self.overload(v, "operator_turn")) {
                return self.call_overload(target, "operator_turn", a[1..].to_vec()).map(Some);
            }
        }
        if let Some(v) = self.native_matrix_turn(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_turn(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_math(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_steps(f, name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_noise(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_bounds(f, name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_stat(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_hints(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_rand(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_types(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_text(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_values(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_cmptext(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_pointer_newlist(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_cut_under(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_conversion(f, name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.native_matrix(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_ui(f, name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_walk(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_generator(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_process(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_transfer(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_unlint(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_rsc(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_winexists(name, a)? { return Ok(Some(v)); }
        if let Some(v) = self.ext_shutdown(name, a)? { return Ok(Some(v)); }
        Ok(None)
    }
}
