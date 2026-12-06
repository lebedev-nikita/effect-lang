//! Prints code that the parser keeps as source text: types, interfaces, imports and exports.
//!
//! The tokens are grouped by brackets. Spaces between tokens follow fixed rules, and a bracket
//! with a list inside breaks into one item per line when it does not fit.

use super::doc::*;
use super::print::{Printer, normalize_string};
use crate::ast::Span;
use crate::cat;
use crate::scanner::{Token, TokenKind, tokenize};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TokCtx {
    /// A type: object types separate members with `;`.
    Type,
    /// An interface: like a type, and its body always breaks.
    Interface,
    /// An import or export list: braces separate names with `,`.
    List,
    /// The type arguments of a call: `<A, B>`.
    TypeArgs,
}

/// What a bracket holds, for whether it breaks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Holds {
    /// Type parameters of a declaration, or parameters: they break even with one item.
    Params,
    /// Type arguments: they break only with several, and never get a trailing comma.
    Args,
    Other,
}

enum Node {
    Tok(Token),
    Br {
        open: Token,
        close: Token,
        kids: Vec<Node>,
    },
}

impl Node {
    fn first(&self) -> Token {
        match self {
            Node::Tok(t) => *t,
            Node::Br { open, .. } => *open,
        }
    }

    fn last(&self) -> Token {
        match self {
            Node::Tok(t) => *t,
            Node::Br { close, .. } => *close,
        }
    }
}

fn closer(text: &str) -> Option<&'static str> {
    match text {
        "(" => Some(")"),
        "[" => Some("]"),
        "{" => Some("}"),
        "<" => Some(">"),
        _ => None,
    }
}

fn build(src: &str, toks: &[Token], i: &mut usize, close: Option<&str>) -> Option<Vec<Node>> {
    let text = |t: &Token| &src[t.start as usize..t.end as usize];
    let mut out = Vec::new();
    while *i < toks.len() {
        let t = toks[*i];
        if close == Some(text(&t)) {
            return Some(out);
        }
        if t.kind == TokenKind::Punct
            && let Some(c) = closer(text(&t))
        {
            *i += 1;
            let kids = build(src, toks, i, Some(c))?;
            let ct = *toks.get(*i)?;
            *i += 1;
            out.push(Node::Br {
                open: t,
                close: ct,
                kids,
            });
        } else if t.kind == TokenKind::Punct && matches!(text(&t), ")" | "]" | "}" | ">") {
            return None;
        } else {
            out.push(Node::Tok(t));
            *i += 1;
        }
    }
    if close.is_some() { None } else { Some(out) }
}

/// Words after which a bracket is preceded by a space: `keyof (A | B)`, `new () => T`.
const TYPE_KEYWORDS: &[&str] = &[
    "keyof",
    "typeof",
    "readonly",
    "unique",
    "infer",
    "extends",
    "in",
    "is",
    "asserts",
    "as",
    "satisfies",
    "new",
    "of",
    "from",
    "abstract",
    "export",
    "type",
    "with",
];

#[derive(Default)]
struct SpaceState {
    /// `extends` seen and not yet matched by the `?` of a conditional type.
    extends: usize,
    /// Conditional `?` seen and not yet matched by its `:`.
    cond: usize,
    /// The last `?` marked an optional member or parameter.
    optional: bool,
}

