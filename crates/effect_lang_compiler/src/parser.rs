//! Builds the syntax tree from tokens.
//!
//! Newlines end statements. Inside `(…)`, `[…]` and object literals they are ignored; a block
//! makes them significant again. See the lexical rules in `docs/language.md`.

use crate::ast::*;
use crate::diagnostics::{Diagnostic, MISPLACED, PResult, REMOVED, RESERVED, SCHEMA, SYNTAX};
use crate::scanner::{Token, TokenKind, loose_equalities, template_parts, tokenize};

/// Names that cannot be bound by user code.
pub const RESERVED_WORDS: &[&str] = &[
    "fn", "error", "struct", "enum", "service", "layer", "match", "scope", "defer", "release",
    "par", "is", "not", "throws", "uses", "panic", "each",
];

const ASSERTION: &str = "Type assertions are not part of the language; annotate a declaration \
     (const x: T = …), check with 'satisfies', or decode the value with a schema";

/// Members of every `error` that a getter cannot replace; `message` can.
const ERROR_MEMBERS: &[&str] = &[
    "_tag", "name", "stack", "cause", "pipe", "toJSON", "toString", "asEffect",
];

const ASSIGN_OPS: &[&str] = &[
    "=", "+=", "-=", "*=", "/=", "%=", "**=", "<<=", ">>=", ">>>=", "&=", "|=", "^=", "&&=", "||=",
    "??=",
];

const PRIMITIVES: &[&str] = &[
    "string",
    "number",
    "boolean",
    "bigint",
    "unknown",
    "null",
    "undefined",
    "Date",
    "URL",
];

pub struct Parser<'a> {
    src: &'a str,
    toks: Vec<Token>,
    pos: usize,
    nl: Vec<bool>,
    pub diags: Vec<Diagnostic>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TypeCtx {
    Normal,
    /// The return type of an arrow function: a parenthesized type followed by `=>` ends there.
    ArrowReturn,
}

fn span_of(t: &Token) -> Span {
    Span::new(t.start, t.end)
}

fn syntax(message: impl Into<String>, span: Span) -> Diagnostic {
    Diagnostic::new(SYNTAX, message, span.start, span.end)
}

pub fn parse_module(src: &str) -> (Module, Vec<Diagnostic>) {
    let toks = match tokenize(src, 0, src.len()) {
        Ok(t) => t,
        Err(d) => {
            let skipped = vec![Span::new(0, src.len() as u32)];
            return (
                Module {
                    stmts: vec![],
                    skipped,
                },
                vec![d],
            );
        }
    };
    // TypeScript's loose equality is reported wherever it is, and parsed as an operator.
    let diags = loose_equalities(src, &toks)
        .unwrap_or_default()
        .into_iter()
        .map(|(start, end)| {
            let op = &src[start as usize..end as usize];
            Diagnostic::new(
                REMOVED,
                format!("'{op}' is not part of the language; use '{op}='"),
                start,
                end,
            )
        })
        .collect();
    let mut p = Parser {
        src,
        toks,
        pos: 0,
        nl: vec![true],
        diags,
    };
    let mut stmts = Vec::new();
    let mut skipped = Vec::new();
    loop {
        while p.is(";") {
            p.bump();
        }
        if p.at_eof() {
            break;
        }
        let start = p.pos;
        match p.stmt().and_then(|s| p.end_stmt_after(&s).map(|_| s)) {
            Ok(s) => stmts.push(s),
            Err(d) => {
                p.diags.push(d);
                p.recover(start);
                let from = p.toks[start].start;
                let to = if p.at_eof() {
                    src.len() as u32
                } else {
                    p.tok().start
                };
                skipped.push(Span::new(from, to));
            }
        }
    }
    let diags = std::mem::take(&mut p.diags);
    (Module { stmts, skipped }, diags)
}

impl<'a> Parser<'a> {
    // ---------------------------------------------------------------- tokens

    fn tok(&self) -> Token {
        self.toks[self.pos.min(self.toks.len() - 1)]
    }

    fn peek(&self, n: usize) -> Token {
        self.toks[(self.pos + n).min(self.toks.len() - 1)]
    }

