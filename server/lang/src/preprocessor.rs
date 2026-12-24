//! DreamMaker preprocessing: includes, conditional compilation and macros.
//!
//! All state belongs to one environment compilation. In particular, collected
//! maps and the `FILE_DIR` search stack are not process-global.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::fs;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{FastMap, FastSet};

use crate::paths::{self, CaseCache};
use crate::lexer::{CommentKind, Lexer, LocatedToken, Punctuation, StrLit, Token};
use crate::{Context, DMError, FileId, Location, MathMode, PragmaState, Severity, SyntaxMode, WarningLevel};

const MAX_RECURSION_DEPTH: usize = 32;
use crate::builtins::{DM_BUILD, DM_VERSION};

/// Files produced by an environment's include graph, in source order.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Outputs {
    pub maps: Vec<PathBuf>,
    pub skins: Vec<PathBuf>,
    pub scripts: Vec<PathBuf>,
    /// Active includes that failed resolution. Keep this in the parser image
    /// even when a caller allowed diagnostics for a best-effort parse.
    pub missing_includes: Vec<PathBuf>,
}

/// A macro replacement list.
#[derive(Debug, Clone, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Define {
    Constant { subst: Vec<Token> },
    Function { params: Vec<String>, subst: Vec<Token>, variadic: bool },
}

impl Define {
    pub fn substitution(&self) -> &[Token] {
        match self {
            Self::Constant { subst } | Self::Function { subst, .. } => subst,
        }
    }

    pub fn display_with_name<'a>(&'a self, name: &'a str) -> impl fmt::Display + 'a {
        struct DisplayDefine<'a>(&'a str, &'a Define);
        impl fmt::Display for DisplayDefine<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "#define {}", self.0)?;
                if let Define::Function { params, .. } = self.1 {
                    f.write_str("(")?;
                    for (index, param) in params.iter().enumerate() {
                        if index != 0 {
                            f.write_str(", ")?;
                        }
                        f.write_str(param)?;
                    }
                    f.write_str(")")?;
                }
                for token in self.1.substitution() {
                    write!(f, "{token}")?;
                }
                Ok(())
            }
        }
        DisplayDefine(name, self)
    }
}

const DEFINE_BLOOM_WORDS: usize = 4096;
const DEFINE_BLOOM_MASK: usize = DEFINE_BLOOM_WORDS * 64 - 1;

/// Macro definitions, including previous definitions restored by `#undef`.
#[derive(Debug, Clone)]
pub struct DefineMap {
    inner: FastMap<String, Vec<(Location, Define)>>,
    const_subst: FastMap<String, Arc<[Token]>>,
    bloom: Box<[u64; DEFINE_BLOOM_WORDS]>,
    bloom_hasher: foldhash::fast::RandomState,
}

impl Default for DefineMap {
    fn default() -> Self {
        Self {
            inner: FastMap::default(),
            const_subst: FastMap::default(),
            bloom: Box::new([0u64; DEFINE_BLOOM_WORDS]),
            bloom_hasher: foldhash::fast::RandomState::default(),
        }
    }
}

fn clean_const_subst(subst: &[Token]) -> Arc<[Token]> {
    // A call in the body may stringify its arguments, layout included.
    let keep_layout = subst.contains(&Token::Punct(Punctuation::LParen));
    subst
        .iter()
        .filter(|t| keep_layout || !is_horizontal_space(t))
        .map(|token| match token {
            Token::Punct(Punctuation::Newline) => Token::Punct(Punctuation::Semicolon),
            _ => token.clone(),
        })
        .collect::<Vec<_>>()
        .into()
}

impl DefineMap {
    pub fn with_builtins() -> Self {
        let mut map = Self::default();
        map.install_builtins();
        map
    }

    #[inline]
    fn bloom_set(&mut self, name: &str) {
        let h = self.bloom_hasher.hash_one(name);
        let b1 = (h as usize) & DEFINE_BLOOM_MASK;
        let b2 = ((h >> 18) as usize) & DEFINE_BLOOM_MASK;
        self.bloom[b1 >> 6] |= 1u64 << (b1 & 63);
        self.bloom[b2 >> 6] |= 1u64 << (b2 & 63);
    }

    #[inline]
    fn bloom_may_contain(&self, name: &str) -> bool {
        let h = self.bloom_hasher.hash_one(name);
        let b1 = (h as usize) & DEFINE_BLOOM_MASK;
        let b2 = ((h >> 18) as usize) & DEFINE_BLOOM_MASK;
        (self.bloom[b1 >> 6] & (1u64 << (b1 & 63))) != 0
            && (self.bloom[b2 >> 6] & (1u64 << (b2 & 63))) != 0
    }

    pub fn len(&self) -> usize { self.inner.len() }
    pub fn is_empty(&self) -> bool { self.inner.is_empty() }
    pub fn contains_key(&self, name: &str) -> bool {
        if !self.bloom_may_contain(name) {
            return false;
        }
        self.inner.get(name).is_some_and(|definitions| !definitions.is_empty())
    }
    #[inline]
    pub fn get(&self, name: &str) -> Option<&(Location, Define)> {
        if !self.bloom_may_contain(name) {
            return None;
        }
        self.inner.get(name).and_then(|definitions| definitions.last())
    }

    fn get_const_subst(&self, name: &str) -> Option<&Arc<[Token]>> {
        self.const_subst.get(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &(Location, Define))> {
        self.inner
            .iter()
            .filter_map(|(name, definitions)| definitions.last().map(|def| (name.as_str(), def)))
    }

    pub fn iter_all(&self) -> impl Iterator<Item = (&str, &[(Location, Define)])> {
        self.inner
            .iter()
            .map(|(name, definitions)| (name.as_str(), definitions.as_slice()))
    }

    /// Push a definition and return the previous definition's location.
    pub fn insert(&mut self, name: String, definition: (Location, Define)) -> Option<Location> {
        self.bloom_set(&name);
        match &definition.1 {
            Define::Constant { subst } => {
                self.const_subst.insert(name.clone(), clean_const_subst(subst));
            }
            Define::Function { .. } => {
                self.const_subst.remove(&name);
            }
        }
        let definitions = self.inner.entry(name).or_insert_with(|| Vec::with_capacity(1));
        let previous = definitions.last().map(|(location, _)| *location);
        definitions.push(definition);
        previous
    }

    /// Pop the current definition, exposing any preceding definition.
    pub fn remove(&mut self, name: &str) -> Option<(Location, Define)> {
        let definitions = self.inner.get_mut(name)?;
        let removed = definitions.pop();
        match definitions.last() {
            Some((_, Define::Constant { subst })) => {
                self.const_subst.insert(name.to_owned(), clean_const_subst(subst));
            }
            Some((_, Define::Function { .. })) => {
                self.const_subst.remove(name);
            }
            None => {
                self.const_subst.remove(name);
                self.inner.remove(name);
            }
        }
        removed
    }

    fn constant(&mut self, name: &str, value: i32) {
        self.insert(
            name.to_owned(),
            (Location::builtins(), Define::Constant { subst: vec![Token::Int(value)] }),
        );
    }

    fn install_builtins(&mut self) {
        // These are compiler-visible constants, not SPACEMAN_DMM feature probes.
        const CONSTANTS: &[(&str, i32)] = &[
            ("DM_VERSION", DM_VERSION), ("DM_BUILD", DM_BUILD),
            ("FALSE", 0), ("TRUE", 1),
            ("SEEINVIS", 2), ("SEEMOBS", 4), ("SEEOBJS", 8), ("SEETURFS", 16),
            ("NO_STEPS", 0), ("FORWARD_STEPS", 1), ("SLIDE_STEPS", 2), ("SYNC_STEPS", 3),
            ("LONG_GLIDE", 1), ("RESET_COLOR", 2), ("RESET_ALPHA", 4),
            ("RESET_TRANSFORM", 8), ("NO_CLIENT_COLOR", 16), ("KEEP_TOGETHER", 32),
            ("KEEP_APART", 64), ("PLANE_MASTER", 128), ("TILE_BOUND", 256),
            ("PIXEL_SCALE", 512), ("PASS_MOUSE", 1024), ("TILE_MOVER", 2048),
            ("CONTROL_FREAK_ALL", 1), ("CONTROL_FREAK_SKIN", 2), ("CONTROL_FREAK_MACROS", 4),
            ("ICON_ADD", 0), ("ICON_SUBTRACT", 1), ("ICON_MULTIPLY", 2),
            ("ICON_OVERLAY", 3), ("ICON_AND", 4), ("ICON_OR", 5), ("ICON_UNDERLAY", 6),
            ("MATRIX_COPY", 0), ("MATRIX_MULTIPLY", 1), ("MATRIX_ADD", 2),
            ("MATRIX_SUBTRACT", 3), ("MATRIX_INVERT", 4), ("MATRIX_ROTATE", 5),
            ("MATRIX_SCALE", 6), ("MATRIX_TRANSLATE", 7), ("MATRIX_INTERPOLATE", 8),
            ("MATRIX_MODIFY", 128),
            ("LINEAR_EASING", 0), ("SINE_EASING", 1), ("CIRCULAR_EASING", 2),
            ("CUBIC_EASING", 3), ("BOUNCE_EASING", 4), ("ELASTIC_EASING", 5),
            ("BACK_EASING", 6), ("QUAD_EASING", 7), ("JUMP_EASING", 8),
            ("EASE_IN", 64), ("EASE_OUT", 128),
            ("ANIMATION_END_NOW", 1), ("ANIMATION_LINEAR_TRANSFORM", 2),
            ("ANIMATION_PARALLEL", 4), ("ANIMATION_SLICE", 8),
            ("ANIMATION_END_LOOP", 16), ("ANIMATION_RELATIVE", 256),
            ("ANIMATION_CONTINUE", 512),
            ("DATABASE_OPEN", 0), ("DATABASE_CLOSE", 1), ("DATABASE_ERROR_CODE", 2),
            ("DATABASE_ERROR", 3), ("DATABASE_QUERY_CLEAR", 4), ("DATABASE_QUERY_ADD", 5),
            ("DATABASE_QUERY_EXEC", 8), ("DATABASE_QUERY_NEXT", 9),
            ("DATABASE_QUERY_ABORT", 10), ("DATABASE_QUERY_RESET", 11),
            ("DATABASE_QUERY_ROWS_AFFECTED", 12), ("DATABASE_ROW_COLUMN_NAMES", 16),
            ("DATABASE_ROW_COLUMN_VALUE", 17), ("DATABASE_ROW_LIST", 18),
            ("VIS_INHERIT_ICON", 1), ("VIS_INHERIT_ICON_STATE", 2), ("VIS_INHERIT_DIR", 4),
            ("VIS_INHERIT_LAYER", 8), ("VIS_INHERIT_PLANE", 16), ("VIS_INHERIT_ID", 32),
            ("VIS_UNDERLAY", 64), ("VIS_HIDE", 128),
            ("COLORSPACE_RGB", 0), ("COLORSPACE_HSV", 1), ("COLORSPACE_HSL", 2),
            ("COLORSPACE_HCY", 3),
            ("PROFILE_STOP", 1), ("PROFILE_CLEAR", 2), ("PROFILE_AVERAGE", 4),
            ("PROFILE_START", 0), ("PROFILE_REFRESH", 0), ("PROFILE_RESTART", 2),
            ("UNIFORM_RAND", 0), ("NORMAL_RAND", 1), ("LINEAR_RAND", 2), ("SQUARE_RAND", 3),
            ("JSON_PRETTY_PRINT", 1), ("JSON_STRICT", 1), ("JSON_ALLOW_COMMENTS", 2),
        ];
        for &(name, value) in CONSTANTS {
            self.constant(name, value);
        }

        use Punctuation::{Comma, LBrace, LParen, Not, RParen, RBrace, Slash};
        let builtin = Location::builtins();
        self.insert("EXCEPTION".to_owned(), (builtin, Define::Function {
            params: vec!["value".to_owned()],
            variadic: false,
            subst: vec![
                Token::Ident("new".into(), true), Token::Punct(Slash),
                Token::Ident("exception".into(), false), Token::Punct(LParen),
                Token::Ident("value".into(), false), Token::Punct(Comma),
                Token::Ident("__FILE__".into(), true), Token::Punct(Comma),
                Token::Ident("__LINE__".into(), true), Token::Punct(RParen),
            ],
        }));
        self.insert("ASSERT".to_owned(), (builtin, Define::Function {
            params: vec!["expression".to_owned()],
            variadic: false,
            subst: vec![
                Token::Ident("if".into(), true), Token::Punct(LParen), Token::Punct(Not),
                Token::Punct(LParen), Token::Ident("expression".into(), false),
                Token::Punct(RParen), Token::Punct(RParen), Token::Punct(LBrace),
                Token::Ident("CRASH".into(), false), Token::Punct(LParen),
                Token::InterpStringBegin(String::new()), Token::Ident("__FILE__".into(), false),
                Token::InterpStringPart(":".to_owned()), Token::Ident("__LINE__".into(), false),
                Token::InterpStringPart(":Assertion Failed: ".to_owned()), Token::Punct(Punctuation::Hash),
                Token::Ident("expression".into(), false), Token::InterpStringEnd(String::new()),
                Token::Punct(RParen), Token::Punct(RBrace),
            ],
        }));
    }
}

/// One directive journal per compilation. Include checkpoints share the prefix
/// of the journal instead of cloning the whole define map for every source.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct MacroHistory {
    changes: Vec<(String, Option<(Location, Define)>, Option<PathBuf>)>,
    ranges: FastMap<FileId, Vec<std::ops::Range<usize>>>,
    source_paths: FastMap<FileId,PathBuf>,
    includes: FastMap<FileId,Vec<FileId>>,
    stamps: FastMap<FileId, crate::dependencies::FileStamp>,
}

