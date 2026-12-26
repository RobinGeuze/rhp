//! Which doc comment each declaration gets.
//!
//! php's scanner keeps the last `/** */` comment (`CG(doc_comment)`) until a
//! declaration takes it, at the `backup_doc_comment` of its grammar rule, or
//! until a `}` or a namespace declaration drops it (`RESET_DOC_COMMENT`).
//! So a comment before `$x = 1;` belongs to the class after that statement.
//! [`claims`] replays this over the tokens of a file. Where the parser needs
//! to see the next token before it knows the rule, a comment in front of that
//! token counts too.

use crate::parse::{Token, TokenKind as T};

/// A doc comment (its byte range) and the declaration that took it: the
/// offset of its name, of the `class` of an anonymous class, or the end of
/// the `function` or `fn` of a closure.
pub(crate) struct Claim {
    pub(crate) at: u32,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// What a pair of brackets holds.
#[derive(Clone, Copy, PartialEq)]
enum Inside {
    /// Statements or an expression.
    Code,
    Params,
    Class,
    Hooks,
    /// `use T { ... }`: names only.
    Adaptations,
    Attribute,
}

/// The declaration that a `{` still to come belongs to.
#[derive(Clone, Copy, PartialEq)]
enum Opens {
    Nothing,
    Function,
    /// A class body: the declaration at this offset takes the comment then.
    Class(u32),
    /// The body of a trait, which has taken it at the name.
    Trait,
    Namespace,
    Adaptations,
}

struct Level {
    inside: Inside,
    opens: Opens,
    /// A property, parameter or constant that takes the comment at the end
    /// of its declaration.
    element: Option<u32>,
    /// Between `const` and `;`.
    constants: bool,
    /// The name of a hook was read, and whether `=>` follows.
    hook: bool,
    hook_arrow: bool,
    /// The next `(` has parameters.
    params: bool,
    /// What an attribute puts back when it ends.
    saved: Option<(usize, usize)>,
}

impl Level {
    fn new(inside: Inside) -> Level {
        Level {
            inside,
            opens: Opens::Nothing,
            element: None,
            constants: false,
            hook: false,
            hook_arrow: false,
            params: false,
            saved: None,
        }
    }
}

/// `"/**"{WHITESPACE}`: `/**/` is a plain comment.
fn is_doc_comment(src: &[u8], t: &Token) -> bool {
    t.kind == T::DocBlockComment
        && src[t.start..t.end]
            .get(3)
            .is_some_and(|c| matches!(c, b' ' | b'\n' | b'\r' | b'\t'))
}

struct Replay {
    comment: Option<(usize, usize)>,
    claims: Vec<Claim>,
}

impl Replay {
    fn take(&mut self, at: u32) {
        if let Some((start, end)) = self.comment.take() {
            self.claims.push(Claim { at, start, end });
        }
    }

