//! Turns the syntax tree into a document.
//!
//! The layout follows Prettier. The printer never adds or removes parentheses, and it only breaks
//! lines where the language's newline rules let the expression continue: after an operator or an
//! opening bracket, and before `?`, `:` or a `.` that is not followed by an uppercase letter.

use super::FormatOptions;
use super::TrailingComma;
use super::doc::*;
use crate::ast::*;
use crate::cat;
use crate::scanner::{Token, TokenKind, tokenize};

pub(super) struct Comment {
    pub start: u32,
    pub end: u32,
    /// `// …` rather than `/* … */`.
    pub line: bool,
}

/// A list item with its comments attached.
pub(super) struct Attached {
    pub doc: Doc,
    /// The source has a blank line before the item.
    pub blank_before: bool,
}

/// How a binary expression indents the lines after its first operand.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BinCtx {
    Indent,
    /// The enclosing construct indents already, as after `=`.
    NoIndent,
    /// Inside the parentheses of `if`, `while` or `do … while`.
    Parens,
}

enum Layout {
    /// `x = value`, never broken after the operator.
    Never,
    /// `x =\n  value` when the value does not fit.
    BreakAfter,
    /// Broken after the operator only when the start of the value does not fit.
    Fluid,
}

pub(super) struct Printer<'a> {
    pub src: &'a str,
    pub opts: &'a FormatOptions,
    pub tokens: Vec<Token>,
    pub comments: Vec<Comment>,
    pub used: Vec<bool>,
    /// Template literals that span lines, whose text must stay as written.
    pub templates: Vec<(u32, u32)>,
    next_id: usize,
}

impl<'a> Printer<'a> {
    pub fn new(
        src: &'a str,
        opts: &'a FormatOptions,
        tokens: Vec<Token>,
        comments: Vec<(u32, u32)>,
    ) -> Self {
        let templates = tokens
            .iter()
            .filter(|t| {
                t.kind == TokenKind::Template
                    && src[t.start as usize..t.end as usize].contains('\n')
            })
            .map(|t| (t.start, t.end))
            .collect();
        let comments: Vec<Comment> = comments
            .into_iter()
            .map(|(start, end)| Comment {
                start,
                end,
                line: src[start as usize..].starts_with("//"),
            })
            .collect();
        let used = vec![false; comments.len()];
        Printer {
            src,
            opts,
            tokens,
            comments,
            used,
            templates,
            next_id: 0,
        }
    }

    // ---------------------------------------------------------------- helpers

