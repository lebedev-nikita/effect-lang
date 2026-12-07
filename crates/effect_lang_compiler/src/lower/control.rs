//! `if`, loops, `each`, `for … par` and `match`.

use super::*;

impl<'a> Lowerer<'a> {
    pub(super) fn if_stmt(&mut self, n: &IfNode, target: &Target) -> Code {
        let mut c = Code::text("if (");
        c.push(self.expr(&n.cond));
        c.push_text(") ");
        let branch_target = if *target == Target::Tail {
            Target::Tail
        } else {
            Target::Discard
        };
        c.push(self.block(&n.then, branch_target.clone()));
        if let Some((else_kw, els)) = &n.els {
            c.push_text(" ");
            c.push(Code::src(*else_kw));
            c.push_text(" ");
            match els {
                Else::Block(b) => c.push(self.block(b, branch_target)),
                Else::If(inner) => {
                    // Conditions of `else if` may need statements of their own.
                    self.pre.push(Vec::new());
                    let code = self.if_stmt(inner, &branch_target);
                    let pre = self.pre.pop().unwrap_or_default();
                    if pre.is_empty() {
                        c.push(code);
                    } else {
                        let nl = format!("\n{}", self.deeper());
                        c.push_text("{");
                        for p in pre {
                            c.push_text(nl.clone());
                            c.push(p);
                        }
                        c.push_text(nl);
                        c.push(code);
                        c.push_text(self.nl());
                        c.push_text("}");
                    }
                }
            }
        }
        c
    }

    /// `test ? then : els`. A branch that needs statements turns the whole operator into an `if`.
    pub(super) fn cond_expr(&mut self, e: &Expr, test: &Expr, then: &Expr, els: &Expr) -> Code {
        let t = self.expr(test);
        self.pre.push(Vec::new());
        let a = self.expr(then);
        let a_pre = self.pre.pop().unwrap_or_default();
        self.pre.push(Vec::new());
        let b = self.expr(els);
        let b_pre = self.pre.pop().unwrap_or_default();
        if a_pre.is_empty() && b_pre.is_empty() {
            return self.splice(e.span, vec![(test.span, t), (then.span, a), (els.span, b)]);
        }
        let v = self.temp();
        self.push_pre(Code::text(format!("let {v}")));
        let inner = self.deeper();
        let mut c = Code::text("if (").with(t).with_text(") {");
        let (a, b) = (temp_value(then, a), temp_value(els, b));
        for (pre, value, close) in [(a_pre, a, "} else {"), (b_pre, b, "}")] {
            for p in pre {
                c.push_text(format!("\n{inner}"));
                c.push(p);
            }
            c.push_text(format!("\n{inner}{v} = "));
            c.push(value);
            c.push_text(self.nl());
            c.push_text(close);
        }
        self.push_pre(c);
        Code::text(v)
    }

    pub(super) fn while_stmt(&mut self, kw: Span, cond: &Expr, body: &Block) -> Code {
        self.pre.push(Vec::new());
        let c = self.expr(cond);
        let pre = self.pre.pop().unwrap_or_default();
        self.frame_mut().loops += 1;
        let b = self.block(body, Target::Discard);
        self.frame_mut().loops -= 1;
        if pre.is_empty() {
            return Code::src(kw)
                .with_text(" (")
                .with(c)
                .with_text(") ")
                .with(b);
        }
        // The condition needs statements: evaluate them at the top of every iteration.
        let inner = self.deeper();
        let mut out = Code::text("while (true) {");
        for p in pre {
            out.push_text(format!("\n{inner}"));
            out.push(p);
        }
        out.push_text(format!("\n{inner}if (!("));
        out.push(c);
        out.push_text(format!(")) break\n{inner}"));
        out.push(b);
        out.push_text(self.nl());
        out.push_text("}");
        out
    }

