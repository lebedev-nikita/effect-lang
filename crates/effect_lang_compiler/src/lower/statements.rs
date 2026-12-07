//! Statement lists, declarations, `return` and jumps.

use super::*;

impl<'a> Lowerer<'a> {
    /// Lowers the statements of a block body between `from` and `to`, keeping the text between
    /// them. The last statement receives `target`.
    pub(super) fn stmt_list(&mut self, stmts: &[Stmt], from: u32, to: u32, target: Target) -> Code {
        let has_defer = stmts
            .iter()
            .any(|s| matches!(s.kind, StmtKind::Defer { .. }));
        let fn_body = self.fn_body.take() == Some((from, to));
        // `defer` cleans up after the body of an `fn`, a layer or a `scope`; elsewhere it would
        // turn a block into a generator of its own without a keyword that shows it. A layer
        // lowers its body statement by statement, so its own `defer` never comes here.
        if has_defer && self.in_gen() && !fn_body && self.scope_body != Some((from, to)) {
            for s in stmts {
                if let StmtKind::Defer { kw, .. } = &s.kind {
                    self.err(
                        MISPLACED,
                        "'defer' is only allowed directly in an fn body, a layer body or a scope block; put the statements it cleans up after in scope { … }",
                        *kw,
                    );
                }
            }
        }
        if self.scope_body == Some((from, to)) {
            self.scope_body = None;
            if let Some(f) = self.frames.last_mut() {
                f.scope_var = Some(String::new());
            }
            return self.plain_stmt_list(stmts, from, to, target);
        }
        if has_defer && self.in_gen() && self.frame().kind != FrameKind::Layer {
            return self.deferred_list(stmts, from, to, target);
        }
        self.plain_stmt_list(stmts, from, to, target)
    }

    /// Like `stmt_list`, without wrapping the statements for `defer`.
    pub(super) fn plain_stmt_list(
        &mut self,
        stmts: &[Stmt],
        from: u32,
        to: u32,
        target: Target,
    ) -> Code {
        let mut out = Code::new();
        let mut cur = from;
        let last = stmts.len().saturating_sub(1);
        for (i, s) in stmts.iter().enumerate() {
            out.push_src(Span::new(cur, s.span.start));
            let ind = self.indent_at(s.span.start);
            let saved_indent = std::mem::replace(&mut self.indent, ind);
            self.pre.push(Vec::new());
            let t = if i == last {
                target.clone()
            } else {
                Target::Discard
            };
            let code = self.stmt_with_target(s, t);
            let pre = self.pre.pop().unwrap_or_default();
            for p in pre {
                out.push(p);
                out.push_text(self.nl());
            }
            out.push(code);
            self.indent = saved_indent;
            cur = s.span.end;
        }
        if stmts.is_empty() && is_value(&target) {
            self.err(
                MISPLACED,
                "A block used as a value must end with an expression",
                Span::new(from, to),
            );
        }
        out.push_src(Span::new(cur, to));
        out
    }