impl MacroHistory {
    fn record_define(&mut self, name: &str, location: Location, value: &Define, dirs: &[PathBuf]) {
        let dir = if name == "FILE_DIR" {
            dirs.last().map(|p| std::path::absolute(p).unwrap_or_else(|_| p.clone()))
        } else { None };
        self.changes.push((name.into(), Some((location, value.clone())), dir));
    }

    pub fn stamp(&self, id: FileId) -> Option<(std::time::SystemTime,u64)> {
        self.source_stamp(id).map(|s| (s.modified, s.len))
    }
    pub fn source_stamp(&self, id: FileId) -> Option<crate::dependencies::FileStamp> {
        self.stamps.get(&id).copied()
    }
    pub fn refresh_stamps(&mut self, changes: &HashMap<PathBuf, crate::dependencies::FileStamp>) {
        if changes.is_empty() { return; }
        for (id, path) in &self.source_paths {
            if let Some(stamp) = changes.get(path) { self.stamps.insert(*id, *stamp); }
        }
    }

    pub fn directives_changed(&self, id: FileId, fragment: &MacroHistory) -> bool {
        let Some(range) = self.ranges.get(&id).and_then(|r| r.first()) else { return true };
        let before = &self.changes[range.clone()];
        // A line shift alone does not change what later includes see.
        self.includes.get(&id) != fragment.includes.get(&id) || before.len() != fragment.changes.len()
            || before.iter().zip(&fragment.changes).any(|((n,a,d),(m,b,e))| {
                n != m || d != e || a.as_ref().map(|v| &v.1) != b.as_ref().map(|v| &v.1)
            })
    }

    fn replay(&self, range: std::ops::Range<usize>, pp: &mut Preprocessor<'_>) {
        for (name, value, dir) in &self.changes[range] {
            if let Some(value) = value {
                pp.defines.insert(name.clone(), value.clone());
                if let Some(dir) = dir { pp.file_dirs.push(dir.clone()); }
            } else {
                pp.defines.remove(name);
                if name == "FILE_DIR" { pp.file_dirs.pop(); }
            }
        }
    }
}

/// A macro token with its source spelling when the token text differs from it.
type MacroToken = (Token, Option<String>);

enum Input<'ctx> {
    File { lexer: Lexer<'ctx>, path: PathBuf, key: PathBuf, id: FileId },
    Expansion { tokens: VecDeque<MacroToken>, location: Location },
    ConstExpansion { tokens: Arc<[Token]>, cursor: usize, location: Location },
}

#[derive(Debug)]
struct Conditional {
    location: Location,
    active: bool,
    taken: bool,
    saw_else: bool,
}

/// An infallible token iterator. Diagnostics are registered with its Context.
pub struct Preprocessor<'ctx> {
    context: &'ctx Context,
    case_cache: CaseCache,
    lexer_names: crate::lexer::LexerNames,
    env_file: PathBuf,
    inputs: Vec<Input<'ctx>>,
    file_depth: usize,
    expansion_depth: usize,
    history: Option<MacroHistory>,
    fragment: Option<std::sync::Arc<MacroHistory>>,
    defines: DefineMap,
    file_dirs: Vec<PathBuf>,
    outputs: Outputs,
    dependencies: std::cell::RefCell<Option<crate::dependencies::Dependencies>>,
    overlays: FastMap<PathBuf, Vec<u8>>,
    include_locations: FastMap<PathBuf, Location>,
    multiple_includes: FastSet<PathBuf>,
    pragma_state: PragmaState,
    pragma_stack: Vec<PragmaState>,
    conditionals: Vec<Conditional>,
    pushback: VecDeque<LocatedToken>,
    output: VecDeque<LocatedToken>,
    last_input_loc: Location,
    line_start: bool,
    evaluating_condition: bool,
    compact_tokens: bool,
    finished: bool,
}

impl<'ctx> Preprocessor<'ctx> {
    pub fn new(context: &'ctx Context, env_file: PathBuf) -> Result<Self, DMError> {
        Self::with_dependencies(context, env_file, false)
    }

    pub fn with_dependencies(context: &'ctx Context, env_file: PathBuf, track: bool) -> Result<Self, DMError> {
        Self::with_overlays(context, env_file, track, HashMap::new())
    }

    /// Preprocess an environment while substituting in-memory file contents for
    /// any matching source path (used by editor/LSP live analysis).
    pub fn with_overlays(
        context: &'ctx Context,
        env_file: PathBuf,
        track: bool,
        overlays: HashMap<PathBuf, Vec<u8>>,
    ) -> Result<Self, DMError> {
        let env_file = crate::fix_case(&env_file).into_owned();
        let normalized_overlays: FastMap<PathBuf, Vec<u8>> = overlays
            .into_iter()
            .map(|(path, bytes)| (identity_path(&path), bytes))
            .collect();
        let mut deps = track.then(crate::dependencies::Dependencies::default);
        if let Some(d) = &mut deps { d.include(&env_file); }
        let id = context.register_file(&env_file);
        let location = Location { file: id, line: 1, column: 1 };
        let env_key = identity_path(&env_file);
        let bytes = match normalized_overlays.get(&env_key) {
            Some(content) => content.clone(),
            None => fs::read(&env_file).map_err(|error| {
                DMError::new(location, format!("failed to open environment file {:?}", env_file)).with_cause(error)
            })?,
        };
        if let Some(d) = &mut deps {
            d.source(&env_file, &bytes, normalized_overlays.contains_key(&env_key));
        }
        let mut pp = Self::from_source(context, env_file.clone(), env_file, id, bytes, deps);
        pp.overlays = normalized_overlays;
        Ok(pp)
    }

    fn from_source(context: &'ctx Context, env_file: PathBuf, source: PathBuf, id: FileId,
                   bytes: Vec<u8>, deps: Option<crate::dependencies::Dependencies>) -> Self {
        let location = Location { file: id, line: 1, column: 1 };
        let key = identity_path(&source);
        let lexer = Lexer::new(context, id, bytes);
        let mut include_locations = FastMap::default();
        include_locations.insert(key.clone(), location);
        let pragma_state = PragmaState::default();
        context.set_pragmas(pragma_state.clone());
        Self {
            context,
            env_file,
            case_cache: CaseCache::default(),
            lexer_names: lexer.names.clone(),
            inputs: vec![Input::File { lexer, path: source, key, id }],
            file_depth: 1,
            expansion_depth: 0,
            history: None, fragment: None,
            defines: DefineMap::with_builtins(),
            file_dirs: Vec::new(),
            outputs: Outputs::default(),
            dependencies: deps.into(),
            overlays: FastMap::default(),
            include_locations,
            multiple_includes: FastSet::default(),
            pragma_state,
            pragma_stack: Vec::new(),
            conditionals: Vec::new(),
            pushback: VecDeque::new(),
            output: VecDeque::new(),
            last_input_loc: location,
            line_start: true,
            evaluating_condition: false,
            compact_tokens: false,
            finished: false,
        }
    }

    /// Omit mid-line horizontal whitespace and doc comments that `IndentProcessor`
    /// and `Parser` discard anyway, while preserving leading indentation and
    /// exact whitespace inside `#define` bodies and `#` stringify arguments.
    pub fn set_compact_tokens(&mut self, enabled: bool) {
        self.compact_tokens = enabled;
    }

