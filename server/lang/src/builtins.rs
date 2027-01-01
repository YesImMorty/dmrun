//! Declarative BYOND hierarchy and native declaration inventory.
//!
//! Native procs deliberately have no AST body. Their declarations are needed
//! for lookup, `..()`, verbs, source locations, and user overrides.

use crate::ast::StringLiteral;
use crate::constants::{Constant, Pop};
use crate::objtree::ObjectTreeBuilder;

pub const DM_VERSION: i32 = 516;
pub const DM_BUILD: i32 = 1694;

fn number(value: f32) -> Option<Constant> { Some(Constant::Float(value)) }
fn string(value: &str) -> Option<Constant> { Some(Constant::String(StringLiteral::cooked(value))) }
fn path(path: &str) -> Option<Constant> {
    Some(Constant::Prefab(Box::new(Pop {
        path: path.trim_matches('/').split('/').filter(|part| !part.is_empty()).map(str::to_owned).collect::<Vec<_>>().into_boxed_slice(),
        vars: Box::new([]),
    })))
}
fn parts(path: &str) -> Vec<&str> { path.split('/').filter(|part| !part.is_empty()).collect() }
fn ty(tree: &mut ObjectTreeBuilder, name: &str) { tree.add_builtin_type(&parts(name)); }
fn var(tree: &mut ObjectTreeBuilder, name: &str, value: Option<Constant>) {
    tree.add_builtin_var(&parts(name), value);
}
fn proc(tree: &mut ObjectTreeBuilder, name: &str) { tree.add_builtin_proc(&parts(name), &[]); }
fn proc_with(tree: &mut ObjectTreeBuilder, name: &str, params: &[&str]) {
    tree.add_builtin_proc(&parts(name), params);
}

/// Register all types, variables, constants and native entry points used by
/// the runtime. The order here is the order observed by `vars` and `initial`.
pub fn register_builtins(tree: &mut ObjectTreeBuilder) {
    register_constants(tree);
    register_global_procs(tree);
    register_core_types(tree);
    register_atoms(tree);
    register_world_and_client(tree);
    register_datums(tree);
}

