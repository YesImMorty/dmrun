//! Procedure-body statements and structured control flow.

use super::*;

impl Parser<'_> {
    fn stored_expression(&mut self) -> crate::body_store::BodyExpr {
        let expression = self.parse_expression_inner();
        self.body.store(&mut self.names, expression)
    }

    pub(super) fn parse_block(&mut self) -> Block {
        self.skip_block_mark();
        if !self.consume_punct(Punctuation::LBrace) {
            return self.parse_inline_block();
        }
        let inside_if_body = std::mem::replace(&mut self.inside_if_body, false);
        let mut statements = Vec::new();
        loop {
            self.skip_separators();
            if self.consume_punct(Punctuation::RBrace) {
                break;
            }
            if matches!(self.token(), Token::Eof) {
                self.error("unterminated statement block");
                break;
            }
            let before = self.pos;
            self.parse_statement_into(&mut statements);
            if self.pos == before {
                self.error("could not parse statement");
                self.advance();
            }
        }
        self.inside_if_body = inside_if_body;
        statements.into_boxed_slice()
    }

    /// A `.` or `:` between `if (x)` and its block means nothing.
    fn skip_block_mark(&mut self) {
        let mark = self.current();
        let next = self.next_token();
        let ends = matches!(next, Token::Eof | Token::Punct(Punctuation::LBrace | Punctuation::RBrace | Punctuation::Semicolon));
        let starts_statement = matches!(next, Token::Punct(Punctuation::Dot))
            || matches!(next, Token::Ident(name, _) if !matches!(name.as_str(), "var" | "if" | "for" | "while" | "do" | "switch" | "try"));
        let skip = match mark.token {
            Token::Punct(Punctuation::Dot) => ends || starts_statement,
            // A colon touching a name makes a path or a label
            Token::Punct(Punctuation::Colon | Punctuation::CloseColon) => ends || starts_statement
                && self.tokens.get(self.pos + 1).is_some_and(|t| t.location.column > mark.location.column + 1),
            _ => false,
        };
        if skip { self.advance(); }
    }

    pub(super) fn parse_inline_block(&mut self) -> Block {
        if self.expression_boundary() || matches!(self.token(), Token::Eof) {
            return Box::new([]);
        }
        let mut statements = Vec::with_capacity(1);
        self.parse_statement_into(&mut statements);
        statements.into_boxed_slice()
    }

    /// One `set` can hold several settings, and only the statements directly in a proc's body are read as settings.
    fn parse_statement_into(&mut self, statements: &mut Vec<Spanned<Statement>>) {
        if self.consume_ident("set") {
            self.parse_settings(statements);
        } else {
            statements.push(self.parse_statement());
        }
    }

    fn parse_settings(&mut self, statements: &mut Vec<Spanned<Statement>>) {
        if self.consume_punct(Punctuation::LBrace) {
            loop {
                self.skip_separators();
                if self.consume_punct(Punctuation::RBrace) { break; }
                if matches!(self.token(), Token::Eof) { self.error("unterminated `set` block"); break; }
                if !self.parse_setting(statements) { self.synchronize_declaration(); }
            }
            return;
        }
        self.skip_bare_keyword_line();
        while self.parse_setting(statements) && self.consume_punct(Punctuation::Comma) {}
    }

    fn parse_setting(&mut self, statements: &mut Vec<Spanned<Statement>>) -> bool {
        let location = self.location();
        let Some((name, _)) = self.take_ident() else { self.error("expected a setting name"); return false };
        let mode = if self.consume_punct(Punctuation::Assign) {
            SettingMode::Assign
        } else if self.consume_punct(Punctuation::In) {
            SettingMode::In
        } else {
            self.error("expected `=` or `in` after setting name");
            SettingMode::Assign
        };
        let value = self.parse_expression_inner();
        statements.push(Spanned { location, elem: Statement::Setting { name: self.names.intern(&name), mode, value } });
        true
    }

    /// `var` or `set` alone on its line takes the next statement of the block, and only that one.
    fn skip_bare_keyword_line(&mut self) {
        if !self.at_punct(Punctuation::Semicolon) { return; }
        let mut pos = self.pos;
        while self.tokens.get(pos).is_some_and(|t| t.token == Token::Punct(Punctuation::Semicolon)) {
            pos += 1;
            self.tokens.ensure(pos + 1);
        }
        let name = matches!(self.tokens.get(pos).map(|t| &t.token), Some(Token::Ident(name, _)) if name == "var" || !is_statement_keyword(name));
        let declares = self.tokens.get(pos + 1).is_some_and(|t| match &t.token {
            Token::Ident(name, _) => name == "as",
            token => matches!(token, Token::Punct(Punctuation::Assign | Punctuation::In | Punctuation::Slash | Punctuation::LBracket
                | Punctuation::LBrace | Punctuation::Comma | Punctuation::Semicolon | Punctuation::RBrace)),
        });
        if name && declares { self.pos = pos; }
    }

    fn parse_statement(&mut self) -> Spanned<Statement> {
        let location = self.location();
        // `.name` alone is a label too.
        if self.at_punct(Punctuation::Dot) && self.label_at(self.pos + 1) { self.advance(); }
        let statement = if self.at_ident("var") {
            self.advance();
            self.skip_bare_keyword_line();
            let mut vars = self.parse_local_vars(&[], true);
            if vars.len() == 1 {
                Statement::Var(Box::new(vars.pop().unwrap()))
            } else {
                Statement::Vars(vars.into_boxed_slice())
            }
        } else if self.consume_ident("if") {
            self.parse_if(location)
        } else if self.consume_ident("while") {
            let condition = self.parse_parenthesized_expression();
            let block = self.parse_block();
            Statement::While { condition: self.body.store(&mut self.names, condition), block }
        } else if self.consume_ident("do") {
            let block = self.parse_block();
            self.skip_separators();
            self.expect_ident("while");
            let condition_location = self.location();
            let condition = self.parse_parenthesized_expression();
            Statement::DoWhile { block, condition: Box::new(Spanned { location: condition_location, elem: self.body.store(&mut self.names, condition) }) }
        } else if self.consume_ident("for") {
            self.parse_for()
        } else if self.consume_ident("switch") {
            self.parse_switch(location)
        } else if self.consume_ident("try") {
            let try_block = self.parse_block();
            self.skip_separators();
            let mut catch_params = Vec::new();
            let catch_block = if self.consume_ident("catch") {
                if self.consume_punct(Punctuation::LParen) {
                    while !self.at_punct(Punctuation::RParen) && !matches!(self.token(), Token::Eof) {
                        self.consume_ident("var");
                        let mut path = Vec::new();
                        if let Some((name, _)) = self.take_ident() { path.push(name); }
                        while self.consume_punct(Punctuation::Slash) {
                            match self.take_ident() {
                                Some((name, _)) => path.push(name),
                                None => { self.error("expected a catch parameter path component"); break; }
                            }
                        }
                        if path.is_empty() { self.error("expected a catch variable"); break; }
                        catch_params.push(path.into_boxed_slice());
                        if !self.consume_punct(Punctuation::Comma) { break; }
                    }
                    self.expect_punct(Punctuation::RParen, "`)` after catch parameters");
                }
                self.parse_block()
            } else {
                Box::new([])
            };
            Statement::TryCatch { try_block, catch_params: catch_params.into_boxed_slice().into(), catch_block }
        } else if self.consume_ident("spawn") {
            let delay = if self.consume_punct(Punctuation::LParen) {
                let delay = if self.at_punct(Punctuation::RParen) { None } else { Some(self.parse_expression_inner()) };
                self.expect_punct(Punctuation::RParen, "`)` after spawn delay");
                delay
            } else {
                None
            };
            Statement::Spawn { delay: delay.map(|expr| self.body.store(&mut self.names, expr)), block: self.parse_block() }
        } else if self.consume_ident("return") {
            let value = if self.expression_boundary() { None } else { Some(self.parse_expression_inner()) };
            Statement::Return(value.map(|expr| self.body.store(&mut self.names, expr)))
        } else if self.consume_ident("throw") {
            Statement::Throw(self.stored_expression())
        } else if self.consume_ident("del") {
            let value = if self.consume_punct(Punctuation::LParen) {
                let value = if self.at_punct(Punctuation::RParen) { null_expression() } else { self.parse_expression_inner() };
                self.expect_punct(Punctuation::RParen, "`)` after del");
                value
            } else if self.expression_boundary() {
                null_expression()
            } else {
                self.parse_expression_inner()
            };
            Statement::Del(self.body.store(&mut self.names, value))
        } else if self.consume_ident("CRASH") {
            let value = if self.consume_punct(Punctuation::LParen) {
                let value = if self.at_punct(Punctuation::RParen) { None } else { Some(self.parse_expression_inner()) };
                self.expect_punct(Punctuation::RParen, "`)` after CRASH");
                value
            } else if self.expression_boundary() {
                None
            } else {
                Some(self.parse_expression_inner())
            };
            Statement::Crash(value.map(|expr| self.body.store(&mut self.names, expr)))
        } else if self.consume_ident("goto") {
            let name = self.take_label_target(location).unwrap_or_else(|| { self.error("expected a label after goto"); "<error>".into() });
            Statement::Goto(name)
        } else if self.consume_ident("continue") {
            Statement::Continue(self.take_label_target(location))
        } else if self.consume_ident("break") {
            Statement::Break(self.take_label_target(location))
        } else if self.label_at(self.pos) {
            if self.colon_at(self.pos) { self.advance(); }
            let name = self.take_shared_ident().unwrap();
            if self.colon_at(self.pos) { self.advance(); }
            self.labels.push(name.clone());
            let name = name.into();
            let block = if self.at_punct(Punctuation::LBrace) { self.parse_block() } else if self.expression_boundary() { Box::new([]) } else { self.parse_inline_block() };
            Statement::Label { name, block }
        } else if self.at_ident("else") {
            self.error("`else` without a preceding `if`");
            self.advance();
            Statement::Label { name: "else".into(), block: self.parse_block() }
        } else if self.at_punct(Punctuation::RBrace) {
            self.error("unexpected `}`");
            self.advance();
            Statement::Expr(self.body.store(&mut self.names, null_expression()))
        } else {
            Statement::Expr(self.stored_expression())
        };
        Spanned { location, elem: statement }
    }

    fn parse_if(&mut self, if_location: Location) -> Statement {
        let condition_location = self.location();
        let condition = self.parse_parenthesized_expression();
        let nested = self.inside_if_body;
        let block = self.parse_if_body();
        let mut arms = vec![(Spanned { location: condition_location, elem: self.body.store(&mut self.names, condition) }, block)];
        let mut else_arm = None;
        loop {
            self.skip_separators();
            // An `else` on a later source line belongs to the outermost open `if`.
            if !self.at_ident("else") || nested && self.location().line != if_location.line {
                break;
            }
            self.advance();
            if self.consume_ident("if") {
                let location = self.location();
                let condition = self.parse_parenthesized_expression();
                let block = self.parse_if_body();
                arms.push((Spanned { location, elem: self.body.store(&mut self.names, condition) }, block));
            } else {
                else_arm = Some(self.parse_block());
                break;
            }
        }
        Statement::If { arms: arms.into_boxed_slice(), else_arm }
    }

    fn parse_if_body(&mut self) -> Block {
        let nested = std::mem::replace(&mut self.inside_if_body, true);
        let block = self.parse_block();
        self.inside_if_body = nested;
        block
    }

    fn parse_for(&mut self) -> Statement {
        let c_syntax = self.for_syntax() == SyntaxMode::C;
        self.expect_punct(Punctuation::LParen, "`(` after for");
        if self.consume_punct(Punctuation::RParen) {
            return Statement::ForInfinite { block: self.parse_block() };
        }

        let saved = self.pos;
        if !self.for_slot_end(c_syntax) && matches!(self.token(), Token::Ident(_, _)) {
            let (var_type, name) = self.parse_loop_variable();
            if self.consume_punct(Punctuation::RParen) {
                return Statement::ForList(Box::new(ForListStatement {
                    var_type,
                    name: self.names.intern(&name),
                    input_type: None,
                    in_list: None,
                    block: self.parse_block(),
                }));
            }
            if self.consume_punct(Punctuation::Assign) {
                let assigned = self.parse_expression_inner();
                if let Expression::BinaryOp { op: BinaryOp::To, lhs: start, rhs: end } = assigned {
                    let step = if self.consume_ident("step") { Some(self.parse_expression_inner()) } else { None };
                    self.expect_punct(Punctuation::RParen, "`)` after for range");
                    return Statement::ForRange(Box::new(ForRangeStatement {
                        var_type,
                        name: self.names.intern(&name),
                        start: self.body.store(&mut self.names, *start),
                        end: self.body.store(&mut self.names, *end),
                        step: step.map(|expr| self.body.store(&mut self.names, expr)),
                        block: self.parse_block(),
                    }));
                }
            } else if self.at_punct(Punctuation::In) || self.at_ident("as") {
                let input_type = if self.at_ident("as") { Some(self.parse_as_input_type()) } else { None };
                if !self.at_punct(Punctuation::RParen) {
                    self.expect_punct(Punctuation::In, "`in` in for loop");
                }
                if self.consume_punct(Punctuation::RParen) {
                    return Statement::ForList(Box::new(ForListStatement {
                        var_type,
                        name: self.names.intern(&name),
                        input_type,
                        in_list: None,
                        block: self.parse_block(),
                    }));
                }
                let value = self.parse_expression_inner();
                if let Expression::BinaryOp { op: BinaryOp::To, lhs: start, rhs: end } = value {
                    let step = if self.consume_ident("step") { Some(self.parse_expression_inner()) } else { None };
                    self.expect_punct(Punctuation::RParen, "`)` after for range");
                    return Statement::ForRange(Box::new(ForRangeStatement {
                        var_type,
                        name: self.names.intern(&name),
                        start: self.body.store(&mut self.names, *start),
                        end: self.body.store(&mut self.names, *end),
                        step: step.map(|expr| self.body.store(&mut self.names, expr)),
                        block: self.parse_block(),
                    }));
                }
                self.expect_punct(Punctuation::RParen, "`)` after for loop");
                return Statement::ForList(Box::new(ForListStatement {
                    var_type,
                    name: self.names.intern(&name),
                    input_type,
                    in_list: Some(value),
                    block: self.parse_block(),
                }));
            } else if self.consume_punct(Punctuation::Comma) {
                if let Some((value, _)) = self.take_ident() {
                    if self.consume_punct(Punctuation::In) {
                        let in_list = if self.at_punct(Punctuation::RParen) { None } else { Some(self.parse_expression_inner()) };
                        self.expect_punct(Punctuation::RParen, "`)` after key/value loop");
                        return Statement::ForKeyValue(Box::new(ForKeyValueStatement {
                            var_type,
                            key: self.names.intern(&name),
                            value: value.into(),
                            in_list,
                            block: self.parse_block(),
                        }));
                    }
                }
            }
        }

        // Not a range/list loop: rewind and parse the three-slot form.
        self.pos = saved;
        let init = if self.for_slot_end(c_syntax) {
            None
        } else if self.consume_ident("var") {
            let mut vars = self.parse_var_list(c_syntax);
            if vars.is_empty() {
                None
            } else if vars.len() == 1 {
                Some(Box::new(Statement::Var(Box::new(vars.pop().unwrap()))))
            } else {
                Some(Box::new(Statement::Vars(vars.into_boxed_slice())))
            }
        } else if self.at_punct(Punctuation::LBrace) {
            self.parse_for_slot_block()
        } else if c_syntax {
            let expr = self.parse_comma_expression();
            Some(Box::new(Statement::Expr(self.body.store(&mut self.names, expr))))
        } else {
            Some(Box::new(Statement::Expr(self.stored_expression())))
        };
        if !self.at_punct(Punctuation::RParen) {
            self.consume_for_separator(c_syntax);
        }
        let test = if self.for_slot_end(c_syntax) {
            None
        } else if c_syntax {
            Some(Box::new(self.parse_comma_expression()))
        } else {
            Some(Box::new(self.parse_expression_inner()))
        };
        if !self.at_punct(Punctuation::RParen) {
            self.consume_for_separator(c_syntax);
        }
        let inc = if self.at_punct(Punctuation::RParen) {
            None
        } else if self.at_punct(Punctuation::LBrace) {
            self.parse_for_slot_block()
        } else if c_syntax {
            let expr = self.parse_comma_expression();
            Some(Box::new(Statement::Expr(self.body.store(&mut self.names, expr))))
        } else {
            Some(Box::new(Statement::Expr(self.stored_expression())))
        };
        self.expect_punct(Punctuation::RParen, "`)` after for loop");
        let block = self.parse_block();
        if init.is_none() && test.is_none() && inc.is_none() {
            Statement::ForInfinite { block }
        } else {
            Statement::ForLoop { init, test, inc, block }
        }
    }

    /// `for (i = 0, i < 4, { i++; j += 3 })`: DreamMaker takes only plain expressions there.
    fn parse_for_slot_block(&mut self) -> Option<Box<Statement>> {
        self.advance();
        let mut slot = None;
        loop {
            self.skip_separators();
            if self.at_punct(Punctuation::RBrace) || matches!(self.token(), Token::Eof) { break; }
            if matches!(self.token(), Token::Ident(name, _) if matches!(name.as_str(), "var" | "if" | "for" | "while" | "do" | "switch" | "spawn" | "return" | "break" | "continue" | "goto")) {
                self.error("expected an expression in a for-loop block");
                break;
            }
            let location = self.location();
            let next = self.parse_expression_inner();
            slot = Some(match slot {
                Some(previous) => sequence_expression(previous, next, location),
                None => next,
            });
            // Line breaks inside the parentheses do not become separators
            if !self.at_punct(Punctuation::Semicolon) && self.location().line == location.line { break; }
        }
        self.expect_punct(Punctuation::RBrace, "`}` after for-loop block");
        slot.map(|expr| Box::new(Statement::Expr(self.body.store(&mut self.names, expr))))
    }

    fn parse_comma_expression(&mut self) -> Expression {
        let mut expr = self.parse_expression_inner();
        while self.consume_punct(Punctuation::Comma) {
            let location = self.location();
            let next = self.parse_expression_inner();
            expr = sequence_expression(expr, next, location);
        }
        expr
    }

    fn parse_local_vars(&mut self, prefix: &[Ident2], allow_multiple: bool) -> Vec<VarStatement> {
        let mut components = prefix.to_vec();
        self.parse_var_components(&mut components);
        let after_slash = self.pos > 0 && self.tokens.get(self.pos - 1).is_some_and(|t| t.token == Token::Punct(Punctuation::Slash));
        if !self.consume_punct(Punctuation::LBrace) {
            if components.len() == prefix.len() {
                self.error("expected a variable name");
                return Vec::new();
            }
            let name = components.pop().unwrap();
            let var_type = self.var_type_from_components(&components);
            return self.parse_var_list_tail(var_type, name, allow_multiple);
        }
        let mut vars = Vec::new();
        loop {
            self.skip_separators();
            if self.consume_punct(Punctuation::RBrace) {
                break;
            }
            if matches!(self.token(), Token::Eof) {
                self.error("unterminated variable declaration block");
                break;
            }
            let before = self.pos;
            vars.extend(self.parse_local_vars(&components, allow_multiple && !after_slash));
            if self.pos == before {
                self.advance();
            }
        }
        if vars.is_empty() {
            self.error("expected a variable name");
        }
        vars
    }

    fn parse_loop_variable(&mut self) -> (Option<VarType>, String) {
        let declared = self.consume_ident("var");
        let (mut var_type, name) = self.parse_var_name();
        let suffix = self.parse_var_suffix();
        if !suffix.list.is_empty() && var_type.type_path.is_empty() {
            var_type.type_path = self.list_type_path.clone();
        }
        let name: String = name.into();
        if declared || !var_type.type_path.is_empty() || !var_type.flags.is_empty() {
            (Some(var_type), name)
        } else {
            (None, name)
        }
    }

    fn for_slot_end(&self, c_syntax: bool) -> bool {
        if c_syntax {
            matches!(self.token(), Token::Punct(Punctuation::Semicolon | Punctuation::RParen))
        } else {
            matches!(self.token(), Token::Punct(Punctuation::Comma | Punctuation::Semicolon | Punctuation::RParen))
        }
    }

    fn consume_for_separator(&mut self, c_syntax: bool) {
        if c_syntax {
            if !self.consume_punct(Punctuation::Semicolon) {
                self.error("expected `;` between C-style for-loop slots");
            }
        } else if !self.consume_punct(Punctuation::Comma) && !self.consume_punct(Punctuation::Semicolon) {
            self.error("expected `,` or `;` between for-loop slots");
        }
    }

    fn take_label_target(&mut self, location: Location) -> Option<Ident> {
        self.tokens.ensure(self.pos + 2);
        let parenthesized = self.at_punct(Punctuation::LParen)
            && matches!(self.next_token(), Token::Ident(_, _))
            && self.tokens.get(self.pos + 2).is_some_and(|t| t.token == Token::Punct(Punctuation::RParen));
        if parenthesized { self.advance(); }
        let name = self.take_shared_ident()?;
        if parenthesized {
            self.advance();
        } else if self.colon_at(self.pos) && matches!(self.next_token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)) {
            self.advance();
        }
        self.label_uses.push((name.clone(), location));
        Some(name.into())
    }

    /// A lone name is a label even without its colon, and even if a variable has that name.
    /// The colon can also touch the front of the name.
    fn label_at(&mut self, start: usize) -> bool {
        self.tokens.ensure(start + 3);
        let mut pos = start;
        if self.colon_at(pos) {
            let touching = self.tokens.get(pos).zip(self.tokens.get(pos + 1))
                .is_some_and(|(colon, name)| name.location.line == colon.location.line && name.location.column <= colon.location.column + 1);
            if !touching { return false; }
            pos += 1;
        }
        let Some(Token::Ident(name, _)) = self.tokens.get(pos).map(|t| &t.token) else { return false };
        if matches!(name.as_str(), "else" | "catch") || pos > start && is_statement_keyword(name) {
            return false;
        }
        let end = pos + 1 + usize::from(self.colon_at(pos + 1));
        self.tokens.get(end).is_some_and(|t| matches!(t.token,
            Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::LBrace | Punctuation::RBrace)))
    }

    fn colon_at(&self, pos: usize) -> bool {
        self.tokens.get(pos).is_some_and(|t| matches!(t.token, Token::Punct(Punctuation::Colon | Punctuation::CloseColon)))
    }

    fn parse_switch(&mut self, switch_location: Location) -> Statement {
        if self.switch_syntax() == SyntaxMode::C {
            return self.parse_c_switch(switch_location);
        }
        let input = Box::new(self.parse_parenthesized_expression());
        self.skip_block_mark();
        if !self.at_punct(Punctuation::LBrace) {
            return self.parse_inline_switch(input, switch_location);
        }
        self.advance();
        let nested = std::mem::replace(&mut self.inside_if_body, false);
        let mut cases = Vec::new();
        let mut default = None;
        loop {
            self.skip_separators();
            if self.consume_punct(Punctuation::RBrace) { break; }
            if matches!(self.token(), Token::Eof) { self.error("unterminated switch"); break; }
            if self.consume_ident("if") {
                cases.push(self.parse_switch_case());
            } else if self.at_ident("else") {
                if default.is_some() { self.error("duplicate `else` in switch"); }
                self.advance();
                default = Some(self.parse_block());
            } else {
                self.error("expected `if` or `else` in switch");
                self.advance();
            }
        }
        self.inside_if_body = nested;
        Statement::Switch { input, cases: cases.into_boxed_slice(), default }
    }

    /// Without a block the body is a single `if`, plus an `else` that binds as for any `if`.
    fn parse_inline_switch(&mut self, input: Box<Expression>, switch_location: Location) -> Statement {
        let mut cases = Vec::new();
        if self.consume_ident("if") {
            cases.push(self.parse_switch_case());
            self.skip_separators();
        } else if !self.at_ident("else") && !self.expression_boundary() {
            self.error("expected `{`, `if` or `else` after switch input");
        }
        let default = if self.at_ident("else") && !(self.inside_if_body && self.location().line != switch_location.line) {
            self.advance();
            Some(self.parse_block())
        } else {
            None
        };
        Statement::Switch { input, cases: cases.into_boxed_slice(), default }
    }

    fn parse_switch_case(&mut self) -> (Spanned<Box<[Case]>>, Block) {
        let location = self.location();
        self.expect_punct(Punctuation::LParen, "`(` after switch if");
        let mut values = Vec::new();
        while !self.at_punct(Punctuation::RParen) && !matches!(self.token(), Token::Eof) {
            let expression = self.parse_expression_inner();
            match expression {
                Expression::BinaryOp { op: BinaryOp::To, lhs, rhs } => values.push(Case::Range(self.body.store(&mut self.names, *lhs), self.body.store(&mut self.names, *rhs))),
                other => values.push(Case::Exact(self.body.store(&mut self.names, other))),
            }
            if !self.consume_punct(Punctuation::Comma) { break; }
        }
        self.expect_punct(Punctuation::RParen, "`)` after switch case");
        let block = self.parse_if_body();
        (Spanned { location, elem: values.into_boxed_slice() }, block)
    }

    fn parse_c_switch(&mut self, switch_location: Location) -> Statement {
        let nested = std::mem::replace(&mut self.inside_if_body, false);
        let input = Box::new(self.parse_parenthesized_expression());
        self.expect_punct(Punctuation::LBrace, "`{` after switch input");
        let mut arms: Vec<(Location, Option<Box<[Case]>>, Vec<Spanned<Statement>>)> = Vec::new();
        loop {
            self.skip_separators();
            if self.consume_punct(Punctuation::RBrace) { break; }
            if matches!(self.token(), Token::Eof) { self.error("unterminated switch"); break; }
            let arm_location = self.location();
            let arm_cases = if self.consume_ident("case") {
                let mut values = Vec::new();
                loop {
                    self.ternary_depth += 1;
                    self.ternary_bases.push(self.paren_depth);
                    let expression = self.parse_expression_inner();
                    self.ternary_bases.pop();
                    self.ternary_depth -= 1;
                    match expression {
                        Expression::BinaryOp { op: BinaryOp::To, lhs, rhs } => values.push(Case::Range(
                            self.body.store(&mut self.names, *lhs),
                            self.body.store(&mut self.names, *rhs),
                        )),
                        other => values.push(Case::Exact(self.body.store(&mut self.names, other))),
                    }
                    if !self.consume_punct(Punctuation::Comma) { break; }
                }
                if !self.consume_punct(Punctuation::Colon) && !self.consume_punct(Punctuation::CloseColon) {
                    self.error("expected `:` after switch case");
                }
                Some(values.into_boxed_slice())
            } else if self.consume_ident("default") {
                if !self.consume_punct(Punctuation::Colon) && !self.consume_punct(Punctuation::CloseColon) {
                    self.error("expected `:` after default");
                }
                None
            } else {
                self.error("expected `case` or `default` in C-style switch");
                self.advance();
                continue;
            };

            let mut stmts = Vec::new();
            loop {
                self.skip_separators();
                if self.at_punct(Punctuation::RBrace)
                    || matches!(self.token(), Token::Eof)
                    || self.at_ident("case")
                    || self.at_ident("default")
                {
                    break;
                }
                if self.at_punct(Punctuation::LBrace) {
                    stmts.extend(self.parse_block().into_vec());
                } else {
                    let before = self.pos;
                    self.parse_statement_into(&mut stmts);
                    if self.pos == before {
                        self.error("could not parse statement in switch case");
                        self.advance();
                    }
                }
            }
            arms.push((arm_location, arm_cases, stmts));
        }
        self.inside_if_body = nested;

        // Desugar into a labeled block containing a DM dispatch `Statement::Switch`
        // that jumps via `goto` into sequential labeled arms (preserving fallthrough,
        // `break` exiting this switch, and `continue` targeting enclosing loops).
        self.c_switch_counter += 1;
        let switch_label = format!("__cswitch_{}", self.c_switch_counter);
        let mut dispatch_cases = Vec::with_capacity(arms.len());
        let mut dispatch_default = None;
        let mut outer_stmts = Vec::with_capacity(arms.len() * 2 + 1);
        let mut arm_sections = Vec::with_capacity(arms.len());

        for (index, (arm_loc, arm_cases, mut stmts)) in arms.into_iter().enumerate() {
            rewrite_c_switch_breaks(&mut stmts, &switch_label);
            let arm_label = format!("{switch_label}_arm_{index}");
            let jump: Block = Box::new([Spanned { location: arm_loc, elem: Statement::Goto(arm_label.clone()) }]);
            match arm_cases {
                Some(cases) => dispatch_cases.push((Spanned { location: arm_loc, elem: cases }, jump)),
                None => dispatch_default = Some(jump),
            }
            arm_sections.push((arm_loc, arm_label, stmts));
        }

        if dispatch_default.is_none() {
            dispatch_default = Some(Box::new([Spanned {
                location: switch_location,
                elem: Statement::Break(Some(switch_label.clone())),
            }]));
        }

        outer_stmts.push(Spanned {
            location: switch_location,
            elem: Statement::Switch {
                input,
                cases: dispatch_cases.into_boxed_slice(),
                default: dispatch_default,
            },
        });
        for (arm_loc, arm_label, stmts) in arm_sections {
            outer_stmts.push(Spanned {
                location: arm_loc,
                elem: Statement::Label { name: arm_label, block: Box::new([]) },
            });
            outer_stmts.extend(stmts);
        }

        Statement::Label {
            name: switch_label,
            block: outer_stmts.into_boxed_slice(),
        }
    }

    fn parse_parenthesized_expression(&mut self) -> Expression {
        self.expect_punct(Punctuation::LParen, "`(`");
        self.paren_depth += 1;
        let expression = if self.at_punct(Punctuation::RParen) { self.error("expected a condition"); null_expression() } else { self.parse_expression_inner() };
        self.paren_depth -= 1;
        self.expect_punct(Punctuation::RParen, "`)` after condition");
        expression
    }
}

