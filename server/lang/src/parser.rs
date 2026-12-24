//! Recursive-descent parser for DreamMaker source.
//!
//! The parser owns its token stream and produces immutable, boxed AST nodes.
//! Object-tree insertion and finalization are delegated to `objtree` so source
//! ordering, parent selection, and constant folding have a single owner.

use crate::ast::*;
use crate::lexer::{LocatedToken, Punctuation, StrLit, Token};
use crate::objtree::{DocCollection, ObjectTree, ObjectTreeBuilder, ProcDeclBuilder, ProcFlags, ProcReturnType};
use crate::{Context, DMError, FastSet, Location, SyntaxMode, SyntaxState};

mod expr;
mod stmt;

/// Reported by `parse_fragment`, which has no tree to look a relative path up in.
pub const RELATIVE_PATH_NEEDS_TREE: &str = "relative path requires the full object tree";

/// A token-stream parser. Diagnostics are accumulated in the shared context;
/// malformed constructs are replaced with null/empty nodes where recovery is
/// safe so the remainder of the source can still contribute to the tree.
pub struct Parser<'ctx> {
    ctx: &'ctx Context,
    tokens: TokenWindow<'ctx>,
    pos: usize,
    tree: ObjectTreeBuilder,
    names: crate::body_store::Names,
    body: crate::body_store::BodyBuilder,
    type_paths: FastSet<std::sync::Arc<[Ident]>>,
    empty_type_path: std::sync::Arc<[Ident]>,
    list_type_path: std::sync::Arc<[Ident]>,
    had_error: bool,
    ternary_depth: usize,
    ternary_bases: Vec<usize>,
    paren_depth: usize,
    labels: Vec<Ident2>,
    label_uses: Vec<(Ident2, Location)>,
    c_switch_counter: usize,
    inside_if_body: bool,
    has_relative_prefabs: bool,
    relative_procs: std::collections::BTreeSet<(crate::objtree::NodeIndex, usize)>,
    /// Name and type path of the current proc's parameters that are written like `src:key`.
    member_parameters: Vec<(Ident2, std::sync::Arc<[Ident]>)>,
    member_parameter_uses: Vec<(std::sync::Arc<[Ident]>, Location)>,
}

// Pull tokens in monomorphic batches so LLVM can inline the concrete
// IndentProcessor -> Preprocessor -> Lexer chain across one trait-object call.
trait TokenSource {
    fn fill(
        &mut self,
        buffer: &mut Vec<(LocatedToken, SyntaxState)>,
        current_syntax: &mut SyntaxState,
        count: usize,
    ) -> bool;
}

impl<I: Iterator<Item = LocatedToken>> TokenSource for I {
    fn fill(
        &mut self,
        buffer: &mut Vec<(LocatedToken, SyntaxState)>,
        current_syntax: &mut SyntaxState,
        count: usize,
    ) -> bool {
        for _ in 0..count {
            let token = loop {
                match self.next() {
                    Some(LocatedToken { token: Token::DocComment(_), .. }) => continue,
                    Some(LocatedToken { token: Token::Pragma(state), .. }) => {
                        *current_syntax = state;
                        continue;
                    }
                    Some(tok) => break tok,
                    None => {
                        let location = buffer.last().map_or(Location::builtins(), |(t, _)| t.location);
                        buffer.push((LocatedToken { location, token: Token::Eof }, *current_syntax));
                        return true;
                    }
                }
            };
            let is_eof = matches!(token.token, Token::Eof);
            buffer.push((token, *current_syntax));
            if is_eof {
                return true;
            }
        }
        false
    }
}

// Most lookahead is two tokens. A ternary can inspect the rest of its
// expression and a speculative for-header can rewind. Keep absolute positions
// for both, retiring prefixes only at committed declaration boundaries.
struct TokenWindow<'a> {
    input: Box<dyn TokenSource + 'a>,
    buffer: Vec<(LocatedToken, SyntaxState)>,
    current_syntax: SyntaxState,
    start: usize,
    eof: bool,
}

impl TokenWindow<'_> {
    #[inline]
    fn ensure(&mut self, pos: usize) {
        if !self.eof && pos >= self.start + self.buffer.len() {
            self.fill_slow(pos);
        }
    }

    #[cold]
    fn fill_slow(&mut self, pos: usize) {
        while !self.eof && pos >= self.start + self.buffer.len() {
            let need = (pos + 1 - (self.start + self.buffer.len())).max(256);
            self.eof = self.input.fill(&mut self.buffer, &mut self.current_syntax, need);
        }
    }

    #[inline]
    fn get(&self, pos: usize) -> Option<&LocatedToken> {
        self.buffer.get(pos - self.start).map(|(tok, _)| tok)
    }

    #[inline]
    fn syntax_at(&self, pos: usize) -> SyntaxState {
        self.buffer.get(pos - self.start).map_or(self.current_syntax, |(_, syn)| *syn)
    }

    fn retire(&mut self, pos: usize) {
        // The token before `pos` stays, a check may look back at it.
        let drop_count = pos.saturating_sub(self.start + 1);
        if drop_count >= 1024 {
            self.buffer.drain(..drop_count);
            self.start += drop_count;
        }
    }
}