    pub fn text(&self, s: Span) -> &'a str {
        s.text(self.src)
    }

    fn src_doc(&self, s: Span) -> Doc {
        Doc::Text(self.text(s).to_string())
    }

    fn id(&mut self) -> GroupId {
        self.next_id += 1;
        self.next_id
    }

    fn semi(&self) -> Doc {
        if self.opts.semi { Doc::from(";") } else { NIL }
    }

    pub(super) fn newline_between(&self, from: u32, to: u32) -> bool {
        from < to && self.src[from as usize..to as usize].contains('\n')
    }

    pub(super) fn blank_between(&self, from: u32, to: u32) -> bool {
        from < to
            && self.src[from as usize..to as usize]
                .bytes()
                .filter(|b| *b == b'\n')
                .count()
                >= 2
    }

    /// The first token at or after `from` with this text.
    fn find_token(&self, from: u32, text: &str) -> Option<Token> {
        let i = self.tokens.partition_point(|t| t.start < from);
        self.tokens[i..]
            .iter()
            .find(|t| t.kind != TokenKind::Eof && self.text(Span::new(t.start, t.end)) == text)
            .copied()
    }

    pub(super) fn trailing_comma(&self, es5: bool) -> Doc {
        let on = match self.opts.trailing_comma {
            TrailingComma::All => true,
            TrailingComma::Es5 => es5,
            TrailingComma::None => false,
        };
        if on {
            if_break(Doc::from(","), NIL)
        } else {
            NIL
        }
    }

    // ---------------------------------------------------------------- comments

    /// Unused comments inside `[from, to)`, marked as used.
    pub fn take_comments(&mut self, from: u32, to: u32) -> Vec<usize> {
        let mut out = Vec::new();
        for (i, c) in self.comments.iter().enumerate() {
            if !self.used[i] && c.start >= from && c.end <= to {
                out.push(i);
            }
        }
        for &i in &out {
            self.used[i] = true;
        }
        out
    }

    pub fn has_unused(&self, span: Span) -> bool {
        self.comments
            .iter()
            .enumerate()
            .any(|(i, c)| !self.used[i] && c.start >= span.start && c.end <= span.end)
    }

    pub fn mark_used(&mut self, span: Span) {
        for (i, c) in self.comments.iter().enumerate() {
            if c.start >= span.start && c.end <= span.end {
                self.used[i] = true;
            }
        }
    }

    pub fn comment_doc(&self, i: usize) -> Doc {
        let c = &self.comments[i];
        let text = self.text(Span::new(c.start, c.end));
        if c.line || !text.contains('\n') {
            return Doc::from(text.trim_end());
        }
        // A block comment whose lines start with `*` is re-indented; any other is kept as written.
        let lines: Vec<&str> = text.split('\n').collect();
        if lines[1..].iter().all(|l| l.trim_start().starts_with('*')) {
            let mut parts = vec![Doc::from(lines[0].trim_end())];
            for l in &lines[1..] {
                parts.push(hardline());
                parts.push(Doc::from(format!(" {}", l.trim())));
            }
            return concat(parts);
        }
        Doc::from(text)
    }

    /// Attaches the comments around list items: comments on the same line after an item follow
    /// it, the others precede the next item. Returns the items and the comments after the last.
    pub fn attach(&mut self, items: Vec<(Span, Doc)>, inner: Span) -> (Vec<Attached>, Vec<Doc>) {
        let (items, dangling) = self.attach_with_blanks(items, inner);
        (items, dangling.into_iter().map(|a| a.doc).collect())
    }

    /// Like [`Printer::attach`], keeping whether each comment after the last item follows a
    /// blank line.
    pub fn attach_with_blanks(
        &mut self,
        items: Vec<(Span, Doc)>,
        inner: Span,
    ) -> (Vec<Attached>, Vec<Attached>) {
        let starts: Vec<u32> = items.iter().map(|(s, _)| s.start).collect();
        let mut out = Vec::with_capacity(items.len());
        let mut cursor = inner.start;
        for (idx, (span, doc)) in items.into_iter().enumerate() {
            let gap = self.take_comments(cursor, span.start);
            let first = gap
                .first()
                .map(|&c| self.comments[c].start)
                .unwrap_or(span.start);
            let blank_before = idx > 0 && self.blank_between(cursor, first);
            let mut parts = Vec::new();
            for (k, &c) in gap.iter().enumerate() {
                let next = gap
                    .get(k + 1)
                    .map(|&n| self.comments[n].start)
                    .unwrap_or(span.start);
                parts.push(self.comment_doc(c));
                let end = self.comments[c].end;
                if self.comments[c].line || self.newline_between(end, next) {
                    parts.push(hardline());
                    if self.blank_between(end, next) {
                        parts.push(hardline());
                    }
                } else {
                    parts.push(Doc::from(" "));
                }
            }
            parts.push(doc);
            let limit = starts.get(idx + 1).copied().unwrap_or(inner.end);
            let mut end = span.end;
            for c in self.take_trailing(span.end, limit) {
                let cm = &self.comments[c];
                let text = self
                    .text(Span::new(cm.start, cm.end))
                    .trim_end()
                    .to_string();
                if cm.line {
                    parts.push(line_suffix(Doc::from(format!(" {text}"))));
                    parts.push(Doc::BreakParent);
                } else {
                    parts.push(Doc::from(format!(" {text}")));
                }
                end = cm.end;
            }
            cursor = end.max(span.end);
            out.push(Attached {
                doc: concat(parts),
                blank_before,
            });
        }
        let rest = self.take_comments(cursor, inner.end);
        let mut dangling = Vec::new();
        let mut prev = cursor;
        for &c in &rest {
            let blank_before = !out.is_empty() && self.blank_between(prev, self.comments[c].start);
            prev = self.comments[c].end;
            dangling.push(Attached {
                doc: self.comment_doc(c),
                blank_before,
            });
        }
        (out, dangling)
    }

    /// Comments that start on the same line as `from`, before `limit`, in order.
    fn take_trailing(&mut self, from: u32, limit: u32) -> Vec<usize> {
        let mut out = Vec::new();
        let mut end = from;
        for i in 0..self.comments.len() {
            let c = &self.comments[i];
            if self.used[i] || c.start < from || c.end > limit {
                continue;
            }
            if self.newline_between(end, c.start) {
                break;
            }
            out.push(i);
            end = c.end;
        }
        for &i in &out {
            self.used[i] = true;
        }
        out
    }

    /// Items one per line, keeping single blank lines, then the dangling comments.
    pub fn join_lines(&self, items: Vec<Attached>, dangling: Vec<Doc>) -> Doc {
        let dangling = dangling
            .into_iter()
            .map(|doc| Attached {
                doc,
                blank_before: false,
            })
            .collect();
        self.join_all_lines(items, dangling)
    }

    fn join_all_lines(&self, items: Vec<Attached>, dangling: Vec<Attached>) -> Doc {
        let mut parts = Vec::new();
        for it in items.into_iter().chain(dangling) {
            if !parts.is_empty() {
                parts.push(hardline());
                if it.blank_before {
                    parts.push(hardline());
                }
            }
            parts.push(it.doc);
        }
        concat(parts)
    }

    /// Items separated by `sep` and `line`, with a blank line kept when the list breaks.
    pub fn join_sep(&self, items: Vec<Attached>, sep: Doc, line_doc: Doc) -> Doc {
        let mut parts = Vec::new();
        for (i, it) in items.into_iter().enumerate() {
            if i > 0 {
                parts.push(sep.clone());
                parts.push(line_doc.clone());
                if it.blank_before {
                    parts.push(softline());
                }
            }
            parts.push(it.doc);
        }
        concat(parts)
    }

    /// The source text of `span` with its lines re-indented, for code the printer does not
    /// lay out itself.
    pub fn verbatim(&self, span: Span) -> Doc {
        let text = self.text(span);
        let line_start = self.src[..span.start as usize]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        let base = self.src[line_start..span.start as usize]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();
        let mut parts = Vec::new();
        let mut offset = span.start as usize;
        for (i, l) in text.split('\n').enumerate() {
            if i == 0 {
                parts.push(Doc::from(l.trim_end()));
            } else {
                let nl = (offset - 1) as u32;
                if self.templates.iter().any(|&(s, e)| s < nl && nl < e) {
                    parts.push(literalline());
                    parts.push(Doc::from(l));
                } else if l.trim().is_empty() {
                    parts.push(hardline());
                } else {
                    let lead = l.chars().take_while(|c| *c == ' ' || *c == '\t').count();
                    let keep: String = l.chars().skip(lead.min(base)).collect();
                    parts.push(hardline());
                    parts.push(Doc::from(keep.trim_end().to_string()));
                }
            }
            offset += l.len() + 1;
        }
        concat(parts)
    }

    // ---------------------------------------------------------------- statements

    pub fn module(&mut self, m: &Module) -> Doc {
        let inner = Span::new(0, self.src.len() as u32);
        let body = self.stmts(&m.stmts, inner);
        cat![body, hardline()]
    }

    /// The statements of a block or module between the bounds of `inner`.
    pub fn stmts(&mut self, stmts: &[Stmt], inner: Span) -> Doc {
        let mut items = Vec::new();
        for (i, s) in stmts.iter().enumerate() {
            let mut d = self.stmt(s);
            if i > 0 && !self.opts.semi && self.starts_with_operator(s) {
                d = cat![";", d];
            }
            items.push((s.span, d));
        }
        let (items, dangling) = self.attach_with_blanks(items, inner);
        self.join_all_lines(items, dangling)
    }

    /// A statement whose first token would continue the previous line, such as unary `-`.
    fn starts_with_operator(&self, s: &Stmt) -> bool {
        let i = self.tokens.partition_point(|t| t.start < s.span.start);
        let Some(t) = self.tokens.get(i) else {
            return false;
        };
        t.kind == TokenKind::Punct
            && matches!(
                self.text(Span::new(t.start, t.end)),
                "+" | "-" | "*" | "/" | "%" | "<" | "=" | "?" | ":" | "|" | "&"
            )
    }

    /// A statement with its semicolon. Code that has comments the printer cannot place is
    /// printed as written.
    pub fn stmt(&mut self, s: &Stmt) -> Doc {
        let d = self.stmt_inner(s);
        if self.has_unused(s.span) {
            self.mark_used(s.span);
            return cat![self.verbatim(s.span), self.semi_for(&s.kind)];
        }
        cat![d, self.semi_for(&s.kind)]
    }

    fn semi_for(&self, k: &StmtKind) -> Doc {
        if needs_semi(k) { self.semi() } else { NIL }
    }

    fn stmt_inner(&mut self, s: &Stmt) -> Doc {
        match &s.kind {
            StmtKind::Expr(e) => self.expr(e),
            StmtKind::Var {
                kind,
                decls,
                release,
                ..
            } => self.var(*kind, decls, release.as_ref(), true),
            StmtKind::Fn(f) => self.fn_def(f, false),
            StmtKind::Function(f) => self.function(f, false),
            StmtKind::If(n) => self.if_node(n),
            StmtKind::ForOf(f) => self.for_of(f, "for"),
            StmtKind::ForC {
                init,
                test,
                update,
                body,
                ..
            } => self.for_c(init.as_deref(), test.as_ref(), update, body),
            StmtKind::While { cond, body, .. } => {
                cat![self.paren_head("while", cond), " ", self.block(body)]
            }
            StmtKind::DoWhile { body, cond, .. } => {
                cat!["do ", self.block(body), " ", self.paren_head("while", cond)]
            }
            StmtKind::Break(_) => Doc::from("break"),
            StmtKind::Continue(_) => Doc::from("continue"),
            StmtKind::Return { arg, .. } => match arg {
                Some(e) => self.keyword_arg("return", e),
                None => Doc::from("return"),
            },
            StmtKind::Throw { arg, .. } => self.keyword_arg("throw", arg),
            StmtKind::Try(t) => self.try_node(t, false),
            StmtKind::Match(m) => self.match_node(m),
            StmtKind::Scope { body, .. } => cat!["scope ", self.block(body)],
            StmtKind::Defer { body, .. } => {
                let inner = self.stmt_inner(body);
                cat!["defer ", inner]
            }
            StmtKind::Block(b) => self.block(b),
            StmtKind::Import(_) | StmtKind::ExportList => self.tokens_doc(s.span, TokCtx::List),
            StmtKind::Interface { .. } => self.tokens_doc(s.span, TokCtx::Interface),
            StmtKind::Export { decl, .. } => {
                let inner = self.stmt_inner(decl);
                cat!["export ", inner]
            }
            StmtKind::ExportDefault { expr, .. } => cat!["export default ", self.expr(expr)],
            StmtKind::TypeAlias(a) => self.type_alias(a),
            StmtKind::Struct(d) => self.data("struct", d),
            StmtKind::Error(d) => self.data("error", d),
            StmtKind::Enum(e) => self.enum_decl(e),
            StmtKind::Service(d) => self.service(d),
            StmtKind::Layer(d) => self.layer(d),
        }
    }

    /// `return x` or `throw x`. A binary expression that breaks goes into parentheses, as in
    /// Prettier.
    fn keyword_arg(&mut self, kw: &str, e: &Expr) -> Doc {
        if let ExprKind::Binary { .. } = e.kind {
            let b = self.binary(e, BinCtx::NoIndent);
            return group(cat![
                kw,
                " ",
                if_break(Doc::from("("), NIL),
                indent(cat![softline(), b]),
                softline(),
                if_break(Doc::from(")"), NIL)
            ]);
        }
        cat![kw, " ", self.expr(e)]
    }

    pub fn block(&mut self, b: &Block) -> Doc {
        let inner = Span::new(b.span.start + 1, b.span.end - 1);
        if b.stmts.is_empty() {
            let comments = self.take_comments(inner.start, inner.end);
            if comments.is_empty() {
                return Doc::from("{}");
            }
            let docs = comments.iter().map(|&c| self.comment_doc(c)).collect();
            return cat![
                "{",
                indent(cat![hardline(), join(hardline(), docs)]),
                hardline(),
                "}"
            ];
        }
        let body = self.stmts(&b.stmts, inner);
        cat!["{", indent(cat![hardline(), body]), hardline(), "}"]
    }

    /// `const a = 1`. Several declarations with values go one per line as a statement, but stay on
    /// one line in the header of a `for`.
    fn var(&mut self, kind: VarKind, decls: &[Decl], release: Option<&Release>, stmt: bool) -> Doc {
        let kw = match kind {
            VarKind::Const => "const",
            VarKind::Let => "let",
        };
        let printed: Vec<Doc> = decls.iter().map(|d| self.decl(d)).collect();
        let mut d = if stmt && printed.len() > 1 && decls.iter().any(|d| d.init.is_some()) {
            let mut it = printed.into_iter();
            let first = it.next().unwrap();
            let rest: Vec<Doc> = it.collect();
            cat![
                kw,
                " ",
                first,
                indent(concat(
                    rest.into_iter().map(|r| cat![",", hardline(), r]).collect()
                ))
            ]
        } else {
            cat![kw, " ", join(Doc::from(", "), printed)]
        };
        if let Some(r) = release {
            let body = self.stmt_inner(&r.body);
            // `release` moves to the next line when it does not fit after the declaration.
            d = cat![d, group(indent(cat![line(), "release ", body]))];
        }
        d
    }

    fn decl(&mut self, d: &Decl) -> Doc {
        let mut left = self.pattern(&d.pattern);
        if let Some(t) = d.ty {
            left = cat![left, ": ", self.ty(t)];
        }
        match &d.init {
            Some(init) => self.assignment(left, " =", init),
            None => left,
        }
    }

    fn if_node(&mut self, n: &IfNode) -> Doc {
        let mut d = cat![self.paren_head("if", &n.cond), " ", self.block(&n.then)];
        match &n.els {
            Some((_, Else::Block(b))) => d = cat![d, " else ", self.block(b)],
            Some((_, Else::If(i))) => d = cat![d, " else ", self.if_node(i)],
            None => {}
        }
        d
    }

    /// `kw (cond)`, with the condition on its own lines when it does not fit.
    fn paren_head(&mut self, kw: &str, cond: &Expr) -> Doc {
        let c = self.expr_ctx(cond, BinCtx::Parens);
        group(cat![kw, " (", indent(cat![softline(), c]), softline(), ")"])
    }

    fn for_of(&mut self, f: &ForOf, kw: &str) -> Doc {
        let decl = self.text(f.decl_kw);
        let pat = self.pattern(&f.pattern);
        let iter = self.expr(&f.iter);
        let mut d = cat![kw, " (", decl, " ", pat, " of ", iter, ")"];
        if let Some((_, limit)) = &f.par {
            d = cat![d, " par ", self.expr(limit)];
        }
        cat![d, " ", self.block(&f.body)]
    }

    fn for_c(
        &mut self,
        init: Option<&Stmt>,
        test: Option<&Expr>,
        update: &[Expr],
        body: &Block,
    ) -> Doc {
        let block = |p: &mut Self| p.block(body);
        if init.is_none() && test.is_none() && update.is_empty() {
            let b = block(self);
            return cat!["for (;;) ", b];
        }
        let i = match init.map(|s| &s.kind) {
            Some(StmtKind::Var {
                kind,
                decls,
                release,
                ..
            }) => self.var(*kind, decls, release.as_ref(), false),
            Some(_) => self.stmt_inner(init.unwrap()),
            None => NIL,
        };
        let t = test.map(|e| self.expr(e)).unwrap_or(NIL);
        let u: Vec<Doc> = update.iter().map(|e| self.expr(e)).collect();
        let u = join(Doc::from(", "), u);
        let head = group(cat![
            "for (",
            indent(cat![softline(), i, ";", line(), t, ";", line(), u]),
            softline(),
            ")"
        ]);
        cat![head, " ", block(self)]
    }

    /// A block that starts with comments written before it, as Prettier moves a comment before
    /// `catch` or `finally` into its block.
    fn block_after_comments(&mut self, b: &Block, lead: Vec<usize>) -> Doc {
        if lead.is_empty() {
            return self.block(b);
        }
        let mut docs: Vec<Doc> = lead.iter().map(|&c| self.comment_doc(c)).collect();
        let inner = Span::new(b.span.start + 1, b.span.end - 1);
        if b.stmts.is_empty() {
            for c in self.take_comments(inner.start, inner.end) {
                docs.push(self.comment_doc(c));
            }
        } else {
            docs.push(self.stmts(&b.stmts, inner));
        }
        cat![
            "{",
            indent(cat![hardline(), join(hardline(), docs)]),
            hardline(),
            "}"
        ]
    }

    /// A `try`. One used as a value stays on one line as the author wrote it; see
    /// [`Printer::one_line_try`].
    fn try_node(&mut self, t: &TryNode, value: bool) -> Doc {
        let one_line = value && self.one_line_try(t);
        let mut d = cat!["try ", self.try_block(&t.body, one_line)];
        let mut prev = t.body.span.end;
        for c in &t.catches {
            let lead = self.take_comments(prev, c.kw.start);
            prev = c.body.span.end;
            let head = match &c.kind {
                CatchKind::All(Some(name)) => cat!["catch (", self.src_doc(*name), ")"],
                CatchKind::All(None) => Doc::from("catch"),
                CatchKind::Tags { tags, bind } => {
                    let ts: Vec<Doc> = tags
                        .iter()
                        .map(|t| cat![".", self.src_doc(t.name)])
                        .collect();
                    let tags = join(Doc::from(" | "), ts);
                    match bind {
                        Some(b) => cat!["catch (", self.pattern(b), ": ", tags, ")"],
                        None => cat!["catch ", tags],
                    }
                }
            };
            let body = if one_line {
                self.try_block(&c.body, true)
            } else {
                self.block_after_comments(&c.body, lead)
            };
            d = cat![d, " ", head, " ", body];
        }
        if let Some((kw, b)) = &t.finally {
            let lead = self.take_comments(prev, kw.start);
            let body = self.block_after_comments(b, lead);
            d = cat![d, " finally ", body];
        }
        if one_line { group(d) } else { d }
    }

    /// Whether a `try` used as a value may stay on one line: each of its blocks holds one
    /// expression, it has no `finally` and no comments, and, as with an object in Prettier, the
    /// author wrote its first expression on the line of `try {`. It stays there when it fits;
    /// otherwise every block breaks, and the line break after `try {` keeps it broken.
    fn one_line_try(&self, t: &TryNode) -> bool {
        let single =
            |b: &Block| matches!(b.stmts.as_slice(), [s] if matches!(s.kind, StmtKind::Expr(_)));
        t.finally.is_none()
            && single(&t.body)
            && t.catches.iter().all(|c| single(&c.body))
            && !self.has_unused(t.span)
            && !self.newline_between(t.body.span.start, t.body.stmts[0].span.start)
    }

    /// A block of a `try`: `{ a }` in the group of a one-line `try`, which breaks it with the
    /// others.
    fn try_block(&mut self, b: &Block, one_line: bool) -> Doc {
        if !one_line {
            return self.block(b);
        }
        let s = self.stmt(&b.stmts[0]);
        cat!["{", indent(cat![line(), s]), line(), "}"]
    }

    fn match_node(&mut self, m: &MatchNode) -> Doc {
        let head = cat!["match (", self.expr(&m.scrutinee), ") "];
        let close = m.span.end - 1;
        let open = self
            .find_token(m.scrutinee.span.end, "{")
            .map(|t| t.end)
            .unwrap_or(close);
        let inner = Span::new(open, close);
        let mut items = Vec::new();
        for a in &m.arms {
            let pats: Vec<Doc> = a.pats.iter().map(|p| self.pat(p)).collect();
            let body = match &a.body {
                ArmBody::Block(b) => cat![" ", self.block(b)],
                ArmBody::Expr(e) => self.arrow_body(e),
                ArmBody::Jump(j) => cat![" ", self.stmt_inner(j)],
            };
            items.push((a.span, cat![join(Doc::from(" | "), pats), " =>", body]));
        }
        if items.is_empty() {
            return cat![head, self.empty_braces(inner)];
        }
        let n = items.len();
        let (items, dangling) = self.attach(items, inner);
        let last_comma = self.opts.trailing_comma != TrailingComma::None;
        let mut parts = Vec::new();
        for (i, it) in items.into_iter().enumerate() {
            if i > 0 {
                parts.push(hardline());
                if it.blank_before {
                    parts.push(hardline());
                }
            }
            parts.push(it.doc);
            // The comma goes before a trailing comment, which is a line suffix.
            if i + 1 < n || last_comma {
                parts.push(Doc::from(","));
            }
        }
        for d in dangling {
            parts.push(hardline());
            parts.push(d);
        }
        cat![
            head,
            "{",
            indent(cat![hardline(), concat(parts)]),
            hardline(),
            "}"
        ]
    }

    pub(super) fn empty_braces(&mut self, inner: Span) -> Doc {
        let comments = self.take_comments(inner.start, inner.end);
        if comments.is_empty() {
            return Doc::from("{}");
        }
        let docs = comments.iter().map(|&c| self.comment_doc(c)).collect();
        cat![
            "{",
            indent(cat![hardline(), join(hardline(), docs)]),
            hardline(),
            "}"
        ]
    }

    fn pat(&mut self, p: &Pat) -> Doc {
        match p {
            Pat::Wild(_) => Doc::from("_"),
            Pat::Lit(s) => self.literal(*s),
            Pat::Variant { var, bind, .. } => {
                let name = cat![".", self.src_doc(var.name)];
                match bind {
                    Some(b) => cat![name, "(", self.pattern(b), ")"],
                    None => name,
                }
            }
        }
    }

    // ---------------------------------------------------------------- declarations

    /// An `fn`. `hugged` keeps the parameters on one line, for an argument that stays on the line
    /// of its call.
    fn fn_def(&mut self, f: &FnDef, hugged: bool) -> Doc {
        let name = match f.name {
            Some(n) => cat!["fn ", self.src_doc(n)],
            None => Doc::from("fn "),
        };
        let name = match f.type_params {
            Some(tp) => cat![name, self.ty(tp)],
            None => name,
        };
        let params = self.fn_params(&f.params, hugged);
        let sig = self.signature(&f.sig);
        let mut d = cat![name, params, sig, " ", self.block(&f.body)];
        if let Some((_, args, parens)) = &f.pipe {
            d = cat![d, ".pipe", self.args(args, *parens)];
        }
        d
    }

    /// `: A throws E uses R`; when it does not fit, `throws` and `uses` start lines of their own.
    fn signature(&mut self, s: &Signature) -> Doc {
        let result = match s.result {
            Some(r) => cat![": ", self.ty(r)],
            None => NIL,
        };
        let mut clauses = Vec::new();
        if let Some(t) = s.throws {
            clauses.push(cat![line(), "throws ", self.ty(t)]);
        }
        if let Some(u) = s.uses {
            clauses.push(cat![line(), "uses ", self.ty(u)]);
        }
        if clauses.is_empty() {
            return result;
        }
        cat![result, group(indent(concat(clauses)))]
    }

    /// A `function`; `hugged` as for [`Printer::fn_def`].
    fn function(&mut self, f: &Func, hugged: bool) -> Doc {
        let mut d = Doc::from("function");
        if let Some(n) = f.name {
            d = cat![d, " ", self.src_doc(n)];
        }
        d = cat![d, self.func_head(f, hugged)];
        match &f.body {
            Body::Block(b) => cat![d, " ", self.block(b)],
            Body::Expr(e) => cat![d, " ", self.expr(e)],
        }
    }

    /// The type parameters, parameters and result type of a `function` or an arrow function.
    fn func_head(&mut self, f: &Func, hugged: bool) -> Doc {
        let mut head = NIL;
        if let Some(tp) = f.type_params {
            head = self.ty(tp);
        }
        head = cat![head, self.fn_params(&f.params, hugged)];
        if let Some(r) = f.ret {
            head = cat![head, ": ", self.ty(r)];
        }
        head
    }

    fn fn_params(&mut self, p: &Params, hugged: bool) -> Doc {
        let d = self.params(p);
        if hugged { remove_lines(&d) } else { d }
    }

    fn data(&mut self, kw: &str, d: &DataDecl) -> Doc {
        let head = cat![kw, " ", self.src_doc(d.name), " "];
        let close = d.span.end - 1;
        let open = self
            .find_token(d.name.end, "{")
            .map(|t| t.end)
            .unwrap_or(close);
        cat![
            head,
            self.fields_block(&d.fields, &d.getters, Span::new(open, close))
        ]
    }

    fn getter(&mut self, g: &Getter) -> Doc {
        let mut d = cat!["get ", self.src_doc(g.name), "()"];
        if let Some(r) = g.ret {
            d = cat![d, ": ", self.ty(r)];
        }
        cat![d, " ", self.block(&g.body)]
    }

    /// Fields on one line with commas, or one per line. As with objects in Prettier, fields
    /// written with a line break after `{` stay one per line.
    fn fields_block(&mut self, fields: &[Field], getters: &[Getter], inner: Span) -> Doc {
        if !getters.is_empty() {
            // Getters have blocks, so a declaration with them has one member per line.
            let mut items: Vec<(Span, Doc)> =
                fields.iter().map(|f| (f.span, self.field(f))).collect();
            for g in getters {
                let d = self.getter(g);
                items.push((g.span, d));
            }
            items.sort_by_key(|(s, _)| s.start);
            let (items, dangling) = self.attach_with_blanks(items, inner);
            let body = self.join_all_lines(items, dangling);
            return cat!["{", indent(cat![hardline(), body]), hardline(), "}"];
        }
        if fields.is_empty() {
            return self.empty_braces(inner);
        }
        let first = self
            .comments
            .iter()
            .filter(|c| c.start >= inner.start && c.end <= fields[0].span.start)
            .map(|c| c.start)
            .next()
            .unwrap_or(fields[0].span.start);
        // On one line, the commas of a `where` list would run into the next field.
        let checks_inside = fields[..fields.len() - 1]
            .iter()
            .any(|f| !f.checks.is_empty());
        let preserve = checks_inside || self.newline_between(inner.start, first);
        let items = fields.iter().map(|f| (f.span, self.field(f))).collect();
        let (items, dangling) = self.attach(items, inner);
        if preserve {
            let body = self.join_lines(items, dangling);
            return cat!["{", indent(cat![hardline(), body]), hardline(), "}"];
        }
        let mut body = self.join_sep(items, if_break(NIL, Doc::from(",")), line());
        for d in dangling {
            body = cat![body, hardline(), d];
        }
        group(cat!["{", indent(cat![line(), body]), line(), "}"])
    }

    fn field(&mut self, f: &Field) -> Doc {
        let mut d = self.src_doc(f.name);
        if f.optional {
            d = cat![d, "?"];
        }
        d = cat![d, ": ", self.ty(f.ty_span)];
        if !f.checks.is_empty() {
            let checks: Vec<Doc> = f.checks.iter().map(|c| self.expr(c)).collect();
            d = cat![d, where_clause(checks)];
        }
        d
    }

    fn enum_decl(&mut self, e: &EnumDecl) -> Doc {
        let head = cat!["enum ", self.src_doc(e.name), " "];
        let close = e.span.end - 1;
        let open = self
            .find_token(e.name.end, "{")
            .map(|t| t.end)
            .unwrap_or(close);
        let inner = Span::new(open, close);
        if e.variants.is_empty() {
            return cat![head, self.empty_braces(inner)];
        }
        let mut items = Vec::new();
        for v in &e.variants {
            let mut d = self.src_doc(v.name);
            if v.span.end > v.name.end {
                let vclose = v.span.end - 1;
                let vopen = self
                    .find_token(v.name.end, "{")
                    .map(|t| t.end)
                    .unwrap_or(vclose);
                d = cat![
                    d,
                    " ",
                    self.fields_block(&v.fields, &[], Span::new(vopen, vclose))
                ];
            }
            items.push((v.span, d));
        }
        let (items, dangling) = self.attach(items, inner);
        let body = self.join_lines(items, dangling);
        cat![head, "{", indent(cat![hardline(), body]), hardline(), "}"]
    }

    fn type_alias(&mut self, a: &TypeAlias) -> Doc {
        let mut head = cat!["type ", self.src_doc(a.name)];
        if let Some(tp) = a.type_params {
            head = cat![head, self.ty(tp)];
        }
        let members = self.union_members(a.rhs);
        let mut d = if members.len() > 1 {
            let docs: Vec<Doc> = members.into_iter().map(|m| self.ty(m)).collect();
            group(cat![
                head,
                " =",
                indent(cat![
                    line(),
                    if_break(Doc::from("| "), NIL),
                    join(cat![line(), "| "], docs)
                ])
            ])
        } else {
            cat![head, " = ", self.ty(a.rhs)]
        };
        if !a.checks.is_empty() {
            let checks: Vec<Doc> = a.checks.iter().map(|c| self.expr(c)).collect();
            d = cat![d, where_clause(checks)];
        }
        d
    }

    fn service(&mut self, d: &ServiceDecl) -> Doc {
        let head = cat!["service ", self.src_doc(d.name), " "];
        let close = d.span.end - 1;
        let open = self
            .find_token(d.name.end, "{")
            .map(|t| t.end)
            .unwrap_or(close);
        let inner = Span::new(open, close);
        if d.methods.is_empty() {
            return cat![head, self.empty_braces(inner)];
        }
        let mut items = Vec::new();
        for m in &d.methods {
            let params = self.params(&m.params);
            let sig = self.signature(&m.sig);
            items.push((m.span, cat!["fn ", self.src_doc(m.name), params, sig]));
        }
        let (items, dangling) = self.attach(items, inner);
        let body = self.join_lines(items, dangling);
        cat![head, "{", indent(cat![hardline(), body]), hardline(), "}"]
    }

    fn layer(&mut self, d: &LayerDecl) -> Doc {
        let mut head = cat!["layer ", self.src_doc(d.name)];
        if let Some(p) = &d.params {
            head = cat![head, self.params(p)];
        }
        cat![
            head,
            ": ",
            self.src_doc(d.service),
            " ",
            self.block(&d.body)
        ]
    }

    // ---------------------------------------------------------------- patterns and parameters

    pub fn pattern(&mut self, p: &Pattern) -> Doc {
        match p {
            Pattern::Ident(s) => self.src_doc(*s),
            Pattern::Object { span, props } => {
                if props.is_empty() {
                    return self.empty_braces(Span::new(span.start + 1, span.end - 1));
                }
                let has_rest = props.last().is_some_and(|p| p.rest.is_some());
                let mut items = Vec::new();
                for pp in props {
                    let mut d = NIL;
                    if pp.rest.is_some() {
                        d = Doc::from("...");
                    }
                    d = cat![d, self.prop_key(&pp.key)];
                    if let Some(v) = &pp.value {
                        d = cat![d, ": ", self.pattern(v)];
                    }
                    if let Some(def) = &pp.default {
                        d = cat![d, " = ", self.expr(def)];
                    }
                    let end = pp
                        .default
                        .as_ref()
                        .map(|e| e.span.end)
                        .or(pp.value.as_ref().map(|v| v.span().end))
                        .unwrap_or(pp.key.span().end);
                    let start = pp.rest.map(|r| r.start).unwrap_or(pp.key.span().start);
                    items.push((Span::new(start, end), d));
                }
                let inner = Span::new(span.start + 1, span.end - 1);
                let (items, dangling) = self.attach(items, inner);
                let trailing = if has_rest {
                    NIL
                } else {
                    self.trailing_comma(true)
                };
                self.bracket_list("{", "}", items, dangling, trailing, line(), false)
            }
            Pattern::Array { span, elems } => {
                let mut items = Vec::new();
                // A hole has no span of its own: it stands at the comma that ends it.
                let mut cursor = span.start + 1;
                for el in elems {
                    match el {
                        Some(e) => {
                            let mut d = NIL;
                            if e.rest.is_some() {
                                d = Doc::from("...");
                            }
                            d = cat![d, self.pattern(&e.pattern)];
                            let mut end = e.pattern.span().end;
                            if let Some(def) = &e.default {
                                d = cat![d, " = ", self.expr(def)];
                                end = def.span.end;
                            }
                            let start = e.rest.map(|r| r.start).unwrap_or(e.pattern.span().start);
                            cursor = self
                                .find_token(end, ",")
                                .filter(|t| t.end < span.end)
                                .map(|t| t.end)
                                .unwrap_or(end);
                            items.push((Span::new(start, end), d));
                        }
                        None => {
                            let at = self
                                .find_token(cursor, ",")
                                .map(|t| t.start)
                                .unwrap_or(cursor);
                            cursor = at + 1;
                            items.push((Span::new(at, at), NIL));
                        }
                    }
                }
                let inner = Span::new(span.start + 1, span.end - 1);
                let ends_with_hole = elems.last().is_some_and(|e| e.is_none());
                let has_rest = elems
                    .last()
                    .is_some_and(|e| e.as_ref().is_some_and(|e| e.rest.is_some()));
                let (items, dangling) = self.attach(items, inner);
                let trailing = if ends_with_hole {
                    Doc::from(",")
                } else if has_rest {
                    NIL
                } else {
                    self.trailing_comma(true)
                };
                self.bracket_list("[", "]", items, dangling, trailing, softline(), false)
            }
        }
    }

    /// `open items close` as a group that breaks into one item per line.
    #[allow(clippy::too_many_arguments)]
    pub fn bracket_list(
        &self,
        open: &str,
        close: &str,
        items: Vec<Attached>,
        dangling: Vec<Doc>,
        trailing: Doc,
        edge: Doc,
        broken: bool,
    ) -> Doc {
        if items.is_empty() && dangling.is_empty() {
            return cat![open, close];
        }
        let mut body = self.join_sep(items, Doc::from(","), line());
        let has_items = !matches!(&body, Doc::Concat(v) if v.is_empty());
        if has_items {
            body = cat![body, trailing];
        }
        for d in dangling {
            body = cat![body, hardline(), d];
        }
        group_broken(
            cat![open, indent(cat![edge.clone(), body]), edge, close],
            broken,
        )
    }

    fn prop_key(&mut self, k: &PropKey) -> Doc {
        match k {
            PropKey::Ident(s) => self.src_doc(*s),
            PropKey::Lit(s) => self.literal(*s),
            PropKey::Computed(_, e) => cat!["[", self.expr(e), "]"],
        }
    }

    pub fn params(&mut self, p: &Params) -> Doc {
        let inner = if self.src.as_bytes()[p.span.start as usize] == b'(' {
            Span::new(p.span.start + 1, p.span.end - 1)
        } else {
            p.span
        };
        if p.list.is_empty() {
            return cat!["(", self.dangling_inline(inner), ")"];
        }
        let hug = p.list.len() == 1
            && p.list[0].default.is_none()
            && matches!(
                p.list[0].pattern,
                Pattern::Object { .. } | Pattern::Array { .. }
            );
        let has_rest = p.list.last().is_some_and(|x| x.rest.is_some());
        let mut items = Vec::new();
        for param in &p.list {
            let d = self.param(param);
            items.push((param.span, d));
        }
        let (items, dangling) = self.attach(items, inner);
        if hug && dangling.is_empty() {
            let d = items.into_iter().next().unwrap().doc;
            return cat!["(", d, ")"];
        }
        let trailing = if has_rest {
            NIL
        } else {
            self.trailing_comma(false)
        };
        self.bracket_list("(", ")", items, dangling, trailing, softline(), false)
    }

    /// Comments inside an empty pair of brackets.
    pub(super) fn dangling_inline(&mut self, inner: Span) -> Doc {
        let comments = self.take_comments(inner.start, inner.end);
        let docs: Vec<Doc> = comments
            .iter()
            .map(|&c| {
                let d = self.comment_doc(c);
                if self.comments[c].line {
                    cat![d, hardline()]
                } else {
                    d
                }
            })
            .collect();
        join(Doc::from(" "), docs)
    }

    fn param(&mut self, p: &Param) -> Doc {
        let mut d = NIL;
        if p.rest.is_some() {
            d = Doc::from("...");
        }
        d = cat![d, self.pattern(&p.pattern)];
        if p.optional.is_some() {
            d = cat![d, "?"];
        }
        if let Some(t) = p.ty {
            d = cat![d, ": ", self.ty(t)];
        }
        if let Some(def) = &p.default {
            d = cat![d, " = ", self.expr(def)];
        }
        d
    }

    // ---------------------------------------------------------------- expressions

    pub fn expr_ctx(&mut self, e: &Expr, ctx: BinCtx) -> Doc {
        match e.kind {
            ExprKind::Binary { .. } => self.binary(e, ctx),
            _ => self.expr(e),
        }
    }

    pub fn expr(&mut self, e: &Expr) -> Doc {
        match &e.kind {
            ExprKind::Ident => self.src_doc(e.span),
            ExprKind::Lit => self.literal(e.span),
            ExprKind::Template(t) => self.template(t),
            ExprKind::TaggedTemplate(tag, t) => {
                let tag = self.expr(tag);
                cat![tag, self.template(t)]
            }
            ExprKind::Array(elems) => self.array(e.span, elems),
            ExprKind::Object(props) => self.object(e.span, props),
            ExprKind::Paren(inner) => self.paren(inner),
            ExprKind::Arrow(f) => self.arrow(f),
            ExprKind::Function(f) => self.function(f, false),
            ExprKind::Fn(f) => self.fn_def(f, false),
            ExprKind::Member { .. }
            | ExprKind::Index { .. }
            | ExprKind::Call { .. }
            | ExprKind::Run(_) => self.chain(e, false),
            ExprKind::New {
                callee,
                type_args,
                args,
                ..
            } => {
                let mut d = cat!["new ", self.expr(callee)];
                if let Some(ta) = type_args {
                    d = cat![d, self.tokens_doc(*ta, TokCtx::TypeArgs)];
                }
                if let Some((args, parens)) = args {
                    d = cat![d, self.args(args, *parens)];
                }
                d
            }
            ExprKind::Await { arg, .. } => cat!["await ", self.expr(arg)],
            ExprKind::TryMark { arg, .. } => cat!["try ", self.expr(arg)],
            ExprKind::AwaitSignal => Doc::from("await.signal"),
            ExprKind::Unary { op, arg } => {
                let op_text = self.text(*op);
                let arg_doc = self.expr(arg);
                let arg_first = self.src.as_bytes()[arg.span.start as usize];
                let word = op_text.as_bytes()[0].is_ascii_alphabetic();
                let clash = op_text.ends_with('-') && arg_first == b'-'
                    || op_text.ends_with('+') && arg_first == b'+';
                if word || clash {
                    cat![op_text, " ", arg_doc]
                } else {
                    cat![op_text, arg_doc]
                }
            }
            ExprKind::Postfix { arg, op } => {
                let a = self.expr(arg);
                cat![a, self.src_doc(*op)]
            }
            ExprKind::Binary { .. } => self.binary(e, BinCtx::Indent),
            ExprKind::Assign { left, op, right } => {
                let l = self.expr(left);
                let op = format!(" {}", self.text(*op));
                self.assignment(l, &op, right)
            }
            ExprKind::Is {
                expr,
                not,
                variants,
                ..
            } => {
                let x = self.expr(expr);
                let kw = if not.is_some() { " is not ." } else { " is ." };
                let names: Vec<Doc> = variants.iter().map(|v| self.src_doc(v.name)).collect();
                cat![x, kw, join(Doc::from(" | ."), names)]
            }
            ExprKind::TypeOp { expr, kw, ty } => {
                let x = self.expr(expr);
                cat![x, " ", self.src_doc(*kw), " ", self.ty(*ty)]
            }
            ExprKind::Variant {
                name, arg, parens, ..
            } => {
                let name = cat![".", self.src_doc(*name)];
                match arg {
                    Some(a) => {
                        let args = [Arg {
                            spread: None,
                            expr: (**a).clone(),
                        }];
                        cat![name, self.args(&args, *parens)]
                    }
                    None => cat![name, "()"],
                }
            }
            ExprKind::Cond {
                test, then, els, ..
            } => group(self.cond_chain(test, then, els)),
            ExprKind::Match(m) => self.match_node(m),
            ExprKind::Try(t) => self.try_node(t, true),
            ExprKind::Scope { body, .. } => cat!["scope ", self.block(body)],
            ExprKind::Each(f) => self.for_of(f, "each"),
            ExprKind::Par { args, parens, .. } => cat!["par", self.args(args, *parens)],
            ExprKind::Panic { args, parens, .. } => cat!["panic", self.args(args, *parens)],
        }
    }

    /// A conditional expression without its group: nested conditionals break with the outer one.
    fn cond_chain(&mut self, test: &Expr, then: &Expr, els: &Expr) -> Doc {
        let t = self.expr_ctx(test, BinCtx::NoIndent);
        let branch = |p: &mut Self, e: &Expr| match &e.kind {
            ExprKind::Cond {
                test, then, els, ..
            } => p.cond_chain(test, then, els),
            _ => p.expr(e),
        };
        let a = branch(self, then);
        let b = branch(self, els);
        // The branches line up after `? ` and `: `; a nested conditional continues the chain.
        let b = if matches!(els.kind, ExprKind::Cond { .. }) {
            b
        } else {
            align(2, b)
        };
        cat![t, indent(cat![line(), "? ", align(2, a), line(), ": ", b])]
    }

    pub fn literal(&self, s: Span) -> Doc {
        let text = self.text(s);
        if text.starts_with('"') || text.starts_with('\'') {
            Doc::from(normalize_string(text, self.opts.single_quote))
        } else {
            Doc::from(text)
        }
    }

    /// A template literal. Its text stays as written; the expressions inside `${…}` are printed
    /// as Oxfmt prints them. One written on one line stays on one line, unless it has a line
    /// break it must have. One written over several lines is printed as any other code, and a
    /// conditional, an operator, a member or `as` also breaks after `${` and before `}` when it
    /// does not fit. Lines are indented from the enclosing code, or from the start of the
    /// template's line when `${` is on a line of the template's own. An expression with a comment
    /// is printed as written, because the comments of the file do not include it.
    fn template(&mut self, t: &Template) -> Doc {
        let mut parts = Vec::new();
        let mut from = t.span.start;
        for (open, e, close) in &t.exprs {
            let text = self.text(Span::new(from, open.start));
            parts.push(Doc::from(text));
            if self.has_comment_inside(open.end, close.start) {
                parts.push(self.src_doc(open.to(*close)));
            } else {
                let x = self.expr_ctx(e, BinCtx::NoIndent);
                let one_line = !self.newline_between(open.end, close.start);
                let d = if one_line {
                    x
                } else if matches!(
                    e.kind,
                    ExprKind::Cond { .. }
                        | ExprKind::Binary { .. }
                        | ExprKind::Member { .. }
                        | ExprKind::Index { .. }
                        | ExprKind::TypeOp { .. }
                ) {
                    group(cat![indent(cat![softline(), x]), softline()])
                } else {
                    x
                };
                let d = Doc::Interpolation(Box::new(d), one_line);
                parts.push(cat!["${", self.align_to_line_of(text, d), "}"]);
            }
            from = close.end;
        }
        parts.push(Doc::from(self.text(Span::new(from, t.span.end))));
        concat(parts)
    }

    /// `d` indented from the start of its line of the template, `text`, by the indentation of
    /// that line, as Prettier does, when `${` is on a line of the template's own: at its start,
    /// or after indentation. Otherwise from the enclosing code.
    fn align_to_line_of(&self, text: &str, d: Doc) -> Doc {
        let Some(nl) = text.rfind('\n') else {
            return d;
        };
        let line = &text[nl + 1..];
        let tab = self.opts.tab_width.max(1);
        let size = line
            .chars()
            .take_while(|c| matches!(c, ' ' | '\t'))
            .fold(0, |n, c| if c == '\t' { n + tab - n % tab } else { n + 1 });
        if size == 0 && !line.is_empty() {
            return d;
        }
        let mut d = align(size % tab, d);
        for _ in 0..size / tab {
            d = indent(d);
        }
        Doc::Root(Box::new(d))
    }

    /// Whether `src[from..to]`, code inside `${…}`, has a comment between its tokens.
    fn has_comment_inside(&self, from: u32, to: u32) -> bool {
        let Ok(toks) = tokenize(self.src, from as usize, to as usize) else {
            return true;
        };
        let mut at = from;
        toks.iter().any(|t| {
            let gap = &self.src[at as usize..t.start as usize];
            at = t.end;
            !gap.trim().is_empty()
        })
    }

    /// Parentheses as written. Around an object or an array literal, also with `satisfies T` or
    /// `as T` after it, they hug the literal, `({` … `} satisfies T)`, as Oxfmt hugs `({`.
    fn paren(&mut self, inner: &Expr) -> Doc {
        let d = self.expr_ctx(inner, BinCtx::NoIndent);
        match &inner.kind {
            ExprKind::TypeOp { expr, .. }
                if matches!(expr.kind, ExprKind::Object(_) | ExprKind::Array(_)) =>
            {
                cat!["(", d, ")"]
            }
            ExprKind::Binary { .. }
            | ExprKind::Cond { .. }
            | ExprKind::Assign { .. }
            | ExprKind::TypeOp { .. }
            | ExprKind::Is { .. } => group(cat!["(", indent(cat![softline(), d]), softline(), ")"]),
            _ => cat!["(", d, ")"],
        }
    }

    fn array(&mut self, span: Span, elems: &[Elem]) -> Doc {
        let inner = Span::new(span.start + 1, span.end - 1);
        if elems.is_empty() {
            return cat!["[", self.dangling_block(inner), "]"];
        }
        let mut items = Vec::new();
        for el in elems {
            match el {
                Elem::Expr(x) => items.push((x.span, self.expr(x))),
                Elem::Spread(s, x) => items.push((s.to(x.span), cat!["...", self.expr(x)])),
                Elem::Hole(s) => items.push((Span::new(s.start, s.start), NIL)),
            }
        }
        let concise = elems.len() > 1
            && elems.iter().all(|el| match el {
                Elem::Expr(Expr {
                    kind: ExprKind::Object(p),
                    ..
                }) => p.len() > 1,
                Elem::Expr(Expr {
                    kind: ExprKind::Array(a),
                    ..
                }) => a.len() > 1,
                _ => false,
            });
        let ends_with_hole = matches!(elems.last(), Some(Elem::Hole(_)));
        // An array of numbers fills its lines, as in Prettier.
        let numbers = elems.len() > 1
            && elems.iter().all(|el| match el {
                Elem::Expr(x) => is_number(self.src, x),
                _ => false,
            })
            && !self
                .comments
                .iter()
                .any(|c| c.start > span.start && c.end < span.end);
        if numbers {
            let n = items.len();
            let mut parts = Vec::new();
            for (i, (_, d)) in items.into_iter().enumerate() {
                if i + 1 < n {
                    parts.push(cat![d, ","]);
                    parts.push(line());
                } else {
                    parts.push(d);
                }
            }
            return group(cat![
                "[",
                indent(cat![
                    softline(),
                    Doc::Fill(parts),
                    self.trailing_comma(true)
                ]),
                softline(),
                "]"
            ]);
        }
        let (items, dangling) = self.attach(items, inner);
        let trailing = if ends_with_hole {
            Doc::from(",")
        } else {
            self.trailing_comma(true)
        };
        self.bracket_list("[", "]", items, dangling, trailing, softline(), concise)
    }

    /// Comments inside an empty bracket, each on its own line.
    fn dangling_block(&mut self, inner: Span) -> Doc {
        let comments = self.take_comments(inner.start, inner.end);
        if comments.is_empty() {
            return NIL;
        }
        let docs = comments.iter().map(|&c| self.comment_doc(c)).collect();
        cat![indent(cat![hardline(), join(hardline(), docs)]), hardline()]
    }

    fn object(&mut self, span: Span, props: &[Prop]) -> Doc {
        let inner = Span::new(span.start + 1, span.end - 1);
        if props.is_empty() {
            return cat!["{", self.dangling_block(inner), "}"];
        }
        // An object written over several lines stays that way, as in Prettier.
        let first = self
            .comments
            .iter()
            .filter(|c| c.start > span.start && c.end <= props[0].span().start)
            .map(|c| c.start)
            .next()
            .unwrap_or(props[0].span().start);
        let preserve = self.newline_between(span.start, first);
        let mut items = Vec::new();
        for p in props {
            let d = self.prop(p);
            items.push((p.span(), d));
        }
        let (items, dangling) = self.attach(items, inner);
        let trailing = self.trailing_comma(true);
        self.bracket_list("{", "}", items, dangling, trailing, line(), preserve)
    }

    fn prop(&mut self, p: &Prop) -> Doc {
        match p {
            Prop::KeyValue { key, value } => {
                let k = self.prop_key(key);
                self.assignment(k, ":", value)
            }
            Prop::Shorthand(s) => self.src_doc(*s),
            Prop::Spread(_, e) => cat!["...", self.expr(e)],
            Prop::Method {
                accessor,
                key,
                func,
                ..
            } => {
                let k = self.prop_key(key);
                let d = match accessor {
                    Some(a) => cat![self.src_doc(*a), " ", k],
                    None => k,
                };
                let d = cat![d, self.func_head(func, false)];
                match &func.body {
                    Body::Block(b) => cat![d, " ", self.block(b)],
                    Body::Expr(e) => cat![d, " ", self.expr(e)],
                }
            }
        }
    }

    fn arrow(&mut self, f: &Func) -> Doc {
        let head = self.func_head(f, false);
        match &f.body {
            Body::Block(b) => cat![head, " => ", self.block(b)],
            Body::Expr(e) => group(cat![head, " =>", self.arrow_body(e)]),
        }
    }

    /// A function argument printed to stay on the line of the call. Its parameters never break;
    /// when they do not fit, the call breaks all its arguments instead. An arrow whose body is an
    /// expression breaks after `=>`, with the closing parenthesis of a last argument on its own
    /// line. Everything but the layout comes from the printers of the plain expressions, so that
    /// both print the same code.
    fn hugged(&mut self, e: &Expr, doc: Doc, last: bool) -> Doc {
        match &e.kind {
            ExprKind::Arrow(f) => {
                let h = self.func_head(f, true);
                match &f.body {
                    Body::Block(b) => cat![h, " => ", self.block(b)],
                    Body::Expr(x) if hugs(x) => cat![h, " => ", self.expr(x)],
                    Body::Expr(x) => {
                        let body = self.expr_ctx(x, BinCtx::NoIndent);
                        let tail = if last {
                            cat![self.trailing_comma(false), softline()]
                        } else {
                            NIL
                        };
                        group(cat![
                            h,
                            " =>",
                            group(cat![indent(cat![line(), body]), tail])
                        ])
                    }
                }
            }
            ExprKind::Fn(f) => self.fn_def(f, true),
            ExprKind::Function(f) => self.function(f, true),
            _ if is_invoked_fn(e) => self.chain(e, true),
            _ => doc,
        }
    }

    /// The part after `=>` of an arrow function or a `match` arm.
    fn arrow_body(&mut self, e: &Expr) -> Doc {
        // A template stays on the line of `=>` only when it spans lines itself, as printed.
        if let ExprKind::Template(_) | ExprKind::TaggedTemplate(..) = e.kind {
            let d = self.expr(e);
            if has_newline(&d) {
                return cat![" ", d];
            }
            return group(indent(cat![line(), d]));
        }
        if hugs(e) {
            return cat![" ", self.expr(e)];
        }
        let d = self.expr_ctx(e, BinCtx::NoIndent);
        // A conditional on the line of `=>` goes into parentheses, as in Prettier.
        if matches!(e.kind, ExprKind::Cond { .. }) {
            return group(indent(cat![
                line(),
                if_break(NIL, Doc::from("(")),
                d,
                if_break(NIL, Doc::from(")"))
            ]));
        }
        group(indent(cat![line(), d]))
    }

    fn binary(&mut self, e: &Expr, ctx: BinCtx) -> Doc {
        let mut parts = Vec::new();
        self.binary_parts(e, &mut parts, false);
        match ctx {
            // Inside `if (…)` the operators break with the parentheses.
            BinCtx::Parens => concat(parts),
            BinCtx::NoIndent => group(concat(parts)),
            BinCtx::Indent => {
                let rest = parts.split_off(1);
                group(cat![concat(parts), indent(concat(rest))])
            }
        }
    }

    /// The operands and operators of a chain of the same precedence. `nested` is set for a part
    /// of an enclosing chain.
    fn binary_parts(&mut self, e: &Expr, parts: &mut Vec<Doc>, nested: bool) {
        let ExprKind::Binary { left, op, right } = &e.kind else {
            parts.push(self.expr(e));
            return;
        };
        let op_text = self.text(*op);
        let logical = |o: &str| matches!(o, "&&" | "||" | "??");
        let same_kind = |p: &Self, x: &Expr| match &x.kind {
            ExprKind::Binary { op, .. } => logical(p.text(*op)) == logical(op_text),
            _ => false,
        };
        // A lone operator keeps its right side on the line when only the left side breaks.
        let lone = !nested && !same_kind(self, left) && !same_kind(self, right);
        match &left.kind {
            ExprKind::Binary { op: lop, .. } if should_flatten(op_text, self.text(*lop)) => {
                self.binary_parts(left, parts, true)
            }
            _ => {
                let l = self.expr(left);
                parts.push(group(l));
            }
        }
        let inline = matches!(op_text, "&&" | "||" | "??")
            && matches!(&right.kind, ExprKind::Object(p) if !p.is_empty())
            || matches!(op_text, "&&" | "||" | "??")
                && matches!(&right.kind, ExprKind::Array(a) if !a.is_empty());
        let r = self.expr(right);
        if inline {
            parts.push(cat![" ", op_text, " ", r]);
        } else if lone {
            parts.push(cat![" ", group(cat![op_text, line(), r])]);
        } else {
            parts.push(cat![" ", op_text, line(), r]);
        }
    }

    fn assignment(&mut self, left: Doc, op: &str, right: &Expr) -> Doc {
        match assign_layout(right) {
            Layout::Never => cat![left, op, " ", self.expr(right)],
            Layout::BreakAfter => {
                let r = self.expr_ctx(right, BinCtx::NoIndent);
                group(cat![group(left), op, group(indent(cat![line(), r]))])
            }
            Layout::Fluid => {
                let id = self.id();
                let r = self.expr(right);
                group(cat![
                    group(left),
                    op,
                    group_with_id(indent(line()), id),
                    indent_if_break(r, id)
                ])
            }
        }
    }

    // ---------------------------------------------------------------- calls and member chains

    pub fn args(&mut self, args: &[Arg], parens: Span) -> Doc {
        let inner = Span::new(parens.start + 1, parens.end - 1);
        if args.is_empty() {
            return cat!["(", self.dangling_inline(inner), ")"];
        }
        let mut items = Vec::new();
        for a in args {
            let mut d = self.expr(&a.expr);
            if a.spread.is_some() {
                d = cat!["...", d];
            }
            items.push((a.span(), d));
        }
        let (items, dangling) = self.attach(items, inner);
        let has_comments = !dangling.is_empty()
            || self
                .comments
                .iter()
                .any(|c| c.start > parens.start && c.end < parens.end);
        let docs: Vec<Doc> = items.iter().map(|a| a.doc.clone()).collect();
        let blank = items.iter().any(|a| a.blank_before);
        let trailing = if args.last().is_some_and(|a| a.spread.is_some()) {
            NIL
        } else {
            self.trailing_comma(false)
        };
        let broken_out = |broken: bool| {
            group_broken(
                cat![
                    "(",
                    indent(cat![softline(), join(cat![",", line()], docs.clone())]),
                    trailing.clone(),
                    softline(),
                    ")"
                ],
                broken,
            )
        };
        if !dangling.is_empty() || blank {
            let mut list = self.join_sep(items, Doc::from(","), line());
            for d in dangling {
                list = cat![list, hardline(), d];
            }
            return group_broken(
                cat![
                    "(",
                    indent(cat![softline(), list]),
                    trailing,
                    softline(),
                    ")"
                ],
                true,
            );
        }
        let n = args.len();
        let flat = |docs: &[Doc]| cat!["(", join(Doc::from(", "), docs.to_vec()), ")"];
        if !has_comments && should_group_last(args) {
            if docs[..n - 1].iter().any(will_break) {
                return broken_out(true);
            }
            // As in Prettier, the one-line layout also prints the last argument as it is hugged,
            // with its parameters on one line. With its plain layout, an argument whose body has to
            // break would fit up to its parameters and then break them.
            let mut expanded = docs.clone();
            let last = expanded.pop().unwrap();
            let last = self.hugged(&args[n - 1].expr, last, true);
            expanded.push(last.clone());
            let mut hugged = docs.clone();
            hugged[n - 1] = group_broken(last, true);
            let any_breaks = docs.iter().any(will_break);
            return cat![
                if any_breaks { Doc::BreakParent } else { NIL },
                conditional_group(vec![flat(&expanded), flat(&hugged), broken_out(true)])
            ];
        }
        if !has_comments && should_group_first(args) {
            if docs[1..].iter().any(will_break) {
                return broken_out(true);
            }
            let first = self.hugged(&args[0].expr, docs[0].clone(), false);
            let mut expanded = docs.clone();
            expanded[0] = first.clone();
            let mut hugged = docs.clone();
            hugged[0] = group_broken(first, true);
            let any_breaks = docs.iter().any(will_break);
            return cat![
                if any_breaks { Doc::BreakParent } else { NIL },
                conditional_group(vec![flat(&expanded), flat(&hugged), broken_out(true)])
            ];
        }
        broken_out(false)
    }

    /// A chain of member accesses, calls, index accesses and `!`, as Prettier prints them: on
    /// one line when it fits, otherwise one `.call()` per line. `hugged` prints a function at its
    /// head as a hugged argument.
    fn chain(&mut self, e: &Expr, hugged: bool) -> Doc {
        let mut segs: Vec<&Expr> = Vec::new();
        let head = flatten_chain(e, &mut segs);
        let head_doc = if hugged {
            self.hugged(head, NIL, false)
        } else {
            self.expr(head)
        };
        let docs: Vec<Doc> = segs.iter().map(|s| self.segment(s)).collect();
        let calls: Vec<&Expr> = segs
            .iter()
            .copied()
            .filter(|s| matches!(s.kind, ExprKind::Call { .. }))
            .collect();
        if calls.is_empty() {
            let mut parts = vec![head_doc];
            parts.extend(docs);
            return concat(parts);
        }
        // The first group: the head, the calls and `!` right after it, and then the members
        // before the last one when the head is not a call.
        let n = segs.len();
        let mut i = 0;
        let mut first = vec![head_doc];
        while i < n && !matches!(segs[i].kind, ExprKind::Member { .. }) {
            first.push(docs[i].clone());
            i += 1;
        }
        let head_is_call = i > 0;
        if !head_is_call {
            while i + 1 < n
                && matches!(segs[i].kind, ExprKind::Member { .. })
                && matches!(segs[i + 1].kind, ExprKind::Member { .. })
            {
                first.push(docs[i].clone());
                i += 1;
            }
        }
        // The other groups start with a member after a call. A member whose name starts with an
        // uppercase letter never starts a line, because there it would be a variant.
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut cur: Vec<usize> = Vec::new();
        let mut seen_call = false;
        for (k, s) in segs.iter().enumerate().skip(i) {
            let member = matches!(s.kind, ExprKind::Member { .. });
            if seen_call && member && !self.member_is_upper(s) {
                groups.push(std::mem::take(&mut cur));
                seen_call = false;
            }
            if matches!(s.kind, ExprKind::Call { .. }) {
                seen_call = true;
            }
            cur.push(k);
        }
        if !cur.is_empty() {
            groups.push(cur);
        }
        let printed: Vec<Doc> = groups
            .iter()
            .map(|g| concat(g.iter().map(|&k| docs[k].clone()).collect()))
            .collect();
        let should_merge = !groups.is_empty() && self.should_merge_first(head, &segs[..i]);
        let first_doc = concat(first);
        let mut one_line = vec![first_doc.clone()];
        one_line.extend(printed.iter().cloned());
        let one_line = concat(one_line);
        let cutoff = if should_merge { 3 } else { 2 };
        if groups.len() < cutoff {
            return group(one_line);
        }
        let (merged, rest) = if should_merge {
            (printed[0].clone(), &printed[1..])
        } else {
            (NIL, &printed[..])
        };
        let expanded = cat![
            first_doc,
            merged,
            indent(cat![hardline(), join(hardline(), rest.to_vec())])
        ];
        let complex_args = calls.len() > 2
            && calls.iter().any(|c| match &c.kind {
                ExprKind::Call { args, .. } => !args.iter().all(|a| is_simple_arg(&a.expr, 0)),
                _ => false,
            });
        if complex_args || printed[..printed.len() - 1].iter().any(will_break) {
            return group(expanded);
        }
        cat![
            if will_break(&one_line) {
                Doc::BreakParent
            } else {
                NIL
            },
            conditional_group(vec![one_line, expanded])
        ]
    }

    fn member_is_upper(&self, s: &Expr) -> bool {
        match &s.kind {
            ExprKind::Member { dot, name, .. } => {
                self.text(*dot) == "."
                    && self.src.as_bytes()[name.start as usize].is_ascii_uppercase()
            }
            _ => false,
        }
    }

    /// Whether the first member group stays on the line of the head, as in `Effect.gen(…)`.
    fn should_merge_first(&self, head: &Expr, first_segs: &[&Expr]) -> bool {
        let factory = |name: &str| {
            name.as_bytes()[0].is_ascii_uppercase() || name.bytes().all(|b| b == b'$' || b == b'_')
        };
        match first_segs.last() {
            None => match head.kind {
                ExprKind::Ident => {
                    let name = self.text(head.span);
                    name == "this" || factory(name) || name.chars().count() <= self.opts.tab_width
                }
                _ => false,
            },
            Some(s) => match &s.kind {
                ExprKind::Member { name, .. } => factory(self.text(*name)),
                _ => false,
            },
        }
    }

    fn segment(&mut self, s: &Expr) -> Doc {
        match &s.kind {
            ExprKind::Member { dot, name, .. } => cat![self.src_doc(*dot), self.src_doc(*name)],
            ExprKind::Index { open, index, .. } => {
                let open = if self.text(*open) == "?." { "?.[" } else { "[" };
                cat![open, self.expr(index), "]"]
            }
            ExprKind::Call {
                optional,
                type_args,
                args,
                parens,
                ..
            } => {
                let mut d = NIL;
                if let Some(o) = optional {
                    d = self.src_doc(*o);
                }
                if let Some(ta) = type_args {
                    d = cat![d, self.tokens_doc(*ta, TokCtx::TypeArgs)];
                }
                cat![d, self.args(args, *parens)]
            }
            ExprKind::Run(_) => Doc::from("!"),
            _ => self.expr(s),
        }
    }

    // ---------------------------------------------------------------- types

    pub fn ty(&mut self, s: Span) -> Doc {
        self.tokens_doc(s, TokCtx::Type)
    }
}