    /// `do … while` whose condition needs statements. They run after the body, so the loop
    /// becomes `while (true)` with the body in a labeled block that `continue` leaves.
    pub(super) fn do_while_with_statements(
        &mut self,
        kw: Span,
        body: &Block,
        pre: Vec<Code>,
        cond: Code,
    ) -> Code {
        let label = self.temp();
        self.frame_mut().loops += 1;
        let depth = self.frame().loops;
        self.frame_mut()
            .continue_labels
            .push((depth, label.clone(), false));
        let b = self.block(body, Target::Discard);
        let used = self
            .frame_mut()
            .continue_labels
            .pop()
            .is_some_and(|(_, _, used)| used);
        self.frame_mut().loops -= 1;
        let inner = self.deeper();
        let mut out = Code::new();
        out.push_atom("while (true)", kw);
        out.push_text(format!(" {{\n{inner}"));
        if used {
            out.push_text(format!("{label}: "));
        }
        out.push(b);
        for p in pre {
            out.push_text(format!("\n{inner}"));
            out.push(p);
        }
        out.push_text(format!("\n{inner}if (!("));
        out.push(cond);
        out.push_text(")) break");
        out.push_text(self.nl());
        out.push_text("}");
        out
    }

    pub(super) fn for_c(
        &mut self,
        kw: Span,
        head: Span,
        init: Option<&Stmt>,
        test: Option<&Expr>,
        update: &[Expr],
        body: &Block,
    ) -> Code {
        let init_code = init.map(|s| self.stmt(s));
        let before = self.pre_len();
        let test_code = test.map(|e| self.expr(e));
        let update_code: Vec<Code> = update.iter().map(|e| self.expr(e)).collect();
        if self.pre_len() > before {
            self.err(
                MISPLACED,
                "The header of a counting 'for' cannot contain constructs that need statements",
                head,
            );
        }
        self.frame_mut().loops += 1;
        let b = self.block(body, Target::Discard);
        self.frame_mut().loops -= 1;
        let mut c = Code::src(kw).with_text(" (");
        if let Some(i) = init_code {
            c.push(i);
        }
        c.push_text("; ");
        if let Some(t) = test_code {
            c.push(t);
        }
        c.push_text("; ");
        for (i, u) in update_code.into_iter().enumerate() {
            if i > 0 {
                c.push_text(", ");
            }
            c.push(u);
        }
        c.push_text(") ");
        c.push(b);
        c
    }

    pub(super) fn for_of_stmt(&mut self, f: &ForOf) -> Code {
        if let Some((pkw, limit)) = &f.par {
            if !self.require_gen("'for … par'", *pkw) {
                return Code::new();
            }
            self.check_block(
                BlockKind::ForPar,
                &f.body.stmts,
                &OuterAssignments::pattern_spans(&f.pattern),
            );
            let iter = self.expr(&f.iter);
            let lim = self.expr(limit);
            let body = self.with_frame(Frame::new(FrameKind::ParBody { collecting: false }), |l| {
                l.block(&f.body, Target::Discard)
            });
            let for_each = self.effect("forEach");
            let gen_c = self.effect("gen");
            let mut c = Code::new();
            c.push_atom(format!("yield* {for_each}("), f.kw);
            c.push(iter);
            c.push_text(", (");
            c.push(Code::src(f.pattern.span()));
            c.push_text(format!(") => {gen_c}(function*() "));
            c.push(body);
            c.push_text("), { concurrency: ");
            c.push(lim);
            c.push_text(", discard: true })");
            return c;
        }
        let iter = self.expr(&f.iter);
        let mut parts = vec![(f.iter.span, iter)];
        parts.extend(self.pattern_defaults(&f.pattern));
        parts.sort_by_key(|p| p.0.start);
        let head = self.splice(f.head, parts);
        self.frame_mut().loops += 1;
        let b = self.block(&f.body, Target::Discard);
        self.frame_mut().loops -= 1;
        head.with_text(" ").with(b)
    }

