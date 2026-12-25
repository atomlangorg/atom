/*
 * Copyright 2026 George Elsham
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

use std::{fmt, iter, ops::Range};

use logos::{FilterResult, Lexer, Logos};

/// Lexes `src` into tokens and their spans. Input that isn't a token becomes
/// `Token::Error`. The path after a `use` is a single `Token::Path`.
pub fn tokens(src: &str) -> impl Iterator<Item = (Token<'_>, Range<usize>)> {
    let mut lex = Token::lexer(src);
    let mut after_use = false;
    iter::from_fn(move || {
        if std::mem::take(&mut after_use)
            && let Some(path) = path(&mut lex)
        {
            return Some(path);
        }
        let tok = lex.next()?.unwrap_or_else(Token::Error);
        after_use = tok == Token::Use;
        let mut span = lex.span();
        if tok == Token::Error(LexError::UnclosedComment) {
            // The rest of the source is in the comment, so only its opening
            // `/*` says where it is.
            span.end = span.start + "/*".len();
        }
        Some((tok, span))
    })
}

/// Lexes the path after a `use`, which has just been lexed, if there's one
/// on the same line. Like any token, it can come after spaces and comments.
/// Paths can't contain them, so it ends at the first one, or at the end of
/// the line.
fn path<'src>(lex: &mut Lexer<'src, Token<'src>>) -> Option<(Token<'src>, Range<usize>)> {
    let rest = lex.remainder();
    let mut start = 0;
    loop {
        let after_spaces = rest[start..].trim_start_matches([' ', '\t', '\r', '\x0c']);
        start = rest.len() - after_spaces.len();
        match after_spaces.strip_prefix("/*").and_then(block_comment_len) {
            Some(len) if !after_spaces[..2 + len].contains('\n') => start += 2 + len,
            _ => break,
        }
    }
    let path = &rest[start..];
    let len = path
        .char_indices()
        .find(|&(index, c)| {
            c.is_whitespace() || path[index..].starts_with("/*") || path[index..].starts_with("//")
        })
        .map_or(path.len(), |(index, _)| index);
    if len == 0 {
        return None;
    }
    let offset = lex.span().end + start;
    lex.bump(start + len);
    Some((Token::Path(&path[..len]), offset..offset + len))
}

/// Why some input isn't a token.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum LexError {
    /// A character that no token starts with. It's the default since it's what
    /// Logos gives when nothing matches.
    #[default]
    UnknownCharacter,
    /// An integer literal that's bigger than `IntU64`'s largest value.
    IntTooBig,
    /// A `/*` with no matching `*/`. The comment hides the rest of the source,
    /// so this is always the last token.
    UnclosedComment,
}

#[derive(Logos, Debug, Clone, PartialEq, Eq, Hash)]
#[logos(error = LexError)]
#[logos(skip r"[ \t\r\f]+")]
// Line comments run to the end of the line. The newline is kept, so a
// comment never hides the end of a statement. Block comments are handled by
// `block_comment`.
#[logos(skip(r"//[^\n]*", allow_greedy = true))]
pub enum Token<'src> {
    /// Produced for any input that isn't a token, so that lexing can continue
    /// and every error is reported with its span.
    Error(LexError),

    /// Big enough for any integer type's largest value. Negative literals
    /// are a `-` before one of these.
    #[regex(r"[0-9]+", |lex| lex.slice().parse::<u64>().map_err(|_| LexError::IntTooBig))]
    Int(u64),

    #[token("true", |_| true)]
    #[token("false", |_| false)]
    Bool(bool),

    #[token("let")]
    Let,
    #[token("var")]
    Var,
    #[token("if")]
    If,
    #[token("else")]
    Else,
    #[token("require")]
    Require,
    #[token("fn")]
    Fn,
    #[token("return")]
    Return,
    #[token("loop")]
    Loop,
    #[token("break")]
    Break,
    #[token("continue")]
    Continue,
    #[token("group")]
    Group,
    #[token("choice")]
    Choice,
    #[token("match")]
    Match,
    #[token("primitive")]
    Primitive,
    #[token("alias")]
    Alias,
    #[token("use")]
    Use,
    #[token("impl")]
    Impl,
    #[token("trait")]
    Trait,
    #[token("static")]
    Static,
    /// Before `fn`, a method that consumes the value it's called on, and
    /// before a parameter's type, a parameter that consumes its argument.
    #[token("consuming")]
    Consuming,
    /// Before a method's return type, what it returns is part of the value
    /// it's called on, which it borrows.
    #[token("borrowing")]
    Borrowing,
    /// Before a `consuming fn`'s return type, or one element of it, what it
    /// returns holds everything it consumed.
    #[token("keeping")]
    Keeping,
    /// The value a method was called on, inside an `impl`.
    #[token("self")]
    SelfValue,
    /// The type of the `impl` it's in.
    #[token("Self")]
    SelfType,

    #[regex(r"[A-Za-z_][A-Za-z0-9_]*")]
    Ident(&'src str),
    /// The path after `use`, such as `./dir/other` or `/dir/`, which is lexed
    /// by `tokens` as one token.
    Path(&'src str),

    #[token("+")]
    Plus,
    #[token("-")]
    Minus,
    #[token("*")]
    Star,
    #[token("/")]
    Slash,
    #[token("%")]
    Percent,
    #[token("!")]
    Bang,
    /// After a value, the assume operator, as in `option!!`, or before one,
    /// two `!`s.
    #[token("!!")]
    BangBang,
    /// Before a trait in an `impl`, as in `impl List with ~Copy {}`, opts
    /// the type out of it.
    #[token("~")]
    Tilde,
    #[token("&")]
    Amp,
    #[token("|")]
    Pipe,
    #[token(".&")]
    DotAmp,
    #[token(".|")]
    DotPipe,
    #[token(".^")]
    DotCaret,
    #[token(".!")]
    DotBang,
    #[token(".<")]
    DotLt,
    #[token(".>")]
    DotGt,
    #[token(":")]
    Colon,
    /// Separates a file from a name declared in it, as in `other::f`.
    #[token("::")]
    ColonColon,
    #[token(",")]
    Comma,
    #[token(".")]
    Dot,
    #[token("->")]
    Arrow,
    /// Separates an option in a `match` from its block.
    #[token("=>")]
    FatArrow,
    /// Marks a parameter as having no label. Not a valid identifier.
    #[token("_", priority = 3)]
    Underscore,
    #[token("=")]
    Eq,
    #[token("==")]
    EqEq,
    #[token("!=")]
    BangEq,
    #[token("<")]
    Lt,
    #[token("<=")]
    LtEq,
    #[token(">")]
    Gt,
    #[token(">=")]
    GtEq,
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,
    /// Starts an array, as in `[1, 2, 3]`.
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,

    /// Statements are terminated by newlines, including those inside a block
    /// comment.
    #[token("\n")]
    #[token("/*", block_comment)]
    Newline,
}

/// Skips the rest of a `/* ... */` comment, whose opening `/*` has just been
/// lexed. Block comments nest, so `/* /* */ */` is a single comment.
///
/// A comment spanning more than one line becomes a newline, so like a line
/// comment, it never hides the end of a statement. A comment that is never
/// closed is an error.
fn block_comment<'src>(lex: &mut Lexer<'src, Token<'src>>) -> FilterResult<(), LexError> {
    let Some(len) = block_comment_len(lex.remainder()) else {
        lex.bump(lex.remainder().len());
        return FilterResult::Error(LexError::UnclosedComment);
    };
    lex.bump(len);
    if lex.slice().contains('\n') {
        FilterResult::Emit(())
    } else {
        FilterResult::Skip
    }
}

/// The length of the rest of a `/* ... */` comment after its opening `/*`,
/// which is `rest` up to and including its closing `*/`, or `None` if it's
/// never closed.
fn block_comment_len(rest: &str) -> Option<usize> {
    let rest = rest.as_bytes();
    let mut depth = 1;
    let mut i = 0;
    while i < rest.len() {
        match &rest[i..] {
            [b'/', b'*', ..] => {
                depth += 1;
                i += 2;
            }
            [b'*', b'/', ..] => {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => i += 1,
        }
    }
    None
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::UnknownCharacter => write!(f, "unknown character"),
            Self::IntTooBig => write!(f, "this integer is too big for any integer type"),
            Self::UnclosedComment => write!(f, "this comment is never closed with `*/`"),
        }
    }
}

impl fmt::Display for Token<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Error(_) => write!(f, "<error>"),
            Self::Int(n) => write!(f, "{n}"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Let => write!(f, "let"),
            Self::Var => write!(f, "var"),
            Self::If => write!(f, "if"),
            Self::Else => write!(f, "else"),
            Self::Require => write!(f, "require"),
            Self::Fn => write!(f, "fn"),
            Self::Return => write!(f, "return"),
            Self::Loop => write!(f, "loop"),
            Self::Break => write!(f, "break"),
            Self::Continue => write!(f, "continue"),
            Self::Group => write!(f, "group"),
            Self::Choice => write!(f, "choice"),
            Self::Match => write!(f, "match"),
            Self::Primitive => write!(f, "primitive"),
            Self::Alias => write!(f, "alias"),
            Self::Use => write!(f, "use"),
            Self::Impl => write!(f, "impl"),
            Self::Trait => write!(f, "trait"),
            Self::Static => write!(f, "static"),
            Self::Consuming => write!(f, "consuming"),
            Self::Borrowing => write!(f, "borrowing"),
            Self::Keeping => write!(f, "keeping"),
            Self::SelfValue => write!(f, "self"),
            Self::SelfType => write!(f, "Self"),
            Self::Ident(name) | Self::Path(name) => write!(f, "{name}"),
            Self::Plus => write!(f, "+"),
            Self::Minus => write!(f, "-"),
            Self::Star => write!(f, "*"),
            Self::Slash => write!(f, "/"),
            Self::Percent => write!(f, "%"),
            Self::Bang => write!(f, "!"),
            Self::BangBang => write!(f, "!!"),
            Self::Tilde => write!(f, "~"),
            Self::Amp => write!(f, "&"),
            Self::Pipe => write!(f, "|"),
            Self::DotAmp => write!(f, ".&"),
            Self::DotPipe => write!(f, ".|"),
            Self::DotCaret => write!(f, ".^"),
            Self::DotBang => write!(f, ".!"),
            Self::DotLt => write!(f, ".<"),
            Self::DotGt => write!(f, ".>"),
            Self::Colon => write!(f, ":"),
            Self::ColonColon => write!(f, "::"),
            Self::Comma => write!(f, ","),
            Self::Dot => write!(f, "."),
            Self::Arrow => write!(f, "->"),
            Self::FatArrow => write!(f, "=>"),
            Self::Underscore => write!(f, "_"),
            Self::Eq => write!(f, "="),
            Self::EqEq => write!(f, "=="),
            Self::BangEq => write!(f, "!="),
            Self::Lt => write!(f, "<"),
            Self::LtEq => write!(f, "<="),
            Self::Gt => write!(f, ">"),
            Self::GtEq => write!(f, ">="),
            Self::LParen => write!(f, "("),
            Self::RParen => write!(f, ")"),
            Self::LBrace => write!(f, "{{"),
            Self::RBrace => write!(f, "}}"),
            Self::LBracket => write!(f, "["),
            Self::RBracket => write!(f, "]"),
            Self::Newline => write!(f, "<newline>"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex(src: &str) -> Vec<Token<'_>> {
        tokens(src).map(|(tok, _)| tok).collect()
    }

    #[test]
    fn lexes_assignment() {
        assert_eq!(
            lex("x = 1 + 23 - y\n"),
            vec![
                Token::Ident("x"),
                Token::Eq,
                Token::Int(1),
                Token::Plus,
                Token::Int(23),
                Token::Minus,
                Token::Ident("y"),
                Token::Newline,
            ]
        );
    }

    #[test]
    fn lexes_operators() {
        assert_eq!(
            lex("+-*/%!&|"),
            vec![
                Token::Plus,
                Token::Minus,
                Token::Star,
                Token::Slash,
                Token::Percent,
                Token::Bang,
                Token::Amp,
                Token::Pipe,
            ]
        );
    }

    #[test]
    fn lexes_comparisons() {
        assert_eq!(
            lex("a == b != c"),
            vec![
                Token::Ident("a"),
                Token::EqEq,
                Token::Ident("b"),
                Token::BangEq,
                Token::Ident("c"),
            ]
        );
        assert_eq!(
            lex("a < b <= c > d >= e"),
            vec![
                Token::Ident("a"),
                Token::Lt,
                Token::Ident("b"),
                Token::LtEq,
                Token::Ident("c"),
                Token::Gt,
                Token::Ident("d"),
                Token::GtEq,
                Token::Ident("e"),
            ]
        );
    }

    #[test]
    fn comparisons_take_the_longest_match() {
        assert_eq!(
            lex("= === != ! ="),
            vec![
                Token::Eq,
                Token::EqEq,
                Token::Eq,
                Token::BangEq,
                Token::Bang,
                Token::Eq,
            ]
        );
        assert_eq!(
            lex("a!!==b!!!=c!!!d"),
            vec![
                Token::Ident("a"),
                Token::BangBang,
                Token::EqEq,
                Token::Ident("b"),
                Token::BangBang,
                Token::BangEq,
                Token::Ident("c"),
                Token::BangBang,
                Token::Bang,
                Token::Ident("d"),
            ]
        );
        assert_eq!(
            lex("<== < = >== > = => ->"),
            vec![
                Token::LtEq,
                Token::Eq,
                Token::Lt,
                Token::Eq,
                Token::GtEq,
                Token::Eq,
                Token::Gt,
                Token::Eq,
                Token::FatArrow,
                Token::Arrow,
            ]
        );
    }

    #[test]
    fn lexes_bitwise_operators() {
        assert_eq!(
            lex("a .& b .| c .^ .!d .< e .> f"),
            vec![
                Token::Ident("a"),
                Token::DotAmp,
                Token::Ident("b"),
                Token::DotPipe,
                Token::Ident("c"),
                Token::DotCaret,
                Token::DotBang,
                Token::Ident("d"),
                Token::DotLt,
                Token::Ident("e"),
                Token::DotGt,
                Token::Ident("f"),
            ]
        );
    }

    #[test]
    fn bitwise_operators_are_not_fields_or_comparisons() {
        assert_eq!(
            lex("a.b . & a.&b .<= .>= . < .!= . !"),
            vec![
                Token::Ident("a"),
                Token::Dot,
                Token::Ident("b"),
                Token::Dot,
                Token::Amp,
                Token::Ident("a"),
                Token::DotAmp,
                Token::Ident("b"),
                Token::DotLt,
                Token::Eq,
                Token::DotGt,
                Token::Eq,
                Token::Dot,
                Token::Lt,
                Token::DotBang,
                Token::Eq,
                Token::Dot,
                Token::Bang,
            ]
        );
    }

    #[test]
    fn trait_is_a_keyword_but_with_is_not() {
        assert_eq!(
            lex("trait traits with"),
            vec![Token::Trait, Token::Ident("traits"), Token::Ident("with")]
        );
    }

    #[test]
    fn self_type_is_a_keyword() {
        assert_eq!(
            lex("Self self Selfish selfish"),
            vec![
                Token::SelfType,
                Token::SelfValue,
                Token::Ident("Selfish"),
                Token::Ident("selfish"),
            ]
        );
    }

    #[test]
    fn keywords_are_not_prefixes() {
        assert_eq!(
            lex("let letter _let var variable true truth false falsey"),
            vec![
                Token::Let,
                Token::Ident("letter"),
                Token::Ident("_let"),
                Token::Var,
                Token::Ident("variable"),
                Token::Bool(true),
                Token::Ident("truth"),
                Token::Bool(false),
                Token::Ident("falsey"),
            ]
        );
        assert_eq!(
            lex("if iffy else elsewhere"),
            vec![
                Token::If,
                Token::Ident("iffy"),
                Token::Else,
                Token::Ident("elsewhere"),
            ]
        );
        assert_eq!(
            lex("require required"),
            vec![Token::Require, Token::Ident("required")]
        );
        assert_eq!(
            lex("loop looped break breaks continue continued"),
            vec![
                Token::Loop,
                Token::Ident("looped"),
                Token::Break,
                Token::Ident("breaks"),
                Token::Continue,
                Token::Ident("continued"),
            ]
        );
    }

    #[test]
    fn lexes_type_annotation() {
        assert_eq!(
            lex("let x: Int"),
            vec![
                Token::Let,
                Token::Ident("x"),
                Token::Colon,
                Token::Ident("Int"),
            ]
        );
    }

    #[test]
    fn lexes_function() {
        assert_eq!(
            lex("fn add(to value: Int, _ b: Int) -> Int { return value }"),
            vec![
                Token::Fn,
                Token::Ident("add"),
                Token::LParen,
                Token::Ident("to"),
                Token::Ident("value"),
                Token::Colon,
                Token::Ident("Int"),
                Token::Comma,
                Token::Underscore,
                Token::Ident("b"),
                Token::Colon,
                Token::Ident("Int"),
                Token::RParen,
                Token::Arrow,
                Token::Ident("Int"),
                Token::LBrace,
                Token::Return,
                Token::Ident("value"),
                Token::RBrace,
            ]
        );
    }

    #[test]
    fn lexes_group() {
        assert_eq!(
            lex("group User { age: Int }"),
            vec![
                Token::Group,
                Token::Ident("User"),
                Token::LBrace,
                Token::Ident("age"),
                Token::Colon,
                Token::Ident("Int"),
                Token::RBrace,
            ]
        );
    }

    #[test]
    fn lexes_choice() {
        assert_eq!(
            lex("choice Shape { circle: Int } choices"),
            vec![
                Token::Choice,
                Token::Ident("Shape"),
                Token::LBrace,
                Token::Ident("circle"),
                Token::Colon,
                Token::Ident("Int"),
                Token::RBrace,
                Token::Ident("choices"),
            ]
        );
    }

    #[test]
    fn lexes_match() {
        assert_eq!(
            lex("match s { Shape.circle(let r) => {} } matches =>="),
            vec![
                Token::Match,
                Token::Ident("s"),
                Token::LBrace,
                Token::Ident("Shape"),
                Token::Dot,
                Token::Ident("circle"),
                Token::LParen,
                Token::Let,
                Token::Ident("r"),
                Token::RParen,
                Token::FatArrow,
                Token::LBrace,
                Token::RBrace,
                Token::RBrace,
                Token::Ident("matches"),
                Token::FatArrow,
                Token::Eq,
            ]
        );
    }

    #[test]
    fn lexes_primitive() {
        assert_eq!(
            lex("primitive Int primitives"),
            vec![
                Token::Primitive,
                Token::Ident("Int"),
                Token::Ident("primitives"),
            ]
        );
    }

    #[test]
    fn lexes_alias() {
        assert_eq!(
            lex("alias ID = Int aliases"),
            vec![
                Token::Alias,
                Token::Ident("ID"),
                Token::Eq,
                Token::Ident("Int"),
                Token::Ident("aliases"),
            ]
        );
    }

    #[test]
    fn lexes_impl() {
        assert_eq!(
            lex("impl User { self.f() } implement selfish"),
            vec![
                Token::Impl,
                Token::Ident("User"),
                Token::LBrace,
                Token::SelfValue,
                Token::Dot,
                Token::Ident("f"),
                Token::LParen,
                Token::RParen,
                Token::RBrace,
                Token::Ident("implement"),
                Token::Ident("selfish"),
            ]
        );
    }

    #[test]
    fn lexes_ownership_modifiers_and_opting_out() {
        assert_eq!(
            lex("consuming fn consumingly borrowing borrowingly keeping with ~Copy !~"),
            vec![
                Token::Consuming,
                Token::Fn,
                Token::Ident("consumingly"),
                Token::Borrowing,
                Token::Ident("borrowingly"),
                Token::Keeping,
                Token::Ident("with"),
                Token::Tilde,
                Token::Ident("Copy"),
                Token::Bang,
                Token::Tilde,
            ]
        );
    }

    #[test]
    fn lexes_use_paths() {
        // As one token each, up to the first space or comment.
        assert_eq!(
            lex("use ./dir/other\nuse /main as m\nuse ../a.b/ c"),
            vec![
                Token::Use,
                Token::Path("./dir/other"),
                Token::Newline,
                Token::Use,
                Token::Path("/main"),
                Token::Ident("as"),
                Token::Ident("m"),
                Token::Newline,
                Token::Use,
                Token::Path("../a.b/"),
                Token::Ident("c"),
            ]
        );
        assert_eq!(
            tokens("use  /a").map(|(_, span)| span).collect::<Vec<_>>(),
            [0..3, 5..7]
        );
        // Only after `use`.
        assert_eq!(
            lex("a/b\nuse\n/b"),
            vec![
                Token::Ident("a"),
                Token::Slash,
                Token::Ident("b"),
                Token::Newline,
                Token::Use,
                Token::Newline,
                Token::Slash,
                Token::Ident("b"),
            ]
        );
    }

    #[test]
    fn lexes_qualified_names() {
        assert_eq!(
            lex("other::f() / other::Int"),
            vec![
                Token::Ident("other"),
                Token::ColonColon,
                Token::Ident("f"),
                Token::LParen,
                Token::RParen,
                Token::Slash,
                Token::Ident("other"),
                Token::ColonColon,
                Token::Ident("Int"),
            ]
        );
        // A label followed by a space and a colon is not `::`.
        assert_eq!(
            lex("a: :b::"),
            vec![
                Token::Ident("a"),
                Token::Colon,
                Token::Colon,
                Token::Ident("b"),
                Token::ColonColon,
            ]
        );
    }

    #[test]
    fn underscore_alone_is_not_an_identifier() {
        assert_eq!(
            lex("_ _a a_ __"),
            vec![
                Token::Underscore,
                Token::Ident("_a"),
                Token::Ident("a_"),
                Token::Ident("__"),
            ]
        );
    }

    #[test]
    fn arrow_is_not_minus() {
        assert_eq!(
            lex("a->b a - >"),
            vec![
                Token::Ident("a"),
                Token::Arrow,
                Token::Ident("b"),
                Token::Ident("a"),
                Token::Minus,
                Token::Gt,
            ]
        );
        assert_eq!(
            lex("fnord returned grouping user struct"),
            vec![
                Token::Ident("fnord"),
                Token::Ident("returned"),
                Token::Ident("grouping"),
                Token::Ident("user"),
                Token::Ident("struct"),
            ]
        );
    }

    #[test]
    fn lexes_braces() {
        assert_eq!(
            lex("if x {}"),
            vec![Token::If, Token::Ident("x"), Token::LBrace, Token::RBrace]
        );
    }

    #[test]
    fn lexes_square_brackets() {
        assert_eq!(
            lex("[1, x]"),
            vec![
                Token::LBracket,
                Token::Int(1),
                Token::Comma,
                Token::Ident("x"),
                Token::RBracket,
            ]
        );
    }

    #[test]
    fn unknown_characters_are_errors() {
        assert_eq!(
            lex("1 $ 2"),
            vec![
                Token::Int(1),
                Token::Error(LexError::UnknownCharacter),
                Token::Int(2)
            ]
        );
    }

    #[test]
    fn overflowing_integers_are_errors() {
        assert_eq!(lex("18446744073709551615"), vec![Token::Int(u64::MAX)]);
        assert_eq!(
            lex("18446744073709551616 1"),
            vec![Token::Error(LexError::IntTooBig), Token::Int(1)]
        );
    }

    #[test]
    fn skips_comments_but_keeps_newlines() {
        assert_eq!(
            lex("x = 1 // set x\n// whole line\ny"),
            vec![
                Token::Ident("x"),
                Token::Eq,
                Token::Int(1),
                Token::Newline,
                Token::Newline,
                Token::Ident("y"),
            ]
        );
    }

    #[test]
    fn comments_can_contain_anything() {
        assert_eq!(lex("// let x = $ { // \"//"), vec![]);
        assert_eq!(lex("1//2"), vec![Token::Int(1)]);
    }

    #[test]
    fn skips_block_comments() {
        assert_eq!(
            lex("x /* a comment */ = /**/ 1 /* // */"),
            vec![Token::Ident("x"), Token::Eq, Token::Int(1)]
        );
        assert_eq!(lex("/* let x = $ { \" */"), vec![]);
    }

    #[test]
    fn block_comments_nest() {
        assert_eq!(lex("/* /* */ */ x"), vec![Token::Ident("x")]);
        assert_eq!(
            lex("1 /* a /* b /* c */ b */ a */ 2"),
            vec![Token::Int(1), Token::Int(2)]
        );
        // Each `/*` needs its own `*/`.
        assert_eq!(
            lex("/* /* */ x"),
            vec![Token::Error(LexError::UnclosedComment)]
        );
    }

    #[test]
    fn multi_line_block_comments_are_newlines() {
        assert_eq!(
            lex("x = 1 /* one\ntwo\nthree */ y"),
            vec![
                Token::Ident("x"),
                Token::Eq,
                Token::Int(1),
                Token::Newline,
                Token::Ident("y"),
            ]
        );
    }

    #[test]
    fn unclosed_block_comments_are_errors() {
        // Only the opening `/*` is in its span.
        assert_eq!(
            tokens("1 /* never\nclosed").collect::<Vec<_>>(),
            vec![
                (Token::Int(1), 0..1),
                (Token::Error(LexError::UnclosedComment), 2..4)
            ]
        );
        assert_eq!(lex("/*/"), vec![Token::Error(LexError::UnclosedComment)]);
    }

    #[test]
    fn comment_markers_inside_line_comments_are_ignored() {
        assert_eq!(
            lex("// /* not a block comment\nx"),
            vec![Token::Newline, Token::Ident("x"),]
        );
    }

    #[test]
    fn stray_comment_close_is_not_a_comment() {
        assert_eq!(lex("*/"), vec![Token::Star, Token::Slash]);
    }

    #[test]
    fn single_slash_is_still_division() {
        assert_eq!(
            lex("4 / 2 / 1"),
            vec![
                Token::Int(4),
                Token::Slash,
                Token::Int(2),
                Token::Slash,
                Token::Int(1),
            ]
        );
    }

    #[test]
    fn slash_star_is_always_a_comment() {
        assert_eq!(
            lex("use ./a/* note */"),
            vec![Token::Use, Token::Path("./a")]
        );
        assert_eq!(
            lex("use /* note */ ./a"),
            vec![Token::Use, Token::Path("./a")]
        );
        assert_eq!(
            lex("use /* note\n */ ./a"),
            vec![
                Token::Use,
                Token::Newline,
                Token::Dot,
                Token::Slash,
                Token::Ident("a")
            ]
        );
        assert_eq!(
            lex("x = a/* note */\nuser /* note */"),
            vec![
                Token::Ident("x"),
                Token::Eq,
                Token::Ident("a"),
                Token::Newline,
                Token::Ident("user"),
            ]
        );
        assert_eq!(lex("/* use ./a */"), vec![]);
        assert_eq!(
            lex("use ./a/*"),
            vec![
                Token::Use,
                Token::Path("./a"),
                Token::Error(LexError::UnclosedComment)
            ]
        );
    }
}