    pub fn record_history(&mut self) {
        let mut history = MacroHistory::default();
        if let Some(deps) = self.dependencies.get_mut() {
            let path = &self.env_file;
            if let (Some(id), Some(stamp)) = (self.context.get_file(path), deps.file_stamp(path)) {
                history.source_paths.insert(id, path.clone());
                history.stamps.insert(id, stamp);
            }
        }
        self.history = Some(history);
    }

    pub fn take_history(&mut self) -> Option<MacroHistory> { self.history.take() }

    /// Reuse the boot registry so locations in replacement bytecode and ASTs
    /// still resolve through the live world's Context.
    pub fn fragment(context: &'ctx Context, dme: &Path, source: &Path, id: FileId,
                    history: std::sync::Arc<MacroHistory>) -> Result<Self, DMError> {
        let loc = Location { file: id, line: 1, column: 1 };
        let ranges = history.ranges.get(&id).filter(|r| r.len() == 1)
            .ok_or_else(|| DMError::new(loc, "source has no unique active include at boot"))?;
        let bytes = fs::read(source).map_err(|e| DMError::new(loc, e.to_string()))?;
        let mut pp = Self::from_source(context, dme.into(), source.into(), id, bytes, None);
        history.replay(0..ranges[0].start, &mut pp);
        pp.record_history();
        pp.fragment = Some(history);
        Ok(pp)
    }

    /// Define a command-line macro. Empty values have an empty replacement list.
    pub fn define(&mut self, name: &str, value: &str) {
        let subst = command_line_tokens(value);
        if name == "FILE_DIR" {
            let path = Self::file_dir_path(&self.env_file, &self.env_file, &subst);
            self.file_dirs.push(path);
        }
        let value = (Location::builtins(), Define::Constant { subst });
        if let Some(h) = &mut self.history {
            h.record_define(name, value.0, &value.1, &self.file_dirs);
        }
        self.defines.insert(name.to_owned(), value);
    }

    pub fn outputs(&self) -> &Outputs { &self.outputs }
    pub fn defines(&self) -> &DefineMap { &self.defines }
    pub fn file_dirs(&self) -> &[PathBuf] { &self.file_dirs }
    pub fn pragmas(&self) -> &PragmaState { &self.pragma_state }
    pub fn pragma_stack_depth(&self) -> usize { self.pragma_stack.len() }
    pub fn take_dependencies(&mut self) -> Option<crate::dependencies::Dependencies> {
        self.dependencies.get_mut().take()
    }

    fn find_file(&self, path: PathBuf) -> Option<PathBuf> {
        let found = if !self.overlays.is_empty() && self.overlays.contains_key(&identity_path(&path)) {
            Some(Cow::Borrowed(path.as_path()))
        } else {
            self.case_cache.file(&path)
        };
        if let Some(d) = &mut *self.dependencies.borrow_mut() {
            // A case-corrected include can be shadowed by a new exact match
            // even while the old target and all its stamps remain unchanged.
            if let Some(Cow::Owned(actual)) = &found {
                d.record_resolution(path.clone(), actual);
            } else {
                d.probe(&path, found.is_some());
            }
        }
        match found? {
            Cow::Borrowed(_) => Some(path),
            Cow::Owned(actual) => Some(actual),
        }
    }

    pub fn take_outputs(self) -> Outputs { self.outputs }
    pub fn env_file(&self) -> &Path { &self.env_file }

    pub fn is_defined(&self, name: &str) -> bool {
        match name {
            "__MAIN__" => self.current_source_path().is_some_and(|path| path == self.env_file.as_path()),
            _ => self.defines.contains_key(name),
        }
    }

    fn env_dir(&self) -> &Path {
        self.env_file.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or(Path::new("."))
    }

    fn current_source_path(&self) -> Option<&Path> {
        self.inputs.iter().rev().find_map(|input| match input {
            Input::File { path, .. } => Some(path.as_path()),
            Input::Expansion { .. } | Input::ConstExpansion { .. } => None,
        })
    }

    fn current_source_key(&self) -> Option<&Path> {
        self.inputs.iter().rev().find_map(|input| match input {
            Input::File { key, .. } => Some(key.as_path()),
            Input::Expansion { .. } | Input::ConstExpansion { .. } => None,
        })
    }

    fn source_path_for_id(&self, id: FileId) -> Option<&Path> {
        self.inputs.iter().rev().find_map(|input| match input {
            Input::File { path, id: source, .. } if *source == id => Some(path.as_path()),
            _ => None,
        })
    }

    fn next_input_inner(&mut self, capture: bool, keep_midline_ws: bool) -> Option<(LocatedToken, Option<String>)> {
        if let Some(token) = self.pushback.pop_front() {
            return Some((token, None));
        }
        let ws = keep_midline_ws || capture || !self.compact_tokens;
        let drop_docs = self.compact_tokens;
        loop {
            match self.inputs.last_mut()? {
                Input::File { lexer, .. } => {
                    lexer.skipping = !self.evaluating_condition && self.conditionals.last().is_some_and(|c| !c.active);
                    if let Some(token) = lexer.next_token(ws, drop_docs) {
                        let raw = if capture { own_spelling(&token.token, &lexer.last_token_raw()) } else { None };
                        if let Token::DocComment(comment) = &token.token {
                            if !self.evaluating_condition && !lexer.in_directive()
                                && comment.kind == CommentKind::Block
                                && comment.text.contains('\n')
                            {
                                let location = Location {
                                    file: token.location.file,
                                    line: token.location.line + comment.text.matches('\n').count() as u32,
                                    column: 1,
                                };
                                self.pushback.push_back(LocatedToken::new(location, Token::Punct(Punctuation::Newline)));
                            }
                        }
                        return Some((token, raw));
                    }
                }
                Input::Expansion { tokens, location } => {
                    while let Some((token, raw)) = tokens.pop_front() {
                        if capture || !is_horizontal_space(&token) {
                            return Some((LocatedToken { location: *location, token }, raw));
                        }
                    }
                }
                Input::ConstExpansion { tokens, cursor, location } => {
                    while let Some(token) = tokens.get(*cursor) {
                        *cursor += 1;
                        if !capture && is_horizontal_space(token) {
                            continue;
                        }
                        let token = token.clone();
                        return Some((LocatedToken { location: *location, token }, None));
                    }
                }
            }
            match self.inputs.pop() {
                Some(Input::File { id, .. }) => {
                    self.file_depth -= 1;
                    if let Some(h) = &mut self.history {
                        if let Some(range) = h.ranges.get_mut(&id).and_then(|r| r.last_mut()) {
                            range.end = h.changes.len();
                        }
                    }
                }
                Some(Input::Expansion { .. } | Input::ConstExpansion { .. }) => {
                    self.expansion_depth -= 1;
                }
                None => {}
            }
        }
    }

    fn next_input_with_raw(&mut self) -> Option<(LocatedToken, Option<String>)> {
        self.next_input_inner(true, true)
    }

    fn next_input(&mut self) -> Option<LocatedToken> {
        self.next_input_inner(false, false).map(|(token, _)| token)
    }

    fn next_input_ws(&mut self) -> Option<LocatedToken> {
        self.next_input_inner(false, true).map(|(token, _)| token)
    }

    fn line_tokens(&mut self) -> impl Iterator<Item = LocatedToken> + use<'_, 'ctx> {
        std::iter::from_fn(|| self.next_input())
            .take_while(|token| token.token != Token::Punct(Punctuation::Newline))
    }

    fn read_line(&mut self) -> Vec<LocatedToken> {
        self.line_tokens().collect()
    }

    fn read_line_ws(&mut self) -> Vec<LocatedToken> {
        std::iter::from_fn(|| self.next_input_ws())
            .take_while(|token| token.token != Token::Punct(Punctuation::Newline))
            .collect()
    }

    fn push_token(&mut self, location: Location, token: Token) {
        self.output.push_back(LocatedToken { location, token });
    }

    fn report(&self, location: Location, message: impl Into<String>) {
        DMError::new(location, message).register(self.context);
    }

    fn active(&self) -> bool {
        self.conditionals.last().is_none_or(|c| c.active)
    }

    fn expansion_depth(&self) -> usize {
        self.expansion_depth
    }

    fn parent_active(&self) -> bool {
        self.conditionals.iter().rev().nth(1).is_none_or(|c| c.active)
    }

    fn emit_or_push(&mut self, location: Location, token: Token, inside_condition: bool) -> Option<LocatedToken> {
        if inside_condition {
            self.push_token(location, token);
            None
        } else {
            Some(LocatedToken { location, token })
        }
    }

    fn process(&mut self, token: Token, location: Location, inside_condition: bool, line_start: bool) -> Option<LocatedToken> {
        let directive = matches!(token, Token::Punct(Punctuation::Hash)) && !inside_condition && line_start;
        if !self.active() && !inside_condition && !directive {
            return None;
        }
        match token {
            Token::Punct(Punctuation::Hash) if directive => {
                self.directive(location);
                None
            }
            Token::Ident(name, whitespace) => {
                if inside_condition && self.is_defined_argument() {
                    return self.emit_or_push(location, Token::Ident(name, whitespace), inside_condition);
                }
                let bytes = name.as_bytes();
                if bytes.len() == 8 && bytes[0] == b'_' && bytes[1] == b'_' {
                    if bytes == b"__FILE__" {
                        let path = self.fragment.as_ref().and_then(|h| h.source_paths.get(&location.file)).map(PathBuf::as_path)
                            .or_else(|| self.current_source_path()).map(|p| paths::normalize(&p.to_string_lossy()).into_owned()).unwrap_or_default();
                        return self.emit_or_push(location, Token::String(StrLit::Cooked(path.into_boxed_str())), inside_condition);
                    } else if bytes == b"__LINE__" {
                        return self.emit_or_push(location, Token::Int(location.line as i32), inside_condition);
                    }
                } else if bytes == b"DM_VERSION"
                    && self.defines.get("DM_VERSION").is_some_and(|(loc, _)| loc.is_builtins())
                {
                    return self.emit_or_push(location, Token::Int(self.pragma_state.compatibility), inside_condition);
                }
                self.expand_or_emit(name, whitespace, location, inside_condition)
            }
            Token::Resource(resource) if !inside_condition => {
                let resolved = self.resolve_resource(resource);
                Some(LocatedToken { location, token: Token::Resource(resolved) })
            }
            token => self.emit_or_push(location, token, inside_condition),
        }
    }

    fn is_defined_argument(&self) -> bool {
        let mut tokens = self.output.iter().rev().filter(|token| !is_horizontal_space(&token.token));
        match tokens.next().map(|token| &token.token) {
            Some(Token::Punct(Punctuation::LParen)) => {}
            _ => return false,
        }
        matches!(tokens.next().map(|token| &token.token), Some(Token::Ident(name, _)) if name == "defined")
    }

