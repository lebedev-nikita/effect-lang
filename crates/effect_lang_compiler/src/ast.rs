//! The syntax tree. Every node keeps its source span; types are kept as spans of source text.

/// A half-open range of UTF-8 byte offsets in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(start: u32, end: u32) -> Self {
        Span { start, end }
    }

    pub fn to(self, other: Span) -> Span {
        Span {
            start: self.start,
            end: other.end,
        }
    }

    pub fn text(self, src: &str) -> &str {
        &src[self.start as usize..self.end as usize]
    }
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    /// An identifier or a word such as `this`, `true` or `null`.
    Ident,
    /// A number, string, regular expression or bigint literal.
    Lit,
    Template(Template),
    TaggedTemplate(Box<Expr>, Template),
    Array(Vec<Elem>),
    Object(Vec<Prop>),
    Paren(Box<Expr>),
    Arrow(Box<Func>),
    Function(Box<Func>),
    Fn(Box<FnDef>),
    Member {
        obj: Box<Expr>,
        dot: Span,
        name: Span,
    },
    Index {
        obj: Box<Expr>,
        open: Span,
        index: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        optional: Option<Span>,
        type_args: Option<Span>,
        args: Vec<Arg>,
        parens: Span,
    },
    New {
        kw: Span,
        callee: Box<Expr>,
        type_args: Option<Span>,
        args: Option<(Vec<Arg>, Span)>,
    },
    /// Postfix `!`: runs an effect.
    Run(Box<Expr>),
    Await {
        kw: Span,
        arg: Box<Expr>,
    },
    /// `try` before an expression: turns an exception into `UnknownError`.
    TryMark {
        kw: Span,
        arg: Box<Expr>,
    },
    Unary {
        op: Span,
        arg: Box<Expr>,
    },
    Postfix {
        arg: Box<Expr>,
        op: Span,
    },
    Binary {
        left: Box<Expr>,
        op: Span,
        right: Box<Expr>,
    },
    Assign {
        left: Box<Expr>,
        op: Span,
        right: Box<Expr>,
    },
    /// `x is .A`, `x is not .A | .B`.
    Is {
        expr: Box<Expr>,
        kw: Span,
        not: Option<Span>,
        variants: Vec<VariantRef>,
    },
    TypeOp {
        expr: Box<Expr>,
        kw: Span,
        ty: Span,
    },
    /// `.Name(…)`: the short form of an enum variant.
    Variant {
        dot: Span,
        name: Span,
        arg: Option<Box<Expr>>,
        parens: Span,
    },
    /// `test ? then : els`.
    Cond {
        test: Box<Expr>,
        question: Span,
        then: Box<Expr>,
        colon: Span,
        els: Box<Expr>,
    },
    Match(Box<MatchNode>),
    Try(Box<TryNode>),
    Scope {
        kw: Span,
        body: Block,
    },
    /// `each (const x of xs) [par N] { … }`: a list with one element per iteration.
    Each(Box<ForOf>),
    Par {
        kw: Span,
        args: Vec<Arg>,
        parens: Span,
    },
    Panic {
        kw: Span,
        args: Vec<Arg>,
        parens: Span,
    },
    AwaitSignal,
}

#[derive(Debug, Clone)]
pub struct Template {
    pub span: Span,
    /// The expressions inside `${…}`, with the spans of their `${` and `}`.
    pub exprs: Vec<(Span, Expr, Span)>,
}

#[derive(Debug, Clone)]
pub enum Elem {
    Expr(Expr),
    Spread(Span, Expr),
    Hole(Span),
}

#[derive(Debug, Clone)]
pub struct Arg {
    pub spread: Option<Span>,
    pub expr: Expr,
}

impl Arg {
    pub fn span(&self) -> Span {
        match self.spread {
            Some(s) => s.to(self.expr.span),
            None => self.expr.span,
        }
    }
}

