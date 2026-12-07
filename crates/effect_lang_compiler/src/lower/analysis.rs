//! Facts about the syntax tree that the lowering asks for: how statements complete, which jumps
//! leave them, and what expressions contain.

use super::*;

pub(super) fn diverges(s: &Stmt) -> bool {
    match &s.kind {
        StmtKind::Return { .. }
        | StmtKind::Throw { .. }
        | StmtKind::Break(_)
        | StmtKind::Continue(_) => true,
        StmtKind::Expr(e) => matches!(e.kind, ExprKind::Panic { .. }),
        _ => false,
    }
}

pub(super) fn has_defer(stmts: &[Stmt]) -> bool {
    stmts
        .iter()
        .any(|s| matches!(s.kind, StmtKind::Defer { .. }))
}

/// Whether control can run off the end of `stmts` lowered for `Target::Tail`. A `try`, `scope` or
/// block with `defer` that returns passes its returns through, so it ends with `return yield*`.
pub(super) fn tail_completes(stmts: &[Stmt]) -> bool {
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

pub(super) fn if_tail_completes(n: &IfNode) -> bool {
    tail_completes(&n.then.stmts)
        || match &n.els {
            None => true,
            Some((_, Else::Block(b))) => tail_completes(&b.stmts),
            Some((_, Else::If(i))) => if_tail_completes(i),
        }
}

/// A nested generator in tail position with these escapes ends with `return yield*`.
pub(super) fn passes_returns(esc: Escapes) -> bool {
    esc.ret && !esc.brk && !esc.cont
}

pub(super) fn is_value(t: &Target) -> bool {
    matches!(t, Target::Return | Target::Assign(_) | Target::Push(_))
}

/// The target of the statements inside a nested generator that runs for `target`.
pub(super) fn inner_target(target: &Target, wrap: bool) -> Target {
    if is_value(target) {
        Target::Return
    } else if *target == Target::Tail && !wrap {
        Target::Tail
    } else {
        Target::Discard
    }
}

/// Keeps a statement from continuing the previous line, or from being read as a declaration.
pub(super) fn guard_start(c: Code, src: &str) -> Code {
    let text = c.render_text(src);
    if text.starts_with('{') || text.starts_with("function") {
        return Code::text(";(").with(c).with_text(")");
    }
    if text.starts_with(['(', '[', '`', '+', '-', '/']) {
        return Code::text(";").with(c);
    }
    c
}

pub(super) fn escapes_block(b: &Block) -> Escapes {
    escapes_stmts(&b.stmts, 0, false)
}

/// Which of `return`, `break` and `continue` leave the given statements.
pub(super) fn escapes_stmts(stmts: &[Stmt], loops: u32, any_jump: bool) -> Escapes {
    let mut e = Escapes::default();
    for s in stmts {
        e.merge(escapes_stmt(s, loops, any_jump));
    }
    e
}

pub(super) fn escapes_stmt(s: &Stmt, loops: u32, any_jump: bool) -> Escapes {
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

pub(super) fn escapes_if(n: &IfNode, loops: u32, any_jump: bool) -> Escapes {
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
pub(super) fn escapes_expr(x: &Expr, loops: u32, any_jump: bool) -> Escapes {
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

/// Whether `e` holds a `try`, `scope`, `match` or `each` outside a nested function: a block that
/// runs before the statement that contains it.
pub(super) fn has_block(e: &Expr) -> bool {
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

/// Visits `x` and its sub-expressions, without entering functions or statement blocks.
pub(super) fn walk_expr<'e>(x: &'e Expr, f: &mut dyn FnMut(&'e Expr)) {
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
pub(super) fn temp_value(e: &Expr, c: Code) -> Code {
    match &e.kind {
        ExprKind::Array(els) if els.is_empty() => c.with_text(" as never[]"),
        _ => c,
    }
}

/// Whether the source in `span` assigns the variable `name`.
pub(super) fn assigns(src: &str, span: Span, name: &str) -> bool {
    let Ok(toks) = crate::scanner::tokenize(src, span.start as usize, span.end as usize) else {
        return true;
    };
    let text = |t: &crate::scanner::Token| &src[t.start as usize..t.end as usize];
    toks.windows(2).any(|w| {
        let (a, b) = (text(&w[0]), text(&w[1]));
        (a == name
            && (matches!(b, "++" | "--")
                || (b.ends_with('=') && !matches!(b, "===" | "!==" | "==" | "!=" | "<=" | ">="))))
            || (matches!(a, "++" | "--") && b == name)
    })
}

pub(super) fn contains_signal(x: &Expr) -> bool {
    let mut found = false;
    walk_expr(x, &mut |e| {
        if matches!(e.kind, ExprKind::AwaitSignal) {
            found = true;
        }
    });
    found
}

/// The first place in `x` that runs an effect.
pub(super) fn find_effect(x: &Expr) -> Option<Span> {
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

/// The names that `stmts` refer to, at any depth and inside functions too: identifiers and
/// shorthand properties, but not members (`x.name`), keys (`{ name: … }`) or the names that
/// declarations bind.
pub(super) fn references(stmts: &[Stmt], out: &mut Vec<Span>) {
    for s in stmts {
        stmt_references(s, out);
    }
}

fn stmt_references(s: &Stmt, out: &mut Vec<Span>) {
    match &s.kind {
        StmtKind::Expr(e)
        | StmtKind::Throw { arg: e, .. }
        | StmtKind::Return { arg: Some(e), .. }
        | StmtKind::ExportDefault { expr: e, .. } => expr_references(e, out),
        StmtKind::Var { decls, release, .. } => {
            for d in decls {
                pattern_references(&d.pattern, out);
                if let Some(i) = &d.init {
                    expr_references(i, out);
                }
            }
            if let Some(r) = release {
                stmt_references(&r.body, out);
            }
        }
        StmtKind::Fn(f) => fn_references(f, out),
        StmtKind::Function(f) => func_references(f, out),
        StmtKind::If(n) => if_references(n, out),
        StmtKind::ForOf(f) => {
            expr_references(&f.iter, out);
            for_of_references(f, out);
        }
        StmtKind::ForC {
            init,
            test,
            update,
            body,
            ..
        } => {
            if let Some(i) = init {
                stmt_references(i, out);
            }
            for e in test.iter().chain(update) {
                expr_references(e, out);
            }
            references(&body.stmts, out);
        }
        StmtKind::While { cond, body, .. } | StmtKind::DoWhile { cond, body, .. } => {
            expr_references(cond, out);
            references(&body.stmts, out);
        }
        StmtKind::Try(t) => try_references(t, out),
        StmtKind::Match(m) => {
            expr_references(&m.scrutinee, out);
            arm_references(m, out);
        }
        StmtKind::Scope { body, .. } | StmtKind::Block(body) => references(&body.stmts, out),
        StmtKind::Defer { body, .. } => stmt_references(body, out),
        StmtKind::Export { decl, .. } => stmt_references(decl, out),
        _ => {}
    }
}

fn expr_references(e: &Expr, out: &mut Vec<Span>) {
    walk_expr(e, &mut |x| match &x.kind {
        ExprKind::Ident => out.push(x.span),
        ExprKind::Object(props) => {
            for p in props {
                match p {
                    Prop::Shorthand(s) => out.push(*s),
                    Prop::KeyValue {
                        key: PropKey::Computed(_, k),
                        ..
                    } => expr_references(k, out),
                    Prop::Method { key, func, .. } => {
                        if let PropKey::Computed(_, k) = key {
                            expr_references(k, out);
                        }
                        func_references(func, out);
                    }
                    _ => {}
                }
            }
        }
        ExprKind::Arrow(f) | ExprKind::Function(f) => func_references(f, out),
        ExprKind::Fn(f) => fn_references(f, out),
        ExprKind::Match(m) => arm_references(m, out),
        ExprKind::Try(t) => try_references(t, out),
        ExprKind::Scope { body, .. } => references(&body.stmts, out),
        ExprKind::Each(f) => for_of_references(f, out),
        _ => {}
    });
}

fn pattern_references(p: &Pattern, out: &mut Vec<Span>) {
    match p {
        Pattern::Ident(_) => {}
        Pattern::Object { props, .. } => {
            for prop in props {
                if let PropKey::Computed(_, k) = &prop.key {
                    expr_references(k, out);
                }
                if let Some(v) = &prop.value {
                    pattern_references(v, out);
                }
                if let Some(d) = &prop.default {
                    expr_references(d, out);
                }
            }
        }
        Pattern::Array { elems, .. } => {
            for el in elems.iter().flatten() {
                pattern_references(&el.pattern, out);
                if let Some(d) = &el.default {
                    expr_references(d, out);
                }
            }
        }
    }
}

fn params_references(params: &Params, out: &mut Vec<Span>) {
    for p in &params.list {
        pattern_references(&p.pattern, out);
        if let Some(d) = &p.default {
            expr_references(d, out);
        }
    }
}

fn func_references(f: &Func, out: &mut Vec<Span>) {
    params_references(&f.params, out);
    match &f.body {
        Body::Expr(e) => expr_references(e, out),
        Body::Block(b) => references(&b.stmts, out),
    }
}

fn fn_references(f: &FnDef, out: &mut Vec<Span>) {
    params_references(&f.params, out);
    references(&f.body.stmts, out);
    if let Some((_, args, _)) = &f.pipe {
        for a in args {
            expr_references(&a.expr, out);
        }
    }
}

fn if_references(n: &IfNode, out: &mut Vec<Span>) {
    expr_references(&n.cond, out);
    references(&n.then.stmts, out);
    match &n.els {
        Some((_, Else::Block(b))) => references(&b.stmts, out),
        Some((_, Else::If(i))) => if_references(i, out),
        None => {}
    }
}

/// The parts of a `for … of` or `each` after its list.
fn for_of_references(f: &ForOf, out: &mut Vec<Span>) {
    pattern_references(&f.pattern, out);
    if let Some((_, limit)) = &f.par {
        expr_references(limit, out);
    }
    references(&f.body.stmts, out);
}

fn try_references(t: &TryNode, out: &mut Vec<Span>) {
    references(&t.body.stmts, out);
    for c in &t.catches {
        if let CatchKind::Tags { bind: Some(b), .. } = &c.kind {
            pattern_references(b, out);
        }
        references(&c.body.stmts, out);
    }
    if let Some((_, b)) = &t.finally {
        references(&b.stmts, out);
    }
}

/// The arms of a `match`, after its subject.
fn arm_references(m: &MatchNode, out: &mut Vec<Span>) {
    for a in &m.arms {
        for p in &a.pats {
            if let Pat::Variant { bind: Some(b), .. } = p {
                pattern_references(b, out);
            }
        }
        match &a.body {
            ArmBody::Expr(e) => expr_references(e, out),
            body => references(body.stmts().unwrap_or_default(), out),
        }
    }
}