    fn expansion_tokens(mut tokens: VecDeque<MacroToken>) -> VecDeque<MacroToken> {
        for (token, _) in &mut tokens {
            if *token == Token::Punct(Punctuation::Newline) {
                *token = Token::Punct(Punctuation::Semicolon);
            }
        }
        tokens
    }

    fn expand_or_emit(&mut self, name: crate::ast::Ident2, whitespace: bool, location: Location, inside_condition: bool) -> Option<LocatedToken> {
        let Some((_, definition)) = self.defines.get(&name) else {
            return self.emit_or_push(location, Token::Ident(name, whitespace), inside_condition);
        };
        if self.expansion_depth() >= MAX_RECURSION_DEPTH {
            self.report(location, format!("expanding {name:?} would exceed max recursion depth of {MAX_RECURSION_DEPTH} levels"));
            return self.emit_or_push(location, Token::Ident(name, whitespace), inside_condition);
        }
        match definition {
            Define::Constant { .. } => {
                let tokens = Arc::clone(self.defines.get_const_subst(&name).expect("const macro cache"));
                if tokens.is_empty() {
                    return None;
                }
                if tokens.len() == 1 {
                    match &tokens[0] {
                        Token::Ident(..) | Token::Punct(Punctuation::Hash) | Token::Resource(_) => {}
                        simple => {
                            return self.emit_or_push(location, simple.clone(), inside_condition);
                        }
                    }
                }
                self.inputs.push(Input::ConstExpansion { tokens, cursor: 0, location });
                self.expansion_depth += 1;
                None
            }
            Define::Function { .. } => {
                // Whitespace separates a macro name from its parameters in
                // a definition, but a call may have spaces before its '('.
                let mut skipped = Vec::new();
                let mut next = self.next_input();
                while next.as_ref().is_some_and(|t| is_horizontal_space(&t.token)) {
                    skipped.push(next.unwrap());
                    next = self.next_input();
                }
                if !next.as_ref().is_some_and(|t| t.token == Token::Punct(Punctuation::LParen)) {
                    if let Some(next) = next { self.pushback.push_front(next); }
                    for space in skipped.into_iter().rev() {
                        self.pushback.push_front(space);
                    }
                    return self.emit_or_push(location, Token::Ident(name, whitespace), inside_condition);
                }
                let mut saved = None;
                let Some(arguments) = self.macro_arguments(location, &name, &mut saved) else { return None };
                let definition = saved.as_ref().unwrap_or_else(|| {
                    &self.defines.get(&name).expect("unchanged macro definition").1
                });
                let Define::Function { params, subst, variadic } = definition else { unreachable!() };
                let Some(expansion) = self.substitute(params, subst, *variadic, arguments, location) else { return None };
                self.inputs.push(Input::Expansion { tokens: Self::expansion_tokens(expansion), location });
                self.expansion_depth += 1;
                None
            }
        }
    }

    fn macro_arguments(
        &mut self,
        location: Location,
        name: &str,
        saved: &mut Option<Define>,
    ) -> Option<Vec<Vec<MacroToken>>> {
        let mut arguments = Vec::new();
        let mut current = Vec::new();
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut braces = 0usize;
        let mut last_location = location;
        loop {
            let Some((token, raw)) = self.next_input_with_raw() else {
                self.report(location, "unexpected EOF in macro argument list");
                return None;
            };
            let new_line = token.location.line > last_location.line;
            if !is_horizontal_space(&token.token) && token.token != Token::Punct(Punctuation::Newline) {
                last_location = token.location;
            }
            if new_line && token.token == Token::Punct(Punctuation::Hash) {
                // Only a directive can redefine the macro during argument
                // collection. Preserve its call-site definition in that case.
                saved.get_or_insert_with(|| self.defines.get(name).unwrap().1.clone());
                // Directive layout belongs to the argument list, not the
                // declaration containing the macro invocation.
                let outer = std::mem::take(&mut self.output);
                self.directive(token.location);
                self.output = outer;
                continue;
            }
            if !self.active() {
                continue;
            }
            match token.token {
                Token::Punct(Punctuation::Newline) => {}
                Token::Punct(Punctuation::LParen) => { parens += 1; current.push((token.token, raw)); }
                Token::Punct(Punctuation::RParen) if parens == 0 && brackets == 0 && braces == 0 => {
                    arguments.push(current);
                    break;
                }
                Token::Punct(Punctuation::RParen) => { parens = parens.saturating_sub(1); current.push((token.token, raw)); }
                Token::Punct(Punctuation::LBracket | Punctuation::SafeLBracket) => { brackets += 1; current.push((token.token, raw)); }
                Token::Punct(Punctuation::RBracket) => { brackets = brackets.saturating_sub(1); current.push((token.token, raw)); }
                Token::Punct(Punctuation::LBrace) => { braces += 1; current.push((token.token, raw)); }
                Token::Punct(Punctuation::RBrace) => { braces = braces.saturating_sub(1); current.push((token.token, raw)); }
                Token::Punct(Punctuation::Comma) if parens == 0 && brackets == 0 && braces == 0 => {
                    arguments.push(std::mem::take(&mut current));
                }
                tok => current.push((tok, raw)),
            }
        }
        Some(arguments)
    }

    fn substitute(
        &self,
        params: &[String],
        subst: &[Token],
        variadic: bool,
        mut arguments: Vec<Vec<MacroToken>>,
        location: Location,
    ) -> Option<VecDeque<MacroToken>> {
        if params.is_empty() && !variadic && arguments.len() == 1
            && arguments[0].iter().all(|(t, _)| is_horizontal_space(t))
        {
            arguments.clear();
        }
        if variadic {
            let variadic_index = params.len() - 1;
            if arguments.len() > params.len() {
                let mut trailing = arguments.drain(variadic_index..);
                let mut joined = trailing.next().unwrap();
                for argument in trailing {
                    joined.push((Token::Punct(Punctuation::Comma), None));
                    joined.extend(argument);
                }
                arguments.push(joined);
            } else if arguments.len() + 1 == params.len() {
                arguments.push(Vec::new());
            }
        }
        if arguments.len() != params.len() {
            self.report(location, format!("wrong number of arguments to macro call: expected {}, got {}", params.len(), arguments.len()));
            return None;
        }

        for argument in &mut arguments {
            let leading = argument.iter().take_while(|(t, _)| is_horizontal_space(t)).count();
            argument.drain(..leading);
        }

        let parameter = |name: &str| {
            params.iter().position(|param| param == name).or_else(|| {
                (variadic && name == "__VA_ARGS__").then(|| params.len() - 1)
            })
        };
        let variadic_param_index = variadic.then(|| params.len() - 1);
        let mut result = VecDeque::with_capacity(subst.len());
        let mut index = 0usize;
        let mut last_was_empty_param = false;
        while index < subst.len() {
            match &subst[index] {
                Token::Punct(Punctuation::Hash) => {
                    let mut next = index + 1;
                    while subst.get(next).is_some_and(|token| is_horizontal_space(token)) {
                        next += 1;
                    }
                    let Some(Token::Ident(argument, _)) = subst.get(next) else {
                        self.report(location, "macro stringify operator must be followed by a parameter name");
                        return None;
                    };
                    let Some(&argument_index) = parameter(argument).as_ref() else {
                        self.report(location, format!("can't stringify non-argument ident {argument:?}"));
                        return None;
                    };
                    let text = stringify_argument(&arguments[argument_index]);
                    let spelling = format!("\"{text}\"");
                    result.push_back((Token::String(StrLit::Raw(text.into_boxed_str())), Some(spelling)));
                    last_was_empty_param = false;
                    index = next + 1;
                }
                Token::Punct(Punctuation::TokenRepeat) => {
                    while result.back().is_some_and(|(t, _)| is_horizontal_space(t)) {
                        result.pop_back();
                    }
                    let count = match result.pop_back() {
                        Some((Token::Int(n), _)) => n.max(1).min(1024) as usize,
                        other => {
                            self.report(location, "macro repeat operator ### must be preceded by an integer");
                            if let Some(tok) = other {
                                result.push_back(tok);
                            }
                            index += 1;
                            last_was_empty_param = false;
                            continue;
                        }
                    };
                    index += 1;
                    while subst.get(index).is_some_and(is_horizontal_space) {
                        index += 1;
                    }
                    if index >= subst.len() {
                        self.report(location, "macro repeat operator ### has no right operand");
                        break;
                    }
                    let repeated: Vec<MacroToken> = match &subst[index] {
                        Token::Ident(name, _) if parameter(name).is_some() => {
                            let arg = &arguments[parameter(name).unwrap()];
                            let start = arg.iter().position(|(t, _)| !is_horizontal_space(t)).unwrap_or(arg.len());
                            let end = arg.iter().rposition(|(t, _)| !is_horizontal_space(t)).map_or(start, |i| i + 1);
                            arg[start..end].to_vec()
                        }
                        token => vec![(token.clone(), None)],
                    };
                    for _ in 0..count {
                        result.extend(repeated.iter().cloned());
                    }
                    last_was_empty_param = repeated.is_empty();
                    index += 1;
                }
                Token::Punct(Punctuation::TokenPaste) => {
                    index += 1;
                    while subst.get(index).is_some_and(is_horizontal_space) { index += 1; }
                    if index >= subst.len() {
                        self.report(location, "token paste operator has no right operand");
                        break;
                    }
                    let right_param = match &subst[index] {
                        Token::Ident(name, _) => parameter(name),
                        _ => None,
                    };
                    let is_variadic_rhs = variadic_param_index.is_some() && right_param == variadic_param_index;
                    let mut right: VecDeque<MacroToken> = match right_param {
                        Some(idx) => arguments[idx].iter().cloned().collect(),
                        None => VecDeque::from([(subst[index].clone(), None)]),
                    };
                    while right.front().is_some_and(|(t, _)| is_horizontal_space(t)) {
                        right.pop_front();
                    }
                    while right.back().is_some_and(|(t, _)| is_horizontal_space(t)) {
                        right.pop_back();
                    }
                    if is_variadic_rhs && right.is_empty() {
                        // BYOND/GCC variadic ##: if the variadic argument is empty,
                        // elide an immediately preceding comma (and intervening spaces).
                        let mut trailing_spaces = Vec::new();
                        while result.back().is_some_and(|(t, _)| is_horizontal_space(t)) {
                            trailing_spaces.push(result.pop_back().unwrap());
                        }
                        if result.back().is_some_and(|(t, _)| *t == Token::Punct(Punctuation::Comma)) {
                            result.pop_back();
                        } else {
                            for sp in trailing_spaces.into_iter().rev() {
                                result.push_back(sp);
                            }
                        }
                        last_was_empty_param = true;
                        index += 1;
                        continue;
                    }
                    let left = if last_was_empty_param {
                        None
                    } else {
                        while result.back().is_some_and(|(t, _)| is_horizontal_space(t)) {
                            result.pop_back();
                        }
                        result.pop_back()
                    };
                    match (left, right.front()) {
                        (Some(left), Some(first)) => {
                            if let Some(pasted) = paste_tokens(&left.0, &first.0) {
                                result.push_back((pasted, None));
                                right.pop_front();
                            } else {
                                result.push_back(left);
                            }
                            last_was_empty_param = false;
                        }
                        (Some(left), None) => {
                            result.push_back(left);
                            last_was_empty_param = false;
                        }
                        (None, Some(_)) => {
                            last_was_empty_param = false;
                        }
                        (None, None) => {
                            last_was_empty_param = true;
                        }
                    }
                    result.extend(right);
                    index += 1;
                }
                Token::Ident(name, _) if parameter(name).is_some() => {
                    let arg = &arguments[parameter(name).unwrap()];
                    let has_non_space = arg.iter().any(|(t, _)| !is_horizontal_space(t));
                    result.extend(arg.iter().cloned());
                    last_was_empty_param = !has_non_space;
                    index += 1;
                }
                token => {
                    if !is_horizontal_space(token) {
                        last_was_empty_param = false;
                    }
                    result.push_back((token.clone(), None));
                    index += 1;
                }
            }
        }
        Some(result)
    }

