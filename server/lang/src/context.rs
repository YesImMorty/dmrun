use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use crate::FastMap;
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::sync::Arc;
use crate::{indents, objtree, parser, preprocessor};

/// Trigonometric precision mode controlled by `#pragma math` and `#pragma compatibility`.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum MathMode {
    #[default]
    Accurate,
    Fast,
}

/// Statement syntax flavor controlled by `#pragma syntax <C|DM> [for|switch]`.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SyntaxMode {
    #[default]
    Dm,
    C,
}

/// Active statement syntax modes propagated from the preprocessor to the parser.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SyntaxState {
    pub for_syntax: SyntaxMode,
    pub switch_syntax: SyntaxMode,
}

/// Per-warning diagnostic severity configured by `#pragma <ignore|warn|error>`.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum WarningLevel {
    Ignore,
    Warn,
    Error,
}

/// Compiler pragma state managed by `#pragma` and saved/restored by `#pragma push`/`#pragma pop`.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PragmaState {
    pub compatibility: i32,
    pub math: MathMode,
    pub for_syntax: SyntaxMode,
    pub switch_syntax: SyntaxMode,
    pub optimize_pow: bool,
    pub warnings: HashMap<String, WarningLevel>,
}

impl Default for PragmaState {
    fn default() -> Self {
        Self {
            compatibility: crate::builtins::DM_VERSION,
            math: MathMode::Accurate,
            for_syntax: SyntaxMode::Dm,
            switch_syntax: SyntaxMode::Dm,
            optimize_pow: true,
            warnings: HashMap::new(),
        }
    }
}

impl PragmaState {
    pub fn syntax_state(&self) -> SyntaxState {
        SyntaxState {
            for_syntax: self.for_syntax,
            switch_syntax: self.switch_syntax,
        }
    }
}

/// Stable identifier for a source file registered with a Context.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash, serde::Serialize, serde::Deserialize)]
pub struct FileId(u16);

impl FileId {
    const BUILTINS: Self = Self(0);
    const FIRST_SOURCE: Self = Self(1);
    const INVALID: Self = Self(u16::MAX);

    pub const fn is_builtins(self) -> bool {
        self.0 == Self::BUILTINS.0
    }

    pub const fn is_valid_source(self) -> bool {
        self.0 >= Self::FIRST_SOURCE.0 && self.0 != Self::INVALID.0
    }

    pub const fn index(self) -> u16 {
        self.0
    }
}

/// File, line and column of a source construct. Lines and columns are 1-based.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash, serde::Serialize, serde::Deserialize)]
pub struct Location {
    pub file: FileId,
    pub line: u32,
    pub column: u16,
}

impl Location {
    pub const fn builtins() -> Self {
        Self { file: FileId::BUILTINS, line: 1, column: 1 }
    }

    pub fn is_builtins(self) -> bool {
        self.file == FileId::BUILTINS
    }

    /// Pack the location without discarding any of its fields.
    pub fn pack(self) -> u64 {
        ((self.file.0 as u64) << 48) | ((self.line as u64) << 16) | self.column as u64
    }

    pub(crate) fn unpack(bits: u64) -> Self {
        Self { file: FileId((bits >> 48) as u16), line: (bits >> 16) as u32, column: bits as u16 }
    }

    pub fn add_columns(mut self, columns: u16) -> Self {
        self.column = self.column.saturating_add(columns);
        self
    }

    /// Previous source position, used by directive history snapshots.
    pub const fn pred(mut self) -> Self {
        if self.column > 0 {
            self.column -= 1;
        } else if self.line > 0 {
            self.line -= 1;
            self.column = u16::MAX;
        } else if self.file.0 > FileId::FIRST_SOURCE.0 && self.file.0 != FileId::INVALID.0 {
            self.file.0 -= 1;
            self.line = u32::MAX;
            self.column = u16::MAX;
        }
        self
    }
}

pub(crate) trait HasLocation {
    fn location(&self) -> Location;
}

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, serde::Serialize, serde::Deserialize)]
pub enum Severity {
    #[default]
    Error,
    Warning,
    Info,
    Hint,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
            Self::Hint => "hint",
        })
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DiagnosticNote {
    pub location: Location,
    pub description: String,
}

/// A source diagnostic with structured location and optional notes/cause.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[must_use]
pub struct DMError {
    location: Location,
    severity: Severity,
    description: String,
    // Bincode is positional (not self-describing), so never use skip_serializing_if here.
    warning_name: Option<String>,
    notes: Vec<DiagnosticNote>,
    #[serde(skip)]
    cause: Option<Box<dyn Error + Send + Sync>>,
}

impl DMError {
    pub fn new(location: Location, description: impl Into<String>) -> Self {
        Self {
            location,
            severity: Severity::Error,
            description: description.into(),
            warning_name: None,
            notes: Vec::new(),
            cause: None,
        }
    }

    pub fn with_warning_name(mut self, name: impl Into<String>) -> Self {
        self.warning_name = Some(name.into());
        self
    }

    pub fn warning_name(&self) -> Option<&str> {
        self.warning_name.as_deref()
    }