    pub(super) fn stmt_with_target(&mut self, s: &Stmt, target: Target) -> Code {
        // A `panic` that ends a block used as a value, or an `fn` body, returns from the
        // generator: as a statement, TypeScript would see the path go on and give the block
        // `undefined` as a value.
        if target != Target::Discard
            && self.in_gen()
            && let StmtKind::Expr(e) = &s.kind
            && let ExprKind::Panic { kw, args, parens } = &e.kind
        {
            return self.panic(*kw, args, *parens, true);
        }
        match target {
            Target::Discard => return self.stmt(s),
            Target::Tail => {
                return match &s.kind {
                    StmtKind::If(n) => self.if_stmt(n, &target),
                    StmtKind::Match(m) => self.match_stmt(m, &target),
                    StmtKind::Try(t) => self.try_stmt(t, &target),
                    StmtKind::Scope { kw, body } => self.scope_stmt(*kw, body, &target),
                    StmtKind::Block(b) => self.block(b, target),
                    _ => self.stmt(s),
                };
            }
            _ => {}
        }
        if diverges(s) {
            return self.stmt(s);
        }
        match &s.kind {
            StmtKind::Expr(e) if matches!(target, Target::Discard | Target::Tail) => self.stmt(s),
            StmtKind::Expr(e) => {
                let c = self.top_expr(e);
                let c = if matches!(target, Target::Assign(_)) {
                    temp_value(e, c)
                } else {
                    c
                };
                self.apply_target(c, &target)
            }
            StmtKind::Match(m) => self.match_stmt(m, &target),
            StmtKind::Try(t) => self.try_stmt(t, &target),
            StmtKind::Scope { kw, body } => self.scope_stmt(*kw, body, &target),
            _ => {
                let message = match &s.kind {
                    StmtKind::If(_) => {
                        "'if' cannot end a block used as a value; write 'cond ? a : b' or use match"
                    }
                    StmtKind::ForOf(_) => "A 'for' has no value; to collect values write 'each'",
                    StmtKind::ForC { .. } | StmtKind::While { .. } | StmtKind::DoWhile { .. } => {
                        "A loop cannot end a block used as a value"
                    }
                    _ => {
                        "A block used as a value must end with an expression, 'return', 'throw', 'break' or 'continue'"
                    }
                };
                self.err(MISPLACED, message, s.span);
                self.stmt(s)
            }
        }
    }

    pub(super) fn apply_target(&mut self, value: Code, target: &Target) -> Code {
        match target {
            Target::Discard | Target::Tail => value,
            Target::Return => self.value_return(value),
            Target::Assign(t) => Code::text(format!("{t} = ")).with(value),
            Target::Push(t) => Code::text(format!("{t}.push(")).with(value).with_text(")"),
        }
    }

    /// The block's value leaves the current function or generator.
    pub(super) fn value_return(&mut self, value: Code) -> Code {
        let f = self.frame();
        match f.kind {
            FrameKind::Fn | FrameKind::Plain => {
                let wrapped = self.with_result_type(value);
                Code::text("return ").with(wrapped)
            }
            FrameKind::BlockGen { wrap: true } => {
                Code::text("return ").with(self.completion("next", Some(value)))
            }
            FrameKind::BlockGen { wrap: false } | FrameKind::ParBody { .. } => {
                Code::text("return ").with(value)
            }
            FrameKind::Module | FrameKind::Layer | FrameKind::Finalizer => value,
        }
    }

    pub(super) fn with_result_type(&mut self, value: Code) -> Code {
        match self.frame().result_ty.clone() {
            Some(ty) => {
                self.used.ret = true;
                Code::text(format!("$ret<{ty}>("))
                    .with(value)
                    .with_text(")")
            }
            None => value,
        }
    }

    pub(super) fn explicit_return(&mut self, value: Option<Code>, span: Span) -> Code {
        let kind = self.frame().kind;
        // TypeScript reports a returned value of the wrong type at `return`.
        let kw = if span == Span::default() {
            Code::text("return")
        } else {
            Code::src(span)
        };
        match kind {
            FrameKind::Fn | FrameKind::Plain => match value {
                Some(v) => {
                    let v = self.with_result_type(v);
                    kw.with_text(" ").with(v)
                }
                None => kw,
            },
            FrameKind::BlockGen { wrap: true } => {
                let value = value.unwrap_or_else(|| Code::text("undefined"));
                Code::text("return ").with(self.completion("return", Some(value)))
            }
            // A generator in tail position passes `return` through; its frame then carries the
            // function's result type.
            FrameKind::BlockGen { wrap: false } => match value {
                Some(v) => {
                    let v = self.with_result_type(v);
                    kw.with_text(" ").with(v)
                }
                None => kw,
            },
            FrameKind::ParBody { collecting } => {
                let what = if collecting {
                    "each … par"
                } else {
                    "for … par"
                };
                self.err(
                    MISPLACED,
                    format!("'return' is not allowed in the body of '{what}'"),
                    span,
                );
                Code::text("return")
            }
            FrameKind::Finalizer => {
                self.err(
                    MISPLACED,
                    "'return' is not allowed in 'defer' or 'release'",
                    span,
                );
                Code::text("return")
            }
            FrameKind::Layer => {
                self.err(MISPLACED, "A layer body cannot return", span);
                Code::new()
            }
            FrameKind::Module => {
                self.err(MISPLACED, "'return' is only allowed in a function", span);
                Code::new()
            }
        }
    }