    fn directive(&mut self, hash_location: Location) {
        let mut next = self.next_input();
        while next.as_ref().is_some_and(|token| is_horizontal_space(&token.token)) {
            next = self.next_input();
        }
        let directive = match next {
            Some(LocatedToken { token: Token::Ident(name, _), .. }) => name,
            Some(LocatedToken { token: Token::Punct(Punctuation::Newline), .. }) => {
                self.report(hash_location, "expected a directive name after #");
                self.push_token(hash_location, Token::Punct(Punctuation::Newline));
                return;
            }
            Some(other) => {
                self.report(other.location, "expected a directive name after #");
                self.line_tokens().for_each(drop);
                self.push_token(hash_location, Token::Punct(Punctuation::Newline));
                return;
            }
            None => {
                self.report(hash_location, "unexpected EOF after #");
                self.push_token(hash_location, Token::Punct(Punctuation::Newline));
                return;
            }
        };
        let conditional = matches!(directive.as_str(), "if" | "ifdef" | "ifndef" | "elif" | "else" | "endif");
        if !self.active() && !conditional {
            if matches!(directive.as_str(), "warn" | "error") {
                self.read_message_line();
            } else {
                self.line_tokens().for_each(drop);
            }
            self.push_token(hash_location, Token::Punct(Punctuation::Newline));
            return;
        }

        match directive.as_str() {
            "if" => {
                let parent = self.active();
                let enabled = if parent {
                    self.evaluate_condition(hash_location)
                } else {
                    self.line_tokens().for_each(drop);
                    false
                };
                self.conditionals.push(Conditional { location: hash_location, active: enabled, taken: enabled, saw_else: false });
            }
            "ifdef" | "ifndef" => {
                let ident = {
                    let mut tokens = self.line_tokens().filter(|t| !t.token.is_whitespace());
                    let first = tokens.next();
                    if tokens.count() == 0 { first } else { None }
                };
                let parent = self.active();
                let enabled = match ident {
                    Some(LocatedToken { token: Token::Ident(name, _), .. }) =>
                        parent && (self.is_defined(&name) ^ (directive == "ifndef")),
                    _ => {
                        self.report(hash_location, format!("#{directive} expects one identifier"));
                        false
                    }
                };
                self.conditionals.push(Conditional { location: hash_location, active: enabled, taken: enabled, saw_else: false });
            }
            "elif" => {
                if self.conditionals.is_empty() {
                    self.report(hash_location, "unmatched #elif");
                    self.line_tokens().for_each(drop);
                } else if self.conditionals.last().is_some_and(|conditional| conditional.saw_else) {
                    self.report(hash_location, "#elif after #else");
                    self.line_tokens().for_each(drop);
                } else {
                    let parent = self.parent_active();
                    let condition = if parent {
                        self.evaluate_condition(hash_location)
                    } else {
                        self.line_tokens().for_each(drop);
                        false
                    };
                    let previous = self.conditionals.last().unwrap();
                    let active = parent && !previous.taken && condition;
                    let taken = previous.taken || condition;
                    self.conditionals.last_mut().unwrap().active = active;
                    self.conditionals.last_mut().unwrap().taken = taken;
                }
            }
            "else" => {
                self.expect_empty_line();
                if self.conditionals.is_empty() {
                    self.report(hash_location, "unmatched #else");
                } else if self.conditionals.last().is_some_and(|conditional| conditional.saw_else) {
                    self.report(hash_location, "duplicate #else");
                } else {
                    let parent = self.parent_active();
                    let conditional = self.conditionals.last_mut().unwrap();
                    conditional.saw_else = true;
                    conditional.active = parent && !conditional.taken;
                    conditional.taken = true;
                }
            }
            "endif" => {
                self.expect_empty_line();
                if self.conditionals.pop().is_none() {
                    self.report(hash_location, "unmatched #endif");
                }
            }
            "include" => self.include(hash_location),
            "define" => self.define_directive(hash_location),
            "undef" => self.undef_directive(hash_location),
            "warn" | "error" => self.message_directive(&directive, hash_location),
            "pragma" => self.pragma_directive(hash_location),
            other => {
                const DIRECTIVES: &[&str] = &[
                    "if", "ifdef", "ifndef", "elif", "else", "endif", "include",
                    "define", "undef", "warn", "error", "pragma",
                ];
                let suggestion = DIRECTIVES.iter().filter(|candidate| other.starts_with(**candidate)).max_by_key(|candidate| candidate.len());
                self.report(hash_location, match suggestion {
                    Some(candidate) => format!("unknown directive: #{other}, did you mean #{candidate}"),
                    None => format!("unknown directive: #{other}"),
                });
                self.line_tokens().for_each(drop);
            }
        }
        self.push_token(hash_location, Token::Punct(Punctuation::Newline));
    }

    fn expect_empty_line(&mut self) {
        let line = self.read_line();
        if line.iter().any(|token| !token.token.is_whitespace()) {
            self.report(line.first().map_or(self.last_input_loc, |token| token.location), "unexpected tokens after directive");
        }
    }

    fn include(&mut self, location: Location) {
        let line = self.read_line();
        let Some(index) = line.iter().position(|token| !is_horizontal_space(&token.token)) else {
            self.report(location, "#include expects a quoted filename");
            return;
        };
        let path_token = &line[index];
        if path_token.token == Token::Punct(Punctuation::Less) {
            self.report(path_token.location, "#include <file> library-path includes are not supported; use #include \"file\"");
            return;
        }
        let Some(path_text) = string_contents(&path_token.token) else {
            self.report(path_token.location, "#include expects a quoted filename");
            return;
        };
        if line[index + 1..].iter().any(|token| !is_horizontal_space(&token.token)) {
            self.report(path_token.location, "unexpected tokens after #include filename");
            return;
        }
        let relative = paths::normalize(path_text);
        let Some(source) = self.current_source_path() else {
            self.report(location, "#include outside a source file");
            return;
        };
        let source_dir = source.parent().unwrap_or(Path::new("."));
        let path = self.find_file(paths::join(source_dir, &relative)).or_else(|| {
            if source_dir == self.env_dir() || Path::new(relative.as_ref()).is_absolute()
                || paths::drive_absolute(&relative) {
                None
            } else {
                self.find_file(paths::join(self.env_dir(), &relative))
            }
        });
        let Some(path) = path else {
            self.report(path_token.location, format!("failed to find #include {:?}", relative));
            self.outputs.missing_includes.push(relative.as_ref().into());
            return;
        };
        if let Some(d) = self.dependencies.get_mut() { d.include(&path); }
        match path.extension().and_then(|extension| extension.to_str()) {
            Some(ext) if ext.eq_ignore_ascii_case("dmm") || ext.eq_ignore_ascii_case("dmp") => {
                let map = path.canonicalize().unwrap_or(path);
                if !self.outputs.maps.contains(&map) { self.outputs.maps.push(map); }
            }
            Some(ext) if ext.eq_ignore_ascii_case("dmf") => self.outputs.skins.push(path),
            Some(ext) if ext.eq_ignore_ascii_case("dms") => self.outputs.scripts.push(path),
            Some(ext) if ext.eq_ignore_ascii_case("dm") || ext.eq_ignore_ascii_case("dme") => {
                if let Some(h) = self.fragment.clone() {
                    let id = self.context.get_file(path.strip_prefix(self.env_dir()).unwrap_or(&path));
                    if let Some((id,r)) = id.and_then(|id| h.ranges.get(&id).map(|r| (id,r))).filter(|(_,r)| r.len() == 1) {
                        let recorded = self.history.as_mut().unwrap();
                        recorded.includes.entry(location.file).or_default().push(id);
                        recorded.changes.extend_from_slice(&h.changes[r[0].clone()]);
                        h.replay(r[0].clone(), self);
                    } else { self.report(location, "changed or ambiguous include requires reboot"); }
                    return;
                }
                match self.open_include(path, location) {
                    Ok(input) => {
                        self.inputs.push(input);
                        self.file_depth += 1;
                        // Isolate the included file's indentation from the directive line.
                        self.push_token(location, Token::Punct(Punctuation::Newline));
                    }
                    Err(error) => error.register(self.context),
                }
            }
            Some(extension) => self.report(path_token.location, format!("unknown extension {extension:?}")),
            None => self.report(path_token.location, "filename has no extension"),
        }
    }