impl<'ctx> Parser<'ctx> {
    pub fn new<I>(ctx: &'ctx Context, input: I) -> Self
    where
        I: IntoIterator<Item = LocatedToken>,
        I::IntoIter: 'ctx,
    {
        Self::new_impl(ctx, input, true)
    }

    fn new_without_builtins<I>(ctx: &'ctx Context, input: I) -> Self
    where
        I: IntoIterator<Item = LocatedToken>,
        I::IntoIter: 'ctx,
    {
        Self::new_impl(ctx, input, false)
    }

    fn new_impl<I>(ctx: &'ctx Context, input: I, builtins: bool) -> Self
    where
        I: IntoIterator<Item = LocatedToken>,
        I::IntoIter: 'ctx,
    {
        let mut tokens = TokenWindow {
            input: Box::new(input.into_iter()),
            buffer: Vec::with_capacity(1088),
            current_syntax: SyntaxState::default(),
            start: 0,
            eof: false,
        };
        tokens.ensure(2);
        let mut tree = ObjectTreeBuilder::default();
        if builtins {
            tree.register_builtins();
        }
        let empty_type_path: std::sync::Arc<[Ident]> = std::sync::Arc::from([]);
        let list_type_path: std::sync::Arc<[Ident]> = std::sync::Arc::from([String::from("list")]);
        let mut type_paths = FastSet::default();
        type_paths.insert(empty_type_path.clone());
        type_paths.insert(list_type_path.clone());
        Self {
            ctx, tokens, tree, pos: 0, had_error: false,
            names: Default::default(), body: Default::default(), type_paths,
            empty_type_path, list_type_path,
            ternary_depth: 0, ternary_bases: Vec::new(), paren_depth: 0,
            labels: Vec::new(), label_uses: Vec::new(),
            c_switch_counter: 0,
            inside_if_body: false,
            has_relative_prefabs: false,
            relative_procs: Default::default(),
            member_parameters: Vec::new(), member_parameter_uses: Vec::new(),
        }
    }

    /// Parse declarations from one preprocessed include without resolving
    /// inheritance or evaluating constants against an incomplete world.
    pub fn parse_fragment<I>(ctx: &'ctx Context, input: I) -> ObjectTree
    where I: IntoIterator<Item = LocatedToken>, I::IntoIter: 'ctx {
        let mut parser = Self::new_without_builtins(ctx, input);
        parser.parse_declarations("", false, None);
        if parser.has_relative_prefabs || !parser.relative_procs.is_empty() {
            DMError::new(Location::builtins(), RELATIVE_PATH_NEEDS_TREE).register(ctx);
        }
        parser.names.finish();
        parser.tree.skip_finish()
    }

    pub fn enable_procs(&mut self) {}

    pub fn parse_object_tree_2(mut self) -> (bool, ObjectTree) {
        self.parse_declarations("", false, None);
        // The builder always contains root, so syntax errors are recoverable
        // rather than fatal to tree construction.
        let fatal = false;
        drop(self.tokens);
        drop(self.type_paths);
        self.tree.resolve_relative_prefabs(self.ctx, &mut self.names, self.has_relative_prefabs, self.relative_procs);
        self.tree.compact(&mut self.names);
        self.names.finish();
        let tree = self.tree.finish(self.ctx, fatal);
        for (path, location) in self.member_parameter_uses {
            if tree.type_by_path(path.iter()).is_none() {
                DMError::new(location, format!("undefined type: /{}", path.join("/"))).register(self.ctx);
            }
        }
        (fatal, tree)
    }

    pub fn parse_object_tree(self) -> ObjectTree {
        self.parse_object_tree_2().1
    }

    fn current(&self) -> &LocatedToken {
        self.tokens.get(self.pos).expect("current token")
    }

    fn for_syntax(&self) -> SyntaxMode {
        self.tokens.syntax_at(self.pos).for_syntax
    }

    fn switch_syntax(&self) -> SyntaxMode {
        self.tokens.syntax_at(self.pos).switch_syntax
    }

    fn location(&self) -> Location {
        self.current().location
    }

    fn token(&self) -> &Token {
        &self.current().token
    }

    fn next_token(&self) -> &Token {
        self.tokens.get(self.pos + 1).map_or(&Token::Eof, |t| &t.token)
    }

    fn advance(&mut self) {
        if !matches!(self.token(), Token::Eof) {
            self.pos += 1;
            self.tokens.ensure(self.pos + 2);
        }
    }

    fn at_punct(&self, punct: Punctuation) -> bool {
        matches!(self.token(), Token::Punct(actual) if *actual == punct)
    }

    fn next_at_punct(&self, punct: Punctuation) -> bool {
        matches!(self.next_token(), Token::Punct(actual) if *actual == punct)
    }

    fn consume_punct(&mut self, punct: Punctuation) -> bool {
        if self.at_punct(punct) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect_punct(&mut self, punct: Punctuation, description: &str) -> bool {
        if self.consume_punct(punct) {
            true
        } else {
            self.error(format!("expected {description}"));
            false
        }
    }

    fn at_ident(&self, wanted: &str) -> bool {
        matches!(self.token(), Token::Ident(actual, _) if actual == wanted)
    }

    fn consume_ident(&mut self, wanted: &str) -> bool {
        if self.at_ident(wanted) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn take_shared_ident(&mut self) -> Option<Ident2> {
        let Token::Ident(name, _) = self.token() else { return None };
        let name = name.clone();
        self.advance();
        Some(name)
    }

    fn take_ident(&mut self) -> Option<(String, Location)> {
        let location = self.location();
        self.take_shared_ident().map(|name| (name.into(), location))
    }

    fn expect_ident(&mut self, wanted: &str) -> bool {
        if self.consume_ident(wanted) {
            true
        } else {
            self.error(format!("expected `{wanted}`"));
            false
        }
    }

    fn skip_separators(&mut self) {
        while self.consume_punct(Punctuation::Semicolon) {}
    }

    fn error(&mut self, message: impl Into<String>) {
        self.had_error = true;
        DMError::new(self.location(), message).register(self.ctx);
    }

    fn parse_declarations(&mut self, current_type: &str, stop_at_brace: bool, group: Option<ProcDeclKind>) {
        loop {
            self.skip_separators();
            if self.at_punct(Punctuation::RBrace) {
                if stop_at_brace {
                    self.advance();
                } else {
                    self.error("unmatched `}`");
                    self.advance();
                    continue;
                }
                break;
            }
            if matches!(self.token(), Token::Eof) {
                if stop_at_brace {
                    self.error("unterminated declaration block");
                }
                break;
            }
            let before = self.pos;
            self.tokens.retire(self.pos);
            let parent = self.tree.declaration_node;
            self.parse_declaration(current_type, group);
            self.tree.declaration_node = parent;
            if self.pos == before {
                self.error("could not parse declaration");
                self.advance();
            }
        }
    }

    fn parse_member_vars(&mut self, owner: &str, prefix: &[Ident2], location: Location) {
        let mut components = prefix.to_vec();
        let path = self.parse_decl_path();
        for part in &path.segments { self.tree.enter_declaration(Some(part)); }
        components.extend(path.segments);
        if self.consume_punct(Punctuation::LBrace) {
            loop {
                self.skip_separators();
                if self.consume_punct(Punctuation::RBrace) {
                    return;
                }
                if matches!(self.token(), Token::Eof) {
                    self.error("unterminated variable declaration block");
                    return;
                }
                let before = self.pos;
                let parent = self.tree.declaration_node;
                self.parse_member_vars(owner, &components, self.location());
                self.tree.declaration_node = parent;
                if self.pos == before {
                    self.advance();
                }
            }
        }
        if components.len() == prefix.len() {
            self.error("expected a variable name");
            self.synchronize_declaration();
            return;
        }
        let name = components.pop().unwrap();
        let ty = self.tree.require_type(location, owner);
        let var_type = self.var_type_from_components(&components);
        for var in self.parse_var_list_tail(var_type, name, true) {
            self.tree.declare_var(ty, &var.name, location, DocCollection::default(), var.var_type, var.value);
        }
    }

    fn parse_declaration(&mut self, current_type: &str, group: Option<ProcDeclKind>) {
        let location = self.location();
        if self.consume_ident("var") {
            // A bare var declaration belongs at this point in its block. It
            // does not reopen the shared explicit /var path.
            self.tree.enter_declaration(None);
            if self.at_punct(Punctuation::Semicolon) {
                // Alone on its line it takes the next declaration of the block
                self.skip_separators();
                while self.consume_ident("var") { self.skip_separators(); }
            }
            self.parse_member_vars(current_type, &[], location);
            return;
        }
        if self.at_ident("proc") || self.at_ident("verb") {
            let kind = if self.consume_ident("verb") { ProcDeclKind::Verb } else { self.expect_ident("proc"); ProcDeclKind::Proc };
            self.tree.enter_declaration(Some(if kind == ProcDeclKind::Verb { "verb" } else { "proc" }));
            if self.consume_punct(Punctuation::LBrace) {
                self.parse_declarations(current_type, true, Some(kind));
                return;
            }
            let mut path = self.parse_decl_path();
            if path.first == Some(PathOp::Slash) && path.segments.is_empty() && self.consume_punct(Punctuation::LBrace) {
                self.parse_declarations(current_type, true, Some(kind));
                return;
            }
            self.finish_operator_name(&mut path);
            for part in &path.segments { self.tree.enter_declaration(Some(part)); }
            let flags = if path.segments.first().map(Ident2::as_str) == Some("final") && path.segments.len() > 1 {
                path.segments.remove(0);
                Some(ProcFlags::FINAL)
            } else {
                None
            };
            let Some(name) = path.segments.pop() else {
                self.error("expected a proc name");
                return;
            };
            let owner = self.owner_path(current_type, &path, &path.segments);
            self.parse_proc_tail(&owner, &name, Some(kind), flags, location);
            return;
        }

        let mut path = self.parse_decl_path();
        if path.segments.is_empty() {
            // A separator alone on its line declares nothing
            if path.first.is_some() && matches!(self.token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)) {
                return;
            }
            if self.skip_stray_parent_call() { return; }
            self.error("expected a type, var, or proc declaration");
            self.synchronize_declaration();
            return;
        }
        self.finish_operator_name(&mut path);

        if path.first == Some(PathOp::Slash) { self.tree.declaration_node = 0; }
        for part in &path.segments { self.tree.enter_declaration(Some(part)); }

        // Explicit var/proc/verb path components determine the declaration's
        // owner. A parameter list also makes the final component a proc name,
        // including `/world/New()` and bare `name()` overrides.
        let marker = path.segments.iter().rposition(|part| matches!(part.as_str(), "var" | "proc" | "verb"));
        if let Some(i) = marker.filter(|i| *i + 1 == path.segments.len() && path.segments[*i] != "var" && self.at_punct(Punctuation::LBrace)) {
            let owner = self.owner_path(current_type, &path, &path.segments[..i]);
            let kind = if path.segments[i] == "verb" { ProcDeclKind::Verb } else { ProcDeclKind::Proc };
            self.advance();
            self.parse_declarations(&owner, true, Some(kind));
            return;
        }
        if let Some(i) = marker.filter(|i| path.segments[*i] == "var" && self.at_punct(Punctuation::LBrace)) {
            let owner = self.owner_path(current_type, &path, &path.segments[..i]);
            self.parse_member_vars(&owner, &path.segments[i + 1..], location);
            return;
        }
        if self.at_punct(Punctuation::LParen) || marker.is_some_and(|i| i + 1 < path.segments.len() && path.segments[i] != "var") {
            let marker = marker.filter(|i| path.segments[*i] != "var");
            let (mut name_index, kind) = match marker {
                Some(i) => (i + 1, if path.segments[i] == "verb" { Some(ProcDeclKind::Verb) } else { Some(ProcDeclKind::Proc) }),
                None => (path.segments.len() - 1, group),
            };
            let flags = if path.segments.get(name_index).map(Ident2::as_str) == Some("final") && name_index + 1 < path.segments.len() {
                name_index += 1;
                Some(ProcFlags::FINAL)
            } else {
                None
            };
            if name_index >= path.segments.len() {
                self.error("expected a proc name");
                return;
            }
            let name = path.segments[name_index].clone();
            let owner_end = marker.unwrap_or(name_index);
            let owner = self.owner_path(current_type, &path, &path.segments[..owner_end]);
            self.parse_proc_tail(&owner, &name, kind, flags, location);
            return;
        }

        if let Some(i) = marker.filter(|i| path.segments[*i] == "var") {
            let Some(name) = path.segments.last().cloned().filter(|_| i + 1 < path.segments.len()) else {
                self.error("expected a variable name");
                return;
            };
            let owner = self.owner_path(current_type, &path, &path.segments[..i]);
            let var_type = self.var_type_from_components(&path.segments[i + 1..path.segments.len() - 1]);
            let ty = self.tree.require_type(location, &owner);
            for var in self.parse_var_list_tail(var_type, name, false) {
                self.tree.declare_var(ty, &var.name, location, DocCollection::default(), var.var_type, var.value);
            }
            return;
        }

        if self.consume_punct(Punctuation::Assign) {
            let value = self.parse_expression_inner();
            let name = path.segments.last().unwrap();
            let owner = self.owner_path(current_type, &path, &path.segments[..path.segments.len() - 1]);
            let ty = self.tree.require_type(location, &owner);
            self.tree.override_var(ty, name, location, DocCollection::default(), value);
            return;
        }

        let full_path = self.owner_path(current_type, &path, &path.segments);
        self.tree.require_type(location, &full_path);
        if self.consume_punct(Punctuation::LBrace) {
            self.parse_declarations(&full_path, true, None);
        }
    }

    /// A lone `..()` next to the members of a type does nothing.
    fn skip_stray_parent_call(&mut self) -> bool {
        self.tokens.ensure(self.pos + 3);
        let at = |offset: usize| self.tokens.get(self.pos + offset).map(|t| &t.token);
        let ends = |token: Option<&Token>| matches!(token, None | Some(Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)));
        let before = self.pos.checked_sub(1).and_then(|pos| self.tokens.get(pos)).map(|t| &t.token);
        let starts = ends(before) || matches!(before, Some(Token::Punct(Punctuation::LBrace)))
            || matches!(before, Some(Token::Ident(name, _)) if name == "else");
        let call = [Punctuation::Super, Punctuation::LParen, Punctuation::RParen];
        let stray = starts && ends(at(3)) && (0..3).all(|i| matches!(at(i), Some(Token::Punct(punct)) if *punct == call[i]));
        if stray { self.pos += 3; self.tokens.ensure(self.pos + 2); }
        stray
    }

    fn parse_proc_tail(&mut self, owner: &str, name: &str, kind: Option<ProcDeclKind>, flags: Option<ProcFlags>, location: Location) {
        let outer_relative = std::mem::take(&mut self.has_relative_prefabs);
        self.expect_punct(Punctuation::LParen, "`(` after proc name");
        let parameters = self.parse_parameters();
        let return_type = if self.at_ident("as") {
            self.parse_proc_return_type()
        } else {
            ProcReturnType::default()
        };
        let code = if self.at_punct(Punctuation::LBrace) || self.at_punct(Punctuation::RBrace) || self.at_punct(Punctuation::Semicolon) || matches!(self.token(), Token::Eof) {
            if self.at_punct(Punctuation::LBrace) { Some(self.parse_block()) } else { None }
        } else {
            Some(self.parse_inline_block())
        };
        self.check_label_uses();
        self.member_parameters.clear();
        std::mem::take(&mut self.body).finish();
        let ty = self.tree.require_type(location, owner);
        let declaration = kind.map(|kind| ProcDeclBuilder::new(kind, flags));
        if let Err(error) = self.tree.register_proc(self.ctx, location, ty, name, declaration, parameters, return_type, code, None) {
            error.register(self.ctx);
            self.had_error = true;
        } else if self.has_relative_prefabs {
            self.relative_procs.insert((ty, self.tree.proc_slot(ty, name)));
        }
        self.has_relative_prefabs = outer_relative;
    }

    fn check_label_uses(&mut self) {
        for (name, location) in self.label_uses.drain(..) {
            if !self.labels.contains(&name) {
                self.had_error = true;
                DMError::new(location, format!("undefined label {name}")).register(self.ctx);
            }
        }
        self.labels.clear();
    }

    fn parse_proc_return_type(&mut self) -> ProcReturnType {
        self.expect_ident("as");
        if self.consume_punct(Punctuation::Slash) {
            let mut path = Vec::new();
            if let Some((name, _)) = self.take_ident() {
                path.push(name);
            } else {
                self.error("expected a return type path");
            }
            while self.consume_punct(Punctuation::Slash) {
                let Some((name, _)) = self.take_ident() else { break };
                path.push(name);
            }
            ProcReturnType::TypePath(path)
        } else {
            ProcReturnType::InputType(self.parse_as_input_type())
        }
    }

    /// Parse a slash-separated declaration path. The first operation is kept
    /// separately because an empty leading operation means a relative path.
    fn parse_decl_path(&mut self) -> DeclPath {
        let first = match self.token() {
            Token::Punct(Punctuation::Slash) => { self.advance(); Some(PathOp::Slash) }
            Token::Punct(Punctuation::Dot) => { self.advance(); Some(PathOp::Dot) }
            Token::Punct(Punctuation::Colon | Punctuation::CloseColon) => { self.advance(); Some(PathOp::Colon) }
            _ => None,
        };
        let mut segments = Vec::new();
        if let Some(name) = self.take_shared_ident() {
            segments.push(name);
        }
        loop {
            if path_operator_prefix(&segments)
                && matches!(self.token(), Token::Punct(Punctuation::Slash | Punctuation::Dot | Punctuation::Colon | Punctuation::CloseColon))
                && !matches!(self.next_token(), Token::Ident(_, _))
            {
                break;
            }
            if self.at_punct(Punctuation::Slash) && !matches!(self.next_token(), Token::Ident(_, _)) {
                self.advance();
                break;
            }
            let separator = match self.token() {
                Token::Punct(Punctuation::Slash) => PathOp::Slash,
                Token::Punct(Punctuation::Dot) => PathOp::Dot,
                Token::Punct(Punctuation::Colon | Punctuation::CloseColon) => PathOp::Colon,
                _ => break,
            };
            self.advance();
            match self.take_shared_ident() {
                Some(name) => segments.push(name),
                None => {
                    self.error(format!("expected a name after path separator"));
                    break;
                }
            }
            let _ = separator;
        }
        DeclPath { first, segments }
    }

    fn owner_path<'a>(&self, current_type: &'a str, path: &DeclPath, tail: &[Ident2]) -> std::borrow::Cow<'a, str> {
        let shorthand = path.segments.is_empty() || path.segments.first().is_some_and(|part| matches!(part.as_str(), "proc" | "verb" | "var"));
        let base = if path.first == Some(PathOp::Slash) && !shorthand { "" } else { current_type };
        if tail.is_empty() { return base.into(); }
        let mut owner = String::with_capacity(base.len() + tail.iter().map(|s| s.len() + 1).sum::<usize>());
        owner.push_str(base);
        for part in tail {
            if !matches!(part.as_str(), "proc" | "verb" | "var") {
                owner.push('/');
                owner.push_str(part);
            }
        }
        owner.into()
    }

    fn type_path(&mut self, path: &[Ident]) -> std::sync::Arc<[Ident]> {
        if path.is_empty() {
            return self.empty_type_path.clone();
        }
        if let Some(shared) = self.type_paths.get(path) { return shared.clone(); }
        let shared = std::sync::Arc::<[Ident]>::from(path);
        self.type_paths.insert(shared.clone());
        shared
    }

    fn var_type_from_components(&mut self, components: &[Ident2]) -> VarType {
        let mut flags = VarTypeFlags::empty();
        if components.is_empty() {
            return VarType { flags, type_path: self.empty_type_path.clone(), input_type: InputType::empty() };
        }
        let mut path_parts: Vec<Ident> = Vec::new();
        for component in components {
            let flag = match component.as_str() {
                "static" | "global" => VarTypeFlags::STATIC,
                "const" => VarTypeFlags::CONST,
                "tmp" => VarTypeFlags::TMP,
                "final" => VarTypeFlags::FINAL,
                "private" => VarTypeFlags::PRIVATE,
                "protected" => VarTypeFlags::PROTECTED,
                _ => {
                    path_parts.push(component.as_str().to_owned());
                    continue;
                }
            };
            flags |= flag;
        }
        let type_path = if path_parts.len() == 1 && path_parts[0] == "list" {
            self.list_type_path.clone()
        } else {
            self.type_path(&path_parts)
        };
        VarType { flags, type_path, input_type: InputType::empty() }
    }

    fn parse_var_list(&mut self, allow_multiple: bool) -> Vec<VarStatement> {
        let (var_type, name) = self.parse_var_name();
        self.parse_var_list_tail(var_type, name, allow_multiple)
    }

    fn parse_var_list_tail(&mut self, mut var_type: VarType, mut name: Ident2, allow_multiple: bool) -> Vec<VarStatement> {
        let mut result = Vec::with_capacity(1);
        loop {
            let suffix = self.parse_var_suffix();
            if suffix.list.iter().any(Option::is_none) && var_type.type_path.is_empty() {
                var_type.type_path = self.list_type_path.clone();
            }
            if self.at_ident("as") {
                var_type.input_type = self.parse_as_input_type();
            }
            let value = if self.consume_punct(Punctuation::Assign) {
                Some(self.parse_expression_inner())
            } else if suffix.list.iter().any(Option::is_some) {
                Some(list_suffix_expression(suffix))
            } else {
                None
            };
            if self.at_ident("as") {
                var_type.input_type = self.parse_as_input_type();
            }
            let name_id = self.names.intern_shared(&name);
            result.push(VarStatement { var_type, name: name_id, value });
            if !allow_multiple || !self.consume_punct(Punctuation::Comma) {
                break;
            }
            if !matches!(self.token(), Token::Ident(_, _)) {
                self.error("expected a variable name after `,`");
                break;
            }
            // The type and modifiers of the previous name do not carry over.
            self.consume_ident("var");
            (var_type, name) = self.parse_var_name();
        }
        result
    }

    fn parse_var_name(&mut self) -> (VarType, Ident2) {
        let mut components = Vec::new();
        self.parse_var_components(&mut components);
        self.var_name_from_components(components)
    }

    fn var_name_from_components(&mut self, mut components: Vec<Ident2>) -> (VarType, Ident2) {
        if components.is_empty() {
            self.error("expected a variable name");
            return (VarType::default(), Ident2::from("<error>"));
        }
        let name = components.pop().unwrap();
        (self.var_type_from_components(&components), name)
    }

    fn parse_var_components(&mut self, components: &mut Vec<Ident2>) {
        if let Some(name) = self.take_shared_ident() {
            components.push(name);
        }
        while self.consume_punct(Punctuation::Slash) {
            // `var/obj/x/ as obj`: the slash ends the name.
            if !components.is_empty() && self.at_ident("as") { break; }
            match self.take_shared_ident() {
                Some(name) => components.push(name),
                None if !components.is_empty() || self.at_punct(Punctuation::LBrace) => break,
                None => { self.error("expected a name in variable type"); break; }
            }
        }
    }

    fn parse_var_suffix(&mut self) -> VarSuffix {
        let mut list = Vec::new();
        while self.consume_punct(Punctuation::LBracket) {
            if self.consume_punct(Punctuation::RBracket) {
                list.push(None);
            } else {
                list.push(Some(self.parse_expression_inner()));
                self.expect_punct(Punctuation::RBracket, "`]` after list size");
            }
        }
        VarSuffix { list }
    }

    fn parse_parameters(&mut self) -> Vec<Parameter> {
        let mut parameters = Vec::new();
        while !self.at_punct(Punctuation::RParen) && !matches!(self.token(), Token::Eof) {
            let location = self.location();
            if self.consume_punct(Punctuation::Ellipsis) {
                parameters.push(Parameter { var_type: VarType::default(), name: "...".into(), default: None, input_type: None, in_list: None, location });
            } else {
                self.consume_ident("var");
                let (mut var_type, name) = self.parse_parameter_name();
                let suffix = if self.at_punct(Punctuation::LParen) { self.skip_parameter_call(); None } else { self.parse_parameter_size() };
                if suffix.is_some() && var_type.type_path.is_empty() {
                    var_type.type_path = self.list_type_path.clone();
                }
                // A list of bounds or types has to end the parameter
                if suffix == Some(ParameterSize::Several) && !matches!(self.token(), Token::Punct(Punctuation::Comma | Punctuation::RParen)) {
                    self.error("expected `,` or `)` after a list of types");
                }
                let default = if self.consume_punct(Punctuation::Assign) { Some(self.parse_expression_inner()) } else { None };
                let input_type = if self.at_ident("as") { Some(self.parse_as_input_type()) } else { None };
                if let Some(input_type) = input_type {
                    var_type.input_type = input_type;
                }
                let in_list = if self.consume_punct(Punctuation::In) { Some(self.parse_expression_inner()) } else { None };
                parameters.push(Parameter { var_type, name: name.into(), default, input_type, in_list: in_list.map(Box::new), location });
            }
            if !self.consume_punct(Punctuation::Comma) {
                break;
            }
            if self.at_punct(Punctuation::RParen) {
                break;
            }
        }
        self.expect_punct(Punctuation::RParen, "`)` after parameters");
        parameters
    }

    /// `src:key` and `mob/M.key` declare `key`, like `src/key` and `mob/M/key`.
    fn parse_parameter_name(&mut self) -> (VarType, Ident2) {
        let mut components = Vec::new();
        self.parse_var_components(&mut components);
        let mut member = false;
        while !components.is_empty() && self.at_tight_member() {
            self.advance();
            self.parse_var_components(&mut components);
            member = true;
        }
        let (var_type, name) = self.var_name_from_components(components);
        if member {
            self.member_parameters.push((name.clone(), var_type.type_path.clone()));
        }
        (var_type, name)
    }

    fn at_tight_member(&self) -> bool {
        self.pos > 0
            && matches!(self.token(), Token::Punct(Punctuation::Dot | Punctuation::Colon | Punctuation::CloseColon))
            && matches!(self.tokens.get(self.pos - 1).map(|t| &t.token), Some(Token::Ident(_, false)))
            && matches!(self.next_token(), Token::Ident(..))
            && self.tokens.get(self.pos + 1).is_some_and(|next| next.location.line == self.location().line && next.location.column <= self.location().column + 1)
    }

    /// `M.act(src)` has the form of a call, but the arguments mean nothing.
    fn skip_parameter_call(&mut self) {
        self.advance();
        while matches!(self.token(), Token::Int(_) | Token::Float(_) | Token::String(_)) || self.at_ident("src") || self.at_ident("usr") {
            self.advance();
            if !self.consume_punct(Punctuation::Comma) { break; }
        }
        self.expect_punct(Punctuation::RParen, "`)` after parameter name");
        if self.at_punct(Punctuation::LBracket) || self.at_ident("as") {
            self.error("expected `,` or `)` after parameter");
        }
    }

    /// The size is only a note for the reader, the parameter stays null without an argument.
    fn parse_parameter_size(&mut self) -> Option<ParameterSize> {
        let mut size = None;
        while self.consume_punct(Punctuation::LBracket) {
            size.get_or_insert(ParameterSize::Single);
            while !self.at_punct(Punctuation::RBracket) {
                if self.consume_punct(Punctuation::Comma) {
                    size = Some(ParameterSize::Several);
                    continue;
                }
                let expression = self.parse_expression_inner();
                if matches!(&expression, Expression::Base { term, .. } if matches!(term.elem, Term::Prefab(_))) {
                    size = Some(ParameterSize::Several);
                }
                if !self.at_punct(Punctuation::Comma) { break; }
            }
            if !self.expect_punct(Punctuation::RBracket, "`]` after list size") { break; }
        }
        size
    }

    fn finish_operator_name(&mut self, path: &mut DeclPath) {
        if path.segments.last().map(Ident2::as_str) != Some("operator") {
            return;
        }
        if self.at_punct(Punctuation::LBracket) && self.next_at_punct(Punctuation::RBracket) {
            self.advance();
            self.advance();
            let suffix = if self.consume_punct(Punctuation::Assign) {
                "operator[]="
            } else {
                "operator[]"
            };
            *path.segments.last_mut().unwrap() = Ident2::from(suffix);
            return;
        }
        if let Token::String(literal) = self.token().clone() {
            let text = match literal { StrLit::Cooked(text) | StrLit::Raw(text) => text };
            if text.is_empty() {
                self.advance();
                *path.segments.last_mut().unwrap() = Ident2::from("operator\"\"");
            }
            return;
        }
        let symbol = match self.token() {
            Token::Punct(p) => operator_punctuation(*p),
            _ => None,
        };
        if let Some(symbol) = symbol {
            self.advance();
            *path.segments.last_mut().unwrap() = Ident2::from(format!("operator{symbol}"));
        }
    }

    fn synchronize_declaration(&mut self) {
        while !matches!(self.token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)) {
            self.advance();
        }
    }
}

