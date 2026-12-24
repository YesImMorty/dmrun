/// Prefix of the text values browse()/output() return (never shown).
pub const UI_MARK: &str = "\u{E0F0}";

pub const GLOBAL_NATIVES: &[&str] = &[
    "vector", "gradient", "length", "length_char", "lentext", "lentext_char", "findtext", "findtextEx", "findtext_char", "findtextEx_char", "copytext",
    "copytext_char", "uppertext", "lowertext", "replacetext", "replacetextEx", "replacetext_char", "replacetextEx_char", "num2text", "text2num", "istext",
    "isnum", "isnull", "islist", "ispath", "istype", "ismob", "isobj", "isturf", "isarea", "isloc", "isicon", "rand",
    "prob", "min", "max", "abs", "round", "floor", "ceil", "trunc", "sqrt", "clamp", "sin", "cos", "text", "html_encode",
    "ckey", "jointext", "splittext", "typesof", "get_dist", "get_dir", "get_step", "step", "step_rand", "view", "oviewers",
    "oview", "range", "orange", "viewers", "hearers", "ohearers", "sleep", "output", "browse", "winset", "ascii2text", "text2ascii",
    "cmptext", "isnan", "sorttext", "sorttextEx", "ref", "nameof", "initial", "pixloc", "bound_pixloc",
];

pub const METHOD_NATIVES: &[&str] = &[
    "New", "Del", "Entered", "Exited", "Enter", "Exit", "Bump", "Click", "DblClick", "Login", "Logout", "Topic",
    "Stat", "Crossed", "Uncrossed", "Move", "Add", "Remove", "Find", "Copy", "Cut", "Insert", "Join", "Swap",
    "MouseDown", "MouseUp", "MouseDrag", "MouseDrop", "MouseEntered", "MouseExited", "MouseMove", "MouseWheel", "Tick",
    "Center", "Cross", "Uncross", "North", "South", "East", "West", "Northeast", "Northwest", "Southeast", "Southwest",
    "IsByondMember", "CheckPassport", "GetCredits", "PayCredits", "AddCredits", "SetMedal", "ClearMedal", "GetMedal",
    "GetScores", "SetScores", "Import", "GetAPI", "SetAPI", "SendPage", "AllowUpload", "Repop", "Splice", "Dot", "Cross",
    "Normalize", "MeasureText", "Read", "Write", "SoundQuery", "RenderIcon",
];

pub const EXT_GLOBALS: &[&str] = &[
    "ftp", "run", "shell", "startup", "load_ext",
    "time2text", "file", "fexists", "fdel", "fcopy", "flist", "file2text", "text2file", "ftime", "json_encode",
    "json_decode", "md5", "sha1", "regex", "REGEX_QUOTE", "REGEX_QUOTE_REPLACEMENT", "rgb", "rgb2num", "text2path",
    "params2list", "list2params", "url_encode", "url_decode", "html_decode", "block", "turn", "sign", "get_step_towards",
    "get_step_away", "step_towards", "step_away", "icon", "image", "matrix", "icon_states", "rand_seed", "isfile",
    "ismovable", "hascall", "findlasttext", "findlasttextEx", "findlasttext_char", "findlasttextEx_char", "trimtext", "spantext", "nonspantext", "splicetext",
    "fract", "lerp", "tan", "arcsin", "arccos", "arctan", "log", "roll", "get_step_rand", "get_step_to", "step_to", "isinf",
    "sound", "flick", "animate", "filter", "generator", "SpacemanDMM_unlint", "astype", "text2ascii_char", "spantext_char", "nonspantext_char", "splicetext_char", "bounds", "obounds", "bounds_dist", "stat", "statpanel", "get_steps_to", "noise_hash", "missile", "load_resource", "values_cut_over", "values_product", "cmptextEx", "ispointer", "newlist", "values_sum", "values_dot", "values_cut_under",
    "ckeyEx", "addtext", "replacetext_char", "splittext_char", "copytext_char", "alert", "link", "winget", "winexists",
    "winshow", "winclone", "browse_rsc", "shutdown", "refcount", "walk", "walk_to", "walk_towards", "walk_away", "walk_rand", "fcopy_rsc",
];
