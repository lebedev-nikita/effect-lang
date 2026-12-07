//! The constructs whose bodies become generators of their own: `try`, `catch`, `scope`, `defer` and
//! `release`, and the rule that their bodies do not assign outer variables.

use super::*;

impl<'a> Lowerer<'a> {
    pub(super) fn needs_wrap(&self, esc: Escapes, target: &Target) -> bool {
        if esc.brk || esc.cont {
            return true;
        }
        if !esc.ret {
            return false;
        }
        let transparent = matches!(
            self.frame().kind,
            FrameKind::Fn | FrameKind::BlockGen { wrap: false }
        );
        !(transparent && matches!(target, Target::Return | Target::Tail))
    }

    /// Runs a nested generator and turns its completion into the effect of `target`.
    pub(super) fn finish_gen(
        &mut self,
        gen_c: Code,
        wrap: bool,
        esc: Escapes,
        target: &Target,
    ) -> Code {
        if !wrap {
            let run = Code::text("yield* ").with(gen_c);
            return match target {
                Target::Tail if esc.ret => Code::text("return ").with(run),
                _ => self.apply_target(run, target),
            };
        }
        let (mut c, k) = self.run_wrapped(gen_c, esc);
        if is_value(target) {
            let v = self.apply_target(Code::text(format!("{k}.$v")), target);
            c.push_text(self.nl());
            c.push(v);
        }
        c
    }

    /// Runs a wrapped nested generator into a temporary and leaves the enclosing code where it
    /// returned, broke or continued. Returns the statements and the temporary.
    pub(super) fn run_wrapped(&mut self, gen_c: Code, esc: Escapes) -> (Code, String) {
        let k = self.temp();
        let nl = self.nl();
        let mut c = Code::text(format!("const {k} = yield* ")).with(gen_c);
        if esc.ret {
            let r = self.explicit_return(Some(Code::text(format!("{k}.$v"))), Span::default());
            c.push_text(format!("{nl}if ({k}.$k === \"return\") "));
            c.push(r);
        }
        for (escapes, brk) in [(esc.brk, true), (esc.cont, false)] {
            if !escapes {
                continue;
            }
            let word = if brk { "break" } else { "continue" };
            let jump = self.jump(brk, Span::default());
            c.push_text(format!("{nl}if ({k}.$k === \"{word}\") "));
            c.push(jump);
        }
        (c, k)
    }

    /// The expression form of a nested generator's result.
    pub(super) fn gen_value(&mut self, gen_c: Code, wrap: bool, esc: Escapes) -> Code {
        if !wrap {
            return Code::text("(yield* ").with(gen_c).with_text(")");
        }
        let (c, k) = self.run_wrapped(gen_c, esc);
        self.push_pre(c);
        Code::text(format!("{k}.$v"))
    }

    /// A completion of a wrapped nested generator: how the block ended, and its value.
    pub(super) fn completion(&self, kind: &str, value: Option<Code>) -> Code {
        let mut c = Code::text(format!("{{ $k: \"{kind}\" as const"));
        if let Some(v) = value {
            c.push_text(", $v: ");
            c.push(v);
        }
        c.push_text(" }");
        c
    }

    /// Reports each assignment in `stmts` to a variable declared outside them: a block of `kind`
    /// runs as a generator of its own, where TypeScript would not follow the assignment.
    pub(super) fn check_block(&mut self, kind: BlockKind, stmts: &[Stmt], declared: &[Span]) {
        for span in OuterAssignments::of(self.src, stmts, declared) {
            let message = block_rule_message(span.text(self.src), kind);
            self.err(MISPLACED, message, span);
        }
    }

    /// A `return` at the end of a generator in tail position, mapped onto the closing brace `close`.
    /// Without it, a body that returns a value on some paths and runs off its end on others is
    /// reported by `noImplicitReturns` on the whole generated function, which has no place in the
    /// source.
    pub(super) fn closing_return(&self, stmts: &[Stmt], close: Span) -> Option<Code> {
        if !escapes_stmts(stmts, 0, false).ret || !tail_completes(stmts) {
            return None;
        }
        let before = &self.src[..close.start as usize];
        let line_start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
        let lead = &before[line_start..];
        let mut c = Code::new();
        if lead.trim().is_empty() {
            c.push_text("  ");
            c.push_atom("return", close);
            c.push_text(format!("\n{lead}"));
        } else {
            c.push_text("; ");
            c.push_atom("return", close);
            c.push_text(" ");
        }
        Some(c)
    }