fn is_statement_keyword(name: &str) -> bool {
    matches!(name, "var" | "if" | "else" | "for" | "while" | "do" | "switch" | "try" | "catch" | "throw" | "spawn" | "set"
        | "return" | "del" | "goto" | "break" | "continue")
}

fn rewrite_c_switch_breaks(stmts: &mut [Spanned<Statement>], switch_label: &str) {
    for stmt in stmts.iter_mut() {
        match &mut stmt.elem {
            Statement::Break(target @ None) => {
                *target = Some(switch_label.to_owned());
            }
            Statement::If { arms, else_arm } => {
                for (_, block) in arms.iter_mut() {
                    rewrite_c_switch_breaks(block, switch_label);
                }
                if let Some(block) = else_arm {
                    rewrite_c_switch_breaks(block, switch_label);
                }
            }
            Statement::Switch { cases, default, .. } => {
                for (_, block) in cases.iter_mut() {
                    rewrite_c_switch_breaks(block, switch_label);
                }
                if let Some(block) = default {
                    rewrite_c_switch_breaks(block, switch_label);
                }
            }
            Statement::TryCatch { try_block, catch_block, .. } => {
                rewrite_c_switch_breaks(try_block, switch_label);
                rewrite_c_switch_breaks(catch_block, switch_label);
            }
            Statement::Label { name, block } if !name.starts_with("__cswitch_") => {
                rewrite_c_switch_breaks(block, switch_label);
            }
            _ => {}
        }
    }
}

/// Desugar `e1, e2` as `((e1) && 0) || (e2)`: evaluates `e1` then `e2`
/// in order with zero allocation and returns `e2`.
fn sequence_expression(first: Expression, second: Expression, location: Location) -> Expression {
    let lhs_false = Expression::BinaryOp {
        op: BinaryOp::And,
        lhs: Box::new(first),
        rhs: Box::new(base_expression(location, Term::Int(0))),
    };
    Expression::BinaryOp { op: BinaryOp::Or, lhs: Box::new(lhs_false), rhs: Box::new(second) }
}
