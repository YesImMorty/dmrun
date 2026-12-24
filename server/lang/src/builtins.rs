//! Declarative BYOND hierarchy and native declaration inventory.
//!
//! Native procs deliberately have no AST body. Their declarations are needed
//! for lookup, `..()`, verbs, source locations, and user overrides.

use crate::ast::StringLiteral;
use crate::constants::{Constant, Pop};
use crate::objtree::ObjectTreeBuilder;

pub const DM_VERSION: i32 = 516;
pub const DM_BUILD: i32 = 1689;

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

fn register_constants(tree: &mut ObjectTreeBuilder) {
    const NUMBERS: &[(&str, f32)] = &[
        ("DM_VERSION", DM_VERSION as f32), ("DM_BUILD", DM_BUILD as f32), ("FALSE", 0.0), ("TRUE", 1.0),
        ("NORTH", 1.0), ("SOUTH", 2.0), ("EAST", 4.0), ("WEST", 8.0),
        ("NORTHEAST", 5.0), ("SOUTHEAST", 6.0), ("NORTHWEST", 9.0), ("SOUTHWEST", 10.0),
        ("UP", 16.0), ("DOWN", 32.0),
        ("SEEINVIS", 2.0), ("SEEMOBS", 4.0), ("SEEOBJS", 8.0), ("SEETURFS", 16.0),
        ("BLIND", 1.0), ("SEE_MOBS", 4.0), ("SEE_OBJS", 8.0), ("SEE_TURFS", 16.0),
        ("SEE_SELF", 32.0), ("SEE_INFRA", 64.0), ("SEE_PIXELS", 256.0), ("SEE_THRU", 512.0),
        ("SEE_BLACKNESS", 1024.0),
        ("NO_STEPS", 0.0), ("FORWARD_STEPS", 1.0), ("SLIDE_STEPS", 2.0), ("SYNC_STEPS", 3.0),
        ("MOB_PERSPECTIVE", 0.0), ("EYE_PERSPECTIVE", 1.0), ("EDGE_PERSPECTIVE", 2.0),
        ("LEGACY_MOVEMENT_MODE", 0.0), ("TILE_MOVEMENT_MODE", 1.0), ("PIXEL_MOVEMENT_MODE", 2.0),
        ("FLOAT_LAYER", -1.0), ("AREA_LAYER", 1.0), ("TURF_LAYER", 2.0), ("OBJ_LAYER", 3.0),
        ("MOB_LAYER", 4.0), ("FLY_LAYER", 5.0), ("EFFECTS_LAYER", 5000.0),
        ("TOPDOWN_LAYER", 10000.0), ("BACKGROUND_LAYER", 20000.0), ("FLOAT_PLANE", -32767.0),
        ("TOPDOWN_MAP", 0.0), ("ISOMETRIC_MAP", 1.0), ("SIDE_MAP", 2.0), ("TILED_ICON_MAP", 32768.0),
        ("MOUSE_INACTIVE_POINTER", 0.0), ("MOUSE_ACTIVE_POINTER", 1.0), ("MOUSE_DRAG_POINTER", 3.0),
        ("MOUSE_DROP_POINTER", 4.0), ("MOUSE_ARROW_POINTER", 5.0), ("MOUSE_CROSSHAIRS_POINTER", 6.0),
        ("MOUSE_HAND_POINTER", 7.0), ("MOUSE_LEFT_BUTTON", 1.0), ("MOUSE_RIGHT_BUTTON", 2.0),
        ("MOUSE_MIDDLE_BUTTON", 4.0), ("MOUSE_CTRL_KEY", 8.0), ("MOUSE_SHIFT_KEY", 16.0),
        ("MOUSE_ALT_KEY", 32.0),
        ("SOUND_MUTE", 1.0), ("SOUND_PAUSED", 2.0), ("SOUND_STREAM", 4.0), ("SOUND_UPDATE", 16.0),
        ("BLEND_DEFAULT", 0.0), ("BLEND_OVERLAY", 1.0), ("BLEND_ADD", 2.0), ("BLEND_SUBTRACT", 3.0),
        ("BLEND_MULTIPLY", 4.0), ("BLEND_INSET_OVERLAY", 5.0),
        ("MASK_INVERSE", 1.0), ("MASK_SWAP", 2.0), ("FILTER_COLOR_RGB", 0.0),
        ("FILTER_COLOR_HSV", 1.0), ("FILTER_COLOR_HSL", 2.0), ("FILTER_COLOR_HCY", 3.0),
        ("FILTER_OVERLAY", 1.0), ("FILTER_UNDERLAY", 2.0), ("WAVE_SIDEWAYS", 1.0),
        ("WAVE_BOUNDED", 2.0), ("OUTLINE_SHARP", 1.0), ("OUTLINE_SQUARE", 2.0),
        ("LONG_GLIDE", 1.0), ("RESET_COLOR", 2.0), ("RESET_ALPHA", 4.0), ("RESET_TRANSFORM", 8.0),
        ("NO_CLIENT_COLOR", 16.0), ("KEEP_TOGETHER", 32.0), ("KEEP_APART", 64.0),
        ("PLANE_MASTER", 128.0), ("TILE_BOUND", 256.0), ("PIXEL_SCALE", 512.0),
        ("PASS_MOUSE", 1024.0), ("TILE_MOVER", 2048.0),
        ("CONTROL_FREAK_ALL", 1.0), ("CONTROL_FREAK_SKIN", 2.0), ("CONTROL_FREAK_MACROS", 4.0),
        ("ICON_ADD", 0.0), ("ICON_SUBTRACT", 1.0), ("ICON_MULTIPLY", 2.0), ("ICON_OVERLAY", 3.0),
        ("ICON_AND", 4.0), ("ICON_OR", 5.0), ("ICON_UNDERLAY", 6.0),
        ("MATRIX_COPY", 0.0), ("MATRIX_MULTIPLY", 1.0), ("MATRIX_ADD", 2.0), ("MATRIX_SUBTRACT", 3.0),
        ("MATRIX_INVERT", 4.0), ("MATRIX_ROTATE", 5.0), ("MATRIX_SCALE", 6.0),
        ("MATRIX_TRANSLATE", 7.0), ("MATRIX_INTERPOLATE", 8.0), ("MATRIX_MODIFY", 128.0),
        ("LINEAR_EASING", 0.0), ("SINE_EASING", 1.0), ("CIRCULAR_EASING", 2.0),
        ("CUBIC_EASING", 3.0), ("BOUNCE_EASING", 4.0), ("ELASTIC_EASING", 5.0),
        ("BACK_EASING", 6.0), ("QUAD_EASING", 7.0), ("JUMP_EASING", 8.0),
        ("EASE_IN", 64.0), ("EASE_OUT", 128.0),
        ("ANIMATION_END_NOW", 1.0), ("ANIMATION_LINEAR_TRANSFORM", 2.0), ("ANIMATION_PARALLEL", 4.0),
        ("ANIMATION_SLICE", 8.0), ("ANIMATION_END_LOOP", 16.0), ("ANIMATION_RELATIVE", 256.0),
        ("ANIMATION_CONTINUE", 512.0),
        ("VIS_INHERIT_ICON", 1.0), ("VIS_INHERIT_ICON_STATE", 2.0), ("VIS_INHERIT_DIR", 4.0),
        ("VIS_INHERIT_LAYER", 8.0), ("VIS_INHERIT_PLANE", 16.0), ("VIS_INHERIT_ID", 32.0),
        ("VIS_UNDERLAY", 64.0), ("VIS_HIDE", 128.0),
        ("COLORSPACE_RGB", 0.0), ("COLORSPACE_HSV", 1.0), ("COLORSPACE_HSL", 2.0), ("COLORSPACE_HCY", 3.0),
        ("PROFILE_STOP", 1.0), ("PROFILE_CLEAR", 2.0), ("PROFILE_AVERAGE", 4.0),
        ("PROFILE_START", 0.0), ("PROFILE_REFRESH", 0.0), ("PROFILE_RESTART", 2.0),
        ("UNIFORM_RAND", 0.0), ("NORMAL_RAND", 1.0), ("LINEAR_RAND", 2.0), ("SQUARE_RAND", 3.0),
        ("JSON_PRETTY_PRINT", 1.0), ("JSON_STRICT", 1.0), ("JSON_ALLOW_COMMENTS", 2.0),
        ("DATABASE_OPEN", 0.0), ("DATABASE_CLOSE", 1.0), ("DATABASE_ERROR_CODE", 2.0),
        ("DATABASE_ERROR", 3.0), ("DATABASE_QUERY_CLEAR", 4.0), ("DATABASE_QUERY_ADD", 5.0),
        ("DATABASE_QUERY_EXEC", 8.0), ("DATABASE_QUERY_NEXT", 9.0), ("DATABASE_QUERY_ABORT", 10.0),
        ("DATABASE_QUERY_RESET", 11.0), ("DATABASE_QUERY_ROWS_AFFECTED", 12.0),
        ("DATABASE_ROW_COLUMN_NAMES", 16.0), ("DATABASE_ROW_COLUMN_VALUE", 17.0), ("DATABASE_ROW_LIST", 18.0),
    ];
    for &(name, value) in NUMBERS {
        var(tree, &format!("var/const/{name}"), number(value));
    }
    const STRINGS: &[(&str, &str)] = &[
        ("MALE", "male"), ("FEMALE", "female"), ("NEUTER", "neuter"), ("PLURAL", "plural"),
        ("MS_WINDOWS", "MS Windows"), ("UNIX", "UNIX"),
    ];
    for &(name, value) in STRINGS { var(tree, &format!("var/const/{name}"), string(value)); }
    var(tree, "var/const/vars", None);
    var(tree, "var/static/world/world", None);
}