pub(super) use super::tokens::TokCtx;

/// Whether the document always prints a line break, also inside the text of a template.
fn has_newline(d: &Doc) -> bool {
    match d {
        Doc::Text(s) => s.contains('\n'),
        Doc::Concat(v) | Doc::Fill(v) => v.iter().any(has_newline),
        Doc::Indent(x)
        | Doc::Align(_, x)
        | Doc::IndentIfBreak(x, _)
        | Doc::Interpolation(x, _)
        | Doc::Root(x) => has_newline(x),
        Doc::Group(g) => g.broken || has_newline(&g.contents),
        Doc::IfBreak(..) | Doc::Line(_) | Doc::LineSuffix(_) | Doc::BreakParent => will_break(d),
    }
}

fn is_number(src: &str, e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Lit => src.as_bytes()[e.span.start as usize].is_ascii_digit(),
        ExprKind::Unary { op, arg } => {
            matches!(op.text(src), "-" | "+")
                && matches!(arg.kind, ExprKind::Lit)
                && is_number(src, arg)
        }
        _ => false,
    }
}

fn needs_semi(k: &StmtKind) -> bool {
    match k {
        StmtKind::Expr(_)
        | StmtKind::Var { .. }
        | StmtKind::Return { .. }
        | StmtKind::Throw { .. }
        | StmtKind::Break(_)
        | StmtKind::Continue(_)
        | StmtKind::DoWhile { .. }
        | StmtKind::Import(_)
        | StmtKind::ExportList
        | StmtKind::ExportDefault { .. }
        | StmtKind::TypeAlias(_) => true,
        StmtKind::Defer { body, .. } => needs_semi(&body.kind),
        StmtKind::Export { decl, .. } => needs_semi(&decl.kind),
        _ => false,
    }
}