    fn text_of(&self, t: Token) -> &'a str {
        &self.src[t.start as usize..t.end as usize]
    }

    fn text(&self) -> &'a str {
        self.text_of(self.tok())
    }

    fn at_eof(&self) -> bool {
        self.tok().kind == TokenKind::Eof
    }

    /// The current token is the punctuator or word `s`.
    fn is(&self, s: &str) -> bool {
        let t = self.tok();
        matches!(t.kind, TokenKind::Punct | TokenKind::Ident) && self.text_of(t) == s
    }

    fn peek_is(&self, n: usize, s: &str) -> bool {
        let t = self.peek(n);
        matches!(t.kind, TokenKind::Punct | TokenKind::Ident) && self.text_of(t) == s
    }

    fn bump(&mut self) -> Span {
        let t = self.tok();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        span_of(&t)
    }

    fn eat(&mut self, s: &str) -> Option<Span> {
        if self.is(s) { Some(self.bump()) } else { None }
    }

    fn expect(&mut self, s: &str) -> PResult<Span> {
        if self.is(s) {
            Ok(self.bump())
        } else {
            Err(self.unexpected(&format!("'{s}'")))
        }
    }

    fn unexpected(&self, wanted: &str) -> Diagnostic {
        let t = self.tok();
        if t.kind == TokenKind::Eof {
            syntax(
                format!("Expected {wanted} but reached the end of the file"),
                span_of(&t),
            )
        } else {
            syntax(
                format!("Expected {wanted} but found '{}'", self.text_of(t)),
                span_of(&t),
            )
        }
    }

    fn prev_end(&self) -> u32 {
        if self.pos == 0 {
            0
        } else {
            self.toks[self.pos - 1].end
        }
    }

    fn ident(&mut self) -> PResult<Span> {
        if self.tok().kind == TokenKind::Ident {
            Ok(self.bump())
        } else {
            Err(self.unexpected("a name"))
        }
    }

    /// An identifier that declares a binding.
    fn binding_ident(&mut self) -> PResult<Span> {
        let s = self.ident()?;
        self.check_binding(s);
        Ok(s)
    }

    pub fn check_binding(&mut self, s: Span) {
        self.check_name(s, false);
    }

    /// A name that an import binds, which `as` can rename.
    fn import_binding(&mut self) -> PResult<Span> {
        let s = self.ident()?;
        self.check_name(s, true);
        Ok(s)
    }

    fn check_name(&mut self, s: Span, import: bool) {
        let name = s.text(self.src);
        if RESERVED_WORDS.contains(&name) {
            let message = if import {
                format!(
                    "'{name}' is a reserved word; choose another name, or rename it with 'as' when importing"
                )
            } else {
                format!("'{name}' is a reserved word; choose another name")
            };
            self.diags
                .push(Diagnostic::new(RESERVED, message, s.start, s.end));
        } else if name.starts_with('$') {
            self.diags.push(Diagnostic::new(
                RESERVED,
                format!("'{name}' starts with '$', which is reserved for generated code"),
                s.start,
                s.end,
            ));
        }
    }

    fn with_nl<T>(
        &mut self,
        significant: bool,
        f: impl FnOnce(&mut Self) -> PResult<T>,
    ) -> PResult<T> {
        self.nl.push(significant);
        let r = f(self);
        self.nl.pop();
        r
    }

    fn nl_significant(&self) -> bool {
        *self.nl.last().unwrap_or(&true)
    }

    /// Whether the current token may continue the expression before it.
    fn continues(&self) -> bool {
        let t = self.tok();
        if t.kind == TokenKind::Eof {
            return false;
        }
        if !t.nl || !self.nl_significant() {
            return true;
        }
        if t.kind == TokenKind::Ident {
            return matches!(self.text_of(t), "in" | "instanceof");
        }
        if t.kind != TokenKind::Punct {
            return false;
        }
        match self.text_of(t) {
            // A variant on a new line starts a statement; any other `.` continues the chain.
            "." => !self.next_is_upper(),
            // These start a statement of their own: prefix operators and brackets.
            "!" | "~" | "++" | "--" | "(" | "[" | "{" | "}" | ")" | "]" | ";" | "," | "@" | "#"
            | "..." => false,
            _ => true,
        }
    }

    /// At the name after `?.`: an uppercase name, a call, and then `:`, as in `c ?.B() : x`.
    fn variant_after_question(&self) -> bool {
        let t = self.tok();
        if t.kind != TokenKind::Ident
            || !self
                .text_of(t)
                .starts_with(|c: char| c.is_ascii_uppercase())
        {
            return false;
        }
        let mut i = self.pos + 1;
        if self.toks.get(i).is_some_and(|t| self.text_of(*t) == "(") {
            let mut depth = 0;
            while let Some(t) = self.toks.get(i) {
                match self.text_of(*t) {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            i += 1;
        }
        self.toks.get(i).is_some_and(|t| self.text_of(*t) == ":")
    }

    /// The token after the current one starts with an uppercase letter.
    fn next_is_upper(&self) -> bool {
        let n = self.peek(1);
        n.kind == TokenKind::Ident && self.text_of(n).as_bytes()[0].is_ascii_uppercase()
    }

    fn adjacent(&self, n: usize) -> bool {
        self.peek(n).end == self.peek(n + 1).start
    }

    /// Requires the current statement to end here.
    /// A statement that ends with a block, such as `if`, needs no separator before the next one
    /// on the same line: `if (x) { return 1 } return 2`.
    fn end_stmt_after(&mut self, s: &Stmt) -> PResult<()> {
        let ends_with_block = |k: &StmtKind| {
            matches!(
                k,
                StmtKind::Fn(_)
                    | StmtKind::Function(_)
                    | StmtKind::If(_)
                    | StmtKind::ForOf(_)
                    | StmtKind::ForC { .. }
                    | StmtKind::While { .. }
                    | StmtKind::Try(_)
                    | StmtKind::Match(_)
                    | StmtKind::Scope { .. }
                    | StmtKind::Block(_)
                    | StmtKind::Interface { .. }
                    | StmtKind::Struct(_)
                    | StmtKind::Enum(_)
                    | StmtKind::Error(_)
                    | StmtKind::Service(_)
                    | StmtKind::Layer(_)
            )
        };
        let kind = match &s.kind {
            StmtKind::Export { decl, .. } => &decl.kind,
            k => k,
        };
        if ends_with_block(kind)
            && self.toks[self.pos - 1].end == s.span.end
            && self.text_of(self.toks[self.pos - 1]) == "}"
        {
            while self.is(";") {
                self.bump();
            }
            return Ok(());
        }
        self.end_stmt()
    }

    fn end_stmt(&mut self) -> PResult<()> {
        if self.is(";") {
            while self.is(";") {
                self.bump();
            }
            return Ok(());
        }
        let t = self.tok();
        if t.kind == TokenKind::Eof || t.nl || self.is("}") {
            return Ok(());
        }
        Err(syntax(
            format!("Expected ';' or a new line before '{}'", self.text_of(t)),
            span_of(&t),
        ))
    }

    /// Skips the rest of a statement that failed to parse, up to the next line at the same depth.
    fn recover(&mut self, start: usize) {
        let failed_at = self.pos.max(start + 1);
        self.pos = start;
        let mut depth = 0i32;
        loop {
            let t = self.tok();
            if t.kind == TokenKind::Eof {
                return;
            }
            if self.pos >= failed_at && depth <= 0 && t.nl && self.pos > start {
                return;
            }
            match self.text_of(t) {
                "{" | "(" | "[" if t.kind == TokenKind::Punct => depth += 1,
                "}" | ")" | "]" if t.kind == TokenKind::Punct => depth -= 1,
                _ => {}
            }
            self.bump();
        }
    }

    // ---------------------------------------------------------------- types

    /// Skips a type and returns its span.
    fn ty(&mut self, ctx: TypeCtx) -> PResult<Span> {
        let start = self.tok().start;
        self.with_nl(false, |p| p.ty_conditional(ctx))?;
        Ok(Span::new(start, self.prev_end()))
    }

    fn ty_conditional(&mut self, ctx: TypeCtx) -> PResult<()> {
        self.ty_union(ctx)?;
        if self.is("extends") && !self.tok().nl {
            self.bump();
            self.ty_union(ctx)?;
            self.expect("?")?;
            self.ty_conditional(ctx)?;
            self.expect(":")?;
            self.ty_conditional(ctx)?;
        }
        Ok(())
    }

    fn ty_union(&mut self, ctx: TypeCtx) -> PResult<()> {
        self.eat("|");
        self.ty_inter(ctx)?;
        while self.is("|") {
            self.bump();
            self.ty_inter(ctx)?;
        }
        Ok(())
    }

    fn ty_inter(&mut self, ctx: TypeCtx) -> PResult<()> {
        self.eat("&");
        self.ty_operator(ctx)?;
        while self.is("&") {
            self.bump();
            self.ty_operator(ctx)?;
        }
        Ok(())
    }

    fn ty_operator(&mut self, ctx: TypeCtx) -> PResult<()> {
        if self.tok().kind == TokenKind::Ident
            && matches!(self.text(), "keyof" | "unique" | "readonly")
        {
            self.bump();
            return self.ty_operator(ctx);
        }
        if self.is("infer") {
            self.bump();
            self.ident()?;
            if self.is("extends") {
                self.bump();
                self.ty_operator(ctx)?;
            }
            return Ok(());
        }
        self.ty_primary(ctx)?;
        while self.is("[") && !self.tok().nl {
            self.skip_group("[", "]")?;
        }
        Ok(())
    }

    fn ty_primary(&mut self, ctx: TypeCtx) -> PResult<()> {
        let t = self.tok();
        match (t.kind, self.text_of(t)) {
            (TokenKind::Punct, "(") => {
                self.skip_group("(", ")")?;
                if self.is("=>") && ctx == TypeCtx::Normal {
                    self.bump();
                    self.ty_conditional(ctx)?;
                }
            }
            (TokenKind::Punct, "<") => {
                self.skip_group("<", ">")?;
                self.skip_group("(", ")")?;
                self.expect("=>")?;
                self.ty_conditional(ctx)?;
            }
            (TokenKind::Ident, "new") => {
                self.bump();
                if self.is("<") {
                    self.skip_group("<", ">")?;
                }
                self.skip_group("(", ")")?;
                self.expect("=>")?;
                self.ty_conditional(ctx)?;
            }
            (TokenKind::Punct, "{") => {
                self.skip_group("{", "}")?;
            }
            (TokenKind::Punct, "[") => {
                self.skip_group("[", "]")?;
            }
            (TokenKind::String | TokenKind::Number | TokenKind::Template, _) => {
                self.bump();
            }
            (TokenKind::Punct, "-") => {
                self.bump();
                if self.tok().kind != TokenKind::Number {
                    return Err(self.unexpected("a number"));
                }
                self.bump();
            }
            (TokenKind::Ident, "typeof") => {
                self.bump();
                self.ident()?;
                while self.is(".") || self.is("?.") {
                    self.bump();
                    self.ident()?;
                }
                if self.is("<") && !self.tok().nl {
                    self.skip_group("<", ">")?;
                }
            }
            (TokenKind::Ident, "asserts") => {
                self.bump();
                self.ident()?;
                if self.is("is") {
                    self.bump();
                    self.ty_conditional(ctx)?;
                }
            }
            (TokenKind::Ident, "import") => {
                self.bump();
                self.skip_group("(", ")")?;
                while self.is(".") {
                    self.bump();
                    self.ident()?;
                }
                if self.is("<") {
                    self.skip_group("<", ">")?;
                }
            }
            (TokenKind::Ident, _) => {
                self.bump();
                while self.is(".") && self.peek(1).kind == TokenKind::Ident {
                    self.bump();
                    self.bump();
                }
                if self.is("<") && !self.tok().nl {
                    self.skip_group("<", ">")?;
                }
                if self.is("is") && !self.tok().nl {
                    self.bump();
                    self.ty_conditional(ctx)?;
                }
            }
            _ => return Err(self.unexpected("a type")),
        }
        Ok(())
    }

    /// Skips a bracketed group starting at the current `open` token, including the brackets.
    fn skip_group(&mut self, open: &str, close: &str) -> PResult<Span> {
        let start = self.expect(open)?;
        let mut depth = 1;
        loop {
            if self.at_eof() {
                return Err(syntax(format!("'{open}' is not closed"), start));
            }
            if self.is(open) {
                depth += 1;
            } else if self.is(close) {
                depth -= 1;
                if depth == 0 {
                    let end = self.bump();
                    return Ok(start.to(end));
                }
            }
            self.bump();
        }
    }

    /// At `<` in an expression: type arguments of a call, if they are followed by `(` or a template.
    /// Inside brackets, as in an object type `{ a: string; b: number }`, every token can be part of
    /// a type; outside them, a token that no type has means a comparison.
    fn try_type_args(&mut self) -> Option<Span> {
        let save = self.pos;
        let mut depth = 0;
        let mut brackets = 0;
        loop {
            let t = self.tok();
            if t.kind == TokenKind::Eof {
                break;
            }
            if t.kind == TokenKind::Punct {
                match self.text_of(t) {
                    "(" | "[" | "{" => brackets += 1,
                    // A bracket closed here was opened before the `<`.
                    ")" | "]" | "}" if brackets == 0 => break,
                    ")" | "]" | "}" => brackets -= 1,
                    "<" if brackets == 0 => depth += 1,
                    ">" if brackets == 0 => {
                        depth -= 1;
                        if depth == 0 {
                            let end = self.bump();
                            let next = self.tok();
                            if (self.is("(") || next.kind == TokenKind::Template) && !next.nl {
                                return Some(Span::new(self.toks[save].start, end.end));
                            }
                            break;
                        }
                    }
                    ";" | "&&" | "||" | "===" | "!==" | "==" | "!=" | "=" | "+" | "-" | "*"
                    | "/" | "!"
                        if brackets == 0 =>
                    {
                        break;
                    }
                    _ => {}
                }
            }
            self.bump();
        }
        self.pos = save;
        None
    }

    // ---------------------------------------------------------------- field types

    fn field_ty(&mut self) -> PResult<FieldTy> {
        let start = self.tok().start;
        let leading = self.eat("|").is_some();
        let first = self.ft_postfix()?;
        if !self.is("|") && !leading {
            return Ok(first);
        }
        let mut members = vec![first];
        while self.eat("|").is_some() {
            members.push(self.ft_postfix()?);
        }
        Ok(FieldTy::Union(members, Span::new(start, self.prev_end())))
    }

    fn ft_postfix(&mut self) -> PResult<FieldTy> {
        let start = self.tok().start;
        let mut t = self.ft_primary()?;
        while self.is("[") && self.peek_is(1, "]") && !self.tok().nl {
            self.bump();
            let end = self.bump();
            t = FieldTy::Array(Box::new(t), Span::new(start, end.end));
        }
        Ok(t)
    }

    fn ft_primary(&mut self) -> PResult<FieldTy> {
        let t = self.tok();
        let text = self.text_of(t);
        match t.kind {
            TokenKind::Ident if PRIMITIVES.contains(&text) => Ok(FieldTy::Prim(self.bump())),
            TokenKind::Ident if text == "true" || text == "false" => Ok(FieldTy::Lit(self.bump())),
            TokenKind::Ident
                if (text == "Array" || text == "ReadonlyArray") && self.peek_is(1, "<") =>
            {
                let start = self.bump();
                self.bump();
                let inner = self.with_nl(false, |p| p.field_ty())?;
                let end = self.expect(">")?;
                Ok(FieldTy::Array(Box::new(inner), start.to(end)))
            }
            TokenKind::Ident => {
                let mut span = self.bump();
                while self.is(".") && self.peek(1).kind == TokenKind::Ident {
                    self.bump();
                    span = span.to(self.bump());
                }
                if self.is("<") {
                    return Err(Diagnostic::new(
                        SCHEMA,
                        "Generic types are not supported in fields",
                        t.start,
                        self.tok().end,
                    ));
                }
                Ok(FieldTy::Name(span))
            }
            TokenKind::String | TokenKind::Number => Ok(FieldTy::Lit(self.bump())),
            TokenKind::Punct if text == "-" && self.peek(1).kind == TokenKind::Number => {
                let start = self.bump();
                Ok(FieldTy::Lit(start.to(self.bump())))
            }
            TokenKind::Punct if text == "{" => {
                let group = self.skip_group("{", "}")?;
                Err(Diagnostic::new(
                    SCHEMA,
                    "An object type cannot be a field type; declare a struct for the nested shape and \
                     use its name",
                    group.start,
                    group.end,
                ))
            }
            TokenKind::Punct if text == "(" => {
                let open = self.bump();
                let function = || {
                    Diagnostic::new(
                        SCHEMA,
                        "Function types cannot be field types; describe such data with an interface",
                        open.start,
                        open.end,
                    )
                };
                let inner = self
                    .with_nl(false, |p| p.field_ty())
                    .map_err(|_| function())?;
                if !self.is(")") {
                    return Err(function());
                }
                self.bump();
                if self.is("=>") {
                    return Err(function());
                }
                Ok(inner)
            }
            _ => Err(Diagnostic::new(
                SCHEMA,
                "This type cannot be a field type; use string, number, boolean, bigint, Date, URL, unknown, a literal, \
                 a union, an array, or the name of a struct, enum, error or schema-backed type",
                t.start,
                t.end,
            )),
        }
    }

    /// `where c1, c2` after a field type. Stops before the next field.
    fn where_checks(&mut self) -> PResult<Vec<Expr>> {
        let mut checks = Vec::new();
        if !self.is("where") {
            return Ok(checks);
        }
        self.bump();
        loop {
            checks.push(self.expr()?);
            let next_field = self.peek(1).kind == TokenKind::Ident
                && (self.peek_is(2, ":") || (self.peek_is(2, "?") && self.peek_is(3, ":")));
            if self.is(",") && !next_field && !self.peek_is(1, "}") {
                self.bump();
            } else {
                break;
            }
        }
        Ok(checks)
    }

    /// The fields of a `struct`, `error` or variant, and the getters of the first two.
    fn fields(&mut self, allow_getters: bool) -> PResult<(Vec<Field>, Vec<Getter>, Span)> {
        let open = self.expect("{")?;
        let mut fields = Vec::new();
        let mut getters = Vec::new();
        self.with_nl(true, |p| {
            while !p.is("}") {
                let name = p.ident()?;
                if name.text(p.src) == "get"
                    && allow_getters
                    && p.tok().kind == TokenKind::Ident
                    && p.peek_is(1, "(")
                {
                    let gname = p.ident()?;
                    p.expect("(")?;
                    if !p.is(")") {
                        let t = p.tok();
                        return Err(syntax("A getter takes no parameters", span_of(&t)));
                    }
                    p.expect(")")?;
                    let ret = if p.eat(":").is_some() {
                        Some(p.ty(TypeCtx::Normal)?)
                    } else {
                        None
                    };
                    let body = p.block()?;
                    getters.push(Getter {
                        span: name.to(body.span),
                        name: gname,
                        ret,
                        body,
                    });
                    p.eat(",");
                    continue;
                }
                if p.is("(")
                    || (matches!(p.text_of(p.tok()), "get" | "set") && p.peek_is(1, "("))
                    || (matches!(name.text(p.src), "get" | "set")
                        && p.tok().kind == TokenKind::Ident)
                {
                    let msg = if allow_getters {
                        "A struct or error has fields and getters (get label() { … }); write a \
                         function that takes the value, or put a class in a .ts module"
                    } else {
                        "A variant has only fields; write a function that takes the value"
                    };
                    return Err(Diagnostic::new(SYNTAX, msg, name.start, p.tok().end));
                }
                let optional = p.eat("?").is_some();
                p.expect(":")?;
                let ty_start = p.tok().start;
                // A field type without a schema is reported, and the next fields are still read. This
                // is the only place that makes `FieldTy::Invalid`, so each one has a diagnostic.
                let ty = match p.field_ty() {
                    Ok(t) => t,
                    Err(d) if d.code == SCHEMA => {
                        p.diags.push(d);
                        let mut depth = 0i32;
                        while !p.at_eof() {
                            let t = p.tok();
                            let text = p.text_of(t);
                            if depth == 0
                                && (text == "," || text == "}" || (t.nl && t.start > ty_start))
                            {
                                break;
                            }
                            match text {
                                "(" | "[" | "{" | "<" => depth += 1,
                                ")" | "]" | "}" | ">" => depth = (depth - 1).max(0),
                                _ => {}
                            }
                            p.bump();
                        }
                        FieldTy::Invalid(Span::new(ty_start, p.prev_end()))
                    }
                    Err(d) => return Err(d),
                };
                let ty_span = Span::new(ty_start, p.prev_end());
                let checks = p.where_checks()?;
                fields.push(Field {
                    span: Span::new(name.start, p.prev_end()),
                    name,
                    optional,
                    ty,
                    ty_span,
                    checks,
                });
                if p.eat(",").is_none() && !p.is("}") && !p.tok().nl {
                    return Err(p.unexpected("',' or a new line"));
                }
            }
            Ok(())
        })?;
        let close = self.expect("}")?;
        Ok((fields, getters, open.to(close)))
    }

    /// A getter needs a name of its own, and an `error` keeps the members every error has.
    fn check_getters(&mut self, fields: &[Field], getters: &[Getter], is_error: bool) {
        for g in getters {
            let name = g.name.text(self.src);
            if fields.iter().any(|f| f.name.text(self.src) == name) {
                self.diags.push(Diagnostic::new(
                    MISPLACED,
                    format!("'{name}' is already a field; a getter needs a name of its own"),
                    g.name.start,
                    g.name.end,
                ));
            } else if is_error && ERROR_MEMBERS.contains(&name) {
                self.diags.push(Diagnostic::new(
                    RESERVED,
                    format!(
                        "'{name}' is a member of every error; only 'message' can be replaced by a getter"
                    ),
                    g.name.start,
                    g.name.end,
                ));
            }
        }
    }

    // ---------------------------------------------------------------- patterns and parameters

    fn pattern(&mut self) -> PResult<Pattern> {
        if self.is("{") {
            let open = self.bump();
            let mut props = Vec::new();
            self.with_nl(false, |p| {
                while !p.is("}") {
                    let rest = p.eat("...");
                    let key = p.prop_key()?;
                    let mut value = None;
                    if rest.is_none() && p.eat(":").is_some() {
                        value = Some(p.pattern()?);
                    } else if let PropKey::Ident(s) = key {
                        p.check_binding(s);
                    }
                    let default = if p.eat("=").is_some() {
                        Some(p.expr()?)
                    } else {
                        None
                    };
                    props.push(PatProp {
                        rest,
                        key,
                        value,
                        default,
                    });
                    if p.eat(",").is_none() {
                        break;
                    }
                }
                Ok(())
            })?;
            let close = self.expect("}")?;
            return Ok(Pattern::Object {
                span: open.to(close),
                props,
            });
        }
        if self.is("[") {
            let open = self.bump();
            let mut elems = Vec::new();
            self.with_nl(false, |p| {
                while !p.is("]") {
                    if p.is(",") {
                        p.bump();
                        elems.push(None);
                        continue;
                    }
                    let rest = p.eat("...");
                    let pattern = p.pattern()?;
                    let default = if p.eat("=").is_some() {
                        Some(p.expr()?)
                    } else {
                        None
                    };
                    elems.push(Some(PatElem {
                        rest,
                        pattern,
                        default,
                    }));
                    if p.eat(",").is_none() {
                        break;
                    }
                }
                Ok(())
            })?;
            let close = self.expect("]")?;
            return Ok(Pattern::Array {
                span: open.to(close),
                elems,
            });
        }
        Ok(Pattern::Ident(self.binding_ident()?))
    }

    fn params(&mut self) -> PResult<Params> {
        let open = self.expect("(")?;
        let mut list = Vec::new();
        self.with_nl(false, |p| {
            while !p.is(")") {
                let start = p.tok().start;
                let rest = p.eat("...");
                let pattern = p.pattern()?;
                let optional = p.eat("?");
                let ty = if p.eat(":").is_some() {
                    Some(p.ty(TypeCtx::Normal)?)
                } else {
                    None
                };
                let default = if p.eat("=").is_some() {
                    Some(p.expr()?)
                } else {
                    None
                };
                list.push(Param {
                    span: Span::new(start, p.prev_end()),
                    rest,
                    pattern,
                    optional,
                    ty,
                    default,
                });
                if p.eat(",").is_none() {
                    break;
                }
            }
            Ok(())
        })?;
        let close = self.expect(")")?;
        Ok(Params {
            span: open.to(close),
            list,
        })
    }

    fn signature(&mut self) -> PResult<Signature> {
        let mut sig = Signature::default();
        if self.eat(":").is_some() {
            sig.result = Some(self.ty(TypeCtx::Normal)?);
        }
        if self.eat("throws").is_some() {
            sig.throws = Some(self.ty(TypeCtx::Normal)?);
        }
        if self.eat("uses").is_some() {
            sig.uses = Some(self.ty(TypeCtx::Normal)?);
        }
        Ok(sig)
    }

    // ---------------------------------------------------------------- expressions

    pub fn expr(&mut self) -> PResult<Expr> {
        self.assign()
    }

    fn assign(&mut self) -> PResult<Expr> {
        let left = self.binary(0)?;
        if self.is("?") && self.continues() {
            let question = self.bump();
            let then = self.with_nl(false, |p| p.assign())?;
            let colon = self.expect(":")?;
            let els = self.assign()?;
            let span = left.span.to(els.span);
            return Ok(Expr {
                kind: ExprKind::Cond {
                    test: Box::new(left),
                    question,
                    then: Box::new(then),
                    colon,
                    els: Box::new(els),
                },
                span,
            });
        }
        if self.continues()
            && self.tok().kind == TokenKind::Punct
            && let Some((op, n)) = self.assign_op()
        {
            let start = self.tok().start;
            for _ in 0..n {
                self.bump();
            }
            let op_span = Span::new(start, self.prev_end());
            let _ = op;
            let right = self.assign()?;
            let span = left.span.to(right.span);
            return Ok(Expr {
                kind: ExprKind::Assign {
                    left: Box::new(left),
                    op: op_span,
                    right: Box::new(right),
                },
                span,
            });
        }
        Ok(left)
    }

    /// An assignment operator at the current position and the number of tokens it spans.
    fn assign_op(&self) -> Option<(&'static str, usize)> {
        let t = self.text();
        if t == ">" {
            // `>>=` and `>>>=` arrive as separate tokens.
            let mut n = 1;
            while self.adjacent(n - 1) && self.peek_is(n, ">") && n < 3 {
                n += 1;
            }
            if n >= 2 && self.adjacent(n - 1) && self.peek_is(n, "=") {
                return Some((if n == 2 { ">>=" } else { ">>>=" }, n + 1));
            }
            return None;
        }
        ASSIGN_OPS.iter().find(|op| **op == t).map(|op| (*op, 1))
    }

    /// A binary operator at the current position: its text, precedence and token count.
    fn binary_op(&self) -> Option<(String, u8, usize)> {
        let t = self.tok();
        let text = self.text_of(t);
        if t.kind == TokenKind::Ident {
            return match text {
                "instanceof" | "in" => Some((text.to_string(), 8, 1)),
                "is" | "as" | "satisfies" if !t.nl => Some((text.to_string(), 8, 1)),
                _ => None,
            };
        }
        if t.kind != TokenKind::Punct {
            return None;
        }
        if text == ">" {
            let mut n = 1;
            while n < 3 && self.adjacent(n - 1) && self.peek_is(n, ">") {
                n += 1;
            }
            if self.adjacent(n - 1) && self.peek_is(n, "=") {
                return if n == 1 {
                    Some((">=".into(), 8, 2))
                } else {
                    None
                };
            }
            return Some(match n {
                1 => (">".into(), 8, 1),
                2 => (">>".into(), 9, 2),
                _ => (">>>".into(), 9, 3),
            });
        }
        let prec = match text {
            "??" => 1,
            "||" => 2,
            "&&" => 3,
            "|" => 4,
            "^" => 5,
            "&" => 6,
            "===" | "!==" | "==" | "!=" => 7,
            "<" | "<=" => 8,
            "<<" => 9,
            "+" | "-" => 10,
            "*" | "/" | "%" => 11,
            "**" => 12,
            _ => return None,
        };
        Some((text.to_string(), prec, 1))
    }

    fn binary(&mut self, min: u8) -> PResult<Expr> {
        let mut left = self.unary()?;
        loop {
            if !self.continues() {
                break;
            }
            if self.is("?") {
                break;
            }
            let Some((op, prec, n)) = self.binary_op() else {
                break;
            };
            if prec < min || (prec == min && op != "**") {
                break;
            }
            let start = self.tok().start;
            for _ in 0..n {
                self.bump();
            }
            let op_span = Span::new(start, self.prev_end());
            left = match op.as_str() {
                "as" if !self.is("const") => {
                    return Err(Diagnostic::new(
                        REMOVED,
                        ASSERTION,
                        op_span.start,
                        op_span.end,
                    ));
                }
                "as" | "satisfies" => {
                    let ty = if self.is("const") {
                        self.bump()
                    } else {
                        self.ty(TypeCtx::Normal)?
                    };
                    let span = left.span.to(ty);
                    Expr {
                        kind: ExprKind::TypeOp {
                            expr: Box::new(left),
                            kw: op_span,
                            ty,
                        },
                        span,
                    }
                }
                "is" => {
                    let not = self.eat("not");
                    let mut variants = vec![self.is_variant()?];
                    while self.is("|") && self.peek_is(1, ".") {
                        self.bump();
                        variants.push(self.is_variant()?);
                    }
                    let span = left.span.to(variants[variants.len() - 1].name);
                    Expr {
                        kind: ExprKind::Is {
                            expr: Box::new(left),
                            kw: op_span,
                            not,
                            variants,
                        },
                        span,
                    }
                }
                _ => {
                    let right = if op == "**" {
                        self.binary(prec)?
                    } else {
                        self.binary(prec + 1)?
                    };
                    let span = left.span.to(right.span);
                    Expr {
                        kind: ExprKind::Binary {
                            left: Box::new(left),
                            op: op_span,
                            right: Box::new(right),
                        },
                        span,
                    }
                }
            };
        }
        Ok(left)
    }

    fn unary(&mut self) -> PResult<Expr> {
        let t = self.tok();
        let text = self.text_of(t);
        let is_op = match t.kind {
            TokenKind::Punct => matches!(text, "!" | "-" | "+" | "~" | "++" | "--"),
            TokenKind::Ident => matches!(text, "typeof" | "void" | "delete"),
            _ => false,
        };
        if is_op {
            let op = self.bump();
            let next = self.tok();
            if text == "!" && t.nl && (next.nl || next.kind == TokenKind::Eof || self.is("}")) {
                return Err(Diagnostic::new(
                    SYNTAX,
                    "A '!' that runs an effect stays on the line of its operand; at the start of a line, '!' is a negation",
                    op.start,
                    op.end,
                ));
            }
            let arg = self.unary()?;
            let span = op.to(arg.span);
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op,
                    arg: Box::new(arg),
                },
                span,
            });
        }
        if t.kind == TokenKind::Ident && text == "await" {
            if self.peek_is(1, ".") && self.adjacent(0) {
                let kw = self.bump();
                self.bump();
                let name = self.ident()?;
                if name.text(self.src) != "signal" {
                    return Err(syntax("Expected 'await.signal'", kw.to(name)));
                }
                return Ok(Expr {
                    kind: ExprKind::AwaitSignal,
                    span: kw.to(name),
                });
            }
            let kw = self.bump();
            let arg = self.unary()?;
            let span = kw.to(arg.span);
            return Ok(Expr {
                kind: ExprKind::Await {
                    kw,
                    arg: Box::new(arg),
                },
                span,
            });
        }
        if t.kind == TokenKind::Ident && text == "try" && !self.peek_is(1, "{") {
            let kw = self.bump();
            let arg = self.unary()?;
            let span = kw.to(arg.span);
            return Ok(Expr {
                kind: ExprKind::TryMark {
                    kw,
                    arg: Box::new(arg),
                },
                span,
            });
        }
        self.postfix()
    }

    fn postfix(&mut self) -> PResult<Expr> {
        let mut e = self.primary()?;
        loop {
            if !self.continues() {
                break;
            }
            let t = self.tok();
            if t.kind == TokenKind::Template {
                let tpl = self.template()?;
                let span = e.span.to(tpl.span);
                e = Expr {
                    kind: ExprKind::TaggedTemplate(Box::new(e), tpl),
                    span,
                };
                continue;
            }
            if t.kind != TokenKind::Punct {
                break;
            }
            match self.text_of(t) {
                "." => {
                    if self.peek(1).kind != TokenKind::Ident {
                        return Err(syntax("Expected a property name after '.'", span_of(&t)));
                    }
                    let dot = self.bump();
                    let name = self.bump();
                    let span = e.span.to(name);
                    e = Expr {
                        kind: ExprKind::Member {
                            obj: Box::new(e),
                            dot,
                            name,
                        },
                        span,
                    };
                }
                "?." => {
                    let q = self.bump();
                    if self.is("(") {
                        e = self.call(e, Some(q), None)?;
                    } else if self.is("[") {
                        e = self.index(e, q)?;
                    } else {
                        if self.variant_after_question() {
                            return Err(Diagnostic::new(
                                SYNTAX,
                                "A variant after '?' needs a space: 'cond ? .Name() : …'; '?.' is optional chaining",
                                q.start,
                                q.end,
                            ));
                        }
                        let name = self.ident()?;
                        let span = e.span.to(name);
                        e = Expr {
                            kind: ExprKind::Member {
                                obj: Box::new(e),
                                dot: q,
                                name,
                            },
                            span,
                        };
                    }
                }
                "[" => {
                    let open = span_of(&t);
                    e = self.index(e, open)?;
                }
                "(" => e = self.call(e, None, None)?,
                "<" => match self.try_type_args() {
                    Some(targs) => {
                        if self.tok().kind == TokenKind::Template {
                            let tpl = self.template()?;
                            let span = e.span.to(tpl.span);
                            e = Expr {
                                kind: ExprKind::TaggedTemplate(Box::new(e), tpl),
                                span,
                            };
                        } else {
                            e = self.call(e, None, Some(targs))?;
                        }
                    }
                    None => break,
                },
                "!" if !t.nl => {
                    let bang = self.bump();
                    let span = e.span.to(bang);
                    e = Expr {
                        kind: ExprKind::Run(Box::new(e)),
                        span,
                    };
                }
                "++" | "--" if !t.nl => {
                    let op = self.bump();
                    let span = e.span.to(op);
                    e = Expr {
                        kind: ExprKind::Postfix {
                            arg: Box::new(e),
                            op,
                        },
                        span,
                    };
                }
                _ => break,
            }
        }
        Ok(e)
    }

    fn index(&mut self, obj: Expr, open: Span) -> PResult<Expr> {
        if self.is("[") {
            self.bump();
        }
        let index = self.with_nl(false, |p| p.expr())?;
        let close = self.expect("]")?;
        let span = obj.span.to(close);
        Ok(Expr {
            kind: ExprKind::Index {
                obj: Box::new(obj),
                open,
                index: Box::new(index),
            },
            span,
        })
    }

    fn args(&mut self) -> PResult<(Vec<Arg>, Span)> {
        let open = self.expect("(")?;
        let mut args = Vec::new();
        self.with_nl(false, |p| {
            while !p.is(")") {
                let spread = p.eat("...");
                let expr = p.expr()?;
                args.push(Arg { spread, expr });
                if p.eat(",").is_none() {
                    break;
                }
            }
            Ok(())
        })?;
        let close = self.expect(")")?;
        Ok((args, open.to(close)))
    }

    fn call(
        &mut self,
        callee: Expr,
        optional: Option<Span>,
        type_args: Option<Span>,
    ) -> PResult<Expr> {
        let (args, parens) = self.args()?;
        let span = callee.span.to(parens);
        Ok(Expr {
            kind: ExprKind::Call {
                callee: Box::new(callee),
                optional,
                type_args,
                args,
                parens,
            },
            span,
        })
    }

    fn template(&mut self) -> PResult<Template> {
        let t = self.bump();
        let parts = template_parts(self.src, t.start as usize, t.end as usize)?;
        let mut exprs = Vec::new();
        for (dollar, a, b) in parts {
            let toks = tokenize(self.src, a, b)?;
            let mut sub = Parser {
                src: self.src,
                toks,
                pos: 0,
                nl: vec![false],
                diags: vec![],
            };
            let e = sub.expr()?;
            if !sub.at_eof() {
                return Err(sub.unexpected("'}'"));
            }
            self.diags.append(&mut sub.diags);
            exprs.push((
                Span::new(dollar as u32, a as u32),
                e,
                Span::new(b as u32, b as u32 + 1),
            ));
        }
        Ok(Template { span: t, exprs })
    }

    fn primary(&mut self) -> PResult<Expr> {
        let t = self.tok();
        let text = self.text_of(t);
        let span = span_of(&t);
        match t.kind {
            TokenKind::Number | TokenKind::String | TokenKind::Regex => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::Lit,
                    span,
                })
            }
            TokenKind::Template => {
                let tpl = self.template()?;
                Ok(Expr {
                    span: tpl.span,
                    kind: ExprKind::Template(tpl),
                })
            }
            TokenKind::Ident => self.word(),
            TokenKind::Punct => match text {
                "(" => self.paren_or_arrow(),
                "[" => self.array(),
                "{" => self.object(),
                "<" => {
                    // `<T>(x) => …` is a generic arrow function; `<T>x` is a type assertion.
                    let save = self.pos;
                    let group = self.skip_group("<", ">")?;
                    let arrow = self.is("(");
                    self.pos = save;
                    if !arrow {
                        return Err(Diagnostic::new(REMOVED, ASSERTION, group.start, group.end));
                    }
                    let f = self.arrow()?;
                    Ok(Expr {
                        span: f.span,
                        kind: ExprKind::Arrow(Box::new(f)),
                    })
                }
                "." if self.next_is_upper() => self.variant_expr(),
                "." => Err(syntax(
                    "Expected an expression; an enum variant starts with an uppercase letter",
                    span,
                )),
                "@" => Err(Diagnostic::new(
                    REMOVED,
                    "Decorators are not part of the language",
                    span.start,
                    span.end,
                )),
                _ => Err(self.unexpected("an expression")),
            },
            TokenKind::Eof => Err(self.unexpected("an expression")),
        }
    }

    fn word(&mut self) -> PResult<Expr> {
        let t = self.tok();
        let text = self.text_of(t);
        let span = span_of(&t);
        let removed = |msg: &str| Err(Diagnostic::new(REMOVED, msg, span.start, span.end));
        match text {
            "fn" => {
                let f = self.fn_def(false)?;
                Ok(Expr {
                    span: f.span,
                    kind: ExprKind::Fn(Box::new(f)),
                })
            }
            "function" => {
                let f = self.function(false)?;
                Ok(Expr {
                    span: f.span,
                    kind: ExprKind::Function(Box::new(f)),
                })
            }
            "match" if self.peek_is(1, "(") => {
                let m = self.match_node()?;
                Ok(Expr {
                    span: m.span,
                    kind: ExprKind::Match(Box::new(m)),
                })
            }
            "if" => removed("'if' is a statement; for a value write 'cond ? a : b'"),
            "try" if self.peek_is(1, "{") => {
                let n = self.try_node()?;
                Ok(Expr {
                    span: n.span,
                    kind: ExprKind::Try(Box::new(n)),
                })
            }
            "scope" if self.peek_is(1, "{") => {
                let kw = self.bump();
                let body = self.block()?;
                Ok(Expr {
                    span: kw.to(body.span),
                    kind: ExprKind::Scope { kw, body },
                })
            }
            "for" => removed(
                "'for' is a statement; to collect values write 'each (const x of xs) { … }'",
            ),
            "each" => {
                let f = self.each_after_kw()?;
                Ok(Expr {
                    span: f.span,
                    kind: ExprKind::Each(Box::new(f)),
                })
            }
            "par" if self.peek_is(1, "(") => {
                let kw = self.bump();
                let (args, parens) = self.args()?;
                Ok(Expr {
                    span: kw.to(parens),
                    kind: ExprKind::Par { kw, args, parens },
                })
            }
            "panic" if self.peek_is(1, "(") => {
                let kw = self.bump();
                let (args, parens) = self.args()?;
                Ok(Expr {
                    span: kw.to(parens),
                    kind: ExprKind::Panic { kw, args, parens },
                })
            }
            "new" => {
                let kw = self.bump();
                let mut callee = self.primary()?;
                while self.is(".") && self.peek(1).kind == TokenKind::Ident && !self.tok().nl {
                    let dot = self.bump();
                    let name = self.bump();
                    let span = callee.span.to(name);
                    callee = Expr {
                        kind: ExprKind::Member {
                            obj: Box::new(callee),
                            dot,
                            name,
                        },
                        span,
                    };
                }
                let type_args = if self.is("<") {
                    Some(self.skip_group("<", ">")?)
                } else {
                    None
                };
                let args = if self.is("(") && !self.tok().nl {
                    Some(self.args()?)
                } else {
                    None
                };
                let end = args
                    .as_ref()
                    .map(|a| a.1)
                    .or(type_args)
                    .unwrap_or(callee.span);
                Ok(Expr {
                    span: kw.to(end),
                    kind: ExprKind::New {
                        kw,
                        callee: Box::new(callee),
                        type_args,
                        args,
                    },
                })
            }
            "class" => {
                removed("Classes are not part of the language; use struct, error or service")
            }
            "switch" => removed("'switch' is not part of the language; use match"),
            "yield" => removed("Generators are not part of the language; use fn and '!'"),
            "async" if !self.peek_is(1, "=>") => {
                removed("Async functions are not part of the language; use fn and await")
            }
            "var" => removed("'var' is not part of the language; use const or let"),
            "throw" | "return" | "break" | "continue" => Err(Diagnostic::new(
                SYNTAX,
                format!(
                    "'{text}' starts a statement and cannot stand where a value is expected; \
                     it can be a whole match arm, or the last line of a block"
                ),
                span.start,
                span.end,
            )),
            "const" | "let" | "while" | "do" | "else" | "catch" | "finally" | "defer" => {
                Err(Diagnostic::new(
                    SYNTAX,
                    format!(
                        "'{text}' starts a statement and cannot stand where a value is expected; \
                         in a match arm, put it in a block: => {{ {text} … }}"
                    ),
                    span.start,
                    span.end,
                ))
            }
            _ => {
                self.bump();
                if self.is("=>") && !self.tok().nl {
                    // `x => …`
                    let params = Params {
                        span,
                        list: vec![Param {
                            span,
                            rest: None,
                            pattern: Pattern::Ident(span),
                            optional: None,
                            ty: None,
                            default: None,
                        }],
                    };
                    self.check_binding(span);
                    self.bump();
                    let body = self.arrow_body()?;
                    let end = match &body {
                        Body::Expr(e) => e.span,
                        Body::Block(b) => b.span,
                    };
                    let f = Func {
                        span: span.to(end),
                        name: None,
                        type_params: None,
                        params,
                        ret: None,
                        body,
                    };
                    return Ok(Expr {
                        span: f.span,
                        kind: ExprKind::Arrow(Box::new(f)),
                    });
                }
                Ok(Expr {
                    kind: ExprKind::Ident,
                    span,
                })
            }
        }
    }

    fn variant_expr(&mut self) -> PResult<Expr> {
        let dot = self.bump();
        let name = self.bump();
        if !self.is("(") || self.tok().nl {
            return Err(Diagnostic::new(
                MISPLACED,
                format!(
                    "A variant is created with a call: .{0}(); a bare .{0} is only a pattern",
                    name.text(self.src)
                ),
                dot.start,
                name.end,
            ));
        }
        let (args, parens) = self.args()?;
        if args.len() > 1 || args.iter().any(|a| a.spread.is_some()) {
            return Err(syntax(
                "A variant takes at most one argument: an object with its fields",
                parens,
            ));
        }
        let arg = args.into_iter().next().map(|a| Box::new(a.expr));
        Ok(Expr {
            span: dot.to(parens),
            kind: ExprKind::Variant {
                dot,
                name,
                arg,
                parens,
            },
        })
    }

    fn paren_or_arrow(&mut self) -> PResult<Expr> {
        // Find the matching `)` and look at what follows.
        let mut depth = 0;
        let mut i = self.pos;
        loop {
            let t = self.toks[i];
            if t.kind == TokenKind::Eof {
                break;
            }
            if t.kind == TokenKind::Punct {
                match self.text_of(t) {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        let after = self.toks[(i + 1).min(self.toks.len() - 1)];
        let after_text = self.text_of(after);
        if after.kind == TokenKind::Punct && after_text == "=>" {
            let f = self.arrow()?;
            return Ok(Expr {
                span: f.span,
                kind: ExprKind::Arrow(Box::new(f)),
            });
        }
        if after.kind == TokenKind::Punct && after_text == ":" {
            let (save, diags) = (self.pos, self.diags.len());
            match self.arrow() {
                Ok(f) => {
                    return Ok(Expr {
                        span: f.span,
                        kind: ExprKind::Arrow(Box::new(f)),
                    });
                }
                // An error in the body of what is surely an arrow function is the real one.
                Err(d)
                    if self.toks[save..self.pos]
                        .iter()
                        .any(|t| self.text_of(*t) == "=>") =>
                {
                    return Err(d);
                }
                Err(_) => {
                    self.pos = save;
                    self.diags.truncate(diags);
                }
            }
        }
        let open = self.bump();
        let inner = self.with_nl(false, |p| p.expr())?;
        let close = self.expect(")")?;
        Ok(Expr {
            span: open.to(close),
            kind: ExprKind::Paren(Box::new(inner)),
        })
    }

    fn arrow(&mut self) -> PResult<Func> {
        let start = self.tok().start;
        let type_params = if self.is("<") {
            Some(self.skip_group("<", ">")?)
        } else {
            None
        };
        let params = self.params()?;
        let ret = if self.eat(":").is_some() {
            Some(self.ty(TypeCtx::ArrowReturn)?)
        } else {
            None
        };
        self.expect("=>")?;
        let body = self.arrow_body()?;
        let end = match &body {
            Body::Expr(e) => e.span.end,
            Body::Block(b) => b.span.end,
        };
        Ok(Func {
            span: Span::new(start, end),
            name: None,
            type_params,
            params,
            ret,
            body,
        })
    }

    fn arrow_body(&mut self) -> PResult<Body> {
        if self.is("{") {
            Ok(Body::Block(self.block()?))
        } else {
            Ok(Body::Expr(self.assign()?))
        }
    }

    fn array(&mut self) -> PResult<Expr> {
        let open = self.bump();
        let mut elems = Vec::new();
        self.with_nl(false, |p| {
            while !p.is("]") {
                if p.is(",") {
                    elems.push(Elem::Hole(p.bump()));
                    continue;
                }
                if let Some(dots) = p.eat("...") {
                    elems.push(Elem::Spread(dots, p.expr()?));
                } else {
                    elems.push(Elem::Expr(p.expr()?));
                }
                if p.eat(",").is_none() {
                    break;
                }
            }
            Ok(())
        })?;
        let close = self.expect("]")?;
        Ok(Expr {
            span: open.to(close),
            kind: ExprKind::Array(elems),
        })
    }

    fn prop_key(&mut self) -> PResult<PropKey> {
        let t = self.tok();
        match t.kind {
            TokenKind::Ident => Ok(PropKey::Ident(self.bump())),
            TokenKind::String | TokenKind::Number => Ok(PropKey::Lit(self.bump())),
            TokenKind::Punct if self.is("[") => {
                let open = self.bump();
                let e = self.with_nl(false, |p| p.expr())?;
                let close = self.expect("]")?;
                Ok(PropKey::Computed(open.to(close), Box::new(e)))
            }
            _ => Err(self.unexpected("a property name")),
        }
    }

    fn object(&mut self) -> PResult<Expr> {
        let open = self.bump();
        let mut props = Vec::new();
        self.with_nl(false, |p| {
            while !p.is("}") {
                if let Some(dots) = p.eat("...") {
                    props.push(Prop::Spread(dots, p.expr()?));
                } else {
                    let start = p.tok().start;
                    let accessor = (p.is("get") || p.is("set"))
                        && !p.peek_is(1, "(")
                        && !p.peek_is(1, ":")
                        && !p.peek_is(1, ",")
                        && !p.peek_is(1, "}");
                    let accessor = if accessor { Some(p.bump()) } else { None };
                    if p.is("async") && !p.peek_is(1, "(") && !p.peek_is(1, ":") {
                        return Err(Diagnostic::new(
                            REMOVED,
                            "Async methods are not part of the language",
                            p.tok().start,
                            p.tok().end,
                        ));
                    }
                    let key = p.prop_key()?;
                    if p.is("(") || p.is("<") {
                        let type_params = if p.is("<") {
                            Some(p.skip_group("<", ">")?)
                        } else {
                            None
                        };
                        let params = p.params()?;
                        let ret = if p.eat(":").is_some() {
                            Some(p.ty(TypeCtx::Normal)?)
                        } else {
                            None
                        };
                        let body = p.block()?;
                        let span = Span::new(start, body.span.end);
                        let func = Func {
                            span,
                            name: None,
                            type_params,
                            params,
                            ret,
                            body: Body::Block(body),
                        };
                        props.push(Prop::Method {
                            span,
                            accessor,
                            key,
                            func: Box::new(func),
                        });
                    } else if p.eat(":").is_some() {
                        props.push(Prop::KeyValue {
                            key,
                            value: p.expr()?,
                        });
                    } else if let PropKey::Ident(s) = key {
                        props.push(Prop::Shorthand(s));
                    } else {
                        return Err(p.unexpected("':'"));
                    }
                }
                if p.eat(",").is_none() {
                    break;
                }
            }
            Ok(())
        })?;
        let close = self.expect("}")?;
        Ok(Expr {
            span: open.to(close),
            kind: ExprKind::Object(props),
        })
    }

    // ---------------------------------------------------------------- functions

    /// `fn name(…) sig { … }` or `fn (…) sig { … }`.
    fn fn_def(&mut self, named: bool) -> PResult<FnDef> {
        let kw = self.expect("fn")?;
        let name = if self.tok().kind == TokenKind::Ident {
            Some(self.binding_ident()?)
        } else {
            None
        };
        if named && name.is_none() {
            return Err(self.unexpected("a function name"));
        }
        let type_params = if self.is("<") {
            Some(self.skip_group("<", ">")?)
        } else {
            None
        };
        let params = self.params()?;
        let sig = self.signature()?;
        let body = self.block()?;
        let mut end = body.span.end;
        let mut pipe = None;
        let pipe_next = (self.is(".") && self.peek_is(1, "pipe") && self.peek_is(2, "("))
            && (!self.tok().nl || self.nl_significant());
        if pipe_next {
            let dot = self.bump();
            self.bump();
            let (args, parens) = self.args()?;
            end = parens.end;
            pipe = Some((dot, args, parens));
        }
        Ok(FnDef {
            span: Span::new(kw.start, end),
            kw,
            name,
            type_params,
            params,
            sig,
            body,
            pipe,
        })
    }

    fn function(&mut self, named: bool) -> PResult<Func> {
        let kw = self.expect("function")?;
        if self.is("*") {
            return Err(Diagnostic::new(
                REMOVED,
                "Generators are not part of the language; use fn and '!'",
                kw.start,
                self.tok().end,
            ));
        }
        let name = if self.tok().kind == TokenKind::Ident {
            Some(self.binding_ident()?)
        } else {
            None
        };
        if named && name.is_none() {
            return Err(self.unexpected("a function name"));
        }
        let type_params = if self.is("<") {
            Some(self.skip_group("<", ">")?)
        } else {
            None
        };
        let params = self.params()?;
        let ret = if self.eat(":").is_some() {
            Some(self.ty(TypeCtx::Normal)?)
        } else {
            None
        };
        if !self.is("{") {
            return Err(Diagnostic::new(
                REMOVED,
                "Overload signatures are not part of the language; write one signature, or declare \
                 the overloads in a .ts module",
                kw.start,
                self.prev_end(),
            ));
        }
        let body = self.block()?;
        Ok(Func {
            span: kw.to(body.span),
            name,
            type_params,
            params,
            ret,
            body: Body::Block(body),
        })
    }

    // ---------------------------------------------------------------- control flow

    fn block(&mut self) -> PResult<Block> {
        let open = self.expect("{")?;
        let mut stmts = Vec::new();
        self.with_nl(true, |p| {
            loop {
                while p.is(";") {
                    p.bump();
                }
                if p.is("}") {
                    break;
                }
                if p.at_eof() {
                    return Err(syntax("'{' is not closed", open));
                }
                let s = p.stmt()?;
                p.end_stmt_after(&s)?;
                stmts.push(s);
            }
            Ok(())
        })?;
        let close = self.expect("}")?;
        Ok(Block {
            span: open.to(close),
            stmts,
        })
    }

    fn cond(&mut self) -> PResult<Expr> {
        self.expect("(")?;
        let e = self.with_nl(false, |p| p.expr())?;
        self.expect(")")?;
        Ok(e)
    }

    fn body_block(&mut self, what: &str) -> PResult<Block> {
        if !self.is("{") {
            let t = self.tok();
            return Err(Diagnostic::new(
                REMOVED,
                format!("The body of '{what}' needs braces"),
                t.start,
                t.end,
            ));
        }
        self.block()
    }

    fn if_node(&mut self) -> PResult<IfNode> {
        let kw = self.expect("if")?;
        let cond = self.cond()?;
        let then = self.body_block("if")?;
        let mut end = then.span.end;
        let mut els = None;
        if self.is("else") {
            let else_kw = self.bump();
            if self.is("if") {
                let n = self.if_node()?;
                end = n.span.end;
                els = Some((else_kw, Else::If(Box::new(n))));
            } else {
                let b = self.body_block("else")?;
                end = b.span.end;
                els = Some((else_kw, Else::Block(b)));
            }
        }
        Ok(IfNode {
            span: Span::new(kw.start, end),
            kw,
            cond,
            then,
            els,
        })
    }

    fn match_node(&mut self) -> PResult<MatchNode> {
        let kw = self.expect("match")?;
        let scrutinee = self.cond()?;
        self.expect("{")?;
        let mut arms = Vec::new();
        self.with_nl(false, |p| {
            while !p.is("}") {
                let start = p.tok().start;
                let mut pats = vec![p.pat()?];
                while p.eat("|").is_some() {
                    pats.push(p.pat()?);
                }
                p.check_alternatives(&pats)?;
                p.expect("=>")?;
                let jump = p.tok().kind == TokenKind::Ident
                    && matches!(
                        p.text_of(p.tok()),
                        "throw" | "return" | "break" | "continue"
                    );
                let body = if p.is("{") {
                    ArmBody::Block(p.block()?)
                } else if jump {
                    ArmBody::Jump(Box::new(p.with_nl(true, |p| p.stmt())?))
                } else {
                    ArmBody::Expr(p.with_nl(true, |p| p.expr())?)
                };
                arms.push(Arm {
                    span: Span::new(start, p.prev_end()),
                    pats,
                    body,
                });
                if p.eat(",").is_none() {
                    if !p.is("}") {
                        return Err(p.unexpected("',' between match arms"));
                    }
                    break;
                }
            }
            Ok(())
        })?;
        let close = self.expect("}")?;
        Ok(MatchNode {
            span: kw.to(close),
            kw,
            scrutinee,
            arms,
        })
    }

    fn pat(&mut self) -> PResult<Pat> {
        let t = self.tok();
        let text = self.text_of(t);
        match t.kind {
            TokenKind::Ident if text == "_" => Ok(Pat::Wild(self.bump())),
            TokenKind::Ident if matches!(text, "true" | "false" | "null" | "undefined") => {
                Ok(Pat::Lit(self.bump()))
            }
            TokenKind::String | TokenKind::Number => Ok(Pat::Lit(self.bump())),
            TokenKind::Punct if text == "-" && self.peek(1).kind == TokenKind::Number => {
                let s = self.bump();
                Ok(Pat::Lit(s.to(self.bump())))
            }
            TokenKind::Punct if text == "." && self.next_is_upper() => self.variant_pat(),
            _ => Err(self.unexpected("a pattern: a literal, '_' or a variant such as .Name")),
        }
    }

    fn variant_pat(&mut self) -> PResult<Pat> {
        let dot = self.expect(".")?;
        let name = self.ident()?;
        let mut span = dot.to(name);
        let mut bind = None;
        if self.is("(") && !self.tok().nl {
            let open = self.bump();
            if self.is(")") {
                let close = self.bump();
                return Err(Diagnostic::new(
                    MISPLACED,
                    format!(
                        "A pattern uses the bare name .{}; '()' creates a value",
                        name.text(self.src)
                    ),
                    open.start,
                    close.end,
                ));
            }
            bind = Some(self.with_nl(false, |p| p.pattern())?);
            span = span.to(self.expect(")")?);
        }
        Ok(Pat::Variant {
            var: VariantRef { dot, name },
            bind,
            span,
        })
    }

    /// A variant after `is`, which tests the tag alone.
    fn is_variant(&mut self) -> PResult<VariantRef> {
        let dot = self.expect(".")?;
        let name = self.ident()?;
        if self.is("(") && !self.tok().nl {
            let open = self.tok();
            return Err(Diagnostic::new(
                MISPLACED,
                "'is' tests the tag alone; bind or destructure the value in a match arm",
                open.start,
                open.end,
            ));
        }
        Ok(VariantRef { dot, name })
    }

    /// The tags of a `catch`: `.A | .B`.
    fn catch_tags(&mut self) -> PResult<Vec<VariantRef>> {
        let mut tags = Vec::new();
        loop {
            let dot = self.expect(".")?;
            let name = self.ident()?;
            tags.push(VariantRef { dot, name });
            if self.is("(") && !self.tok().nl {
                let group = self.skip_group("(", ")")?;
                let inner = self.src[group.start as usize + 1..group.end as usize - 1].trim();
                let names: Vec<String> = tags
                    .iter()
                    .map(|t| format!(".{}", t.name.text(self.src)))
                    .collect();
                return Err(Diagnostic::new(
                    REMOVED,
                    format!(
                        "Write the binding in parentheses before the tags: catch ({inner}: {}) {{ … }}",
                        names.join(" | ")
                    ),
                    group.start,
                    group.end,
                ));
            }
            if self.eat("|").is_none() {
                return Ok(tags);
            }
        }
    }

    /// Checks that only the last of several patterns binds: `.A | .B(e)` binds `e` for both.
    fn check_alternatives(&self, pats: &[Pat]) -> PResult<()> {
        let n = pats.len();
        for p in pats.iter().take(n.saturating_sub(1)) {
            if let Pat::Variant { bind: Some(b), .. } = p {
                return Err(syntax(
                    "Only the last of several patterns binds, and the binding covers all of \
                     them: .A | .B(x)",
                    b.span(),
                ));
            }
        }
        Ok(())
    }

    fn try_node(&mut self) -> PResult<TryNode> {
        let kw = self.expect("try")?;
        let body = self.block()?;
        let mut catches: Vec<Catch> = Vec::new();
        let mut end = body.span.end;
        while self.is("catch") {
            let ckw = self.bump();
            if let Some(last) = catches.last()
                && let CatchKind::All(bind) = last.kind
            {
                let form = if bind.is_some() {
                    "'catch (e)'"
                } else {
                    "'catch' without tags"
                };
                return Err(syntax(
                    format!("{form} catches every error and must come last"),
                    last.span,
                ));
            }
            let kind = if self.is("(") {
                self.bump();
                let bind = self.with_nl(false, |p| p.pattern())?;
                let kind = if self.eat(":").is_some() {
                    if !self.is(".") {
                        let t = self.tok();
                        return Err(Diagnostic::new(
                            SYNTAX,
                            "After ':' a catch lists the tags it handles, such as \
                             catch (e: .NotFound | .Timeout); catch (e) handles every error",
                            t.start,
                            t.end,
                        ));
                    }
                    CatchKind::Tags {
                        tags: self.catch_tags()?,
                        bind: Some(bind),
                    }
                } else {
                    match bind {
                        Pattern::Ident(s) => CatchKind::All(Some(s)),
                        other => {
                            return Err(syntax(
                                "A catch without tags binds a name, as in catch (e); fields are \
                                 destructured after tags: catch ({ id }: .NotFound), or \
                                 catch ({ cause }: .UnknownError) for the exception that \
                                 UnknownError wraps",
                                other.span(),
                            ));
                        }
                    }
                };
                self.expect(")")?;
                kind
            } else if self.is(".") {
                CatchKind::Tags {
                    tags: self.catch_tags()?,
                    bind: None,
                }
            } else if self.is("{") {
                CatchKind::All(None)
            } else if self.tok().kind == TokenKind::Ident && self.peek_is(1, "{") {
                let t = self.tok();
                return Err(Diagnostic::new(
                    REMOVED,
                    format!(
                        "Write the binding in parentheses: catch ({}) {{ … }}",
                        self.text_of(t)
                    ),
                    t.start,
                    t.end,
                ));
            } else {
                return Err(self.unexpected(
                    "tags such as .NotFound, a binding in parentheses such as (e), or a block",
                ));
            };
            let cbody = self.block()?;
            end = cbody.span.end;
            catches.push(Catch {
                span: ckw.to(cbody.span),
                kw: ckw,
                kind,
                body: cbody,
            });
        }
        let mut finally = None;
        if self.is("finally") {
            let fkw = self.bump();
            let fbody = self.block()?;
            end = fbody.span.end;
            finally = Some((fkw, fbody));
        }
        if catches.is_empty() && finally.is_none() {
            return Err(syntax("'try' needs at least one 'catch'", kw));
        }
        Ok(TryNode {
            span: Span::new(kw.start, end),
            kw,
            body,
            catches,
            finally,
        })
    }

    /// `each (const x of xs) [par N] { … }`, with the current token at `each`.
    fn each_after_kw(&mut self) -> PResult<ForOf> {
        let kw = self.expect("each")?;
        self.expect("(")?;
        let decl_kw = if self.is("const") || self.is("let") {
            self.bump()
        } else {
            return Err(self.unexpected("'const' or 'let'"));
        };
        let pattern = self.with_nl(false, |p| p.pattern())?;
        self.for_of_rest(kw, decl_kw, pattern)
    }

    fn for_of_rest(&mut self, kw: Span, decl_kw: Span, pattern: Pattern) -> PResult<ForOf> {
        if self.is("in") {
            let t = self.tok();
            return Err(Diagnostic::new(
                REMOVED,
                "'for … in' is not part of the language; use for (const k of Object.keys(obj))",
                t.start,
                t.end,
            ));
        }
        self.expect("of")?;
        let iter = self.with_nl(false, |p| p.expr())?;
        let close = self.expect(")")?;
        let head = kw.to(close);
        let par = if self.is("par") {
            let pkw = self.bump();
            if self.is("{") {
                return Err(Diagnostic::new(
                    MISPLACED,
                    "'par' needs a limit; write 'par Infinity' to run everything at once",
                    pkw.start,
                    pkw.end,
                ));
            }
            let limit = self.postfix()?;
            if !self.is("{") {
                let t = self.tok();
                return Err(Diagnostic::new(
                    SYNTAX,
                    "The limit after 'par' is a name, a call or a number; put an expression in \
                     parentheses: par (n + 1)",
                    t.start,
                    t.end,
                ));
            }
            Some((pkw, limit))
        } else {
            None
        };
        let src = self.src;
        let body = self.body_block(&src[kw.start as usize..kw.end as usize])?;
        Ok(ForOf {
            span: kw.to(body.span),
            kw,
            decl_kw,
            pattern,
            iter,
            head,
            par,
            body,
        })
    }

    // ---------------------------------------------------------------- statements

    fn stmt(&mut self) -> PResult<Stmt> {
        let t = self.tok();
        let start = t.start;
        let text = self.text_of(t);
        let removed = |msg: &str| Err(Diagnostic::new(REMOVED, msg, t.start, t.end));
        let kind = match (t.kind, text) {
            (TokenKind::Punct, "{")
                if (matches!(self.peek(1).kind, TokenKind::Ident | TokenKind::String)
                    && self.peek_is(2, ":"))
                    || self.peek_is(1, "...") =>
            {
                return Err(Diagnostic::new(
                    SYNTAX,
                    "A '{' that starts a statement opens a block; wrap an object in parentheses: ({ … })",
                    t.start,
                    t.end,
                ));
            }
            (TokenKind::Punct, "{") => StmtKind::Block(self.block()?),
            (TokenKind::Ident, _) if self.peek_is(1, ":") => {
                return removed(
                    "Labels are not part of the language; an object returned by an arrow function \
                     goes in parentheses: () => ({ … })",
                );
            }
            (TokenKind::Ident, "const" | "let") => self.var_stmt()?,
            (TokenKind::Ident, "var") => {
                return removed("'var' is not part of the language; use const or let");
            }
            (TokenKind::Ident, "fn") if self.peek(1).kind == TokenKind::Ident => {
                StmtKind::Fn(self.fn_def(true)?)
            }
            (TokenKind::Ident, "function") => StmtKind::Function(self.function(true)?),
            (TokenKind::Ident, "if") => StmtKind::If(self.if_node()?),
            (TokenKind::Ident, "for") => self.for_stmt()?,
            (TokenKind::Ident, "while") => {
                let kw = self.bump();
                let cond = self.cond()?;
                let body = self.body_block("while")?;
                StmtKind::While { kw, cond, body }
            }
            (TokenKind::Ident, "do") => {
                let kw = self.bump();
                let body = self.body_block("do")?;
                let while_kw = self.expect("while")?;
                let cond = self.cond()?;
                StmtKind::DoWhile {
                    kw,
                    body,
                    while_kw,
                    cond,
                }
            }
            (TokenKind::Ident, "break") => {
                let kw = self.bump();
                if self.tok().kind == TokenKind::Ident && !self.tok().nl {
                    return Err(Diagnostic::new(
                        REMOVED,
                        "Labels are not part of the language",
                        self.tok().start,
                        self.tok().end,
                    ));
                }
                StmtKind::Break(kw)
            }
            (TokenKind::Ident, "continue") => {
                let kw = self.bump();
                if self.tok().kind == TokenKind::Ident && !self.tok().nl {
                    return Err(Diagnostic::new(
                        REMOVED,
                        "Labels are not part of the language",
                        self.tok().start,
                        self.tok().end,
                    ));
                }
                StmtKind::Continue(kw)
            }
            (TokenKind::Ident, "return") => {
                let kw = self.bump();
                let t = self.tok();
                let arg = if t.nl
                    || t.kind == TokenKind::Eof
                    || self.is("}")
                    || self.is(";")
                    || self.is(",")
                {
                    None
                } else {
                    Some(self.expr()?)
                };
                StmtKind::Return { kw, arg }
            }
            (TokenKind::Ident, "throw") => {
                let kw = self.bump();
                StmtKind::Throw {
                    kw,
                    arg: self.expr()?,
                }
            }
            (TokenKind::Ident, "try") if self.peek_is(1, "{") => StmtKind::Try(self.try_node()?),
            (TokenKind::Ident, "match") if self.peek_is(1, "(") => {
                StmtKind::Match(self.match_node()?)
            }
            (TokenKind::Ident, "scope") if self.peek_is(1, "{") => {
                let kw = self.bump();
                StmtKind::Scope {
                    kw,
                    body: self.block()?,
                }
            }
            (TokenKind::Ident, "defer") => {
                let kw = self.bump();
                StmtKind::Defer {
                    kw,
                    body: Box::new(self.stmt()?),
                }
            }
            (TokenKind::Ident, "import") if !self.peek_is(1, "(") && !self.peek_is(1, ".") => {
                StmtKind::Import(self.import()?)
            }
            (TokenKind::Ident, "export") => self.export()?,
            (TokenKind::Ident, "type")
                if self.peek(1).kind == TokenKind::Ident && !self.peek(1).nl =>
            {
                StmtKind::TypeAlias(self.type_alias()?)
            }
            (TokenKind::Ident, "interface") if self.peek(1).kind == TokenKind::Ident => {
                self.interface()?
            }
            (TokenKind::Ident, "struct" | "error")
                if self.peek(1).kind == TokenKind::Ident && self.peek_is(2, "{") =>
            {
                let kw = self.bump();
                let name = self.binding_ident()?;
                let (fields, getters, braces) = self.fields(true)?;
                self.check_getters(&fields, &getters, text == "error");
                let d = DataDecl {
                    span: kw.to(braces),
                    kw,
                    name,
                    fields,
                    getters,
                };
                if text == "struct" {
                    StmtKind::Struct(d)
                } else {
                    StmtKind::Error(d)
                }
            }
            (TokenKind::Ident, "enum") if self.peek(1).kind == TokenKind::Ident => {
                StmtKind::Enum(self.enum_decl()?)
            }
            (TokenKind::Ident, "service")
                if self.peek(1).kind == TokenKind::Ident && self.peek_is(2, "{") =>
            {
                StmtKind::Service(self.service()?)
            }
            (TokenKind::Ident, "layer") if self.peek(1).kind == TokenKind::Ident => {
                StmtKind::Layer(self.layer()?)
            }
            (TokenKind::Ident, "switch") => {
                return removed("'switch' is not part of the language; use match");
            }
            (TokenKind::Ident, "class") => {
                return removed(
                    "Classes are not part of the language; use struct, error or service",
                );
            }
            (TokenKind::Ident, "namespace" | "module" | "declare" | "abstract")
                if self.peek(1).kind == TokenKind::Ident && !self.peek(1).nl =>
            {
                return removed("Namespaces and ambient declarations are not part of the language");
            }
            _ => StmtKind::Expr(self.expr()?),
        };
        Ok(Stmt {
            kind,
            span: Span::new(start, self.prev_end()),
        })
    }

    fn var_stmt(&mut self) -> PResult<StmtKind> {
        let kw = self.bump();
        let kind = if kw.text(self.src) == "const" {
            VarKind::Const
        } else {
            VarKind::Let
        };
        let mut decls = Vec::new();
        loop {
            let start = self.tok().start;
            let pattern = self.pattern()?;
            let ty = if self.eat(":").is_some() {
                Some(self.ty(TypeCtx::Normal)?)
            } else {
                None
            };
            let init = if self.eat("=").is_some() {
                Some(self.expr()?)
            } else {
                None
            };
            decls.push(Decl {
                span: Span::new(start, self.prev_end()),
                pattern,
                ty,
                init,
            });
            if self.eat(",").is_none() {
                break;
            }
        }
        let mut release = None;
        // `release` cannot start a statement, so on the next line it still belongs to the
        // declaration.
        if self.is("release") {
            let rkw = self.bump();
            if decls.len() != 1 || decls[0].init.is_none() || kind != VarKind::Const {
                return Err(syntax(
                    "'release' follows a single 'const' declaration with a value",
                    rkw,
                ));
            }
            let body = if self.is("{") {
                let b = self.block()?;
                Stmt {
                    span: b.span,
                    kind: StmtKind::Block(b),
                }
            } else {
                self.stmt()?
            };
            release = Some(Release {
                kw: rkw,
                body: Box::new(body),
            });
        }
        Ok(StmtKind::Var {
            kw,
            kind,
            decls,
            release,
        })
    }

    fn for_stmt(&mut self) -> PResult<StmtKind> {
        let kw = self.bump();
        if self.is("await") {
            let t = self.tok();
            return Err(Diagnostic::new(
                REMOVED,
                "'for await' is not part of the language",
                t.start,
                t.end,
            ));
        }
        let open = self.expect("(")?;
        let save = self.pos;
        if self.is("const") || self.is("let") {
            let decl_kw = self.bump();
            if let Ok(pattern) = self.with_nl(false, |p| p.pattern())
                && (self.is("of") || self.is("in"))
            {
                return Ok(StmtKind::ForOf(self.for_of_rest(kw, decl_kw, pattern)?));
            }
            self.pos = save;
        } else if self.tok().kind == TokenKind::Ident && self.peek_is(1, "in") {
            let t = self.peek(1);
            return Err(Diagnostic::new(
                REMOVED,
                "'for … in' is not part of the language; use for (const k of Object.keys(obj))",
                t.start,
                t.end,
            ));
        } else if self.tok().kind == TokenKind::Ident
            && (self.peek_is(1, "of") || self.peek_is(1, "in"))
        {
            return Err(syntax(
                "Declare the loop variable: for (const x of xs)",
                self.tok().into_span(),
            ));
        }
        let (init, test, update) = self.with_nl(false, |p| {
            let init = if p.is(";") {
                None
            } else if p.is("const") || p.is("let") {
                let start = p.tok().start;
                let k = p.var_stmt()?;
                Some(Box::new(Stmt {
                    kind: k,
                    span: Span::new(start, p.prev_end()),
                }))
            } else {
                let e = p.expr()?;
                Some(Box::new(Stmt {
                    span: e.span,
                    kind: StmtKind::Expr(e),
                }))
            };
            p.expect(";")?;
            let test = if p.is(";") { None } else { Some(p.expr()?) };
            p.expect(";")?;
            let mut update = Vec::new();
            while !p.is(")") {
                update.push(p.expr()?);
                if p.eat(",").is_none() {
                    break;
                }
            }
            Ok((init, test, update))
        })?;
        let close = self.expect(")")?;
        let body = self.body_block("for")?;
        Ok(StmtKind::ForC {
            kw,
            head: open.to(close),
            init,
            test,
            update,
            body,
        })
    }

    fn import(&mut self) -> PResult<ImportDecl> {
        let kw = self.bump();
        let mut bindings = Vec::new();
        if self.tok().kind == TokenKind::String {
            let s = self.bump();
            return Ok(ImportDecl {
                span: kw.to(s),
                bindings,
            });
        }
        let all_type = self.is("type") && !self.peek_is(1, "from") && !self.peek_is(1, ",");
        if all_type {
            self.bump();
        }
        if self.tok().kind == TokenKind::Ident && !self.is("from") {
            let s = self.import_binding()?;
            bindings.push((s, all_type));
            self.eat(",");
        }
        if self.is("*") {
            self.bump();
            self.expect("as")?;
            let s = self.import_binding()?;
            bindings.push((s, all_type));
        } else if self.is("{") {
            self.bump();
            self.with_nl(false, |p| {
                while !p.is("}") {
                    let ty = all_type
                        || (p.is("type")
                            && p.peek(1).kind == TokenKind::Ident
                            && !p.peek_is(1, "as")
                            && !p.peek_is(1, ",")
                            && !p.peek_is(1, "}"));
                    if p.is("type") && ty && !all_type {
                        p.bump();
                    }
                    let name = if p.tok().kind == TokenKind::String {
                        p.bump()
                    } else {
                        p.ident()?
                    };
                    let local = if p.eat("as").is_some() {
                        p.ident()?
                    } else {
                        name
                    };
                    p.check_name(local, true);
                    bindings.push((local, ty));
                    if p.eat(",").is_none() {
                        break;
                    }
                }
                Ok(())
            })?;
            self.expect("}")?;
        }
        self.expect("from")?;
        if self.tok().kind != TokenKind::String {
            return Err(self.unexpected("a module name"));
        }
        let mut end = self.bump();
        if self.is("with") && self.peek_is(1, "{") {
            self.bump();
            end = self.skip_group("{", "}")?;
        }
        Ok(ImportDecl {
            span: kw.to(end),
            bindings,
        })
    }

    fn export(&mut self) -> PResult<StmtKind> {
        let kw = self.bump();
        if self.is("default") {
            self.bump();
            return Ok(StmtKind::ExportDefault {
                kw,
                expr: self.expr()?,
            });
        }
        if self.is("{") || self.is("*") || (self.is("type") && self.peek_is(1, "{")) {
            self.eat("type");
            if self.is("{") {
                self.skip_group("{", "}")?;
            } else {
                self.bump();
                if self.eat("as").is_some() {
                    self.ident()?;
                }
            }
            if self.eat("from").is_some() {
                if self.tok().kind != TokenKind::String {
                    return Err(self.unexpected("a module name"));
                }
                self.bump();
            }
            return Ok(StmtKind::ExportList);
        }
        let decl = self.stmt()?;
        let ok = matches!(
            decl.kind,
            StmtKind::Var { .. }
                | StmtKind::Fn(_)
                | StmtKind::Function(_)
                | StmtKind::TypeAlias(_)
                | StmtKind::Interface { .. }
                | StmtKind::Struct(_)
                | StmtKind::Enum(_)
                | StmtKind::Error(_)
                | StmtKind::Service(_)
                | StmtKind::Layer(_)
        );
        if !ok {
            return Err(syntax("Only declarations can be exported", decl.span));
        }
        Ok(StmtKind::Export {
            kw,
            decl: Box::new(decl),
        })
    }

    fn type_alias(&mut self) -> PResult<TypeAlias> {
        let kw = self.bump();
        let name = self.binding_ident()?;
        let type_params = if self.is("<") {
            Some(self.skip_group("<", ">")?)
        } else {
            None
        };
        self.expect("=")?;
        let save = self.pos;
        let field = if type_params.is_none() {
            self.with_nl(false, |p| p.field_ty()).ok()
        } else {
            None
        };
        let field_end = self.pos;
        self.pos = save;
        let rhs = self.ty(TypeCtx::Normal)?;
        let field = field.filter(|_| field_end == self.pos);
        let checks = if self.is("where") {
            if field.is_none() {
                let t = self.tok();
                return Err(Diagnostic::new(
                    SCHEMA,
                    "'where' needs a type built from field types",
                    t.start,
                    t.end,
                ));
            }
            self.where_checks()?
        } else {
            vec![]
        };
        Ok(TypeAlias {
            span: kw.to(Span::new(self.prev_end(), self.prev_end())),
            kw,
            name,
            type_params,
            rhs,
            field,
            checks,
        })
    }

    fn interface(&mut self) -> PResult<StmtKind> {
        self.bump();
        let name = self.binding_ident()?;
        if self.is("<") {
            self.skip_group("<", ">")?;
        }
        if self.eat("extends").is_some() {
            loop {
                self.ty(TypeCtx::Normal)?;
                if self.eat(",").is_none() {
                    break;
                }
            }
        }
        self.skip_group("{", "}")?;
        Ok(StmtKind::Interface { name })
    }

    fn enum_decl(&mut self) -> PResult<EnumDecl> {
        let kw = self.bump();
        let name = self.binding_ident()?;
        self.expect("{")?;
        let mut variants = Vec::new();
        self.with_nl(true, |p| {
            while !p.is("}") {
                let vname = p.ident()?;
                if !vname.text(p.src).as_bytes()[0].is_ascii_uppercase() {
                    return Err(syntax(
                        "Variant names start with an uppercase letter",
                        vname,
                    ));
                }
                if p.is("=") {
                    return Err(Diagnostic::new(
                        REMOVED,
                        "Enum members do not have values; each variant is a tagged value",
                        p.tok().start,
                        p.tok().end,
                    ));
                }
                let (fields, end) = if p.is("{") {
                    let (fields, _, end) = p.fields(false)?;
                    (fields, end)
                } else {
                    (vec![], vname)
                };
                variants.push(VariantDecl {
                    span: vname.to(end),
                    name: vname,
                    fields,
                });
                if p.eat(",").is_none() && !p.is("}") && !p.tok().nl {
                    return Err(p.unexpected("',' or a new line"));
                }
            }
            Ok(())
        })?;
        let close = self.expect("}")?;
        Ok(EnumDecl {
            span: kw.to(close),
            kw,
            name,
            variants,
        })
    }

    fn service(&mut self) -> PResult<ServiceDecl> {
        let kw = self.bump();
        let name = self.binding_ident()?;
        self.expect("{")?;
        let mut methods = Vec::new();
        self.with_nl(true, |p| {
            while !p.is("}") {
                let mkw = p.expect("fn")?;
                let mname = p.ident()?;
                let params = p.params()?;
                let sig = p.signature()?;
                methods.push(MethodSig {
                    span: mkw.to(Span::new(p.prev_end(), p.prev_end())),
                    kw: mkw,
                    name: mname,
                    params,
                    sig,
                });
                if !p.is("}") && !p.tok().nl {
                    return Err(p.unexpected("a new line"));
                }
            }
            Ok(())
        })?;
        let close = self.expect("}")?;
        Ok(ServiceDecl {
            span: kw.to(close),
            kw,
            name,
            methods,
        })
    }

    fn layer(&mut self) -> PResult<LayerDecl> {
        let kw = self.bump();
        let name = self.binding_ident()?;
        let params = if self.is("(") {
            Some(self.params()?)
        } else {
            None
        };
        self.expect(":")?;
        let mut service = self.ident()?;
        while self.is(".") && self.peek(1).kind == TokenKind::Ident {
            self.bump();
            service = service.to(self.bump());
        }
        let body = self.block()?;
        Ok(LayerDecl {
            span: kw.to(body.span),
            kw,
            name,
            params,
            service,
            body,
        })
    }
}

trait IntoSpan {
    fn into_span(self) -> Span;
}

impl IntoSpan for Token {
    fn into_span(self) -> Span {
        span_of(&self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Module {
        let (m, d) = parse_module(src);
        assert!(d.is_empty(), "{d:?}");
        m
    }

    #[test]
    fn newline_ends_statement_but_not_method_chain() {
        let m = parse("const a = f()\n  .pipe(g)!\nh()");
        assert_eq!(m.stmts.len(), 2);
    }

    #[test]
    fn leading_variant_starts_new_statement() {
        let m = parse("fn f() {\n  log()!\n  .Pending()\n}");
        let StmtKind::Fn(f) = &m.stmts[0].kind else {
            panic!()
        };
        assert_eq!(f.body.stmts.len(), 2);
    }

    #[test]
    fn signature_types_end_at_keywords() {
        let m = parse("fn f(x: number): { a: string } throws E | F uses R { x }");
        let StmtKind::Fn(f) = &m.stmts[0].kind else {
            panic!()
        };
        let src = "fn f(x: number): { a: string } throws E | F uses R { x }";
        assert_eq!(f.sig.result.unwrap().text(src), "{ a: string }");
        assert_eq!(f.sig.throws.unwrap().text(src), "E | F");
        assert_eq!(f.sig.uses.unwrap().text(src), "R");
    }

    #[test]
    fn type_args_versus_comparison() {
        parse("const a = f<string>(x)\nconst b = c < d\nconst e = g > (h)");
    }

    #[test]
    fn type_args_with_semicolons_inside_brackets() {
        let call = |src: &str| {
            let m = parse(src);
            let StmtKind::Var { decls, .. } = &m.stmts[0].kind else {
                panic!("{src}: not a declaration")
            };
            let mut e = decls[0].init.as_ref().unwrap();
            while let ExprKind::Member { obj, .. } = &e.kind {
                e = obj;
            }
            match &e.kind {
                ExprKind::Call { type_args, .. } => type_args.map(|t| t.text(src).to_string()),
                _ => None,
            }
        };
        assert_eq!(
            call("const t = init.context<{ root: string; directory: string }>()").as_deref(),
            Some("<{ root: string; directory: string }>")
        );
        assert_eq!(
            call("const t = f<Array<{ a: string; b: number }>>(1)").as_deref(),
            Some("<Array<{ a: string; b: number }>>")
        );
        assert_eq!(
            call("const t = f<(x: { a: string; b: number }) => void>(g)").as_deref(),
            Some("<(x: { a: string; b: number }) => void>")
        );
        // Outside brackets, `;` and `=` still end a comparison.
        let m =
            parse("a < b; c > (d)\nconst e = (a < b) === (c > (d))\nif (a < b) { c = d > (e) }");
        assert_eq!(m.stmts.len(), 4);
        let StmtKind::Expr(e) = &m.stmts[0].kind else {
            panic!("not an expression")
        };
        assert!(matches!(e.kind, ExprKind::Binary { .. }));
    }

    #[test]
    fn reserved_binding_is_reported() {
        let (_, d) = parse_module("const match = 1");
        assert_eq!(d[0].code, RESERVED);
    }

    #[test]
    fn conditional_operator() {
        let m = parse("const a = b ? c : d\nconst e = f\n  ? .Cash()\n  : (x): number => x");
        assert_eq!(m.stmts.len(), 2);
        let StmtKind::Var { decls, .. } = &m.stmts[1].kind else {
            panic!()
        };
        let Some(Expr {
            kind: ExprKind::Cond { els, .. },
            ..
        }) = &decls[0].init
        else {
            panic!()
        };
        assert!(matches!(els.kind, ExprKind::Arrow(_)));
    }

    #[test]
    fn semicolons_end_statements() {
        let m = parse("a(); b();;\nc()\n;\nfn f() { ; d(); }");
        assert_eq!(m.stmts.len(), 4);
    }

    #[test]
    fn operator_at_line_start_continues() {
        let m = parse("const a = b\n  + c\n  ?? d\nconst e = f\n  && g");
        assert_eq!(m.stmts.len(), 2);
    }

    #[test]
    fn if_is_a_statement() {
        let (_, d) = parse_module("const a = if (b) { c } else { d }");
        assert_eq!(d[0].code, REMOVED);
    }

    #[test]
    fn each_collects_and_for_does_not() {
        let m = parse("const a = each (const x of xs) { x }");
        let StmtKind::Var { decls, .. } = &m.stmts[0].kind else {
            panic!()
        };
        assert!(matches!(
            decls[0].init.as_ref().unwrap().kind,
            ExprKind::Each(_)
        ));
        let (_, d) = parse_module("const a = for (const x of xs) { x }");
        assert_eq!(d[0].code, REMOVED);
        let (_, d) = parse_module("const each = 1");
        assert_eq!(d[0].code, RESERVED);
    }
}