    /// The frame of a nested generator that lowers its statements for `inner`.
    pub(super) fn gen_frame(&self, wrap: bool, inner: &Target) -> Frame {
        Frame {
            // A generator in tail position returns for the function, so its returns are checked.
            result_ty: if *inner == Target::Tail {
                self.frame().result_ty.clone()
            } else {
                None
            },
            ..Frame::new(FrameKind::BlockGen { wrap })
        }
    }

    /// The statements of `block` as a nested generator, between `prefix` and `suffix`.
    pub(super) fn gen_body(
        &mut self,
        block: &Block,
        wrap: bool,
        inner: Target,
        prefix: Code,
        suffix: Code,
    ) -> Code {
        let (stmts, from, to) = (&block.stmts, block.span.start + 1, block.span.end - 1);
        let frame = self.gen_frame(wrap, &inner);
        let close = Span::new(to, to + 1);
        let body = self.with_frame(frame, |l| {
            let mut c = prefix;
            let finish = wrap && inner == Target::Discard && !stmts.last().is_some_and(diverges);
            let tail = inner == Target::Tail && !has_defer(stmts);
            c.push(l.stmt_list(stmts, from, to, inner));
            c.push(suffix);
            if finish {
                c.push_text(format!("{}  return ", l.nl()));
                c.push(l.completion("next", None));
                c.push_text(l.nl());
            }
            if tail && let Some(r) = l.closing_return(stmts, close) {
                c.push(r);
            }
            c
        });
        let gen_c = self.effect("gen");
        Code::text(format!("{gen_c}(function*() {{"))
            .with(body)
            .with_text("})")
    }

    pub(super) fn scope_stmt(&mut self, kw: Span, body: &Block, target: &Target) -> Code {
        if !self.require_gen("'scope'", kw) {
            return Code::new();
        }
        self.check_block(BlockKind::Scope, &body.stmts, &[]);
        let esc = escapes_block(body);
        let wrap = self.needs_wrap(esc, target);
        self.scope_body = Some((body.span.start + 1, body.span.end - 1));
        let inner = self.gen_body(
            body,
            wrap,
            inner_target(target, wrap),
            Code::new(),
            Code::new(),
        );
        let scoped = self.effect("scoped");
        let mut gen_c = Code::new();
        gen_c.push_atom(format!("{scoped}("), kw);
        gen_c.push(inner);
        gen_c.push_text(")");
        self.finish_gen(gen_c, wrap, esc, target)
    }

    pub(super) fn scope_expr(&mut self, kw: Span, body: &Block) -> Code {
        if !self.require_gen("'scope'", kw) {
            return Code::text("undefined");
        }
        self.check_block(BlockKind::Scope, &body.stmts, &[]);
        let esc = escapes_block(body);
        let wrap = esc.any();
        self.scope_body = Some((body.span.start + 1, body.span.end - 1));
        let inner = self.gen_body(body, wrap, Target::Return, Code::new(), Code::new());
        let scoped = self.effect("scoped");
        let mut gen_c = Code::new();
        gen_c.push_atom(format!("{scoped}("), kw);
        gen_c.push(inner);
        gen_c.push_text(")");
        self.gen_value(gen_c, wrap, esc)
    }