fn precedence(op: &str) -> u8 {
    match op {
        "??" => 1,
        "||" => 2,
        "&&" => 3,
        "|" => 4,
        "^" => 5,
        "&" => 6,
        "===" | "!==" => 7,
        "<" | "<=" | ">" | ">=" | "in" | "instanceof" => 8,
        "<<" | ">>" | ">>>" => 9,
        "+" | "-" => 10,
        "*" | "/" | "%" => 11,
        "**" => 12,
        _ => 0,
    }
}

fn should_flatten(parent: &str, child: &str) -> bool {
    let p = precedence(parent);
    p != 0
        && p == precedence(child)
        && parent != "**"
        && p != 7
        && !(p == 11 && parent != child)
        && p != 9
}

/// Expressions that start on the line of `=>` and break inside themselves.
fn hugs(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Object(_)
        | ExprKind::Array(_)
        | ExprKind::Arrow(_)
        | ExprKind::Fn(_)
        | ExprKind::Function(_)
        | ExprKind::Match(_)
        | ExprKind::Try(_)
        | ExprKind::Scope { .. }
        | ExprKind::Each(_) => true,
        ExprKind::Paren(inner) => matches!(inner.kind, ExprKind::Object(_) | ExprKind::Array(_)),
        _ => false,
    }
}