#[derive(Debug, Clone)]
pub enum PropKey {
    Ident(Span),
    Lit(Span),
    Computed(Span, Box<Expr>),
}

impl PropKey {
    pub fn span(&self) -> Span {
        match self {
            PropKey::Ident(s) | PropKey::Lit(s) | PropKey::Computed(s, _) => *s,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Prop {
    KeyValue {
        key: PropKey,
        value: Expr,
    },
    Shorthand(Span),
    Spread(Span, Expr),
    Method {
        span: Span,
        /// `get` or `set`.
        accessor: Option<Span>,
        key: PropKey,
        func: Box<Func>,
    },
}

impl Prop {
    pub fn span(&self) -> Span {
        match self {
            Prop::KeyValue { key, value } => key.span().to(value.span),
            Prop::Shorthand(s) => *s,
            Prop::Spread(s, e) => s.to(e.span),
            Prop::Method { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Pattern {
    Ident(Span),
    Object {
        span: Span,
        props: Vec<PatProp>,
    },
    Array {
        span: Span,
        elems: Vec<Option<PatElem>>,
    },
}

impl Pattern {
    pub fn span(&self) -> Span {
        match self {
            Pattern::Ident(s) => *s,
            Pattern::Object { span, .. } | Pattern::Array { span, .. } => *span,
        }
    }

    /// The names this pattern binds.
    pub fn bindings(&self, out: &mut Vec<Span>) {
        match self {
            Pattern::Ident(s) => out.push(*s),
            Pattern::Object { props, .. } => {
                for p in props {
                    match &p.value {
                        Some(v) => v.bindings(out),
                        None => out.push(p.key.span()),
                    }
                }
            }
            Pattern::Array { elems, .. } => {
                for e in elems.iter().flatten() {
                    e.pattern.bindings(out);
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct PatProp {
    pub rest: Option<Span>,
    pub key: PropKey,
    pub value: Option<Pattern>,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct PatElem {
    pub rest: Option<Span>,
    pub pattern: Pattern,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub span: Span,
    pub rest: Option<Span>,
    pub pattern: Pattern,
    pub optional: Option<Span>,
    pub ty: Option<Span>,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct Params {
    /// Includes the parentheses, unless the parameter list is a single bare identifier.
    pub span: Span,
    pub list: Vec<Param>,
}

#[derive(Debug, Clone)]
pub enum Body {
    Expr(Expr),
    Block(Block),
}

/// An arrow function, a `function` or an object method.
#[derive(Debug, Clone)]
pub struct Func {
    pub span: Span,
    pub name: Option<Span>,
    pub type_params: Option<Span>,
    pub params: Params,
    pub ret: Option<Span>,
    pub body: Body,
}

#[derive(Debug, Clone, Default)]
pub struct Signature {
    pub result: Option<Span>,
    pub throws: Option<Span>,
    pub uses: Option<Span>,
}

/// An `fn` declaration or expression.
#[derive(Debug, Clone)]
pub struct FnDef {
    pub span: Span,
    pub kw: Span,
    pub name: Option<Span>,
    pub type_params: Option<Span>,
    pub params: Params,
    pub sig: Signature,
    pub body: Block,
    /// `.pipe(…)` after the body.
    pub pipe: Option<(Span, Vec<Arg>, Span)>,
}

#[derive(Debug, Clone)]
pub struct Block {
    /// Includes the braces.
    pub span: Span,
    pub stmts: Vec<Stmt>,
}

#[derive(Debug, Clone)]
pub struct IfNode {
    pub span: Span,
    pub kw: Span,
    pub cond: Expr,
    pub then: Block,
    pub els: Option<(Span, Else)>,
}

#[derive(Debug, Clone)]
pub enum Else {
    Block(Block),
    If(Box<IfNode>),
}

#[derive(Debug, Clone)]
pub struct VariantRef {
    pub dot: Span,
    pub name: Span,
}

#[derive(Debug, Clone)]
pub enum Pat {
    Wild(Span),
    Lit(Span),
    Variant {
        var: VariantRef,
        bind: Option<Pattern>,
        span: Span,
    },
}

impl Pat {
    pub fn span(&self) -> Span {
        match self {
            Pat::Wild(s) | Pat::Lit(s) => *s,
            Pat::Variant { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ArmBody {
    Expr(Expr),
    Block(Block),
    /// `throw`, `return`, `break` or `continue` without braces.
    Jump(Box<Stmt>),
}

impl ArmBody {
    /// The statements of a block, or the jump as a list of one.
    pub fn stmts(&self) -> Option<&[Stmt]> {
        match self {
            ArmBody::Expr(_) => None,
            ArmBody::Block(b) => Some(&b.stmts),
            ArmBody::Jump(s) => Some(std::slice::from_ref(s.as_ref())),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Arm {
    pub span: Span,
    pub pats: Vec<Pat>,
    pub body: ArmBody,
}

#[derive(Debug, Clone)]
pub struct MatchNode {
    pub span: Span,
    pub kw: Span,
    pub scrutinee: Expr,
    pub arms: Vec<Arm>,
}

#[derive(Debug, Clone)]
pub enum CatchKind {
    /// `catch .A | .B { … }`, or with a binding `catch (e: .A | .B) { … }`.
    Tags {
        tags: Vec<VariantRef>,
        bind: Option<Pattern>,
    },
    /// `catch (e) { … }`, or `catch { … }` without a binding.
    All(Option<Span>),
}

#[derive(Debug, Clone)]
pub struct Catch {
    pub span: Span,
    pub kw: Span,
    pub kind: CatchKind,
    pub body: Block,
}

#[derive(Debug, Clone)]
pub struct TryNode {
    pub span: Span,
    pub kw: Span,
    pub body: Block,
    pub catches: Vec<Catch>,
    /// Only allowed in plain functions.
    pub finally: Option<(Span, Block)>,
}

#[derive(Debug, Clone)]
pub struct ForOf {
    pub span: Span,
    pub kw: Span,
    pub decl_kw: Span,
    pub pattern: Pattern,
    pub iter: Expr,
    /// From `for` or `each` to the closing parenthesis of the header.
    pub head: Span,
    pub par: Option<(Span, Expr)>,
    pub body: Block,
}

#[derive(Debug, Clone)]
pub struct Decl {
    pub span: Span,
    pub pattern: Pattern,
    pub ty: Option<Span>,
    pub init: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct Release {
    pub kw: Span,
    pub body: Box<Stmt>,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub span: Span,
    pub name: Span,
    pub optional: bool,
    pub ty: FieldTy,
    /// The type as written, before `where`.
    pub ty_span: Span,
    pub checks: Vec<Expr>,
}

/// A type that has a schema.
#[derive(Debug, Clone)]
pub enum FieldTy {
    /// `string`, `number`, `boolean`, `bigint`, `unknown`, `null`, `undefined`, `Date` or `URL`.
    Prim(Span),
    /// A string, number or boolean literal.
    Lit(Span),
    /// The name of a schema-backed declaration.
    Name(Span),
    Array(Box<FieldTy>, Span),
    Union(Vec<FieldTy>, Span),
    /// A type the compiler rejected and reported; it stands for `unknown`.
    Invalid(Span),
}

impl FieldTy {
    pub fn span(&self) -> Span {
        match self {
            FieldTy::Prim(s)
            | FieldTy::Lit(s)
            | FieldTy::Name(s)
            | FieldTy::Array(_, s)
            | FieldTy::Union(_, s)
            | FieldTy::Invalid(s) => *s,
        }
    }

    pub fn names(&self, out: &mut Vec<Span>) {
        match self {
            FieldTy::Name(s) => out.push(*s),
            FieldTy::Array(t, _) => t.names(out),
            FieldTy::Union(ts, _) => ts.iter().for_each(|t| t.names(out)),
            _ => {}
        }
    }
}

#[derive(Debug, Clone)]
pub struct DataDecl {
    pub span: Span,
    pub kw: Span,
    pub name: Span,
    pub fields: Vec<Field>,
    pub getters: Vec<Getter>,
}

/// `get name(): T { … }` in a `struct` or `error`.
#[derive(Debug, Clone)]
pub struct Getter {
    pub span: Span,
    pub name: Span,
    pub ret: Option<Span>,
    pub body: Block,
}

#[derive(Debug, Clone)]
pub struct VariantDecl {
    pub span: Span,
    pub name: Span,
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub span: Span,
    pub kw: Span,
    pub name: Span,
    pub variants: Vec<VariantDecl>,
}

#[derive(Debug, Clone)]
pub struct TypeAlias {
    pub span: Span,
    pub kw: Span,
    pub name: Span,
    pub type_params: Option<Span>,
    pub rhs: Span,
    /// The right side, when it is built only from field types.
    pub field: Option<FieldTy>,
    pub checks: Vec<Expr>,
}

#[derive(Debug, Clone)]
pub struct MethodSig {
    pub span: Span,
    pub kw: Span,
    pub name: Span,
    pub params: Params,
    pub sig: Signature,
}

#[derive(Debug, Clone)]
pub struct ServiceDecl {
    pub span: Span,
    pub kw: Span,
    pub name: Span,
    pub methods: Vec<MethodSig>,
}

#[derive(Debug, Clone)]
pub struct LayerDecl {
    pub span: Span,
    pub kw: Span,
    pub name: Span,
    pub params: Option<Params>,
    pub service: Span,
    pub body: Block,
}

#[derive(Debug, Clone)]
pub struct ImportDecl {
    pub span: Span,
    /// Bound names, and whether each is imported as a type only.
    pub bindings: Vec<(Span, bool)>,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarKind {
    Const,
    Let,
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Expr(Expr),
    Var {
        kw: Span,
        kind: VarKind,
        decls: Vec<Decl>,
        release: Option<Release>,
    },
    Fn(FnDef),
    Function(Func),
    If(IfNode),
    ForOf(ForOf),
    ForC {
        kw: Span,
        head: Span,
        init: Option<Box<Stmt>>,
        test: Option<Expr>,
        /// The update clause, whose expressions are separated by commas.
        update: Vec<Expr>,
        body: Block,
    },
    While {
        kw: Span,
        cond: Expr,
        body: Block,
    },
    DoWhile {
        kw: Span,
        body: Block,
        while_kw: Span,
        cond: Expr,
    },
    Break(Span),
    Continue(Span),
    Return {
        kw: Span,
        arg: Option<Expr>,
    },
    Throw {
        kw: Span,
        arg: Expr,
    },
    Try(TryNode),
    Match(MatchNode),
    Scope {
        kw: Span,
        body: Block,
    },
    Defer {
        kw: Span,
        body: Box<Stmt>,
    },
    Block(Block),
    Import(ImportDecl),
    /// `export` before a declaration.
    Export {
        kw: Span,
        decl: Box<Stmt>,
    },
    /// `export default …`.
    ExportDefault {
        kw: Span,
        expr: Expr,
    },
    /// `export { … }` or `export * from …`, copied as written.
    ExportList,
    TypeAlias(TypeAlias),
    /// An `interface`, copied as written.
    Interface {
        name: Span,
    },
    Struct(DataDecl),
    Enum(EnumDecl),
    Error(DataDecl),
    Service(ServiceDecl),
    Layer(LayerDecl),
}

#[derive(Debug, Clone)]
pub struct Module {
    pub stmts: Vec<Stmt>,
    /// Source that the parser skipped after a syntax error.
    pub skipped: Vec<Span>,
}