    /// The parser has read the tokens of `skipped` too.
    fn read(&mut self, src: &[u8], skipped: &[Token]) {
        if let Some(c) = skipped.iter().rfind(|c| is_doc_comment(src, c)) {
            self.comment = Some((c.start, c.end));
        }
    }
}

/// Every claim of a doc comment in the file, by the position of the
/// declaration.
pub(crate) fn claims(src: &[u8], tokens: &[Token]) -> Vec<Claim> {
    let mut r = Replay {
        comment: None,
        claims: Vec::new(),
    };
    let mut levels = vec![Level::new(Inside::Code)];
    // The last token that is not trivia.
    let mut prev: Option<Token> = None;
    let mut i = 0;
    let next_from = |mut j: usize| {
        while tokens.get(j).is_some_and(|t| t.kind.is_trivia()) {
            j += 1;
        }
        j
    };
    let kind_at = |j: usize| tokens.get(j).map(|t| t.kind);
    while let Some(t) = tokens.get(i) {
        i += 1;
        if t.kind.is_trivia() {
            if is_doc_comment(src, t) {
                r.comment = Some((t.start, t.end));
            }
            continue;
        }
        let before = prev.replace(*t).map(|p| p.kind);
        let last = levels.len() - 1;
        let level = &mut levels[last];
        // The parser has seen the token after the element by now.
        if matches!(
            t.kind,
            T::Comma | T::Semicolon | T::CloseTag | T::LeftBrace | T::RightParenthesis
        ) && !(t.kind == T::LeftBrace && level.opens != Opens::Nothing)
        {
            if let Some(at) = level.element.take() {
                r.take(at);
                if t.kind == T::LeftBrace {
                    levels.push(Level::new(Inside::Hooks));
                    continue;
                }
            }
        }
        let level = &mut levels[last];
        match t.kind {
            T::HashLeftBracket => {
                let mut l = Level::new(Inside::Attribute);
                l.saved = r.comment.take();
                levels.push(l);
                continue;
            }
            T::LeftBracket => {
                levels.push(Level::new(Inside::Code));
                continue;
            }
            T::LeftParenthesis => {
                let params = std::mem::take(&mut level.params);
                levels.push(Level::new(if params {
                    Inside::Params
                } else {
                    Inside::Code
                }));
                continue;
            }
            T::DollarLeftBrace => {
                levels.push(Level::new(Inside::Code));
                continue;
            }
            T::LeftBrace => {
                let inside = match std::mem::replace(&mut level.opens, Opens::Nothing) {
                    Opens::Class(at) => {
                        r.take(at);
                        Inside::Class
                    }
                    Opens::Trait => Inside::Class,
                    Opens::Adaptations => Inside::Adaptations,
                    Opens::Namespace => {
                        r.comment = None;
                        Inside::Code
                    }
                    Opens::Nothing | Opens::Function => Inside::Code,
                };
                levels.push(Level::new(inside));
                continue;
            }
            T::RightBracket | T::RightParenthesis | T::RightBrace => {
                if t.kind == T::RightBrace {
                    r.comment = None;
                }
                if last > 0 {
                    let closed = levels.pop();
                    if let Some(c) = closed.filter(|c| c.inside == Inside::Attribute) {
                        r.comment = c.saved;
                    }
                }
                let last = levels.len() - 1;
                let level = &mut levels[last];
                if t.kind == T::RightBrace && level.inside == Inside::Hooks && !level.hook_arrow {
                    level.hook = false;
                }
                continue;
            }
            T::Semicolon | T::CloseTag => {
                if level.opens == Opens::Namespace {
                    r.comment = None;
                }
                level.opens = Opens::Nothing;
                level.constants = false;
                (level.hook, level.hook_arrow) = (false, false);
                continue;
            }
            T::EqualGreaterThan => {
                // `fn() => ...`, `get => ...`
                level.hook_arrow |= level.hook;
                continue;
            }
            _ => {}
        }
        if level.inside == Inside::Adaptations {
            continue;
        }
        if level.inside == Inside::Hooks && !level.hook {
            if t.kind == T::Identifier {
                r.take(t.start as u32);
                level.hook = true;
                level.params = kind_at(next_from(i)) == Some(T::LeftParenthesis);
                level.opens = Opens::Function;
            }
            continue;
        }
        // A keyword that is a name here.
        let following = next_from(i);
        let next = kind_at(following);
        if matches!(
            before,
            Some(T::MinusGreaterThan | T::QuestionMinusGreaterThan | T::ColonColon)
        ) || matches!(next, Some(T::Colon)) && !matches!(t.kind, T::Variable)
        {
            continue;
        }
        if level.constants {
            if next == Some(T::Equal) && level.element.is_none() {
                level.element = Some(t.start as u32);
                continue;
            }
            // (`const FUNCTION`, `const callable X`)
            if level.element.is_none() {
                continue;
            }
        }
        match t.kind {
            T::Variable if matches!(level.inside, Inside::Class | Inside::Params) => {
                level.element.get_or_insert(t.start as u32);
            }
            T::Const if !matches!(before, Some(T::Use | T::Comma)) => level.constants = true,
            // `use function a;`
            T::Function if matches!(before, Some(T::Use)) => {}
            T::Function | T::Fn => {
                let mut j = following;
                let mut read = None;
                if kind_at(j) == Some(T::Ampersand) {
                    read = Some(j);
                    j = next_from(j + 1);
                }
                level.params = true;
                if t.kind == T::Function {
                    level.opens = Opens::Function;
                }
                let named = kind_at(j) != Some(T::LeftParenthesis);
                // The parser has read the name, or the `(` if no `&` tells it
                // that this is a closure.
                let read = read.filter(|_| !named).unwrap_or(j).min(tokens.len());
                r.read(src, &tokens[i..read]);
                match tokens.get(j) {
                    Some(name) if named => {
                        r.take(name.start as u32);
                        prev = Some(*name);
                        i = j + 1;
                    }
                    _ => {
                        r.take(t.end as u32);
                        i = read;
                    }
                }
            }
            T::Class | T::Interface | T::Trait | T::Enum => {
                let Some(name) = tokens.get(following) else {
                    continue;
                };
                let named = !matches!(
                    name.kind,
                    T::Extends | T::Implements | T::LeftBrace | T::LeftParenthesis
                );
                match t.kind {
                    T::Class if !named => {
                        level.opens = Opens::Class(t.start as u32);
                        continue;
                    }
                    // (`enum` is a name elsewhere)
                    T::Enum if !(name.kind == T::Identifier || name.kind.is_keyword()) => continue,
                    _ if !named => continue,
                    T::Trait => {
                        r.read(src, &tokens[i..following]);
                        r.take(name.start as u32);
                        level.opens = Opens::Trait;
                        i = following + 1;
                    }
                    _ => {
                        r.read(src, &tokens[i..following]);
                        level.opens = Opens::Class(name.start as u32);
                        i = following + 1;
                    }
                }
                prev = Some(*name);
            }
            // (An enum's: the comment is taken before the name is read.)
            T::Case if level.inside == Inside::Class => {
                if let Some(name) = tokens.get(following) {
                    r.take(name.start as u32);
                    r.read(src, &tokens[i..following]);
                    prev = Some(*name);
                    i = following + 1;
                }
            }
            T::Use if level.inside == Inside::Class => level.opens = Opens::Adaptations,
            T::Namespace if next != Some(T::NamespaceSeparator) => {
                level.opens = Opens::Namespace;
            }
            _ => {}
        }
    }
    r.claims.sort_by_key(|c| c.at);
    r.claims
}