fn assign_layout(e: &Expr) -> Layout {
    match &e.kind {
        ExprKind::Arrow(_)
        | ExprKind::Function(_)
        | ExprKind::Fn(_)
        | ExprKind::Template(_)
        | ExprKind::TaggedTemplate(..)
        | ExprKind::Match(_)
        | ExprKind::Try(_)
        | ExprKind::Scope { .. }
        | ExprKind::Each(_) => Layout::Never,
        ExprKind::Binary { op, right, .. } => {
            let _ = op;
            let inline_logical = matches!(&right.kind, ExprKind::Object(p) if !p.is_empty())
                || matches!(&right.kind, ExprKind::Array(a) if !a.is_empty());
            if inline_logical {
                Layout::Fluid
            } else {
                Layout::BreakAfter
            }
        }
        ExprKind::Cond { test, .. } if matches!(test.kind, ExprKind::Binary { .. }) => {
            Layout::BreakAfter
        }
        ExprKind::Lit => Layout::BreakAfter,
        ExprKind::Member { .. } if is_member_chain(e) => Layout::BreakAfter,
        _ => Layout::Fluid,
    }
}

fn is_member_chain(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Member { obj, .. } => matches!(obj.kind, ExprKind::Ident) || is_member_chain(obj),
        _ => false,
    }
}

