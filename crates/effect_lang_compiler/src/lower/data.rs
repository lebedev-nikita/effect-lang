//! `struct`, `enum`, `error` and schema-backed `type`.

use super::*;

impl<'a> Lowerer<'a> {
    pub(super) fn key(&self, name: &str) -> String {
        if self.key_base.is_empty() {
            name.to_string()
        } else {
            format!("{}/{}", self.key_base, name)
        }
    }

    pub(super) fn export_kw(export: bool) -> &'static str {
        if export { "export " } else { "" }
    }

    pub(super) fn struct_decl(&mut self, d: &DataDecl, is_error: bool, export: bool) -> Code {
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

    pub(super) fn fields_code(&mut self, fields: &[Field]) -> Code {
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

    pub(super) fn schema_of(&mut self, ft: &FieldTy) -> Code {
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

    pub(super) fn schema_ref(&mut self, s: Span) -> Code {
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
    pub(super) fn encoded_type(&mut self, name: &str, ex: &str) -> Code {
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

    pub(super) fn object_type(&self, fields: &[Field], tag: Option<&str>, encoded: bool) -> String {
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

    pub(super) fn ts_type(&self, ft: &FieldTy, encoded: bool) -> String {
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

    pub(super) fn enum_decl(&mut self, d: &EnumDecl, export: bool) -> Code {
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

    pub(super) fn type_alias(&mut self, a: &TypeAlias, export: bool) -> Code {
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
}

pub(super) fn field_names(src: &str, fields: &[Field]) -> Vec<String> {
    let mut spans = Vec::new();
    for f in fields {
        f.ty.names(&mut spans);
    }
    spans.iter().map(|s| s.text(src).to_string()).collect()
}

/// Strongly connected components; returns the component of each node.
pub(super) fn tarjan(edges: &[Vec<usize>]) -> Vec<usize> {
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