impl Printer<'_> {
    fn tok_text(&self, t: Token) -> &str {
        &self.src[t.start as usize..t.end as usize]
    }

    pub fn tokens_doc(&mut self, span: Span, ctx: TokCtx) -> Doc {
        let Ok(toks) = tokenize(self.src, span.start as usize, span.end as usize) else {
            return self.verbatim(span);
        };
        let toks: Vec<Token> = toks
            .into_iter()
            .filter(|t| t.kind != TokenKind::Eof)
            .collect();
        let mut i = 0;
        let Some(nodes) = build(self.src, &toks, &mut i, None) else {
            return self.verbatim(span);
        };
        let mut body = ctx == TokCtx::Interface;
        self.seq(&nodes, ctx, &mut body)
    }

    /// The spans of the members of a top-level union, or the whole span.
    pub fn union_members(&self, span: Span) -> Vec<Span> {
        let Ok(toks) = tokenize(self.src, span.start as usize, span.end as usize) else {
            return vec![span];
        };
        let toks: Vec<Token> = toks
            .into_iter()
            .filter(|t| t.kind != TokenKind::Eof)
            .collect();
        let mut i = 0;
        let Some(nodes) = build(self.src, &toks, &mut i, None) else {
            return vec![span];
        };
        let mut members = Vec::new();
        let mut cur: Option<(u32, u32)> = None;
        for n in &nodes {
            if let Node::Tok(t) = n
                && self.tok_text(*t) == "|"
            {
                if let Some((s, e)) = cur.take() {
                    members.push(Span::new(s, e));
                }
                continue;
            }
            let (s, e) = (n.first().start, n.last().end);
            cur = Some(match cur {
                Some((cs, _)) => (cs, e),
                None => (s, e),
            });
        }
        if let Some((s, e)) = cur {
            members.push(Span::new(s, e));
        }
        if members.len() < 2 {
            vec![span]
        } else {
            members
        }
    }

    fn seq(&mut self, nodes: &[Node], ctx: TokCtx, interface_body: &mut bool) -> Doc {
        let top = *interface_body;
        let mut parts = Vec::new();
        let mut st = SpaceState::default();
        for (k, n) in nodes.iter().enumerate() {
            if k > 0 && self.space_before(&nodes[k - 1], n, nodes.get(k + 1), &mut st) {
                parts.push(Doc::from(" "));
            }
            if let Node::Tok(t) = n
                && self.tok_text(*t) == "extends"
            {
                st.extends += 1;
            }
            let holds = match n {
                Node::Br { open, .. } => match self.tok_text(*open) {
                    "<" if k == 0 && ctx == TokCtx::TypeArgs => Holds::Args,
                    "<" if k == 0 || (ctx == TokCtx::Interface && k == 2 && top) => Holds::Params,
                    "<" => Holds::Args,
                    "(" if nodes
                        .get(k + 1)
                        .is_some_and(|x| matches!(self.tok_text(x.first()), "=>" | ":")) =>
                    {
                        Holds::Params
                    }
                    _ => Holds::Other,
                },
                Node::Tok(_) => Holds::Other,
            };
            parts.push(self.node(n, ctx, interface_body, holds));
        }
        concat(parts)
    }

    fn space_before(
        &self,
        prev: &Node,
        cur: &Node,
        next: Option<&Node>,
        st: &mut SpaceState,
    ) -> bool {
        let a_tok = prev.last();
        let a = self.tok_text(a_tok);
        let a_close = matches!(prev, Node::Br { .. });
        let b = self.tok_text(cur.first());
        let b_open = matches!(cur, Node::Br { .. });
        if !b_open && b == "?" {
            let next_text = next.map(|n| self.tok_text(n.first()));
            let optional = match next_text {
                None => true,
                Some(":" | ")" | "," | "]" | ";" | "=") => true,
                Some("(") => st.extends == 0,
                _ => false,
            };
            st.optional = optional;
            if !optional {
                st.cond += 1;
                st.extends = st.extends.saturating_sub(1);
            }
            return !optional;
        }
        if !b_open && b == ":" {
            if st.cond > 0 {
                st.cond -= 1;
                return true;
            }
            return false;
        }
        if !b_open && matches!(b, "," | ";" | "." | "?.") {
            return false;
        }
        if !a_close && a == "?" {
            return !st.optional;
        }
        if !a_close && matches!(a, "." | "?." | "..." | "-" | "+" | "@" | "#") {
            return false;
        }
        if b_open && b != "{" {
            let word = matches!(
                a_tok.kind,
                TokenKind::Ident | TokenKind::Number | TokenKind::String | TokenKind::Template
            ) && !TYPE_KEYWORDS.contains(&a);
            return !(word || a_close);
        }
        true
    }

    fn node(&mut self, n: &Node, ctx: TokCtx, interface_body: &mut bool, holds: Holds) -> Doc {
        match n {
            Node::Tok(t) => match t.kind {
                TokenKind::String => {
                    Doc::from(normalize_string(self.tok_text(*t), self.opts.single_quote))
                }
                _ => Doc::from(self.tok_text(*t).to_string()),
            },
            Node::Br { open, close, kids } => {
                let broken = std::mem::take(interface_body) && self.tok_text(*open) == "{";
                let inner = if ctx == TokCtx::TypeArgs {
                    TokCtx::Type
                } else {
                    ctx
                };
                self.bracket(*open, *close, kids, inner, broken, holds)
            }
        }
    }

    /// Splits the contents of a bracket into items at `,` and `;`, and inside braces also at
    /// line breaks between members.
    fn items<'n>(&self, kids: &'n [Node], braces: bool) -> (Vec<&'n [Node]>, bool) {
        let mut items = Vec::new();
        let mut start = 0;
        let mut has_sep = false;
        for (k, n) in kids.iter().enumerate() {
            if let Node::Tok(t) = n
                && matches!(self.tok_text(*t), "," | ";")
            {
                has_sep = true;
                if start < k {
                    items.push(&kids[start..k]);
                }
                start = k + 1;
                continue;
            }
            if braces && k > start && n.first().nl {
                let prev = self.tok_text(kids[k - 1].last());
                let cur = self.tok_text(n.first());
                let continues = matches!(
                    prev,
                    "|" | "&"
                        | ":"
                        | "=>"
                        | "="
                        | "?"
                        | "extends"
                        | "keyof"
                        | "typeof"
                        | "."
                        | "readonly"
                ) || matches!(cur, "|" | "&" | "?" | ":" | "=>" | "." | "extends");
                if !continues {
                    items.push(&kids[start..k]);
                    start = k;
                }
            }
        }
        if start < kids.len() {
            items.push(&kids[start..]);
        }
        (items, has_sep)
    }

    fn bracket(
        &mut self,
        open: Token,
        close: Token,
        kids: &[Node],
        ctx: TokCtx,
        broken: bool,
        holds: Holds,
    ) -> Doc {
        let o = self.tok_text(open).to_string();
        let c = self.tok_text(close).to_string();
        let inner = Span::new(open.end, close.start);
        let braces = o == "{";
        let (items, has_sep) = self.items(kids, braces);
        if !braces && !has_sep && holds != Holds::Params {
            let mut none = false;
            let d = self.seq(kids, ctx, &mut none);
            return cat![o, d, c];
        }
        if items.is_empty() {
            let mut none = false;
            let d = self.seq(kids, ctx, &mut none);
            return cat![o, d, c];
        }
        let last_rest = items
            .last()
            .is_some_and(|it| self.tok_text(it[0].first()) == "...");
        let preserve = braces
            && ctx != TokCtx::List
            && self.newline_between(open.end, items[0][0].first().start);
        let mut docs = Vec::new();
        for it in &items {
            let span = Span::new(it[0].first().start, it[it.len() - 1].last().end);
            let mut none = false;
            let d = self.seq(it, ctx, &mut none);
            docs.push((span, d));
        }
        let (attached, dangling) = self.attach(docs, inner);
        // An import or export of a single name never breaks, as in Prettier.
        if braces && ctx == TokCtx::List && attached.len() == 1 && dangling.is_empty() {
            let d = attached.into_iter().next().unwrap().doc;
            return cat!["{ ", d, " }"];
        }
        if braces && ctx != TokCtx::List {
            let semi = if self.opts.semi { ";" } else { "" };
            let mut body =
                self.join_sep(attached, if_break(Doc::from(semi), Doc::from(";")), line());
            body = cat![body, if_break(Doc::from(semi), NIL)];
            for d in dangling {
                body = cat![body, hardline(), d];
            }
            return group_broken(
                cat!["{", indent(cat![line(), body]), line(), "}"],
                broken || preserve,
            );
        }
        let trailing = if last_rest || holds == Holds::Args {
            NIL
        } else {
            self.trailing_comma(braces || o == "[")
        };
        let edge = if braces { line() } else { softline() };
        self.bracket_list(&o, &c, attached, dangling, trailing, edge, broken)
    }
}