fn flatten_chain<'e>(e: &'e Expr, segs: &mut Vec<&'e Expr>) -> &'e Expr {
    let inner = match &e.kind {
        ExprKind::Member { obj, .. } | ExprKind::Index { obj, .. } => obj,
        ExprKind::Call { callee, .. } => callee,
        ExprKind::Run(inner) => inner,
        _ => return e,
    };
    let head = flatten_chain(inner, segs);
    segs.push(e);
    head
}

/// The last argument breaks on its own while the others stay on the line of the call, as in
/// `f(a, (x) => { … })`.
fn should_group_last(args: &[Arg]) -> bool {
    let Some(last) = args.last() else {
        return false;
    };
    if last.spread.is_some() || !could_expand(&last.expr) {
        return false;
    }
    if let Some(prev) = args.len().checked_sub(2).map(|i| &args[i]) {
        let same = if is_invoked_fn(&last.expr) {
            is_invoked_fn(&prev.expr)
        } else {
            std::mem::discriminant(&prev.expr.kind) == std::mem::discriminant(&last.expr.kind)
        };
        if same {
            return false;
        }
    }
    true
}

fn should_group_first(args: &[Arg]) -> bool {
    let [first, second] = args else {
        return false;
    };
    let fn_with_body = match &first.expr.kind {
        ExprKind::Arrow(f) => matches!(f.body, Body::Block(_)),
        ExprKind::Function(_) | ExprKind::Fn(_) => true,
        _ => false,
    };
    fn_with_body
        && first.spread.is_none()
        && !matches!(
            second.expr.kind,
            ExprKind::Arrow(_) | ExprKind::Function(_) | ExprKind::Fn(_) | ExprKind::Cond { .. }
        )
        && !could_expand(&second.expr)
        && is_simple_arg(&second.expr, 0)
}

