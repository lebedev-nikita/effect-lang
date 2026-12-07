//! Turns the syntax tree into TypeScript that uses Effect 4.
//!
//! Expressions, identifiers and types are copied from the source wherever possible, so that the
//! span map lets the editor work on the original text. Only keywords and structure are rewritten.

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::code::Code;
use crate::diagnostics::{Diagnostic, MISPLACED, RESERVED, SCHEMA, UNUSED};

pub struct Options {
    /// Prefix of service keys and schema identifiers, usually the module path without extension.
    pub key_base: String,
}

#[derive(Default)]
struct Used {
    effect: bool,
    schema: bool,
    context: bool,
    layer: bool,
    scope: bool,
    cause: bool,
    function: bool,
    predicate: bool,
    ret: bool,
    read: bool,
    none: bool,
    run: bool,
    tag: bool,
    drop: bool,
    is: bool,
    panic: bool,
    carry: bool,
    rethrow: bool,
    unpanic: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FrameKind {
    Module,
    Plain,
    Fn,
    Layer,
    /// A nested generator for `try`, `catch`, `scope` or a block with `defer`. With `wrap`, its
    /// completions are objects that tell the enclosing code how the block ended.
    BlockGen {
        wrap: bool,
    },
    /// The body of `for … par`.
    ParBody {
        collecting: bool,
    },
    /// The body of `defer` or `release`.
    Finalizer,
}

struct Frame {
    kind: FrameKind,
    loops: u32,
    /// The declared result type of an `fn`, checked at every return.
    result_ty: Option<String>,
    /// The scope variable of the innermost block with `defer`.
    scope_var: Option<String>,
    /// Loops whose `continue` leaves a labeled block instead, because their condition runs at
    /// the end of the body: the loop depth, the label, and whether it was used.
    continue_labels: Vec<(u32, String, bool)>,
    /// Outer variables that this nested generator assigns. Its completions carry their values,
    /// so that TypeScript knows their types after the block.
    carry: Vec<String>,
}

impl Frame {
    fn new(kind: FrameKind) -> Self {
        Frame {
            kind,
            loops: 0,
            result_ty: None,
            scope_var: None,
            continue_labels: Vec::new(),
            carry: Vec::new(),
        }
    }
}

/// What happens to the value of the statement being lowered.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    Discard,
    /// The statement ends the function: its value is discarded, and a nested generator in this
    /// position can pass `return` through without wrapping it.
    Tail,
    /// The value leaves the current function or generator.
    Return,
    Assign(String),
    Push(String),
}

#[derive(Default, Clone, Copy)]
struct Escapes {
    ret: bool,
    brk: bool,
    cont: bool,
}

impl Escapes {
    fn any(self) -> bool {
        self.ret || self.brk || self.cont
    }

    fn merge(&mut self, o: Escapes) {
        self.ret |= o.ret;
        self.brk |= o.brk;
        self.cont |= o.cont;
    }
}

struct DataInfo {
    index: usize,
    scc: usize,
    in_cycle: bool,
}

pub struct Lowerer<'a> {
    src: &'a str,
    pub diags: Vec<Diagnostic>,
    used: Used,
    temps: u32,
    frames: Vec<Frame>,
    pre: Vec<Vec<Code>>,
    indent: String,
    data: HashMap<String, DataInfo>,
    /// Data declarations that are recursive, with the fields needed to write their types.
    cyclic: HashMap<String, CyclicDecl>,
    imports: HashMap<String, bool>,
    /// The methods of each service that the file declares.
    services: HashMap<String, Vec<String>>,
    aliases_with_schema: HashSet<String>,
    current_data: Option<usize>,
    in_await: bool,
    /// Inside the operand of `await` or the `try` marker.
    in_marker: bool,
    key_base: String,
    /// The statements of the `scope` body being lowered: `defer` there uses the scope's own
    /// scope, so it runs in reverse order with the resources acquired with `release`.
    scope_body: Option<(u32, u32)>,
}

#[derive(Clone)]
enum CyclicDecl {
    Fields(Vec<Field>, Option<String>),
    Enum(Vec<VariantDecl>),
}

const SERVICE_MEMBERS: &[&str] = &[
    "use",
    "useSync",
    "of",
    "context",
    "key",
    "make",
    "name",
    "length",
    "prototype",
    "caller",
    "arguments",
    "apply",
    "call",
    "bind",
    "toString",
    "pipe",
    "Service",
    "Identifier",
];

/// Members of the schema that an `enum` becomes; a variant constructor would replace them.
const ENUM_MEMBERS: &[&str] = &[
    "Type",
    "Encoded",
    "DecodingServices",
    "EncodingServices",
    "Iso",
    "Rebuild",
    "ast",
    "annotate",
    "annotateKey",
    "check",
    "rebuild",
    "make",
    "makeEffect",
    "makeOption",
    "tag",
    "cases",
    "isAnyOf",
    "guards",
    "match",
    "matchOrElse",
    "pipe",
    "decode",
    "encode",
];

pub fn lower_module(src: &str, module: &Module, opts: &Options) -> (Code, Vec<Diagnostic>) {
    let mut l = Lowerer {
        src,
        diags: vec![],
        used: Used::default(),
        temps: 0,
        frames: vec![Frame::new(FrameKind::Module)],
        pre: vec![],
        indent: String::new(),
        data: HashMap::new(),
        cyclic: HashMap::new(),
        imports: HashMap::new(),
        services: HashMap::new(),
        aliases_with_schema: HashSet::new(),
        current_data: None,
        in_await: false,
        in_marker: false,
        key_base: opts.key_base.clone(),
        scope_body: None,
    };
    l.analyze(module);
    // Code the parser skipped would only add TypeScript's syntax errors to the compiler's own.
    let body = l
        .stmt_list(&module.stmts, 0, src.len() as u32, Target::Discard)
        .without(&module.skipped);
    let mut out = l.prelude();
    if !out.is_empty() && !src.starts_with('\n') {
        out.push_text("\n");
    }
    out.push(body);
    out.push_text("\nexport {}\n");
    (out, l.diags)
}

fn top_decl(s: &Stmt) -> &Stmt {
    match &s.kind {
        StmtKind::Export { decl, .. } => decl,
        _ => s,
    }
}

impl<'a> Lowerer<'a> {
    // ---------------------------------------------------------------- helpers