pub(crate) const NUMBERS: &[(&str, i32)] = &[
    ("DM_VERSION", DM_VERSION), ("DM_BUILD", DM_BUILD), ("FALSE", 0), ("TRUE", 1),
    ("NORTH", 1), ("SOUTH", 2), ("EAST", 4), ("WEST", 8),
    ("NORTHEAST", 5), ("SOUTHEAST", 6), ("NORTHWEST", 9), ("SOUTHWEST", 10),
    ("UP", 16), ("DOWN", 32),
    ("SEEINVIS", 2), ("SEEMOBS", 4), ("SEEOBJS", 8), ("SEETURFS", 16),
    ("BLIND", 1), ("SEE_MOBS", 4), ("SEE_OBJS", 8), ("SEE_TURFS", 16),
    ("SEE_SELF", 32), ("SEE_INFRA", 64), ("SEE_PIXELS", 256), ("SEE_THRU", 512),
    ("SEE_BLACKNESS", 1024),
    ("NO_STEPS", 0), ("FORWARD_STEPS", 1), ("SLIDE_STEPS", 2), ("SYNC_STEPS", 3),
    ("MOB_PERSPECTIVE", 0), ("EYE_PERSPECTIVE", 1), ("EDGE_PERSPECTIVE", 2),
    ("LEGACY_MOVEMENT_MODE", 0), ("TILE_MOVEMENT_MODE", 1), ("PIXEL_MOVEMENT_MODE", 2),
    ("FLOAT_LAYER", -1), ("AREA_LAYER", 1), ("TURF_LAYER", 2), ("OBJ_LAYER", 3),
    ("MOB_LAYER", 4), ("FLY_LAYER", 5), ("EFFECTS_LAYER", 5000),
    ("TOPDOWN_LAYER", 10000), ("BACKGROUND_LAYER", 20000), ("FLOAT_PLANE", -32767),
    ("TOPDOWN_MAP", 0), ("ISOMETRIC_MAP", 1), ("SIDE_MAP", 2), ("TILED_ICON_MAP", 32768),
    ("MOUSE_INACTIVE_POINTER", 0), ("MOUSE_ACTIVE_POINTER", 1), ("MOUSE_DRAG_POINTER", 3),
    ("MOUSE_DROP_POINTER", 4), ("MOUSE_ARROW_POINTER", 5), ("MOUSE_CROSSHAIRS_POINTER", 6),
    ("MOUSE_HAND_POINTER", 7), ("MOUSE_LEFT_BUTTON", 1), ("MOUSE_RIGHT_BUTTON", 2),
    ("MOUSE_MIDDLE_BUTTON", 4), ("MOUSE_CTRL_KEY", 8), ("MOUSE_SHIFT_KEY", 16),
    ("MOUSE_ALT_KEY", 32),
    ("SOUND_MUTE", 1), ("SOUND_PAUSED", 2), ("SOUND_STREAM", 4), ("SOUND_UPDATE", 16),
    ("BLEND_DEFAULT", 0), ("BLEND_OVERLAY", 1), ("BLEND_ADD", 2), ("BLEND_SUBTRACT", 3),
    ("BLEND_MULTIPLY", 4), ("BLEND_INSET_OVERLAY", 5),
    ("MASK_INVERSE", 1), ("MASK_SWAP", 2), ("FILTER_COLOR_RGB", 0),
    ("FILTER_COLOR_HSV", 1), ("FILTER_COLOR_HSL", 2), ("FILTER_COLOR_HCY", 3),
    ("FILTER_OVERLAY", 1), ("FILTER_UNDERLAY", 2), ("WAVE_SIDEWAYS", 1),
    ("WAVE_BOUNDED", 2), ("OUTLINE_SHARP", 1), ("OUTLINE_SQUARE", 2),
    ("LONG_GLIDE", 1), ("RESET_COLOR", 2), ("RESET_ALPHA", 4), ("RESET_TRANSFORM", 8),
    ("NO_CLIENT_COLOR", 16), ("KEEP_TOGETHER", 32), ("KEEP_APART", 64),
    ("PLANE_MASTER", 128), ("TILE_BOUND", 256), ("PIXEL_SCALE", 512),
    ("PASS_MOUSE", 1024), ("TILE_MOVER", 2048),
    ("CONTROL_FREAK_ALL", 1), ("CONTROL_FREAK_SKIN", 2), ("CONTROL_FREAK_MACROS", 4),
    ("ICON_ADD", 0), ("ICON_SUBTRACT", 1), ("ICON_MULTIPLY", 2), ("ICON_OVERLAY", 3),
    ("ICON_AND", 4), ("ICON_OR", 5), ("ICON_UNDERLAY", 6),
    ("MATRIX_COPY", 0), ("MATRIX_MULTIPLY", 1), ("MATRIX_ADD", 2), ("MATRIX_SUBTRACT", 3),
    ("MATRIX_INVERT", 4), ("MATRIX_ROTATE", 5), ("MATRIX_SCALE", 6),
    ("MATRIX_TRANSLATE", 7), ("MATRIX_INTERPOLATE", 8), ("MATRIX_MODIFY", 128),
    ("LINEAR_EASING", 0), ("SINE_EASING", 1), ("CIRCULAR_EASING", 2),
    ("CUBIC_EASING", 3), ("BOUNCE_EASING", 4), ("ELASTIC_EASING", 5),
    ("BACK_EASING", 6), ("QUAD_EASING", 7), ("JUMP_EASING", 8),
    ("EASE_IN", 64), ("EASE_OUT", 128),
    ("ANIMATION_END_NOW", 1), ("ANIMATION_LINEAR_TRANSFORM", 2), ("ANIMATION_PARALLEL", 4),
    ("ANIMATION_SLICE", 8), ("ANIMATION_END_LOOP", 16), ("ANIMATION_RELATIVE", 256),
    ("ANIMATION_CONTINUE", 512),
    ("VIS_INHERIT_ICON", 1), ("VIS_INHERIT_ICON_STATE", 2), ("VIS_INHERIT_DIR", 4),
    ("VIS_INHERIT_LAYER", 8), ("VIS_INHERIT_PLANE", 16), ("VIS_INHERIT_ID", 32),
    ("VIS_UNDERLAY", 64), ("VIS_HIDE", 128),
    ("COLORSPACE_RGB", 0), ("COLORSPACE_HSV", 1), ("COLORSPACE_HSL", 2), ("COLORSPACE_HCY", 3),
    ("PROFILE_STOP", 1), ("PROFILE_CLEAR", 2), ("PROFILE_AVERAGE", 4),
    ("PROFILE_START", 0), ("PROFILE_REFRESH", 0), ("PROFILE_RESTART", 2),
    ("UNIFORM_RAND", 0), ("NORMAL_RAND", 1), ("LINEAR_RAND", 2), ("SQUARE_RAND", 3),
    ("JSON_PRETTY_PRINT", 1), ("JSON_STRICT", 1), ("JSON_ALLOW_COMMENTS", 2),
    ("DATABASE_OPEN", 0), ("DATABASE_CLOSE", 1), ("DATABASE_ERROR_CODE", 2),
    ("DATABASE_ERROR", 3), ("DATABASE_QUERY_CLEAR", 4), ("DATABASE_QUERY_ADD", 5),
    ("DATABASE_QUERY_EXEC", 8), ("DATABASE_QUERY_NEXT", 9), ("DATABASE_QUERY_ABORT", 10),
    ("DATABASE_QUERY_RESET", 11), ("DATABASE_QUERY_ROWS_AFFECTED", 12),
    ("DATABASE_ROW_COLUMN_NAMES", 16), ("DATABASE_ROW_COLUMN_VALUE", 17), ("DATABASE_ROW_LIST", 18),
];

pub(crate) const STRINGS: &[(&str, &str)] = &[
    ("MALE", "male"), ("FEMALE", "female"), ("NEUTER", "neuter"), ("PLURAL", "plural"),
    ("MS_WINDOWS", "MS Windows"), ("UNIX", "UNIX"),
];

fn register_constants(tree: &mut ObjectTreeBuilder) {
    for &(name, value) in NUMBERS {
        var(tree, &format!("var/const/{name}"), number(value as f32));
    }
    for &(name, value) in STRINGS { var(tree, &format!("var/const/{name}"), string(value)); }
    var(tree, "var/const/vars", None);
    var(tree, "var/static/world/world", None);
}