/// `fn () { … }()`, maybe followed by more of a chain such as `.pipe(…)`: the language's way to
/// get an effect from a block. Unlike Prettier, which does not hug a call, it is hugged as an `fn`
/// is.
fn is_invoked_fn(e: &Expr) -> bool {
    if !matches!(
        e.kind,
        ExprKind::Call { .. } | ExprKind::Member { .. } | ExprKind::Index { .. } | ExprKind::Run(_)
    ) {
        return false;
    }
    let mut segs = Vec::new();
    let head = flatten_chain(e, &mut segs);
    matches!(head.kind, ExprKind::Fn(_))
        && segs
            .first()
            .is_some_and(|s| matches!(s.kind, ExprKind::Call { .. }))
}

fn could_expand(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Object(p) => !p.is_empty(),
        ExprKind::Array(a) => !a.is_empty(),
        ExprKind::Fn(_) | ExprKind::Function(_) => true,
        ExprKind::Call { .. }
        | ExprKind::Member { .. }
        | ExprKind::Index { .. }
        | ExprKind::Run(_) => is_invoked_fn(e),
        ExprKind::Arrow(f) => match &f.body {
            Body::Block(_) => true,
            Body::Expr(b) => {
                matches!(
                    b.kind,
                    ExprKind::Object(_)
                        | ExprKind::Array(_)
                        | ExprKind::Call { .. }
                        | ExprKind::New { .. }
                        | ExprKind::Cond { .. }
                        | ExprKind::Run(_)
                        | ExprKind::Arrow(_)
                        | ExprKind::Match(_)
                        | ExprKind::Try(_)
                        | ExprKind::Scope { .. }
                        | ExprKind::Each(_)
                ) || matches!(&b.kind, ExprKind::Paren(i) if matches!(i.kind, ExprKind::Object(_)))
            }
        },
        ExprKind::TypeOp { expr, .. } => {
            matches!(expr.kind, ExprKind::Object(_) | ExprKind::Array(_))
        }
        _ => false,
    }
}