    pub(super) fn deferred_list(
        &mut self,
        stmts: &[Stmt],
        from: u32,
        to: u32,
        target: Target,
    ) -> Code {
        let esc = escapes_stmts(stmts, 0, false);
        let wrap = self.needs_wrap(esc, &target);
        let inner = inner_target(&target, wrap);
        self.temps += 1;
        let scope_var = format!("$s{}", self.temps);
        let frame = Frame {
            scope_var: Some(scope_var.clone()),
            ..self.gen_frame(wrap, &inner)
        };
        let body = self.with_frame(frame, |l| {
            let finish = wrap && inner == Target::Discard && !stmts.last().is_some_and(diverges);
            let tail = inner == Target::Tail;
            let mut c = l.plain_stmt_list(stmts, from, to, inner);
            if finish {
                c.push_text(format!("{}return ", l.nl()));
                c.push(l.completion("next", None));
            }
            if tail && let Some(r) = l.closing_return(stmts, Span::new(to, to + 1)) {
                c.push(r);
            }
            c
        });
        // The wrapper takes the indentation of the statements it replaces.
        let outer_nl = self.nl();
        let ind = stmts
            .first()
            .map(|s| self.indent_at(s.span.start))
            .unwrap_or_else(|| self.indent.clone());
        let saved = std::mem::replace(&mut self.indent, ind);
        let scoped_with = self.effect("scopedWith");
        let gen_fn = self.effect("gen");
        let gen_c = Code::text(format!(
            "{scoped_with}(({scope_var}) => {gen_fn}(function*() {{"
        ))
        .with(body)
        .with_text(format!("{}}}))", self.nl()));
        let nl = self.nl();
        let done = self.finish_gen(gen_c, wrap, esc, &target);
        self.indent = saved;
        Code::text(nl).with(done).with_text(outer_nl)
    }

    pub(super) fn defer_stmt(&mut self, kw: Span, body: &Stmt) -> Code {
        if !self.require_gen("'defer'", kw) {
            return Code::new();
        }
        self.check_block(BlockKind::Defer, std::slice::from_ref(body), &[]);
        let inner = self.finalizer_body(body);
        let or_die = self.effect("orDie");
        let scope_var = self
            .frames
            .iter()
            .rev()
            .find_map(|f| f.scope_var.clone())
            .unwrap_or_else(|| "$scope".to_string());
        // In a layer or directly in a `scope` body, the scope is in the context.
        if self.frame().kind == FrameKind::Layer || scope_var.is_empty() {
            let add = self.effect("addFinalizer");
            let as_void = self.effect("asVoid");
            let mut c = Code::new();
            c.push_atom(format!("yield* {add}(() => {as_void}({or_die}("), kw);
            c.push(inner);
            c.push_text(")))");
            return c;
        }
        // `Effect.addFinalizer` keeps the services the finalizer needs; it finds the scope of the
        // enclosing block as a service.
        self.used.scope = true;
        let provide = self.effect("provideService");
        let add = self.effect("addFinalizer");
        let as_void = self.effect("asVoid");
        let mut c = Code::new();
        c.push_atom(
            format!("yield* {provide}({add}(() => {as_void}({or_die}("),
            kw,
        );
        c.push(inner);
        c.push_text(format!("))), $Scope.Scope, {scope_var})"));
        c
    }

    /// The body of `defer` or `release` as an effect.
    pub(super) fn finalizer_body(&mut self, body: &Stmt) -> Code {
        let gen_c = self.effect("gen");
        let inner = self.with_frame(Frame::new(FrameKind::Finalizer), |l| match &body.kind {
            StmtKind::Block(b) => l.block(b, Target::Discard),
            _ => {
                l.pre.push(Vec::new());
                let c = l.stmt(body);
                let mut out = Code::text("{ ");
                for p in l.pre.pop().unwrap_or_default() {
                    out.push(p);
                    out.push_text("; ");
                }
                out.push(c);
                out.push_text(" }");
                out
            }
        });
        Code::text(format!("{gen_c}(function*() "))
            .with(inner)
            .with_text(")")
    }

    pub(super) fn release(&mut self, span: Span, kw: Span, d: &Decl, r: &Release) -> Code {
        if !self.require_gen("'release'", r.kw) {
            return Code::new();
        }
        let Some(init) = &d.init else {
            return Code::new();
        };
        let acquire = self.as_effect(init);
        self.check_block(BlockKind::Release, std::slice::from_ref(&*r.body), &[]);
        let release = self.finalizer_body(&r.body);
        let acquire_release = self.effect("acquireRelease");
        let or_die = self.effect("orDie");
        let mut c = Code::src(Span::new(kw.start, init.span.start));
        c.push_atom(format!("yield* {acquire_release}("), r.kw);
        c.push(acquire);
        c.push_text(", (");
        c.push(Code::text(self.t(d.pattern.span())));
        c.push_text(format!(") => {or_die}("));
        c.push(release);
        c.push_text("))");
        let _ = span;
        c
    }

