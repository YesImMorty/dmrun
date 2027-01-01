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

    /// A `.` or `:` between a header (`if (x)`, `else`, `for`, `while`, `do`, `switch`, `try`,
    /// `catch`, `spawn`) and its block means nothing, unless it begins a relative path,
    /// `. to`/`. as` expression, `:label`, or disallowed touching/keyword combination.
    #[inline]
    fn skip_block_mark(&mut self) -> bool {
        let Token::Punct(mark @ (
            Punctuation::Dot
            | Punctuation::TightDot
            | Punctuation::Colon
            | Punctuation::LeadingColon
            | Punctuation::CloseColon
        )) = *self.token() else {
            return false;
        };
        self.skip_block_mark_slow(mark)
    }

    #[cold]
    fn skip_block_mark_slow(&mut self, mark: Punctuation) -> bool {
        self.tokens.ensure(self.pos + 3);
        let next = self.next_token().clone();
        let after_next_ends = matches!(
            self.tokens.get(self.pos + 2).map(|t| &t.token),
            None | Some(Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace))
        );
        let ends = matches!(next, Token::Eof | Token::Punct(Punctuation::LBrace | Punctuation::RBrace | Punctuation::Semicolon));
        let skip = match mark {
            Punctuation::Dot => {
                ends || matches!(next, Token::Punct(Punctuation::Dot | Punctuation::TightDot | Punctuation::Super))
                    || match &next {
                        Token::Ident(name, _) => {
                            !matches!(name.as_str(),
                                "to" | "as" | "var" | "if" | "for" | "while" | "do"
                                | "switch" | "try" | "spawn" | "throw" | "else" | "catch" | "set")
                                && !self.is_label_start_at(self.pos + 1)
                                && !self.at_bare_sleep_at(self.pos + 1)
                        }
                        _ => false,
                    }
            }
            // A dot touching a name starts a relative path (e.g. `if(1) .mob/frozen::shared = 5`
            // or `if(1) .g()`), except before non-block statement keywords that BYOND allows.
            Punctuation::TightDot => {
                ends || matches!(next, Token::Punct(Punctuation::Dot | Punctuation::TightDot | Punctuation::Super))
                    || self.at_bare_sleep_at(self.pos + 1)
                    || match &next {
                        Token::Ident(name, _) if matches!(name.as_str(), "return" | "break" | "continue" | "goto") => true,
                        Token::Ident(name, _) if matches!(name.as_str(), "var" | "set") => !after_next_ends,
                        _ => false,
                    }
            }
            Punctuation::Colon => {
                ends || matches!(next, Token::Punct(Punctuation::Dot | Punctuation::TightDot | Punctuation::Super))
                    || match &next {
                        Token::Ident(name, _) => {
                            !matches!(name.as_str(),
                                "var" | "if" | "for" | "while" | "do" | "switch" | "try"
                                | "spawn" | "throw" | "else" | "catch" | "set")
                                && !self.is_label_start_at(self.pos + 1)
                                && !self.at_bare_sleep_at(self.pos + 1)
                        }
                        _ => false,
                    }
            }
            // A colon touching a name makes a path or a label, except before non-block statement keywords.
            Punctuation::LeadingColon | Punctuation::CloseColon => {
                ends || self.at_bare_sleep_at(self.pos + 1)
                    || matches!(&next, Token::Ident(name, _) if is_leading_colon_statement_keyword(name) && name != "else")
            }
            _ => false,
        };
        if skip { self.advance(); }
        skip
    }

    pub(super) fn parse_inline_block(&mut self) -> Block {
        if self.expression_boundary() || matches!(self.token(), Token::Eof) {
            return Box::new([]);
        }
        let mut statements = Vec::with_capacity(1);
        self.parse_statement_into(&mut statements);
        statements.into_boxed_slice()
    }

    /// One `set` can hold several settings. Flattening them directly into `statements`
    /// feeds DMRun's top-level `Statement::Setting` metadata scan.
    fn parse_statement_into(&mut self, statements: &mut Vec<Spanned<Statement>>) {
        let location = self.location();
        // `.name` alone is a label too (only when `.` touches the label name).
        if self.at_punct(Punctuation::TightDot) && self.is_label_start_at(self.pos + 1) {
            self.advance();
        }
        // Handle standalone `.` / `:` marks, blocks, and leading-colon/dot statement keywords.
        if is_colon(self.token()) {
            self.tokens.ensure(self.pos + 3);
            let tight = is_tight_colon(self.token());
            let next = self.next_token().clone();
            match &next {
                Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace) => {
                    self.advance();
                    statements.push(Spanned { location, elem: Statement::Block(Box::new([])) });
                    return;
                }
                Token::Punct(Punctuation::LBrace) => {
                    self.advance();
                    statements.push(Spanned { location, elem: Statement::Block(self.parse_block()) });
                    return;
                }
                Token::Punct(Punctuation::Dot | Punctuation::TightDot | Punctuation::Super) if !tight => {
                    self.advance();
                    self.parse_statement_into(statements);
                    return;
                }
                Token::Ident(name, _) if tight && (is_leading_colon_statement_keyword(name) || self.at_bare_sleep_at(self.pos + 1)) => {
                    self.advance();
                    self.parse_statement_into(statements);
                    return;
                }
                Token::Ident(name, _) if tight && is_rejected_leading_colon_keyword(name) => {
                    self.error(format!("unexpected `:` before `{name}`"));
                    self.advance();
                    if name == "catch" {
                        statements.push(Spanned { location, elem: Statement::Block(Box::new([])) });
                        return;
                    }
                    self.parse_statement_into(statements);
                    return;
                }
                Token::Ident(name, _) if !tight => {
                    if matches!(name.as_str(),
                        "var" | "if" | "for" | "while" | "do" | "switch" | "try"
                        | "spawn" | "throw" | "else" | "catch" | "set")
                    {
                        self.error(format!("unexpected `:` before `{name}`"));
                        self.advance();
                        if name == "catch" || name == "else" {
                            statements.push(Spanned { location, elem: Statement::Block(Box::new([])) });
                            return;
                        }
                        self.parse_statement_into(statements);
                        return;
                    }
                    if self.at_bare_sleep_at(self.pos + 1) {
                        self.error("unexpected `:` before `sleep`");
                        self.advance();
                        self.parse_statement_into(statements);
                        return;
                    }
                    if self.is_label_start_at(self.pos + 1) {
                        self.error(format!("unexpected `:` before label `{name}`"));
                        self.advance();
                        self.advance();
                        if is_colon(self.token()) {
                            self.advance();
                        }
                        if self.at_punct(Punctuation::LBrace) {
                            let _ = self.parse_block();
                        }
                        statements.push(Spanned { location, elem: Statement::Block(Box::new([])) });
                        return;
                    }
                    self.advance();
                    self.parse_statement_into(statements);
                    return;
                }
                _ => {}
            }
        } else if is_dot(self.token()) {
            self.tokens.ensure(self.pos + 3);
            let tight = is_tight_dot(self.token());
            let next = self.next_token().clone();
            let after_next = self.tokens.get(self.pos + 2).map(|t| t.token.clone());
            match &next {
                Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace) => {
                    self.advance();
                    statements.push(Spanned { location, elem: Statement::Block(Box::new([])) });
                    return;
                }
                Token::Punct(Punctuation::LBrace) => {
                    self.advance();
                    statements.push(Spanned { location, elem: Statement::Block(self.parse_block()) });
                    return;
                }
                Token::Punct(Punctuation::Dot | Punctuation::TightDot | Punctuation::Super) => {
                    self.advance();
                    self.parse_statement_into(statements);
                    return;
                }
                tok if !tight && is_colon(tok) => {
                    self.error("unexpected `.` before `:`");
                    self.advance();
                    self.parse_statement_into(statements);
                    return;
                }
                Token::Ident(name, _) if !tight => {
                    if matches!(name.as_str(), "to" | "as") {
                        // Fall through to expression parser (`. to 5`, `. as num`).
                    } else if matches!(name.as_str(),
                        "var" | "if" | "for" | "while" | "do" | "switch" | "try"
                        | "spawn" | "throw" | "else" | "catch" | "set")
                    {
                        self.error(format!("unexpected `.` before `{name}`"));
                        self.advance();
                        if name == "catch" || name == "else" {
                            statements.push(Spanned { location, elem: Statement::Block(Box::new([])) });
                            return;
                        }
                        self.parse_statement_into(statements);
                        return;
                    } else if self.at_bare_sleep_at(self.pos + 1) {
                        self.error("unexpected `.` before `sleep`");
                        self.advance();
                        self.parse_statement_into(statements);
                        return;
                    } else if self.is_label_start_at(self.pos + 1) {
                        self.error(format!("unexpected `.` before label `{name}`"));
                        self.advance();
                        self.advance();
                        if is_colon(self.token()) {
                            self.advance();
                        }
                        if self.at_punct(Punctuation::LBrace) {
                            let _ = self.parse_block();
                        }
                        statements.push(Spanned { location, elem: Statement::Block(Box::new([])) });
                        return;
                    } else {
                        self.advance();
                        self.parse_statement_into(statements);
                        return;
                    }
                }
                Token::Ident(name, _) if tight => {
                    if matches!(name.as_str(), "return" | "break" | "continue" | "goto") || self.at_bare_sleep_at(self.pos + 1) {
                        self.advance();
                        self.parse_statement_into(statements);
                        return;
                    } else if matches!(name.as_str(), "var" | "set") {
                        if !matches!(after_next, None | Some(Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace))) {
                            self.advance();
                            self.parse_statement_into(statements);
                            return;
                        }
                        self.error(format!("unexpected `.` before `{name}`"));
                        self.advance();
                        self.advance();
                        statements.push(Spanned { location, elem: Statement::Block(Box::new([])) });
                        return;
                    } else if matches!(name.as_str(), "catch" | "else") {
                        self.error(format!("unexpected `.` before `{name}`"));
                        self.advance();
                        statements.push(Spanned { location, elem: Statement::Block(Box::new([])) });
                        return;
                    }
                    // Otherwise fall through to expression parser (e.g. `.mob/frozen::shared = 5`, `.g()`, `.proc/foo`).
                }
                _ => {}
            }
        }
        if self.consume_ident("set") {
            self.parse_settings(statements);
            return;
        }
        let statement = self.parse_statement_body(location);
        statements.push(Spanned { location, elem: statement });
    }

    fn parse_settings(&mut self, statements: &mut Vec<Spanned<Statement>>) {
        // Optional `/` after `set` (`set/name = "a"`, `set/{ ... }`, `set/\n...`).
        self.consume_punct(Punctuation::Slash);
        if self.consume_punct(Punctuation::LBrace) {
            self.parse_setting_block(statements);
            return;
        }
        if self.at_punct(Punctuation::Semicolon) {
            let mut pos = self.pos;
            while self.tokens.get(pos).is_some_and(|t| t.token == Token::Punct(Punctuation::Semicolon)) {
                pos += 1;
                self.tokens.ensure(pos + 2);
            }
            match self.tokens.get(pos).map(|t| &t.token) {
                Some(Token::Eof | Token::Punct(Punctuation::RBrace)) | None => {
                    self.tokens.ensure(pos + 2);
                    self.pos = pos;
                    return;
                }
                Some(Token::Ident(name, _)) if name == "else" => {
                    self.tokens.ensure(pos + 2);
                    self.pos = pos;
                    return;
                }
                Some(Token::Punct(Punctuation::LBrace)) => {
                    self.tokens.ensure(pos + 3);
                    self.pos = pos + 1;
                    self.parse_setting_block(statements);
                    return;
                }
                Some(Token::Ident(name, _)) if !is_statement_keyword(name) && self.is_setting_after_ident(pos) => {
                    self.tokens.ensure(pos + 2);
                    self.pos = pos;
                }
                _ => {
                    self.error("expected a setting name");
                    return;
                }
            }
        } else if matches!(self.token(), Token::Eof | Token::Punct(Punctuation::RBrace)) || self.at_ident("else") {
            return;
        }

        loop {
            if !self.parse_setting(statements) {
                break;
            }
            if !self.consume_punct(Punctuation::Comma) {
                break;
            }
            let mut pos = self.pos;
            while self.tokens.get(pos).is_some_and(|t| t.token == Token::Punct(Punctuation::Semicolon)) {
                pos += 1;
                self.tokens.ensure(pos + 2);
            }
            match self.tokens.get(pos).map(|t| &t.token) {
                Some(Token::Eof | Token::Punct(Punctuation::RBrace)) | None => {
                    self.tokens.ensure(pos + 2);
                    self.pos = pos;
                    break;
                }
                Some(Token::Ident(name, _)) if !is_statement_keyword(name) && self.is_setting_after_ident(pos) => {
                    self.tokens.ensure(pos + 2);
                    self.pos = pos;
                }
                _ => {
                    self.tokens.ensure(pos + 2);
                    self.pos = pos;
                    self.error("expected a setting name");
                    break;
                }
            }
        }
    }

    fn parse_setting_block(&mut self, statements: &mut Vec<Spanned<Statement>>) {
        loop {
            self.skip_separators();
            if self.consume_punct(Punctuation::RBrace) { break; }
            if matches!(self.token(), Token::Eof) { self.error("unterminated `set` block"); break; }
            if !self.parse_setting(statements) { self.synchronize_declaration(); }
        }
    }

    fn is_setting_after_ident(&self, ident_pos: usize) -> bool {
        self.tokens.get(ident_pos + 1).is_some_and(|t| {
            matches!(t.token, Token::Punct(Punctuation::Assign | Punctuation::In))
        })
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

    /// `var` (or `var/`) alone on its line takes the next declaration of the block, and only that one.
    fn skip_bare_var_line(&mut self) -> bool {
        let mut pos = self.pos;
        self.tokens.ensure(pos + 2);
        if self.tokens.get(pos).is_some_and(|t| t.token == Token::Punct(Punctuation::Slash)) {
            pos += 1;
            self.tokens.ensure(pos + 2);
        }
        if !self.tokens.get(pos).is_some_and(|t| t.token == Token::Punct(Punctuation::Semicolon)) {
            return false;
        }
        while self.tokens.get(pos).is_some_and(|t| t.token == Token::Punct(Punctuation::Semicolon)) {
            pos += 1;
            self.tokens.ensure(pos + 2);
        }
        let valid = match self.tokens.get(pos).map(|t| &t.token) {
            Some(Token::Punct(Punctuation::LBrace)) => true,
            Some(Token::Punct(Punctuation::Slash)) => {
                self.tokens.ensure(pos + 3);
                match self.tokens.get(pos + 1).map(|t| &t.token) {
                    Some(Token::Punct(Punctuation::LBrace)) => true,
                    Some(Token::Ident(name, _)) if name == "var" || !is_statement_keyword(name) => {
                        self.is_var_decl_after_ident(pos + 1)
                    }
                    _ => false,
                }
            }
            Some(Token::Ident(name, _)) if name == "var" => true,
            Some(Token::Ident(name, _)) if !is_statement_keyword(name) => {
                self.is_var_decl_after_ident(pos)
            }
            _ => false,
        };
        if valid {
            self.tokens.ensure(pos + 2);
            self.pos = pos;
            true
        } else {
            false
        }
    }

    fn is_var_decl_after_ident(&self, ident_pos: usize) -> bool {
        self.tokens.get(ident_pos + 1).is_some_and(|t| match &t.token {
            Token::Ident(name, _) => name == "as",
            token => matches!(
                token,
                Token::Punct(
                    Punctuation::Assign
                        | Punctuation::Slash
                        | Punctuation::LBracket
                        | Punctuation::LBrace
                        | Punctuation::Comma
                        | Punctuation::Semicolon
                        | Punctuation::RBrace
                )
            ),
        })
    }

    fn parse_statement_body(&mut self, location: Location) -> Statement {
        if self.at_ident("var") {
            while self.consume_ident("var") {
                if !self.skip_bare_var_line() {
                    break;
                }
            }
            let mut vars = self.parse_local_vars(&[], true, location);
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
            self.parse_try_catch()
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
            let name = self.parse_label_target(location, "goto").unwrap_or_else(|| "<error>".into());
            Statement::Goto(name)
        } else if self.consume_ident("continue") {
            let target = if matches!(self.token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)) {
                None
            } else {
                self.parse_label_target(location, "continue")
            };
            Statement::Continue(target)
        } else if self.consume_ident("break") {
            let target = if matches!(self.token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)) {
                None
            } else {
                self.parse_label_target(location, "break")
            };
            Statement::Break(target)
        } else if self.at_bare_sleep_at(self.pos) {
            self.parse_bare_sleep_stmt(location)
        } else if self.at_label() {
            if is_tight_colon(self.token()) { self.advance(); }
            let name = self.take_shared_ident().unwrap();
            let trailing_close = self.at_punct(Punctuation::CloseColon);
            if is_colon(self.token()) { self.advance(); }
            if trailing_close
                && is_dot(self.token())
                && matches!(self.next_token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::LBrace | Punctuation::RBrace))
            {
                self.advance();
            }
            self.labels.push(name.clone());
            let name = name.into();
            let block = if self.at_punct(Punctuation::LBrace) {
                self.parse_block()
            } else if self.expression_boundary() {
                Box::new([])
            } else {
                if self.at_bare_sleep_at(self.pos) {
                    self.error("bare `sleep` cannot follow a label on the same line");
                }
                self.parse_inline_block()
            };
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
        }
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

    fn parse_try_catch(&mut self) -> Statement {
        let try_block = self.parse_block();
        self.skip_separators();
        let mut catch_params: Vec<TreePath> = Vec::new();
        let mut catch_assigns: Vec<(Location, Expression, String)> = Vec::new();
        let catch_block = if self.consume_ident("catch") {
            if self.consume_punct(Punctuation::LParen) {
                self.paren_depth += 1;
                let mut bad_catch = false;
                while !self.at_punct(Punctuation::RParen) && !matches!(self.token(), Token::Eof) {
                    if self.consume_ident("var")
                        || (matches!(self.token(), Token::Ident(_, _))
                            && self.next_at_punct(Punctuation::Slash))
                    {
                        let mut path = Vec::new();
                        if let Some((name, _)) = self.take_ident() {
                            path.push(name);
                        }
                        while self.consume_punct(Punctuation::Slash) {
                            while self.at_dot_slash_segment(self.pos) {
                                self.advance();
                                self.advance();
                            }
                            match self.take_ident() {
                                Some((name, _)) => {
                                    if name == "var" {
                                        path.clear();
                                    } else {
                                        path.push(name);
                                    }
                                }
                                None => {
                                    self.error("expected a catch parameter path component");
                                    bad_catch = true;
                                    break;
                                }
                            }
                        }
                        if bad_catch {
                            break;
                        }
                        if path.is_empty() {
                            self.error("expected a catch variable");
                            bad_catch = true;
                            break;
                        }
                        catch_params.push(path.into_boxed_slice());
                    } else {
                        let target_loc = self.location();
                        match self.parse_assignable() {
                            Some(target) => {
                                let source_name = if let Some(existing) =
                                    catch_params.first().and_then(|p| p.last())
                                {
                                    existing.clone()
                                } else {
                                    self.catch_counter += 1;
                                    let synth = format!("__dmrun_catch_{}", self.catch_counter);
                                    catch_params.push(Box::from([synth.clone()]));
                                    synth
                                };
                                catch_assigns.push((target_loc, target, source_name));
                            }
                            None => {
                                self.error("expected a catch variable");
                                bad_catch = true;
                                break;
                            }
                        }
                    }
                    if !self.consume_punct(Punctuation::Comma) {
                        break;
                    }
                }
                self.paren_depth -= 1;
                if bad_catch {
                    self.skip_until_rparen(1);
                } else if !self.consume_punct(Punctuation::RParen) {
                    self.error("expected `)` after catch parameters");
                    self.skip_until_rparen(1);
                }
            }
            let body = self.parse_block();
            if catch_assigns.is_empty() {
                body
            } else {
                let mut statements = Vec::with_capacity(catch_assigns.len() + body.len());
                for (assign_loc, target, source_name) in catch_assigns {
                    let value = Term::Ident(self.names.intern(&source_name));
                    let assign = assign_expression(target, value);
                    statements.push(Spanned {
                        location: assign_loc,
                        elem: Statement::Expr(self.body.store(&mut self.names, assign)),
                    });
                }
                statements.extend(body);
                statements.into_boxed_slice()
            }
        } else {
            Box::new([])
        };
        Statement::TryCatch {
            try_block,
            catch_params: catch_params.into_boxed_slice().into(),
            catch_block,
        }
    }

    fn checkpoint_for(&self) -> ForCheckpoint {
        ForCheckpoint {
            pos: self.pos,
            member_parameter_uses: self.member_parameter_uses.len(),
            errors: self.ctx.errors().len(),
            had_error: self.had_error,
            has_relative_prefabs: self.has_relative_prefabs,
            paren_depth: self.paren_depth,
            ternary_depth: self.ternary_depth,
            ternary_bases: self.ternary_bases.len(),
        }
    }

    fn restore_for(&mut self, cp: ForCheckpoint) {
        self.pos = cp.pos;
        self.member_parameter_uses.truncate(cp.member_parameter_uses);
        self.had_error = cp.had_error;
        self.has_relative_prefabs = cp.has_relative_prefabs;
        self.paren_depth = cp.paren_depth;
        self.ternary_depth = cp.ternary_depth;
        self.ternary_bases.truncate(cp.ternary_bases);
        if self.ctx.errors().len() > cp.errors {
            let mut errs = self.ctx.take_errors();
            errs.truncate(cp.errors);
            for err in errs {
                self.ctx.register_error(err);
            }
        }
    }

    fn at_for_3slot_continuation(&self, c_syntax: bool) -> bool {
        self.for_slot_end(c_syntax)
            && !self.at_punct(Punctuation::RParen)
            && !matches!(self.next_token(), Token::Punct(Punctuation::RParen))
    }

    fn consume_for_header_end(&mut self, c_syntax: bool) -> bool {
        if self.consume_punct(Punctuation::RParen) {
            return true;
        }
        if self.for_slot_end(c_syntax) && self.next_at_punct(Punctuation::RParen) {
            self.advance();
            self.advance();
            return true;
        }
        false
    }

    fn parse_for(&mut self) -> Statement {
        let c_syntax = self.for_syntax() == SyntaxMode::C;
        self.expect_punct(Punctuation::LParen, "`(` after for");
        if self.consume_punct(Punctuation::RParen) {
            return Statement::ForInfinite { block: self.parse_block() };
        }

        let saved = self.checkpoint_for();
        self.speculating += 1;
        let indexed = matches!(self.next_token(), Token::Punct(Punctuation::LBracket)) && !self.at_ident("var");
        if !self.for_slot_end(c_syntax) && !indexed && matches!(self.token(), Token::Ident(_, _)) {
            let var_loc = self.location();
            let (mut var_type, name) = self.parse_loop_variable();
            if self.consume_for_header_end(c_syntax) {
                self.speculating -= 1;
                if var_type.is_none() {
                    self.record_member_parameter_use(&name, var_loc);
                }
                return Statement::ForList(Box::new(ForListStatement {
                    var_type,
                    name: self.names.intern(&name),
                    input_type: None,
                    in_list: None,
                    block: self.parse_block(),
                    reset: Box::new([]),
                }));
            }
            if self.consume_punct(Punctuation::Assign) {
                let assigned = self.parse_expression_precedence(expr::PREC_ASSIGN);
                if let Expression::BinaryOp { op: BinaryOp::To, lhs: start, rhs: end } = assigned {
                    let step = if self.consume_ident("step") { Some(self.parse_expression_inner()) } else { None };
                    if !self.at_for_3slot_continuation(c_syntax) {
                        self.speculating -= 1;
                        if var_type.is_none() {
                            self.record_member_parameter_use(&name, var_loc);
                        }
                        return self.parse_for_range(c_syntax, var_type, &name, *start, *end, step, None);
                    }
                } else {
                    let input_type = if self.at_ident("as") { Some(self.parse_as_input_type()) } else { None };
                    if self.consume_punct(Punctuation::In) && !self.at_punct(Punctuation::RParen) {
                        let value = self.parse_expression_inner();
                        if let Expression::BinaryOp { op: BinaryOp::To, lhs: start, rhs: end } = value {
                            let step = if self.consume_ident("step") { Some(self.parse_expression_inner()) } else { None };
                            if !self.at_for_3slot_continuation(c_syntax) {
                                self.speculating -= 1;
                                if var_type.is_none() {
                                    self.record_member_parameter_use(&name, var_loc);
                                }
                                return self.parse_for_range(c_syntax, var_type, &name, *start, *end, step, None);
                            }
                        } else if !self.at_for_3slot_continuation(c_syntax) {
                            self.speculating -= 1;
                            if var_type.is_none() {
                                self.record_member_parameter_use(&name, var_loc);
                            }
                            self.end_for_header(c_syntax, "`)` after for loop");
                            return Statement::ForList(Box::new(ForListStatement {
                                var_type,
                                name: self.names.intern(&name),
                                input_type,
                                in_list: Some(value),
                                block: self.parse_block(),
                                reset: Box::new([]),
                            }));
                        }
                    }
                }
            } else if self.at_punct(Punctuation::In) || self.at_ident("as") {
                let input_type = if self.at_ident("as") { Some(self.parse_as_input_type()) } else { None };
                if self.consume_for_header_end(c_syntax) {
                    self.speculating -= 1;
                    if var_type.is_none() {
                        self.record_member_parameter_use(&name, var_loc);
                    }
                    return Statement::ForList(Box::new(ForListStatement {
                        var_type,
                        name: self.names.intern(&name),
                        input_type,
                        in_list: None,
                        block: self.parse_block(),
                        reset: Box::new([]),
                    }));
                }
                if self.consume_punct(Punctuation::Comma) {
                    if let (Some(vt), Some(it)) = (&mut var_type, input_type) {
                        vt.input_type = it;
                    }
                    let start = self.checkpoint_for();
                    if let Some((value, val_loc)) = self.take_ident() {
                        if self.consume_punct(Punctuation::In) && !self.at_punct(Punctuation::RParen) {
                            let in_list = Some(self.parse_expression_inner());
                            if !self.at_for_3slot_continuation(c_syntax) {
                                self.speculating -= 1;
                                if var_type.is_none() {
                                    self.record_member_parameter_use(&name, var_loc);
                                }
                                self.record_member_parameter_use(&value, val_loc);
                                self.end_for_header(c_syntax, "`)` after key/value loop");
                                let key = self.names.intern(&name);
                                let raw_block = self.parse_block();
                                let block = self.prepend_for_input_type_guard(raw_block, key.clone(), input_type, var_loc);
                                return Statement::ForKeyValue(Box::new(ForKeyValueStatement {
                                    var_type,
                                    key,
                                    value: value.into(),
                                    in_list,
                                    block,
                                    reset: Box::new([]),
                                }));
                            }
                        }
                    }
                    if var_type.is_some() {
                        self.restore_for(start);
                        if let Some(statement) = self.parse_for_value_target(c_syntax, var_type, &name, None) {
                            self.speculating -= 1;
                            return statement;
                        }
                    }
                } else if self.consume_punct(Punctuation::In) && !self.at_punct(Punctuation::RParen) {
                    let value = self.parse_expression_inner();
                    if let Expression::BinaryOp { op: BinaryOp::To, lhs: start, rhs: end } = value {
                        let step = if self.consume_ident("step") { Some(self.parse_expression_inner()) } else { None };
                        if !self.at_for_3slot_continuation(c_syntax) {
                            self.speculating -= 1;
                            if var_type.is_none() {
                                self.record_member_parameter_use(&name, var_loc);
                            }
                            return self.parse_for_range(c_syntax, var_type, &name, *start, *end, step, None);
                        }
                    } else if !self.at_for_3slot_continuation(c_syntax) {
                        self.speculating -= 1;
                        if var_type.is_none() {
                            self.record_member_parameter_use(&name, var_loc);
                        }
                        self.end_for_header(c_syntax, "`)` after for loop");
                        return Statement::ForList(Box::new(ForListStatement {
                            var_type,
                            name: self.names.intern(&name),
                            input_type,
                            in_list: Some(value),
                            block: self.parse_block(),
                            reset: Box::new([]),
                        }));
                    }
                }
            } else if self.consume_punct(Punctuation::Comma) {
                let start = self.checkpoint_for();
                if let Some((value, val_loc)) = self.take_ident() {
                    if self.consume_punct(Punctuation::In) && !self.at_punct(Punctuation::RParen) {
                        let in_list = Some(self.parse_expression_inner());
                        if !self.at_for_3slot_continuation(c_syntax) {
                            self.speculating -= 1;
                            if var_type.is_none() {
                                self.record_member_parameter_use(&name, var_loc);
                            }
                            self.record_member_parameter_use(&value, val_loc);
                            self.end_for_header(c_syntax, "`)` after key/value loop");
                            return Statement::ForKeyValue(Box::new(ForKeyValueStatement {
                                var_type,
                                key: self.names.intern(&name),
                                value: value.into(),
                                in_list,
                                block: self.parse_block(),
                                reset: Box::new([]),
                            }));
                        }
                    }
                }
                if var_type.is_some() {
                    self.restore_for(start);
                    if let Some(statement) = self.parse_for_value_target(c_syntax, var_type, &name, None) {
                        self.speculating -= 1;
                        return statement;
                    }
                }
            }
        }

        self.restore_for(saved.clone());
        if let Some(statement) = self.parse_for_target(c_syntax) {
            self.speculating -= 1;
            return statement;
        }

        // Not a range/list loop: rewind and parse the three-slot form.
        self.restore_for(saved);
        self.speculating -= 1;
        let init_braced = self.at_punct(Punctuation::LBrace);
        let mut init_is_in = false;
        let init = if self.for_slot_end(c_syntax) {
            None
        } else if self.consume_ident("var") {
            let var_location = self.location();
            let mut vars = self.parse_var_list(c_syntax, var_location, false);
            if vars.is_empty() {
                None
            } else if vars.len() == 1 {
                Some(Box::new(Statement::Var(Box::new(vars.pop().unwrap()))))
            } else {
                Some(Box::new(Statement::Vars(vars.into_boxed_slice())))
            }
        } else if init_braced {
            self.parse_for_slot_block()
        } else if c_syntax {
            let expr = self.parse_comma_expression();
            init_is_in = matches!(expr, Expression::BinaryOp { op: BinaryOp::In, .. });
            Some(Box::new(Statement::Expr(self.body.store(&mut self.names, expr))))
        } else {
            let expr = self.parse_expression_inner();
            init_is_in = matches!(expr, Expression::BinaryOp { op: BinaryOp::In, .. });
            Some(Box::new(Statement::Expr(self.body.store(&mut self.names, expr))))
        };
        let mut had_first_separator = false;
        if init_braced || !self.at_punct(Punctuation::RParen) {
            had_first_separator = true;
            self.consume_for_separator(c_syntax);
        }
        let test = if self.for_slot_end(c_syntax) {
            None
        } else if self.at_punct(Punctuation::LBrace) {
            self.parse_for_cond_block()
        } else if c_syntax {
            Some(Box::new(self.parse_comma_expression()))
        } else {
            Some(Box::new(self.parse_expression_inner()))
        };
        let mut had_second_separator = false;
        if !self.at_punct(Punctuation::RParen) {
            had_second_separator = true;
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
        if init_is_in && !had_second_separator && test.is_none() && inc.is_none() {
            self.error("invalid for-loop target");
        }
        self.expect_punct(Punctuation::RParen, "`)` after for loop");
        let block = self.parse_block();
        if init.is_none() && test.is_none() && inc.is_none() {
            Statement::ForInfinite { block }
        } else if !had_first_separator && !had_second_separator && !init_braced {
            // Bare single-slot `for(x += 1)` or `for(var/x = 1)` with no `in` and
            // no separator: BYOND runs 0 iterations without evaluating the expr.
            let decl_only = match init.map(|b| *b) {
                Some(Statement::Var(mut v)) => {
                    v.value = None;
                    Some(Box::new(Statement::Var(v)))
                }
                Some(Statement::Vars(mut vs)) => {
                    for v in vs.iter_mut() { v.value = None; }
                    Some(Box::new(Statement::Vars(vs)))
                }
                _ => None,
            };
            Statement::ForLoop {
                init: decl_only,
                test: Some(Box::new(base_expression(Location::builtins(), Term::Int(0)))),
                inc: None,
                block,
            }
        } else {
            Statement::ForLoop { init, test, inc, block }
        }
    }

    /// The loop variable can be anything that can be assigned to: `.`, `H.idx`, `L[i]`.
    fn parse_for_target(&mut self, c_syntax: bool) -> Option<Statement> {
        let target = self.parse_assignable()?;
        if self.at_punct(Punctuation::Comma) && !self.next_at_punct(Punctuation::RParen) {
            self.advance();
            return self.parse_for_value_target(c_syntax, Some(VarType::default()), LOOP_KEY, Some(target));
        }
        let errors_before_as = self.ctx.errors().len();
        let input_type = if self.at_ident("as") { Some(self.parse_as_input_type()) } else { None };
        if input_type.is_some() && self.ctx.errors().len() > errors_before_as {
            while !self.at_punct(Punctuation::RParen) && !matches!(self.token(), Token::Eof) {
                self.advance();
            }
            self.consume_punct(Punctuation::RParen);
            return Some(self.for_target_list(target, input_type, None));
        }
        if self.at_punct(Punctuation::Comma) && !self.next_at_punct(Punctuation::RParen) {
            self.advance();
            let mut vt = VarType::default();
            if let Some(it) = input_type {
                vt.input_type = it;
            }
            return self.parse_for_value_target(c_syntax, Some(vt), LOOP_KEY, Some(target));
        }
        if self.consume_for_header_end(c_syntax) {
            return Some(self.for_target_list(target, input_type, None));
        }
        let assigned = input_type.is_none() && self.consume_punct(Punctuation::Assign);
        if !assigned && !self.consume_punct(Punctuation::In) || self.at_punct(Punctuation::RParen) { return None; }
        match self.parse_expression_inner() {
            Expression::BinaryOp { op: BinaryOp::To, lhs: start, rhs: end } => {
                let step = if self.consume_ident("step") { Some(self.parse_expression_inner()) } else { None };
                if self.at_for_3slot_continuation(c_syntax) { return None; }
                Some(self.parse_for_range(c_syntax, Some(VarType::default()), LOOP_VALUE, *start, *end, step, Some(target)))
            }
            _ if assigned => None,
            list => {
                if self.at_for_3slot_continuation(c_syntax) { return None; }
                self.end_for_header(c_syntax, "`)` after for loop");
                Some(self.for_target_list(target, input_type, Some(list)))
            }
        }
    }

    fn for_target_list(&mut self, target: Expression, input_type: Option<InputType>, in_list: Option<Expression>) -> Statement {
        Statement::ForList(Box::new(ForListStatement {
            var_type: Some(VarType::default()),
            name: self.names.intern(LOOP_VALUE),
            input_type,
            in_list,
            block: self.parse_for_target_block(vec![(target.clone(), LOOP_VALUE)]),
            reset: Box::new([assign_expression(target, Term::Null)]),
        }))
    }

    fn parse_for_value_target(&mut self, c_syntax: bool, var_type: Option<VarType>, key: &str, key_target: Option<Expression>) -> Option<Statement> {
        let value = self.parse_assignable()?;
        if !self.consume_punct(Punctuation::In) || self.at_punct(Punctuation::RParen) { return None; }
        let in_list = Some(self.parse_expression_inner());
        if self.at_for_3slot_continuation(c_syntax) { return None; }
        self.end_for_header(c_syntax, "`)` after key/value loop");
        let mut targets = vec![(value, LOOP_VALUE)];
        if let Some(target) = key_target {
            targets.push((target, LOOP_KEY));
        } else {
            let key_expr = base_expression(self.location(), Term::Ident(self.names.intern(key)));
            targets.push((key_expr, LOOP_KEY));
        }
        let reset = targets.iter().map(|(target, _)| assign_expression(target.clone(), Term::Null)).collect();
        let input_type = var_type.as_ref().map(|vt| vt.input_type).filter(|it| !it.is_empty());
        let raw_key = self.names.intern(LOOP_KEY);
        let guard_loc = self.location();
        let raw_block = self.parse_for_target_block(targets);
        let block = self.prepend_for_input_type_guard(raw_block, raw_key, input_type, guard_loc);
        Some(Statement::ForKeyValue(Box::new(ForKeyValueStatement {
            var_type,
            key: self.names.intern(key),
            value: self.names.intern(LOOP_VALUE),
            in_list,
            block,
            reset,
        })))
    }

    fn parse_assignable(&mut self) -> Option<Expression> {
        if self.at_ident("var")
            || !matches!(
                self.token(),
                Token::Ident(_, _)
                    | Token::Punct(
                        Punctuation::Dot
                            | Punctuation::TightDot
                            | Punctuation::LParen
                            | Punctuation::Slash
                            | Punctuation::Scope
                            | Punctuation::Mul
                            | Punctuation::Super
                    )
            )
        {
            return None;
        }
        let expr = self.parse_prefix_expression();
        is_assignable(&expr).then_some(expr)
    }

    fn parse_for_range(&mut self, c_syntax: bool, var_type: Option<VarType>, name: &str, start: Expression, end: Expression, step: Option<Expression>, target: Option<Expression>) -> Statement {
        self.end_for_header(c_syntax, "`)` after for range");
        Statement::ForRange(Box::new(ForRangeStatement {
            var_type,
            name: self.names.intern(name),
            start: self.body.store(&mut self.names, start),
            end: self.body.store(&mut self.names, end),
            step: step.map(|expr| self.body.store(&mut self.names, expr)),
            block: self.parse_for_target_block(target.map(|target| (target, LOOP_VALUE)).into_iter().collect()),
        }))
    }

    fn prepend_for_input_type_guard(&mut self, block: Block, key: Ident2, input_type: Option<InputType>, location: Location) -> Block {
        let Some(it) = input_type.filter(|t| !t.is_empty() && !t.contains(InputType::ANYTHING)) else {
            return block;
        };
        let key_expr = || base_expression(location, Term::Ident(key.clone()));
        let fn_istype = it.contains(InputType::OBJ).then(|| self.names.intern("istype"));
        let mut call = |name: &str| {
            let fn_name = self.names.intern(name);
            base_expression(location, Term::GlobalCall(fn_name, Box::new([key_expr()])))
        };
        let mut checks: Vec<Expression> = Vec::new();
        if it.intersects(
            InputType::TEXT
                | InputType::MESSAGE
                | InputType::KEY
                | InputType::PASSWORD
                | InputType::COLOR
                | InputType::COMMAND_TEXT,
        ) {
            checks.push(call("istext"));
        }
        if it.contains(InputType::NUM) {
            checks.push(call("isnum"));
        }
        if it.contains(InputType::NULL) {
            checks.push(call("isnull"));
        }
        if it.intersects(InputType::FILE | InputType::ICON | InputType::SOUND) {
            checks.push(call("isfile"));
            checks.push(call("isicon"));
        }
        if it.contains(InputType::MOB) {
            checks.push(call("ismob"));
        }
        if it.contains(InputType::OBJ) {
            let fn_istype = fn_istype.unwrap();
            let movable = base_expression(
                location,
                Term::Prefab(Box::new(Prefab {
                    path: Box::new([(PathOp::Slash, "atom".to_owned()), (PathOp::Slash, "movable".to_owned())]),
                    vars: Box::new([]),
                })),
            );
            let is_movable = base_expression(location, Term::GlobalCall(fn_istype, Box::new([key_expr(), movable])));
            let not_mob = Expression::Base {
                term: Box::new(Spanned { location, elem: Term::Expr(Box::new(call("ismob"))) }),
                follow: Box::new([Spanned { location, elem: Follow::Unary(UnaryOp::Not) }]),
            };
            checks.push(Expression::BinaryOp {
                op: BinaryOp::And,
                lhs: Box::new(is_movable),
                rhs: Box::new(not_mob),
            });
        }
        if it.contains(InputType::TURF) {
            checks.push(call("isturf"));
        }
        if it.contains(InputType::AREA) {
            checks.push(call("isarea"));
        }
        let skip_cond = if let Some(mut pred) = checks.into_iter().reduce(|acc, next| Expression::BinaryOp {
            op: BinaryOp::Or,
            lhs: Box::new(acc),
            rhs: Box::new(next),
        }) {
            pred = Expression::Base {
                term: Box::new(Spanned { location, elem: Term::Expr(Box::new(pred)) }),
                follow: Box::new([Spanned { location, elem: Follow::Unary(UnaryOp::Not) }]),
            };
            pred
        } else {
            base_expression(location, Term::Int(1))
        };
        let guard = Spanned {
            location,
            elem: Statement::If {
                arms: Box::new([(
                    Spanned { location, elem: self.body.store(&mut self.names, skip_cond) },
                    Box::new([Spanned { location, elem: Statement::Continue(None) }]),
                )]),
                else_arm: None,
            },
        };
        let mut out = Vec::with_capacity(block.len() + 1);
        out.push(guard);
        out.extend(Vec::from(block));
        out.into_boxed_slice()
    }

    fn parse_for_target_block(&mut self, targets: Vec<(Expression, &str)>) -> Block {
        let location = self.location();
        let block = self.parse_block();
        if targets.is_empty() { return block; }
        let mut statements = Vec::with_capacity(targets.len() + block.len());
        for (target, name) in targets {
            let value = Term::Ident(self.names.intern(name));
            let assign = assign_expression(target, value);
            statements.push(Spanned { location, elem: Statement::Expr(self.body.store(&mut self.names, assign)) });
        }
        statements.extend(block);
        statements.into_boxed_slice()
    }

    /// One separator may follow the list or the range.
    fn end_for_header(&mut self, c_syntax: bool, expected: &str) {
        if self.for_slot_end(c_syntax) && matches!(self.next_token(), Token::Punct(Punctuation::RParen)) && !self.at_punct(Punctuation::RParen) {
            self.advance();
        }
        self.expect_punct(Punctuation::RParen, expected);
    }

    /// `for ({ var/i = 0; var/j = 10 }, i < 4, { i++; j += 3 })`:
    /// braced `init` and `inc` slots accept non-block statements and reject
    /// block-structured statements (`if`, `for`, `while`, `do`, `switch`, `spawn`, `try`, `{}`).
    fn parse_for_slot_block(&mut self) -> Option<Box<Statement>> {
        self.advance(); // `{`
        let mut statements = Vec::new();
        loop {
            self.skip_separators();
            if self.at_punct(Punctuation::RBrace) || matches!(self.token(), Token::Eof) {
                break;
            }
            if is_disallowed_for_slot_start(self.token()) {
                self.error("block statement is not allowed in a for-loop slot");
                self.synchronize_braced_slot();
                return None;
            }
            let before = self.pos;
            let stmt = self.parse_for_slot_statement();
            if self.pos == before {
                self.error("expected a statement in a for-loop block");
                self.synchronize_braced_slot();
                return None;
            }
            statements.push(stmt);
        }
        if !self.consume_punct(Punctuation::RBrace) {
            self.error("expected `}` after for-loop block");
        }
        match statements.len() {
            0 => None,
            1 => Some(Box::new(statements.pop().unwrap().elem)),
            _ => Some(Box::new(Statement::Block(statements.into_boxed_slice()))),
        }
    }

    fn parse_for_slot_statement(&mut self) -> Spanned<Statement> {
        let location = self.location();
        if is_colon(self.token()) {
            self.tokens.ensure(self.pos + 3);
            let tight = is_tight_colon(self.token());
            let next = self.next_token().clone();
            match &next {
                Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace) => {
                    self.advance();
                    return Spanned { location, elem: Statement::Block(Box::new([])) };
                }
                Token::Ident(name, _) if tight && (is_leading_colon_statement_keyword(name) && name != "else" || self.at_bare_sleep_at(self.pos + 1)) => {
                    self.advance();
                    return self.parse_for_slot_statement();
                }
                Token::Ident(_, _) if !tight && self.at_bare_sleep_at(self.pos + 1) => {
                    self.error("unexpected `:` before `sleep` in a for-loop slot");
                    self.advance();
                    return self.parse_for_slot_statement();
                }
                Token::Ident(name, _) if is_rejected_leading_colon_keyword(name) || name == "else" => {
                    self.error(format!("unexpected `:` before `{name}` in a for-loop slot"));
                    self.advance();
                    return Spanned { location, elem: Statement::Block(Box::new([])) };
                }
                _ => {}
            }
        } else if is_dot(self.token()) {
            self.tokens.ensure(self.pos + 3);
            let tight = is_tight_dot(self.token());
            if tight && self.at_bare_sleep_at(self.pos + 1) {
                self.advance();
                return self.parse_for_slot_statement();
            } else if !tight && self.at_bare_sleep_at(self.pos + 1) {
                self.error("unexpected `.` before `sleep` in a for-loop slot");
                self.advance();
                return self.parse_for_slot_statement();
            }
        }
        let statement = if self.at_ident("var") {
            self.advance();
            let mut vars = self.parse_local_vars(&[], false, location);
            if vars.len() == 1 {
                Statement::Var(Box::new(vars.pop().unwrap()))
            } else {
                Statement::Vars(vars.into_boxed_slice())
            }
        } else if self.consume_ident("set") {
            let Some((name, _)) = self.take_ident() else {
                self.error("expected a setting name");
                return Spanned { location, elem: Statement::Expr(self.body.store(&mut self.names, null_expression())) };
            };
            let mode = if self.consume_punct(Punctuation::Assign) {
                SettingMode::Assign
            } else if self.consume_punct(Punctuation::In) {
                SettingMode::In
            } else {
                self.error("expected `=` or `in` after setting name");
                SettingMode::Assign
            };
            let value = self.parse_expression_inner();
            Statement::Setting { name: self.names.intern(&name), mode, value }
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
            let name = self.parse_label_target(location, "goto").unwrap_or_else(|| "<error>".into());
            Statement::Goto(name)
        } else if self.consume_ident("continue") {
            let target = if matches!(self.token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)) {
                None
            } else {
                self.parse_label_target(location, "continue")
            };
            Statement::Continue(target)
        } else if self.consume_ident("break") {
            let target = if matches!(self.token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)) {
                None
            } else {
                self.parse_label_target(location, "break")
            };
            Statement::Break(target)
        } else if self.at_bare_sleep_at(self.pos) {
            self.parse_bare_sleep_stmt(location)
        } else if self.at_label() {
            if is_tight_colon(self.token()) { self.advance(); }
            let name = self.take_shared_ident().unwrap();
            if is_colon(self.token()) { self.advance(); }
            self.labels.push(name.clone());
            let name = name.into();
            let block: Block = if self.expression_boundary() || matches!(self.token(), Token::Eof) {
                Box::new([])
            } else if is_disallowed_for_slot_start(self.token()) {
                self.error("block statement is not allowed in a for-loop slot");
                Box::new([])
            } else {
                if self.at_bare_sleep_at(self.pos) {
                    self.error("bare `sleep` cannot follow a label on the same line");
                }
                Box::new([self.parse_for_slot_statement()])
            };
            Statement::Label { name, block }
        } else {
            Statement::Expr(self.stored_expression())
        };
        Spanned { location, elem: statement }
    }

    fn parse_for_cond_block(&mut self) -> Option<Box<Expression>> {
        self.advance(); // `{`
        self.skip_separators();
        if self.consume_punct(Punctuation::RBrace) {
            return None;
        }
        let expr = self.parse_expression_inner();
        self.skip_separators();
        if !self.consume_punct(Punctuation::RBrace) {
            self.error("expected `}` after for-loop condition");
            self.synchronize_braced_slot();
        }
        Some(Box::new(expr))
    }

    /// Consume balanced tokens up to and including the closing `}` of a braced
    /// for-loop slot (stopping before an unbalanced `)` or `Eof`).
    fn synchronize_braced_slot(&mut self) {
        let mut depth = 1usize;
        let mut parens = 0usize;
        while !matches!(self.token(), Token::Eof) {
            if self.at_punct(Punctuation::LBrace) {
                depth += 1;
                self.advance();
            } else if self.at_punct(Punctuation::RBrace) {
                self.advance();
                depth -= 1;
                if depth == 0 {
                    break;
                }
            } else if self.at_punct(Punctuation::LParen) {
                parens += 1;
                self.advance();
            } else if self.at_punct(Punctuation::RParen) {
                if depth == 1 && parens == 0 {
                    break;
                }
                parens = parens.saturating_sub(1);
                self.advance();
            } else {
                self.advance();
            }
        }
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

    fn parse_local_vars(&mut self, prefix: &[Ident2], allow_multiple: bool, location: Location) -> Vec<VarStatement> {
        let mut components = prefix.to_vec();
        loop {
            if self.consume_ident("var") {
                if self.at_punct(Punctuation::Slash) {
                    if self.next_at_punct(Punctuation::LBrace) {
                        self.advance();
                        break;
                    }
                    if matches!(self.next_token(), Token::Ident(_, _)) {
                        self.advance();
                        continue;
                    }
                }
                if self.skip_bare_var_line() {
                    continue;
                }
                break;
            }
            if self.at_punct(Punctuation::Slash)
                && (self.next_at_punct(Punctuation::LBrace) || matches!(self.next_token(), Token::Ident(_, _)))
            {
                self.advance();
                break;
            }
            break;
        }
        self.parse_var_components(&mut components, true, true);
        if !self.consume_punct(Punctuation::LBrace) {
            if components.len() == prefix.len() {
                self.error("expected a variable name");
                if !allow_multiple {
                    self.synchronize_declaration();
                }
                return Vec::new();
            }
            let name = components.pop().unwrap();
            if name == "var" {
                self.error("expected a variable name");
                if !allow_multiple {
                    self.synchronize_declaration();
                }
                return Vec::new();
            }
            let var_type = self.var_type_from_components(&components);
            let mut locals = Vec::with_capacity(1);
            for (var, root_scope) in self.parse_var_list_tail(var_type, name, allow_multiple, true) {
                if root_scope {
                    self.declare_root_var(location, var);
                } else {
                    locals.push(var);
                }
            }
            return locals;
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
            if (is_dot(self.token()) || is_colon(self.token()))
                && matches!(self.next_token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace))
            {
                self.advance();
                continue;
            }
            if (is_dot(self.token()) || is_colon(self.token())) && self.next_at_punct(Punctuation::LBrace) {
                self.advance();
            }
            let before = self.pos;
            let entry_loc = self.location();
            vars.extend(self.parse_local_vars(&components, false, entry_loc));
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
        let (mut var_type, name) = self.parse_var_name_opts(false, declared);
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

    /// `sleep 5` or bare `sleep`. A variable may also be named `sleep`, so
    /// `sleep = 5`, `sleep.x`, `sleep/*hi*/.x`, `sleep - x`, `sleep as num`,
    /// and `sleep to 5` are expressions on that variable instead.
    fn at_bare_sleep_at(&mut self, pos: usize) -> bool {
        self.tokens.ensure(pos + 3);
        let Some(Token::Ident(name, had_ws)) = self.tokens.get(pos).map(|t| &t.token) else {
            return false;
        };
        if name != "sleep" {
            return false;
        }
        let had_ws = *had_ws;
        let Some(next) = self.tokens.get(pos + 1) else {
            return true;
        };
        match &next.token {
            Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace) => true,
            Token::Int(_) | Token::Float(_) | Token::String(_) | Token::InterpStringBegin(_) => true,
            Token::Ident(next_name, _) => {
                if matches!(next_name.as_str(), "to" | "as") {
                    matches!(
                        self.tokens.get(pos + 2).map(|t| &t.token),
                        Some(Token::Punct(Punctuation::LParen))
                    )
                } else {
                    true
                }
            }
            Token::Punct(Punctuation::Dot | Punctuation::TightDot | Punctuation::Super) => had_ws,
            Token::Punct(Punctuation::Sub) => {
                let sub_loc = next.location;
                self.tokens.get(pos + 2).is_some_and(|tok2| {
                    matches!(tok2.token, Token::Int(_) | Token::Float(_))
                        && (tok2.location == sub_loc
                            || (tok2.location.file == sub_loc.file
                                && tok2.location.line == sub_loc.line
                                && tok2.location.column == sub_loc.column.saturating_add(1)))
                })
            }
            _ => false,
        }
    }

    fn parse_bare_sleep_stmt(&mut self, location: Location) -> Statement {
        let sleep = self.take_shared_ident().unwrap();
        if matches!(self.token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)) {
            return Statement::Expr(
                self.body.store(&mut self.names, base_expression(location, Term::Call(sleep, Box::new([])))),
            );
        }
        let delay = self.parse_expression_inner();
        if matches!(delay.as_term(), Some(Term::Call(name, _)) if name == "arglist") {
            self.error("arglist() or named arguments cannot be used here");
        }
        let wrapped = base_expression(location, Term::Expr(Box::new(delay)));
        Statement::Expr(
            self.body.store(&mut self.names, base_expression(location, Term::Call(sleep, Box::new([wrapped])))),
        )
    }

    fn parse_label_target(&mut self, location: Location, keyword: &str) -> Option<Ident> {
        let mut depth = 0usize;
        while self.consume_punct(Punctuation::LParen) {
            depth += 1;
        }
        let Some((name, had_ws)) = self.take_shared_ident_ws() else {
            self.error(format!("expected a label after `{keyword}`"));
            if depth > 0 {
                self.skip_until_rparen(depth);
            } else {
                self.synchronize_declaration();
            }
            return None;
        };
        if is_colon(self.token()) {
            if had_ws {
                self.error(format!("unexpected whitespace before `:` in `{keyword}` label"));
                self.advance();
            } else {
                self.advance();
            }
        }
        for _ in 0..depth {
            if !self.consume_punct(Punctuation::RParen) {
                self.error(format!("expected `)` after `{keyword}` label"));
                self.skip_until_rparen(1);
                break;
            }
        }
        if depth > 0 && is_colon(self.token()) {
            self.error(format!("unexpected `:` after `)` in `{keyword}` label"));
            self.advance();
        }
        if !matches!(self.token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)) {
            self.error(format!("unexpected token after `{keyword}` label"));
            self.synchronize_declaration();
        }
        self.label_uses.push((name.clone(), location));
        Some(name.into())
    }

    fn skip_until_rparen(&mut self, mut depth: usize) {
        while depth > 0 && !matches!(self.token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace)) {
            if self.at_punct(Punctuation::LParen) {
                depth += 1;
            } else if self.at_punct(Punctuation::RParen) {
                depth -= 1;
            }
            self.advance();
        }
    }

    /// Whether the token at `pos` starts a label (`lbl;`, `lbl { ... }`, `lbl:`,
    /// `lbl: stmt`, `lbl:. { ... }`), excluding statement keywords and `else`/`catch`.
    fn is_label_start_at(&mut self, pos: usize) -> bool {
        self.tokens.ensure(pos + 3);
        let Some(Token::Ident(name, had_ws)) = self.tokens.get(pos).map(|t| &t.token) else {
            return false;
        };
        if matches!(name.as_str(), "else" | "catch" | "sleep") || is_statement_keyword(name) {
            return false;
        }
        match self.tokens.get(pos + 1).map(|t| &t.token) {
            Some(Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::LBrace | Punctuation::RBrace)) => true,
            Some(Token::Punct(Punctuation::Colon)) if !had_ws => {
                // Spaced `lbl: ...` is a label unless followed by `=` or a standalone `.`/`:` block mark.
                match self.tokens.get(pos + 2).map(|t| &t.token) {
                    Some(Token::Punct(Punctuation::Assign)) => false,
                    Some(tok) if is_dot(tok) || is_colon(tok) => {
                        !matches!(self.tokens.get(pos + 3).map(|t| &t.token), Some(Token::Punct(Punctuation::LBrace)))
                    }
                    _ => true,
                }
            }
            Some(Token::Punct(Punctuation::CloseColon)) if !had_ws => {
                match self.tokens.get(pos + 2).map(|t| &t.token) {
                    Some(Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::LBrace | Punctuation::RBrace)) => true,
                    Some(Token::Punct(Punctuation::Dot | Punctuation::TightDot)) => matches!(
                        self.tokens.get(pos + 3).map(|t| &t.token),
                        Some(Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::LBrace | Punctuation::RBrace))
                    ),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// A lone name is a label even without its colon, and even if a variable has that name.
    /// A tight leading colon (`:lead`, `:/*hi*/b`, `:\` + newline + `done`) also introduces a label.
    fn at_label(&mut self) -> bool {
        let pos = if is_tight_colon(self.token()) { self.pos + 1 } else { self.pos };
        self.is_label_start_at(pos)
    }

    fn parse_switch(&mut self, switch_location: Location) -> Statement {
        if self.switch_syntax() == SyntaxMode::C {
            return self.parse_c_switch(switch_location);
        }
        let input = Box::new(self.parse_parenthesized_expression());
        let had_block_mark = self.skip_block_mark();
        if !self.at_punct(Punctuation::LBrace) {
            return self.parse_inline_switch(input, had_block_mark);
        }
        self.advance();
        let nested = std::mem::replace(&mut self.inside_if_body, false);
        let mut cases = Vec::new();
        let mut default = None;
        loop {
            self.skip_separators();
            if self.consume_punct(Punctuation::RBrace) { break; }
            if matches!(self.token(), Token::Eof) { self.error("unterminated switch"); break; }
            if (is_dot(self.token()) || is_colon(self.token()))
                && matches!(self.next_token(), Token::Eof | Token::Punct(Punctuation::Semicolon | Punctuation::RBrace))
            {
                self.advance();
                continue;
            }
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
    fn parse_inline_switch(&mut self, input: Box<Expression>, had_block_mark: bool) -> Statement {
        let body_line = self.location().line;
        let mut cases = Vec::new();
        if self.consume_ident("if") {
            cases.push(self.parse_switch_case());
            self.skip_separators();
        } else if !self.at_ident("else") {
            let has_explicit_semi = self.at_punct(Punctuation::Semicolon) && {
                let mut pos = self.pos + 1;
                loop {
                    self.tokens.ensure(pos);
                    match self.tokens.get(pos).map(|t| &t.token) {
                        Some(Token::Punct(Punctuation::RBrace)) => pos += 1,
                        Some(Token::Eof) | None => break false,
                        _ => break true,
                    }
                }
            };
            if !(had_block_mark || has_explicit_semi) {
                self.error("expected `{`, `if` or `else` after switch input");
            }
        }
        let default = if self.at_ident("else") && !(self.inside_if_body && self.location().line != body_line) {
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
                if !self.consume_colon() {
                    self.error("expected `:` after switch case");
                }
                Some(values.into_boxed_slice())
            } else if self.consume_ident("default") {
                if !self.consume_colon() {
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

pub(super) fn is_statement_keyword(name: &str) -> bool {
    matches!(name, "var" | "if" | "else" | "for" | "while" | "do" | "switch" | "try" | "catch" | "throw" | "spawn" | "set"
        | "return" | "del" | "goto" | "break" | "continue" | "CRASH")
}

fn is_leading_colon_statement_keyword(name: &str) -> bool {
    matches!(name, "return" | "break" | "continue" | "goto" | "var" | "throw" | "set" | "CRASH" | "else")
}

fn is_rejected_leading_colon_keyword(name: &str) -> bool {
    matches!(name, "if" | "for" | "while" | "do" | "switch" | "try" | "spawn" | "del" | "catch")
}

fn is_disallowed_for_slot_start(token: &Token) -> bool {
    matches!(token, Token::Punct(Punctuation::LBrace))
        || matches!(token, Token::Ident(name, _) if matches!(
            name.as_str(),
            "if" | "for" | "while" | "do" | "switch" | "spawn" | "try" | "else" | "catch"
        ))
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
            Statement::Block(block) => {
                rewrite_c_switch_breaks(block, switch_label);
            }
            _ => {}
        }
    }
}

#[derive(Clone)]
struct ForCheckpoint {
    pos: usize,
    member_parameter_uses: usize,
    errors: usize,
    had_error: bool,
    has_relative_prefabs: bool,
    paren_depth: usize,
    ternary_depth: usize,
    ternary_bases: usize,
}

fn is_assignable(expr: &Expression) -> bool {
    let Expression::Base { term, follow } = expr else { return false };
    match (follow.last(), &term.elem) {
        (Some(last), _) => matches!(
            last.elem,
            Follow::Field(..) | Follow::StaticField(_) | Follow::Index(..) | Follow::Unary(UnaryOp::Dereference)
        ),
        (None, Term::Expr(inner)) => is_assignable(inner),
        (None, term) => matches!(term, Term::Ident(_) | Term::GlobalIdent(_)),
    }
}

fn assign_expression(target: Expression, value: Term) -> Expression {
    let location = match &target {
        Expression::Base { term, .. } => term.location,
        _ => Location::builtins(),
    };
    let value = base_expression(location, value);
    Expression::AssignOp { op: AssignOp::Assign, lhs: Box::new(target), rhs: Box::new(value) }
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