fn is_simple_arg(e: &Expr, depth: usize) -> bool {
    match &e.kind {
        ExprKind::Ident | ExprKind::Lit | ExprKind::AwaitSignal => true,
        ExprKind::Template(t) => t.exprs.iter().all(|(_, x, _)| is_simple_arg(x, depth)),
        ExprKind::Object(props) => props.iter().all(|p| match p {
            Prop::KeyValue { key, value } => {
                !matches!(key, PropKey::Computed(..)) && is_simple_arg(value, depth)
            }
            Prop::Shorthand(_) => true,
            Prop::Spread(_, x) => is_simple_arg(x, depth),
            Prop::Method { .. } => false,
        }),
        ExprKind::Array(elems) => elems.iter().all(|el| match el {
            Elem::Expr(x) | Elem::Spread(_, x) => is_simple_arg(x, depth),
            Elem::Hole(_) => true,
        }),
        ExprKind::Unary { arg, .. } | ExprKind::Run(arg) | ExprKind::Paren(arg) => {
            is_simple_arg(arg, depth)
        }
        ExprKind::Member { obj, .. } => is_simple_arg(obj, depth),
        ExprKind::Index { obj, index, .. } => {
            is_simple_arg(obj, depth) && is_simple_arg(index, depth)
        }
        ExprKind::Call { callee, args, .. }
        | ExprKind::New {
            callee,
            args: Some((args, _)),
            ..
        } => {
            is_simple_arg(callee, depth)
                && args.len() <= depth
                && args.iter().all(|a| is_simple_arg(&a.expr, depth + 1))
        }
        ExprKind::New {
            callee, args: None, ..
        } => is_simple_arg(callee, depth),
        ExprKind::Arrow(f) => match &f.body {
            Body::Block(_) => true,
            Body::Expr(b) => is_simple_arg(b, depth),
        },
        _ => false,
    }
}

/// A string literal with the preferred quotes, unless the other quote needs fewer escapes.
pub fn normalize_string(raw: &str, single: bool) -> String {
    let content = &raw[1..raw.len() - 1];
    let doubles = content.matches('"').count();
    let singles = content.matches('\'').count();
    let (preferred, alternate) = if single { ('\'', '"') } else { ('"', '\'') };
    let count = |q: char| if q == '"' { doubles } else { singles };
    let enclosing = if count(preferred) > count(alternate) {
        alternate
    } else {
        preferred
    };
    let other = if enclosing == '"' { '\'' } else { '"' };
    let mut out = String::with_capacity(raw.len());
    out.push(enclosing);
    let mut chars = content.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(n) if n == other => out.push(n),
                Some(n) => {
                    out.push('\\');
                    out.push(n);
                }
                None => out.push('\\'),
            }
        } else if c == enclosing {
            out.push('\\');
            out.push(c);
        } else {
            out.push(c);
        }
    }
    out.push(enclosing);
    out
}

/// ` where a, b`, or, when it does not fit, one check per line after `where`.
fn where_clause(checks: Vec<Doc>) -> Doc {
    cat![
        " where",
        group(indent(cat![line(), join(cat![",", line()], checks)]))
    ]
}
