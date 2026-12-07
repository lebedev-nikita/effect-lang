//! Turns the syntax tree into TypeScript that uses Effect 4.
//!
//! Expressions, identifiers and types are copied from the source wherever possible, so that the
//! span map lets the editor work on the original text. Only keywords and structure are rewritten.
//!
//! The modules follow the sections of `docs/spec.md`. `module` analyzes the whole file before
//! lowering and writes the definitions the output starts with; `analysis` answers questions about
//! the syntax tree that several modules ask.

mod analysis;
mod blocks;
mod control;
mod data;
mod expressions;
mod functions;
mod module;
mod services;
mod statements;

use analysis::*;
use blocks::*;
use data::*;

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
    none: bool,
    run: bool,
    tag: bool,
    drop: bool,
    is: bool,
    panic: bool,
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
}

impl Frame {
    fn new(kind: FrameKind) -> Self {
        Frame {
            kind,
            loops: 0,
            result_ty: None,
            scope_var: None,
            continue_labels: Vec::new(),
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
    /// The values that the module's own declarations bind, other than schema-backed types.
    declared: HashSet<String>,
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
    /// The statements of the `fn` body being lowered, where `defer` may stand.
    fn_body: Option<(u32, u32)>,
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
        declared: HashSet::new(),
        services: HashMap::new(),
        aliases_with_schema: HashSet::new(),
        current_data: None,
        in_await: false,
        in_marker: false,
        key_base: opts.key_base.clone(),
        scope_body: None,
        fn_body: None,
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
}