fn register_global_procs(tree: &mut ObjectTreeBuilder) {
    const PROCS_WITH_PARAMS: &[(&str, &[&str])] = &[
        ("abs", &["A"]),
        ("addtext", &["..."]),
        ("alert", &["Usr", "Message", "Title", "Button1", "Button2", "Button3"]),
        ("animate", &["Object", "..."]),
        ("arccos", &["X"]),
        ("arcsin", &["X"]),
        ("arctan", &["X", "Y"]),
        ("arglist", &["List"]),
        ("ascii2text", &["N"]),
        ("block", &["Start", "End"]),
        ("bounds", &["Ref", "Dist"]),
        ("bounds_dist", &["Ref", "Target"]),
        ("browse", &["User", "Body", "Options"]),
        ("browse_rsc", &["User", "File", "FileName"]),
        ("call", &["..."]),
        ("call_ext", &["Object", "ProcName"]),
        ("ceil", &["A"]),
        ("ckey", &["Key"]),
        ("ckeyEx", &["Text"]),
        ("clamp", &["Value", "Low", "High"]),
        ("cmptext", &["T1", "..."]),
        ("cmptextEx", &["T1", "..."]),
        ("copytext", &["T", "Start", "End"]),
        ("copytext_char", &["T", "Start", "End"]),
        ("cos", &["X"]),
        ("CRASH", &["msg"]),
        ("del", &["O"]),
        ("fcopy", &["Src", "Dst"]),
        ("fcopy_rsc", &["File"]),
        ("fdel", &["File"]),
        ("fexists", &["File"]),
        ("file", &["Path"]),
        ("file2text", &["File"]),
        ("filter", &["type", "..."]),
        ("findlasttext", &["Haystack", "Needle", "Start", "End"]),
        ("findlasttextEx", &["Haystack", "Needle", "Start", "End"]),
        ("findlasttext_char", &["Haystack", "Needle", "Start", "End"]),
        ("findlasttextEx_char", &["Haystack", "Needle", "Start", "End"]),
        ("findtext", &["Haystack", "Needle", "Start", "End"]),
        ("findtextEx", &["Haystack", "Needle", "Start", "End"]),
        ("findtext_char", &["Haystack", "Needle", "Start", "End"]),
        ("findtextEx_char", &["Haystack", "Needle", "Start", "End"]),
        ("flick", &["Icon", "Object"]),
        ("flist", &["Path"]),
        ("floor", &["A"]),
        ("fract", &["n"]),
        ("ftime", &["File", "IsCreationTime"]),
        ("ftp", &["User", "File", "FileName"]),
        ("generator", &["type", "A", "B", "rand"]),
        ("get_dir", &["Loc1", "Loc2"]),
        ("get_dist", &["Loc1", "Loc2"]),
        ("get_step", &["Ref", "Dir"]),
        ("get_step_away", &["Ref", "Trg", "Max"]),
        ("get_step_rand", &["Ref"]),
        ("get_step_to", &["Ref", "Trg", "Min"]),
        ("get_step_towards", &["Ref", "Trg"]),
        ("get_steps_to", &["Ref", "Trg", "Min"]),
        ("gradient", &["A", "index", "..."]),
        ("hascall", &["Object", "ProcName"]),
        ("hearers", &["Depth", "Center"]),
        ("html_decode", &["HtmlText"]),
        ("html_encode", &["PlainText"]),
        ("icon", &["icon", "icon_state", "dir", "frame", "moving"]),
        ("icon_states", &["Icon", "mode"]),
        ("image", &["icon", "loc", "icon_state", "layer", "dir", "pixel_x", "pixel_y"]),
        ("initial", &["v"]),
        ("input", &["Usr", "Message", "Title", "Default", "..."]),
        ("isarea", &["Loc1"]),
        ("isfile", &["File"]),
        ("isicon", &["Icon"]),
        ("isinf", &["n"]),
        ("islist", &["Object"]),
        ("isloc", &["Loc1"]),
        ("ismob", &["Loc1"]),
        ("ismovable", &["Loc1"]),
        ("isnan", &["n"]),
        ("isnull", &["Val"]),
        ("isnum", &["Val"]),
        ("isobj", &["Loc1"]),
        ("ispath", &["Val", "Type"]),
        ("ispointer", &["Value"]),
        ("issaved", &["v"]),
        ("istext", &["Val"]),
        ("isturf", &["Loc1"]),
        ("istype", &["Val", "Type"]),
        ("jointext", &["List", "Glue", "Start", "End"]),
        ("json_decode", &["JSON", "flags"]),
        ("json_encode", &["Value", "flags"]),
        ("length", &["E"]),
        ("length_char", &["E"]),
        ("lentext", &["T"]),
        ("lentext_char", &["T"]),
        ("lerp", &["A", "B", "factor"]),
        ("link", &["User", "Url"]),
        ("list", &["..."]),
        ("alist", &["..."]),
        ("list2params", &["List"]),
        ("load_ext", &["LibName", "FuncName"]),
        ("load_resource", &["File"]),
        ("locate", &["X", "Y", "Z"]),
        ("log", &["X", "Y"]),
        ("lowertext", &["T"]),
        ("matrix", &["..."]),
        ("max", &["A", "..."]),
        ("md5", &["T"]),
        ("min", &["A", "..."]),
        ("missile", &["Type", "Start", "End"]),
        ("nameof", &["Var"]),
        ("new", &["type", "..."]),
        ("newlist", &["..."]),
        ("noise_hash", &["..."]),
        ("nonspantext", &["Haystack", "Needles", "Start"]),
        ("nonspantext_char", &["Haystack", "Needles", "Start"]),
        ("num2text", &["N", "Digits", "Radix"]),
        ("obounds", &["Ref", "Dist"]),
        ("ohearers", &["Depth", "Center"]),
        ("orange", &["Dist", "Center"]),
        ("output", &["User", "Msg", "Control"]),
        ("oview", &["Dist", "Center"]),
        ("oviewers", &["Depth", "Center"]),
        ("params2list", &["Params"]),
        ("pick", &["..."]),
        ("pixloc", &["..."]),
        ("prob", &["P"]),
        ("rand", &["L", "H"]),
        ("rand_seed", &["Seed"]),
        ("range", &["Dist", "Center"]),
        ("ref", &["Object"]),
        ("refcount", &["Object"]),
        ("regex", &["pattern", "flags"]),
        ("REGEX_QUOTE", &["text"]),
        ("REGEX_QUOTE_REPLACEMENT", &["text"]),
        ("replacetext", &["Haystack", "Needle", "Replacement", "Start", "End"]),
        ("replacetextEx", &["Haystack", "Needle", "Replacement", "Start", "End"]),
        ("replacetext_char", &["Haystack", "Needle", "Replacement", "Start", "End"]),
        ("replacetextEx_char", &["Haystack", "Needle", "Replacement", "Start", "End"]),
        ("rgb", &["R", "G", "B", "A", "space"]),
        ("rgb2num", &["color", "space"]),
        ("roll", &["ndice", "sides"]),
        ("round", &["A", "B"]),
        ("run", &["User", "File"]),
        ("sha1", &["input"]),
        ("shell", &["command"]),
        ("shutdown", &["Addr", "Natural"]),
        ("sign", &["n"]),
        ("sin", &["X"]),
        ("sleep", &["Delay"]),
        ("sorttext", &["T1", "T2"]),
        ("sorttextEx", &["T1", "T2"]),
        ("sound", &["file", "repeat", "wait", "channel", "volume"]),
        ("spantext", &["Haystack", "Needles", "Start"]),
        ("spantext_char", &["Haystack", "Needles", "Start"]),
        ("splicetext", &["Text", "Start", "End", "Insert"]),
        ("splicetext_char", &["Text", "Start", "End", "Insert"]),
        ("splittext", &["Text", "Delimiter", "Start", "End", "IncludeEmpty"]),
        ("splittext_char", &["Text", "Delimiter", "Start", "End", "IncludeEmpty"]),
        ("sqrt", &["A"]),
        ("startup", &["Addr", "Natural"]),
        ("stat", &["Name", "Value"]),
        ("statpanel", &["Panel", "Name", "Value"]),
        ("step", &["Ref", "Dir", "Speed"]),
        ("step_away", &["Ref", "Trg", "Max", "Speed"]),
        ("step_rand", &["Ref", "Speed"]),
        ("step_to", &["Ref", "Trg", "Min", "Speed"]),
        ("step_towards", &["Ref", "Trg", "Speed"]),
        ("tan", &["X"]),
        ("text", &["FormatText", "..."]),
        ("text2ascii", &["T", "pos"]),
        ("text2ascii_char", &["T", "pos"]),
        ("text2file", &["Text", "File"]),
        ("text2num", &["T", "radix"]),
        ("text2path", &["T"]),
        ("time2text", &["timestamp", "format", "timezone"]),
        ("trimtext", &["Text"]),
        ("trunc", &["n"]),
        ("turn", &["Dir", "Angle"]),
        ("typesof", &["Item1", "..."]),
        ("uppertext", &["T"]),
        ("url_decode", &["UrlText"]),
        ("url_encode", &["PlainText", "format"]),
        ("values_cut_over", &["L", "max", "new_max"]),
        ("values_cut_under", &["L", "min", "new_min"]),
        ("values_dot", &["L1", "L2"]),
        ("values_product", &["L", "..."]),
        ("values_sum", &["L", "..."]),
        ("vector", &["..."]),
        ("view", &["Dist", "Center"]),
        ("viewers", &["Depth", "Center"]),
        ("walk", &["Ref", "Dir", "Lag", "Speed"]),
        ("walk_away", &["Ref", "Trg", "Max", "Lag", "Speed"]),
        ("walk_rand", &["Ref", "Lag", "Speed"]),
        ("walk_to", &["Ref", "Trg", "Min", "Lag", "Speed"]),
        ("walk_towards", &["Ref", "Trg", "Lag", "Speed"]),
        ("winclone", &["player", "window_name", "clone_name"]),
        ("winexists", &["player", "control_id"]),
        ("winget", &["player", "control_id", "params"]),
        ("winset", &["player", "control_id", "params"]),
        ("winshow", &["player", "window", "show"]),
    ];
    for &(name, params) in PROCS_WITH_PARAMS {
        proc_with(tree, name, params);
    }
    const EXTRA_PROCS: &[&str] = &[
        "astype", "bound_pixloc", "SpacemanDMM_unlint",
        "_dm_db_new_query", "_dm_db_execute", "_dm_db_next_row", "_dm_db_rows_affected", "_dm_db_row_count",
        "_dm_db_error_msg", "_dm_db_columns", "_dm_db_close", "_dm_db_new_con", "_dm_db_connect", "_dm_db_quote",
        "_dm_db_is_connected",
    ];
    for &name in EXTRA_PROCS { proc(tree, name); }
}

