//! Arrows, plain functions and `fn`, with its signature.

use super::*;

impl<'a> Lowerer<'a> {
    pub(super) fn arrow(&mut self, f: &Func) -> Code {
        let params = self.with_frame(Frame::new(FrameKind::Plain), |l| l.params(&f.params));
        let head_end = match &f.body {
            Body::Expr(b) => b.span.start,
            Body::Block(b) => b.span.start,
        };
        let mut c = self.splice(
            Span::new(f.span.start, head_end),
            vec![(f.params.span, params)],
        );
        match &f.body {
            Body::Block(b) => c.push(self.function_body(b)),
            Body::Expr(b) => {
                let (body, pre) = self.with_frame(Frame::new(FrameKind::Plain), |l| {
                    l.pre.push(Vec::new());
                    let v = l.top_expr(b);
                    (v, l.pre.pop().unwrap_or_default())
                });
                if pre.is_empty() {
                    c.push(body);
                } else {
                    c.push_text("{ ");
                    for p in pre {
                        c.push(p);
                        c.push_text("; ");
                    }
                    // Returning a temporary stands for the start of the body, so that a value
                    // that does not match the result type is reported there.
                    match body.synthetic_text() {
                        Some(t) => c.push_atom(
                            format!("return {t}"),
                            Span::new(b.span.start, b.span.start),
                        ),
                        None => {
                            c.push_text("return ");
                            c.push(body);
                        }
                    }
                    c.push_text(" }");
                }
            }
        }
        c
    }

    pub(super) fn func(&mut self, f: &Func, span: Span) -> Code {
        let params = self.with_frame(Frame::new(FrameKind::Plain), |l| l.params(&f.params));
        let Body::Block(b) = &f.body else {
            return Code::src(span);
        };
        let body = self.function_body(b);
        self.splice(span, vec![(f.params.span, params), (b.span, body)])
    }

    pub(super) fn function_body(&mut self, b: &Block) -> Code {
        let saved = (self.in_await, self.in_marker);
        (self.in_await, self.in_marker) = (false, false);
        let c = self.with_frame(Frame::new(FrameKind::Plain), |l| l.block(b, Target::Tail));
        (self.in_await, self.in_marker) = saved;
        c
    }

    pub(super) fn fn_decl(&mut self, f: &FnDef, _export: bool) -> Code {
        let name = f.name.expect("named fn");
        let value = self.fn_value(f, None);
        // `fn` stands for the call of `Effect.fn`, so that an error about the whole function, such
        // as a recursive one without a full signature, lands on it.
        let mut c = Code::text("const ");
        c.push_src(name);
        c.push_text(" = ");
        c.push(value);
        c
    }

    /// An `fn` as an expression. `method` names the service for a layer method.
    pub(super) fn fn_value(&mut self, f: &FnDef, method: Option<&str>) -> Code {
        let sig = &f.sig;
        let full = sig.result.is_some() && sig.throws.is_some() && sig.uses.is_some();
        let partial = !full && (sig.result.is_some() || sig.throws.is_some() || sig.uses.is_some());
        if let Some(tp) = f.type_params
            && partial
        {
            // The checks of a partial signature stand outside the function, where its type
            // parameters do not exist.
            self.err(
                MISPLACED,
                "A generic fn declares all of its signature (: A throws E uses R) or none of it",
                tp,
            );
        }
        let result_ty = sig.result.map(|r| self.t(r).trim().to_string());
        let frame = Frame {
            result_ty: if full { None } else { result_ty.clone() },
            ..Frame::new(FrameKind::Fn)
        };
        let params = self.with_frame(Frame::new(FrameKind::Plain), |l| l.params(&f.params));
        let saved_await = std::mem::replace(&mut self.in_await, false);
        let saved_marker = std::mem::replace(&mut self.in_marker, false);
        let body = self.with_frame(frame, |l| {
            let b = &f.body;
            let close = Span::new(b.span.end - 1, b.span.end);
            let mut c = Code::src(Span::new(b.span.start, b.span.start + 1));
            l.fn_body = Some((b.span.start + 1, close.start));
            c.push(l.stmt_list(&b.stmts, b.span.start + 1, close.start, Target::Tail));
            if !has_defer(&b.stmts)
                && let Some(r) = l.closing_return(&b.stmts, close)
            {
                c.push(r);
            }
            c.push(Code::src(close));
            c
        });
        self.in_await = saved_await;
        self.in_marker = saved_marker;

        let mut c = Code::new();
        let label = match (method, f.name) {
            (Some(service), Some(n)) => Some(format!("{service}.{}", self.t(n))),
            (None, Some(n)) => Some(self.t(n).to_string()),
            _ => None,
        };
        let head = match &label {
            Some(l) => format!(
                "{}({})(function*",
                self.effect("fn"),
                crate::code::json_string(l)
            ),
            None => format!("{}(function*", self.effect("fnUntraced")),
        };
        c.push_atom(head, f.kw);
        if let Some(tp) = f.type_params {
            c.push_src(tp);
        }
        c.push(params);
        if full {
            self.used.effect = true;
            c.push_text(": $Effect.fn.Return<");
            c.push_src(sig.result.unwrap());
            c.push_text(", ");
            c.push_src(sig.throws.unwrap());
            c.push_text(", ");
            c.push_src(sig.uses.unwrap());
            c.push_text(">");
        }
        c.push_text(" ");
        c.push(body);
        if let Some((_, args, parens)) = &f.pipe {
            let exprs: Vec<&Expr> = args.iter().map(|a| &a.expr).collect();
            let codes = self.with_frame(Frame::new(FrameKind::Plain), |l| l.exprs_in_order(&exprs));
            let inner = self.splice(
                Span::new(parens.start + 1, parens.end - 1),
                exprs.iter().map(|x| x.span).zip(codes).collect(),
            );
            // `Effect.fn` infers the parameters from this function too. Written one by one, they
            // would all be required; a rest parameter takes the generator's parameters as a tuple,
            // with optional ones, defaults and rest parameters as they are.
            let names = self.param_names(&f.params);
            let rest = if names.is_empty() {
                String::new()
            } else {
                format!(", ...[{names}]")
            };
            c.push_text(format!(", ($effect{rest}) => $effect.pipe("));
            c.push(inner);
            c.push_text(")");
        }
        c.push_text(")");
        // Each written part of the signature is checked against the body. The result type is also
        // checked at every `return`; this check catches a body that can end without one.
        if !full && let (Some(r), Some(a)) = (sig.result, &result_ty) {
            self.used.effect = true;
            let mut check = Code::new();
            check.push_atom(
                format!(" satisfies (...args: never) => $Effect.Effect<{a}, unknown, unknown>"),
                r,
            );
            c.push(check);
        }
        if !full && (sig.throws.is_some() || sig.uses.is_some()) {
            let e = sig
                .throws
                .map(|s| self.t(s).to_string())
                .unwrap_or_else(|| "unknown".into());
            let r = sig
                .uses
                .map(|s| self.t(s).to_string())
                .unwrap_or_else(|| "unknown".into());
            self.used.effect = true;
            let mut check = Code::new();
            let anchor = sig.throws.or(sig.uses).unwrap();
            check.push_atom(
                format!(" satisfies (...args: never) => $Effect.Effect<unknown, {e}, {r}>"),
                anchor,
            );
            c.push(check);
        }
        c
    }
}
