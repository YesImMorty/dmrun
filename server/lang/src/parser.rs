//! Recursive-descent parser for DreamMaker source.
//!
//! The parser owns its token stream and produces immutable, boxed AST nodes.
//! Object-tree insertion and finalization are delegated to `objtree` so source
//! ordering, parent selection, and constant folding have a single owner.

use crate::ast::*;
use crate::lexer::{LocatedToken, Punctuation, StrLit, Token};
use crate::objtree::{DocCollection, ObjectTree, ObjectTreeBuilder, ProcDeclBuilder, ProcFlags, ProcReturnType};
use crate::{Context, DMError, Location, SyntaxMode, SyntaxState};

mod expr;
mod stmt;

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
    type_paths: std::collections::HashSet<std::sync::Arc<[Ident]>>,
    had_error: bool,
    ternary_depth: usize,
    ternary_bases: Vec<usize>,
    paren_depth: usize,
    c_switch_counter: usize,
    has_relative_prefabs: bool,
    relative_procs: std::collections::BTreeSet<(crate::objtree::NodeIndex, usize)>,
}

// Most lookahead is two tokens. A ternary can inspect the rest of its
// expression and a speculative for-header can rewind. Keep absolute positions
// for both, retiring prefixes only at committed declaration boundaries.
struct TokenWindow<'a> {
    input: Box<dyn Iterator<Item = LocatedToken> + 'a>,
    buffer: std::collections::VecDeque<(LocatedToken, SyntaxState)>,
    current_syntax: SyntaxState,
    start: usize,
    eof: bool,
}