fn register_core_types(tree: &mut ObjectTreeBuilder) {
    for name in ["datum", "list", "alist", "savefile", "world", "client", "atom", "atom/movable", "area", "turf", "obj", "mob"] {
        ty(tree, name);
    }
    for name in ["type", "parent_type"] {
        var(tree, &format!("datum/var/const/{name}"), None);
        var(tree, &format!("list/var/const/{name}"), None);
        var(tree, &format!("alist/var/const/{name}"), None);
        var(tree, &format!("savefile/var/const/{name}"), None);
        var(tree, &format!("client/var/const/{name}"), None);
    }
    for owner in ["datum", "list", "alist", "savefile", "client"] {
        var(tree, &format!("{owner}/var/tag"), None);
        var(tree, &format!("{owner}/var/const/list/vars"), None);
    }
    proc(tree, "datum/New");
    proc(tree, "datum/Del");
    proc_with(tree, "datum/Read", &["F"]);
    proc_with(tree, "datum/Write", &["F"]);
    proc_with(tree, "datum/Topic", &["href", "href_list"]);
    for owner in ["list", "alist"] {
        var(tree, &format!("{owner}/var/len"), None);
        proc_with(tree, &format!("{owner}/Add"), &["Item1", "..."]);
        proc_with(tree, &format!("{owner}/Copy"), &["Start", "End"]);
        proc_with(tree, &format!("{owner}/Cut"), &["Start", "End"]);
        proc_with(tree, &format!("{owner}/Find"), &["Elem", "Start", "End"]);
        proc_with(tree, &format!("{owner}/Insert"), &["Index", "Item1", "..."]);
        proc_with(tree, &format!("{owner}/Join"), &["Glue", "Start", "End"]);
        proc_with(tree, &format!("{owner}/Remove"), &["Item1", "..."]);
        proc_with(tree, &format!("{owner}/RemoveAll"), &["Item1", "..."]);
        proc_with(tree, &format!("{owner}/Splice"), &["Start", "End", "Item1", "..."]);
        proc_with(tree, &format!("{owner}/Swap"), &["Index1", "Index2"]);
    }
    proc_with(tree, "savefile/New", &["filename", "timeout"]);
    proc(tree, "savefile/Del");
    for name in ["cd", "dir", "eof", "name", "byond_build", "byond_version"] {
        var(tree, &format!("savefile/var/{name}"), None);
    }
    proc_with(tree, "savefile/ExportText", &["path", "file"]);
    proc(tree, "savefile/Flush");
    proc_with(tree, "savefile/ImportText", &["path", "source"]);
    proc_with(tree, "savefile/Lock", &["timeout"]);
    proc(tree, "savefile/Unlock");
}

