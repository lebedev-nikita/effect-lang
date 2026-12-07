//! `service` and `layer`.

use super::*;

impl<'a> Lowerer<'a> {
    pub(super) fn effect_type(&self, sig: &Signature) -> String {
        let a = sig.result.map(|s| self.t(s)).unwrap_or("void");
        let e = sig.throws.map(|s| self.t(s)).unwrap_or("never");
        let r = sig.uses.map(|s| self.t(s)).unwrap_or("never");
        format!("$Effect.Effect<{a}, {e}, {r}>")
    }

    pub(super) fn service(&mut self, d: &ServiceDecl, export: bool) -> Code {
        let name = self.t(d.name).to_string();
        let ex = Self::export_kw(export);
        self.used.context = true;
        self.used.effect = true;
        let key = crate::code::json_string(&self.key(&name));
        let nl = self.nl();
        let mut c = Code::new();
        c.push_atom(format!("{ex}class"), d.kw);
        c.push_text(" ");
        c.push_src(d.name);
        c.push_text(format!(" extends $Context.Service<{name}, {{"));
        for m in &d.methods {
            let mname = self.t(m.name);
            if SERVICE_MEMBERS.contains(&mname) {
                self.err(RESERVED, format!("'{mname}' is a built-in member of every service; choose another method name"), m.name);
            }
            c.push_text(format!("{nl}  "));
            c.push_src(m.name);
            c.push(Code::src(m.params.span));
            c.push_text(format!(": {}", self.effect_type(&m.sig)));
        }
        c.push_text(format!("{nl}}}>()({key}) {{"));
        for m in &d.methods {
            let mname = self.t(m.name);
            let mut args = Vec::new();
            for p in &m.params.list {
                match p.pattern {
                    Pattern::Ident(s) => args.push(format!(
                        "{}{}",
                        if p.rest.is_some() { "..." } else { "" },
                        self.t(s)
                    )),
                    _ => self.err(
                        MISPLACED,
                        "Parameters of a service method must be plain names",
                        p.span,
                    ),
                }
            }
            c.push_text(format!(
                "{nl}  static {mname} = {} => {name}.use(($s) => $s.{mname}({}))",
                self.t(m.params.span),
                args.join(", ")
            ));
        }
        c.push_text(format!("{nl}}}"));
        c
    }

    /// What the module binds to `name` outside its layers: an import or a declaration.
    fn module_value(&self, name: &str) -> Option<&'static str> {
        if self.imports.contains_key(name) {
            Some("an import")
        } else if self.declared.contains(name) || self.aliases_with_schema.contains(name) {
            Some("a declaration of the module")
        } else {
            None
        }
    }

    pub(super) fn layer(&mut self, d: &LayerDecl, export: bool) -> Code {
        let ex = Self::export_kw(export);
        let service = self.t(d.service).to_string();
        let layer_effect = {
            self.used.layer = true;
            "$Layer.effect".to_string()
        };
        let gen_c = self.effect("gen");
        // Methods are variables of the layer body, so a method would hide a parameter or a local
        // of the same name from every other method.
        let mut names: Vec<(Span, &str)> = Vec::new();
        let mut spans = Vec::new();
        for p in d.params.iter().flat_map(|p| &p.list) {
            p.pattern.bindings(&mut spans);
        }
        names.extend(spans.drain(..).map(|s| (s, "a parameter of the layer")));
        for s in &d.body.stmts {
            match &s.kind {
                StmtKind::Var { decls, .. } => {
                    for v in decls {
                        v.pattern.bindings(&mut spans);
                    }
                }
                StmtKind::Function(f) => spans.extend(f.name),
                _ => {}
            }
        }
        names.extend(spans.drain(..).map(|s| (s, "a variable of the layer body")));
        // It also hides an import or a declaration of the module from the layer body, which matters
        // where the body refers to the name: a method `lstat` that calls the imported `lstat`
        // would call itself.
        let mut used = Vec::new();
        references(&d.body.stmts, &mut used);
        for s in &d.body.stmts {
            let StmtKind::Fn(FnDef { name: Some(n), .. }) = &s.kind else {
                continue;
            };
            let name = self.t(*n);
            let msg = if let Some((_, what)) = names.iter().find(|(s, _)| self.t(*s) == name) {
                format!("The method '{name}' has the name of {what}; rename one of them")
            } else if used.iter().any(|u| self.t(*u) == name)
                && let Some(what) = self.module_value(name)
            {
                format!(
                    "The method '{name}' has the name of {what}, so '{name}' in the layer body \
                     is the method; rename one of them"
                )
            } else {
                continue;
            };
            self.err(MISPLACED, msg, *n);
        }
        // A named `fn` in a layer body is a method of the service. For a service of this file,
        // one that the service does not declare is most likely meant as a helper. For an imported
        // service, TypeScript reports it at the `fn`.
        if let Some(declared) = self.services.get(&service).cloned() {
            for s in &d.body.stmts {
                if let StmtKind::Fn(f) = &s.kind
                    && let Some(n) = f.name
                    && !declared.iter().any(|m| m == self.t(n))
                {
                    let msg = format!(
                        "'{name}' is not a method of the service {service}; a helper in a layer is \
                         written as const {name} = fn (…) {{ … }}",
                        name = self.t(n)
                    );
                    self.err(MISPLACED, msg, n);
                }
            }
        }
        let mut methods = Vec::new();
        let body = self.with_frame(Frame::new(FrameKind::Layer), |l| {
            let mut out = Code::new();
            let mut cur = d.body.span.start + 1;
            for s in &d.body.stmts {
                out.push_src(Span::new(cur, s.span.start));
                let ind = l.indent_at(s.span.start);
                let saved = std::mem::replace(&mut l.indent, ind);
                l.pre.push(Vec::new());
                let code = match &s.kind {
                    StmtKind::Fn(f) if f.name.is_some() => {
                        let mname = l.t(f.name.unwrap());
                        methods.push(mname.to_string());
                        let value = l.fn_value(f, Some(&service));
                        // A method the service does not declare is reported at its `fn`.
                        let mut c = Code::text("const ");
                        c.push_src(f.name.unwrap());
                        c.push_text(": ");
                        c.push_atom(format!("{service}[\"Service\"][\"{mname}\"]"), f.kw);
                        c.push_text(" = ");
                        c.push(value);
                        c
                    }
                    _ => l.stmt(s),
                };
                for p in l.pre.pop().unwrap_or_default() {
                    out.push(p);
                    out.push_text(l.nl());
                }
                out.push(code);
                l.indent = saved;
                cur = s.span.end;
            }
            out.push_src(Span::new(cur, d.body.span.end - 1));
            out
        });
        let nl = self.nl();
        let mut c = Code::new();
        c.push_atom(format!("{ex}const"), d.kw);
        c.push_text(" ");
        c.push_src(d.name);
        c.push_text(" = ");
        if let Some(p) = &d.params {
            let params = self.with_frame(Frame::new(FrameKind::Plain), |l| l.params(p));
            c.push(params);
            c.push_text(" => ");
        }
        c.push_text(format!("{layer_effect}("));
        c.push_src(d.service);
        c.push_text(format!(", {gen_c}(function*() {{"));
        c.push(body);
        // A missing method is reported at the closing brace of the layer.
        let close = Span::new(d.body.span.end - 1, d.body.span.end);
        c.push_text(format!("{nl}  return "));
        c.push_atom(format!("{service}.of({{ {} }})", methods.join(", ")), close);
        c.push_text(format!("{nl}}}))"));
        c
    }
}