    pub fn with_cause<E: Error + Send + Sync + 'static>(mut self, cause: E) -> Self {
        self.notes.push(DiagnosticNote { location: self.location, description: cause.to_string() });
        self.cause = Some(Box::new(cause));
        self
    }

    pub fn set_severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    pub fn with_note(mut self, location: Location, description: impl Into<String>) -> Self {
        self.notes.push(DiagnosticNote { location, description: description.into() });
        self
    }

    pub fn with_location(mut self, location: Location) -> Self {
        self.location = location;
        self
    }

    pub fn location(&self) -> Location { self.location }
    pub fn severity(&self) -> Severity { self.severity }
    pub fn description(&self) -> &str { &self.description }
    pub fn notes(&self) -> &[DiagnosticNote] { &self.notes }

    pub fn register(self, context: &Context) {
        context.register_error(self);
    }
}

impl fmt::Display for DMError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}: {}: {}", self.location.file.0, self.location.line, self.location.column, self.severity, self.description)
    }
}

impl Error for DMError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_deref().map(|cause| cause as &(dyn Error + 'static))
    }
}

/// Source file registry. Registration is idempotent for identical paths.
#[derive(Debug, Default, Clone)]
pub struct FileList {
    paths: Vec<Arc<Path>>,
    ids: FastMap<Arc<Path>, FileId>,
}

impl FileList {
    pub fn register(&mut self, path: &Path) -> FileId {
        if let Some(id) = self.ids.get(path) {
            return *id;
        }
        assert!(self.paths.len() < (u16::MAX - 1) as usize, "source file limit exceeded");
        let id = FileId(self.paths.len() as u16 + 1);
        let path = Arc::<Path>::from(path);
        self.paths.push(path.clone());
        self.ids.insert(path, id);
        id
    }

    pub fn get_id(&self, path: &Path) -> Option<FileId> {
        self.ids.get(path).copied()
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    pub fn get_path(&self, file: FileId) -> Option<&Path> {
        if !file.is_valid_source() {
            return None;
        }
        self.paths.get(file.0 as usize - 1).map(|p| p.as_ref())
    }

    pub fn iter_with_ids(&self) -> impl Iterator<Item = (FileId, &Path)> {
        self.paths
            .iter()
            .enumerate()
            .map(|(i, path)| (FileId(i as u16 + 1), path.as_ref()))
    }

    pub fn for_each(&self, mut visit: impl FnMut(&Path)) {
        for path in &self.paths {
            visit(path);
        }
    }
}

/// Shared source registry and diagnostics for one compilation.
#[derive(Debug, Default)]
pub struct Context {
    files: RefCell<FileList>,
    errors: RefCell<Vec<DMError>>,
    pragmas: RefCell<PragmaState>,
    print_severity: Option<Severity>,
}

impl Context {
    pub fn from_files(files: FileList) -> Self { Self { files: files.into(), ..Default::default() } }

    pub fn pragmas(&self) -> Ref<'_, PragmaState> {
        self.pragmas.borrow()
    }

    pub fn set_pragmas(&self, state: PragmaState) {
        *self.pragmas.borrow_mut() = state;
    }

    pub fn register_file(&self, path: &Path) -> FileId {
        self.files.borrow_mut().register(path)
    }

    pub fn get_file(&self, path: &Path) -> Option<FileId> {
        self.files.borrow().get_id(path)
    }

    /// Return a borrowed path without copying the registry's path buffer.
    pub fn file_path(&self, file: FileId) -> Ref<'_, Path> {
        let files = self.files.borrow();
        if file == FileId::BUILTINS {
            return Ref::map(files, |_| Path::new("(builtins)"));
        }
        if file.0 == FileId::INVALID.0 || file.0 < FileId::FIRST_SOURCE.0 || file.0 as usize > files.paths.len() {
            return Ref::map(files, |_| Path::new("(unknown)"));
        }
        Ref::map(files, |files| files.paths[file.0 as usize - 1].as_ref())
    }

    pub fn clone_file_list(&self) -> FileList {
        self.files.borrow().clone()
    }

    pub fn set_print_severity(&mut self, severity: Option<Severity>) {
        self.print_severity = severity;
    }

    pub fn errors(&self) -> Ref<'_, Vec<DMError>> {
        self.errors.borrow()
    }

    pub fn take_errors(&self) -> Vec<DMError> { self.errors.take() }

    pub fn register_error(&self, mut error: DMError) {
        if let Some(name) = error.warning_name.as_deref() {
            if let Some(&level) = self.pragmas.borrow().warnings.get(name) {
                match level {
                    WarningLevel::Ignore => return,
                    WarningLevel::Warn => error.severity = Severity::Warning,
                    WarningLevel::Error => error.severity = Severity::Error,
                }
            }
        }
        if self.print_severity.is_some_and(|severity| error.severity <= severity) {
            let path = self.file_path(error.location.file);
            eprintln!("{}:{}:{}: {}: {}", path.display(), error.location.line, error.location.column, error.severity, error.description);
            for note in &error.notes {
                eprintln!("  {}:{}: note: {}", self.file_path(note.location.file).display(), note.location.line, note.description);
            }
        }
        self.errors.borrow_mut().push(error);
    }

    pub fn parse_environment(&self, dme: &Path) -> Result<objtree::ObjectTree, DMError> {
        let preprocessor = preprocessor::Preprocessor::new(self, dme.to_owned())?;
        Ok(parser::parse(self, indents::IndentProcessor::new(self, preprocessor)))
    }
}