fn register_atoms(tree: &mut ObjectTreeBuilder) {
    var(tree, "atom/var/const/parent_type", path("/datum"));
    var(tree, "area/var/const/parent_type", path("/atom"));
    var(tree, "turf/var/const/parent_type", path("/atom"));
    var(tree, "obj/var/const/parent_type", path("/atom/movable"));
    var(tree, "mob/var/const/parent_type", path("/atom/movable"));

    const ATOM_NULL: &[&str] = &[
        "appearance", "bounds", "color", "list/atom/contents", "desc", "icon/icon", "icon_state", "tmp/atom/loc", "maptext",
        "mouse_over_pointer", "mouse_drag_pointer", "name", "tmp/list/overlays", "pixloc/pixloc", "render_source", "render_target",
        "suffix", "text", "matrix/transform", "tmp/list/underlays", "tmp/list/verbs", "list/filters",
        "list/vis_contents", "tmp/list/vis_locs",
    ];
    for name in ATOM_NULL { var(tree, &format!("atom/var/{name}"), None); }
    const ATOM_NUMBERS: &[(&str, f32)] = &[
        ("alpha", 255.0), ("appearance_flags", 0.0), ("blend_mode", 0.0), ("density", 0.0),
        ("dir", 2.0), ("invisibility", 0.0), ("infra_luminosity", 0.0), ("layer", 2.0),
        ("luminosity", 0.0), ("maptext_width", 32.0), ("maptext_height", 32.0), ("maptext_x", 0.0),
        ("maptext_y", 0.0), ("mouse_drop_pointer", 1.0), ("mouse_drop_zone", 0.0), ("mouse_opacity", 1.0),
        ("opacity", 0.0), ("pixel_x", 0.0), ("pixel_y", 0.0), ("pixel_w", 0.0), ("pixel_z", 0.0),
        ("plane", 0.0), ("vis_flags", 0.0), ("icon_w", 0.0), ("icon_z", 0.0), ("x", 0.0), ("y", 0.0), ("z", 0.0),
    ];
    for &(name, value) in ATOM_NUMBERS { var(tree, &format!("atom/var/{name}"), number(value)); }
    var(tree, "atom/var/gender", string("neuter"));
    proc_with(tree, "atom/Click", &["location", "control", "params"]);
    proc_with(tree, "atom/Cross", &["O"]);
    proc_with(tree, "atom/Crossed", &["O", "oldloc"]);
    proc_with(tree, "atom/DblClick", &["location", "control", "params"]);
    proc_with(tree, "atom/Enter", &["O", "oldloc"]);
    proc_with(tree, "atom/Entered", &["Obj", "OldLoc"]);
    proc_with(tree, "atom/Exit", &["O", "newloc"]);
    proc_with(tree, "atom/Exited", &["Obj", "newloc"]);
    proc_with(tree, "atom/MouseDown", &["location", "control", "params"]);
    proc_with(tree, "atom/MouseDrag", &["over_object", "src_location", "over_location", "src_control", "over_control", "params"]);
    proc_with(tree, "atom/MouseDrop", &["over_object", "src_location", "over_location", "src_control", "over_control", "params"]);
    proc_with(tree, "atom/MouseEntered", &["location", "control", "params"]);
    proc_with(tree, "atom/MouseExited", &["location", "control", "params"]);
    proc_with(tree, "atom/MouseMove", &["location", "control", "params"]);
    proc_with(tree, "atom/MouseUp", &["location", "control", "params"]);
    proc_with(tree, "atom/MouseWheel", &["delta_x", "delta_y", "location", "control", "params"]);
    proc_with(tree, "atom/New", &["loc"]);
    proc(tree, "atom/Stat");
    proc_with(tree, "atom/Uncross", &["O"]);
    proc_with(tree, "atom/Uncrossed", &["O"]);
    const MOVABLE_NULL: &[&str] = &["tmp/list/locs", "screen_loc", "particles/particles"];
    for name in MOVABLE_NULL { var(tree, &format!("atom/movable/var/{name}"), None); }
    const MOVABLE_NUMBERS: &[(&str, f32)] = &[
        ("animate_movement", 1.0), ("bound_x", 0.0), ("bound_y", 0.0), ("bound_width", 32.0),
        ("bound_height", 32.0), ("glide_size", 0.0), ("step_size", 32.0), ("step_x", 0.0), ("step_y", 0.0),
    ];
    for &(name, value) in MOVABLE_NUMBERS { var(tree, &format!("atom/movable/var/{name}"), number(value)); }
    var(tree, "atom/movable/layer", number(3.0));
    proc_with(tree, "atom/movable/Move", &["NewLoc", "Dir", "step_x", "step_y"]);
    proc_with(tree, "atom/movable/Cross", &["O"]);
    proc_with(tree, "atom/movable/Bump", &["Obstacle"]);

    var(tree, "area/layer", number(1.0));
    var(tree, "area/luminosity", number(1.0));
    var(tree, "turf/layer", number(2.0));
    var(tree, "obj/layer", number(3.0));
    var(tree, "mob/layer", number(4.0));
    var(tree, "mob/density", number(1.0));
    for name in ["tmp/ckey", "tmp/client/client", "list/group", "key"] {
        var(tree, &format!("mob/var/{name}"), None);
    }
    var(tree, "mob/var/see_infrared", number(0.0));
    var(tree, "mob/var/see_in_dark", number(2.0));
    var(tree, "mob/var/see_invisible", number(0.0));
    var(tree, "mob/var/sight", number(0.0));
    for name in ["Login", "Logout", "New", "Del", "Topic"] {
        proc(tree, &format!("mob/{name}"));
    }
}