    /// `each`: a list with one element per iteration that reaches the end of the body.
    pub(super) fn each_expr(&mut self, f: &ForOf) -> Code {
        let iter = self.expr(&f.iter);
        if let Some((pkw, limit)) = &f.par {
            if !self.require_gen("'each … par'", *pkw) {
                return Code::text("[]");
            }
            self.check_block(
                BlockKind::EachPar,
                &f.body.stmts,
                &OuterAssignments::pattern_spans(&f.pattern),
            );
            let lim = self.expr(limit);
            // `continue` returns a marker that is filtered out afterwards, keeping input order.
            let skips = escapes_stmts(&f.body.stmts, 0, false).cont;
            let body = self.with_frame(Frame::new(FrameKind::ParBody { collecting: true }), |l| {
                l.block(&f.body, Target::Return)
            });
            let for_each = self.effect("forEach");
            let gen_c = self.effect("gen");
            let mut c = Code::text(if skips { "$some(" } else { "(" });
            c.push_atom(format!("yield* {for_each}("), f.kw);
            c.push(iter);
            c.push_text(", (");
            c.push(Code::src(f.pattern.span()));
            c.push_text(format!(") => {gen_c}(function*() "));
            c.push(body);
            c.push_text("), { concurrency: ");
            c.push(lim);
            c.push_text(" }))");
            if skips {
                self.used.none = true;
            }
            return c;
        }
        let t = self.temp();
        self.push_pre(Code::text(format!("const {t} = []")));
        let mut parts = vec![(f.iter.span, iter)];
        parts.extend(self.pattern_defaults(&f.pattern));
        parts.sort_by_key(|p| p.0.start);
        let head = self.splice(Span::new(f.decl_kw.start, f.head.end), parts);
        self.frame_mut().loops += 1;
        let body = self.block(&f.body, Target::Push(t.clone()));
        self.frame_mut().loops -= 1;
        let mut c = Code::new();
        c.push_atom("for", f.kw);
        c.push_text(" (");
        c.push(head);
        c.push_text(" ");
        c.push(body);
        self.push_pre(c);
        Code::text(t)
    }

