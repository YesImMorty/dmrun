//! DreamSeeker mouse commands carry typed references, locations, and controls.
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub kind: u8,
    pub reference: u32, // Turf targets use their own packed x/y, separately from location.
    pub x: u16,
    pub y: u16,
}

pub(super) fn button(message: &Value) -> Option<&str> {
    let button = message["button"].as_str().unwrap_or("left");
    matches!(button, "left" | "right" | "middle").then_some(button)
}

fn build_params(message: &Value, include_button: bool) -> Option<String> {
    let ix = i32::try_from(message["ix"].as_i64().unwrap_or(1)).ok()?;
    let iy = i32::try_from(message["iy"].as_i64().unwrap_or(1)).ok()?;
    let mut params = if include_button {
        let button = button(message)?;
        format!("icon-x={ix};icon-y={iy};{button}=1;button={button}")
    } else {
        format!("icon-x={ix};icon-y={iy}")
    };
    for modifier in ["shift", "ctrl", "alt"] {
        if message[modifier] == true {
            params.push(';');
            params.push_str(modifier);
            params.push_str("=1");
        }
    }
    if let Some(loc) = message["sl"].as_str() {
        if loc.is_empty()
            || loc.len() > 64
            || !loc
                .bytes()
                .all(|b| b.is_ascii_digit() || b"-:,".contains(&b))
        {
            return None;
        }
        params.push_str(";screen-loc=");
        params.push_str(loc);
    }
    Some(params)
}

const NULL_REF: (u8, u32) = (0, 0xffff);

impl Target {
    fn reference(self) -> (u8, u32) {
        (self.kind, self.reference)
    }

    fn location(self) -> (u8, u32) {
        (3, u32::from(self.x - 1) | (u32::from(self.y - 1) << 16))
    }
}

fn valid_control(control: &str) -> bool {
    !control.is_empty() && control.len() <= 1024 && !control.bytes().any(|b| b.is_ascii_control())
}

fn push_ref(body: &mut Vec<u8>, (kind, reference): (u8, u32)) {
    body.push(kind);
    body.extend(reference.to_le_bytes());
}

fn push_ref_arg(body: &mut Vec<u8>, reference: (u8, u32)) {
    body.push(0);
    push_ref(body, reference);
}

fn push_text_arg(body: &mut Vec<u8>, text: &str) {
    body.push(2);
    body.extend(text.as_bytes());
    body.push(0);
}

fn header(sub: u16, proc_id: u16, wide: bool) -> Vec<u8> {
    let mut body = Vec::with_capacity(96);
    body.extend(sub.to_le_bytes());
    body.extend(proc_id.to_le_bytes());
    if wide {
        body.extend([0; 2]);
    }
    body
}

pub(super) fn encode_mouse(
    sub: u16,
    target: Option<Target>,
    control: &str,
    message: &Value,
    wide: bool,
) -> Option<Vec<u8>> {
    if !valid_control(control) {
        return None;
    }
    let params = build_params(message, sub != 8)?;
    let mut body = header(sub, 0xffff, wide);
    push_ref(&mut body, target.map_or(NULL_REF, Target::reference));
    body.push(3);
    push_ref_arg(&mut body, target.map_or(NULL_REF, Target::location));
    push_text_arg(&mut body, control);
    push_text_arg(&mut body, &params);
    Some(body)
}

pub(super) fn encode_stat_click(
    kind: u8,
    reference: u32,
    panel: &str,
    control: &str,
    wide: bool,
) -> Option<Vec<u8>> {
    if !valid_control(control) || panel.as_bytes().contains(&0) {
        return None;
    }
    let mut body = header(3, 0xffff, wide);
    push_ref(&mut body, (kind, reference));
    body.push(3);
    push_text_arg(&mut body, panel);
    push_text_arg(&mut body, control);
    push_text_arg(&mut body, "left=1;button=left");
    Some(body)
}

fn proc_header(proc_id: u16, argc: u8, wide: bool) -> Vec<u8> {
    let mut body = header(7, proc_id, wide);
    push_ref(&mut body, NULL_REF);
    body.push(argc);
    body
}

pub(super) fn encode_drag(
    drop: bool,
    source: Option<Target>,
    target: Option<Target>,
    control: &str,
    message: &Value,
    wide: bool,
) -> Option<Vec<u8>> {
    if !valid_control(control) {
        return None;
    }
    let params = build_params(message, true)?;
    let mut body = proc_header(if drop { 0x0092 } else { 0x0093 }, 7, wide);
    for target in [source, target] {
        push_ref_arg(&mut body, target.map_or(NULL_REF, Target::reference));
    }
    for target in [source, target] {
        push_ref_arg(&mut body, target.map_or(NULL_REF, Target::location));
    }
    push_text_arg(&mut body, control);
    if target.is_some() {
        push_text_arg(&mut body, control);
    } else {
        push_ref_arg(&mut body, NULL_REF);
    }
    push_text_arg(&mut body, &params);
    Some(body)
}