    /// Whether a `break` (or `continue`) here reaches a loop through enclosing nested generators.
    pub(super) fn loop_reachable(&self, brk: bool) -> bool {
        for f in self.frames.iter().rev() {
            if f.loops > 0 {
                return true;
            }
            match f.kind {
                FrameKind::BlockGen { .. } => {}
                FrameKind::ParBody { .. } => return !brk,
                _ => return false,
            }
        }
        false
    }

    pub(super) fn jump(&mut self, brk: bool, span: Span) -> Code {
        let word = if brk { "break" } else { "continue" };
        let loops = self.frame().loops;
        if !brk
            && loops > 0
            && let Some(entry) = self.frame_mut().continue_labels.last_mut()
            && entry.0 == loops
        {
            entry.2 = true;
            let label = entry.1.clone();
            let mut c = Code::new();
            if span == Span::default() {
                c.push_text(format!("break {label}"));
            } else {
                c.push_atom(format!("break {label}"), span);
            }
            return c;
        }
        let f = self.frame();
        if f.loops > 0 {
            let mut c = Code::new();
            if span == Span::default() {
                c.push_text(word);
            } else {
                c.push_src(span);
            }
            return c;
        }
        match f.kind {
            FrameKind::BlockGen { wrap: true } => {
                if !self.loop_reachable(brk) && span != Span::default() {
                    let message = match self
                        .frames
                        .iter()
                        .rev()
                        .find(|f| matches!(f.kind, FrameKind::ParBody { .. }))
                    {
                        Some(Frame {
                            kind: FrameKind::ParBody { collecting },
                            ..
                        }) => format!(
                            "'{word}' is not allowed in the body of '{} … par'",
                            if *collecting { "each" } else { "for" }
                        ),
                        _ => format!("'{word}' is only allowed in a loop"),
                    };
                    self.err(MISPLACED, message, span);
                }
                Code::text("return ").with(self.completion(word, None))
            }
            FrameKind::ParBody { collecting: false } if !brk => Code::text("return"),
            FrameKind::ParBody { collecting: true } if !brk => {
                self.used.none = true;
                Code::text("return $none")
            }
            FrameKind::ParBody { .. } if span == Span::default() => Code::text("return"),
            FrameKind::ParBody { collecting } => {
                let what = if collecting { "each" } else { "for" };
                self.err(
                    MISPLACED,
                    format!("'{word}' is not allowed in the body of '{what} … par'"),
                    span,
                );
                Code::text("return")
            }
            // The jump out of a nested generator repeats one that was already reported.
            _ if span == Span::default() => Code::new(),
            _ => {
                self.err(
                    MISPLACED,
                    format!("'{word}' is only allowed in a loop"),
                    span,
                );
                Code::new()
            }
        }
    }

