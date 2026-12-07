//! Expressions, `!`, `await` and the `try` marker.

use super::*;

impl<'a> Lowerer<'a> {
    /// An expression in a position where running an effect needs no parentheses.
    pub(super) fn top_expr(&mut self, e: &Expr) -> Code {
        match &e.kind {
            ExprKind::Run(inner) if self.in_gen() => {
                let i = self.expr(inner);
                self.run_effect(i, e.span)
            }
            _ => self.expr(e),
        }
    }

    /// Whether `e` is a chain of member accesses, indexes and calls with a `?.` in it.
    pub(super) fn optional_chain(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Member { obj, dot, .. } => self.t(*dot) == "?." || self.optional_chain(obj),
            ExprKind::Index { obj, open, .. } => {
                self.t(*open).starts_with('?') || self.optional_chain(obj)
            }
            ExprKind::Call {
                callee, optional, ..
            } => optional.is_some() || self.optional_chain(callee),
            _ => false,
        }
    }

    /// A call used as a statement in effectful code is checked not to return an effect, which
    /// would never run: the most common mistake is a forgotten `!`.
    pub(super) fn check_dropped(&mut self, e: &Expr, c: Code) -> Code {
        if !self.in_gen() || !matches!(e.kind, ExprKind::Call { .. } | ExprKind::New { .. }) {
            return c;
        }
        self.used.drop = true;
        let mut out = Code::text("$drop(").with(c).with_text(")");
        // An empty span at the start of the call is free in the span map.
        out.push_atom(" satisfies void", Span::new(e.span.start, e.span.start));
        out
    }

    /// `yield* $run(operand)` for `operand!`, mapped onto the `!`.
    pub(super) fn run_effect(&mut self, operand: Code, span: Span) -> Code {
        self.used.run = true;
        let mut c = Code::new();
        c.push_atom("yield* $run(", Span::new(span.end - 1, span.end));
        c.push(operand);
        c.push_text(")");
        c
    }

    pub(super) fn is_plain(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Ident | ExprKind::Lit => true,
            ExprKind::Template(t) => t.exprs.iter().all(|(_, x, _)| self.is_plain(x)),
            ExprKind::TaggedTemplate(tag, t) => {
                self.is_plain(tag) && t.exprs.iter().all(|(_, x, _)| self.is_plain(x))
            }
            ExprKind::Array(elems) => elems.iter().all(|el| match el {
                Elem::Expr(x) | Elem::Spread(_, x) => self.is_plain(x),
                Elem::Hole(_) => true,
            }),
            ExprKind::Object(props) => props.iter().all(|p| match p {
                Prop::KeyValue { key, value } => self.key_plain(key) && self.is_plain(value),
                Prop::Shorthand(_) => true,
                Prop::Spread(_, x) => self.is_plain(x),
                Prop::Method { .. } => false,
            }),
            ExprKind::Paren(x)
            | ExprKind::Unary { arg: x, .. }
            | ExprKind::Postfix { arg: x, .. }
            | ExprKind::TypeOp { expr: x, .. } => self.is_plain(x),
            ExprKind::Arrow(f) => match &f.body {
                Body::Expr(b) => {
                    self.is_plain(b)
                        && f.params
                            .list
                            .iter()
                            .all(|p| p.default.as_ref().is_none_or(|d| self.is_plain(d)))
                }
                Body::Block(_) => false,
            },
            ExprKind::Member { obj, .. } => self.is_plain(obj),
            ExprKind::Index { obj, index, .. } => self.is_plain(obj) && self.is_plain(index),
            ExprKind::Call { callee, args, .. } => {
                self.is_plain(callee) && args.iter().all(|a| self.is_plain(&a.expr))
            }
            ExprKind::New { callee, args, .. } => {
                self.is_plain(callee)
                    && args
                        .as_ref()
                        .is_none_or(|(a, _)| a.iter().all(|x| self.is_plain(&x.expr)))
            }
            ExprKind::Binary { left, op, right } => {
                !matches!(self.t(*op), "==" | "!=") && self.is_plain(left) && self.is_plain(right)
            }
            ExprKind::Assign { left, right, .. } => self.is_plain(left) && self.is_plain(right),
            ExprKind::Cond {
                test, then, els, ..
            } => self.is_plain(test) && self.is_plain(then) && self.is_plain(els),
            _ => false,
        }
    }

    /// An expression whose only effect is its value, so that discarding it is a mistake.
    pub(super) fn is_pure(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Ident | ExprKind::Lit | ExprKind::AwaitSignal => true,
            ExprKind::Template(t) => t.exprs.iter().all(|(_, x, _)| self.is_pure(x)),
            ExprKind::Array(elems) => elems.iter().all(|el| match el {
                Elem::Expr(x) | Elem::Spread(_, x) => self.is_pure(x),
                Elem::Hole(_) => true,
            }),
            ExprKind::Object(props) => props.iter().all(|p| match p {
                Prop::KeyValue { key, value } => {
                    let key_pure = match key {
                        PropKey::Computed(_, k) => self.is_pure(k),
                        _ => true,
                    };
                    key_pure && self.is_pure(value)
                }
                Prop::Spread(_, x) => self.is_pure(x),
                Prop::Shorthand(_) | Prop::Method { .. } => true,
            }),
            ExprKind::Paren(x)
            | ExprKind::TypeOp { expr: x, .. }
            | ExprKind::Is { expr: x, .. } => self.is_pure(x),
            ExprKind::Unary { op, arg } => {
                !matches!(self.t(*op), "delete" | "void" | "++" | "--") && self.is_pure(arg)
            }
            ExprKind::Member { obj, .. } => self.is_pure(obj),
            ExprKind::Index { obj, index, .. } => self.is_pure(obj) && self.is_pure(index),
            ExprKind::Binary { left, right, .. } => self.is_pure(left) && self.is_pure(right),
            ExprKind::Cond {
                test, then, els, ..
            } => self.is_pure(test) && self.is_pure(then) && self.is_pure(els),
            ExprKind::Arrow(_) | ExprKind::Function(_) | ExprKind::Fn(_) => true,
            ExprKind::Variant { arg, .. } => arg.as_deref().is_none_or(|a| self.is_pure(a)),
            _ => false,
        }
    }

    pub(super) fn key_plain(&self, k: &PropKey) -> bool {
        match k {
            PropKey::Computed(_, e) => self.is_plain(e),
            _ => true,
        }
    }

    pub(super) fn expr(&mut self, e: &Expr) -> Code {
        if self.is_plain(e) {
            if let ExprKind::Ident = e.kind
                && self.in_await
                && self.t(e.span) == "$signal"
            {
                return Code::src(e.span);
            }
            return Code::src(e.span);
        }
        match &e.kind {
            ExprKind::Ident | ExprKind::Lit => Code::src(e.span),
            ExprKind::Template(t) => self.template(t),
            ExprKind::TaggedTemplate(tag, t) => {
                let tag_code = self.expr(tag);
                let tpl = self.template(t);
                self.splice(e.span, vec![(tag.span, tag_code), (t.span, tpl)])
            }
            ExprKind::Array(elems) => {
                let exprs: Vec<&Expr> = elems
                    .iter()
                    .filter_map(|el| match el {
                        Elem::Expr(x) | Elem::Spread(_, x) => Some(x),
                        Elem::Hole(_) => None,
                    })
                    .collect();
                let codes = self.exprs_in_order(&exprs);
                let parts = exprs.iter().map(|x| x.span).zip(codes).collect();
                self.splice(e.span, parts)
            }
            ExprKind::Object(props) => self.object(e.span, props),
            ExprKind::Paren(inner) => {
                let c = self.expr(inner);
                self.splice(e.span, vec![(inner.span, c)])
            }
            ExprKind::Arrow(f) => self.arrow(f),
            ExprKind::Function(f) => self.func(f, e.span),
            ExprKind::Fn(f) => self.fn_value(f, None),
            ExprKind::Member { obj, .. } => {
                let c = self.expr(obj);
                self.splice(e.span, vec![(obj.span, c)])
            }
            ExprKind::Index { obj, index, .. } => {
                if self.optional_chain(e) && has_block(index) {
                    self.err(
                        MISPLACED,
                        "An index after '?.' runs only sometimes, so it cannot be a try, scope, match or each; bind it to a const first",
                        index.span,
                    );
                }
                let codes = self.exprs_in_order(&[obj, index]);
                let mut it = codes.into_iter();
                self.splice(
                    e.span,
                    vec![
                        (obj.span, it.next().unwrap()),
                        (index.span, it.next().unwrap()),
                    ],
                )
            }
            ExprKind::Call { callee, args, .. } => {
                // A method call keeps its receiver: order the receiver, not the method, with the arguments.
                let (head, head_span): (&Expr, Span) = match &callee.kind {
                    ExprKind::Member { obj, .. } => (obj, obj.span),
                    _ => (callee, callee.span),
                };
                let mut exprs: Vec<&Expr> = vec![head];
                exprs.extend(args.iter().map(|a| &a.expr));
                let codes = self.exprs_in_order(&exprs);
                if self.optional_chain(e) && args.iter().any(|a| has_block(&a.expr)) {
                    self.err(
                        MISPLACED,
                        "An argument of an optional call runs only sometimes, so it cannot be a try, scope, match or each; bind it to a const first",
                        e.span,
                    );
                }
                let mut parts = vec![(head_span, codes[0].clone())];
                for (a, c) in args.iter().zip(codes.into_iter().skip(1)) {
                    parts.push((a.expr.span, c));
                }
                self.splice(e.span, parts)
            }
            ExprKind::New { callee, args, .. } => {
                let mut exprs: Vec<&Expr> = vec![callee];
                if let Some((a, _)) = args {
                    exprs.extend(a.iter().map(|x| &x.expr));
                }
                let codes = self.exprs_in_order(&exprs);
                let parts = exprs.iter().map(|x| x.span).zip(codes).collect();
                self.splice(e.span, parts)
            }
            ExprKind::Run(inner) => {
                let i = self.expr(inner);
                if !self.require_gen("'!'", Span::new(e.span.end - 1, e.span.end)) {
                    return i;
                }
                Code::text("(")
                    .with(self.run_effect(i, e.span))
                    .with_text(")")
            }
            ExprKind::Await { kw, arg } => {
                if !self.require_gen("'await'", *kw) {
                    return self.expr(arg);
                }
                let eff = self.await_effect(*kw, arg);
                Code::text("(yield* ").with(eff).with_text(")")
            }
            ExprKind::TryMark { kw, arg } => {
                if !self.require_gen("The 'try' marker", *kw) {
                    return self.expr(arg);
                }
                let eff = self.try_mark_effect(*kw, arg);
                Code::text("(yield* ").with(eff).with_text(")")
            }
            ExprKind::AwaitSignal => {
                if !self.in_await {
                    self.err(
                        MISPLACED,
                        "'await.signal' is only available inside the operand of 'await'",
                        e.span,
                    );
                }
                let mut c = Code::new();
                c.push_alias("$signal", e.span);
                c
            }
            ExprKind::Unary { arg, .. }
            | ExprKind::Postfix { arg, .. }
            | ExprKind::TypeOp { expr: arg, .. } => {
                let c = self.expr(arg);
                self.splice(e.span, vec![(arg.span, c)])
            }
            ExprKind::Binary { left, op, right } => self.binary(e, left, *op, right),
            ExprKind::Assign { left, op, right } => {
                let op_text = self.t(*op);
                if !matches!(op_text, "&&=" | "||=" | "??=") {
                    // The target's object and key are evaluated before the value, as in
                    // JavaScript, also when the value needs statements.
                    let (l, r) = match &left.kind {
                        ExprKind::Index { obj, index, .. } => {
                            let mut c = self.exprs_in_order(&[obj, index, right]).into_iter();
                            let (o, i, r) =
                                (c.next().unwrap(), c.next().unwrap(), c.next().unwrap());
                            (
                                self.splice(left.span, vec![(obj.span, o), (index.span, i)]),
                                r,
                            )
                        }
                        ExprKind::Member { obj, .. } => {
                            let mut c = self.exprs_in_order(&[obj, right]).into_iter();
                            let (o, r) = (c.next().unwrap(), c.next().unwrap());
                            (self.splice(left.span, vec![(obj.span, o)]), r)
                        }
                        _ => {
                            let l = self.expr(left);
                            (l, self.expr(right))
                        }
                    };
                    return self.splice(e.span, vec![(left.span, l), (right.span, r)]);
                }
                let l = self.expr(left);
                self.pre.push(Vec::new());
                let r = self.expr(right);
                let right_pre = self.pre.pop().unwrap_or_default();
                if right_pre.is_empty() {
                    return self.splice(e.span, vec![(left.span, l), (right.span, r)]);
                }
                // The right side needs statements: run them only when the assignment happens.
                if !matches!(left.kind, ExprKind::Ident) {
                    self.err(
                        MISPLACED,
                        format!("Bind the value to a const before '{op_text}': its right side runs only sometimes"),
                        *op,
                    );
                }
                let name = l.render_text(self.src);
                let test = match op_text {
                    "&&=" => format!("if ({name}) {{"),
                    "||=" => format!("if (!{name}) {{"),
                    _ => format!("if ({name} === undefined || {name} === null) {{"),
                };
                let inner = self.deeper();
                let mut c = Code::text(test);
                for p in right_pre {
                    c.push_text(format!("\n{inner}"));
                    c.push(p);
                }
                c.push_text(format!("\n{inner}"));
                c.push(l);
                c.push_text(" = ");
                c.push(r);
                c.push_text(self.nl());
                c.push_text("}");
                self.push_pre(c);
                Code::text(name)
            }
            ExprKind::Is {
                expr,
                kw,
                not,
                variants,
            } if variants.len() > 1 => {
                self.used.is = true;
                let x = self.expr(expr);
                let op_span = match not {
                    Some(n) => kw.to(*n),
                    None => *kw,
                };
                let mut c = Code::new();
                c.push_atom(if not.is_some() { "!$is(" } else { "$is(" }, op_span);
                c.push(x);
                c.push_text(", [");
                for (i, v) in variants.iter().enumerate() {
                    if i > 0 {
                        c.push_text(", ");
                    }
                    c.push_atom(format!("\"{}\"", self.t(v.name)), v.name);
                }
                c.push_text("])");
                c
            }
            ExprKind::Is {
                expr,
                kw,
                not,
                variants,
            } => {
                let variant = &variants[0];
                let x = self.expr(expr);
                let needs_parens = !matches!(
                    expr.kind,
                    ExprKind::Ident
                        | ExprKind::Member { .. }
                        | ExprKind::Call { .. }
                        | ExprKind::Index { .. }
                        | ExprKind::Paren(_)
                        | ExprKind::Run(_)
                );
                let mut c = if needs_parens {
                    Code::text("(").with(x).with_text(")")
                } else {
                    x
                };
                let op_span = match not {
                    Some(n) => kw.to(*n),
                    None => *kw,
                };
                // After `a?.b`, the tag is read with `?.` as well: `a?.b._tag` would fail when
                // `a` is missing.
                let dot = if self.optional_chain(expr) { "?." } else { "." };
                c.push_atom(
                    if not.is_some() {
                        format!("{dot}_tag !==")
                    } else {
                        format!("{dot}_tag ===")
                    },
                    op_span,
                );
                c.push_text(" \"");
                c.push_src(variant.name);
                c.push_text("\"");
                c
            }
            ExprKind::Variant { name, arg, .. } => self.variant(*name, arg.as_deref()),
            ExprKind::Cond {
                test, then, els, ..
            } => self.cond_expr(e, test, then, els),
            ExprKind::Match(m) => self.match_expr(m),
            ExprKind::Try(t) => self.try_expr(t),
            ExprKind::Scope { kw, body } => self.scope_expr(*kw, body),
            ExprKind::Each(f) => self.each_expr(f),
            ExprKind::Par { kw, args, parens } => {
                if !self.require_gen("'par'", *kw) {
                    return Code::src(e.span);
                }
                let exprs: Vec<&Expr> = args.iter().map(|a| &a.expr).collect();
                let codes = self.exprs_in_order(&exprs);
                let all = self.effect("all");
                let mut c = Code::new();
                c.push_atom(format!("{all}("), *kw);
                c.push_text("[");
                let inner = self.splice(
                    Span::new(parens.start + 1, parens.end - 1),
                    exprs.iter().map(|x| x.span).zip(codes).collect(),
                );
                c.push(inner);
                c.push_text("], { concurrency: \"unbounded\" })");
                c
            }
            ExprKind::Panic { kw, args, parens } => self.panic(*kw, args, *parens, false),
        }
    }

    /// `panic(…)`: a defect in effectful code, a marked exception in a plain function. With
    /// `ends`, the panic ends a path of a generator, which returns it so that TypeScript sees
    /// that the path ends there.
    pub(super) fn panic(&mut self, kw: Span, args: &[Arg], parens: Span, ends: bool) -> Code {
        let exprs: Vec<&Expr> = args.iter().map(|a| &a.expr).collect();
        let codes = self.exprs_in_order(&exprs);
        let inner = self.splice(
            Span::new(parens.start + 1, parens.end - 1),
            exprs.iter().map(|x| x.span).zip(codes).collect(),
        );
        let mut c = Code::new();
        if self.in_gen() {
            let die = self.effect("die");
            if ends {
                c.push_atom(format!("return yield* {die}("), kw);
                c.push(inner);
                c.push_text(")");
            } else {
                c.push_atom(format!("(yield* {die}("), kw);
                c.push(inner);
                c.push_text("))");
            }
        } else {
            self.used.panic = true;
            c.push_atom("$panic(", kw);
            c.push(inner);
            c.push_text(")");
        }
        c
    }

    pub(super) fn binary(&mut self, e: &Expr, left: &Expr, op: Span, right: &Expr) -> Code {
        let op_text = self.t(op);
        if matches!(op_text, "==" | "!=")
            && (matches!(left.kind, ExprKind::Variant { .. })
                || matches!(right.kind, ExprKind::Variant { .. }))
        {
            self.err(
                MISPLACED,
                format!("Compare a variant with 'is': x is .Name; '{op_text}' compares references"),
                op,
            );
        }
        let op_code = match op_text {
            "==" => {
                let mut c = Code::new();
                c.push_atom("===", op);
                c
            }
            "!=" => {
                let mut c = Code::new();
                c.push_atom("!==", op);
                c
            }
            _ => Code::src(op),
        };
        if matches!(op_text, "&&" | "||" | "??") {
            let l = self.expr(left);
            self.pre.push(Vec::new());
            let r = self.expr(right);
            let right_pre = self.pre.pop().unwrap_or_default();
            if right_pre.is_empty() {
                return self.splice(e.span, vec![(left.span, l), (op, op_code), (right.span, r)]);
            }
            // The right side needs statements: run them only when the operator would evaluate it.
            let t = self.temp();
            self.push_pre(Code::text(format!("let {t}")));
            self.push_pre(Code::text(format!("{t} = ")).with(l));
            let test = match op_text {
                "&&" => format!("if ({t}) {{"),
                "||" => format!("if (!{t}) {{"),
                _ => format!("if ({t} === undefined || {t} === null) {{"),
            };
            let inner = self.deeper();
            let mut c = Code::text(test);
            for p in right_pre {
                c.push_text(format!("\n{inner}"));
                c.push(p);
            }
            c.push_text(format!("\n{inner}{t} = "));
            c.push(r);
            c.push_text(self.nl());
            c.push_text("}");
            self.push_pre(c);
            return Code::text(t);
        }
        let codes = self.exprs_in_order(&[left, right]);
        let mut it = codes.into_iter();
        self.splice(
            e.span,
            vec![
                (left.span, it.next().unwrap()),
                (op, op_code),
                (right.span, it.next().unwrap()),
            ],
        )
    }

    pub(super) fn template(&mut self, t: &Template) -> Code {
        let exprs: Vec<&Expr> = t.exprs.iter().map(|(_, x, _)| x).collect();
        let codes = self.exprs_in_order(&exprs);
        let parts = exprs.iter().map(|x| x.span).zip(codes).collect();
        self.splice(t.span, parts)
    }

    pub(super) fn object(&mut self, span: Span, props: &[Prop]) -> Code {
        let inner = self.object_inner(span, props);
        Code::src(Span::new(span.start, span.start + 1))
            .with(inner)
            .with(Code::src(Span::new(span.end - 1, span.end)))
    }

    /// The text between the braces of an object literal.
    pub(super) fn object_inner(&mut self, span: Span, props: &[Prop]) -> Code {
        // Keys and values run in the order they are written, also when one of them needs
        // statements.
        let mut exprs: Vec<&Expr> = Vec::new();
        for p in props {
            match p {
                Prop::KeyValue { key, value } => {
                    if let PropKey::Computed(_, k) = key {
                        exprs.push(k);
                    }
                    exprs.push(value);
                }
                Prop::Spread(_, x) => exprs.push(x),
                Prop::Shorthand(_) | Prop::Method { .. } => {}
            }
        }
        let codes = self.exprs_in_order(&exprs);
        let mut parts: Vec<(Span, Code)> = exprs.iter().map(|x| x.span).zip(codes).collect();
        for p in props {
            match p {
                Prop::KeyValue { .. } | Prop::Shorthand(_) | Prop::Spread(..) => {}
                Prop::Method { func, .. } => {
                    if let Body::Block(b) = &func.body {
                        let body = self.function_body(b);
                        let mut ps = Vec::new();
                        for param in &func.params.list {
                            if let Some(d) = &param.default {
                                let c = self.expr(d);
                                ps.push((d.span, c));
                            }
                        }
                        let _ = ps;
                        parts.push((b.span, body));
                    }
                }
            }
        }
        parts.sort_by_key(|(s, _)| s.start);
        self.splice(Span::new(span.start + 1, span.end - 1), parts)
    }

    pub(super) fn variant(&mut self, name: Span, arg: Option<&Expr>) -> Code {
        // A misspelled tag is reported at the property, which stands for the variant's name.
        let mut c = Code::text("({ ");
        c.push_atom("_tag", name);
        c.push_text(format!(": \"{}\" as const", self.t(name)));
        match arg.map(|a| (&a.kind, a)) {
            Some((ExprKind::Object(props), a)) => {
                if !props.is_empty() {
                    c.push_text(",");
                    let inner = self.object_inner(a.span, props);
                    c.push(inner);
                }
            }
            Some((_, a)) => {
                c.push_text(", ...");
                c.push(self.expr(a));
            }
            None => {}
        }
        c.push_text(" })");
        c
    }

    pub(super) fn await_effect(&mut self, kw: Span, arg: &Expr) -> Code {
        self.check_marker_operand(arg);
        let uses_signal = contains_signal(arg);
        let saved = (self.in_await, self.in_marker);
        (self.in_await, self.in_marker) = (true, true);
        let inner = self.with_frame(Frame::new(FrameKind::Plain), |l| l.expr(arg));
        (self.in_await, self.in_marker) = saved;
        let try_promise = self.effect("tryPromise");
        let mut c = Code::new();
        // The arrow is part of the atom so that an error about the operand lands on `await`.
        let arrow = if uses_signal {
            "($signal) => "
        } else {
            "() => "
        };
        self.used.unpanic = true;
        self.used.cause = true;
        c.push_atom(format!("$unpanic({try_promise}({arrow}"), kw);
        c.push(inner);
        c.push_text("))");
        c
    }

    pub(super) fn try_mark_effect(&mut self, kw: Span, arg: &Expr) -> Code {
        self.check_marker_operand(arg);
        let saved = std::mem::replace(&mut self.in_marker, true);
        let inner = self.with_frame(Frame::new(FrameKind::Plain), |l| l.expr(arg));
        self.in_marker = saved;
        let try_fn = self.effect("try");
        let mut c = Code::new();
        self.used.unpanic = true;
        self.used.cause = true;
        c.push_atom(format!("$unpanic({try_fn}(() => "), kw);
        c.push(inner);
        c.push_text("))");
        c
    }

    pub(super) fn check_marker_operand(&mut self, arg: &Expr) {
        if let Some(span) = find_effect(arg) {
            self.err(MISPLACED, "The operand of 'await' or 'try' cannot run effects; bind the value to a const first", span);
        }
    }
}