fn register_world_and_client(tree: &mut ObjectTreeBuilder) {
    for name in ["address", "area", "contents", "cpu", "executor", "host", "hub", "hub_password", "internet_address",
        "log", "map_cpu", "maxx", "maxy", "maxz", "mob", "params", "port", "realtime", "reachable", "status",
        "system_type", "tick_usage", "time", "timeofday", "timezone", "turf", "url"] {
        var(tree, &format!("world/var/{name}"), None);
    }
    const WORLD_NUMBERS: &[(&str, f32)] = &[
        ("byond_build", DM_BUILD as f32), ("byond_version", DM_VERSION as f32), ("cache_lifespan", 30.0), ("fps", 10.0),
        ("game_state", 0.0), ("icon_size", 32.0), ("loop_checks", 1.0), ("map_format", 0.0),
        ("sleep_offline", 0.0), ("tick_lag", 1.0), ("version", 0.0), ("view", 5.0), ("visibility", 1.0),
        ("movement_mode", 0.0),
    ];
    for &(name, value) in WORLD_NUMBERS { var(tree, &format!("world/var/{name}"), number(value)); }
    var(tree, "world/var/name", string("byond"));
    var(tree, "world/var/area/area", path("/area"));
    var(tree, "world/var/mob/mob", path("/mob"));
    var(tree, "world/var/turf/turf", path("/turf"));
    var(tree, "world/var/const/list/vars", None);
    for name in ["New", "Del", "Topic", "Error", "AddCredits", "ClearMedal", "Export", "GetConfig", "GetCredits",
        "GetMedal", "GetScores", "Import", "IsBanned", "IsSubscribed", "OpenPort", "PayCredits", "Profile", "Reboot",
        "Repop", "SetConfig", "SetMedal", "SetScores", "Tick"] {
        proc(tree, &format!("world/{name}"));
    }

    const CLIENT_NULL: &[&str] = &[
        "address", "bounds", "bound_x", "bound_y", "bound_width", "bound_height", "byond_version",
        "byond_build", "CGI", "ckey", "color", "command_text", "connection", "computer_id", "edge_limit", "eye", "gender",
        "list/images", "inactivity", "key", "lazy_eye", "mob/mob", "mouse_pointer_icon", "list/screen", "script", "statobj", "statpanel",
        "timezone", "list/verbs", "view", "virtual_eye",
    ];
    for name in CLIENT_NULL { var(tree, &format!("client/var/{name}"), None); }
    const CLIENT_NUMBERS: &[(&str, f32)] = &[
        // BYOND /client.dir defaults to NORTH (1) (screen-up direction), unlike /atom.dir = SOUTH (2).
        ("authenticate", 1.0), ("control_freak", 0.0), ("dir", 1.0), ("fps", 0.0), ("glide_size", 0.0), ("perspective", 0.0),
        ("pixel_x", 0.0), ("pixel_y", 0.0), ("pixel_w", 0.0), ("pixel_z", 0.0), ("preload_rsc", 1.0),
        ("show_map", 1.0), ("show_popup_menus", 1.0), ("show_verb_panel", 1.0), ("tick_lag", 0.0),
    ];
    for &(name, value) in CLIENT_NUMBERS { var(tree, &format!("client/var/{name}"), number(value)); }
    var(tree, "client/var/default_verb_category", string("Commands"));
    for name in ["New", "Del", "Topic", "AllowUpload", "Center", "CheckPassport", "Click", "Command", "DblClick", "East",
        "Export", "GetAPI", "Import", "IsByondMember", "MouseDown", "MouseDrag", "MouseDrop", "MouseEntered", "MouseExited",
        "MouseMove", "MouseUp", "MouseWheel", "Move", "North", "Northeast", "Northwest", "SendPage", "SetAPI", "South",
        "Southeast", "Southwest", "Stat", "West", "MeasureText", "SoundQuery", "RenderIcon"] {
        proc(tree, &format!("client/{name}"));
    }
}

