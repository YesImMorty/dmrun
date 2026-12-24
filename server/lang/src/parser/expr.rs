//! Expression parsing: prefix/postfix terms, follow chains, and a Pratt
//! precedence parser for binary, assignment, range, and conditional operators.

use super::*;

const PREC_IN: u8 = 1;
pub(super) const PREC_ASSIGN: u8 = 2;
const PREC_TERNARY: u8 = 3;
const PREC_OR: u8 = 4;
const PREC_AND: u8 = 5;
const PREC_BIT_OR: u8 = 6;
const PREC_BIT_XOR: u8 = 7;
const PREC_BIT_AND: u8 = 8;
const PREC_EQUALITY: u8 = 9;
const PREC_SHIFT: u8 = 10;
const PREC_COMPARE: u8 = 11;
const PREC_TO: u8 = 2;
const PREC_ADD: u8 = 12;
const PREC_MUL: u8 = 13;
const PREC_POW: u8 = 14;
const PREC_PREFIX: u8 = 15;

impl Parser<'_> {
    pub(super) fn parse_expression_inner(&mut self) -> Expression {
        self.parse_expression_precedence(PREC_IN)
    }

    pub(super) fn parse_expression_precedence(&mut self, minimum: u8) -> Expression {
        let mut lhs = self.parse_prefix_expression();
        loop {
            if self.at_ident("as") {
                self.parse_as_annotation();
                continue;
            }
            if minimum <= PREC_TERNARY && self.consume_punct(Punctuation::QuestionMark) {
                self.ternary_depth += 1;
                self.ternary_bases.push(self.paren_depth);
                let if_ = self.parse_expression_inner();
                self.ternary_bases.pop();
                self.ternary_depth -= 1;
                if !self.consume_colon() {
                    self.error("expected `:` in conditional expression");
                }
                let else_ = if self.at_omitted_else() { null_expression() } else { self.parse_expression_precedence(PREC_TERNARY) };
                lhs = Expression::TernaryOp { cond: Box::new(lhs), if_: Box::new(if_), else_: Box::new(else_) };
                continue;
            }

            let Some((precedence, right_associative, operator)) = self.infix_operator() else { break };
            if precedence < minimum {
                break;
            }
            self.advance();
            let rhs = self.parse_expression_precedence(if right_associative { precedence } else { precedence + 1 });
            lhs = match operator {
                Infix::Binary(op) => Expression::BinaryOp { op, lhs: Box::new(lhs), rhs: Box::new(rhs) },
                Infix::Assign(op) => {
                    if op == AssignOp::Assign {
                        if let Expression::Base { term, follow } = &lhs {
                            if follow.len() == 1 && matches!(term.elem, Term::Ident(_) | Term::GlobalIdent(_)) {
                                if let Follow::Index(_, idx) = &follow[0].elem {
                                    if expr_is_top_new_implicit(idx) || expr_is_top_new_implicit(&rhs) {
                                        self.has_relative_prefabs = true;
                                    }
                                }
                            }
                        }
                    }
                    Expression::AssignOp { op, lhs: Box::new(lhs), rhs: Box::new(rhs) }
                }
            };
        }
        lhs
    }

    /// `x ? y :` may stop at a closing bracket, a comma, or the end of its block
    /// (skipping redundant `;` before `}` or EOF), but not before another statement.
    ///
    /// Note: BYOND also allows ternary `:` to continue across `;` into an `else`
    /// expression; we intentionally require the `else` expression on the same
    /// statement so malformed `x = x ? 1 :\n\treturn x` remains an error.
    fn at_omitted_else(&mut self) -> bool {
        if !self.expression_boundary() {
            return false;
        }
        if !self.at_punct(Punctuation::Semicolon) {
            return true;
        }
        let mut pos = self.pos + 1;
        loop {
            self.tokens.ensure(pos);
            match self.tokens.get(pos).map(|t| &t.token) {
                Some(Token::Punct(Punctuation::Semicolon)) => pos += 1,
                Some(Token::Eof | Token::Punct(Punctuation::RBrace)) | None => return true,
                _ => return false,
            }
        }
    }

    fn infix_operator(&self) -> Option<(u8, bool, Infix)> {
        if self.at_punct(Punctuation::In) {
            return Some((PREC_IN, false, Infix::Binary(BinaryOp::In)));
        }
        if self.at_ident("to") {
            return Some((PREC_TO, false, Infix::Binary(BinaryOp::To)));
        }
        let Token::Punct(punct) = self.token() else { return None };
        let (precedence, right, operator) = match punct {
            Punctuation::Assign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::Assign)),
            Punctuation::AddAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::AddAssign)),
            Punctuation::SubAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::SubAssign)),
            Punctuation::MulAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::MulAssign)),
            Punctuation::DivAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::DivAssign)),
            Punctuation::ModAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::ModAssign)),
            Punctuation::FloatModAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::FloatModAssign)),
            Punctuation::AssignInto => (PREC_ASSIGN, true, Infix::Assign(AssignOp::AssignInto)),
            Punctuation::BitAndAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::BitAndAssign)),
            Punctuation::AndAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::AndAssign)),
            Punctuation::BitOrAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::BitOrAssign)),
            Punctuation::OrAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::OrAssign)),
            Punctuation::BitXorAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::BitXorAssign)),
            Punctuation::LShiftAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::LShiftAssign)),
            Punctuation::RShiftAssign => (PREC_ASSIGN, true, Infix::Assign(AssignOp::RShiftAssign)),
            Punctuation::Or => (PREC_OR, false, Infix::Binary(BinaryOp::Or)),
            Punctuation::And => (PREC_AND, false, Infix::Binary(BinaryOp::And)),
            Punctuation::BitOr => (PREC_BIT_OR, false, Infix::Binary(BinaryOp::BitOr)),
            Punctuation::BitXor => (PREC_BIT_XOR, false, Infix::Binary(BinaryOp::BitXor)),
            Punctuation::BitAnd => (PREC_BIT_AND, false, Infix::Binary(BinaryOp::BitAnd)),
            Punctuation::Eq => (PREC_EQUALITY, false, Infix::Binary(BinaryOp::Eq)),
            Punctuation::NotEq => (PREC_EQUALITY, false, Infix::Binary(BinaryOp::NotEq)),
            Punctuation::Equiv => (PREC_EQUALITY, false, Infix::Binary(BinaryOp::Equiv)),
            Punctuation::NotEquiv => (PREC_EQUALITY, false, Infix::Binary(BinaryOp::NotEquiv)),
            Punctuation::LessGreater => (PREC_EQUALITY, false, Infix::Binary(BinaryOp::NotEq)),
            Punctuation::Less => (PREC_COMPARE, false, Infix::Binary(BinaryOp::Less)),
            Punctuation::Greater => (PREC_COMPARE, false, Infix::Binary(BinaryOp::Greater)),
            Punctuation::LessEq => (PREC_COMPARE, false, Infix::Binary(BinaryOp::LessEq)),
            Punctuation::GreaterEq => (PREC_COMPARE, false, Infix::Binary(BinaryOp::GreaterEq)),
            Punctuation::LessOrGreater => (PREC_COMPARE, false, Infix::Binary(BinaryOp::LessOrGreater)),
            Punctuation::LShift => (PREC_SHIFT, false, Infix::Binary(BinaryOp::LShift)),
            Punctuation::RShift => (PREC_SHIFT, false, Infix::Binary(BinaryOp::RShift)),
            Punctuation::Add => (PREC_ADD, false, Infix::Binary(BinaryOp::Add)),
            Punctuation::Sub => (PREC_ADD, false, Infix::Binary(BinaryOp::Sub)),
            Punctuation::Mul => (PREC_MUL, false, Infix::Binary(BinaryOp::Mul)),
            Punctuation::Slash => (PREC_MUL, false, Infix::Binary(BinaryOp::Div)),
            Punctuation::Mod => (PREC_MUL, false, Infix::Binary(BinaryOp::Mod)),
            Punctuation::FloatMod => (PREC_MUL, false, Infix::Binary(BinaryOp::FloatMod)),
            Punctuation::Pow => (PREC_POW, false, Infix::Binary(BinaryOp::Pow)),
            _ => return None,
        };
        Some((precedence, right, operator))
    }

    pub(super) fn parse_prefix_expression(&mut self) -> Expression {
        let unary = match self.token() {
            Token::Punct(Punctuation::Sub) => Some(UnaryOp::Neg),
            Token::Punct(Punctuation::Not) => Some(UnaryOp::Not),
            Token::Punct(Punctuation::BitNot) => Some(UnaryOp::BitNot),
            Token::Punct(Punctuation::PlusPlus) => Some(UnaryOp::PreIncr),
            Token::Punct(Punctuation::MinusMinus) => Some(UnaryOp::PreDecr),
            Token::Punct(Punctuation::BitAnd) => Some(UnaryOp::Reference),
            Token::Punct(Punctuation::Mul) => Some(UnaryOp::Dereference),
            _ => None,
        };
        if let Some(op) = unary {
            let location = self.location();
            self.advance();
            let operand = self.parse_expression_precedence(PREC_PREFIX);
            return append_unary(operand, op, location);
        }
        let location = self.location();
        let term = self.parse_term();
        let mut follows = Vec::new();
        self.parse_follows(&term, &mut follows);
        Expression::Base { term: Box::new(Spanned { location, elem: term }), follow: follows.into_boxed_slice() }
    }

    fn parse_term(&mut self) -> Term {
        let location = self.location();
        match self.token() {
            Token::Int(value) => { let value = *value; self.advance(); Term::Int(value) }
            Token::Float(value) => { let value = *value; self.advance(); Term::Float(value) }
            Token::Resource(_) => {
                let Token::Resource(path) = self.take_owned_token() else { unreachable!() };
                Term::Resource(path)
            }
            Token::String(_) => {
                match self.take_owned_token() {
                    Token::String(StrLit::Cooked(text)) => Term::String(StringLiteral { text, raw: false }),
                    Token::String(StrLit::Raw(text)) => Term::String(StringLiteral { text, raw: true }),
                    _ => unreachable!(),
                }
            }
            Token::InterpStringBegin(_) => {
                let Token::InterpStringBegin(lead) = self.take_owned_token() else { unreachable!() };
                self.parse_interpolated_string(lead)
            }
            Token::Ident(name, _) => {
                let next_is_lparen = self.next_at_punct(Punctuation::LParen);
                match name.as_str() {
                    "null" => { self.advance(); Term::Null }
                    "__PROC__" => { self.advance(); Term::__PROC__ }
                    "__TYPE__" => { self.advance(); Term::__TYPE__ }
                    "__IMPLIED_TYPE__" => { self.advance(); Term::__IMPLIED_TYPE__ }
                    "new" => { self.advance(); self.parse_new() }
                    "list" if next_is_lparen => { self.advance(); Term::List(self.parse_arguments()) }
                    "input" if next_is_lparen => {
                        self.advance();
                        let args = self.parse_arguments();
                        let input_type = if self.at_ident("as") { Some(self.parse_as_input_type()) } else { None };
                        let in_list = if self.consume_punct(Punctuation::In) { Some(Box::new(self.parse_expression_inner())) } else { None };
                        Term::Input { args: args.into(), input_type, in_list }
                    }
                    "locate" if next_is_lparen => {
                        self.advance();
                        self.advance();
                        let omitted_type = self.at_punct(Punctuation::Comma);
                        let mut args = self.parse_argument_list();
                        // An omitted first argument uses the assignment type
                        // in a container search. Coordinate holes remain null.
                        if omitted_type && args.len() < 3 {
                            args[0] = base_expression(location, Term::__IMPLIED_TYPE__);
                        }
                        let in_list = if self.consume_punct(Punctuation::In) { Some(Box::new(self.parse_expression_inner())) } else { None };
                        Term::Locate { args: args.into(), in_list }
                    }
                    "pick" if next_is_lparen => { self.advance(); self.parse_pick() }
                    "call" if next_is_lparen => {
                        self.advance();
                        let source = self.parse_arguments();
                        let args = if self.at_punct(Punctuation::LParen) { self.parse_arguments() } else { self.error("expected dynamic call arguments"); Box::new([]) };
                        Term::DynamicCall(source.into(), args)
                    }
                    "call_ext" if next_is_lparen => { self.advance(); self.parse_external_call() }
                    "as" if next_is_lparen => { self.advance(); Term::As(self.parse_as_input_type()) }
                    "operator" => {
                        let name = name.clone();
                        self.advance();
                        if let Some(sym) = self.try_consume_operator_suffix(true) {
                            let op_name = self.names.intern(&format!("operator{sym}"));
                            Term::Call(op_name, self.parse_arguments())
                        } else if self.at_punct(Punctuation::LParen) {
                            Term::Call(name, self.parse_arguments())
                        } else {
                            Term::Ident(name)
                        }
                    }
                    _ if next_is_lparen => {
                        let name = name.clone();
                        self.advance();
                        let mut args = self.parse_arguments();
                        if name == "istype" && args.len() == 2 && expr_is_bare_implied_type(&args[1]) {
                            let first = std::mem::replace(&mut args[0], null_expression());
                            args = Box::new([first]);
                        } else if name == "nameof" && args.len() == 1 && expr_is_bare_type_macro(&args[0]) {
                            self.has_relative_prefabs = true;
                        }
                        Term::Call(name, args)
                    }
                    _ => {
                        let name = name.clone();
                        self.advance();
                        self.record_member_parameter_use(&name, location);
                        Term::Ident(name)
                    }
                }
            }
            Token::Punct(Punctuation::LParen) => {
                self.advance();
                self.paren_depth += 1;
                let expression = self.parse_expression_inner();
                self.paren_depth -= 1;
                self.expect_punct(Punctuation::RParen, "`)` after expression");
                Term::Expr(Box::new(expression))
            }
            Token::Punct(Punctuation::Super) => {
                self.advance();
                Term::ParentCall(if self.at_punct(Punctuation::LParen) { self.parse_arguments() } else { Box::new([]) })
            }
            Token::Punct(dot @ (Punctuation::Dot | Punctuation::TightDot)) => {
                let tight = *dot == Punctuation::TightDot;
                self.advance();
                if self.at_punct(Punctuation::LParen) {
                    Term::SelfCall(self.parse_arguments())
                } else if self.at_relative_path(tight) {
                    let prefab = self.parse_prefab(PathOp::Dot);
                    self.finish_prefab_term(location, prefab)
                } else {
                    Term::Ident(".".into())
                }
            }
            Token::Punct(Punctuation::Slash) => {
                self.advance();
                let prefab = self.parse_prefab(PathOp::Slash);
                self.finish_prefab_term(location, prefab)
            }
            Token::Punct(Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon) => {
                self.advance();
                let prefab = self.parse_prefab(PathOp::Colon);
                self.finish_prefab_term(location, prefab)
            }
            Token::Punct(Punctuation::Scope) => {
                self.advance();
                let Some(name) = self.take_shared_ident() else { self.error("expected a global name after `::`"); return Term::Null };
                if self.at_punct(Punctuation::LParen) { Term::GlobalCall(name, self.parse_arguments()) } else { Term::GlobalIdent(name) }
            }
            Token::Punct(Punctuation::SafeLBracket) => {
                self.error("safe index has no base expression");
                self.advance();
                let _ = self.parse_expression_inner();
                self.consume_punct(Punctuation::RBracket);
                Term::Null
            }
            _ => {
                self.error("expected an expression");
                if !self.expression_boundary() { self.advance(); }
                let _ = location;
                Term::Null
            }
        }
    }

    fn finish_prefab_term(&mut self, location: Location, prefab: Prefab) -> Term {
        if prefab.vars.is_empty() && self.at_punct(Punctuation::LParen) && self.next_at_punct(Punctuation::RParen) {
            self.advance();
            self.advance();
            Term::DynamicCall(
                vec![base_expression(location, Term::Prefab(Box::new(prefab)))].into_boxed_slice().into(),
                Box::new([]),
            )
        } else {
            Term::Prefab(Box::new(prefab))
        }
    }

    /// `x.` without a name is `x`. Only a name, bare type path, or macro-expanded integer may stand before the dot, without a space.
    fn dot_trails_name(&self, term: &Term, follows: &[Spanned<Follow>], dot_loc: Location, dot_spaced: bool) -> bool {
        let names = match follows.last() {
            None => {
                matches!(term, Term::Ident(name) if name != ".")
                    || matches!(term, Term::Null)
                    || matches!(term, Term::Prefab(prefab) if prefab.vars.is_empty())
                    || matches!(term, Term::Int(_))
            }
            Some(last) => matches!(last.elem, Follow::Field(..)),
        };
        let prev_ok = match self.tokens.get(self.pos - 2) {
            Some(prev) => match &prev.token {
                Token::Ident(_, false) => true,
                Token::Int(_) => prev.location == dot_loc,
                _ => false,
            },
            None => false,
        };
        if !names || !prev_ok { return false; }
        let in_ternary = self.ternary_depth > 0
            && self.paren_depth == *self.ternary_bases.last().unwrap_or(&0);
        match self.token() {
            Token::Punct(Punctuation::LBracket | Punctuation::PlusPlus | Punctuation::MinusMinus) => true,
            Token::Punct(Punctuation::SafeLBracket) => !dot_spaced,
            Token::Punct(Punctuation::QuestionMark) => dot_spaced,
            Token::Punct(Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon) => {
                dot_spaced && in_ternary
            }
            Token::Ident(name, _) if matches!(name.as_str(), "to" | "as") => true,
            Token::Ident(name, _) if name == "step" => dot_spaced,
            Token::Punct(_) => self.expression_boundary() || self.infix_operator().is_some(),
            _ => self.expression_boundary(),
        }
    }

    fn later_top_level_colon(&mut self) -> bool {
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut braces = 0usize;
        let mut nested_ternaries = 0usize;
        let mut pos = self.pos + 1;
        loop {
            self.tokens.ensure(pos);
            let Some(token) = self.tokens.get(pos) else { return false };
            pos += 1;
            match &token.token {
                Token::InterpStringBegin(_) | Token::InterpStringPart(_) | Token::InterpStringEnd(_) | Token::Eof
                    if parens == 0 && brackets == 0 && braces == 0 => return false,
                Token::Punct(Punctuation::Semicolon | Punctuation::Newline | Punctuation::Comma)
                    if parens == 0 && brackets == 0 && braces == 0 => return false,
                Token::Punct(Punctuation::LParen) => parens += 1,
                Token::Punct(Punctuation::LBracket | Punctuation::SafeLBracket) => brackets += 1,
                Token::Punct(Punctuation::LBrace) => braces += 1,
                Token::Punct(Punctuation::RParen) if parens > 0 => parens -= 1,
                Token::Punct(Punctuation::RBracket) if brackets > 0 => brackets -= 1,
                Token::Punct(Punctuation::RBrace) if braces > 0 => braces -= 1,
                Token::Punct(Punctuation::RParen | Punctuation::RBracket | Punctuation::RBrace)
                    if parens == 0 && brackets == 0 && braces == 0 => return false,
                Token::Punct(Punctuation::QuestionMark)
                    if parens == 0 && brackets == 0 && braces == 0 => nested_ternaries += 1,
                Token::Punct(Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon)
                    if parens == 0 && brackets == 0 && braces == 0 => {
                        if nested_ternaries == 0 {
                            return true;
                        }
                        nested_ternaries -= 1;
                    }
                _ => {}
            }
        }
    }

    /// A name touching `.` starts a relative path (except reserved `as`/`to`).
    /// Spaced `.` before `step`/`else` ends `.` as the return variable; any other
    /// spaced `. ident` is a syntax error.
    fn at_relative_path(&mut self, tight: bool) -> bool {
        let Token::Ident(name, _) = self.token() else { return false };
        if matches!(name.as_str(), "as" | "to") {
            return false;
        }
        if !tight && matches!(name.as_str(), "step" | "else") && !self.next_at_punct(Punctuation::LParen) {
            return false;
        }
        if !tight {
            self.error("expected the end of the statement after `.`");
        }
        true
    }

    fn parse_follows(&mut self, term: &Term, follows: &mut Vec<Spanned<Follow>>) {
        loop {
            let location = self.location();
            let follow = match self.token() {
                Token::Punct(Punctuation::Dot | Punctuation::TightDot)
                    if self.tokens.get(self.pos + 1).is_some_and(|t| matches!(&t.token, Token::Ident(name, _) if name == "proc" || name == "verb"))
                        && self.tokens.get(self.pos + 2).is_some_and(|t| matches!(t.token, Token::Punct(Punctuation::Slash))) =>
                {
                    self.advance(); // '.'
                    self.advance(); // proc/verb
                    self.advance(); // '/'
                    let Some(mut name) = self.take_shared_ident() else { self.error("expected a proc reference name"); break };
                    if name == "operator" {
                        if let Some(sym) = self.try_consume_operator_suffix(false) {
                            name = self.names.intern(&format!("operator{sym}"));
                        }
                    }
                    Follow::ProcReference(name)
                }
                Token::Punct(Punctuation::Dot | Punctuation::TightDot | Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon | Punctuation::SafeDot | Punctuation::SafeColon) => {
                    if self.ternary_depth > 0 && self.paren_depth == *self.ternary_bases.last().unwrap_or(&0) {
                        if self.at_punct(Punctuation::Colon) || self.at_punct(Punctuation::LeadingColon)
                            || (self.at_punct(Punctuation::CloseColon)
                                && (matches!(self.tokens.get(self.pos - 1).map(|t| &t.token), Some(Token::Punct(Punctuation::RParen)))
                                    || !self.later_top_level_colon()))
                        {
                            break;
                        }
                    }
                    let kind = match self.token() {
                        Token::Punct(Punctuation::Dot | Punctuation::TightDot) => PropertyAccessKind::Dot,
                        Token::Punct(Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon) => PropertyAccessKind::Colon,
                        Token::Punct(Punctuation::SafeDot) => PropertyAccessKind::SafeDot,
                        Token::Punct(Punctuation::SafeColon) => PropertyAccessKind::SafeColon,
                        _ => unreachable!(),
                    };
                    let dot_loc = self.location();
                    let dot_spaced = matches!(self.token(), Token::Punct(Punctuation::Dot));
                    self.advance();
                    if kind == PropertyAccessKind::Dot && self.dot_trails_name(term, follows, dot_loc, dot_spaced) {
                        if matches!(
                            self.token(),
                            Token::Punct(
                                Punctuation::LBracket
                                    | Punctuation::SafeLBracket
                                    | Punctuation::PlusPlus
                                    | Punctuation::MinusMinus
                            )
                        ) {
                            continue;
                        }
                        break;
                    }
                    if kind == PropertyAccessKind::Dot && follows.is_empty() && matches!(term, Term::Prefab(_)) {
                        self.error("expected the end of the statement after `.`");
                        break;
                    }
                    let Some(mut name) = self.take_shared_ident() else { self.error("expected a field or proc name"); break };
                    if name == "operator" {
                        if let Some(sym) = self.try_consume_operator_suffix(true) {
                            name = self.names.intern(&format!("operator{sym}"));
                        }
                    }
                    if self.at_punct(Punctuation::LParen) {
                        Follow::Call(kind, name, self.parse_arguments().into())
                    } else {
                        Follow::Field(kind, name)
                    }
                }
                Token::Punct(Punctuation::Scope) => {
                    self.advance();
                    let Some(mut name) = self.take_shared_ident() else { self.error("expected a static field name after `::`"); break };
                    if name == "operator" {
                        if let Some(sym) = self.try_consume_operator_suffix(true) {
                            name = self.names.intern(&format!("operator{sym}"));
                        }
                    }
                    if self.at_punct(Punctuation::LParen) {
                        let arguments = self.parse_arguments();
                        if follows.is_empty() && matches!(term, Term::Prefab(prefab) if prefab.vars.is_empty()) {
                            Follow::ProcReference(name)
                        } else {
                            Follow::Call(PropertyAccessKind::Scope, name, arguments.into())
                        }
                    } else {
                        if follows.is_empty() && matches!(term, Term::Ident(_) | Term::GlobalIdent(_)) {
                            self.has_relative_prefabs = true;
                        }
                        Follow::StaticField(name)
                    }
                }
                Token::Punct(Punctuation::LBracket | Punctuation::SafeLBracket) => {
                    let kind = if self.at_punct(Punctuation::SafeLBracket) { ListAccessKind::Safe } else { ListAccessKind::Normal };
                    self.advance();
                    let index = if self.at_punct(Punctuation::RBracket) { self.error("empty index"); null_expression() } else { self.parse_expression_inner() };
                    self.expect_punct(Punctuation::RBracket, "`]` after index");
                    Follow::Index(kind, Box::new(index))
                }
                Token::Punct(Punctuation::PlusPlus) => { self.advance(); Follow::Unary(UnaryOp::PostIncr) }
                Token::Punct(Punctuation::MinusMinus) => { self.advance(); Follow::Unary(UnaryOp::PostDecr) }
                _ => break,
            };
            follows.push(Spanned { location, elem: follow });
        }
    }

    pub(super) fn parse_arguments(&mut self) -> Box<[Expression]> {
        self.expect_punct(Punctuation::LParen, "`(`");
        self.parse_argument_list()
    }

    fn parse_argument_list(&mut self) -> Box<[Expression]> {
        self.paren_depth += 1;
        if self.consume_punct(Punctuation::RParen) {
            self.paren_depth -= 1;
            return Box::new([]);
        }
        let mut args = Vec::with_capacity(2);
        loop {
            if self.at_punct(Punctuation::Comma) {
                args.push(null_expression());
            } else if self.at_punct(Punctuation::RParen) {
                // A comma immediately before ')' is a trailing comma, not an
                // additional omitted argument.
                self.advance();
                break;
            } else {
                let uses_before = self.member_parameter_uses.len();
                let arg = self.parse_expression_inner();
                // Named arguments (`g(ckey = 1)`) and associative list keys (`list(ckey = 1)`)
                // use the bare LHS identifier as a key name, not as a reference to a member parameter.
                if let Expression::AssignOp { op: AssignOp::Assign, lhs, .. } = &arg {
                    if let Expression::Base { term, follow } = lhs.as_ref() {
                        if follow.is_empty() {
                            if let Term::Ident(name) = &term.elem {
                                if self.member_parameter_uses.len() > uses_before
                                    && self.member_parameters.iter().any(|(parameter, _)| parameter == name)
                                {
                                    self.member_parameter_uses.remove(uses_before);
                                }
                            }
                        }
                    }
                }
                args.push(arg);
                if self.at_punct(Punctuation::RParen) {
                    self.advance();
                    break;
                }
            }
            if self.consume_punct(Punctuation::Comma) {
                if self.consume_punct(Punctuation::RParen) {
                    break;
                }
                continue;
            }
            self.expect_punct(Punctuation::RParen, "`)` after arguments");
            break;
        }
        self.paren_depth -= 1;
        args.into_boxed_slice()
    }

    fn parse_new(&mut self) -> Term {
        if self.at_punct(Punctuation::LParen) {
            return Term::NewImplicit { args: Some(self.parse_arguments()) };
        }
        match self.token() {
            Token::Punct(Punctuation::Slash) => {
                self.advance();
                let prefab = self.parse_prefab(PathOp::Slash);
                let args = if self.at_punct(Punctuation::LParen) { Some(self.parse_arguments()) } else { None };
                Term::NewPrefab { prefab: Box::new(prefab), args }
            }
            Token::Punct(dot @ (Punctuation::Dot | Punctuation::TightDot)) => {
                let tight = *dot == Punctuation::TightDot;
                self.advance();
                if !self.at_relative_path(tight) {
                    let args = if self.at_punct(Punctuation::LParen) { Some(self.parse_arguments()) } else { None };
                    return Term::NewMiniExpr {
                        expr: Box::new(MiniExpr { ident: ".".into(), fields: Box::default() }),
                        args,
                    };
                }
                let prefab = self.parse_prefab(PathOp::Dot);
                let args = if self.at_punct(Punctuation::LParen) { Some(self.parse_arguments()) } else { None };
                Term::NewPrefab { prefab: Box::new(prefab), args }
            }
            Token::Punct(Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon) => {
                self.advance();
                let prefab = self.parse_prefab(PathOp::Colon);
                let args = if self.at_punct(Punctuation::LParen) { Some(self.parse_arguments()) } else { None };
                Term::NewPrefab { prefab: Box::new(prefab), args }
            }
            Token::Ident(_, _) => {
                let ident_loc = self.location();
                let ident = self.take_shared_ident().unwrap();
                self.record_member_parameter_use(&ident, ident_loc);
                let mut fields = Vec::new();
                loop {
                    if self.ternary_depth > 0 && self.paren_depth == *self.ternary_bases.last().unwrap_or(&0) {
                        if self.at_punct(Punctuation::Colon) || self.at_punct(Punctuation::LeadingColon)
                            || (self.at_punct(Punctuation::CloseColon) && !self.later_top_level_colon())
                        {
                            break;
                        }
                    }
                    let kind = match self.token() {
                        Token::Punct(Punctuation::Dot | Punctuation::TightDot) => PropertyAccessKind::Dot,
                        Token::Punct(Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon) => PropertyAccessKind::Colon,
                        Token::Punct(Punctuation::SafeDot) => PropertyAccessKind::SafeDot,
                        Token::Punct(Punctuation::SafeColon) => PropertyAccessKind::SafeColon,
                        Token::Punct(Punctuation::Scope) => PropertyAccessKind::Scope,
                        _ => break,
                    };
                    self.advance();
                    if kind == PropertyAccessKind::Dot
                        && matches!(self.tokens.get(self.pos - 2).map(|t| &t.token), Some(Token::Ident(_, false)))
                        && (self.at_punct(Punctuation::LParen) || self.expression_boundary())
                    {
                        break;
                    }
                    let Some(field) = self.take_shared_ident() else { self.error("expected a field in `new` type expression"); break };
                    fields.push(Field { kind, ident: field });
                }
                let args = if self.at_punct(Punctuation::LParen) { Some(self.parse_arguments()) } else { None };
                Term::NewMiniExpr { expr: Box::new(MiniExpr { ident, fields: fields.into_boxed_slice() }), args }
            }
            _ => Term::NewImplicit { args: None },
        }
    }

    /// Parse a type/proc path after its initial slash/dot/colon has been
    /// consumed. Optional prefab initializers are retained in source order.
    fn parse_prefab(&mut self, first: PathOp) -> Prefab {
        if first == PathOp::Slash {
            while self.at_punct(Punctuation::Slash) && matches!(self.next_token(), Token::Ident(_, _) | Token::Punct(Punctuation::Slash)) {
                self.advance();
            }
        }
        let mut path = Vec::new();
        if let Some((name, _)) = self.take_ident() {
            path.push((first, name));
        } else {
            self.error("expected a type path");
        }
        loop {
            if self.at_punct(Punctuation::Slash) && self.next_at_punct(Punctuation::Slash) {
                self.advance();
                continue;
            }
            if self.at_punct(Punctuation::Slash)
                && self.next_at_punct(Punctuation::TightDot)
                && self.tokens.get(self.pos + 2).is_some_and(|token| matches!(token.token, Token::Ident(_, _)))
            {
                self.advance();
                continue;
            }
            if self.at_punct(Punctuation::TightDot)
                && self.pos > 0
                && matches!(self.tokens.get(self.pos - 1).map(|t| &t.token), Some(Token::Ident(_, false)))
                && self.next_at_punct(Punctuation::Slash)
                && self.tokens.get(self.pos + 2).is_some_and(|token| matches!(token.token, Token::Ident(_, _)))
            {
                self.advance();
                continue;
            }
            if self.at_punct(Punctuation::Slash) && !matches!(self.next_token(), Token::Ident(_, _)) {
                self.advance();
                break;
            }
            if self.ternary_depth > 0 && self.paren_depth == *self.ternary_bases.last().unwrap_or(&0) {
                if self.at_punct(Punctuation::Colon) || self.at_punct(Punctuation::LeadingColon)
                    || (self.at_punct(Punctuation::CloseColon) && !self.later_top_level_colon())
                {
                    break;
                }
            }
            let op = match self.token() {
                Token::Punct(Punctuation::Slash) => PathOp::Slash,
                Token::Punct(Punctuation::TightDot)
                    if self.pos > 0
                        && matches!(
                            self.tokens.get(self.pos - 1).map(|t| &t.token),
                            Some(Token::Ident(_, false) | Token::Punct(Punctuation::Slash))
                        )
                        && self.tokens.get(self.pos + 1).is_some_and(|t| matches!(t.token, Token::Ident(_, _))) =>
                {
                    PathOp::Dot
                }
                Token::Punct(Punctuation::Colon | Punctuation::LeadingColon | Punctuation::CloseColon) => PathOp::Colon,
                _ => break,
            };
            // `::` is a static-field follow, not a type-path separator.
            if self.at_punct(Punctuation::Scope) { break; }
            self.advance();
            match self.take_ident() {
                Some((mut name, _)) => {
                    let after_proc = path.last().is_some_and(|(_, prev)| prev == "proc" || prev == "verb");
                    if after_proc && name == "operator" {
                        if let Some(sym) = self.try_consume_operator_suffix(false) {
                            name.push_str(sym);
                            path.push((op, name));
                            break;
                        }
                    }
                    path.push((op, name));
                }
                None => { self.error("expected a path component"); break; }
            }
        }
        if path.iter().any(|(op, _)| *op != PathOp::Slash) {
            self.has_relative_prefabs = true;
        }
        let vars = if self.consume_punct(Punctuation::LBrace) {
            let mut vars = Vec::new();
            while !self.at_punct(Punctuation::RBrace) && !matches!(self.token(), Token::Eof) {
                self.skip_separators();
                if self.consume_punct(Punctuation::RBrace) {
                    return Prefab { path: path.into_boxed_slice(), vars: vars.into_boxed_slice() };
                }
                let Some(name) = self.take_shared_ident() else { self.error("expected a prefab variable name"); break };
                self.expect_punct(Punctuation::Assign, "`=` after prefab variable");
                let value = self.parse_expression_inner();
                vars.push((name, value));
                self.consume_punct(Punctuation::Semicolon);
                self.consume_punct(Punctuation::Comma);
            }
            self.consume_punct(Punctuation::RBrace);
            vars.into_boxed_slice()
        } else {
            Box::new([])
        };
        Prefab { path: path.into_boxed_slice(), vars }
    }

    fn parse_interpolated_string(&mut self, lead: String) -> Term {
        let mut parts = Vec::new();
        // Each [...] is its own expression even inside a ternary arm.
        self.paren_depth += 1;
        loop {
            let expression = if matches!(self.token(), Token::InterpStringPart(_) | Token::InterpStringEnd(_)) {
                None
            } else {
                Some(self.parse_expression_inner())
            };
            match self.token() {
                Token::InterpStringPart(_) => {
                    let Token::InterpStringPart(text) = self.take_owned_token() else { unreachable!() };
                    parts.push((expression, text.into_boxed_str()));
                }
                Token::InterpStringEnd(_) => {
                    let Token::InterpStringEnd(text) = self.take_owned_token() else { unreachable!() };
                    parts.push((expression, text.into_boxed_str()));
                    break;
                }
                _ => {
                    self.error("unterminated interpolated string");
                    parts.push((expression, String::new().into_boxed_str()));
                    break;
                }
            }
        }
        self.paren_depth -= 1;
        Term::InterpString(lead.into(), parts.into_boxed_slice())
    }

    fn parse_pick(&mut self) -> Term {
        self.expect_punct(Punctuation::LParen, "`(` after pick");
        let mut choices = Vec::new();
        while !self.at_punct(Punctuation::RParen) && !matches!(self.token(), Token::Eof) {
            let first = self.parse_expression_inner();
            let (weight, value) = if self.consume_punct(Punctuation::Newline) || self.consume_punct(Punctuation::Semicolon) {
                (Some(first), self.parse_expression_inner())
            } else {
                (None, first)
            };
            choices.push((weight, value));
            if !self.consume_punct(Punctuation::Comma) { break; }
        }
        if choices.len() == 1 && choices[0].0.is_some() {
            self.error("expected more than one value in pick");
        }
        self.expect_punct(Punctuation::RParen, "`)` after pick");
        Term::Pick(choices.into_boxed_slice())
    }

    fn parse_external_call(&mut self) -> Term {
        let source = self.parse_arguments();
        let args = if self.at_punct(Punctuation::LParen) { self.parse_arguments() } else { self.error("expected external call arguments"); Box::new([]) };
        let mut source = Vec::from(source);
        let function = source.pop().map(Box::new).unwrap_or_else(|| Box::new(null_expression()));
        let library = if source.is_empty() { None } else { Some(Box::new(source.remove(0))) };
        Term::ExternalCall { library, function, args: args.into() }
    }

    fn parse_as_annotation(&mut self) {
        self.advance(); // `as`
        loop {
            if self.consume_punct(Punctuation::Slash) {
                if self.take_ident().is_none() {
                    self.error("expected a type path after `as`");
                    break;
                }
                while self.consume_punct(Punctuation::Slash) {
                    if self.take_ident().is_none() {
                        self.error("expected a type path component");
                        break;
                    }
                }
            } else if self.take_ident().is_none() {
                self.error("expected a type after `as`");
                break;
            }
            if !self.consume_punct(Punctuation::BitOr) {
                break;
            }
        }
    }

    pub(super) fn parse_as_input_type(&mut self) -> InputType {
        self.consume_ident("as");
        let parenthesized = self.consume_punct(Punctuation::LParen);
        if parenthesized && self.consume_punct(Punctuation::RParen) {
            return InputType::ANYTHING;
        }
        let mut result = InputType::empty();
        loop {
            match self.take_ident() {
                Some((name, _)) => {
                    let flag = input_type_flag(&name);
                    if flag.is_empty() && name != "null" {
                        self.error(format!("unknown input type `{name}`"));
                    }
                    result |= flag;
                }
                None => { self.error("expected an input type"); break; }
            }
            if !self.consume_punct(Punctuation::BitOr) { break; }
        }
        if parenthesized {
            self.expect_punct(Punctuation::RParen, "`)` after input type");
        }
        result
    }

    fn try_consume_operator_suffix(&mut self, require_call_paren: bool) -> Option<&'static str> {
        self.tokens.ensure(self.pos + 3);
        let (len, sym): (usize, &'static str) = if self.at_punct(Punctuation::LBracket)
            && self.next_at_punct(Punctuation::RBracket)
        {
            if self.tokens.get(self.pos + 2).is_some_and(|t| t.token == Token::Punct(Punctuation::Assign)) {
                (3, "[]=")
            } else {
                (2, "[]")
            }
        } else if let Token::String(StrLit::Cooked(s) | StrLit::Raw(s)) = self.token() {
            if s.is_empty() {
                (1, "\"\"")
            } else {
                return None;
            }
        } else if let Token::Punct(p) = self.token() {
            (1, operator_punctuation(*p)?)
        } else {
            return None;
        };
        if require_call_paren {
            self.tokens.ensure(self.pos + len);
            if !self.tokens.get(self.pos + len).is_some_and(|t| t.token == Token::Punct(Punctuation::LParen)) {
                return None;
            }
        }
        for _ in 0..len {
            self.advance();
        }
        Some(sym)
    }

    pub(super) fn expression_boundary(&self) -> bool {
        matches!(self.token(),
            Token::Eof | Token::InterpStringPart(_) | Token::InterpStringEnd(_) |
            Token::Punct(Punctuation::RParen | Punctuation::RBracket | Punctuation::RBrace |
                Punctuation::Comma | Punctuation::Semicolon | Punctuation::Newline))
    }
}