    /// An expression turned into an effect without running it.
    pub(super) fn as_effect(&mut self, e: &Expr) -> Code {
        match &e.kind {
            ExprKind::Run(inner) => self.expr(inner),
            ExprKind::Await { kw, arg } => self.await_effect(*kw, arg),
            ExprKind::TryMark { kw, arg } => self.try_mark_effect(*kw, arg),
            _ => {
                let gen_c = self.effect("gen");
                self.pre.push(Vec::new());
                let v = self.with_frame(Frame::new(FrameKind::BlockGen { wrap: false }), |l| {
                    l.top_expr(e)
                });
                let pre = self.pre.pop().unwrap_or_default();
                let mut c = Code::text(format!("{gen_c}(function*() {{ "));
                for p in pre {
                    c.push(p);
                    c.push_text("; ");
                }
                c.push_text("return ");
                c.push(v);
                c.push_text(" })");
                c
            }
        }
    }

    pub(super) fn try_stmt(&mut self, t: &TryNode, target: &Target) -> Code {
        if !self.in_gen() {
            return self.js_try(t, target);
        }
        if let Some((fkw, _)) = &t.finally {
            self.err(
                MISPLACED,
                "'finally' is not available in effectful code; use defer",
                *fkw,
            );
        }
        if t.catches.is_empty() {
            self.err(MISPLACED, "'try' needs at least one 'catch'", t.kw);
        }
        let esc = try_escapes(t);
        let wrap = self.needs_wrap(esc, target);
        let gen_c = self.try_gen(t, wrap, inner_target(target, wrap));
        self.finish_gen(gen_c, wrap, esc, target)
    }

    pub(super) fn try_expr(&mut self, t: &TryNode) -> Code {
        if !self.in_gen() {
            let v = self.temp();
            self.push_pre(Code::text(format!("let {v}")));
            let code = self.js_try(t, &Target::Assign(v.clone()));
            self.push_pre(code);
            return Code::text(v);
        }
        if t.catches.is_empty() {
            self.err(MISPLACED, "'try' needs at least one 'catch'", t.kw);
        }
        let esc = try_escapes(t);
        let wrap = esc.any();
        let gen_c = self.try_gen(t, wrap, Target::Return);
        self.gen_value(gen_c, wrap, esc)
    }