fn register_datums(tree: &mut ObjectTreeBuilder) {
    for name in ["image", "icon", "mutable_appearance", "matrix", "vector", "sound", "generator", "dm_filter", "exception",
        "callee", "pixloc", "particles", "database", "database/query", "regex", "procpath", "verb"] {
        ty(tree, name);
    }

    const IMAGE_NULL: &[&str] = &[
        "icon/icon", "icon_state", "color", "name", "desc", "matrix/transform", "maptext",
        "render_source", "render_target",
        "screen_loc", "gender", "suffix", "list/overlays", "list/underlays", "appearance", "text", "atom/loc", "x", "y", "z",
        "list/vis_contents", "list/filters", "mouse_drag_pointer", "mouse_drop_pointer",
        "mouse_over_pointer", "verbs", "vis_flags", "icon_w", "icon_z",
    ];
    for name in IMAGE_NULL { var(tree, &format!("image/var/{name}"), None); }
    const IMAGE_NUMBERS: &[(&str, f32)] = &[
        ("layer", -1.0), ("plane", -32767.0), ("dir", 2.0), ("alpha", 255.0), ("pixel_x", 0.0), ("pixel_y", 0.0),
        ("pixel_w", 0.0), ("pixel_z", 0.0), ("appearance_flags", 0.0), ("blend_mode", 0.0), ("invisibility", 0.0),
        ("maptext_width", 32.0), ("maptext_height", 32.0), ("mouse_opacity", 1.0), ("override", 0.0),
        ("maptext_x", 0.0), ("maptext_y", 0.0), ("animate_movement", 1.0), ("luminosity", 0.0), ("mouse_drop_zone", 0.0),
        ("opacity", 0.0), ("density", 0.0), ("glide_size", 0.0), ("infra_luminosity", 0.0),
    ];
    for &(name, value) in IMAGE_NUMBERS { var(tree, &format!("image/var/{name}"), number(value)); }
    proc_with(tree, "image/New", &["icon", "loc", "icon_state", "layer", "dir"]);
    var(tree, "mutable_appearance/var/const/parent_type", path("/image"));
    var(tree, "mutable_appearance/plane", number(0.0));
    var(tree, "mutable_appearance/vis_flags", number(0.0));
    proc(tree, "mutable_appearance/New");

    for &(name, value) in &[("a", 1.0), ("b", 0.0), ("c", 0.0), ("d", 0.0), ("e", 1.0), ("f", 0.0)] {
        var(tree, &format!("matrix/var/{name}"), number(value));
    }
    proc(tree, "matrix/New");
    proc_with(tree, "matrix/proc/Multiply", &["m"]);
    proc_with(tree, "matrix/proc/Add", &["m"]);
    proc_with(tree, "matrix/proc/Subtract", &["m"]);
    proc(tree, "matrix/proc/Invert");
    proc_with(tree, "matrix/proc/Turn", &["angle"]);
    proc_with(tree, "matrix/proc/Scale", &["x", "y"]);
    proc_with(tree, "matrix/proc/Translate", &["x", "y"]);
    proc_with(tree, "matrix/proc/Interpolate", &["Matrix2", "t"]);
    proc_with(tree, "icon/New", &["icon", "icon_state", "dir", "frame", "moving"]);
    proc_with(tree, "icon/proc/Blend", &["icon", "function", "x", "y"]);
    proc_with(tree, "icon/proc/Crop", &["x1", "y1", "x2", "y2"]);
    proc_with(tree, "icon/proc/DrawBox", &["rgb", "x1", "y1", "x2", "y2"]);
    proc_with(tree, "icon/proc/Flip", &["dir"]);
    proc_with(tree, "icon/proc/GetPixel", &["x", "y", "icon_state", "dir", "frame", "moving"]);
    proc(tree, "icon/proc/Width");
    proc(tree, "icon/proc/Height");
    proc(tree, "icon/proc/Size");
    proc_with(tree, "icon/proc/IconStates", &["mode"]);
    proc_with(tree, "icon/proc/Insert", &["new_icon", "icon_state", "dir", "frame", "moving", "delay"]);
    proc_with(tree, "icon/proc/MapColors", &["..."]);
    proc_with(tree, "icon/proc/Scale", &["width", "height"]);
    proc_with(tree, "icon/proc/SetIntensity", &["r", "g", "b"]);
    proc_with(tree, "icon/proc/Shift", &["dir", "offset", "wrap"]);
    proc_with(tree, "icon/proc/SwapColor", &["old_rgb", "new_rgb"]);
    proc_with(tree, "icon/proc/Turn", &["angle"]);
    for name in ["name", "desc", "file", "line"] { var(tree, &format!("exception/var/{name}"), None); }
    proc_with(tree, "exception/New", &["name", "file", "line"]);

    for name in ["file", "repeat", "wait", "channel", "echo", "params", "pitch", "tmp/atom/atom", "transform", "offset"] {
        var(tree, &format!("sound/var/{name}"), None);
    }
    const SOUND_NUMBERS: &[(&str, f32)] = &[
        ("frequency", 0.0), ("pan", 0.0), ("volume", 100.0), ("priority", 0.0), ("status", 0.0),
        ("environment", -1.0), ("x", 0.0), ("y", 0.0), ("z", 0.0), ("falloff", 1.0), ("len", 0.0),
    ];
    for &(name, value) in SOUND_NUMBERS { var(tree, &format!("sound/var/{name}"), number(value)); }
    proc_with(tree, "sound/New", &["file", "repeat", "wait", "channel", "volume"]);

    for name in ["name", "flags", "text", "match", "group", "index", "next"] { var(tree, &format!("regex/var/{name}"), None); }
    proc_with(tree, "regex/New", &["pattern", "flags"]);
    proc_with(tree, "regex/proc/Find", &["haystack", "start", "end"]);
    proc_with(tree, "regex/proc/Replace", &["haystack", "replacement", "start", "end"]);
    proc_with(tree, "regex/proc/Find_char", &["haystack", "start", "end"]);
    proc_with(tree, "regex/proc/Replace_char", &["haystack", "replacement", "start", "end"]);
    var(tree, "database/var/_binobj", None);
    proc(tree, "database/New");
    for name in ["Close", "Error", "ErrorMsg", "Open"] { proc(tree, &format!("database/proc/{name}")); }
    var(tree, "database/query/var/database/database", None);
    proc(tree, "database/query/New");
    for name in ["Add", "Clear", "Columns", "Execute", "GetColumn", "GetRowData", "NextRow",
        "Reset", "RowsAffected"] {
        proc(tree, &format!("database/query/proc/{name}"));
    }

    const FILTER_VARS: &[&str] = &["type", "x", "y", "icon", "render_source", "flags", "size", "threshold", "offset",
        "alpha", "color", "space", "transform", "blend_mode", "density", "factor", "repeat", "radius", "falloff", "name"];
    for name in FILTER_VARS { var(tree, &format!("dm_filter/var/{name}"), None); }
    var(tree, "generator/var/_binobj", None);
    proc(tree, "generator/proc/Rand");
    proc_with(tree, "generator/proc/Turn", &["a"]);

    const PARTICLE_NUMBERS: &[(&str, f32)] = &[
        ("width", 100.0), ("height", 100.0), ("spawning", 1.0), ("count", 100.0),
        ("bound1", -1000.0), ("bound2", 1000.0),
    ];
    for &(name, value) in PARTICLE_NUMBERS { var(tree, &format!("particles/var/{name}"), number(value)); }
    const PARTICLE_NULL: &[&str] = &["gravity", "gradient",
        "transform", "lifespan", "fade", "fadein", "position", "velocity", "color", "color_change", "friction", "icon",
        "icon_state", "scale", "grow", "rotation", "spin", "drift"];
    for name in PARTICLE_NULL { var(tree, &format!("particles/var/{name}"), None); }

    for name in ["args", "caller", "category", "desc", "file", "name", "line", "proc", "src", "type", "usr"] {
        var(tree, &format!("callee/var/{name}"), None);
    }
    for name in ["atom/loc", "step_x", "step_y", "x", "y", "z"] { var(tree, &format!("pixloc/var/{name}"), None); }
    for name in ["len", "size", "x", "y", "z"] { var(tree, &format!("vector/var/{name}"), None); }
    proc_with(tree, "vector/Cross", &["v"]);
    proc_with(tree, "vector/Dot", &["v"]);
    proc_with(tree, "vector/Interpolate", &["v", "t"]);
    proc(tree, "vector/Normalize");
    proc_with(tree, "vector/Turn", &["angle"]);
    for owner in ["procpath", "verb"] {
        for name in ["name", "desc", "category", "hidden", "src", "type"] {
            var(tree, &format!("{owner}/var/{name}"), None);
        }
    }
}