    pub(super) fn stmt(&mut self, s: &Stmt) -> Code {
        match &s.kind {
            StmtKind::Expr(e) => {
                if matches!(e.kind, ExprKind::Each(_)) {
                    self.err(
                        UNUSED,
                        "The list made by 'each' is not used; to loop, write 'for'",
                        Span::new(e.span.start, e.span.start + 4),
                    );
                } else if self.is_pure(e) {
                    let message = if matches!(self.frame().kind, FrameKind::Fn | FrameKind::Plain) {
                        "This expression has no effect; to return its value, write 'return'"
                    } else {
                        "This expression has no effect"
                    };
                    self.err(UNUSED, message, e.span);
                }
                let c = self.top_expr(e);
                let c = self.check_dropped(e, c);
                guard_start(c, self.src)
            }
            StmtKind::Var {
                kw, decls, release, ..
            } => self.var_stmt(s.span, *kw, decls, release.as_ref()),
            StmtKind::Fn(f) => self.fn_decl(f, false),
            StmtKind::Function(f) => self.func(f, s.span),
            StmtKind::If(n) => self.if_stmt(n, &Target::Discard),
            StmtKind::ForOf(f) => self.for_of_stmt(f),
            StmtKind::ForC {
                kw,
                head,
                init,
                test,
                update,
                body,
            } => self.for_c(*kw, *head, init.as_deref(), test.as_ref(), update, body),
            StmtKind::While { kw, cond, body } => self.while_stmt(*kw, cond, body),
            StmtKind::DoWhile {
                kw,
                body,
                while_kw,
                cond,
            } => {
                self.pre.push(Vec::new());
                let deeper = self.deeper();
                let saved = std::mem::replace(&mut self.indent, deeper);
                let c = self.expr(cond);
                self.indent = saved;
                let pre = self.pre.pop().unwrap_or_default();
                if !pre.is_empty() {
                    return self.do_while_with_statements(*kw, body, pre, c);
                }
                self.frame_mut().loops += 1;
                let b = self.block(body, Target::Discard);
                self.frame_mut().loops -= 1;
                Code::src(*kw)
                    .with_text(" ")
                    .with(b)
                    .with_text(" ")
                    .with(Code::src(*while_kw))
                    .with_text(" (")
                    .with(c)
                    .with_text(")")
            }
            StmtKind::Break(span) => self.jump(true, *span),
            StmtKind::Continue(span) => self.jump(false, *span),
            StmtKind::Return { kw, arg } => {
                // `return try { … }` and the like: the construct's value is the function's result,
                // so a `return` inside it needs no wrapping.
                if matches!(self.frame().kind, FrameKind::Fn | FrameKind::Plain)
                    && let Some(e) = arg
                {
                    match &e.kind {
                        ExprKind::Try(t) => return self.try_stmt(t, &Target::Return),
                        ExprKind::Scope { kw, body } if self.in_gen() => {
                            return self.scope_stmt(*kw, body, &Target::Return);
                        }
                        ExprKind::Match(m) => return self.match_stmt(m, &Target::Return),
                        _ => {}
                    }
                }
                let v = arg.as_ref().map(|e| self.top_expr(e));
                self.explicit_return(v, *kw)
            }
            StmtKind::Throw { kw, arg } => {
                let v = self.expr(arg);
                if self.in_gen() {
                    let fail = self.effect("fail");
                    let mut c = Code::new();
                    c.push_atom(format!("return yield* {fail}("), *kw);
                    c.push(v);
                    c.push_text(")");
                    c
                } else {
                    Code::src(*kw).with_text(" ").with(v)
                }
            }
            StmtKind::Try(t) => self.try_stmt(t, &Target::Discard),
            StmtKind::Match(m) => self.match_stmt(m, &Target::Discard),
            StmtKind::Scope { kw, body } => self.scope_stmt(*kw, body, &Target::Discard),
            StmtKind::Defer { kw, body } => self.defer_stmt(*kw, body),
            StmtKind::Block(b) => self.block(b, Target::Discard),
            StmtKind::Import(_) | StmtKind::ExportList | StmtKind::Interface { .. } => {
                Code::src(s.span)
            }
            StmtKind::Export { kw, decl } => self.export(*kw, decl),
            StmtKind::ExportDefault { kw, expr } => {
                let e = self.expr(expr);
                self.splice(s.span, vec![(*kw, Code::src(*kw)), (expr.span, e)])
            }
            StmtKind::TypeAlias(a) => self.type_alias(a, false),
            StmtKind::Struct(d) => self.struct_decl(d, false, false),
            StmtKind::Error(d) => self.struct_decl(d, true, false),
            StmtKind::Enum(e) => self.enum_decl(e, false),
            StmtKind::Service(d) => self.service(d, false),
            StmtKind::Layer(d) => self.layer(d, false),
        }
    }