#[derive(PartialEq)]
enum ParameterSize {
    Single,
    Several,
}

struct DeclPath {
    first: Option<PathOp>,
    segments: Vec<Ident2>,
}

fn path_operator_prefix(segments: &[Ident2]) -> bool {
    segments.last().map(Ident2::as_str) == Some("operator")
}



pub(super) fn operator_punctuation(punct: Punctuation) -> Option<&'static str> {
    Some(match punct {
        Punctuation::Add => "+",
        Punctuation::Sub => "-",
        Punctuation::Mul => "*",
        Punctuation::Slash => "/",
        Punctuation::Dot => ".",
        Punctuation::Colon => ":",
        Punctuation::Scope => "::",
        Punctuation::Mod => "%",
        Punctuation::FloatMod => "%%",
        Punctuation::Pow => "**",
        Punctuation::AddAssign => "+=",
        Punctuation::SubAssign => "-=",
        Punctuation::MulAssign => "*=",
        Punctuation::DivAssign => "/=",
        Punctuation::ModAssign => "%=",
        Punctuation::FloatModAssign => "%%=",
        Punctuation::BitAndAssign => "&=",
        Punctuation::BitOrAssign => "|=",
        Punctuation::BitXorAssign => "^=",
        Punctuation::LShiftAssign => "<<=",
        Punctuation::RShiftAssign => ">>=",
        Punctuation::AndAssign => "&&=",
        Punctuation::OrAssign => "||=",
        Punctuation::AssignInto => ":=",
        Punctuation::PlusPlus => "++",
        Punctuation::MinusMinus => "--",
        Punctuation::Eq => "==",
        Punctuation::NotEq => "!=",
        Punctuation::Less => "<",
        Punctuation::Greater => ">",
        Punctuation::LessEq => "<=",
        Punctuation::GreaterEq => ">=",
        Punctuation::LessGreater => "<>",
        Punctuation::LessOrGreater => "<=>",
        Punctuation::Equiv => "~=",
        Punctuation::NotEquiv => "~!",
        Punctuation::BitAnd => "&",
        Punctuation::BitOr => "|",
        Punctuation::BitXor => "^",
        Punctuation::BitNot => "~",
        Punctuation::Not => "!",
        Punctuation::LShift => "<<",
        Punctuation::RShift => ">>",
        _ => return None,
    })
}

