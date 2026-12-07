//! The analysis of a whole module before lowering, and the definitions the generated module starts
//! with.

use super::*;

impl<'a> Lowerer<'a> {
    pub(super) fn analyze(&mut self, module: &Module) {
        let mut decls: Vec<(String, Vec<String>, usize)> = Vec::new();
        let mut aliases: Vec<(String, Vec<String>)> = Vec::new();
        let mut plain: HashSet<String> = HashSet::new();
        for s in &module.stmts {
            let mut bound = Vec::new();
            match &top_decl(s).kind {
                StmtKind::Var { decls, .. } => {
                    for d in decls {
                        d.pattern.bindings(&mut bound);
                    }
                }
                StmtKind::Fn(FnDef { name: Some(n), .. })
                | StmtKind::Function(Func { name: Some(n), .. }) => bound.push(*n),
                StmtKind::Struct(DataDecl { name, .. })
                | StmtKind::Error(DataDecl { name, .. })
                | StmtKind::Enum(EnumDecl { name, .. })
                | StmtKind::Service(ServiceDecl { name, .. })
                | StmtKind::Layer(LayerDecl { name, .. }) => bound.push(*name),
                _ => {}
            }
            let src = self.src;
            self.declared
                .extend(bound.iter().map(|n| n.text(src).to_string()));
            match &top_decl(s).kind {
                StmtKind::Import(i) => {
                    for (b, ty) in &i.bindings {
                        self.imports.insert(self.t(*b).to_string(), *ty);
                    }
                }
                StmtKind::Service(d) => {
                    let methods = d.methods.iter().map(|m| self.t(m.name).into()).collect();
                    self.services.insert(self.t(d.name).into(), methods);
                }
                StmtKind::Struct(d) | StmtKind::Error(d) => {
                    let names = field_names(self.src, &d.fields);
                    decls.push((self.t(d.name).into(), names, decls.len()));
                }
                StmtKind::Enum(e) => {
                    let mut names = Vec::new();
                    for v in &e.variants {
                        names.extend(field_names(self.src, &v.fields));
                    }
                    decls.push((self.t(e.name).into(), names, decls.len()));
                }
                StmtKind::TypeAlias(a) => match &a.field {
                    Some(f) => {
                        let mut spans = Vec::new();
                        f.names(&mut spans);
                        aliases.push((
                            self.t(a.name).into(),
                            spans.iter().map(|s| self.t(*s).to_string()).collect(),
                        ));
                    }
                    None => {
                        plain.insert(self.t(a.name).into());
                    }
                },
                StmtKind::Interface { name } => {
                    plain.insert(self.t(*name).into());
                }
                _ => {}
            }
        }
        // A type alias has a schema when every name in it has one.
        let mut with_schema: HashSet<String> = decls.iter().map(|d| d.0.clone()).collect();
        let value_import =
            |imports: &HashMap<String, bool>, n: &str| imports.get(n) == Some(&false);
        loop {
            let mut changed = false;
            for (name, names) in &aliases {
                if with_schema.contains(name) {
                    continue;
                }
                let ok = names.iter().all(|n| {
                    let root = n.split('.').next().unwrap_or(n);
                    with_schema.contains(n.as_str())
                        || (!plain.contains(n.as_str()) && value_import(&self.imports, root))
                });
                if ok {
                    with_schema.insert(name.clone());
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for (name, names) in &aliases {
            if with_schema.contains(name) {
                self.aliases_with_schema.insert(name.clone());
                decls.push((name.clone(), names.clone(), decls.len()));
            }
        }
        // Order of appearance in the file decides which references are forward.
        let mut order: Vec<String> = Vec::new();
        for s in &module.stmts {
            let name = match &top_decl(s).kind {
                StmtKind::Struct(d) | StmtKind::Error(d) => Some(d.name),
                StmtKind::Enum(e) => Some(e.name),
                StmtKind::TypeAlias(a) if self.aliases_with_schema.contains(self.t(a.name)) => {
                    Some(a.name)
                }
                _ => None,
            };
            if let Some(n) = name {
                order.push(self.t(n).to_string());
            }
        }
        let index_of: HashMap<String, usize> = order
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i))
            .collect();
        let edges: Vec<Vec<usize>> = order
            .iter()
            .map(|n| {
                let d = decls.iter().find(|d| &d.0 == n).unwrap();
                d.1.iter()
                    .filter_map(|r| index_of.get(r).copied())
                    .collect()
            })
            .collect();
        let scc = tarjan(&edges);
        for (i, n) in order.iter().enumerate() {
            let in_cycle = scc.iter().enumerate().any(|(j, c)| j != i && *c == scc[i])
                || edges[i].contains(&i);
            self.data.insert(
                n.clone(),
                DataInfo {
                    index: i,
                    scc: scc[i],
                    in_cycle,
                },
            );
        }
        for s in &module.stmts {
            match &top_decl(s).kind {
                StmtKind::Struct(d) | StmtKind::Error(d) if self.data[self.t(d.name)].in_cycle => {
                    let tag = matches!(top_decl(s).kind, StmtKind::Error(_))
                        .then(|| self.t(d.name).to_string());
                    self.cyclic.insert(
                        self.t(d.name).into(),
                        CyclicDecl::Fields(d.fields.clone(), tag),
                    );
                }
                StmtKind::Enum(e) if self.data[self.t(e.name)].in_cycle => {
                    self.cyclic
                        .insert(self.t(e.name).into(), CyclicDecl::Enum(e.variants.clone()));
                }
                StmtKind::TypeAlias(a)
                    if self.data.get(self.t(a.name)).is_some_and(|d| d.in_cycle) =>
                {
                    self.err(
                        SCHEMA,
                        "A recursive type alias is not supported; use a struct or an enum",
                        a.name,
                    );
                }
                _ => {}
            }
        }
    }

    pub(super) fn prelude(&mut self) -> Code {
        let mut c = Code::new();
        let modules = [
            (self.used.context, "Context"),
            (self.used.cause, "Cause"),
            (
                self.used.effect || self.used.ret || self.used.run || self.used.drop,
                "Effect",
            ),
            (self.used.function, "Function"),
            (self.used.layer, "Layer"),
            (self.used.predicate, "Predicate"),
            (self.used.schema, "Schema"),
            (self.used.scope, "Scope"),
        ];
        for (used, m) in modules {
            if used {
                c.push_text(format!("import * as ${m} from \"effect/{m}\"\n"));
            }
        }
        if self.used.ret {
            c.push_text("const $ret = <A,>(a: NoInfer<A>): A => a\n");
        }
        if self.used.run {
            // `yield*` accepts any iterable, so `!` on an `Option` or a `Result` would only fail as a
            // mismatch of the whole generator. Passing the operand through `$run` keeps its type when
            // it is an effect and makes `yield*` fail at the `!` when it is not.
            c.push_text("const $run = <A,>(a: A): [A] extends [$Effect.Effect<any, any, any>] ? A : { \"'!' expects an effect, but got\": A } => a as never\n");
        }
        if self.used.drop {
            c.push_text("const $drop = <A,>(a: A): 0 extends 1 & A ? void : A extends $Effect.Effect<any, any, any> ? { \"'!' is missing, so this effect never runs\": A } : void => a as never\n");
        }
        if self.used.tag {
            // The tags a `catch` can test: a misspelled or impossible tag fails its `satisfies` check.
            c.push_text(
                "type $Tag<E> = E extends { readonly _tag: infer K extends string } ? K : never\n",
            );
        }
        if self.used.is {
            // `x is .A | .B`: a type predicate narrows `x` as `x._tag === "A"` would, evaluates `x`
            // once, and rejects a tag that `x` cannot have at the tag.
            c.push_text("const $is = <T extends { readonly _tag: string } | null | undefined, const K extends NonNullable<T>[\"_tag\"]>(x: T, tags: readonly K[]): x is Extract<T, { readonly _tag: K }> => x != null && (tags as readonly string[]).includes(x._tag)\n");
        }
        if self.used.panic || self.used.rethrow || self.used.unpanic {
            // `panic` in a plain function throws an exception marked as a defect, which `catch e`,
            // a plain `catch`, `try call()` and `await` pass on instead of handling.
            c.push_text("const $panicKey = globalThis.Symbol.for(\"effect-lang/panic\")\n");
        }
        if self.used.panic {
            c.push_text(concat!(
                "const $panic: (defect: unknown) => never = (defect) => {\n",
                "  let e = defect\n",
                "  if (!(defect instanceof globalThis.Error && globalThis.Object.isExtensible(defect))) {\n",
                "    let message = \"panic\"\n",
                "    try { message = globalThis.String(defect) } catch {}\n",
                "    e = new globalThis.Error(message, { cause: defect })\n",
                "  }\n",
                "  globalThis.Object.defineProperty(e, $panicKey, { value: true })\n",
                "  throw e\n",
                "}\n",
            ));
        }
        if self.used.rethrow || self.used.unpanic {
            c.push_text("const $isPanic = (e: unknown): boolean => typeof e === \"object\" && e !== null && $panicKey in e\n");
        }
        if self.used.rethrow {
            c.push_text(
                "const $rethrow = (e: unknown): void => { if ($isPanic(e)) { throw e } }\n",
            );
        }
        if self.used.unpanic {
            c.push_text("const $unpanic = <A,>(effect: $Effect.Effect<A, $Cause.UnknownError>): $Effect.Effect<A, $Cause.UnknownError> => effect.pipe($Effect.catch((e) => $isPanic(e.cause) ? $Effect.die(e.cause) : $Effect.fail(e)))\n");
        }
        if self.used.none {
            c.push_text("const $none = { $none: true } as const\nconst $some = <A,>(xs: readonly (A | typeof $none)[]): A[] => xs.filter((x): x is A => x !== $none)\n");
        }
        c
    }
}
