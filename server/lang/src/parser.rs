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
    speculating: u32,
    labels: Vec<Ident2>,
    label_uses: Vec<(Ident2, Location)>,
    c_switch_counter: usize,
    catch_counter: usize,
    inside_if_body: bool,
    has_relative_prefabs: bool,
    relative_procs: std::collections::BTreeSet<(crate::objtree::NodeIndex, usize)>,
    /// Name and type path of the current proc's parameters that are written like `src:key`.
    member_parameters: Vec<(Ident2, std::sync::Arc<[Ident]>)>,
    member_parameter_uses: Vec<(std::sync::Arc<[Ident]>, Location)>,
    /// Deferred identifier references inside call-form parameter suffixes like `a(G)`.
    call_parameter_ident_uses: Vec<(String, Ident2, Location)>,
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
    fn get_mut(&mut self, pos: usize) -> Option<&mut LocatedToken> {
        self.buffer.get_mut(pos - self.start).map(|(tok, _)| tok)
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
            ternary_depth: 0, ternary_bases: Vec::new(), paren_depth: 0, speculating: 0,
            labels: Vec::new(), label_uses: Vec::new(),
            c_switch_counter: 0,
            catch_counter: 0,
            inside_if_body: false,
            has_relative_prefabs: false,
            relative_procs: Default::default(),
            member_parameters: Vec::new(), member_parameter_uses: Vec::new(),
            call_parameter_ident_uses: Vec::new(),
        }
    }

    /// Parse declarations from one preprocessed include without resolving
    /// inheritance or evaluating constants against an incomplete world.
    pub fn parse_fragment<I>(ctx: &'ctx Context, input: I) -> ObjectTree
    where I: IntoIterator<Item = LocatedToken>, I::IntoIter: 'ctx {
        Self::parse_fragment_against(ctx, input, None)
    }

    /// Parse declarations from one preprocessed include, optionally resolving
    /// relative paths and parameter checks against an existing baseline tree so
    /// hot-reload edits stay on the fast path when structure has not changed.
    pub fn parse_fragment_against<I>(
        ctx: &'ctx Context,
        input: I,
        baseline: Option<&ObjectTree>,
    ) -> ObjectTree
    where I: IntoIterator<Item = LocatedToken>, I::IntoIter: 'ctx {
        let mut parser = Self::new_without_builtins(ctx, input);
        parser.parse_declarations("", false, None);
        let mut needs_tree = false;
        match baseline {
            Some(base) => {
                if parser.has_relative_prefabs || !parser.relative_procs.is_empty() {
                    let relative_procs = std::mem::take(&mut parser.relative_procs);
                    if !parser.tree.resolve_fragment_relative_prefabs(
                        base,
                        &mut parser.names,
                        parser.has_relative_prefabs,
                        relative_procs,
                    ) {
                        needs_tree = true;
                    }
                }
                for (path, _) in &parser.member_parameter_uses {
                    if validate_member_parameter_type(base, path).is_some() {
                        needs_tree = true;
                        break;
                    }
                }
                for (owner, ident, _) in &parser.call_parameter_ident_uses {
                    if !validate_call_parameter_ident(base, owner, ident) {
                        needs_tree = true;
                        break;
                    }
                }
            }
            None => {
                if parser.has_relative_prefabs
                    || !parser.relative_procs.is_empty()
                    || !parser.member_parameter_uses.is_empty()
                    || !parser.call_parameter_ident_uses.is_empty()
                {
                    needs_tree = true;
                }
            }
        }
        if needs_tree {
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
            if let Some(message) = validate_member_parameter_type(&tree, &path) {
                DMError::new(location, message).register(self.ctx);
            }
        }
        for (owner, ident, location) in self.call_parameter_ident_uses {
            if !validate_call_parameter_ident(&tree, &owner, &ident) {
                DMError::new(location, format!("undefined var: {ident}")).register(self.ctx);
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

    /// Move out the current owned-payload token (string/resource/interp) without
    /// cloning when not inside a speculative rewind window, then advance.
    #[inline]
    fn take_owned_token(&mut self) -> Token {
        let tok = if self.speculating == 0 {
            self.tokens
                .get_mut(self.pos)
                .map_or(Token::Eof, |t| std::mem::replace(&mut t.token, Token::Eof))
        } else {
            self.token().clone()
        };
        if !matches!(tok, Token::Eof) {
            self.pos += 1;
            self.tokens.ensure(self.pos + 2);
        }
        tok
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

    fn consume_colon(&mut self) -> bool {
        if is_colon(self.token()) {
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

    fn take_shared_ident_ws(&mut self) -> Option<(Ident2, bool)> {
        let Token::Ident(name, had_ws) = self.token() else { return None };
        let result = (name.clone(), *had_ws);
        self.advance();
        Some(result)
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

    fn parse_declarations(&mut self, current_type: &str, stop_at_brace: bool, group: Option<(ProcDeclKind, Option<ProcFlags>)>) {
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

    fn parse_member_vars(&mut self, owner: &str, prefix: &[Ident2], location: Location, allow_multiple: bool) -> bool {
        let mut components = prefix.to_vec();
        while self.at_ident("var")
            && matches!(
                self.next_token(),
                Token::Punct(Punctuation::Slash | Punctuation::LBrace | Punctuation::Semicolon) | Token::Ident(_, _)
            )
        {
            self.advance();
            if self.at_punct(Punctuation::Semicolon)
                || (self.at_punct(Punctuation::Slash) && self.next_at_punct(Punctuation::Semicolon))
            {
                self.consume_punct(Punctuation::Slash);
                self.skip_separators();
            }
        }
        let path = self.parse_decl_path();
        if !allow_multiple
            && path.segments.is_empty()
            && matches!(path.first, Some(PathOp::Dot | PathOp::Colon))
            && matches!(self.token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace))
        {
            return false;
        }
        for part in &path.segments { self.tree.enter_declaration(Some(part)); }
        components.extend(path.segments);
        if self.consume_punct(Punctuation::LBrace) {
            let mut declared_any = false;
            loop {
                self.skip_separators();
                if self.consume_punct(Punctuation::RBrace) {
                    if !declared_any {
                        self.error("expected a variable name");
                    }
                    return declared_any;
                }
                if matches!(self.token(), Token::Eof) {
                    self.error("unterminated variable declaration block");
                    return declared_any;
                }
                let before = self.pos;
                let parent = self.tree.declaration_node;
                if self.parse_member_vars(owner, &components, self.location(), false) {
                    declared_any = true;
                }
                self.tree.declaration_node = parent;
                if self.pos == before {
                    self.advance();
                }
            }
        }
        if components.len() == prefix.len() {
            self.error("expected a variable name");
            self.synchronize_declaration();
            return false;
        }
        let name = components.pop().unwrap();
        if name == "var" {
            self.error("expected a variable name");
            self.synchronize_declaration();
            return false;
        }
        let ty = self.tree.require_type(location, owner);
        let var_type = self.var_type_from_components(&components);
        for (var, root_scope) in self.parse_var_list_tail(var_type, name, allow_multiple, true) {
            if root_scope && !owner.is_empty() {
                self.declare_root_var(location, var);
            } else {
                self.tree.declare_var(ty, &var.name, location, DocCollection::default(), var.var_type, var.value);
            }
        }
        true
    }

    fn declare_root_var(&mut self, location: Location, var: VarStatement) {
        let saved = self.tree.declaration_node;
        self.tree.declaration_node = 0;
        self.tree.enter_declaration(Some("var"));
        self.tree.enter_declaration(Some(var.name.as_str()));
        let root = self.tree.require_type(location, "");
        self.tree.declare_var(root, &var.name, location, DocCollection::default(), var.var_type, var.value);
        self.tree.declaration_node = saved;
    }

    fn at_member_proc_header(&self) -> bool {
        if self.at_ident("proc") || self.at_ident("verb") {
            return matches!(
                self.next_token(),
                Token::Punct(Punctuation::Slash | Punctuation::LBrace) | Token::Ident(_, _)
            );
        }
        matches!(self.token(), Token::Ident(_, _)) && self.next_at_punct(Punctuation::LParen)
    }

    fn parse_declaration(&mut self, current_type: &str, group: Option<(ProcDeclKind, Option<ProcFlags>)>) {
        let location = self.location();
        if self.consume_ident("var") {
            // A bare var declaration belongs at this point in its block. It
            // does not reopen the shared explicit /var path.
            self.tree.enter_declaration(None);
            if self.at_punct(Punctuation::Semicolon)
                || (self.at_punct(Punctuation::Slash) && self.next_at_punct(Punctuation::Semicolon))
            {
                // Alone on its line (`var` or `var/`), it takes the next declaration of the block.
                self.consume_punct(Punctuation::Slash);
                self.skip_separators();
                while self.consume_ident("var") {
                    if self.at_punct(Punctuation::Slash) && self.next_at_punct(Punctuation::Semicolon) {
                        self.advance();
                    }
                    self.skip_separators();
                }
                if self.at_member_proc_header() {
                    self.error("expected a variable name");
                    return;
                }
            }
            self.parse_member_vars(current_type, &[], location, true);
            return;
        }
        if self.at_ident("proc") || self.at_ident("verb") {
            let kind = if self.consume_ident("verb") { ProcDeclKind::Verb } else { self.expect_ident("proc"); ProcDeclKind::Proc };
            self.tree.enter_declaration(Some(if kind == ProcDeclKind::Verb { "verb" } else { "proc" }));
            if self.consume_punct(Punctuation::LBrace) {
                self.parse_declarations(current_type, true, Some((kind, None)));
                return;
            }
            let mut path = self.parse_decl_path();
            let is_final_block = path.first == Some(PathOp::Slash)
                && path.segments.len() == 1
                && path.segments[0] == "final";
            if path.first == Some(PathOp::Slash)
                && (path.segments.is_empty() || is_final_block)
                && self.consume_punct(Punctuation::LBrace)
            {
                self.parse_declarations(current_type, true, Some((kind, is_final_block.then_some(ProcFlags::FINAL))));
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
            // A separator alone on its line declares nothing, or introduces a scoped declaration block.
            if let Some(first) = path.first {
                if matches!(self.token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)) {
                    return;
                }
                if self.consume_punct(Punctuation::LBrace) {
                    let target = if first == PathOp::Slash {
                        self.tree.declaration_node = 0;
                        ""
                    } else {
                        current_type
                    };
                    self.parse_declarations(target, true, group);
                    return;
                }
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
        // owner. Use the first marker so repeated `var` segments inside a
        // variable path (e.g. `/var/foo/bar/var/const/x`) keep the original
        // owner instead of treating `foo/bar` as a type path. A parameter list
        // also makes the final component a proc name, including `/world/New()`
        // and bare `name()` overrides.
        let marker = path.segments.iter().position(|part| matches!(part.as_str(), "var" | "proc" | "verb"));
        if let Some(i) = marker.filter(|i| {
            path.segments[*i] != "var"
                && self.at_punct(Punctuation::LBrace)
                && (*i + 1 == path.segments.len()
                    || (*i + 2 == path.segments.len() && path.segments[*i + 1] == "final"))
        }) {
            let owner = self.owner_path(current_type, &path, &path.segments[..i]);
            let kind = if path.segments[i] == "verb" { ProcDeclKind::Verb } else { ProcDeclKind::Proc };
            let flags = (i + 2 == path.segments.len()).then_some(ProcFlags::FINAL);
            self.advance();
            self.parse_declarations(&owner, true, Some((kind, flags)));
            return;
        }
        if let Some(i) = marker.filter(|i| path.segments[*i] == "var" && self.at_punct(Punctuation::LBrace)) {
            let owner = self.owner_path(current_type, &path, &path.segments[..i]);
            self.parse_member_vars(&owner, &path.segments[i + 1..], location, false);
            return;
        }
        if self.at_punct(Punctuation::LParen) || marker.is_some_and(|i| i + 1 < path.segments.len() && path.segments[i] != "var") {
            let marker = marker.filter(|i| path.segments[*i] != "var");
            let (mut name_index, kind, group_flags) = match marker {
                Some(i) => (i + 1, if path.segments[i] == "verb" { Some(ProcDeclKind::Verb) } else { Some(ProcDeclKind::Proc) }, None),
                None => (path.segments.len() - 1, group.map(|(k, _)| k), group.and_then(|(_, f)| f)),
            };
            let flags = if path.segments.get(name_index).map(Ident2::as_str) == Some("final") && name_index + 1 < path.segments.len() {
                name_index += 1;
                Some(ProcFlags::FINAL)
            } else {
                group_flags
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
            let Some(name) = path.segments.last().cloned().filter(|name| i + 1 < path.segments.len() && name.as_str() != "var") else {
                self.error("expected a variable name");
                return;
            };
            let owner = self.owner_path(current_type, &path, &path.segments[..i]);
            let var_type = self.var_type_from_components(&path.segments[i + 1..path.segments.len() - 1]);
            let ty = self.tree.require_type(location, &owner);
            for (var, root_scope) in self.parse_var_list_tail(var_type, name, false, true) {
                if root_scope && !owner.is_empty() {
                    self.declare_root_var(location, var);
                } else {
                    self.tree.declare_var(ty, &var.name, location, DocCollection::default(), var.var_type, var.value);
                }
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
        self.catch_counter = 0;
        self.expect_punct(Punctuation::LParen, "`(` after proc name");
        let parameters = self.parse_parameters(owner);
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
            let mut prev_had_ws = true;
            if let Some((name, had_ws)) = self.take_shared_ident_ws() {
                path.push(name.into());
                prev_had_ws = had_ws;
            } else {
                self.error("expected a return type path");
            }
            while !prev_had_ws && self.at_punct(Punctuation::Slash) {
                let slash_loc = self.location();
                self.advance();
                let next_loc = self.location();
                let touches = next_loc.line == slash_loc.line && next_loc.column <= slash_loc.column + 1;
                if !touches {
                    break;
                }
                let Token::Ident(name, had_ws) = self.token() else { break };
                if stmt::is_statement_keyword(name) {
                    break;
                }
                let name = name.clone();
                let had_ws = *had_ws;
                self.advance();
                path.push(name.into());
                prev_had_ws = had_ws;
            }
            ProcReturnType::TypePath(path)
        } else {
            ProcReturnType::InputType(self.parse_as_input_type())
        }
    }

    /// Whether the tokens at `pos` form a `.` path self-segment followed by `/`
    /// (e.g. `./` inside `var/./var/const/y`).
    fn at_dot_slash_segment(&mut self, pos: usize) -> bool {
        self.tokens.ensure(pos + 2);
        self.tokens.get(pos).is_some_and(|t| is_dot(&t.token))
            && self.tokens.get(pos + 1).is_some_and(|t| t.token == Token::Punct(Punctuation::Slash))
    }

    /// Parse a slash-separated declaration path. The first operation is kept
    /// separately because an empty leading operation means a relative path.
    fn parse_decl_path(&mut self) -> DeclPath {
        let first = match self.token() {
            Token::Punct(Punctuation::Slash) => {
                self.advance();
                // Collapse macro-expanded adjacent `/` tokens (e.g. `#define SEG /datum/a` -> `/SEG`)
                // and `.` self-segments (e.g. `var/./var/const/y`).
                loop {
                    if self.at_punct(Punctuation::Slash)
                        && (matches!(self.next_token(), Token::Ident(_, _) | Token::Punct(Punctuation::Slash))
                            || self.at_dot_slash_segment(self.pos + 1))
                    {
                        self.advance();
                    } else if self.at_dot_slash_segment(self.pos) {
                        self.advance();
                        self.advance();
                    } else {
                        break;
                    }
                }
                Some(PathOp::Slash)
            }
            Token::Punct(Punctuation::Dot | Punctuation::TightDot) => { self.advance(); Some(PathOp::Dot) }
            Token::Punct(Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon) => { self.advance(); Some(PathOp::Colon) }
            _ => None,
        };
        let mut segments = Vec::new();
        if let Some(name) = self.take_shared_ident() {
            segments.push(name);
        }
        loop {
            if path_operator_prefix(&segments)
                && matches!(self.token(), Token::Punct(Punctuation::Slash | Punctuation::Dot | Punctuation::TightDot | Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon))
                && !matches!(self.next_token(), Token::Ident(_, _))
            {
                break;
            }
            if !segments.is_empty()
                && self.at_punct(Punctuation::Slash)
                && self.next_at_punct(Punctuation::Slash)
            {
                self.advance();
                continue;
            }
            if !segments.is_empty()
                && self.at_punct(Punctuation::Slash)
                && self.at_dot_slash_segment(self.pos + 1)
            {
                self.advance();
                self.advance();
                continue;
            }
            if !segments.is_empty()
                && is_dot(self.token())
                && self.next_at_punct(Punctuation::Slash)
            {
                self.advance();
                continue;
            }
            if !segments.is_empty()
                && self.at_punct(Punctuation::Slash)
                && matches!(self.tokens.get(self.pos - 1).map(|t| &t.token), Some(Token::Ident(_, false)))
                && !matches!(self.next_token(), Token::Ident(name, _) if name != "as")
            {
                self.advance();
                break;
            }
            let separator = match self.token() {
                Token::Punct(Punctuation::Slash) => PathOp::Slash,
                Token::Punct(Punctuation::Dot | Punctuation::TightDot) => PathOp::Dot,
                Token::Punct(Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon) => PathOp::Colon,
                _ => break,
            };
            self.advance();
            if separator == PathOp::Slash {
                while self.at_punct(Punctuation::Slash) {
                    self.advance();
                }
            }
            match self.take_shared_ident() {
                Some(name) => segments.push(name),
                None => {
                    self.error(format!("expected a name after path separator"));
                    break;
                }
            }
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
            if component.as_str() == "var" {
                path_parts.clear();
                continue;
            }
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

    fn parse_var_list(&mut self, allow_multiple: bool, location: Location, allow_trailing_slash: bool) -> Vec<VarStatement> {
        let Some((var_type, name)) = self.try_parse_var_name(allow_trailing_slash) else {
            return Vec::new();
        };
        let mut locals = Vec::with_capacity(1);
        for (var, root_scope) in self.parse_var_list_tail(var_type, name, allow_multiple, allow_trailing_slash) {
            if root_scope {
                self.declare_root_var(location, var);
            } else {
                locals.push(var);
            }
        }
        locals
    }

    fn parse_var_list_tail(
        &mut self,
        mut var_type: VarType,
        mut name: Ident2,
        allow_multiple: bool,
        allow_trailing_slash: bool,
    ) -> Vec<(VarStatement, bool)> {
        let mut result = Vec::with_capacity(1);
        let mut root_scope = false;
        loop {
            let suffix = self.parse_var_suffix();
            if suffix.list.iter().any(Option::is_none) && var_type.type_path.is_empty() {
                var_type.type_path = self.list_type_path.clone();
            }
            if self.at_ident("as") {
                var_type.input_type = self.parse_as_input_type();
            }
            let value = if self.consume_punct(Punctuation::Assign) {
                Some(self.parse_expression_precedence(expr::PREC_ASSIGN))
            } else if suffix.list.iter().any(Option::is_some) {
                Some(list_suffix_expression(suffix))
            } else {
                None
            };
            if self.at_ident("as") {
                var_type.input_type = self.parse_as_input_type();
            }
            if self.consume_punct(Punctuation::In) {
                let _ = self.parse_expression_inner();
            }
            let name_id = self.names.intern_shared(&name);
            result.push((VarStatement { var_type, name: name_id, value }, root_scope));
            if !allow_multiple || !self.consume_punct(Punctuation::Comma) {
                break;
            }
            // The type and modifiers of the previous name do not carry over.
            root_scope = self.at_punct(Punctuation::Slash)
                && matches!(self.next_token(), Token::Ident(s, _) if s == "var");
            if root_scope {
                self.advance(); // `/`
                self.advance(); // `var`
                if !self.consume_punct(Punctuation::Slash) {
                    self.error("expected `/` after `/var`");
                    break;
                }
                while (self.at_ident("var") && self.next_at_punct(Punctuation::Slash))
                    || self.at_dot_slash_segment(self.pos)
                {
                    self.advance();
                    self.advance();
                }
                if !matches!(self.token(), Token::Ident(_, _)) {
                    self.error("expected a variable name");
                    break;
                }
            } else if !matches!(self.token(), Token::Ident(_, _)) {
                self.error("expected a variable name after `,`");
                break;
            } else if self.consume_ident("var") {
                if self.consume_punct(Punctuation::Slash) {
                    while (self.at_ident("var") && self.next_at_punct(Punctuation::Slash))
                        || self.at_dot_slash_segment(self.pos)
                    {
                        self.advance();
                        self.advance();
                    }
                    if !matches!(self.token(), Token::Ident(_, _)) {
                        self.error("expected a variable name");
                        break;
                    }
                } else if !matches!(self.token(), Token::Ident(_, _)) {
                    self.error("expected a variable name");
                    break;
                }
            }
            let Some((next_type, next_name)) = self.try_parse_var_name(allow_trailing_slash) else {
                break;
            };
            if next_name == "var" {
                self.error("expected a variable name");
                break;
            }
            var_type = next_type;
            name = next_name;
        }
        result
    }

    fn try_parse_var_name(&mut self, allow_trailing_slash: bool) -> Option<(VarType, Ident2)> {
        self.try_parse_var_name_opts(allow_trailing_slash, true)
    }

    fn try_parse_var_name_opts(&mut self, allow_trailing_slash: bool, allow_path_ops: bool) -> Option<(VarType, Ident2)> {
        let mut components = Vec::new();
        self.parse_var_components(&mut components, allow_trailing_slash, allow_path_ops);
        self.try_var_name_from_components(components)
    }

    fn try_var_name_from_components(&mut self, mut components: Vec<Ident2>) -> Option<(VarType, Ident2)> {
        if components.is_empty() {
            self.error("expected a variable name");
            return None;
        }
        let name = components.pop().unwrap();
        Some((self.var_type_from_components(&components), name))
    }

    fn var_name_from_components(&mut self, components: Vec<Ident2>) -> (VarType, Ident2) {
        self.try_var_name_from_components(components)
            .unwrap_or_else(|| (VarType::default(), Ident2::from("<error>")))
    }

    fn parse_var_name_opts(&mut self, allow_trailing_slash: bool, allow_path_ops: bool) -> (VarType, Ident2) {
        self.try_parse_var_name_opts(allow_trailing_slash, allow_path_ops)
            .unwrap_or_else(|| (VarType::default(), Ident2::from("<error>")))
    }

    fn parse_var_components(&mut self, components: &mut Vec<Ident2>, allow_trailing_slash: bool, allow_path_ops: bool) {
        let mut prev_had_ws = false;
        let mut had_ident = false;
        if allow_path_ops {
            while self.at_dot_slash_segment(self.pos) {
                self.advance();
                self.advance();
            }
        }
        if let Some((name, had_ws)) = self.take_shared_ident_ws() {
            components.push(name);
            prev_had_ws = had_ws;
            had_ident = true;
        }
        loop {
            if self.at_punct(Punctuation::Slash) {
                if allow_trailing_slash && !had_ident && self.next_at_punct(Punctuation::LBrace) {
                    self.advance();
                    break;
                }
                if allow_path_ops && self.at_dot_slash_segment(self.pos + 1) {
                    self.advance();
                    self.advance();
                    continue;
                }
                let can_trail = allow_trailing_slash && had_ident && !prev_had_ws;
                if can_trail && is_trailing_var_slash_follower(self.next_token()) {
                    self.advance();
                    break;
                }
                if had_ident && prev_had_ws && !matches!(self.next_token(), Token::Ident(_, _)) {
                    self.error("expected a name in variable type");
                    break;
                }
                self.advance();
                if allow_path_ops {
                    while self.at_dot_slash_segment(self.pos) {
                        self.advance();
                        self.advance();
                    }
                }
                match self.take_shared_ident_ws() {
                    Some((name, had_ws)) => {
                        components.push(name);
                        prev_had_ws = had_ws;
                        had_ident = true;
                    }
                    None => {
                        self.error("expected a name in variable type");
                        break;
                    }
                }
            } else if allow_path_ops
                && had_ident
                && is_dot(self.token())
                && self.next_at_punct(Punctuation::Slash)
            {
                self.advance();
            } else if allow_path_ops
                && had_ident
                && matches!(
                    self.token(),
                    Token::Punct(
                        Punctuation::Dot
                            | Punctuation::TightDot
                            | Punctuation::Colon
                            | Punctuation::LeadingColon
                            | Punctuation::CloseColon
                    )
                )
                && matches!(self.next_token(), Token::Ident(_, _))
            {
                self.advance();
                if let Some((name, had_ws)) = self.take_shared_ident_ws() {
                    components.push(name);
                    prev_had_ws = had_ws;
                    had_ident = true;
                }
            } else {
                break;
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

    pub(super) fn record_member_parameter_use(&mut self, name: &str, location: Location) {
        if let Some((_, path)) = self.member_parameters.iter().find(|(parameter, _)| parameter.as_str() == name) {
            self.member_parameter_uses.push((path.clone(), location));
        }
    }

    fn parse_parameters(&mut self, owner: &str) -> Vec<Parameter> {
        let mut parameters = Vec::new();
        let mut ellipsis: Option<Parameter> = None;
        let mut pending_call_idents = Vec::new();
        while !self.at_punct(Punctuation::RParen) && !matches!(self.token(), Token::Eof) {
            let location = self.location();
            if self.consume_punct(Punctuation::Ellipsis) {
                // BYOND binds parameters declared after `...` into consecutive positional
                // slots alongside parameters before `...`; keep `...` trailing so all
                // runtime positional binders see every named parameter.
                ellipsis.get_or_insert(Parameter {
                    var_type: VarType::default(),
                    name: "...".into(),
                    default: None,
                    input_type: None,
                    in_list: None,
                    location,
                });
            } else {
                self.consume_ident("var");
                let (mut var_type, name) = self.parse_parameter_name();
                let suffix = if self.at_punct(Punctuation::LParen) {
                    self.skip_parameter_call(&mut pending_call_idents);
                    None
                } else {
                    self.parse_parameter_size()
                };
                if suffix.is_some()
                    && !matches!(var_type.type_path.first().map(String::as_str), Some("list" | "alist"))
                {
                    if var_type.type_path.is_empty() {
                        var_type.type_path = self.list_type_path.clone();
                    } else {
                        let mut path = Vec::with_capacity(var_type.type_path.len() + 1);
                        path.push(String::from("list"));
                        path.extend(var_type.type_path.iter().cloned());
                        var_type.type_path = self.type_path(&path);
                    }
                }
                // Multi-bracket suffixes or type lists must end the parameter.
                if suffix == Some(ParameterSize::Restricted)
                    && !matches!(self.token(), Token::Punct(Punctuation::Comma | Punctuation::RParen))
                {
                    self.error("expected `,` or `)` after a list of types");
                }
                let mut default = if self.consume_punct(Punctuation::Assign) {
                    let expr = self.parse_expression_inner();
                    // Tolerate stray `;` from macro-expanded defaults (`#define D1 1;`).
                    self.skip_separators();
                    Some(expr)
                } else {
                    None
                };
                if suffix == Some(ParameterSize::CommaDimensions) {
                    default = None;
                }
                let input_type = if self.at_ident("as") { Some(self.parse_as_input_type()) } else { None };
                if let Some(input_type) = input_type {
                    var_type.input_type = input_type;
                }
                let in_list = if self.consume_punct(Punctuation::In) {
                    let expr = self.parse_expression_inner();
                    self.skip_separators();
                    Some(expr)
                } else {
                    None
                };
                parameters.push(Parameter { var_type, name: name.into(), default, input_type, in_list: in_list.map(Box::new), location });
            }
            if !self.consume_punct(Punctuation::Comma) {
                break;
            }
            if self.at_punct(Punctuation::RParen) {
                break;
            }
        }
        if let Some(varargs) = ellipsis {
            parameters.push(varargs);
        }
        self.expect_punct(Punctuation::RParen, "`)` after parameters");
        for (ident, loc) in pending_call_idents {
            if !parameters.iter().any(|p| p.name == ident.as_str()) {
                self.call_parameter_ident_uses.push((owner.to_owned(), ident, loc));
            }
        }
        parameters
    }

    /// `src:key` and `mob/M.key` declare `key`, like `src/key` and `mob/M/key`.
    fn parse_parameter_name(&mut self) -> (VarType, Ident2) {
        let mut components = Vec::new();
        self.parse_var_components(&mut components, true, false);
        let mut member = false;
        while !components.is_empty() && self.at_tight_member() {
            self.advance();
            self.parse_var_components(&mut components, true, false);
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
            && matches!(self.token(), Token::Punct(Punctuation::TightDot | Punctuation::LeadingColon | Punctuation::CloseColon))
            && matches!(self.tokens.get(self.pos - 1).map(|t| &t.token), Some(Token::Ident(_, false)))
            && matches!(self.next_token(), Token::Ident(..))
    }

    /// `M.act(src)` has the form of a call, but the arguments mean nothing.
    fn skip_parameter_call(&mut self, pending_idents: &mut Vec<(Ident2, Location)>) {
        while self.consume_punct(Punctuation::LParen) {
            while !self.at_punct(Punctuation::RParen) && !matches!(self.token(), Token::Eof) {
                if self.consume_punct(Punctuation::Comma) {
                    continue;
                }
                if self.at_punct(Punctuation::Sub)
                    && matches!(self.next_token(), Token::Int(_) | Token::Float(_))
                {
                    self.advance();
                    self.advance();
                } else if matches!(self.token(), Token::Int(_) | Token::Float(_) | Token::String(_)) {
                    self.advance();
                } else if self.consume_punct(Punctuation::Slash) {
                    if self.take_shared_ident().is_none() {
                        self.error("expected a type path in parameter");
                        break;
                    }
                    while self.consume_punct(Punctuation::Slash) {
                        if self.take_shared_ident().is_none() {
                            break;
                        }
                    }
                } else if let Token::Ident(name, _) = self.token() {
                    let name = name.clone();
                    let loc = self.location();
                    self.advance();
                    if !matches!(name.as_str(), "src" | "usr" | "null" | "world" | "args" | "global") {
                        pending_idents.push((name, loc));
                    }
                } else {
                    break;
                }
                if !self.consume_punct(Punctuation::Comma) {
                    break;
                }
            }
            if !self.expect_punct(Punctuation::RParen, "`)` after parameter name") {
                break;
            }
        }
        if self.at_punct(Punctuation::LBracket) || self.at_ident("as") {
            self.error("expected `,` or `)` after parameter");
        }
    }

    /// The size is only a note for the reader, the parameter stays null without an argument.
    fn parse_parameter_size(&mut self) -> Option<ParameterSize> {
        let mut groups = 0usize;
        let mut has_prefab = false;
        let mut has_comma_dim = false;
        while self.consume_punct(Punctuation::LBracket) {
            groups += 1;
            let mut after_comma = false;
            while !self.at_punct(Punctuation::RBracket) && !matches!(self.token(), Token::Eof) {
                if self.consume_punct(Punctuation::Comma) {
                    after_comma = true;
                    continue;
                }
                let expression = self.parse_expression_inner();
                if expr_contains_prefab(&expression) {
                    has_prefab = true;
                }
                if after_comma {
                    has_comma_dim = true;
                }
                if !self.at_punct(Punctuation::Comma) { break; }
            }
            if !self.expect_punct(Punctuation::RBracket, "`]` after list size") { break; }
        }
        if groups == 0 {
            None
        } else if groups > 1 || has_prefab {
            Some(ParameterSize::Restricted)
        } else if has_comma_dim {
            Some(ParameterSize::CommaDimensions)
        } else {
            Some(ParameterSize::Single)
        }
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
    CommaDimensions,
    Restricted,
}

fn validate_member_parameter_type(tree: &ObjectTree, path: &[Ident]) -> Option<String> {
    let check = if path.first().map(String::as_str) == Some("list") && path.len() > 1 {
        &path[1..]
    } else {
        path
    };
    if tree.type_by_path(check.iter()).is_none() {
        Some(format!("undefined type: /{}", check.join("/")))
    } else {
        None
    }
}

fn validate_call_parameter_ident(tree: &ObjectTree, owner: &str, name: &str) -> bool {
    if tree.root().get_var_declaration(name).is_some() {
        return true;
    }
    if !owner.is_empty() {
        if let Some(ty) = tree.find(owner) {
            if ty.get_var_declaration(name).is_some() {
                return true;
            }
        }
    }
    false
}

fn is_trailing_var_slash_follower(token: &Token) -> bool {
    match token {
        Token::Eof => true,
        Token::Ident(name, _) => name == "as",
        Token::Punct(
            Punctuation::Assign
            | Punctuation::LBracket
            | Punctuation::Comma
            | Punctuation::In
            | Punctuation::LBrace
            | Punctuation::Semicolon
            | Punctuation::RBrace
            | Punctuation::RParen,
        ) => true,
        _ => false,
    }
}

fn expr_contains_prefab(expr: &Expression) -> bool {
    match expr {
        Expression::Base { term, follow } => {
            let in_term = match &term.elem {
                Term::Prefab(_) | Term::NewPrefab { .. } => true,
                Term::Expr(inner) => expr_contains_prefab(inner),
                Term::InterpString(_, parts) => parts.iter().any(|(e, _)| e.as_ref().is_some_and(expr_contains_prefab)),
                Term::Call(_, args)
                | Term::GlobalCall(_, args)
                | Term::SelfCall(args)
                | Term::ParentCall(args)
                | Term::List(args) => args.iter().any(expr_contains_prefab),
                Term::NewImplicit { args: Some(args) } | Term::NewMiniExpr { args: Some(args), .. } => {
                    args.iter().any(expr_contains_prefab)
                }
                Term::Pick(choices) => choices.iter().any(|(w, v)| w.as_ref().is_some_and(expr_contains_prefab) || expr_contains_prefab(v)),
                Term::Input { args, in_list, .. } | Term::Locate { args, in_list } => {
                    args.iter().any(expr_contains_prefab) || in_list.as_deref().is_some_and(expr_contains_prefab)
                }
                Term::DynamicCall(a, b) => a.iter().any(expr_contains_prefab) || b.iter().any(expr_contains_prefab),
                Term::ExternalCall { library, function, args } => {
                    library.as_deref().is_some_and(expr_contains_prefab)
                        || expr_contains_prefab(function)
                        || args.iter().any(expr_contains_prefab)
                }
                _ => false,
            };
            in_term || follow.iter().any(|f| match &f.elem {
                Follow::Index(_, idx) => expr_contains_prefab(idx),
                Follow::Call(_, _, args) => args.iter().any(expr_contains_prefab),
                _ => false,
            })
        }
        Expression::BinaryOp { lhs, rhs, .. } | Expression::AssignOp { lhs, rhs, .. } => {
            expr_contains_prefab(lhs) || expr_contains_prefab(rhs)
        }
        Expression::TernaryOp { cond, if_, else_ } => {
            expr_contains_prefab(cond) || expr_contains_prefab(if_) || expr_contains_prefab(else_)
        }
    }
}

struct DeclPath {
    first: Option<PathOp>,
    segments: Vec<Ident2>,
}

fn path_operator_prefix(segments: &[Ident2]) -> bool {
    segments.last().map(Ident2::as_str) == Some("operator")
}

pub(super) fn is_colon(token: &Token) -> bool {
    matches!(token, Token::Punct(Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon))
}

pub(super) fn is_tight_colon(token: &Token) -> bool {
    matches!(token, Token::Punct(Punctuation::LeadingColon | Punctuation::CloseColon))
}

pub(super) fn is_dot(token: &Token) -> bool {
    matches!(token, Token::Punct(Punctuation::Dot | Punctuation::TightDot))
}

pub(super) fn is_tight_dot(token: &Token) -> bool {
    matches!(token, Token::Punct(Punctuation::TightDot))
}



pub(super) fn operator_punctuation(punct: Punctuation) -> Option<&'static str> {
    Some(match punct {
        Punctuation::Add => "+",
        Punctuation::Sub => "-",
        Punctuation::Mul => "*",
        Punctuation::Slash => "/",
        Punctuation::Dot | Punctuation::TightDot => ".",
        Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon => ":",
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