pub(crate) fn null_expression() -> Expression {
    base_expression(Location::builtins(), Term::Null)
}

pub(crate) fn base_expression(location: Location, term: Term) -> Expression {
    Expression::Base {
        term: Box::new(Spanned { location, elem: term }),
        follow: Box::new([]),
    }
}

fn list_suffix_expression(suffix: VarSuffix) -> Expression {
    let location = Location::builtins();
    let args: Box<[Expression]> = suffix.list.into_iter().flatten().collect();
    let prefab = Prefab { path: Box::new([(PathOp::Slash, "list".into())]), vars: Box::new([]) };
    base_expression(location, Term::NewPrefab { prefab: Box::new(prefab), args: Some(args) })
}

/// Parse an environment into a completed object tree.
pub fn parse<I>(ctx: &Context, tokens: I) -> ObjectTree
where
    I: IntoIterator<Item = LocatedToken>,
{
    Parser::new(ctx, tokens).parse_object_tree()
}

/// Parse one expression, used by preprocessor conditionals and embedders.
pub fn parse_expression<I>(ctx: &Context, location: Location, tokens: I) -> Result<Expression, DMError>
where
    I: IntoIterator<Item = LocatedToken>,
{
    let mut parser = Parser::new_without_builtins(ctx, tokens);
    if !matches!(parser.token(), Token::Eof) && parser.location() == Location::builtins() {
        parser.tokens.buffer[0].0.location = location;
    }
    let expression = parser.parse_expression_inner();
    parser.skip_separators();
    if !matches!(parser.token(), Token::Eof) {
        parser.error("unexpected tokens after expression");
    }
    if parser.had_error {
        Err(DMError::new(location, "could not parse expression"))
    } else {
        Ok(expression)
    }
}