    fn open_include(&mut self, path: PathBuf, location: Location) -> Result<Input<'ctx>, DMError> {
        let key = self
            .dependencies
            .get_mut()
            .as_ref()
            .and_then(|d| d.canonical_file_path(&path))
            .unwrap_or_else(|| identity_path(&path));
        if let Some(&previous) = self.include_locations.get(&key) {
            if !self.multiple_includes.contains(&key) {
                return Err(DMError::new(location, format!("duplicate #include {path:?}"))
                    .set_severity(Severity::Warning)
                    .with_note(previous, "previously included here"));
            }
        }
        if self.file_depth >= MAX_RECURSION_DEPTH {
            return Err(DMError::new(location, format!("include nesting exceeds {MAX_RECURSION_DEPTH} levels")));
        }
        let bytes = match self.overlays.get(&key) {
            Some(content) => content.clone(),
            None => fs::read(&path).map_err(|error| {
                DMError::new(location, format!("failed to open file: #include {path:?}")).with_cause(error)
            })?,
        };
        if let Some(d) = self.dependencies.get_mut() {
            d.source(&path, &bytes, self.overlays.contains_key(&key));
        }
        let registered = path.strip_prefix(self.env_dir()).unwrap_or(&path);
        let id = self.context.register_file(registered);
        let mut lexer = Lexer::new(self.context, id, bytes);
        lexer.names = self.lexer_names.clone();
        self.include_locations.entry(key.clone()).or_insert(location);
        if let Some(h) = &mut self.history {
            h.source_paths.insert(id,path.clone());
            h.includes.entry(location.file).or_default().push(id);
            let stamp = self.dependencies.get_mut().as_ref().and_then(|d| d.file_stamp(&path))
                .or_else(|| crate::dependencies::FileStamp::from_metadata(&path.metadata().ok()?));
            if let Some(stamp) = stamp { h.stamps.insert(id, stamp); }
            h.ranges.entry(id).or_default().push(h.changes.len()..h.changes.len());
        }
        Ok(Input::File { lexer, path, key, id })
    }

    fn define_directive(&mut self, directive_location: Location) {
        let line = self.read_line_ws();
        let Some(name_index) = line.iter().position(|token| !is_horizontal_space(&token.token)) else {
            self.report(directive_location, "#define expects a macro name");
            return;
        };
        let Some(LocatedToken { token: Token::Ident(name, whitespace), location }) = line.get(name_index).cloned() else {
            self.report(directive_location, "#define expects a macro name");
            return;
        };
        let mut cursor = name_index + 1;
        while line.get(cursor).is_some_and(|token| is_horizontal_space(&token.token)) {
            cursor += 1;
        }
        let mut params = Vec::new();
        let mut variadic = false;
        let function = line.get(cursor).is_some_and(|token| token.token == Token::Punct(Punctuation::LParen)) && !whitespace;
        if function {
            cursor += 1;
            loop {
                while line.get(cursor).is_some_and(|token| is_horizontal_space(&token.token)) {
                    cursor += 1;
                }
                match line.get(cursor).map(|token| &token.token) {
                    Some(Token::Punct(Punctuation::RParen)) => { cursor += 1; break; }
                    Some(Token::Punct(Punctuation::Ellipsis)) => {
                        params.push("__VA_ARGS__".to_owned());
                        variadic = true;
                        cursor += 1;
                    }
                    Some(Token::Ident(param, _)) => {
                        params.push(param.to_string());
                        cursor += 1;
                        while line.get(cursor).is_some_and(|token| is_horizontal_space(&token.token)) {
                            cursor += 1;
                        }
                        if line.get(cursor).is_some_and(|token| token.token == Token::Punct(Punctuation::Ellipsis)) {
                            variadic = true;
                            cursor += 1;
                        }
                    }
                    _ => {
                        self.report(location, "malformed macro parameters, expected name");
                        return;
                    }
                }
                while line.get(cursor).is_some_and(|token| is_horizontal_space(&token.token)) {
                    cursor += 1;
                }
                match line.get(cursor).map(|token| &token.token) {
                    Some(Token::Punct(Punctuation::Comma)) if !variadic => cursor += 1,
                    Some(Token::Punct(Punctuation::RParen)) => { cursor += 1; break; }
                    _ => {
                        self.report(location, if variadic {
                            "only the last parameter of a macro may be variadic".to_owned()
                        } else {
                            "malformed macro parameters, expected comma".to_owned()
                        });
                        return;
                    }
                }
            }
        }
        let subst = line.into_iter().skip(cursor).map(|token| token.token).collect();
        let define = if function {
            Define::Function { params, subst, variadic }
        } else {
            Define::Constant { subst }
        };
        if name == "FILE_DIR" {
            let source = self.current_source_path().unwrap_or(&self.env_file);
            let path = Self::file_dir_path(&self.env_file, source, define.substitution());
            self.file_dirs.push(path);
        }
        if let Some(h) = &mut self.history {
            h.record_define(name.as_str(), location, &define, &self.file_dirs);
        }
        if let Some(previous) = self.defines.insert(name.to_string(), (location, define)) {
            if name != "FILE_DIR" {
                DMError::new(location, format!("macro redefined: {name}"))
                    .set_severity(Severity::Warning)
                    .with_note(previous, format!("previous definition of {name}"))
                    .register(self.context);
            }
        }
    }

    fn undef_directive(&mut self, directive_location: Location) {
        let line = self.read_line();
        let Some(name) = one_identifier(&line) else {
            self.report(directive_location, "#undef expects one identifier");
            return;
        };
        let location = line.first().map_or(directive_location, |token| token.location);
        if self.defines.remove(name).is_some() {
            if let Some(h) = &mut self.history { h.changes.push((name.into(), None, None)); }
            if name == "FILE_DIR" {
                self.file_dirs.pop();
            }
        } else {
            DMError::new(location, format!("macro undefined while not defined: {name}"))
                .set_severity(Severity::Warning)
                .register(self.context);
        }
    }

    fn read_message_line(&mut self) -> String {
        let mut tokens = Vec::new();
        while let Some(token) = self.next_input_ws() {
            if token.token == Token::Punct(Punctuation::Newline) {
                break;
            }
            if tokens.is_empty() && is_horizontal_space(&token.token) {
                continue;
            }
            let is_string = string_contents(&token.token).is_some();
            tokens.push(token);
            // #warn/#error strings consume their physical newline in the lexer.
            if is_string {
                break;
            }
        }
        if tokens.len() == 1 {
            if let Some(text) = string_contents(&tokens[0].token) {
                return text.trim_end_matches(['\r', '\n']).to_owned();
            }
        }
        tokens_text(&tokens).trim_end_matches(['\r', '\n']).to_owned()
    }

    fn message_directive(&mut self, directive: &str, location: Location) {
        let text = self.read_message_line();
        DMError::new(location, format!("#{directive} {text}"))
            .set_severity(if directive == "warn" { Severity::Warning } else { Severity::Error })
            .register(self.context);
    }

    fn pragma_directive(&mut self, location: Location) {
        let line = self.read_line();
        let tokens: Vec<&LocatedToken> = line
            .iter()
            .filter(|token| !is_horizontal_space(&token.token))
            .collect();
        let Some(first) = tokens.first() else {
            return;
        };
        let Token::Ident(command, _) = &first.token else {
            return;
        };
        let prev_syntax = self.pragma_state.syntax_state();
        match command.as_str() {
            "multiple" => {
                if let Some(key) = self.current_source_key() {
                    self.multiple_includes.insert(key.to_owned());
                }
            }
            "push" => {
                self.pragma_stack.push(self.pragma_state.clone());
            }
            "pop" => {
                if let Some(saved) = self.pragma_stack.pop() {
                    self.pragma_state = saved;
                    self.context.set_pragmas(self.pragma_state.clone());
                } else {
                    self.report(location, "'#pragma pop' without a preceding push");
                }
            }
            "compatibility" => {
                let version = match tokens.get(1).map(|t| &t.token) {
                    Some(Token::Int(v)) => Some(*v),
                    Some(Token::Punct(Punctuation::Sub)) => match tokens.get(2).map(|t| &t.token) {
                        Some(Token::Int(v)) => Some(-*v),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(version) = version {
                    if version <= 0 {
                        self.pragma_state.compatibility = DM_VERSION;
                        self.pragma_state.math = MathMode::Accurate;
                    } else {
                        if version < 515 {
                            DMError::new(
                                location,
                                "#pragma compatibility is only supported for version 515 or higher",
                            )
                            .set_severity(Severity::Warning)
                            .register(self.context);
                        }
                        let effective = version.min(DM_VERSION);
                        self.pragma_state.compatibility = effective;
                        if effective <= 515 {
                            self.pragma_state.math = MathMode::Fast;
                        }
                    }
                    self.context.set_pragmas(self.pragma_state.clone());
                } else {
                    self.report(location, "#pragma compatibility expects a version number");
                }
            }
            "math" => {
                match tokens.get(1).map(|t| &t.token) {
                    Some(Token::Ident(mode, _)) if mode == "fast" => {
                        self.pragma_state.math = MathMode::Fast;
                        self.context.set_pragmas(self.pragma_state.clone());
                    }
                    Some(Token::Ident(mode, _)) if mode == "accurate" => {
                        self.pragma_state.math = MathMode::Accurate;
                        self.context.set_pragmas(self.pragma_state.clone());
                    }
                    _ => {
                        self.report(location, "#pragma math expects `fast` or `accurate`");
                    }
                }
            }
            "syntax" => {
                let mode = match tokens.get(1).map(|t| &t.token) {
                    Some(Token::Ident(m, _)) if m == "C" => SyntaxMode::C,
                    Some(Token::Ident(m, _)) if m == "DM" => SyntaxMode::Dm,
                    _ => {
                        self.report(location, "expected C or DM");
                        return;
                    }
                };
                match tokens.get(2).map(|t| &t.token) {
                    None => {
                        self.pragma_state.for_syntax = mode;
                        self.pragma_state.switch_syntax = mode;
                    }
                    Some(Token::Ident(target, _)) if target == "for" => {
                        self.pragma_state.for_syntax = mode;
                    }
                    Some(Token::Ident(target, _)) if target == "switch" => {
                        self.pragma_state.switch_syntax = mode;
                    }
                    Some(_) => {
                        self.report(location, "#pragma syntax target must be `for` or `switch`");
                        return;
                    }
                }
                self.context.set_pragmas(self.pragma_state.clone());
            }
            "ignore" | "warn" | "error" => {
                let level = match command.as_str() {
                    "ignore" => WarningLevel::Ignore,
                    "warn" => WarningLevel::Warn,
                    "error" => WarningLevel::Error,
                    _ => unreachable!(),
                };
                if tokens.len() < 2 {
                    self.report(location, "expected warning, comma, or end of line");
                    return;
                }
                let mut i = 1;
                while i < tokens.len() {
                    let Token::Ident(name, _) = &tokens[i].token else {
                        self.report(tokens[i].location, "expected warning, comma, or end of line");
                        return;
                    };
                    self.pragma_state.warnings.insert(name.to_string(), level);
                    i += 1;
                    if i < tokens.len() {
                        if tokens[i].token == Token::Punct(Punctuation::Comma) {
                            i += 1;
                        } else {
                            self.report(tokens[i].location, "expected warning, comma, or end of line");
                            return;
                        }
                    }
                }
                self.context.set_pragmas(self.pragma_state.clone());
            }
            _ => {
                // Unknown pragmas are deliberately ignored for compatibility.
            }
        }
        let next_syntax = self.pragma_state.syntax_state();
        if next_syntax != prev_syntax {
            self.push_token(location, Token::Pragma(next_syntax));
        }
    }

    fn evaluate_condition(&mut self, location: Location) -> bool {
        let prev = self.evaluating_condition;
        self.evaluating_condition = true;
        while let Some(token) = self.next_input() {
            if token.token == Token::Punct(Punctuation::Newline) {
                break;
            }
            self.last_input_loc = token.location;
            self.process(token.token, token.location, true, false);
        }
        self.evaluating_condition = prev;
        self.output.make_contiguous();
        let result = ConditionParser::new(self, self.output.as_slices().0, location).parse()
            .map(|value| value.truthy());
        self.output.clear();
        match result {
            Ok(value) => value,
            Err(error) => {
                error.register(self.context);
                false
            }
        }
    }

    fn file_dir_path(env_file: &Path, source_file: &Path, subst: &[Token]) -> PathBuf {
        let rendered;
        let path = match subst {
            [Token::String(text)] => text.as_str(),
            [Token::Resource(path)] => path.as_str(),
            _ => {
                rendered = subst.iter().map(ToString::to_string).collect::<String>();
                &rendered
            }
        };
        let path = paths::normalize(path.trim().trim_matches(['\'', '"']));
        let base = source_file.parent().or_else(|| env_file.parent()).unwrap_or(Path::new("."));
        paths::join(base, &path)
    }

    fn resolve_resource(&self, resource: String) -> String {
        let normalized = paths::normalize(&resource);
        let locate = |directory: &Path| {
            let candidate = paths::join(directory, &normalized);
            let candidate = match &mut *self.dependencies.borrow_mut() {
                Some(d) => d.resource(candidate, &self.case_cache).map(Cow::Owned),
                None => self.case_cache.file(&candidate),
            }?;
            let relative = candidate.strip_prefix(self.env_dir()).unwrap_or(&candidate);
            Some(paths::normalize(&relative.to_string_lossy()).into_owned())
        };
        if let Some(found) = locate(self.env_dir()) {
            return found;
        }
        if !Path::new(normalized.as_ref()).is_absolute() && !paths::drive_absolute(&normalized) {
            if let Some(found) = self.file_dirs.iter().rev().find_map(|dir| locate(dir)) {
                return found;
            }
        }
        match normalized {
            Cow::Borrowed(_) => resource,
            Cow::Owned(path) => path,
        }
    }

    fn file_exists(&self, location: Location, path: &str) -> Result<bool, DMError> {
        let fallback;
        let source = match self.source_path_for_id(location.file) {
            Some(path) => path,
            None => {
                fallback = self.env_dir().join(&*self.context.file_path(location.file));
                &fallback
            }
        };
        let current = source.parent().ok_or_else(|| DMError::new(location, format!("fexists() file has no parent: {source:?}")))?;
        Ok(self.find_file(paths::join(current, &paths::normalize(path))).is_some())
    }
}

impl Iterator for Preprocessor<'_> {
    type Item = LocatedToken;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(token) = self.output.pop_front() {
                return Some(token);
            }
            if self.finished {
                return None;
            }
            let Some(token) = self.next_input() else {
                while let Some(conditional) = self.conditionals.pop() {
                    self.report(conditional.location, "unterminated #if/#ifdef");
                }
                self.finished = true;
                return None;
            };
            // A continuation suppresses the layout newline, but a directive
            // on the following physical line still controls compilation.
            // Object-like macros can themselves expand to a directive.
            let expanded_hash = matches!(self.inputs.last(), Some(Input::Expansion { .. } | Input::ConstExpansion { .. }))
                && matches!(token.token, Token::Punct(Punctuation::Hash));
            let line_start = self.line_start || expanded_hash
                || (token.location.file == self.last_input_loc.file && token.location.line > self.last_input_loc.line);
            self.last_input_loc = token.location;
            let directive = line_start && matches!(token.token, Token::Punct(Punctuation::Hash));
            self.line_start = match token.token {
                Token::DocComment(_) if line_start => true,
                Token::Punct(Punctuation::Newline) => true,
                Token::Punct(Punctuation::Space | Punctuation::Tab) if line_start => true,
                _ => false,
            };
            let emitted = self.process(token.token, token.location, false, line_start);
            if directive {
                self.line_start = true;
            }
            if let Some(tok) = emitted {
                return Some(tok);
            }
        }
    }
}