    pub(super) fn try_gen(&mut self, t: &TryNode, wrap: bool, inner_t: Target) -> Code {
        self.check_block(BlockKind::Try, &t.body.stmts, &[]);
        for c in &t.catches {
            let bound = match &c.kind {
                CatchKind::All(name) => name.iter().copied().collect(),
                CatchKind::Tags { bind: Some(b), .. } => {
                    let mut spans = Vec::new();
                    b.bindings(&mut spans);
                    spans
                }
                CatchKind::Tags { bind: None, .. } => Vec::new(),
            };
            self.check_block(BlockKind::Catch, &c.body.stmts, &bound);
        }
        let catch_all = t
            .catches
            .iter()
            .any(|c| matches!(c.kind, CatchKind::All(_)));
        let (prefix, suffix) = if catch_all {
            self.used.cause = true;
            self.used.rethrow = true;
            let fail = self.effect("fail");
            let nl = self.nl();
            (
                Code::text(format!("{nl}  try {{")),
                Code::text(format!(
                    "{nl}  }} catch ($x) {{{nl}    $rethrow($x){nl}    return yield* {fail}(new $Cause.UnknownError($x)){nl}  }}{nl}"
                )),
            )
        } else {
            (Code::new(), Code::new())
        };
        let body = self.gen_body(&t.body, wrap, inner_t.clone(), prefix, suffix);
        let catch_fn = self.effect("catch");
        let gen_fn = self.effect("gen");
        let mut handler = Code::new();
        handler.push_atom(
            format!(".pipe({catch_fn}(($e) => {gen_fn}(function*() {{"),
            t.catches.first().map(|c| c.kw).unwrap_or(t.kw),
        );
        let inner = self.deeper();
        let saved = std::mem::replace(&mut self.indent, inner.clone());
        let mut first = true;
        let mut has_all = false;
        for c in &t.catches {
            let frame = self.gen_frame(wrap, &inner_t);
            let arm = self.with_frame(frame, |l| {
                let finish = wrap
                    && inner_t == Target::Discard
                    && !c.body.stmts.last().is_some_and(diverges);
                let tail = inner_t == Target::Tail && !has_defer(&c.body.stmts);
                let mut a = l.stmt_list(
                    &c.body.stmts,
                    c.body.span.start + 1,
                    c.body.span.end - 1,
                    inner_t.clone(),
                );
                if finish {
                    a.push_text(format!("{}return ", l.nl()));
                    a.push(l.completion("next", None));
                }
                let close = Span::new(c.body.span.end - 1, c.body.span.end);
                if tail && let Some(r) = l.closing_return(&c.body.stmts, close) {
                    a.push(r);
                }
                a
            });
            match &c.kind {
                CatchKind::Tags { tags, bind } => {
                    self.used.predicate = true;
                    handler.push_text(if first {
                        format!("\n{inner}if (")
                    } else {
                        " else if (".to_string()
                    });
                    for (j, var) in tags.iter().enumerate() {
                        if j > 0 {
                            handler.push_text(" || ");
                        }
                        self.used.tag = true;
                        let name = self.t(var.name).to_string();
                        handler.push_text("$Predicate.isTagged($e, ");
                        handler.push_text(format!("\"{name}\" "));
                        handler.push_atom("satisfies $Tag<typeof $e>", var.name);
                        handler.push_text(")");
                    }
                    handler.push_text(") {");
                    // The binding covers every tag of the arm.
                    if let Some(b) = bind {
                        handler.push_text(format!("\n{inner}  const "));
                        handler.push(Code::src(b.span()));
                        handler.push_text(" = $e;");
                    }
                }
                CatchKind::All(name) => {
                    has_all = true;
                    handler.push_text(if first {
                        format!("\n{inner}{{")
                    } else {
                        " else {".to_string()
                    });
                    if let Some(name) = name {
                        handler.push_text(format!("\n{inner}  const "));
                        handler.push_src(*name);
                        handler.push_text(" = $e;");
                    }
                }
            }
            handler.push_text(format!("\n{inner}  "));
            handler.push(arm.trimmed(self.src));
            handler.push_text(format!("\n{inner}}}"));
            first = false;
        }
        if !has_all {
            let fail = self.effect("fail");
            if first {
                handler.push_text(format!("\n{inner}return yield* {fail}($e)"));
            } else {
                handler.push_text(format!(
                    " else {{\n{inner}  return yield* {fail}($e)\n{inner}}}"
                ));
            }
        }
        self.indent = saved;
        handler.push_text(format!("{}}})))", self.nl()));
        body.with(handler)
    }

    /// `try` in a plain function: a JavaScript exception handler.
    pub(super) fn js_try(&mut self, t: &TryNode, target: &Target) -> Code {
        let bt = target.clone();
        let mut c = Code::src(t.kw).with_text(" ");
        c.push(self.block(&t.body, bt.clone()));
        for ct in &t.catches {
            match &ct.kind {
                CatchKind::All(name) => {
                    // A panic passes through: it is a defect, not an error to handle. A catch
                    // without a binding gets one to rethrow it.
                    self.used.rethrow = true;
                    c.push_text(" ");
                    c.push_src(ct.kw);
                    c.push_text(" (");
                    let n = match name {
                        Some(name) => {
                            c.push_src(*name);
                            self.t(*name).to_string()
                        }
                        None => {
                            c.push_text("$x");
                            "$x".to_string()
                        }
                    };
                    c.push_text(format!(") {{ $rethrow({n}); "));
                    c.push(self.block(&ct.body, bt.clone()));
                    c.push_text(" }");
                }
                CatchKind::Tags { .. } => {
                    self.err(MISPLACED, "Tagged 'catch' handles typed errors and is only allowed in fn and layer bodies", ct.span);
                }
            }
        }
        if let Some((fkw, fb)) = &t.finally {
            c.push_text(" ");
            c.push_src(*fkw);
            c.push_text(" ");
            c.push(self.block(fb, Target::Discard));
        }
        c
    }
}