impl TokenWindow<'_> {
    fn ensure(&mut self, pos: usize) {
        while !self.eof && pos >= self.start + self.buffer.len() {
            let location = self.buffer.back().map_or(Location::builtins(), |(t, _)| t.location);
            let token = loop {
                match self.input.next() {
                    Some(LocatedToken { token: Token::DocComment(_), .. }) => continue,
                    Some(LocatedToken { token: Token::Pragma(state), .. }) => {
                        self.current_syntax = state;
                        continue;
                    }
                    Some(tok) => break tok,
                    None => break LocatedToken { location, token: Token::Eof },
                }
            };
            self.eof = matches!(token.token, Token::Eof);
            self.buffer.push_back((token, self.current_syntax));
        }
    }

    fn get(&self, pos: usize) -> Option<&LocatedToken> {
        self.buffer.get(pos - self.start).map(|(tok, _)| tok)
    }

    fn syntax_at(&self, pos: usize) -> SyntaxState {
        self.buffer.get(pos - self.start).map_or(self.current_syntax, |(_, syn)| *syn)
    }

    fn retire(&mut self, pos: usize) {
        if pos - self.start >= 1024 {
            self.buffer.drain(..pos - self.start);
            self.start = pos;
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
            buffer: Default::default(),
            current_syntax: SyntaxState::default(),
            start: 0,
            eof: false,
        };
        tokens.ensure(2);
        let mut tree = ObjectTreeBuilder::default();
        if builtins {
            tree.register_builtins();
        }
        Self {
            ctx, tokens, tree, pos: 0, had_error: false,
            names: Default::default(), body: Default::default(), type_paths: Default::default(),
            ternary_depth: 0, ternary_bases: Vec::new(), paren_depth: 0,
            c_switch_counter: 0,
            has_relative_prefabs: false,
            relative_procs: Default::default(),
        }
    }

    /// Parse declarations from one preprocessed include without resolving
    /// inheritance or evaluating constants against an incomplete world.
    pub fn parse_fragment<I>(ctx: &'ctx Context, input: I) -> ObjectTree
    where I: IntoIterator<Item = LocatedToken>, I::IntoIter: 'ctx {
        let mut parser = Self::new_without_builtins(ctx, input);
        parser.parse_declarations("", false, None);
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
        self.tree.resolve_relative_prefabs(&mut self.names, self.has_relative_prefabs, self.relative_procs);
        self.tree.compact(&mut self.names);
        self.names.finish();
        (fatal, self.tree.finish(self.ctx, fatal))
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

    fn parse_member_vars(&mut self, owner: &str, prefix: &[String], location: Location) {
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
            self.finish_operator_name(&mut path);
            for part in &path.segments { self.tree.enter_declaration(Some(part)); }
            let flags = if path.segments.first().map(String::as_str) == Some("final") && path.segments.len() > 1 {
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
            self.parse_proc_tail(&owner, name, Some(kind), flags, location);
            return;
        }

        let mut path = self.parse_decl_path();
        if path.segments.is_empty() {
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
            let flags = if path.segments.get(name_index).map(String::as_str) == Some("final") && name_index + 1 < path.segments.len() {
                name_index += 1;
                Some(ProcFlags::FINAL)
            } else {
                None
            };
            if name_index >= path.segments.len() {
                self.error("expected a proc name");
                return;
            }
            let name = std::mem::take(&mut path.segments[name_index]);
            let owner_end = marker.unwrap_or(name_index);
            let owner = self.owner_path(current_type, &path, &path.segments[..owner_end]);
            self.parse_proc_tail(&owner, name, kind, flags, location);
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

    fn parse_proc_tail(&mut self, owner: &str, name: String, kind: Option<ProcDeclKind>, flags: Option<ProcFlags>, location: Location) {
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
        std::mem::take(&mut self.body).finish();
        let ty = self.tree.require_type(location, owner);
        let declaration = kind.map(|kind| ProcDeclBuilder::new(kind, flags));
        if let Err(error) = self.tree.register_proc(self.ctx, location, ty, &name, declaration, parameters, return_type, code, None) {
            error.register(self.ctx);
            self.had_error = true;
        } else if self.has_relative_prefabs {
            self.relative_procs.insert((ty, self.tree.proc_slot(ty, &name)));
        }
        self.has_relative_prefabs = outer_relative;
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
                match self.take_ident() {
                    Some((name, _)) => path.push(name),
                    None => { self.error("expected a return type path component"); break; }
                }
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
        if let Some((name, _)) = self.take_ident() {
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
            match self.take_ident() {
                Some((name, _)) => segments.push(name),
                None => {
                    self.error(format!("expected a name after path separator"));
                    break;
                }
            }
            let _ = separator;
        }
        DeclPath { first, segments }
    }

    fn owner_path<'a>(&self, current_type: &'a str, path: &DeclPath, tail: &[String]) -> std::borrow::Cow<'a, str> {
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
        if let Some(shared) = self.type_paths.get(path) { return shared.clone(); }
        let shared = std::sync::Arc::<[Ident]>::from(path);
        self.type_paths.insert(shared.clone());
        shared
    }

    fn var_type_from_components(&mut self, components: &[String]) -> VarType {
        let mut flags = VarTypeFlags::empty();
        let mut filtered: Option<Vec<Ident>> = None;
        for (i, component) in components.iter().enumerate() {
            let flag = match component.as_str() {
                "static" | "global" => VarTypeFlags::STATIC,
                "const" => VarTypeFlags::CONST,
                "tmp" => VarTypeFlags::TMP,
                "final" => VarTypeFlags::FINAL,
                "private" => VarTypeFlags::PRIVATE,
                "protected" => VarTypeFlags::PROTECTED,
                _ => {
                    if let Some(path) = &mut filtered {
                        path.push(component.clone());
                    }
                    continue;
                }
            };
            flags |= flag;
            filtered.get_or_insert_with(|| components[..i].to_vec());
        }
        let type_path = filtered.as_deref().unwrap_or(components);
        VarType { flags, type_path: self.type_path(type_path), input_type: InputType::empty() }
    }

    fn parse_var_list(&mut self, allow_multiple: bool) -> Vec<VarStatement> {
        let (var_type, name) = self.parse_var_name();
        self.parse_var_list_tail(var_type, name, allow_multiple)
    }

    fn parse_var_list_tail(&mut self, mut var_type: VarType, mut name: String, allow_multiple: bool) -> Vec<VarStatement> {
        let mut result = Vec::with_capacity(1);
        loop {
            let suffix = self.parse_var_suffix();
            if suffix.list.iter().any(Option::is_none) && var_type.type_path.is_empty() {
                var_type.type_path = self.type_path(&["list".into()]);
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
            let name_id = self.names.intern(&name);
            if !allow_multiple || !self.consume_punct(Punctuation::Comma) {
                result.push(VarStatement { var_type, name: name_id, value });
                break;
            }
            result.push(VarStatement { var_type: var_type.clone(), name: name_id, value });
            let Some((next_name, _)) = self.take_ident() else {
                self.error("expected a variable name after `,`");
                break;
            };
            name = next_name;
        }
        result
    }

    fn parse_var_name(&mut self) -> (VarType, String) {
        let mut components = Vec::new();
        if let Some((name, _)) = self.take_ident() {
            components.push(name);
        }
        while self.consume_punct(Punctuation::Slash) {
            match self.take_ident() {
                Some((name, _)) => components.push(name),
                None if !components.is_empty() && self.at_punct(Punctuation::Assign) => break,
                None => { self.error("expected a name in variable type"); break; }
            }
        }
        if components.is_empty() {
            self.error("expected a variable name");
            return (VarType::default(), "<error>".into());
        }
        let name = components.pop().unwrap();
        (self.var_type_from_components(&components), name)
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
                let (mut var_type, name) = self.parse_var_name();
                let suffix = self.parse_var_suffix();
                if !suffix.list.is_empty() && var_type.type_path.is_empty() {
                    var_type.type_path = self.type_path(&["list".into()]);
                }
                let default = if self.consume_punct(Punctuation::Assign) {
                    Some(self.parse_expression_inner())
                } else if suffix.list.iter().any(Option::is_some) {
                    Some(list_suffix_expression(suffix))
                } else {
                    None
                };
                let input_type = if self.at_ident("as") { Some(self.parse_as_input_type()) } else { None };
                if let Some(input_type) = input_type {
                    var_type.input_type = input_type;
                }
                let in_list = if self.consume_punct(Punctuation::In) { Some(self.parse_expression_inner()) } else { None };
                parameters.push(Parameter { var_type, name, default, input_type, in_list: in_list.map(Box::new), location });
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

    fn finish_operator_name(&mut self, path: &mut DeclPath) {
        if path.segments.last().map(String::as_str) != Some("operator") {
            return;
        }
        if self.at_punct(Punctuation::LBracket) && self.next_at_punct(Punctuation::RBracket) {
            self.advance();
            self.advance();
            path.segments.last_mut().unwrap().push_str("[]");
            if self.consume_punct(Punctuation::Assign) {
                path.segments.last_mut().unwrap().push('=');
            }
            return;
        }
        if let Token::String(literal) = self.token().clone() {
            let text = match literal { StrLit::Cooked(text) | StrLit::Raw(text) => text };
            if text.is_empty() {
                self.advance();
                path.segments.last_mut().unwrap().push_str("\"\"");
            }
            return;
        }
        let symbol = match self.token() {
            Token::Punct(p) => operator_punctuation(*p),
            _ => None,
        };
        if let Some(symbol) = symbol {
            self.advance();
            path.segments.last_mut().unwrap().push_str(symbol);
        }
    }

    fn synchronize_declaration(&mut self) {
        while !matches!(self.token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)) {
            self.advance();
        }
    }
}

struct DeclPath {
    first: Option<PathOp>,
    segments: Vec<String>,
}

fn path_operator_prefix(segments: &[String]) -> bool {
    segments.last().map(String::as_str) == Some("operator")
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