fn identity_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

fn own_spelling(token: &Token, raw: &str) -> Option<String> {
    let plain = match token {
        Token::Ident(name, _) => name.as_str() == raw,
        Token::Punct(punctuation) => punctuation.as_str() == raw,
        Token::DocComment(_) => true,
        _ => false,
    };
    (!plain).then(|| raw.to_owned())
}

fn is_horizontal_space(token: &Token) -> bool {
    matches!(token, Token::DocComment(_) | Token::Punct(Punctuation::Space | Punctuation::Tab))
}

fn one_identifier(tokens: &[LocatedToken]) -> Option<&str> {
    let mut tokens = tokens.iter().filter(|token| !token.token.is_whitespace());
    let name = match tokens.next().map(|token| &token.token) {
        Some(Token::Ident(name, _)) => Some(name.as_str()),
        _ => None,
    }?;
    if tokens.next().is_some() { None } else { Some(name) }
}

fn string_contents(token: &Token) -> Option<&str> {
    match token {
        Token::String(StrLit::Cooked(text) | StrLit::Raw(text)) => Some(text),
        _ => None,
    }
}

fn stringify_argument(tokens: &[MacroToken]) -> String {
    let mut text = String::new();
    for (token, raw) in tokens {
        match token {
            Token::DocComment(_) => {}
            _ => {
                if let Some(raw) = raw {
                    text.push_str(raw);
                } else {
                    match token {
                        Token::Int(n) => text.push_str(&n.to_string()),
                        Token::String(StrLit::Cooked(s)) => {
                            if s.contains('\n') {
                                text.push_str("{\"");
                                text.push_str(s);
                                text.push_str("\"}");
                            } else {
                                text.push('"');
                                text.push_str(s);
                                text.push('"');
                            }
                        }
                        other => text.push_str(&other.to_string()),
                    }
                }
            }
        }
    }
    text
}

fn tokens_text(tokens: &[LocatedToken]) -> String {
    let mut text = String::new();
    for token in tokens {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&token.token.to_string());
    }
    text
}

fn paste_tokens(left: &Token, right: &Token) -> Option<Token> {
    fn text(token: &Token) -> Option<String> {
        match token {
            Token::Ident(name, _) => Some(name.to_string()),
            Token::Int(number) => Some(number.to_string()),
            _ => None,
        }
    }
    let joined = format!("{}{}", text(left)?, text(right)?);
    let whitespace = matches!(right, Token::Ident(_, true));
    if let Ok(number) = joined.parse::<i32>() {
        Some(Token::Int(number))
    } else if joined.chars().next().is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && joined.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
    {
        Some(Token::Ident(joined.into(), whitespace))
    } else {
        None
    }
}

fn command_line_tokens(value: &str) -> Vec<Token> {
    if value.is_empty() {
        return Vec::new();
    }
    let (negative, unsigned) = value.strip_prefix('-').map_or((false, value), |v| (true, v));
    let number = if let Some(hex) = unsigned.strip_prefix("0x").or_else(|| unsigned.strip_prefix("0X")) {
        i32::from_str_radix(hex, 16).ok()
    } else if let Some(binary) = unsigned.strip_prefix("0b").or_else(|| unsigned.strip_prefix("0B")) {
        i32::from_str_radix(binary, 2).ok()
    } else if let Some(octal) = unsigned.strip_prefix("0o").or_else(|| unsigned.strip_prefix("0O")) {
        i32::from_str_radix(octal, 8).ok()
    } else {
        unsigned.parse::<i32>().ok()
    };
    if let Some(number) = number {
        let number = if negative { number.saturating_neg() } else { number };
        return vec![Token::Int(number)];
    }
    if let Ok(number) = value.parse::<f32>() {
        return vec![Token::Float(number)];
    }
    vec![Token::Ident(value.into(), false)]
}

#[derive(Debug, Clone)]
enum ConditionValue<'a> {
    Null,
    Number(f32),
    Text(&'a str),
}

impl ConditionValue<'_> {
    fn truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Number(number) => *number != 0.0,
            Self::Text(text) => !text.is_empty(),
        }
    }

    fn number(&self, location: Location) -> Result<f32, DMError> {
        match self {
            Self::Null => Ok(0.0),
            Self::Number(number) => Ok(*number),
            Self::Text(_) => Err(DMError::new(location, "expected a numeric preprocessor value")),
        }
    }
}

struct ConditionParser<'a, 'ctx> {
    preprocessor: &'a Preprocessor<'ctx>,
    tokens: &'a [LocatedToken],
    cursor: usize,
    location: Location,
}

impl<'a, 'ctx> ConditionParser<'a, 'ctx> {
    fn new(preprocessor: &'a Preprocessor<'ctx>, tokens: &'a [LocatedToken], location: Location) -> Self {
        Self { preprocessor, tokens, cursor: 0, location }
    }