pub(super) fn encode_wheel(
    target: Option<Target>,
    control: &str,
    message: &Value,
    wide: bool,
) -> Option<Vec<u8>> {
    if !valid_control(control) {
        return None;
    }
    let mut body = proc_header(0x010a, 6, wide);
    push_ref_arg(&mut body, target.map_or(NULL_REF, Target::reference));
    for axis in ["dx", "dy"] {
        let delta = message[axis].as_f64().unwrap_or(0.0) as f32;
        if !delta.is_finite() {
            return None;
        }
        body.push(1);
        body.extend(delta.to_le_bytes());
    }
    push_ref_arg(&mut body, target.map_or(NULL_REF, Target::location));
    if target.is_some() {
        push_text_arg(&mut body, control);
        push_text_arg(&mut body, &build_params(message, false)?);
    } else {
        push_ref_arg(&mut body, NULL_REF);
        push_text_arg(&mut body, "");
    }
    Some(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn stock_movable_click_and_turf_reference() {
        let event = json!({"ix":15,"iy":11,"button":"left","sl":"6:15,8:11"});
        let mut stock = vec![3, 0, 255, 255, 1, 170, 0, 0, 0, 3, 0, 3, 2, 0, 7, 0, 2];
        stock.extend(
            b"mapwindow.map\0\x02icon-x=15;icon-y=11;left=1;button=left;screen-loc=6:15,8:11\0",
        );
        assert_eq!(
            encode_mouse(
                3,
                Some(Target {
                    kind: 1,
                    reference: 170,
                    x: 3,
                    y: 8
                }),
                "mapwindow.map",
                &event,
                false
            ),
            Some(stock.clone())
        );
        stock[4..9].copy_from_slice(&[3, 4, 0, 7, 0]);
        assert_eq!(
            encode_mouse(
                3,
                Some(Target {
                    kind: 3,
                    reference: 4 | (7 << 16),
                    x: 3,
                    y: 8
                }),
                "mapwindow.map",
                &event,
                false
            ),
            Some(stock)
        );
    }

    #[test]
    fn stock_wide_click_reserves_the_extra_command_word() {
        let event = json!({"ix":17,"iy":16,"button":"left","sl":"5:17,6:16"});
        let target = Target {
            kind: 3,
            reference: 6 | (7 << 16),
            x: 7,
            y: 8,
        };
        let mut stock = vec![3, 0, 255, 255, 0, 0, 3, 6, 0, 7, 0, 3, 0, 3, 6, 0, 7, 0, 2];
        stock.extend(
            b"screen.map\0\x02icon-x=17;icon-y=16;left=1;button=left;screen-loc=5:17,6:16\0",
        );
        assert_eq!(
            encode_mouse(3, Some(target), "screen.map", &event, true),
            Some(stock)
        );
    }

    #[test]
    fn wide_wheel_extends_the_procedure_number_before_the_arguments() {
        let target = Target {
            kind: 1,
            reference: 3,
            x: 7,
            y: 8,
        };
        let frame = encode_wheel(Some(target), "screen.map", &json!({"dy":120}), true).unwrap();
        assert_eq!(&frame[..12], &[7, 0, 0x0a, 1, 0, 0, 0, 255, 255, 0, 0, 6]);
    }
    #[test]
    fn stock_drag_drop_and_double_click_vectors() {
        let source = Target {
            kind: 3,
            reference: 8 | (7 << 16),
            x: 9,
            y: 8,
        };
        let target = Target {
            kind: 1,
            reference: 0,
            x: 6,
            y: 8,
        };
        let event = json!({"ix":17,"iy":16,"button":"left","sl":"4:17,6:16"});
        let mut stock = b"\x07\0\x93\0\0\xff\xff\0\0\x07\0\x03\x08\0\x07\0\0\x01\0\0\0\0\0\x03\x08\0\x07\0\0\x03\x05\0\x07\0\x02screen.map\0\x02screen.map\0\x02icon-x=17;icon-y=16;left=1;button=left;screen-loc=4:17,6:16\0".to_vec();
        assert_eq!(
            encode_drag(
                false,
                Some(source),
                Some(target),
                "screen.map",
                &event,
                false
            ),
            Some(stock.clone())
        );
        stock[2] = 0x92;
        assert_eq!(
            encode_drag(
                true,
                Some(source),
                Some(target),
                "screen.map",
                &event,
                false
            ),
            Some(stock.clone())
        );
        stock.splice(4..4, [0, 0]);
        assert_eq!(
            encode_drag(true, Some(source), Some(target), "screen.map", &event, true),
            Some(stock)
        );
        let expected = b"\x04\0\xff\xff\x03\x08\0\x07\0\x03\0\x03\x08\0\x07\0\x02screen.map\0\x02icon-x=17;icon-y=16;left=1;button=left;screen-loc=7:17,6:16\0";
        assert_eq!(
            encode_mouse(
                4,
                Some(source),
                "screen.map",
                &json!({"ix":17, "iy":16, "sl":"7:17,6:16"}),
                false
            )
            .as_deref(),
            Some(expected.as_slice())
        );
    }

    #[test]
    fn hover_exit_and_stat_click_use_typed_locations() {
        let leave = b"\x08\0\xff\xff\0\xff\xff\0\0\x03\0\0\xff\xff\0\0\x02screen.map\0\x02icon-x=16;icon-y=16\0";
        assert_eq!(
            encode_mouse(8, None, "screen.map", &json!({"ix":16,"iy":16}), false).as_deref(),
            Some(leave.as_slice())
        );
        let stat =
            b"\x03\0\xff\xff\x01\0\0\0\0\x03\x02Status\0\x02screen.info\0\x02left=1;button=left\0";
        assert_eq!(
            encode_stat_click(1, 0, "Status", "screen.info", false).as_deref(),
            Some(stat.as_slice())
        );
        assert!(encode_stat_click(1, 0, "bad\0panel", "screen.info", false).is_none());
    }
}
