//! A document of text and possible line breaks, and the printer that fits it into a line width.
//!
//! This is Wadler's algorithm in the form Prettier uses: a group is printed on one line if it fits,
//! and otherwise its lines break. A conditional group tries several layouts in order.

use std::collections::HashMap;

pub type GroupId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// A space, or a line break.
    Normal,
    /// Nothing, or a line break.
    Soft,
    /// Always a line break, which also breaks every enclosing group.
    Hard,
    /// Always a line break, without indentation.
    Literal,
}

#[derive(Debug, Clone)]
pub enum Doc {
    /// Text. It may contain line breaks only when it comes from a template literal or a comment
    /// that is printed as written.
    Text(String),
    Concat(Vec<Doc>),
    Indent(Box<Doc>),
    /// Lines inside are indented by this many more spaces.
    Align(usize, Box<Doc>),
    Group(Box<Group>),
    /// The first document when the group (or the enclosing one) breaks, the second otherwise.
    IfBreak(Box<Doc>, Box<Doc>, Option<GroupId>),
    /// Indented when the given group breaks.
    IndentIfBreak(Box<Doc>, GroupId),
    Line(LineKind),
    /// Printed at the end of the line, before the next line break: trailing comments.
    LineSuffix(Box<Doc>),
    /// Breaks every enclosing group.
    BreakParent,
    /// Contents and separators in turn: a separator breaks only when the next contents do not fit
    /// on the line, as for an array of numbers.
    Fill(Vec<Doc>),
    /// Contents whose groups decide for themselves whether they fit, also inside a group printed
    /// flat: an expression inside a template literal, which can follow a line break of the
    /// template's text, where Prettier breaks the enclosing groups. With `true`, the groups fit
    /// as if the line had no end, so that they break only for the line breaks they must have.
    Interpolation(Box<Doc>, bool),
    /// Contents indented from the start of the line instead of from the enclosing indentation.
    Root(Box<Doc>),
}

#[derive(Debug, Clone)]
pub struct Group {
    pub contents: Doc,
    pub broken: bool,
    pub id: Option<GroupId>,
    /// Layouts to try in order when the contents do not fit on one line. Empty for a plain group.
    pub states: Vec<Doc>,
}

pub const NIL: Doc = Doc::Concat(Vec::new());

impl From<&str> for Doc {
    fn from(s: &str) -> Doc {
        Doc::Text(s.to_string())
    }
}

impl From<String> for Doc {
    fn from(s: String) -> Doc {
        Doc::Text(s)
    }
}

/// Concatenates documents and string slices.
#[macro_export]
macro_rules! cat {
    ($($d:expr),* $(,)?) => {
        $crate::format::doc::Doc::Concat(vec![$($crate::format::doc::Doc::from($d)),*])
    };
}

pub fn concat(docs: Vec<Doc>) -> Doc {
    Doc::Concat(docs)
}

pub fn indent(d: Doc) -> Doc {
    Doc::Indent(Box::new(d))
}

pub fn align(n: usize, d: Doc) -> Doc {
    Doc::Align(n, Box::new(d))
}

/// The document as it prints on one line: line breaks become spaces or nothing, and groups
/// never break. Hard line breaks stay.
pub fn remove_lines(d: &Doc) -> Doc {
    match d {
        Doc::Line(LineKind::Normal) => Doc::from(" "),
        Doc::Line(LineKind::Soft) => NIL,
        Doc::Text(_) | Doc::Line(_) | Doc::BreakParent => d.clone(),
        Doc::Concat(v) | Doc::Fill(v) => Doc::Concat(v.iter().map(remove_lines).collect()),
        Doc::Indent(x) | Doc::Align(_, x) | Doc::IndentIfBreak(x, _) => remove_lines(x),
        Doc::Group(g) => remove_lines(&g.contents),
        Doc::IfBreak(_, f, _) => remove_lines(f),
        Doc::LineSuffix(x) => Doc::LineSuffix(Box::new(remove_lines(x))),
        Doc::Interpolation(x, u) => Doc::Interpolation(Box::new(remove_lines(x)), *u),
        Doc::Root(x) => Doc::Root(Box::new(remove_lines(x))),
    }
}