    fn parse(mut self) -> Result<ConditionValue<'a>, DMError> {
        if self.tokens.iter().all(|token| token.token.is_whitespace()) {
            return Err(DMError::new(self.location, "empty #if expression"));
        }
        let value = self.ternary(true)?;
        if let Some(token) = self.peek() {
            return Err(DMError::new(token.location, format!("unexpected token in #if expression: {}", token.token)));
        }
        Ok(value)
    }

    fn skip_space(&mut self) {
        while self.tokens.get(self.cursor).is_some_and(|token| token.token.is_whitespace()) {
            self.cursor += 1;
        }
    }

    fn peek(&mut self) -> Option<&'a LocatedToken> {
        self.skip_space();
        self.tokens.get(self.cursor)
    }

    fn take(&mut self) -> Option<&'a LocatedToken> {
        self.skip_space();
        let token = self.tokens.get(self.cursor)?;
        self.cursor += 1;
        Some(token)
    }

    fn punct(&mut self, punctuation: Punctuation) -> bool {
        if self.peek().is_some_and(|token| token.token == Token::Punct(punctuation)) {
            self.cursor += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, punctuation: Punctuation) -> Result<(), DMError> {
        if self.punct(punctuation) {
            Ok(())
        } else {
            Err(DMError::new(self.location, format!("expected {punctuation} in #if expression")))
        }
    }

    fn ternary(&mut self, eval: bool) -> Result<ConditionValue<'a>, DMError> {
        let condition = self.binary(0, eval)?;
        if self.punct(Punctuation::QuestionMark) {
            let cond_truthy = condition.truthy();
            let if_true = self.ternary(eval && cond_truthy)?;
            if !self.punct(Punctuation::Colon) && !self.punct(Punctuation::CloseColon) {
                return Err(DMError::new(self.location, "expected : in #if expression"));
            }
            let if_false = self.ternary(eval && !cond_truthy)?;
            Ok(if cond_truthy { if_true } else { if_false })
        } else {
            Ok(condition)
        }
    }

    fn binary(&mut self, minimum_precedence: u8, eval: bool) -> Result<ConditionValue<'a>, DMError> {
        let mut left = self.unary(eval)?;
        loop {
            let Some((operator, precedence)) = self.peek_binary() else { break };
            if precedence < minimum_precedence {
                break;
            }
            self.take();
            let rhs_eval = match operator {
                Punctuation::And => eval && left.truthy(),
                Punctuation::Or => eval && !left.truthy(),
                _ => eval,
            };
            let right = self.binary(precedence + 1, rhs_eval)?;
            left = if eval {
                apply_binary(operator, left, right, self.location)?
            } else {
                ConditionValue::Number(0.0)
            };
        }
        Ok(left)
    }

    fn peek_binary(&mut self) -> Option<(Punctuation, u8)> {
        let Token::Punct(operator) = &self.peek()?.token else { return None };
        let precedence = match *operator {
            Punctuation::Or => 1,
            Punctuation::And => 2,
            Punctuation::BitOr => 3,
            Punctuation::BitXor => 4,
            Punctuation::BitAnd => 5,
            Punctuation::Eq | Punctuation::NotEq | Punctuation::LessGreater | Punctuation::Equiv | Punctuation::NotEquiv => 6,
            Punctuation::Less | Punctuation::LessEq | Punctuation::Greater | Punctuation::GreaterEq | Punctuation::LessOrGreater => 7,
            Punctuation::LShift | Punctuation::RShift => 8,
            Punctuation::Add | Punctuation::Sub => 9,
            Punctuation::Mul | Punctuation::Slash | Punctuation::Mod | Punctuation::FloatMod => 10,
            Punctuation::Pow => 11,
            _ => return None,
        };
        Some((*operator, precedence))
    }

    fn unary(&mut self, eval: bool) -> Result<ConditionValue<'a>, DMError> {
        let Some(token) = self.peek() else {
            return Err(DMError::new(self.location, "expected a preprocessor expression"));
        };
        let Token::Punct(operator) = token.token else { return self.primary(eval) };
        match operator {
            Punctuation::Not | Punctuation::BitNot | Punctuation::Add | Punctuation::Sub => {
                self.take();
                let value = self.unary(eval)?;
                if !eval {
                    return Ok(ConditionValue::Number(0.0));
                }
                match operator {
                    Punctuation::Not => Ok(ConditionValue::Number((!value.truthy()) as u8 as f32)),
                    Punctuation::BitNot => Ok(ConditionValue::Number((!(value.number(token.location)? as i32)) as f32)),
                    Punctuation::Add => Ok(ConditionValue::Number(value.number(token.location)?)),
                    Punctuation::Sub => Ok(ConditionValue::Number(-value.number(token.location)?)),
                    _ => unreachable!(),
                }
            }
            _ => self.primary(eval),
        }
    }

    fn primary(&mut self, eval: bool) -> Result<ConditionValue<'a>, DMError> {
        let token = self.take().ok_or_else(|| DMError::new(self.location, "expected a preprocessor expression"))?;
        match &token.token {
            Token::Int(number) => Ok(ConditionValue::Number(*number as f32)),
            Token::Float(number) => Ok(ConditionValue::Number(*number as f32)),
            Token::String(text) => Ok(ConditionValue::Text(text.as_str())),
            Token::Resource(text) => Ok(ConditionValue::Text(text)),
            Token::Punct(Punctuation::LParen) => {
                let value = self.ternary(eval)?;
                self.expect(Punctuation::RParen)?;
                Ok(value)
            }
            Token::Ident(name, _) if name == "null" => Ok(ConditionValue::Null),
            Token::Ident(name, _) if name == "defined" => {
                self.expect(Punctuation::LParen)?;
                let argument = self.take().ok_or_else(|| DMError::new(token.location, "defined() expects an identifier"))?;
                let Token::Ident(argument, _) = &argument.token else {
                    return Err(DMError::new(argument.location, "defined() expects an identifier"));
                };
                let defined = self.preprocessor.is_defined(argument);
                self.expect(Punctuation::RParen)?;
                Ok(ConditionValue::Number(defined as u8 as f32))
            }
            Token::Ident(name, _) if name == "fexists" => {
                self.expect(Punctuation::LParen)?;
                let argument = self.ternary(eval)?;
                self.expect(Punctuation::RParen)?;
                if !eval {
                    return Ok(ConditionValue::Number(0.0));
                }
                let ConditionValue::Text(path) = argument else {
                    return Err(DMError::new(token.location, "fexists() expects a string path"));
                };
                Ok(ConditionValue::Number(self.preprocessor.file_exists(token.location, path)? as u8 as f32))
            }
            Token::Ident(name, _) => {
                if !eval {
                    Ok(ConditionValue::Number(0.0))
                } else {
                    Err(DMError::new(token.location, format!("unknown variable: {name}")))
                }
            }
            other => Err(DMError::new(token.location, format!("unexpected token in #if expression: {other}"))),
        }
    }
}

fn apply_binary<'a>(
    operator: Punctuation,
    left: ConditionValue<'a>,
    right: ConditionValue<'a>,
    location: Location,
) -> Result<ConditionValue<'a>, DMError> {
    use ConditionValue::{Null, Number, Text};
    match operator {
        Punctuation::And => return Ok(Number((left.truthy() && right.truthy()) as u8 as f32)),
        Punctuation::Or => return Ok(Number((left.truthy() || right.truthy()) as u8 as f32)),
        Punctuation::Eq | Punctuation::Equiv | Punctuation::NotEq | Punctuation::LessGreater | Punctuation::NotEquiv => {
            let equal = match (&left, &right) {
                (Null, Null) => true,
                (Number(a), Number(b)) => a == b,
                (Text(a), Text(b)) => a == b,
                (Null, Number(number)) | (Number(number), Null) => *number == 0.0,
                _ => false,
            };
            let equal = if matches!(operator, Punctuation::NotEq | Punctuation::LessGreater | Punctuation::NotEquiv) { !equal } else { equal };
            return Ok(Number(equal as u8 as f32));
        }
        Punctuation::Less | Punctuation::LessEq | Punctuation::Greater | Punctuation::GreaterEq | Punctuation::LessOrGreater => {
            let ordering = match (&left, &right) {
                (Text(a), Text(b)) => a.partial_cmp(b),
                _ => left.number(location)?.partial_cmp(&right.number(location)?),
            };
            if operator == Punctuation::LessOrGreater {
                let cmp = match ordering {
                    Some(std::cmp::Ordering::Less) => -1.0,
                    Some(std::cmp::Ordering::Equal) => 0.0,
                    Some(std::cmp::Ordering::Greater) => 1.0,
                    None => 0.0,
                };
                return Ok(Number(cmp));
            }
            let result = match (operator, ordering) {
                (_, None) => false,
                (Punctuation::Less, Some(order)) => order.is_lt(),
                (Punctuation::LessEq, Some(order)) => order.is_le(),
                (Punctuation::Greater, Some(order)) => order.is_gt(),
                (Punctuation::GreaterEq, Some(order)) => order.is_ge(),
                _ => unreachable!(),
            };
            return Ok(Number(result as u8 as f32));
        }
        _ => {}
    }
    let a = left.number(location)?;
    let b = right.number(location)?;
    let value = match operator {
        Punctuation::Add => a + b,
        Punctuation::Sub => a - b,
        Punctuation::Mul => a * b,
        Punctuation::Slash => a / b,
        Punctuation::Pow => a.powf(b),
        Punctuation::Mod | Punctuation::FloatMod => a % b,
        Punctuation::LShift => ((a as i32).wrapping_shl(b as u32)) as f32,
        Punctuation::RShift => ((a as i32).wrapping_shr(b as u32)) as f32,
        Punctuation::BitAnd => ((a as i32) & (b as i32)) as f32,
        Punctuation::BitOr => ((a as i32) | (b as i32)) as f32,
        Punctuation::BitXor => ((a as i32) ^ (b as i32)) as f32,
        _ => return Err(DMError::new(location, format!("unsupported preprocessor operator: {operator}"))),
    };
    Ok(Number(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlays_and_define_iter_work_without_disk_writes() {
        let base = std::env::temp_dir().join(format!("dmrun-lang-overlay-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let dme = base.join("world.dme");
        let inc = base.join("defs.dm");
        fs::write(&dme, "#include \"defs.dm\"\n/world\n\tvar/val = OVERLAY_VAL\n").unwrap();
        fs::write(&inc, "#define OVERLAY_VAL 10\n").unwrap();

        let mut overlays = HashMap::new();
        overlays.insert(inc.clone(), b"#define OVERLAY_VAL 42\n".to_vec());

        let ctx = Context::default();
        let mut pp = Preprocessor::with_overlays(&ctx, dme.clone(), true, overlays).unwrap();
        let tree = crate::parser::parse(&ctx, crate::indents::IndentProcessor::new(&ctx, pp.by_ref()));

        assert!(ctx.errors().is_empty(), "unexpected errors: {:?}", &*ctx.errors());
        assert!(pp.defines().iter().any(|(name, _)| name == "OVERLAY_VAL"));
        let files = ctx.clone_file_list();
        assert_eq!(files.len(), 2);
        let id = files.iter_with_ids().find(|(_, p)| p.ends_with("defs.dm")).unwrap().0;
        assert!(files.get_path(id).is_some());
        let world_val = tree.find("/world").unwrap().get_value("val").unwrap();
        assert_eq!(world_val.constant, Some(crate::constants::Constant::Float(42.0)));

        let deps = pp.take_dependencies().unwrap();
        assert_eq!(deps.included_files().count(), 2);
        let _ = fs::remove_dir_all(&base);
    }
}