    fn t(&self, s: Span) -> &'a str {
        s.text(self.src)
    }

    fn err(&mut self, code: u32, message: impl Into<String>, span: Span) {
        self.diags
            .push(Diagnostic::new(code, message, span.start, span.end));
    }

    fn temp(&mut self) -> String {
        self.temps += 1;
        format!("${}", self.temps)
    }

    fn frame(&self) -> &Frame {
        self.frames.last().unwrap()
    }

    fn frame_mut(&mut self) -> &mut Frame {
        self.frames.last_mut().unwrap()
    }

    fn in_gen(&self) -> bool {
        matches!(
            self.frame().kind,
            FrameKind::Fn
                | FrameKind::Layer
                | FrameKind::BlockGen { .. }
                | FrameKind::ParBody { .. }
                | FrameKind::Finalizer
        )
    }

    fn with_frame<T>(&mut self, f: Frame, body: impl FnOnce(&mut Self) -> T) -> T {
        self.frames.push(f);
        let r = body(self);
        self.frames.pop();
        r
    }

    fn effect(&mut self, member: &str) -> String {
        self.used.effect = true;
        format!("$Effect.{member}")
    }

    fn schema(&mut self, member: &str) -> String {
        self.used.schema = true;
        format!("$Schema.{member}")
    }

    fn require_gen(&mut self, what: &str, span: Span) -> bool {
        if self.in_gen() {
            return true;
        }
        // Inside the operand of `await` or `try`, the operand check has reported it.
        if self.in_marker {
            return false;
        }
        let hint = if what == "'!'" {
            "; it runs an effect, and TypeScript's non-null assertion is not part of the language"
        } else {
            ""
        };
        self.err(
            MISPLACED,
            format!("{what} is only allowed in fn and layer bodies{hint}"),
            span,
        );
        false
    }

    fn nl(&self) -> String {
        format!("\n{}", self.indent)
    }

    fn deeper(&self) -> String {
        format!("{}  ", self.indent)
    }

    fn splice(&self, span: Span, parts: Vec<(Span, Code)>) -> Code {
        let mut c = Code::new();
        let mut cur = span.start;
        for (s, code) in parts {
            if s.start >= cur {
                c.push_src(Span::new(cur, s.start));
            }
            c.push(code);
            cur = cur.max(s.end);
        }
        if cur < span.end {
            c.push_src(Span::new(cur, span.end));
        }
        c
    }

    fn indent_at(&self, pos: u32) -> String {
        let before = &self.src[..pos as usize];
        let line_start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
        let lead = &before[line_start..];
        lead.chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect()
    }

    fn push_pre(&mut self, c: Code) {
        if let Some(p) = self.pre.last_mut() {
            p.push(c);
        } else {
            // Outside of a statement there is nowhere to put the code; this is a compiler bug.
            self.pre.push(vec![c]);
        }
    }

    fn pre_len(&self) -> usize {
        self.pre.last().map(|p| p.len()).unwrap_or(0)
    }

    /// Lowers `exprs` in order. When a later one needs statements before it, the earlier ones
    /// are moved into temporaries first so that evaluation order is kept.
    fn exprs_in_order(&mut self, exprs: &[&Expr]) -> Vec<Code> {
        let mut out: Vec<Code> = Vec::with_capacity(exprs.len());
        for e in exprs {
            let before = self.pre_len();
            let c = self.expr(e);
            if self.pre_len() > before && !out.is_empty() {
                let mut hoisted = Vec::new();
                // A variable that the statements assign is read before them as well.
                for (j, prev) in out.iter_mut().enumerate() {
                    let reassigned = matches!(exprs[j].kind, ExprKind::Ident)
                        && assigns(self.src, e.span, self.t(exprs[j].span));
                    if !prev.is_simple(self.src) || reassigned {
                        let t = self.temp();
                        hoisted.push(Code::text(format!("const {t} = ")).with(prev.clone()));
                        *prev = Code::text(t);
                    }
                }
                if let Some(p) = self.pre.last_mut() {
                    for (i, h) in hoisted.into_iter().enumerate() {
                        p.insert(before + i, h);
                    }
                }
            }
            out.push(c);
        }
        out
    }

    // ---------------------------------------------------------------- analysis

    fn analyze(&mut self, module: &Module) {
        let mut decls: Vec<(String, Vec<String>, usize)> = Vec::new();
        let mut aliases: Vec<(String, Vec<String>)> = Vec::new();
        let mut plain: HashSet<String> = HashSet::new();
        for s in &module.stmts {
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

    fn prelude(&mut self) -> Code {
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
        if self.used.carry {
            // A nested generator returns the outer variables it assigns. Assigning them again
            // after it gives each the type it had where the block ended; the value is read from
            // the variable itself, which a finalizer may have changed since.
            c.push_text("const $carry = <A,>(_: A, now: () => unknown): A => now() as A\n");
        }
        if self.used.read {
            // Assignments inside a nested generator are invisible to definite assignment and
            // narrowing; reading the variable through a closure tells TypeScript it may have changed.
            c.push_text("const $read = <A,>(f: () => A): A => f()\n");
        }
        if self.used.none {
            c.push_text("const $none = { $none: true } as const\nconst $some = <A,>(xs: readonly (A | typeof $none)[]): A[] => xs.filter((x): x is A => x !== $none)\n");
        }
        c
    }

    // ---------------------------------------------------------------- statements

    /// Lowers the statements of a block body between `from` and `to`, keeping the text between
    /// them. The last statement receives `target`.
    fn stmt_list(&mut self, stmts: &[Stmt], from: u32, to: u32, target: Target) -> Code {
        let has_defer = stmts
            .iter()
            .any(|s| matches!(s.kind, StmtKind::Defer { .. }));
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
    fn plain_stmt_list(&mut self, stmts: &[Stmt], from: u32, to: u32, target: Target) -> Code {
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

    fn stmt_with_target(&mut self, s: &Stmt, target: Target) -> Code {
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

    fn apply_target(&mut self, value: Code, target: &Target) -> Code {
        match target {
            Target::Discard | Target::Tail => value,
            Target::Return => self.value_return(value),
            Target::Assign(t) => Code::text(format!("{t} = ")).with(value),
            Target::Push(t) => Code::text(format!("{t}.push(")).with(value).with_text(")"),
        }
    }

    /// The block's value leaves the current function or generator.
    fn value_return(&mut self, value: Code) -> Code {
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

    fn with_result_type(&mut self, value: Code) -> Code {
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

    fn explicit_return(&mut self, value: Option<Code>, span: Span) -> Code {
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
    fn loop_reachable(&self, brk: bool) -> bool {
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

    fn jump(&mut self, brk: bool, span: Span) -> Code {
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

    fn stmt(&mut self, s: &Stmt) -> Code {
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

    fn export(&mut self, kw: Span, decl: &Stmt) -> Code {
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

    fn block(&mut self, b: &Block, target: Target) -> Code {
        let inner = self.stmt_list(&b.stmts, b.span.start + 1, b.span.end - 1, target);
        Code::src(Span::new(b.span.start, b.span.start + 1))
            .with(inner)
            .with(Code::src(Span::new(b.span.end - 1, b.span.end)))
    }

    fn var_stmt(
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
    fn pattern_defaults(&mut self, p: &Pattern) -> Vec<(Span, Code)> {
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

    fn params(&mut self, p: &Params) -> Code {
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

    fn param_names(&self, p: &Params) -> String {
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

    // ---------------------------------------------------------------- control flow

    fn if_stmt(&mut self, n: &IfNode, target: &Target) -> Code {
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
    fn cond_expr(&mut self, e: &Expr, test: &Expr, then: &Expr, els: &Expr) -> Code {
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

    fn while_stmt(&mut self, kw: Span, cond: &Expr, body: &Block) -> Code {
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
    fn do_while_with_statements(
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

    fn for_c(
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

    fn for_of_stmt(&mut self, f: &ForOf) -> Code {
        if let Some((pkw, limit)) = &f.par {
            if !self.require_gen("'for … par'", *pkw) {
                return Code::new();
            }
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
    fn each_expr(&mut self, f: &ForOf) -> Code {
        let iter = self.expr(&f.iter);
        if let Some((pkw, limit)) = &f.par {
            if !self.require_gen("'each … par'", *pkw) {
                return Code::text("[]");
            }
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

    fn match_stmt(&mut self, m: &MatchNode, target: &Target) -> Code {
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
    fn pat_test(&mut self, p: &Pat, subject: Code) -> Code {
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

    fn match_expr(&mut self, m: &MatchNode) -> Code {
        let t = self.temp();
        self.push_pre(Code::text(format!("let {t}")));
        let code = self.match_stmt(m, &Target::Assign(t.clone()));
        self.push_pre(code);
        Code::text(t)
    }

    // ---------------------------------------------------------------- nested generators

    fn needs_wrap(&self, esc: Escapes, target: &Target) -> bool {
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
    fn finish_gen(
        &mut self,
        gen_c: Code,
        wrap: bool,
        esc: Escapes,
        target: &Target,
        carry: &Carry,
    ) -> Code {
        if !wrap {
            let run = Code::text("yield* ").with(gen_c);
            return match target {
                Target::Tail if esc.ret => Code::text("return ").with(run),
                _ => self.apply_target(run, target),
            };
        }
        let (mut c, k) = self.run_wrapped(gen_c, esc, carry);
        if is_value(target) {
            let v = self.apply_target(Code::text(format!("{k}.$v")), target);
            c.push_text(self.nl());
            c.push(v);
        }
        c
    }

    /// Runs a wrapped nested generator into a temporary and leaves the enclosing code where it
    /// returned, broke or continued. Returns the statements and the temporary.
    fn run_wrapped(&mut self, gen_c: Code, esc: Escapes, carry: &Carry) -> (Code, String) {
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
            // The variables keep their values after the loop, or in its next iteration.
            if carry.is_empty() {
                c.push(jump);
            } else {
                c.push_text("{ ");
                c.push(self.assign_carried(&k, carry, word, "; "));
                c.push_text("; ");
                c.push(jump);
                c.push_text(" }");
            }
        }
        if !carry.is_empty() {
            c.push_text(nl.clone());
            c.push(self.assign_carried(&k, carry, "next", &nl));
        }
        (c, k)
    }

    /// The expression form of a nested generator's result.
    fn gen_value(&mut self, gen_c: Code, wrap: bool, esc: Escapes, carry: &Carry) -> Code {
        if !wrap {
            return Code::text("(yield* ").with(gen_c).with_text(")");
        }
        let (c, k) = self.run_wrapped(gen_c, esc, carry);
        self.push_pre(c);
        Code::text(format!("{k}.$v"))
    }

    /// A completion of a wrapped nested generator: how the block ended, its value, and the outer
    /// variables it assigns.
    fn completion(&self, kind: &str, value: Option<Code>) -> Code {
        let mut c = Code::text(format!("{{ $k: \"{kind}\" as const"));
        if let Some(v) = value {
            c.push_text(", $v: ");
            c.push(v);
        }
        if kind != "return" {
            for n in &self.frame().carry {
                c.push_text(format!(", {n}"));
            }
        }
        c.push_text(" }");
        c
    }

    /// The outer variables assigned in `blocks`, when code runs after the construct that holds
    /// them and lowers for `target`.
    fn carry(&self, blocks: &[&[Stmt]], target: &Target) -> Carry {
        let ends = match target {
            Target::Tail => true,
            Target::Return => matches!(
                self.frame().kind,
                FrameKind::Fn
                    | FrameKind::Plain
                    | FrameKind::ParBody { .. }
                    | FrameKind::BlockGen { wrap: false }
            ),
            _ => false,
        };
        if ends {
            Carry::default()
        } else {
            assigned_outer(self.src, blocks).with_sure(self.src, blocks)
        }
    }

    /// Statements after a nested generator that ended as `k` in the way `kind`, which assign each
    /// outer variable it assigns again, so that TypeScript sees the assignment that the closure
    /// hid. A variable that some path to such a completion leaves unassigned is assigned under a
    /// condition that TypeScript cannot decide, so that it stays possibly unassigned, as after a
    /// TypeScript `try` whose `catch` does not assign it. At run time the condition holds, and the
    /// assignment does not change the value.
    fn assign_carried(&mut self, k: &str, carry: &Carry, kind: &str, sep: &str) -> Code {
        let mut parts = Vec::new();
        for n in &carry.typed {
            self.used.carry = true;
            let assign = format!("{n} = $carry({k}.{n}, () => {n})");
            if carry.sure.of(kind).is_some_and(|s| s.contains(n)) {
                parts.push(assign);
            } else {
                parts.push(format!("if (\"{n}\" in {k}) {assign}"));
            }
        }
        for n in &carry.untyped {
            self.used.read = true;
            parts.push(format!("{n} = $read(() => {n})"));
        }
        Code::text(parts.join(sep))
    }

    /// A `return` at the end of a generator in tail position, mapped onto the closing brace `close`.
    /// Without it, a body that returns a value on some paths and runs off its end on others is
    /// reported by `noImplicitReturns` on the whole generated function, which has no place in the
    /// source.
    fn closing_return(&self, stmts: &[Stmt], close: Span) -> Option<Code> {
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
    fn gen_frame(&self, wrap: bool, inner: &Target, carry: &Carry) -> Frame {
        Frame {
            carry: if wrap {
                carry.typed.clone()
            } else {
                Vec::new()
            },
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
    fn gen_body(
        &mut self,
        block: &Block,
        wrap: bool,
        inner: Target,
        carry: &Carry,
        prefix: Code,
        suffix: Code,
    ) -> Code {
        let (stmts, from, to) = (&block.stmts, block.span.start + 1, block.span.end - 1);
        let frame = self.gen_frame(wrap, &inner, carry);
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

    fn scope_stmt(&mut self, kw: Span, body: &Block, target: &Target) -> Code {
        if !self.require_gen("'scope'", kw) {
            return Code::new();
        }
        let esc = escapes_block(body);
        let carry = self.carry(&[&body.stmts], target);
        let wrap = self.needs_wrap(esc, target) || !carry.is_empty();
        self.scope_body = Some((body.span.start + 1, body.span.end - 1));
        let inner = self.gen_body(
            body,
            wrap,
            inner_target(target, wrap),
            &carry,
            Code::new(),
            Code::new(),
        );
        let scoped = self.effect("scoped");
        let mut gen_c = Code::new();
        gen_c.push_atom(format!("{scoped}("), kw);
        gen_c.push(inner);
        gen_c.push_text(")");
        self.finish_gen(gen_c, wrap, esc, target, &carry)
    }

    fn scope_expr(&mut self, kw: Span, body: &Block) -> Code {
        if !self.require_gen("'scope'", kw) {
            return Code::text("undefined");
        }
        let esc = escapes_block(body);
        let carry = assigned_outer(self.src, &[&body.stmts]).with_sure(self.src, &[&body.stmts]);
        let wrap = esc.any() || !carry.is_empty();
        self.scope_body = Some((body.span.start + 1, body.span.end - 1));
        let inner = self.gen_body(body, wrap, Target::Return, &carry, Code::new(), Code::new());
        let scoped = self.effect("scoped");
        let mut gen_c = Code::new();
        gen_c.push_atom(format!("{scoped}("), kw);
        gen_c.push(inner);
        gen_c.push_text(")");
        self.gen_value(gen_c, wrap, esc, &carry)
    }

    fn deferred_list(&mut self, stmts: &[Stmt], from: u32, to: u32, target: Target) -> Code {
        let esc = escapes_stmts(stmts, 0, false);
        let carry = self.carry(&[stmts], &target);
        let wrap = self.needs_wrap(esc, &target) || !carry.is_empty();
        let inner = inner_target(&target, wrap);
        self.temps += 1;
        let scope_var = format!("$s{}", self.temps);
        let frame = Frame {
            scope_var: Some(scope_var.clone()),
            ..self.gen_frame(wrap, &inner, &carry)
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
        let done = self.finish_gen(gen_c, wrap, esc, &target, &carry);
        self.indent = saved;
        Code::text(nl).with(done).with_text(outer_nl)
    }

    fn defer_stmt(&mut self, kw: Span, body: &Stmt) -> Code {
        if !self.require_gen("'defer'", kw) {
            return Code::new();
        }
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
    fn finalizer_body(&mut self, body: &Stmt) -> Code {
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

    fn release(&mut self, span: Span, kw: Span, d: &Decl, r: &Release) -> Code {
        if !self.require_gen("'release'", r.kw) {
            return Code::new();
        }
        let Some(init) = &d.init else {
            return Code::new();
        };
        let acquire = self.as_effect(init);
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
    fn as_effect(&mut self, e: &Expr) -> Code {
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

    fn try_stmt(&mut self, t: &TryNode, target: &Target) -> Code {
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
        let carry = self.carry(&try_blocks(t), target);
        let wrap = self.needs_wrap(esc, target) || !carry.is_empty();
        let gen_c = self.try_gen(t, wrap, inner_target(target, wrap), &carry);
        self.finish_gen(gen_c, wrap, esc, target, &carry)
    }

    fn try_expr(&mut self, t: &TryNode) -> Code {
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
        let carry = assigned_outer(self.src, &try_blocks(t)).with_sure(self.src, &try_blocks(t));
        let wrap = esc.any() || !carry.is_empty();
        let gen_c = self.try_gen(t, wrap, Target::Return, &carry);
        self.gen_value(gen_c, wrap, esc, &carry)
    }

    fn try_gen(&mut self, t: &TryNode, wrap: bool, inner_t: Target, carry: &Carry) -> Code {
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
        let body = self.gen_body(&t.body, wrap, inner_t.clone(), carry, prefix, suffix);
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
            let frame = self.gen_frame(wrap, &inner_t, carry);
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
                    handler.push_text(format!("\n{inner}  const "));
                    handler.push_src(*name);
                    handler.push_text(" = $e;");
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
    fn js_try(&mut self, t: &TryNode, target: &Target) -> Code {
        let bt = target.clone();
        let mut c = Code::src(t.kw).with_text(" ");
        c.push(self.block(&t.body, bt.clone()));
        for ct in &t.catches {
            match &ct.kind {
                CatchKind::All(name) => {
                    // A panic passes through: it is a defect, not an error to handle.
                    self.used.rethrow = true;
                    let n = self.t(*name).to_string();
                    c.push_text(" ");
                    c.push_src(ct.kw);
                    c.push_text(" (");
                    c.push_src(*name);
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

    // ---------------------------------------------------------------- expressions

    /// An expression in a position where running an effect needs no parentheses.
    fn top_expr(&mut self, e: &Expr) -> Code {
        match &e.kind {
            ExprKind::Run(inner) if self.in_gen() => {
                let i = self.expr(inner);
                self.run_effect(i, e.span)
            }
            _ => self.expr(e),
        }
    }

    /// Whether `e` is a chain of member accesses, indexes and calls with a `?.` in it.
    fn optional_chain(&self, e: &Expr) -> bool {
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
    fn check_dropped(&mut self, e: &Expr, c: Code) -> Code {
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
    fn run_effect(&mut self, operand: Code, span: Span) -> Code {
        self.used.run = true;
        let mut c = Code::new();
        c.push_atom("yield* $run(", Span::new(span.end - 1, span.end));
        c.push(operand);
        c.push_text(")");
        c
    }

    fn is_plain(&self, e: &Expr) -> bool {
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
    fn is_pure(&self, e: &Expr) -> bool {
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

    fn key_plain(&self, k: &PropKey) -> bool {
        match k {
            PropKey::Computed(_, e) => self.is_plain(e),
            _ => true,
        }
    }

    fn expr(&mut self, e: &Expr) -> Code {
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
            ExprKind::Panic { kw, args, parens } => {
                let exprs: Vec<&Expr> = args.iter().map(|a| &a.expr).collect();
                let codes = self.exprs_in_order(&exprs);
                let inner = self.splice(
                    Span::new(parens.start + 1, parens.end - 1),
                    exprs.iter().map(|x| x.span).zip(codes).collect(),
                );
                let mut c = Code::new();
                if self.in_gen() {
                    let die = self.effect("die");
                    c.push_atom(format!("(yield* {die}("), *kw);
                    c.push(inner);
                    c.push_text("))");
                } else {
                    self.used.panic = true;
                    c.push_atom("$panic(", *kw);
                    c.push(inner);
                    c.push_text(")");
                }
                c
            }
        }
    }

    fn binary(&mut self, e: &Expr, left: &Expr, op: Span, right: &Expr) -> Code {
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

    fn template(&mut self, t: &Template) -> Code {
        let exprs: Vec<&Expr> = t.exprs.iter().map(|(_, x, _)| x).collect();
        let codes = self.exprs_in_order(&exprs);
        let parts = exprs.iter().map(|x| x.span).zip(codes).collect();
        self.splice(t.span, parts)
    }

    fn object(&mut self, span: Span, props: &[Prop]) -> Code {
        let inner = self.object_inner(span, props);
        Code::src(Span::new(span.start, span.start + 1))
            .with(inner)
            .with(Code::src(Span::new(span.end - 1, span.end)))
    }

    /// The text between the braces of an object literal.
    fn object_inner(&mut self, span: Span, props: &[Prop]) -> Code {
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

    fn variant(&mut self, name: Span, arg: Option<&Expr>) -> Code {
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

    fn await_effect(&mut self, kw: Span, arg: &Expr) -> Code {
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

    fn try_mark_effect(&mut self, kw: Span, arg: &Expr) -> Code {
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

    fn check_marker_operand(&mut self, arg: &Expr) {
        if let Some(span) = find_effect(arg) {
            self.err(MISPLACED, "The operand of 'await' or 'try' cannot run effects; bind the value to a const first", span);
        }
    }

    // ---------------------------------------------------------------- functions

    fn arrow(&mut self, f: &Func) -> Code {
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

    fn func(&mut self, f: &Func, span: Span) -> Code {
        let params = self.with_frame(Frame::new(FrameKind::Plain), |l| l.params(&f.params));
        let Body::Block(b) = &f.body else {
            return Code::src(span);
        };
        let body = self.function_body(b);
        self.splice(span, vec![(f.params.span, params), (b.span, body)])
    }

    fn function_body(&mut self, b: &Block) -> Code {
        let saved = (self.in_await, self.in_marker);
        (self.in_await, self.in_marker) = (false, false);
        let c = self.with_frame(Frame::new(FrameKind::Plain), |l| l.block(b, Target::Tail));
        (self.in_await, self.in_marker) = saved;
        c
    }

    fn fn_decl(&mut self, f: &FnDef, _export: bool) -> Code {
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
    fn fn_value(&mut self, f: &FnDef, method: Option<&str>) -> Code {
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
            let names = self.param_names(&f.params);
            let sep = if names.is_empty() { "" } else { ", " };
            c.push_text(format!(", ($effect{sep}{names}) => $effect.pipe("));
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

    // ---------------------------------------------------------------- data

    fn key(&self, name: &str) -> String {
        if self.key_base.is_empty() {
            name.to_string()
        } else {
            format!("{}/{}", self.key_base, name)
        }
    }

    fn export_kw(export: bool) -> &'static str {
        if export { "export " } else { "" }
    }

    fn struct_decl(&mut self, d: &DataDecl, is_error: bool, export: bool) -> Code {
        let name = self.t(d.name).to_string();
        self.current_data = self.data.get(&name).map(|x| x.index);
        let fields = self.fields_code(&d.fields);
        self.current_data = None;
        let ex = Self::export_kw(export);
        let key = crate::code::json_string(&self.key(&name));
        let class = self.schema("Class");
        let tagged = self.schema("TaggedError");
        let decode = self.schema("decodeUnknownEffect");
        let encode = self.schema("encodeEffect");
        let json = self.schema("toCodecJson");
        let mut c = Code::new();
        c.push_atom(format!("{ex}class"), d.kw);
        c.push_text(" ");
        c.push_src(d.name);
        if is_error {
            c.push_text(format!(
                " extends {tagged}<{name}>()({}, ",
                crate::code::json_string(&name)
            ));
        } else {
            c.push_text(format!(" extends {class}<{name}>({key})("));
        }
        c.push(fields);
        let i = self.indent.clone();
        c.push_text(format!(
            ") {{\n{i}  static decode = (input: unknown) => {decode}({json}({name}))(input)\n{i}  static encode = (value: {name}) => {encode}({json}({name}))(value)"
        ));
        for g in &d.getters {
            c.push_text(format!("\n{i}  "));
            // Every error has a `message`, which the getter replaces.
            if is_error && self.t(g.name) == "message" {
                c.push_text("override ");
            }
            c.push_src(Span::new(g.span.start, g.body.span.start));
            let body = self.function_body(&g.body);
            c.push(body);
        }
        c.push_text(format!("\n{i}}}"));
        c.push(self.encoded_type(&name, ex));
        c
    }

    fn fields_code(&mut self, fields: &[Field]) -> Code {
        let mut c = Code::text("{");
        for (i, f) in fields.iter().enumerate() {
            c.push_text(if i == 0 { " " } else { ", " });
            c.push_src(f.name);
            c.push_text(": ");
            let mut ty = self.schema_of(&f.ty);
            if !f.checks.is_empty() {
                let exprs: Vec<&Expr> = f.checks.iter().collect();
                let codes =
                    self.with_frame(Frame::new(FrameKind::Plain), |l| l.exprs_in_order(&exprs));
                ty.push_text(".check(");
                for (j, cc) in codes.into_iter().enumerate() {
                    if j > 0 {
                        ty.push_text(", ");
                    }
                    ty.push(cc);
                }
                ty.push_text(")");
            }
            if f.optional {
                let opt = self.schema("optional");
                ty = Code::text(format!("{opt}(")).with(ty).with_text(")");
            }
            c.push(ty);
        }
        c.push_text(if fields.is_empty() { "}" } else { " }" });
        c
    }

    fn schema_of(&mut self, ft: &FieldTy) -> Code {
        match ft {
            FieldTy::Prim(s) => {
                let member = match self.t(*s) {
                    "string" => "String",
                    "number" => "Number",
                    "boolean" => "Boolean",
                    "bigint" => "BigInt",
                    "unknown" => "Unknown",
                    "null" => "Null",
                    "undefined" => "Undefined",
                    "Date" => "Date",
                    _ => "URL",
                };
                let text = self.schema(member);
                let mut c = Code::new();
                c.push_atom(text, *s);
                c
            }
            FieldTy::Lit(s) => {
                let lit = self.schema("Literal");
                Code::text(format!("{lit}("))
                    .with(Code::src(*s))
                    .with_text(")")
            }
            FieldTy::Array(inner, _) => {
                let arr = self.schema("Array");
                let i = self.schema_of(inner);
                Code::text(format!("{arr}(")).with(i).with_text(")")
            }
            FieldTy::Union(members, _) => {
                let all_lits = members.iter().all(|m| matches!(m, FieldTy::Lit(_)));
                let f = if all_lits {
                    self.schema("Literals")
                } else {
                    self.schema("Union")
                };
                let mut c = Code::text(format!("{f}(["));
                for (i, m) in members.iter().enumerate() {
                    if i > 0 {
                        c.push_text(", ");
                    }
                    if all_lits {
                        c.push_src(m.span());
                    } else {
                        c.push(self.schema_of(m));
                    }
                }
                c.push_text("])");
                c
            }
            FieldTy::Name(s) => self.schema_ref(*s),
            FieldTy::Invalid(_) => Code::text(self.schema("Unknown")),
        }
    }

    fn schema_ref(&mut self, s: Span) -> Code {
        let name = self.t(s);
        let root = name.split('.').next().unwrap_or(name);
        if let Some(info) = self.data.get(name) {
            let (index, scc, in_cycle) = (info.index, info.scc, info.in_cycle);
            let cur = self.current_data;
            let same_cycle = cur.is_some_and(|c| {
                self.data.values().any(|d| d.index == c && d.scc == scc) && in_cycle
            });
            if same_cycle {
                let suspend = self.schema("suspend");
                let codec = self.schema("Codec");
                let ty = name.to_string();
                return Code::text(format!("{suspend}((): {codec}<{ty}, $Encoded_{name}> => "))
                    .with(Code::src(s))
                    .with_text(")");
            }
            if cur.is_some_and(|c| index >= c) {
                let suspend = self.schema("suspend");
                return Code::text(format!("{suspend}(() => "))
                    .with(Code::src(s))
                    .with_text(")");
            }
            return Code::src(s);
        }
        match self.imports.get(root) {
            Some(false) => Code::src(s),
            Some(true) => {
                self.err(
                    SCHEMA,
                    format!(
                        "'{name}' is imported as a type only, so it has no schema to use in a field"
                    ),
                    s,
                );
                Code::src(s)
            }
            None => {
                self.err(
                    SCHEMA,
                    format!("'{name}' is not a struct, enum, error or schema-backed type, so it cannot be a field type"),
                    s,
                );
                Code::src(s)
            }
        }
    }

    /// For a declaration in a cycle: the type of its encoded form, written out.
    fn encoded_type(&mut self, name: &str, ex: &str) -> Code {
        let Some(decl) = self.cyclic.get(name).cloned() else {
            return Code::new();
        };
        let body = match decl {
            CyclicDecl::Fields(fields, tag) => self.object_type(&fields, tag.as_deref(), true),
            CyclicDecl::Enum(variants) => variants
                .iter()
                .map(|v| self.object_type(&v.fields, Some(self.t(v.name)), true))
                .collect::<Vec<_>>()
                .join(" | "),
        };
        Code::text(format!("{}{ex}type $Encoded_{name} = {body}", self.nl()))
    }

    fn object_type(&self, fields: &[Field], tag: Option<&str>, encoded: bool) -> String {
        let mut parts = Vec::new();
        if let Some(t) = tag {
            parts.push(format!("readonly _tag: {}", crate::code::json_string(t)));
        }
        for f in fields {
            let ty = self.ts_type(&f.ty, encoded);
            if f.optional {
                parts.push(format!("readonly {}?: {} | undefined", self.t(f.name), ty));
            } else {
                parts.push(format!("readonly {}: {}", self.t(f.name), ty));
            }
        }
        format!("{{ {} }}", parts.join("; "))
    }

    fn ts_type(&self, ft: &FieldTy, encoded: bool) -> String {
        match ft {
            FieldTy::Prim(s) | FieldTy::Lit(s) => self.t(*s).to_string(),
            FieldTy::Invalid(_) => "unknown".to_string(),
            FieldTy::Array(inner, _) => format!("readonly ({})[]", self.ts_type(inner, encoded)),
            FieldTy::Union(ms, _) => ms
                .iter()
                .map(|m| self.ts_type(m, encoded))
                .collect::<Vec<_>>()
                .join(" | "),
            FieldTy::Name(s) => {
                let n = self.t(*s);
                if !encoded {
                    n.to_string()
                } else if self.cyclic.contains_key(n) {
                    format!("$Encoded_{n}")
                } else {
                    format!("(typeof {n})[\"Encoded\"]")
                }
            }
        }
    }

    fn enum_decl(&mut self, d: &EnumDecl, export: bool) -> Code {
        let name = self.t(d.name).to_string();
        let ex = Self::export_kw(export);
        self.current_data = self.data.get(&name).map(|x| x.index);
        let mut cases = Code::text("{");
        for (i, v) in d.variants.iter().enumerate() {
            let vname = self.t(v.name);
            if ENUM_MEMBERS.contains(&vname) {
                self.err(
                    RESERVED,
                    format!(
                        "'{vname}' is a built-in member of every enum; choose another variant name"
                    ),
                    v.name,
                );
            }
            cases.push_text(if i == 0 { " " } else { ", " });
            cases.push_src(v.name);
            cases.push_text(": ");
            cases.push(self.fields_code(&v.fields));
        }
        cases.push_text(if d.variants.is_empty() { "}" } else { " }" });
        self.current_data = None;
        let tu = self.schema("TaggedUnion");
        let decode = self.schema("decodeUnknownEffect");
        let encode = self.schema("encodeEffect");
        let json = self.schema("toCodecJson");
        let raw = format!("$Enum_{name}");
        let nl = self.nl();
        let mut c = Code::new();
        c.push_atom("const", d.kw);
        c.push_text(format!(" {raw} = {tu}("));
        c.push(cases);
        c.push_text(")");
        if self.cyclic.contains_key(&name) {
            let union = d
                .variants
                .iter()
                .map(|v| self.object_type(&v.fields, Some(self.t(v.name)), false))
                .collect::<Vec<_>>()
                .join(" | ");
            c.push_text(format!("{nl}{ex}type "));
            c.push_src(d.name);
            c.push_text(format!(" = {union}"));
        } else {
            c.push_text(format!("{nl}{ex}type "));
            c.push_src(d.name);
            c.push_text(format!(" = typeof {raw}.Type"));
        }
        c.push_text(format!(
            "{nl}{ex}const {name} = globalThis.Object.assign({raw}, {{"
        ));
        for v in &d.variants {
            let vn = self.t(v.name);
            if v.fields.is_empty() {
                c.push_text(format!("{nl}  {vn}: () => {raw}.cases.{vn}.make({{}}),"));
            } else {
                c.push_text(format!(
                    "{nl}  {vn}: (fields: Parameters<typeof {raw}.cases.{vn}.make>[0]) => {raw}.cases.{vn}.make(fields),"
                ));
            }
        }
        c.push_text(format!(
            "{nl}  decode: (input: unknown) => {decode}({json}({raw}))(input),{nl}  encode: (value: {name}) => {encode}({json}({raw}))(value),{nl}}})"
        ));
        c.push(self.encoded_type(&name, ex));
        c
    }

    fn type_alias(&mut self, a: &TypeAlias, export: bool) -> Code {
        let name = self.t(a.name).to_string();
        let ex = Self::export_kw(export);
        let Some(field) = a
            .field
            .as_ref()
            .filter(|_| self.aliases_with_schema.contains(&name))
        else {
            if !a.checks.is_empty() {
                self.err(
                    SCHEMA,
                    "'where' needs a type whose names all have schemas",
                    a.name,
                );
            }
            let mut c = Code::new();
            if export {
                c.push_text("export ");
            }
            c.push(Code::src(Span::new(a.kw.start, a.rhs.end)));
            return c;
        };
        self.current_data = self.data.get(&name).map(|x| x.index);
        let mut schema = self.schema_of(field);
        self.current_data = None;
        if !a.checks.is_empty() {
            let exprs: Vec<&Expr> = a.checks.iter().collect();
            let codes = self.with_frame(Frame::new(FrameKind::Plain), |l| l.exprs_in_order(&exprs));
            schema.push_text(".check(");
            for (j, cc) in codes.into_iter().enumerate() {
                if j > 0 {
                    schema.push_text(", ");
                }
                schema.push(cc);
            }
            schema.push_text(")");
        }
        let decode = self.schema("decodeUnknownEffect");
        let encode = self.schema("encodeEffect");
        let json = self.schema("toCodecJson");
        let raw = format!("$Type_{name}");
        let id = crate::code::json_string(&self.key(&name));
        let nl = self.nl();
        let mut c = Code::new();
        c.push_atom("const", a.kw);
        c.push_text(format!(" {raw} = "));
        c.push(schema);
        c.push_text(format!(".annotate({{ identifier: {id} }})"));
        c.push_text(format!("{nl}{ex}type "));
        c.push_src(a.name);
        c.push_text(format!(" = typeof {raw}.Type"));
        c.push_text(format!(
            "{nl}{ex}const {name} = globalThis.Object.assign({raw}, {{{nl}  decode: (input: unknown) => {decode}({json}({raw}))(input),{nl}  encode: (value: {name}) => {encode}({json}({raw}))(value),{nl}}})"
        ));
        c
    }

    // ---------------------------------------------------------------- services and layers

    fn effect_type(&self, sig: &Signature) -> String {
        let a = sig.result.map(|s| self.t(s)).unwrap_or("void");
        let e = sig.throws.map(|s| self.t(s)).unwrap_or("never");
        let r = sig.uses.map(|s| self.t(s)).unwrap_or("never");
        format!("$Effect.Effect<{a}, {e}, {r}>")
    }

    fn service(&mut self, d: &ServiceDecl, export: bool) -> Code {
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

    fn layer(&mut self, d: &LayerDecl, export: bool) -> Code {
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
        for s in &d.body.stmts {
            if let StmtKind::Fn(f) = &s.kind
                && let Some(n) = f.name
                && let Some((_, what)) = names.iter().find(|(s, _)| self.t(*s) == self.t(n))
            {
                let msg = format!(
                    "The method '{}' has the name of {what}; rename one of them",
                    self.t(n)
                );
                self.err(MISPLACED, msg, n);
            }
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

// -------------------------------------------------------------------- analysis helpers

fn field_names(src: &str, fields: &[Field]) -> Vec<String> {
    let mut spans = Vec::new();
    for f in fields {
        f.ty.names(&mut spans);
    }
    spans.iter().map(|s| s.text(src).to_string()).collect()
}

/// Strongly connected components; returns the component of each node.
fn tarjan(edges: &[Vec<usize>]) -> Vec<usize> {
    struct St<'e> {
        edges: &'e [Vec<usize>],
        index: Vec<Option<usize>>,
        low: Vec<usize>,
        on: Vec<bool>,
        stack: Vec<usize>,
        comp: Vec<usize>,
        next: usize,
        ncomp: usize,
    }
    fn visit(s: &mut St, v: usize) {
        s.index[v] = Some(s.next);
        s.low[v] = s.next;
        s.next += 1;
        s.stack.push(v);
        s.on[v] = true;
        for &w in &s.edges[v].clone() {
            if s.index[w].is_none() {
                visit(s, w);
                s.low[v] = s.low[v].min(s.low[w]);
            } else if s.on[w] {
                s.low[v] = s.low[v].min(s.index[w].unwrap());
            }
        }
        if s.low[v] == s.index[v].unwrap() {
            while let Some(w) = s.stack.pop() {
                s.on[w] = false;
                s.comp[w] = s.ncomp;
                if w == v {
                    break;
                }
            }
            s.ncomp += 1;
        }
    }
    let n = edges.len();
    let mut s = St {
        edges,
        index: vec![None; n],
        low: vec![0; n],
        on: vec![false; n],
        stack: vec![],
        comp: vec![0; n],
        next: 0,
        ncomp: 0,
    };
    for v in 0..n {
        if s.index[v].is_none() {
            visit(&mut s, v);
        }
    }
    s.comp
}

fn diverges(s: &Stmt) -> bool {
    match &s.kind {
        StmtKind::Return { .. }
        | StmtKind::Throw { .. }
        | StmtKind::Break(_)
        | StmtKind::Continue(_) => true,
        StmtKind::Expr(e) => matches!(e.kind, ExprKind::Panic { .. }),
        _ => false,
    }
}

fn has_defer(stmts: &[Stmt]) -> bool {
    stmts
        .iter()
        .any(|s| matches!(s.kind, StmtKind::Defer { .. }))
}

/// Whether control can run off the end of `stmts` lowered for `Target::Tail`. A `try`, `scope` or
/// block with `defer` that returns passes its returns through, so it ends with `return yield*`.
fn tail_completes(stmts: &[Stmt]) -> bool {
    if has_defer(stmts) && passes_returns(escapes_stmts(stmts, 0, false)) {
        return false;
    }
    let Some(last) = stmts.last() else {
        return true;
    };
    if diverges(last) {
        return false;
    }
    match &last.kind {
        StmtKind::If(n) => if_tail_completes(n),
        StmtKind::Block(b) => tail_completes(&b.stmts),
        StmtKind::Try(t) => !passes_returns(try_escapes(t)),
        StmtKind::Scope { body, .. } => !passes_returns(escapes_block(body)),
        StmtKind::Match(m) => m.arms.iter().any(|a| match a.body.stmts() {
            None => {
                !matches!(&a.body, ArmBody::Expr(e) if matches!(e.kind, ExprKind::Panic { .. }))
            }
            Some(stmts) => tail_completes(stmts),
        }),
        _ => true,
    }
}

fn if_tail_completes(n: &IfNode) -> bool {
    tail_completes(&n.then.stmts)
        || match &n.els {
            None => true,
            Some((_, Else::Block(b))) => tail_completes(&b.stmts),
            Some((_, Else::If(i))) => if_tail_completes(i),
        }
}

/// A nested generator in tail position with these escapes ends with `return yield*`.
fn passes_returns(esc: Escapes) -> bool {
    esc.ret && !esc.brk && !esc.cont
}

fn is_value(t: &Target) -> bool {
    matches!(t, Target::Return | Target::Assign(_) | Target::Push(_))
}

/// The target of the statements inside a nested generator that runs for `target`.
fn inner_target(target: &Target, wrap: bool) -> Target {
    if is_value(target) {
        Target::Return
    } else if *target == Target::Tail && !wrap {
        Target::Tail
    } else {
        Target::Discard
    }
}

/// Keeps a statement from continuing the previous line, or from being read as a declaration.
fn guard_start(c: Code, src: &str) -> Code {
    let text = c.render_text(src);
    if text.starts_with('{') || text.starts_with("function") {
        return Code::text(";(").with(c).with_text(")");
    }
    if text.starts_with(['(', '[', '`', '+', '-', '/']) {
        return Code::text(";").with(c);
    }
    c
}

fn try_escapes(t: &TryNode) -> Escapes {
    let mut esc = escapes_block(&t.body);
    for c in &t.catches {
        esc.merge(escapes_block(&c.body));
    }
    esc
}

fn try_blocks(t: &TryNode) -> Vec<&[Stmt]> {
    let mut v: Vec<&[Stmt]> = vec![&t.body.stmts];
    v.extend(t.catches.iter().map(|c| c.body.stmts.as_slice()));
    v
}

/// Variables declared outside a nested generator and assigned inside it.
#[derive(Default)]
struct Carry {
    /// Assigned by the statements of the block: the block's completions carry their values.
    typed: Vec<String>,
    /// Also assigned by a `defer` or a `release`, which runs after the block has completed, so
    /// only the declared type is known.
    untyped: Vec<String>,
    /// The variables of `typed` that every path to a completion of each kind assigns.
    sure: Sure,
}

impl Carry {
    fn is_empty(&self) -> bool {
        self.typed.is_empty() && self.untyped.is_empty()
    }

    /// Adds which variables every path through the generators `blocks` assigns before it
    /// completes. Each block starts on its own: a `catch` may run before its `try` assigned
    /// anything.
    fn with_sure(mut self, src: &str, blocks: &[&[Stmt]]) -> Self {
        if self.typed.is_empty() {
            return self;
        }
        let mut sure = Sure::default();
        for b in blocks {
            let mut da = Da {
                src,
                names: &self.typed,
                brk: None,
                cont: None,
                loops: 0,
            };
            let next = da.stmts(b, Some(HashSet::new()));
            sure.next = meet(sure.next, next);
            sure.brk = meet(sure.brk, da.brk);
            sure.cont = meet(sure.cont, da.cont);
        }
        self.sure = sure;
        self
    }
}

/// For each way a nested generator can complete and carry variables, the variables assigned on
/// every path to it; `None` when no path completes that way.
#[derive(Default, Clone)]
struct Sure {
    next: Option<HashSet<String>>,
    brk: Option<HashSet<String>>,
    cont: Option<HashSet<String>>,
}

impl Sure {
    fn of(&self, kind: &str) -> Option<&HashSet<String>> {
        match kind {
            "break" => self.brk.as_ref(),
            "continue" => self.cont.as_ref(),
            _ => self.next.as_ref(),
        }
    }
}

/// The variables assigned on every one of several paths. A path that does not exist, `None`,
/// does not constrain the result.
fn meet(a: Option<HashSet<String>>, b: Option<HashSet<String>>) -> Option<HashSet<String>> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(a), Some(b)) => Some(a.intersection(&b).cloned().collect()),
    }
}

/// Definite assignment of the variables `names` through statements, as TypeScript computes it,
/// for the code inside a nested generator, where TypeScript does not compute it. The state is
/// the set of names assigned on every path so far, or `None` where no path reaches. Jumps out of
/// the generator record the state at the jump. Anything not understood counts as not assigning,
/// which only makes a variable possibly unassigned.
struct Da<'s> {
    src: &'s str,
    names: &'s [String],
    brk: Option<HashSet<String>>,
    cont: Option<HashSet<String>>,
    /// Loops inside the generator around the code being read; a jump inside one stays in it.
    loops: u32,
}

impl Da<'_> {
    fn stmts(&mut self, stmts: &[Stmt], mut s: Option<HashSet<String>>) -> Option<HashSet<String>> {
        for st in stmts {
            s = self.stmt(st, s?);
        }
        s
    }

    fn assign(&self, s: &mut HashSet<String>, target: &Expr) {
        if matches!(target.kind, ExprKind::Ident) {
            let n = target.span.text(self.src);
            if self.names.iter().any(|x| x == n) {
                s.insert(n.to_string());
            }
        }
    }

    fn stmt(&mut self, st: &Stmt, s: HashSet<String>) -> Option<HashSet<String>> {
        match &st.kind {
            StmtKind::Expr(e) => self.expr(e, s),
            StmtKind::Var { decls, .. } => {
                let mut s = Some(s);
                for d in decls {
                    if let Some(i) = &d.init {
                        s = self.expr(i, s?);
                    }
                }
                s
            }
            StmtKind::Return { arg, .. } => {
                if let Some(a) = arg {
                    self.expr(a, s);
                }
                None
            }
            StmtKind::Throw { arg, .. } => {
                self.expr(arg, s);
                None
            }
            StmtKind::Break(_) => {
                if self.loops == 0 {
                    self.brk = meet(self.brk.take(), Some(s));
                }
                None
            }
            StmtKind::Continue(_) => {
                if self.loops == 0 {
                    self.cont = meet(self.cont.take(), Some(s));
                }
                None
            }
            StmtKind::If(n) => self.if_node(n, s),
            StmtKind::Block(b) | StmtKind::Scope { body: b, .. } => self.stmts(&b.stmts, Some(s)),
            StmtKind::Try(t) => self.try_node(t, s),
            StmtKind::Match(m) => self.match_node(m, s),
            StmtKind::ForOf(f) => {
                let s = self.expr(&f.iter, s)?;
                self.in_loop(&f.body, s.clone());
                Some(s)
            }
            StmtKind::ForC {
                init, test, body, ..
            } => {
                let mut s = match init {
                    Some(i) => self.stmt(i, s)?,
                    None => s,
                };
                if let Some(t) = test {
                    s = self.expr(t, s)?;
                }
                self.in_loop(body, s.clone());
                Some(s)
            }
            StmtKind::While { cond, body, .. } => {
                let s = self.expr(cond, s)?;
                self.in_loop(body, s.clone());
                Some(s)
            }
            StmtKind::DoWhile { body, .. } => {
                self.in_loop(body, s.clone());
                Some(s)
            }
            // A `defer` runs after the block; its assignments are carried with the declared type.
            _ => Some(s),
        }
    }

    fn in_loop(&mut self, body: &Block, s: HashSet<String>) {
        self.loops += 1;
        self.stmts(&body.stmts, Some(s));
        self.loops -= 1;
    }

    fn if_node(&mut self, n: &IfNode, s: HashSet<String>) -> Option<HashSet<String>> {
        let s = self.expr(&n.cond, s)?;
        let then = self.stmts(&n.then.stmts, Some(s.clone()));
        let els = match &n.els {
            None => Some(s),
            Some((_, Else::Block(b))) => self.stmts(&b.stmts, Some(s)),
            Some((_, Else::If(i))) => self.if_node(i, s),
        };
        if then.is_none() && els.is_none() {
            return None;
        }
        meet(then, els)
    }

    fn try_node(&mut self, t: &TryNode, s: HashSet<String>) -> Option<HashSet<String>> {
        let mut out = self.stmts(&t.body.stmts, Some(s.clone()));
        let mut reached = out.is_some();
        // A `catch` starts where the `try` started: its block may have failed before assigning.
        for c in &t.catches {
            let arm = self.stmts(&c.body.stmts, Some(s.clone()));
            reached |= arm.is_some();
            out = meet(out, arm);
        }
        if reached { out } else { None }
    }

    fn match_node(&mut self, m: &MatchNode, s: HashSet<String>) -> Option<HashSet<String>> {
        let s = self.expr(&m.scrutinee, s)?;
        let mut out = None;
        let mut reached = false;
        for a in &m.arms {
            let arm = match &a.body {
                ArmBody::Expr(e) => self.expr(e, s.clone()),
                ArmBody::Block(b) => self.stmts(&b.stmts, Some(s.clone())),
                ArmBody::Jump(j) => self.stmt(j, s.clone()),
            };
            reached |= arm.is_some();
            out = meet(out, arm);
        }
        if reached { out } else { None }
    }

    /// An expression evaluated on every path that reaches it. Assignments and blocks at its top
    /// count; blocks deeper inside are read only for their jumps.
    fn expr(&mut self, e: &Expr, s: HashSet<String>) -> Option<HashSet<String>> {
        match &e.kind {
            ExprKind::Paren(x) | ExprKind::Run(x) => self.expr(x, s),
            ExprKind::Assign { left, op, right } => {
                let mut s = self.expr(right, s)?;
                if !matches!(op.text(self.src), "&&=" | "||=" | "??=") {
                    self.assign(&mut s, left);
                }
                Some(s)
            }
            ExprKind::Unary { op, arg } | ExprKind::Postfix { op, arg }
                if matches!(op.text(self.src), "++" | "--") =>
            {
                let mut s = s;
                self.assign(&mut s, arg);
                Some(s)
            }
            ExprKind::Try(t) => self.try_node(t, s),
            ExprKind::Match(m) => self.match_node(m, s),
            ExprKind::Scope { body, .. } => self.stmts(&body.stmts, Some(s)),
            ExprKind::Panic { .. } => None,
            _ => {
                self.jumps_in(e, &s);
                Some(s)
            }
        }
    }

    /// Records the jumps out of the generator from blocks nested anywhere in `e`, with the state
    /// before `e`.
    fn jumps_in(&mut self, e: &Expr, s: &HashSet<String>) {
        let mut nested = Vec::new();
        walk_expr(e, &mut |x| {
            if matches!(
                x.kind,
                ExprKind::Match(_) | ExprKind::Try(_) | ExprKind::Scope { .. } | ExprKind::Each(_)
            ) {
                nested.push(x);
            }
        });
        for x in nested {
            match &x.kind {
                ExprKind::Match(m) => {
                    self.match_node(m, s.clone());
                }
                ExprKind::Try(t) => {
                    self.try_node(t, s.clone());
                }
                ExprKind::Scope { body, .. } => {
                    self.stmts(&body.stmts, Some(s.clone()));
                }
                ExprKind::Each(f) => self.in_loop(&f.body, s.clone()),
                _ => {}
            }
        }
    }
}

/// Variables declared outside `blocks` and assigned inside them, in order of first assignment.
fn assigned_outer(src: &str, blocks: &[&[Stmt]]) -> Carry {
    let mut a = Assigned {
        src,
        names: vec![],
        declared: HashSet::new(),
        deferred: 0,
        late: HashSet::new(),
    };
    for b in blocks {
        a.stmts(b);
    }
    let Assigned {
        names,
        declared,
        late,
        ..
    } = a;
    let mut carry = Carry::default();
    for n in names {
        if declared.contains(&n) || n.starts_with('$') {
            continue;
        }
        if late.contains(&n) {
            carry.untyped.push(n);
        } else {
            carry.typed.push(n);
        }
    }
    carry
}

struct Assigned<'s> {
    src: &'s str,
    names: Vec<String>,
    declared: HashSet<String>,
    /// How many `defer` or `release` bodies enclose the code being read.
    deferred: u32,
    /// Names assigned inside such a body.
    late: HashSet<String>,
}

impl Assigned<'_> {
    fn declare(&mut self, p: &Pattern) {
        let mut spans = Vec::new();
        p.bindings(&mut spans);
        for s in spans {
            self.declared.insert(s.text(self.src).to_string());
        }
    }

    fn declare_span(&mut self, s: Span) {
        self.declared.insert(s.text(self.src).to_string());
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Expr(e) | StmtKind::Throw { arg: e, .. } => self.expr(e),
            StmtKind::Return { arg: Some(e), .. } => self.expr(e),
            StmtKind::Var { decls, release, .. } => {
                for d in decls {
                    self.declare(&d.pattern);
                    if let Some(i) = &d.init {
                        self.expr(i);
                    }
                }
                if let Some(r) = release {
                    self.deferred += 1;
                    self.stmt(&r.body);
                    self.deferred -= 1;
                }
            }
            StmtKind::Fn(f) => {
                if let Some(n) = f.name {
                    self.declare_span(n);
                }
            }
            StmtKind::Function(f) => {
                if let Some(n) = f.name {
                    self.declare_span(n);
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
                if let Some(i) = init {
                    self.stmt(i);
                }
                for e in test.iter().chain(update) {
                    self.expr(e);
                }
                self.stmts(&body.stmts);
            }
            StmtKind::While { cond, body, .. } | StmtKind::DoWhile { cond, body, .. } => {
                self.expr(cond);
                self.stmts(&body.stmts);
            }
            StmtKind::Try(t) => self.try_node(t),
            StmtKind::Match(m) => self.match_node(m),
            StmtKind::Scope { body, .. } | StmtKind::Block(body) => self.stmts(&body.stmts),
            StmtKind::Defer { body, .. } => {
                self.deferred += 1;
                self.stmt(body);
                self.deferred -= 1;
            }
            _ => {}
        }
    }

    fn if_node(&mut self, n: &IfNode) {
        self.expr(&n.cond);
        self.stmts(&n.then.stmts);
        match &n.els {
            Some((_, Else::Block(b))) => self.stmts(&b.stmts),
            Some((_, Else::If(i))) => self.if_node(i),
            None => {}
        }
    }

    fn for_of(&mut self, f: &ForOf) {
        self.declare(&f.pattern);
        self.expr(&f.iter);
        self.stmts(&f.body.stmts);
    }

    fn try_node(&mut self, t: &TryNode) {
        self.stmts(&t.body.stmts);
        for c in &t.catches {
            match &c.kind {
                CatchKind::All(name) => self.declare_span(*name),
                CatchKind::Tags { bind, .. } => {
                    if let Some(b) = bind {
                        self.declare(b);
                    }
                }
            }
            self.stmts(&c.body.stmts);
        }
        if let Some((_, b)) = &t.finally {
            self.stmts(&b.stmts);
        }
    }

    fn pats(&mut self, pats: &[Pat]) {
        for p in pats {
            if let Pat::Variant { bind: Some(b), .. } = p {
                self.declare(b);
            }
        }
    }

    fn match_node(&mut self, m: &MatchNode) {
        self.expr(&m.scrutinee);
        for a in &m.arms {
            self.pats(&a.pats);
            match &a.body {
                ArmBody::Expr(e) => self.expr(e),
                body => self.stmts(body.stmts().unwrap_or_default()),
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        let src = self.src;
        let mut targets = Vec::new();
        let mut nested = Vec::new();
        walk_expr(e, &mut |x| match &x.kind {
            ExprKind::Assign { left, .. } if matches!(left.kind, ExprKind::Ident) => {
                targets.push(left.span)
            }
            ExprKind::Unary { op, arg } | ExprKind::Postfix { arg, op }
                if matches!(arg.kind, ExprKind::Ident) && matches!(op.text(src), "++" | "--") =>
            {
                targets.push(arg.span)
            }
            ExprKind::Match(_) | ExprKind::Try(_) | ExprKind::Scope { .. } | ExprKind::Each(_) => {
                nested.push(x)
            }
            _ => {}
        });
        for t in targets {
            let n = t.text(src).to_string();
            if self.deferred > 0 {
                self.late.insert(n.clone());
            }
            if !self.names.contains(&n) {
                self.names.push(n);
            }
        }
        for x in nested {
            match &x.kind {
                ExprKind::Match(m) => {
                    for a in &m.arms {
                        self.pats(&a.pats);
                        match &a.body {
                            ArmBody::Expr(e) => self.expr(e),
                            body => self.stmts(body.stmts().unwrap_or_default()),
                        }
                    }
                }
                ExprKind::Try(t) => self.try_node(t),
                ExprKind::Scope { body, .. } => self.stmts(&body.stmts),
                ExprKind::Each(f) => {
                    self.declare(&f.pattern);
                    self.stmts(&f.body.stmts);
                }
                _ => {}
            }
        }
    }
}

fn escapes_block(b: &Block) -> Escapes {
    escapes_stmts(&b.stmts, 0, false)
}

/// Which of `return`, `break` and `continue` leave the given statements.
fn escapes_stmts(stmts: &[Stmt], loops: u32, any_jump: bool) -> Escapes {
    let mut e = Escapes::default();
    for s in stmts {
        e.merge(escapes_stmt(s, loops, any_jump));
    }
    e
}

fn escapes_stmt(s: &Stmt, loops: u32, any_jump: bool) -> Escapes {
    let mut e = Escapes::default();
    match &s.kind {
        StmtKind::Return { arg, .. } => {
            e.ret = true;
            if let Some(a) = arg {
                e.merge(escapes_expr(a, loops, any_jump));
            }
        }
        StmtKind::Break(_) => e.brk = loops == 0 || any_jump,
        StmtKind::Continue(_) => e.cont = loops == 0 || any_jump,
        StmtKind::Expr(x) | StmtKind::Throw { arg: x, .. } => {
            e.merge(escapes_expr(x, loops, any_jump))
        }
        StmtKind::Var { decls, .. } => {
            for d in decls {
                if let Some(i) = &d.init {
                    e.merge(escapes_expr(i, loops, any_jump));
                }
            }
        }
        StmtKind::If(n) => e.merge(escapes_if(n, loops, any_jump)),
        StmtKind::ForOf(f) => {
            e.merge(escapes_expr(&f.iter, loops, any_jump));
            if f.par.is_none() {
                e.merge(escapes_stmts(&f.body.stmts, loops + 1, any_jump));
            }
        }
        StmtKind::ForC { body, .. }
        | StmtKind::While { body, .. }
        | StmtKind::DoWhile { body, .. } => {
            e.merge(escapes_stmts(&body.stmts, loops + 1, any_jump));
        }
        StmtKind::Try(t) => {
            e.merge(escapes_stmts(&t.body.stmts, loops, any_jump));
            for c in &t.catches {
                e.merge(escapes_stmts(&c.body.stmts, loops, any_jump));
            }
        }
        StmtKind::Match(m) => {
            for a in &m.arms {
                match &a.body {
                    ArmBody::Expr(x) => e.merge(escapes_expr(x, loops, any_jump)),
                    body => e.merge(escapes_stmts(
                        body.stmts().unwrap_or_default(),
                        loops,
                        any_jump,
                    )),
                }
            }
        }
        StmtKind::Scope { body, .. } | StmtKind::Block(body) => {
            e.merge(escapes_stmts(&body.stmts, loops, any_jump))
        }
        _ => {}
    }
    e
}

fn escapes_if(n: &IfNode, loops: u32, any_jump: bool) -> Escapes {
    let mut e = escapes_expr(&n.cond, loops, any_jump);
    e.merge(escapes_stmts(&n.then.stmts, loops, any_jump));
    match &n.els {
        Some((_, Else::Block(b))) => e.merge(escapes_stmts(&b.stmts, loops, any_jump)),
        Some((_, Else::If(i))) => e.merge(escapes_if(i, loops, any_jump)),
        None => {}
    }
    e
}

/// Jumps inside blocks that are part of an expression, such as a `try` used as a value.
fn escapes_expr(x: &Expr, loops: u32, any_jump: bool) -> Escapes {
    let mut e = Escapes::default();
    walk_expr(x, &mut |node| match &node.kind {
        ExprKind::Match(m) => {
            for a in &m.arms {
                if let Some(stmts) = a.body.stmts() {
                    e.merge(escapes_stmts(stmts, loops, any_jump));
                }
            }
        }
        ExprKind::Try(t) => {
            e.merge(escapes_stmts(&t.body.stmts, loops, any_jump));
            for c in &t.catches {
                e.merge(escapes_stmts(&c.body.stmts, loops, any_jump));
            }
        }
        ExprKind::Scope { body, .. } => e.merge(escapes_stmts(&body.stmts, loops, any_jump)),
        ExprKind::Each(f) if f.par.is_none() => {
            e.merge(escapes_stmts(&f.body.stmts, loops + 1, any_jump))
        }
        _ => {}
    });
    e
}

/// Visits `x` and its sub-expressions, without entering functions or statement blocks.
/// Whether `e` holds a `try`, `scope`, `match` or `each` outside a nested function: a block that
/// runs before the statement that contains it.
fn has_block(e: &Expr) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| {
        if matches!(
            x.kind,
            ExprKind::Match(_) | ExprKind::Try(_) | ExprKind::Scope { .. } | ExprKind::Each(_)
        ) {
            found = true;
        }
    });
    found
}

fn walk_expr<'e>(x: &'e Expr, f: &mut dyn FnMut(&'e Expr)) {
    f(x);
    let mut go = |e: &'e Expr| walk_expr(e, f);
    match &x.kind {
        ExprKind::Template(t) => t.exprs.iter().for_each(|(_, e, _)| go(e)),
        ExprKind::TaggedTemplate(tag, t) => {
            go(tag);
            t.exprs.iter().for_each(|(_, e, _)| go(e));
        }
        ExprKind::Array(els) => els.iter().for_each(|el| {
            if let Elem::Expr(e) | Elem::Spread(_, e) = el {
                go(e)
            }
        }),
        ExprKind::Object(props) => props.iter().for_each(|p| match p {
            Prop::KeyValue { value, .. } => go(value),
            Prop::Spread(_, e) => go(e),
            _ => {}
        }),
        ExprKind::Paren(e)
        | ExprKind::Run(e)
        | ExprKind::Await { arg: e, .. }
        | ExprKind::TryMark { arg: e, .. }
        | ExprKind::Unary { arg: e, .. }
        | ExprKind::Postfix { arg: e, .. }
        | ExprKind::TypeOp { expr: e, .. }
        | ExprKind::Is { expr: e, .. } => go(e),
        ExprKind::Member { obj, .. } => go(obj),
        ExprKind::Index { obj, index, .. } => {
            go(obj);
            go(index);
        }
        ExprKind::Call { callee, args, .. } => {
            go(callee);
            args.iter().for_each(|a| go(&a.expr));
        }
        ExprKind::New { callee, args, .. } => {
            go(callee);
            if let Some((a, _)) = args {
                a.iter().for_each(|x| go(&x.expr));
            }
        }
        ExprKind::Binary { left, right, .. } | ExprKind::Assign { left, right, .. } => {
            go(left);
            go(right);
        }
        ExprKind::Variant { arg: Some(a), .. } => go(a),
        ExprKind::Par { args, .. } | ExprKind::Panic { args, .. } => {
            args.iter().for_each(|a| go(&a.expr))
        }
        ExprKind::Cond {
            test, then, els, ..
        } => {
            go(test);
            go(then);
            go(els);
        }
        ExprKind::Match(m) => go(&m.scrutinee),
        ExprKind::Each(fo) => go(&fo.iter),
        _ => {}
    }
}

/// A value assigned to a temporary. An empty array would make the temporary an array of
/// implicit `any`, so it is typed as an array of nothing, which other branches widen.
fn temp_value(e: &Expr, c: Code) -> Code {
    match &e.kind {
        ExprKind::Array(els) if els.is_empty() => c.with_text(" as never[]"),
        _ => c,
    }
}

/// Whether the source in `span` assigns the variable `name`.
fn assigns(src: &str, span: Span, name: &str) -> bool {
    let Ok(toks) = crate::scanner::tokenize(src, span.start as usize, span.end as usize) else {
        return true;
    };
    let text = |t: &crate::scanner::Token| &src[t.start as usize..t.end as usize];
    toks.windows(2).any(|w| {
        let (a, b) = (text(&w[0]), text(&w[1]));
        (a == name
            && (matches!(b, "++" | "--")
                || (b.ends_with('=') && !matches!(b, "==" | "!=" | "<=" | ">="))))
            || (matches!(a, "++" | "--") && b == name)
    })
}

fn contains_signal(x: &Expr) -> bool {
    let mut found = false;
    walk_expr(x, &mut |e| {
        if matches!(e.kind, ExprKind::AwaitSignal) {
            found = true;
        }
    });
    found
}

/// The first place in `x` that runs an effect.
fn find_effect(x: &Expr) -> Option<Span> {
    let mut found = None;
    walk_expr(x, &mut |e| {
        if found.is_none()
            && matches!(
                e.kind,
                ExprKind::Run(_) | ExprKind::Await { .. } | ExprKind::TryMark { .. }
            )
        {
            found = Some(e.span);
        }
    });
    found
}