pub fn group(d: Doc) -> Doc {
    Doc::Group(Box::new(Group {
        contents: d,
        broken: false,
        id: None,
        states: Vec::new(),
    }))
}

pub fn group_broken(d: Doc, broken: bool) -> Doc {
    Doc::Group(Box::new(Group {
        contents: d,
        broken,
        id: None,
        states: Vec::new(),
    }))
}

pub fn group_with_id(d: Doc, id: GroupId) -> Doc {
    Doc::Group(Box::new(Group {
        contents: d,
        broken: false,
        id: Some(id),
        states: Vec::new(),
    }))
}

/// Tries each layout in order; the last is used, broken, when none fits.
pub fn conditional_group(states: Vec<Doc>) -> Doc {
    Doc::Group(Box::new(Group {
        contents: states[0].clone(),
        broken: false,
        id: None,
        states,
    }))
}

pub fn if_break(broken: Doc, flat: Doc) -> Doc {
    Doc::IfBreak(Box::new(broken), Box::new(flat), None)
}

pub fn indent_if_break(d: Doc, id: GroupId) -> Doc {
    Doc::IndentIfBreak(Box::new(d), id)
}

pub fn line() -> Doc {
    Doc::Line(LineKind::Normal)
}

pub fn softline() -> Doc {
    Doc::Line(LineKind::Soft)
}

pub fn hardline() -> Doc {
    Doc::Line(LineKind::Hard)
}

pub fn literalline() -> Doc {
    Doc::Line(LineKind::Literal)
}

pub fn line_suffix(d: Doc) -> Doc {
    Doc::LineSuffix(Box::new(d))
}

pub fn join(sep: Doc, docs: Vec<Doc>) -> Doc {
    let mut out = Vec::with_capacity(docs.len() * 2);
    for (i, d) in docs.into_iter().enumerate() {
        if i > 0 {
            out.push(sep.clone());
        }
        out.push(d);
    }
    Doc::Concat(out)
}

/// Whether the document always contains a line break.
pub fn will_break(d: &Doc) -> bool {
    match d {
        Doc::Text(_) => false,
        Doc::Concat(v) | Doc::Fill(v) => v.iter().any(will_break),
        Doc::Indent(d)
        | Doc::Align(_, d)
        | Doc::IndentIfBreak(d, _)
        | Doc::Interpolation(d, _)
        | Doc::Root(d) => will_break(d),
        Doc::Group(g) => g.broken || will_break(&g.contents),
        Doc::IfBreak(b, f, _) => will_break(b) || will_break(f),
        Doc::Line(k) => matches!(k, LineKind::Hard | LineKind::Literal),
        Doc::LineSuffix(_) => false,
        Doc::BreakParent => true,
    }
}