fn expr_is_bare_implied_type(mut expr: &Expression) -> bool {
    loop {
        match expr.as_term() {
            Some(Term::__IMPLIED_TYPE__) => return true,
            Some(Term::Expr(inner)) => expr = inner,
            _ => return false,
        }
    }
}

fn expr_is_bare_type_macro(mut expr: &Expression) -> bool {
    loop {
        match expr.as_term() {
            Some(Term::__TYPE__) => return true,
            Some(Term::Expr(inner)) => expr = inner,
            _ => return false,
        }
    }
}

fn expr_is_top_new_implicit(mut expr: &Expression) -> bool {
    loop {
        match expr.as_term() {
            Some(Term::NewImplicit { .. }) => return true,
            Some(Term::Expr(inner)) => expr = inner,
            _ => return false,
        }
    }
}

enum Infix {
    Binary(BinaryOp),
    Assign(AssignOp),
}

fn append_unary(operand: Expression, op: UnaryOp, location: Location) -> Expression {
    match operand {
        Expression::Base { term, mut follow } => {
            let mut updated = Vec::from(follow);
            updated.push(Spanned { location, elem: Follow::Unary(op) });
            follow = updated.into_boxed_slice();
            Expression::Base { term, follow }
        }
        other => Expression::Base {
            term: Box::new(Spanned { location, elem: Term::Expr(Box::new(other)) }),
            follow: Box::new([Spanned { location, elem: Follow::Unary(op) }]),
        },
    }
}

fn input_type_flag(name: &str) -> InputType {
    match name {
        "mob" => InputType::MOB,
        "obj" => InputType::OBJ,
        "text" => InputType::TEXT,
        "num" => InputType::NUM,
        "file" => InputType::FILE,
        "turf" => InputType::TURF,
        "key" => InputType::KEY,
        "null" => InputType::NULL,
        "area" => InputType::AREA,
        "icon" => InputType::ICON,
        "sound" => InputType::SOUND,
        "message" => InputType::MESSAGE,
        "anything" => InputType::ANYTHING,
        "password" => InputType::PASSWORD,
        "command_text" => InputType::COMMAND_TEXT,
        "color" => InputType::COLOR,
        "movable" => InputType::MOVABLE,
        "atom" => InputType::ATOM,
        "list" => InputType::LIST,
        _ => InputType::empty(),
    }
}