    pub(super) fn export(&mut self, kw: Span, decl: &Stmt) -> Code {
        match &decl.kind {
            StmtKind::TypeAlias(a) => self.type_alias(a, true),
            StmtKind::Struct(d) => self.struct_decl(d, false, true),
            StmtKind::Error(d) => self.struct_decl(d, true, true),
            StmtKind::Enum(e) => self.enum_decl(e, true),
            StmtKind::Service(d) => self.service(d, true),
            StmtKind::Layer(d) => self.layer(d, true),
            _ => {
                let inner = self.stmt(decl);
                Code::src(kw).with_text(" ").with(inner)
            }
        }
    }

    pub(super) fn block(&mut self, b: &Block, target: Target) -> Code {
        let inner = self.stmt_list(&b.stmts, b.span.start + 1, b.span.end - 1, target);
        Code::src(Span::new(b.span.start, b.span.start + 1))
            .with(inner)
            .with(Code::src(Span::new(b.span.end - 1, b.span.end)))
    }

    pub(super) fn var_stmt(
        &mut self,
        span: Span,
        kw: Span,
        decls: &[Decl],
        release: Option<&Release>,
    ) -> Code {
        if let Some(r) = release {
            return self.release(span, kw, &decls[0], r);
        }
        let mut parts = Vec::new();
        for d in decls {
            parts.extend(self.pattern_defaults(&d.pattern));
            if let Some(init) = &d.init {
                let c = self.top_expr(init);
                parts.push((init.span, c));
            }
        }
        self.splice(span, parts)
    }

    /// Lowered default values inside a destructuring pattern.
    pub(super) fn pattern_defaults(&mut self, p: &Pattern) -> Vec<(Span, Code)> {
        let mut out = Vec::new();
        match p {
            Pattern::Ident(_) => {}
            Pattern::Object { props, .. } => {
                for pp in props {
                    if let PropKey::Computed(_, e) = &pp.key {
                        let c = self.expr(e);
                        out.push((e.span, c));
                    }
                    if let Some(v) = &pp.value {
                        out.extend(self.pattern_defaults(v));
                    }
                    if let Some(d) = &pp.default {
                        let c = self.expr(d);
                        out.push((d.span, c));
                    }
                }
            }
            Pattern::Array { elems, .. } => {
                for el in elems.iter().flatten() {
                    out.extend(self.pattern_defaults(&el.pattern));
                    if let Some(d) = &el.default {
                        let c = self.expr(d);
                        out.push((d.span, c));
                    }
                }
            }
        }
        out
    }

    pub(super) fn params(&mut self, p: &Params) -> Code {
        // A default value has no statement before it to hold a block used as a value.
        self.pre.push(Vec::new());
        let mut parts = Vec::new();
        for param in &p.list {
            parts.extend(self.pattern_defaults(&param.pattern));
            if let Some(d) = &param.default {
                let c = self.expr(d);
                parts.push((d.span, c));
            }
            if !self.pre.last().is_none_or(Vec::is_empty) {
                self.err(
                    MISPLACED,
                    "A default value cannot be a try, scope, match or each; compute it in the body",
                    param.span,
                );
                if let Some(p) = self.pre.last_mut() {
                    p.clear();
                }
            }
        }
        self.pre.pop();
        self.splice(p.span, parts)
    }

    pub(super) fn param_names(&self, p: &Params) -> String {
        p.list
            .iter()
            .map(|x| {
                format!(
                    "{}{}",
                    if x.rest.is_some() { "..." } else { "" },
                    self.t(x.pattern.span())
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}