pub(super) fn try_escapes(t: &TryNode) -> Escapes {
    let mut esc = escapes_block(&t.body);
    for c in &t.catches {
        esc.merge(escapes_block(&c.body));
    }
    esc
}

/// The constructs whose bodies become generators of their own, for the message of the block
/// rule.
#[derive(Clone, Copy)]
pub(super) enum BlockKind {
    Try,
    Catch,
    Scope,
    Defer,
    Release,
    ForPar,
    EachPar,
}

/// The message for an assignment to `name`, which is declared outside a block of `kind`.
pub(super) fn block_rule_message(name: &str, kind: BlockKind) -> String {
    let what = match kind {
        BlockKind::Try => "this try block",
        BlockKind::Catch => "this catch block",
        BlockKind::Scope => "this scope block",
        BlockKind::Defer => "this defer block",
        BlockKind::Release => "this release block",
        BlockKind::ForPar => "this for … par body",
        BlockKind::EachPar => "this each … par body",
    };
    let how = match kind {
        BlockKind::Try | BlockKind::Catch => format!(
            "give the try a value and assign that ({name} = try {{ … }} catch … {{ … }}), or keep {name} in a Ref"
        ),
        BlockKind::Scope => format!(
            "give the scope a value and assign that ({name} = scope {{ … }}), or keep {name} in a Ref"
        ),
        BlockKind::Defer | BlockKind::Release => {
            format!("it runs when the scope closes, so keep {name} in a Ref")
        }
        BlockKind::ForPar | BlockKind::EachPar => format!(
            "the bodies run concurrently, so collect values with each … par, or keep {name} in a Ref"
        ),
    };
    format!("'{name}' is declared outside {what} and cannot be assigned in it; {how}")
}

/// The assignments in a block to variables declared outside it, found by lexical scope. A
/// function written in the block is not followed, nor is a nested block, which is checked on its
/// own.
pub(super) struct OuterAssignments<'s> {
    src: &'s str,
    scopes: Vec<HashSet<&'s str>>,
    found: Vec<Span>,
}

impl<'s> OuterAssignments<'s> {
    /// The spans of the assigned names in `stmts`, a block whose own declarations include
    /// `declared`.
    pub(super) fn of(src: &'s str, stmts: &[Stmt], declared: &[Span]) -> Vec<Span> {
        let mut a = OuterAssignments {
            src,
            scopes: Vec::new(),
            found: Vec::new(),
        };
        a.block(stmts, declared);
        a.found
    }