fn register_global_procs(tree: &mut ObjectTreeBuilder) {
    const PROCS: &[&str] = &[
        "abs", "addtext", "alert", "animate", "arccos", "arcsin", "arctan", "arglist", "ascii2text",
        "astype", "block", "bound_pixloc", "bounds", "bounds_dist", "browse", "browse_rsc", "call",
        "call_ext", "ceil", "ckey", "ckeyEx", "clamp", "cmptext", "cmptextEx", "copytext", "copytext_char",
        "cos", "CRASH", "del", "fcopy", "fcopy_rsc", "fdel", "fexists", "file", "file2text", "filter",
        "findlasttext", "findlasttextEx", "findlasttext_char", "findlasttextEx_char", "findtext", "findtextEx",
        "findtext_char", "findtextEx_char", "flick", "flist", "floor", "fract", "ftime", "ftp", "generator",
        "get_dir", "get_dist", "get_step", "get_step_away", "get_step_rand", "get_step_to", "get_step_towards",
        "get_steps_to", "gradient", "hascall", "hearers", "html_decode", "html_encode", "icon", "icon_states",
        "image", "initial", "input", "isarea", "isfile", "isicon", "isinf", "islist", "isloc", "ismob", "ismovable",
        "isnan", "isnull", "isnum", "isobj", "ispath", "ispointer", "issaved", "istext", "isturf", "istype",
        "jointext", "json_decode", "json_encode", "length", "length_char", "lentext", "lentext_char", "lerp", "link", "list",
        "alist", "list2params", "load_ext", "load_resource", "locate", "log", "lowertext", "matrix", "max", "md5",
        "min", "missile", "nameof", "new", "newlist", "noise_hash", "nonspantext", "nonspantext_char", "num2text",
        "obounds", "ohearers", "orange", "output", "oview", "oviewers", "params2list", "pick", "pixloc", "prob",
        "rand", "rand_seed", "range", "ref", "refcount", "regex", "REGEX_QUOTE", "REGEX_QUOTE_REPLACEMENT",
        "replacetext", "replacetextEx", "replacetext_char", "replacetextEx_char", "rgb", "rgb2num", "roll", "round",
        "run", "sha1", "shell", "shutdown", "sign", "sin", "sleep", "sorttext", "sorttextEx", "sound", "spantext",
        "spantext_char", "splicetext", "splicetext_char", "splittext", "splittext_char", "sqrt", "startup", "stat",
        "statpanel", "step", "step_away", "step_rand", "step_to", "step_towards", "tan", "text", "text2ascii",
        "text2ascii_char", "text2file", "text2num", "text2path", "time2text", "trimtext", "trunc", "turn", "typesof",
        "uppertext", "url_decode", "url_encode", "values_cut_over", "values_cut_under", "values_dot", "values_product",
        "values_sum", "vector", "view", "viewers", "walk", "walk_away", "walk_rand", "walk_to", "walk_towards",
        "winclone", "winexists", "winget", "winset", "winshow", "SpacemanDMM_unlint",
        "_dm_db_new_query", "_dm_db_execute", "_dm_db_next_row", "_dm_db_rows_affected", "_dm_db_row_count",
        "_dm_db_error_msg", "_dm_db_columns", "_dm_db_close", "_dm_db_new_con", "_dm_db_connect", "_dm_db_quote",
        "_dm_db_is_connected",
    ];
    for &name in PROCS { proc(tree, &format!("proc/{name}")); }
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
    for name in ["New", "Del", "Read", "Write", "Topic"] { proc(tree, &format!("datum/proc/{name}")); }
    for owner in ["list", "alist"] {
        var(tree, &format!("{owner}/var/len"), None);
        for name in ["Add", "Copy", "Cut", "Find", "Insert", "Join", "Remove", "RemoveAll", "Splice", "Swap"] {
            proc(tree, &format!("{owner}/proc/{name}"));
        }
    }
    for name in ["New", "Del"] { proc(tree, &format!("savefile/proc/{name}")); }
    for name in ["cd", "dir", "eof", "name", "byond_build", "byond_version"] {
        var(tree, &format!("savefile/var/{name}"), None);
    }
    for name in ["ExportText", "Flush", "ImportText", "Lock", "Unlock"] {
        proc(tree, &format!("savefile/proc/{name}"));
    }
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
    ];
    for name in ATOM_NULL { var(tree, &format!("atom/var/{name}"), None); }
    const ATOM_NUMBERS: &[(&str, f32)] = &[
        ("alpha", 255.0), ("appearance_flags", 0.0), ("blend_mode", 0.0), ("density", 0.0),
        ("dir", 2.0), ("invisibility", 0.0), ("infra_luminosity", 0.0), ("layer", 1.0),
        ("luminosity", 0.0), ("maptext_width", 32.0), ("maptext_height", 32.0), ("maptext_x", 0.0),
        ("maptext_y", 0.0), ("mouse_drop_pointer", 1.0), ("mouse_drop_zone", 0.0), ("mouse_opacity", 1.0),
        ("opacity", 0.0), ("pixel_x", 0.0), ("pixel_y", 0.0), ("pixel_w", 0.0), ("pixel_z", 0.0),
        ("plane", 0.0), ("vis_flags", 0.0), ("icon_w", 0.0), ("icon_z", 0.0), ("x", 0.0), ("y", 0.0), ("z", 0.0),
    ];
    for &(name, value) in ATOM_NUMBERS { var(tree, &format!("atom/var/{name}"), number(value)); }
    var(tree, "atom/var/gender", string("neuter"));
    for name in ["Click", "Cross", "Crossed", "DblClick", "Enter", "Entered", "Exit", "Exited", "MouseDown",
        "MouseDrag", "MouseDrop", "MouseEntered", "MouseExited", "MouseMove", "MouseUp", "MouseWheel", "New", "Stat",
        "Uncross", "Uncrossed"] {
        proc(tree, &format!("atom/proc/{name}"));
    }
    const MOVABLE_NULL: &[&str] = &["tmp/list/locs", "screen_loc", "particles/particles", "list/vis_contents", "tmp/list/vis_locs"];
    for name in MOVABLE_NULL { var(tree, &format!("atom/movable/var/{name}"), None); }
    const MOVABLE_NUMBERS: &[(&str, f32)] = &[
        ("animate_movement", 1.0), ("bound_x", 0.0), ("bound_y", 0.0), ("bound_width", 32.0),
        ("bound_height", 32.0), ("glide_size", 0.0), ("step_size", 32.0), ("step_x", 0.0), ("step_y", 0.0),
    ];
    for &(name, value) in MOVABLE_NUMBERS { var(tree, &format!("atom/movable/var/{name}"), number(value)); }
    for name in ["Move", "Cross", "Bump"] { proc(tree, &format!("atom/movable/proc/{name}")); }

    var(tree, "area/layer", number(1.0));
    var(tree, "area/luminosity", number(1.0));
    var(tree, "turf/layer", number(2.0));
    var(tree, "turf/var/list/vis_contents", None);
    var(tree, "turf/var/tmp/list/vis_locs", None);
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
        proc(tree, &format!("mob/proc/{name}"));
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
        proc(tree, &format!("world/proc/{name}"));
    }

    const CLIENT_NULL: &[&str] = &[
        "address", "bounds", "bound_x", "bound_y", "bound_width", "bound_height", "byond_version",
        "byond_build", "CGI", "ckey", "color", "command_text", "connection", "computer_id", "edge_limit", "eye", "gender",
        "list/images", "inactivity", "key", "lazy_eye", "mob/mob", "mouse_pointer_icon", "list/screen", "script", "statobj", "statpanel",
        "timezone", "list/verbs", "view", "virtual_eye",
    ];
    for name in CLIENT_NULL { var(tree, &format!("client/var/{name}"), None); }
    const CLIENT_NUMBERS: &[(&str, f32)] = &[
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
        proc(tree, &format!("client/proc/{name}"));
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
        ("opacity", 0.0), ("density", 0.0),
    ];
    for &(name, value) in IMAGE_NUMBERS { var(tree, &format!("image/var/{name}"), number(value)); }
    proc_with(tree, "image/New", &["icon", "loc", "icon_state", "layer", "dir"]);
    var(tree, "mutable_appearance/var/const/parent_type", path("/image"));
    var(tree, "mutable_appearance/plane", number(0.0));
    var(tree, "mutable_appearance/vis_flags", number(0.0));
    proc(tree, "mutable_appearance/New");

    for name in ["a", "b", "c", "d", "e", "f"] { var(tree, &format!("matrix/var/{name}"), None); }
    for name in ["New", "Multiply", "Add", "Subtract", "Invert", "Turn", "Scale", "Translate", "Interpolate"] {
        proc(tree, &format!("matrix/proc/{name}"));
    }
    for name in ["Blend", "Crop", "DrawBox", "Flip", "GetPixel", "Width", "Height", "IconStates", "Insert", "MapColors",
        "New", "Scale", "SetIntensity", "Shift", "SwapColor", "Turn"] {
        proc(tree, &format!("icon/proc/{name}"));
    }
    for name in ["name", "desc", "file", "line"] { var(tree, &format!("exception/var/{name}"), None); }
    proc_with(tree, "exception/New", &["name", "file", "line"]);

    for name in ["file", "repeat", "wait", "channel", "echo", "params", "pitch", "tmp/atom/atom", "transform"] {
        var(tree, &format!("sound/var/{name}"), None);
    }
    const SOUND_NUMBERS: &[(&str, f32)] = &[
        ("frequency", 0.0), ("pan", 0.0), ("volume", 100.0), ("priority", 0.0), ("status", 0.0),
        ("environment", -1.0), ("x", 0.0), ("y", 0.0), ("z", 0.0), ("falloff", 1.0), ("offset", 0.0), ("len", 0.0),
    ];
    for &(name, value) in SOUND_NUMBERS { var(tree, &format!("sound/var/{name}"), number(value)); }
    proc_with(tree, "sound/New", &["file", "repeat", "wait", "channel", "volume"]);

    for name in ["name", "flags", "text", "match", "group", "index", "next"] { var(tree, &format!("regex/var/{name}"), None); }
    for name in ["New", "Find", "Replace", "Find_char", "Replace_char"] { proc(tree, &format!("regex/proc/{name}")); }
    var(tree, "database/var/_binobj", None);
    for name in ["Close", "Error", "ErrorMsg", "Open", "New"] { proc(tree, &format!("database/proc/{name}")); }
    var(tree, "database/query/var/database/database", None);
    for name in ["Add", "Close", "Columns", "Error", "ErrorMsg", "Execute", "GetColumn", "GetRowData", "New", "NextRow",
        "Reset", "RowsAffected"] {
        proc(tree, &format!("database/query/proc/{name}"));
    }

    const FILTER_VARS: &[&str] = &["type", "x", "y", "icon", "render_source", "flags", "size", "threshold", "offset",
        "alpha", "color", "space", "transform", "blend_mode", "density", "factor", "repeat", "radius", "falloff", "name"];
    for name in FILTER_VARS { var(tree, &format!("dm_filter/var/{name}"), None); }
    var(tree, "generator/var/_binobj", None);
    proc(tree, "generator/proc/Rand");
    proc_with(tree, "generator/proc/Turn", &["a"]);

    const PARTICLE_VARS: &[&str] = &["width", "height", "spawning", "count", "bound1", "bound2", "gravity", "gradient",
        "transform", "lifespan", "fade", "fadein", "position", "velocity", "color", "color_change", "friction", "icon",
        "icon_state", "scale", "grow", "rotation", "spin", "drift"];
    for name in PARTICLE_VARS { var(tree, &format!("particles/var/{name}"), None); }

    for name in ["args", "caller", "category", "desc", "file", "name", "line", "proc", "src", "type", "usr"] {
        var(tree, &format!("callee/var/{name}"), None);
    }
    for name in ["atom/loc", "step_x", "step_y", "x", "y", "z"] { var(tree, &format!("pixloc/var/{name}"), None); }
    for name in ["len", "size", "x", "y", "z"] { var(tree, &format!("vector/var/{name}"), None); }
    for name in ["Cross", "Dot", "Interpolate", "Normalize", "Turn"] { proc(tree, &format!("vector/proc/{name}")); }
    for owner in ["procpath", "verb"] {
        for name in ["name", "desc", "category", "hidden", "src", "type"] {
            var(tree, &format!("{owner}/var/{name}"), None);
        }
    }
}