    pub(super) fn match_stmt(&mut self, m: &MatchNode, target: &Target) -> Code {
        let scrutinee = self.expr(&m.scrutinee);
        // A binding with the subject's own name, as in `.Neg({ e }) => …` on `match (e)`, would
        // read the subject in its own initializer, so such a subject goes through a temporary.
        let name = self.t(m.scrutinee.span);
        let rebound = m.arms.iter().flat_map(|a| &a.pats).any(|p| {
            let mut spans = Vec::new();
            if let Pat::Variant { bind: Some(b), .. } = p {
                b.bindings(&mut spans);
            }
            spans.iter().any(|s| self.t(*s) == name)
        });
        let subject = if matches!(m.scrutinee.kind, ExprKind::Ident) && !rebound {
            scrutinee
        } else {
            let t = self.temp();
            self.push_pre(Code::text(format!("const {t} = ")).with(scrutinee));
            Code::text(t)
        };
        let subject_text = subject.render_text(self.src);
        // The first test uses the subject as written, so that an error about the subject itself,
        // such as testing an `unknown` value, lands on it.
        let mut subject_code = Some(subject);
        let arm_target = target.clone();
        let mut c = Code::new();
        let mut has_wild = false;
        let mut seen: Vec<String> = Vec::new();
        for (i, arm) in m.arms.iter().enumerate() {
            for p in &arm.pats {
                let key = match p {
                    Pat::Lit(s) => self.t(*s).to_string(),
                    Pat::Variant { var, .. } => format!(".{}", self.t(var.name)),
                    Pat::Wild(_) => continue,
                };
                if seen.contains(&key) {
                    self.err(
                        MISPLACED,
                        format!("'{key}' is already matched by an earlier arm"),
                        p.span(),
                    );
                }
                seen.push(key);
            }
            if has_wild {
                self.err(
                    MISPLACED,
                    "This arm is unreachable: '_' already matches everything",
                    arm.span,
                );
                break;
            }
            let wild = arm.pats.iter().any(|p| matches!(p, Pat::Wild(_)));
            if i > 0 {
                c.push_text(" else ");
            }
            if wild {
                has_wild = true;
                if m.arms.len() > 1 && arm.pats.len() > 1 {
                    self.err(
                        MISPLACED,
                        "'_' cannot be combined with other patterns",
                        arm.span,
                    );
                }
                c.push_text("{");
            } else {
                let tests: Vec<Code> = arm
                    .pats
                    .iter()
                    .map(|p| {
                        let subject = subject_code
                            .take()
                            .unwrap_or_else(|| Code::text(subject_text.clone()));
                        self.pat_test(p, subject)
                    })
                    .collect();
                c.push_text("if (");
                for (j, t) in tests.into_iter().enumerate() {
                    if j > 0 {
                        c.push_text(" || ");
                    }
                    c.push(t);
                }
                c.push_text(") {");
            }
            let inner = self.deeper();
            let saved = std::mem::replace(&mut self.indent, inner.clone());
            // Only the last of several patterns binds, for all of them.
            if let Some(Pat::Variant { bind: Some(b), .. }) = arm.pats.last() {
                c.push_text(format!("\n{inner}const "));
                c.push(Code::src(b.span()));
                c.push_text(format!(" = {subject_text}"));
            }
            c.push_text(format!("\n{inner}"));
            self.pre.push(Vec::new());
            let body = match &arm.body {
                ArmBody::Expr(e) if is_value(&arm_target) => {
                    let v = self.top_expr(e);
                    let v = if matches!(arm_target, Target::Assign(_)) {
                        temp_value(e, v)
                    } else {
                        v
                    };
                    self.apply_target(v, &arm_target)
                }
                ArmBody::Expr(e) => {
                    if self.is_pure(e) {
                        self.err(UNUSED, "This arm has no effect", e.span);
                    }
                    let v = self.top_expr(e);
                    guard_start(v, self.src)
                }
                ArmBody::Block(b) => self.stmt_list(
                    &b.stmts,
                    b.span.start + 1,
                    b.span.end - 1,
                    arm_target.clone(),
                ),
                ArmBody::Jump(j) => self.stmt_list(
                    std::slice::from_ref(j.as_ref()),
                    j.span.start,
                    j.span.end,
                    arm_target.clone(),
                ),
            };
            for p in self.pre.pop().unwrap_or_default() {
                c.push(p);
                c.push_text(format!("\n{inner}"));
            }
            c.push(body);
            self.indent = saved;
            c.push_text(self.nl());
            c.push_text("}");
        }
        if !has_wild {
            self.used.function = true;
            let inner = self.deeper();
            if m.arms.is_empty() {
                c.push_text("{");
            } else {
                c.push_text(" else {");
            }
            // A missing case is reported at `match`.
            c.push_text(format!("\n{inner}throw "));
            c.push_atom(format!("$Function.absurd({subject_text})"), m.kw);
            c.push_text(self.nl());
            c.push_text("}");
        }
        c
    }

    /// The test of one pattern. The pattern comes first, so that a comparison that can never be
    /// true, such as a misspelled tag, is reported at the pattern.
    pub(super) fn pat_test(&mut self, p: &Pat, subject: Code) -> Code {
        match p {
            Pat::Lit(s) => Code::src(*s).with_text(" === ").with(subject),
            Pat::Variant { var, .. } => {
                let name = self.t(var.name).to_string();
                let mut c = Code::new();
                c.push_atom(format!("\"{name}\""), var.name);
                c.push_text(" === ");
                c.push(subject);
                c.push_text(".");
                c.push_atom("_tag", var.dot);
                c
            }
            Pat::Wild(_) => Code::text("true"),
        }
    }

    pub(super) fn match_expr(&mut self, m: &MatchNode) -> Code {
        let t = self.temp();
        self.push_pre(Code::text(format!("let {t}")));
        let code = self.match_stmt(m, &Target::Assign(t.clone()));
        self.push_pre(code);
        Code::text(t)
    }
}
