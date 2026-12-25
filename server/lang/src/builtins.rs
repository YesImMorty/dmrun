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
    for &name in PROCS { proc(tree, name); }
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
    for name in ["New", "Del", "Read", "Write", "Topic"] { proc(tree, &format!("datum/{name}")); }
    for owner in ["list", "alist"] {
        var(tree, &format!("{owner}/var/len"), None);
        for name in ["Add", "Copy", "Cut", "Find", "Insert", "Join", "Remove", "RemoveAll", "Splice", "Swap"] {
            proc(tree, &format!("{owner}/{name}"));
        }
    }
    for name in ["New", "Del"] { proc(tree, &format!("savefile/{name}")); }
    for name in ["cd", "dir", "eof", "name", "byond_build", "byond_version"] {
        var(tree, &format!("savefile/var/{name}"), None);
    }
    for name in ["ExportText", "Flush", "ImportText", "Lock", "Unlock"] {
        proc(tree, &format!("savefile/{name}"));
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
        ("dir", 2.0), ("invisibility", 0.0), ("infra_luminosity", 0.0), ("layer", 2.0),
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
        proc(tree, &format!("atom/{name}"));
    }
    const MOVABLE_NULL: &[&str] = &["tmp/list/locs", "screen_loc", "particles/particles", "list/vis_contents", "tmp/list/vis_locs"];
    for name in MOVABLE_NULL { var(tree, &format!("atom/movable/var/{name}"), None); }
    const MOVABLE_NUMBERS: &[(&str, f32)] = &[
        ("animate_movement", 1.0), ("bound_x", 0.0), ("bound_y", 0.0), ("bound_width", 32.0),
        ("bound_height", 32.0), ("glide_size", 0.0), ("step_size", 32.0), ("step_x", 0.0), ("step_y", 0.0),
    ];
    for &(name, value) in MOVABLE_NUMBERS { var(tree, &format!("atom/movable/var/{name}"), number(value)); }
    var(tree, "atom/movable/layer", number(3.0));
    for name in ["Move", "Cross", "Bump"] { proc(tree, &format!("atom/movable/{name}")); }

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
    for name in ["Multiply", "Add", "Subtract", "Invert", "Turn", "Scale", "Translate", "Interpolate"] {
        proc(tree, &format!("matrix/proc/{name}"));
    }
    proc(tree, "icon/New");
    for name in ["Blend", "Crop", "DrawBox", "Flip", "GetPixel", "Width", "Height", "IconStates", "Insert", "MapColors",
        "Scale", "SetIntensity", "Shift", "SwapColor", "Turn"] {
        proc(tree, &format!("icon/proc/{name}"));
    }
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
    proc(tree, "regex/New");
    for name in ["Find", "Replace", "Find_char", "Replace_char"] { proc(tree, &format!("regex/proc/{name}")); }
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
    for name in ["Cross", "Dot", "Interpolate", "Normalize", "Turn"] { proc(tree, &format!("vector/{name}")); }
    for owner in ["procpath", "verb"] {
        for name in ["name", "desc", "category", "hidden", "src", "type"] {
            var(tree, &format!("{owner}/var/{name}"), None);
        }
    }
}