    fn text(&self, s: Span) -> &'s str {
        s.text(self.src)
    }

    /// Walks `stmts` in a scope of their own, which has their declarations and `extra`.
    fn block(&mut self, stmts: &[Stmt], extra: &[Span]) {
        let mut names: HashSet<&'s str> = extra.iter().map(|s| self.text(*s)).collect();
        for s in stmts {
            self.hoist(s, &mut names);
        }
        self.scopes.push(names);
        for s in stmts {
            self.stmt(s);
        }
        self.scopes.pop();
    }

    /// The names a statement declares in the scope that holds it.
    fn hoist(&self, s: &Stmt, names: &mut HashSet<&'s str>) {
        let mut spans = Vec::new();
        match &s.kind {
            StmtKind::Var { decls, .. } => {
                for d in decls {
                    d.pattern.bindings(&mut spans);
                }
            }
            StmtKind::Fn(FnDef { name: Some(n), .. })
            | StmtKind::Function(Func { name: Some(n), .. }) => spans.push(*n),
            StmtKind::Export { decl, .. } => self.hoist(decl, names),
            _ => {}
        }
        names.extend(spans.into_iter().map(|s| self.text(s)));
    }

    pub(super) fn pattern_spans(p: &Pattern) -> Vec<Span> {
        let mut spans = Vec::new();
        p.bindings(&mut spans);
        spans
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Expr(e) | StmtKind::Throw { arg: e, .. } => self.expr(e),
            StmtKind::Return { arg: Some(e), .. } => self.expr(e),
            // A `release` body is a block of its own.
            StmtKind::Var { decls, .. } => {
                for d in decls {
                    if let Some(i) = &d.init {
                        self.expr(i);
                    }
                }
            }
            StmtKind::If(n) => self.if_node(n),
            StmtKind::ForOf(f) => self.for_of(f),
            StmtKind::ForC {
                init,
                test,
                update,
                body,
                ..
            } => {
                let mut names = HashSet::new();
                if let Some(i) = init {
                    self.hoist(i, &mut names);
                }
                self.scopes.push(names);
                if let Some(i) = init {
                    self.stmt(i);
                }
                for e in test.iter().chain(update) {
                    self.expr(e);
                }
                self.block(&body.stmts, &[]);
                self.scopes.pop();
            }
            StmtKind::While { cond, body, .. } | StmtKind::DoWhile { cond, body, .. } => {
                self.expr(cond);
                self.block(&body.stmts, &[]);
            }
            StmtKind::Match(m) => self.match_node(m),
            StmtKind::Block(b) => self.block(&b.stmts, &[]),
            StmtKind::Export { decl, .. } => self.stmt(decl),
            // `try`, `scope` and `defer` are blocks of their own; functions are not followed.
            _ => {}
        }
    }

    fn if_node(&mut self, n: &IfNode) {
        self.expr(&n.cond);
        self.block(&n.then.stmts, &[]);
        match &n.els {
            Some((_, Else::Block(b))) => self.block(&b.stmts, &[]),
            Some((_, Else::If(i))) => self.if_node(i),
            None => {}
        }
    }

    fn for_of(&mut self, f: &ForOf) {
        self.expr(&f.iter);
        if f.par.is_none() {
            self.block(&f.body.stmts, &Self::pattern_spans(&f.pattern));
        }
    }

    fn match_node(&mut self, m: &MatchNode) {
        self.expr(&m.scrutinee);
        for a in &m.arms {
            let mut bound = Vec::new();
            for p in &a.pats {
                if let Pat::Variant { bind: Some(b), .. } = p {
                    bound.extend(Self::pattern_spans(b));
                }
            }
            match &a.body {
                ArmBody::Expr(e) => {
                    self.scopes
                        .push(bound.iter().map(|s| self.text(*s)).collect());
                    self.expr(e);
                    self.scopes.pop();
                }
                body => self.block(body.stmts().unwrap_or_default(), &bound),
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        let src = self.src;
        let mut targets = Vec::new();
        let mut nested = Vec::new();
        walk_expr(e, &mut |x| match &x.kind {
            ExprKind::Assign { left, .. } => assign_targets(left, &mut targets),
            ExprKind::Unary { op, arg } | ExprKind::Postfix { arg, op }
                if matches!(arg.kind, ExprKind::Ident) && matches!(op.text(src), "++" | "--") =>
            {
                targets.push(arg.span)
            }
            ExprKind::Match(_) | ExprKind::Each(_) => nested.push(x),
            _ => {}
        });
        for t in targets {
            let name = self.text(t);
            if !name.starts_with('$') && !self.scopes.iter().any(|s| s.contains(name)) {
                self.found.push(t);
            }
        }
        for x in nested {
            match &x.kind {
                ExprKind::Match(m) => self.match_node(m),
                ExprKind::Each(f) => self.for_of(f),
                _ => {}
            }
        }
    }
}

/// The names that an assignment to `left` assigns: a name, or the names of a destructuring
/// pattern. Properties and elements of objects are not names.
pub(super) fn assign_targets(left: &Expr, out: &mut Vec<Span>) {
    match &left.kind {
        ExprKind::Ident => out.push(left.span),
        ExprKind::Paren(x) => assign_targets(x, out),
        // A default value in a pattern: `[a = 1] = xs`.
        ExprKind::Assign { left, .. } => assign_targets(left, out),
        ExprKind::Array(els) => {
            for el in els {
                if let Elem::Expr(x) | Elem::Spread(_, x) = el {
                    assign_targets(x, out);
                }
            }
        }
        ExprKind::Object(props) => {
            for p in props {
                match p {
                    Prop::Shorthand(s) => out.push(*s),
                    Prop::KeyValue { value, .. } | Prop::Spread(_, value) => {
                        assign_targets(value, out)
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}