/// Marks every group that contains a forced line break as broken. A conditional group is not
/// marked: its layouts decide for themselves.
pub fn propagate_breaks(d: &mut Doc) -> bool {
    match d {
        Doc::Text(_) | Doc::Line(LineKind::Normal | LineKind::Soft) => false,
        Doc::Line(_) | Doc::BreakParent => true,
        Doc::Concat(v) | Doc::Fill(v) => {
            let mut any = false;
            for x in v {
                any |= propagate_breaks(x);
            }
            any
        }
        Doc::Indent(d)
        | Doc::Align(_, d)
        | Doc::IndentIfBreak(d, _)
        | Doc::Interpolation(d, _)
        | Doc::Root(d) => propagate_breaks(d),
        Doc::IfBreak(b, f, _) => {
            let a = propagate_breaks(b);
            let c = propagate_breaks(f);
            a || c
        }
        Doc::LineSuffix(d) => {
            propagate_breaks(d);
            false
        }
        Doc::Group(g) => {
            if g.states.is_empty() {
                let inner = propagate_breaks(&mut g.contents);
                g.broken |= inner;
                g.broken
            } else {
                for s in &mut g.states {
                    propagate_breaks(s);
                }
                g.contents = g.states[0].clone();
                g.broken
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Break,
    Flat,
}

/// Indentation: whole levels, then spaces of alignment.
#[derive(Clone, Copy, Default)]
struct Ind {
    level: usize,
    align: usize,
}

impl Ind {
    fn deeper(self) -> Ind {
        Ind {
            level: self.level + 1,
            ..self
        }
    }
}

#[derive(Clone, Copy)]
struct Cmd<'d> {
    ind: Ind,
    mode: Mode,
    doc: &'d Doc,
    /// For a fill, the index of the first part still to print.
    from: usize,
    /// Inside an unbounded [`Doc::Interpolation`].
    unbounded: bool,
}

impl<'d> Cmd<'d> {
    /// A command for a part of this one's document.
    fn child(self, ind: Ind, mode: Mode, doc: &'d Doc) -> Cmd<'d> {
        Cmd {
            ind,
            mode,
            doc,
            from: 0,
            unbounded: self.unbounded,
        }
    }
}

pub struct Layout {
    pub width: usize,
    pub use_tabs: bool,
    pub tab_width: usize,
}

fn text_width(s: &str) -> usize {
    s.chars().count()
}

/// Prints `doc` into lines no wider than `layout.width` where possible.
pub fn print(doc: &Doc, layout: &Layout) -> String {
    let mut out = String::new();
    let mut pos: usize = 0;
    let mut cmds: Vec<Cmd> = vec![Cmd {
        ind: Ind::default(),
        mode: Mode::Break,
        doc,
        from: 0,
        unbounded: false,
    }];
    let mut suffixes: Vec<Cmd> = Vec::new();
    let mut modes: HashMap<GroupId, Mode> = HashMap::new();
    let mut remeasure = false;

    while let Some(cmd) = cmds.pop() {
        let Cmd {
            ind,
            mode,
            doc,
            from,
            unbounded,
        } = cmd;
        // The room left on the line, for groups to fit in.
        let rem = if unbounded {
            isize::MAX
        } else {
            layout.width as isize - pos as isize
        };
        match doc {
            Doc::Text(s) => {
                out.push_str(s);
                pos = match s.rfind('\n') {
                    Some(i) => text_width(&s[i + 1..]),
                    None => pos + text_width(s),
                };
            }
            Doc::Concat(v) => {
                for d in v.iter().rev() {
                    cmds.push(cmd.child(ind, mode, d));
                }
            }
            Doc::Align(n, d) => cmds.push(cmd.child(
                Ind {
                    align: ind.align + n,
                    ..ind
                },
                mode,
                d,
            )),
            Doc::Indent(d) => cmds.push(cmd.child(ind.deeper(), mode, d)),
            Doc::IndentIfBreak(d, id) => {
                let broken = modes.get(id) == Some(&Mode::Break);
                cmds.push(cmd.child(if broken { ind.deeper() } else { ind }, mode, d));
            }
            Doc::Interpolation(d, u) => cmds.push(Cmd {
                unbounded: unbounded || *u,
                ..cmd.child(ind, Mode::Break, d)
            }),
            Doc::Root(d) => cmds.push(cmd.child(Ind::default(), mode, d)),
            Doc::Group(g) => {
                let pushed = if mode == Mode::Flat && !remeasure {
                    cmd.child(
                        ind,
                        if g.broken { Mode::Break } else { Mode::Flat },
                        &g.contents,
                    )
                } else {
                    remeasure = false;
                    let flat = cmd.child(ind, Mode::Flat, &g.contents);
                    if !g.broken && fits(flat, &cmds, rem, &modes, false) {
                        flat
                    } else if g.states.is_empty() {
                        cmd.child(ind, Mode::Break, &g.contents)
                    } else {
                        let most = cmd.child(ind, Mode::Break, g.states.last().unwrap());
                        if g.broken {
                            most
                        } else {
                            g.states[1..]
                                .iter()
                                .map(|s| cmd.child(ind, Mode::Flat, s))
                                .find(|c| fits(*c, &cmds, rem, &modes, false))
                                .unwrap_or(most)
                        }
                    }
                };
                if let Some(id) = g.id {
                    modes.insert(id, pushed.mode);
                }
                cmds.push(pushed);
            }
            Doc::IfBreak(b, f, id) => {
                let m = id.and_then(|id| modes.get(&id).copied()).unwrap_or(mode);
                cmds.push(cmd.child(ind, mode, if m == Mode::Break { b } else { f }));
            }
            Doc::LineSuffix(d) => suffixes.push(cmd.child(ind, mode, d)),
            Doc::BreakParent => {}
            Doc::Fill(parts) => {
                let parts = &parts[from..];
                let at = |ind: Ind, doc, mode| cmd.child(ind, mode, doc);
                let Some(content) = parts.first() else {
                    continue;
                };
                let content_fits = fits(at(ind, content, Mode::Flat), &[], rem, &modes, true);
                let content_cmd = at(
                    ind,
                    content,
                    if content_fits {
                        Mode::Flat
                    } else {
                        Mode::Break
                    },
                );
                let Some(sep) = parts.get(1) else {
                    cmds.push(content_cmd);
                    continue;
                };
                if parts.len() == 2 {
                    cmds.push(at(ind, sep, content_cmd.mode));
                    cmds.push(content_cmd);
                    continue;
                }
                let pair = Doc::Concat(vec![content.clone(), sep.clone(), parts[2].clone()]);
                let pair_fits = fits(
                    Cmd {
                        ind,
                        mode: Mode::Flat,
                        doc: &pair,
                        from: 0,
                        unbounded,
                    },
                    &[],
                    rem,
                    &modes,
                    true,
                );
                cmds.push(Cmd {
                    from: from + 2,
                    ..cmd
                });
                cmds.push(at(
                    ind,
                    sep,
                    if pair_fits { Mode::Flat } else { Mode::Break },
                ));
                cmds.push(content_cmd);
            }
            Doc::Line(kind) => {
                if mode == Mode::Flat && matches!(kind, LineKind::Normal | LineKind::Soft) {
                    if *kind == LineKind::Normal {
                        out.push(' ');
                        pos += 1;
                    }
                    continue;
                }
                if mode == Mode::Flat {
                    remeasure = true;
                }
                if !suffixes.is_empty() {
                    cmds.push(cmd);
                    cmds.extend(suffixes.drain(..).rev());
                    continue;
                }
                while out.ends_with(' ') || out.ends_with('\t') {
                    out.pop();
                }
                out.push('\n');
                if *kind == LineKind::Literal {
                    pos = 0;
                } else {
                    let (s, w) = indentation(ind, layout);
                    out.push_str(&s);
                    pos = w;
                }
            }
        }
        if cmds.is_empty() && !suffixes.is_empty() {
            cmds.extend(suffixes.drain(..).rev());
        }
    }
    out
}

fn indentation(ind: Ind, layout: &Layout) -> (String, usize) {
    let spaces = " ".repeat(ind.align);
    if layout.use_tabs {
        (
            format!("{}{spaces}", "\t".repeat(ind.level)),
            ind.level * layout.tab_width + ind.align,
        )
    } else {
        let n = ind.level * layout.tab_width + ind.align;
        (" ".repeat(n), n)
    }
}

/// Whether `next`, followed by the rest of the line from `rest`, fits in `width` columns.
fn fits(
    next: Cmd,
    rest: &[Cmd],
    mut width: isize,
    modes: &HashMap<GroupId, Mode>,
    must_be_flat: bool,
) -> bool {
    let mut rest_idx = rest.len();
    let mut stack: Vec<(Mode, &Doc)> = vec![(next.mode, next.doc)];
    while width >= 0 {
        let Some((mode, doc)) = stack.pop() else {
            if rest_idx == 0 {
                return true;
            }
            rest_idx -= 1;
            stack.push((rest[rest_idx].mode, rest[rest_idx].doc));
            continue;
        };
        match doc {
            Doc::Text(s) => {
                if let Some(i) = s.find('\n') {
                    width -= text_width(&s[..i]) as isize;
                    return width >= 0;
                }
                width -= text_width(s) as isize;
            }
            Doc::Concat(v) | Doc::Fill(v) => {
                for d in v.iter().rev() {
                    stack.push((mode, d));
                }
            }
            Doc::Indent(d)
            | Doc::Align(_, d)
            | Doc::IndentIfBreak(d, _)
            | Doc::Interpolation(d, _)
            | Doc::Root(d) => stack.push((mode, d)),
            Doc::Group(g) => {
                if must_be_flat && g.broken {
                    return false;
                }
                let m = if g.broken { Mode::Break } else { mode };
                let contents = if !g.states.is_empty() && m == Mode::Break {
                    g.states.last().unwrap()
                } else {
                    &g.contents
                };
                stack.push((m, contents));
            }
            Doc::IfBreak(b, f, id) => {
                let m = id.and_then(|id| modes.get(&id).copied()).unwrap_or(mode);
                stack.push((mode, if m == Mode::Break { b } else { f }));
            }
            Doc::Line(kind) => {
                if mode == Mode::Break || matches!(kind, LineKind::Hard | LineKind::Literal) {
                    return true;
                }
                if *kind == LineKind::Normal {
                    width -= 1;
                }
            }
            Doc::LineSuffix(_) | Doc::BreakParent => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(mut d: Doc, width: usize) -> String {
        propagate_breaks(&mut d);
        print(
            &d,
            &Layout {
                width,
                use_tabs: false,
                tab_width: 2,
            },
        )
    }

    fn call(args: Vec<&str>) -> Doc {
        group(cat![
            "f(",
            indent(cat![
                softline(),
                join(cat![",", line()], args.into_iter().map(Doc::from).collect())
            ]),
            if_break(Doc::from(","), NIL),
            softline(),
            ")"
        ])
    }

    #[test]
    fn groups_break_only_when_they_do_not_fit() {
        assert_eq!(render(call(vec!["a", "b"]), 80), "f(a, b)");
        assert_eq!(
            render(call(vec!["aaaa", "bbbb"]), 8),
            "f(\n  aaaa,\n  bbbb,\n)"
        );
    }

    #[test]
    fn hard_lines_break_the_enclosing_group() {
        let d = group(cat!["{", indent(cat![hardline(), "a"]), hardline(), "}"]);
        assert_eq!(render(d, 80), "{\n  a\n}");
    }

    #[test]
    fn trailing_comments_go_to_the_end_of_the_line() {
        let d = cat!["a", line_suffix(Doc::from(" // c")), ";", hardline(), "b"];
        assert_eq!(render(d, 80), "a; // c\nb");
    }

    #[test]
    fn conditional_group_tries_layouts_in_order() {
        let hug = cat![
            "f(a, ",
            group_broken(cat!["{", indent(cat![line(), "x"]), line(), "}"], true),
            ")"
        ];
        let d = conditional_group(vec![
            cat!["f(a, {", line(), "x", line(), "})"],
            hug,
            cat!["f(", indent(cat![hardline(), "a, { x }"]), hardline(), ")"],
        ]);
        assert_eq!(render(d, 10), "f(a, {\n  x\n})");
    }
}
