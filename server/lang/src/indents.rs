//! Conversion of DM's physical indentation into parser block tokens.

use std::collections::VecDeque;

use crate::lexer::{LocatedToken, Punctuation, Token};
use crate::{Context, DMError, Location};

/// Removes source layout and emits braces and statement terminators.
///
/// A tab and a space each count as one indentation column. Explicit braces
/// update the same block depth as indentation, and newlines in parentheses
/// are continuation layout rather than statement boundaries. Only between a
/// weight and its value in `pick()` a newline remains, as it separates them.
pub struct IndentProcessor<'ctx, I> {
    context: &'ctx Context,
    inner: I,
    output: VecDeque<LocatedToken>,
    last_location: Location,
    newline_location: Option<Location>,
    line_columns: Option<usize>,
    joined: bool,
    comment_layout: bool,
    columns_per_level: Option<usize>,
    depth: usize,
    parentheses: usize,
    /// Parenthesis depths of open `pick()` calls, plus sentinels for nested braces,
    /// brackets, and string interpolations inside them.
    picks: Vec<usize>,
    previous: Previous,
    finished: bool,
}

impl<'ctx, I> IndentProcessor<'ctx, I>
where
    I: Iterator<Item = LocatedToken>,
{
    pub fn new<J: IntoIterator<Item = LocatedToken, IntoIter = I>>(
        context: &'ctx Context,
        inner: J,
    ) -> Self {
        Self {
            context,
            inner: inner.into_iter(),
            output: VecDeque::new(),
            last_location: Location::default(),
            newline_location: None,
            line_columns: None,
            joined: false,
            comment_layout: false,
            columns_per_level: None,
            depth: 0,
            parentheses: 0,
            picks: Vec::new(),
            previous: Previous::Other,
            finished: false,
        }
    }

    fn emit_at(&mut self, location: Location, token: Token) {
        self.output.push_back(LocatedToken::new(location, token));
    }

    fn emit_structure(&mut self, token: Token) {
        let location = self.newline_location.unwrap_or(self.last_location);
        self.emit_at(location, token);
    }

    fn emit_punctuation(&mut self, punctuation: Punctuation) {
        self.emit_structure(Token::Punct(punctuation));
    }

    fn set_depth(&mut self, depth: usize) {
        self.depth = depth;
        if depth == 0 {
            // A fresh outermost block establishes the next indentation unit.
            self.columns_per_level = None;
        }
    }

    fn begin_source_line(&mut self, columns: usize, joined: bool) {
        let previous = self.depth;
        let next = if columns == 0 {
            0
        } else if let Some(width) = self.columns_per_level {
            if columns % width != 0 {
                DMError::new(
                    self.last_location,
                    format!("inconsistent indentation: {columns} % {width} != 0"),
                )
                .register(self.context);
            }
            columns / width
        } else {
            self.columns_per_level = Some(columns);
            1
        };
        if next != previous || !joined {
            self.previous = Previous::Other;
        }
        self.set_depth(next);

        if next > previous {
            if next - previous > 1 {
                DMError::new(
                    self.last_location,
                    format!("inconsistent multiple indentation: {} > 1", next - previous),
                )
                .register(self.context);
            }
            for _ in previous..next {
                self.emit_punctuation(Punctuation::LBrace);
            }
        } else if next < previous {
            for _ in next..previous {
                self.emit_punctuation(Punctuation::RBrace);
            }
        } else if !joined {
            self.emit_punctuation(Punctuation::Semicolon);
        }
    }

    fn consume(&mut self, token: Token) -> Option<LocatedToken> {
        match token {
            Token::Punct(Punctuation::Newline) => {
                self.comment_layout = false;
                if self.parentheses == 0 {
                    self.line_columns = Some(0);
                }
                if self.previous == Previous::Pick {
                    self.previous = Previous::Other;
                }
                if self.newline_location.is_none() {
                    self.newline_location = Some(self.last_location);
                }
                return None;
            }
            Token::LineJoin => {
                if self.parentheses == 0 {
                    if self.line_columns.is_none() {
                        self.line_columns = Some(0);
                        self.joined = true;
                    }
                } else if self.newline_location.is_none() {
                    self.joined = true;
                }
                return None;
            }
            Token::Punct(Punctuation::Tab | Punctuation::Space) => {
                if self.comment_layout {
                    return None;
                }
                if let Some(columns) = &mut self.line_columns {
                    *columns += 1;
                }
                return None;
            }
            Token::DocComment(_) => {
                // Preserve the pending line indentation, but do not count
                // horizontal whitespace following the comment as indentation.
                self.comment_layout = true;
                return None;
            }
            _ => self.comment_layout = false,
        }

        // A physical brace controls its own line's block transition; applying
        // indentation as well would duplicate the opening or closing brace.
        if matches!(token, Token::Punct(Punctuation::LBrace | Punctuation::RBrace)) {
            self.line_columns = None;
        }
        let joined = std::mem::take(&mut self.joined);
        if let Some(columns) = self.line_columns.take() {
            self.begin_source_line(columns, joined);
        }
        if !joined && self.newline_location.is_some() && self.picks.last() == Some(&self.parentheses)
            && self.previous != Previous::Separator && !is_pick_separator(&token)
            && token != Token::Punct(Punctuation::RParen)
        {
            self.emit_punctuation(Punctuation::Newline);
        }

        match token {
            Token::Punct(Punctuation::LBrace) => {
                if self.depth == 0 {
                    self.columns_per_level = Some(1);
                }
                self.depth += 1;
                if !self.picks.is_empty() { self.picks.push(IN_BRACES); }
            }
            Token::Punct(Punctuation::RBrace) => {
                self.picks.pop_if(|depth| *depth == IN_BRACES);
                if self.depth == 0 {
                    DMError::new(self.last_location, "unmatched right brace").register(self.context);
                } else {
                    let depth = self.depth - 1;
                    self.set_depth(depth);
                }
            }
            Token::Punct(Punctuation::LBracket | Punctuation::SafeLBracket) => {
                if !self.picks.is_empty() { self.picks.push(IN_BRACKETS); }
            }
            Token::Punct(Punctuation::RBracket) => {
                self.picks.pop_if(|depth| *depth == IN_BRACKETS);
            }
            Token::InterpStringBegin(_) => {
                if !self.picks.is_empty() { self.picks.push(IN_INTERP); }
            }
            Token::InterpStringEnd(_) => {
                self.picks.pop_if(|depth| *depth == IN_INTERP);
            }
            Token::Punct(Punctuation::LParen) => {
                self.parentheses += 1;
                if self.previous == Previous::Pick { self.picks.push(self.parentheses); }
            }
            Token::Punct(Punctuation::RParen) => {
                self.picks.pop_if(|depth| *depth == self.parentheses);
                self.parentheses = self.parentheses.saturating_sub(1);
            }
            _ => {}
        }

        self.previous = match &token {
            Token::Ident(name, _) if name == "pick" && self.previous != Previous::Qualifier => Previous::Pick,
            token if is_pick_separator(token) => Previous::Separator,
            // A line may also end after the `:` of a conditional (including CloseColon before a comment)
            Token::Punct(Punctuation::LParen | Punctuation::Colon | Punctuation::CloseColon) => Previous::Separator,
            Token::Punct(
                Punctuation::Dot
                | Punctuation::TightDot
                | Punctuation::Scope
                | Punctuation::SafeDot
                | Punctuation::SafeColon,
            ) => Previous::Qualifier,
            _ => Previous::Other,
        };
        self.newline_location = None;
        let token = LocatedToken::new(self.last_location, token);
        if self.output.is_empty() {
            Some(token)
        } else {
            self.output.push_back(token);
            self.output.pop_front()
        }
    }

    fn finish(&mut self) {
        self.emit_at(self.last_location, Token::Punct(Punctuation::Semicolon));
        for _ in 0..self.depth {
            self.emit_at(self.last_location, Token::Punct(Punctuation::RBrace));
        }
        self.set_depth(0);
        self.finished = true;
    }
}

const IN_BRACES: usize = usize::MAX;
const IN_BRACKETS: usize = usize::MAX - 1;
const IN_INTERP: usize = usize::MAX - 2;

#[derive(Clone, Copy, PartialEq)]
enum Previous {
    Pick,
    Qualifier,
    Separator,
    Other,
}

fn is_pick_separator(token: &Token) -> bool {
    matches!(token, Token::Punct(Punctuation::Comma | Punctuation::Semicolon))
}

impl<I> Iterator for IndentProcessor<'_, I>
where
    I: Iterator<Item = LocatedToken>,
{
    type Item = LocatedToken;

    fn next(&mut self) -> Option<LocatedToken> {
        loop {
            if let Some(token) = self.output.pop_front() {
                return Some(token);
            }
            if self.finished {
                return None;
            }
            match self.inner.next() {
                Some(located) if matches!(located.token, Token::Pragma(_)) => {
                    return Some(located);
                }
                Some(located) => {
                    self.last_location = located.location;
                    if let Some(token) = self.consume(located.token) { return Some(token); }
                }
                None => self.finish(),
            }
        }
    }
}
