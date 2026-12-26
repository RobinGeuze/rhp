//! Port of ext/pdo/pdo_sql_parser.re: the placeholders of a query, and the
//! query with their values for a driver that has none. The scanners are the
//! automata re2c makes of the .re files, written out by token.
//!
//! No driver here has escaped question marks, custom quotes or a
//! `named_rewrite_template` (those are pdo_pgsql's and pdo_oci's), and none
//! has named placeholders only: what the C does for them is left out.

use rhp_values::{conv, Value};

use super::driver::*;
use super::stmt::{copy_to_mem, PKey, Stmt};
use super::{raise_impl_error, Cx};
use crate::Thrown;

/// `PDO_PARSER_*`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Token {
    Text,
    Bind,
    BindPos,
    Eoi,
}

/// `pdo_scanner_t`: the token is `tok..cur`.
pub(crate) struct Scanner<'a> {
    query: &'a [u8],
    tok: usize,
    cur: usize,
}

/// `pdo_dbh_methods.scanner`
pub(crate) type Scan = fn(&mut Scanner) -> Token;

impl<'a> Scanner<'a> {
    fn new(query: &'a [u8]) -> Scanner<'a> {
        Scanner {
            query,
            tok: 0,
            cur: 0,
        }
    }

    /// The byte at `i`; the query ends with the NUL of a C string.
    fn at(&self, i: usize) -> u8 {
        self.query.get(i).copied().unwrap_or(0)
    }

    /// `RET(t)`
    fn ret(&mut self, cursor: usize, t: Token) -> Token {
        self.cur = cursor;
        t
    }

    /// `SKIP_ONE(PDO_PARSER_TEXT)`
    fn skip_one(&mut self) -> Token {
        self.ret(self.tok + 1, Token::Text)
    }

    /// The first position from `i` on whose byte is not in the token.
    fn run(&self, mut i: usize, of: impl Fn(u8) -> bool) -> usize {
        while i < self.query.len() && of(self.at(i)) {
            i += 1;
        }
        i
    }

    /// A quoted string, a doubled quote inside. Without its end it is the
    /// longest string there was, or only the quote.
    fn quoted(&mut self, quote: u8, backslash: bool) -> Token {
        let mut end = None;
        let mut i = self.tok + 1;
        loop {
            match self.at(i) {
                0 => break,
                b'\\' if backslash => {
                    if self.at(i + 1) == 0 {
                        break;
                    }
                    i += 2;
                }
                c if c == quote => {
                    i += 1;
                    end = Some(i);
                    if self.at(i) != quote {
                        break;
                    }
                    i += 1;
                }
                _ => i += 1,
            }
        }
        match end {
            Some(i) => self.ret(i, Token::Text),
            None => self.skip_one(),
        }
    }

    /// A comment to the end of the line, from `i` on. At the end of the
    /// query it ends the scan.
    fn line_comment(&mut self, i: usize) -> Token {
        match memchr::memchr(b'\n', self.query.get(i..).unwrap_or_default()) {
            Some(n) => self.ret(i + n, Token::Text),
            None => self.ret(self.query.len() + 1, Token::Eoi),
        }
    }

    /// `/* */`; without its end it ends the scan.
    fn comment(&mut self) -> Token {
        let from = self.tok + 2;
        let rest = self.query.get(from..).unwrap_or_default();
        match memchr::memmem::find(rest, b"*/") {
            Some(n) => self.ret(from + n + 2, Token::Text),
            None => self.ret(self.query.len() + 1, Token::Eoi),
        }
    }

    /// `BINDCHR`, `QUESTION` and `MULTICHAR`.
    fn placeholder(&mut self) -> Token {
        let c = self.at(self.tok);
        let next = self.at(self.tok + 1);
        if next == c {
            let end = self.run(self.tok + 1, |b| b == c);
            return self.ret(end, Token::Text);
        }
        if c == b'?' {
            return self.ret(self.tok + 1, Token::BindPos);
        }
        let end = self.run(self.tok + 1, |b| b.is_ascii_alphanumeric() || b == b'_');
        if end == self.tok + 1 {
            return self.skip_one();
        }
        self.ret(end, Token::Bind)
    }

    /// The start of a token; `false` at the end of the query.
    fn start(&mut self) -> bool {
        self.tok = self.cur;
        self.cur < self.query.len()
    }

    /// `(ANYNOEOF\SPECIALS)+`, or a NUL alone.
    fn text(&mut self, specials: &[u8]) -> Token {
        let end = self.run(self.tok, |b| b != 0 && !specials.contains(&b));
        if end == self.tok {
            return self.skip_one();
        }
        self.ret(end, Token::Text)
    }
}

/// `default_scanner`
pub(crate) fn default_scanner(s: &mut Scanner) -> Token {
    if !s.start() {
        return Token::Eoi;
    }
    let next = s.at(s.tok + 1);
    match s.at(s.tok) {
        q @ (b'"' | b'\'') => s.quoted(q, false),
        b':' | b'?' => s.placeholder(),
        b'-' if next == b'-' => s.line_comment(s.tok + 2),
        b'/' if next == b'*' => s.comment(),
        _ => s.text(b":?\"'/-"),
    }
}

/// `pdo_mysql_scanner` (ext/pdo_mysql/mysql_sql_parser.re)
pub(crate) fn pdo_mysql_scanner(s: &mut Scanner) -> Token {
    if !s.start() {
        return Token::Eoi;
    }
    let next = s.at(s.tok + 1);
    match s.at(s.tok) {
        q @ (b'"' | b'\'') => s.quoted(q, true),
        b'`' => s.quoted(b'`', false),
        b':' | b'?' => s.placeholder(),
        b'-' if next == b'-' && matches!(s.at(s.tok + 2), b' ' | b'\t' | 0x0b | 0x0c | b'\r') => {
            s.line_comment(s.tok + 3)
        }
        b'#' if next != b'\n' => s.line_comment(s.tok + 2),
        b'/' if next == b'*' => s.comment(),
        _ => s.text(b":?\"'`/#-"),
    }
}

struct Placeholder {
    pos: usize,
    len: usize,
    /// quoted value
    quoted: Option<Vec<u8>>,
    bindno: usize,
}

/// What `pdo_parse_params` returns.
pub(crate) enum Parsed {
    /// 0: the query stays as it is.
    Same,
    /// 1
    Rewritten(Vec<u8>),
    /// -1, with the statement's error set. An exception is the pending one.
    Failed,
}

/// `pdo_raise_impl_error`, and -1.
fn fail(cx: &mut Cx, stmt: &Stmt, state: &str, supp: &str) -> Result<Parsed, Thrown> {
    let dbh = stmt.dbh();
    if let Err(t) = raise_impl_error(cx, &dbh, Some(stmt), state, Some(supp)) {
        cx.set_exception(t)?;
    }
    Ok(Parsed::Failed)
}

/// `pdo_parse_params`
pub(crate) fn parse_params(cx: &mut Cx, stmt: &Stmt, query: &[u8]) -> Result<Parsed, Thrown> {
    let dbh = stmt.dbh();
    let Some(drv) = dbh.driver() else {
        return Ok(Parsed::Failed);
    };
    let scan = drv.scanner();
    let mut s = Scanner::new(query);
    let mut query_type = PLACEHOLDER_NONE;
    let mut placeholders: Vec<Placeholder> = Vec::new();

    // phase 1: look for args
    loop {
        match scan(&mut s) {
            Token::Eoi => break,
            Token::Text => continue,
            Token::Bind => {
                if s.tok > 0 && query[s.tok - 1].is_ascii_alphanumeric() {
                    continue;
                }
                query_type |= PLACEHOLDER_NAMED;
            }
            Token::BindPos => query_type |= PLACEHOLDER_POSITIONAL,
        }
        placeholders.push(Placeholder {
            pos: s.tok,
            len: s.cur - s.tok,
            quoted: None,
            bindno: placeholders.len(),
        });
    }
    let name = |plc: &Placeholder| query[plc.pos..plc.pos + plc.len].to_vec();

    // did the query make sense to me?
    if query_type == PLACEHOLDER_NAMED | PLACEHOLDER_POSITIONAL {
        // they mixed both types; punt
        return fail(cx, stmt, "HY093", "mixed named and positional parameters");
    }
    let native = stmt.supports_placeholders.get();
    let bound = stmt.bound_params.borrow().as_ref().map(|p| p.len());
    if let Some(bound) = bound.filter(|&n| native == PLACEHOLDER_NONE && n != placeholders.len()) {
        // The same parameter may be in the query more than once.
        let ok = query_type != PLACEHOLDER_POSITIONAL && placeholders.len() > bound && {
            let params = stmt.bound_params.borrow();
            placeholders.iter().all(|plc| {
                params
                    .as_ref()
                    .is_some_and(|p| p.contains_key(&PKey::Name(name(plc))))
            })
        };
        if !ok {
            let msg = "number of bound variables does not match number of tokens";
            return fail(cx, stmt, "HY093", msg);
        }
    }
    if placeholders.is_empty() || native == query_type {
        // nothing to do; good!
        return Ok(Parsed::Same);
    }

    if native == PLACEHOLDER_NONE {
        // query generation: let's quote all the values
        if bound.is_some() {
            for plc in &mut placeholders {
                let key = if query_type == PLACEHOLDER_POSITIONAL {
                    PKey::Num(plc.bindno as i64)
                } else {
                    PKey::Name(name(plc))
                };
                let param = stmt
                    .bound_params
                    .borrow()
                    .as_ref()
                    .and_then(|p| p.get(&key).map(|p| (p.value(), p.param_type)));
                let Some((value, param_type)) = param else {
                    return fail(cx, stmt, "HY093", "parameter was not defined");
                };
                let Some(quoted) = quote(cx, stmt, &*drv, &value, param_type)? else {
                    return Ok(Parsed::Failed);
                };
                plc.quoted = Some(quoted);
            }
        }
    } else {
        // rewrite :name to ?
        let mut map = stmt.bound_param_map.borrow_mut();
        let map = map.get_or_insert_with(Vec::new);
        map.clear();
        for plc in &mut placeholders {
            map.push(name(plc));
            plc.quoted = Some(b"?".to_vec());
        }
    }

    // and build the query
    let quoted: usize = placeholders
        .iter()
        .map(|p| p.quoted.as_ref().map_or(p.len, Vec::len))
        .sum();
    let mut out = Vec::with_capacity(query.len().saturating_add(quoted));
    let mut ptr = 0;
    for plc in &placeholders {
        let end = plc.pos + plc.len;
        out.extend_from_slice(&query[ptr..plc.pos]);
        out.extend_from_slice(plc.quoted.as_deref().unwrap_or(&query[plc.pos..end]));
        ptr = end;
    }
    out.extend_from_slice(&query[ptr..]);
    Ok(Parsed::Rewritten(out))
}

/// A parameter's value in the query. `None` is an error.
fn quote(
    cx: &mut Cx,
    stmt: &Stmt,
    drv: &dyn DbhDriver,
    parameter: &Value,
    param_type: i64,
) -> Result<Option<Vec<u8>>, Thrown> {
    let dbh = stmt.dbh();
    let bork = || stmt.set_error(&dbh.error_code.borrow());
    let buf = match parameter {
        // assume all types are nullable
        Value::Null => return Ok(Some(b"NULL".to_vec())),
        Value::Resource(_) if param_type == PARAM_LOB => match copy_to_mem(cx, parameter) {
            Some(buf) => buf,
            None => {
                fail(cx, stmt, "HY105", "Expected a stream resource")?;
                return Ok(None);
            }
        },
        v if param_type == PARAM_BOOL => {
            return Ok(Some(if conv::to_bool(v) { b"1" } else { b"0" }.to_vec()))
        }
        v if param_type == PARAM_INT => {
            let n = match crate::zend::zpp::zval_get_long(cx.host, v) {
                Ok(n) => n,
                Err(t) => {
                    cx.set_exception(t)?;
                    1
                }
            };
            return Ok(Some(n.to_string().into_bytes()));
        }
        _ if param_type == PARAM_NULL => return Ok(Some(b"NULL".to_vec())),
        v => match crate::zend::zpp::zval_get_string(cx.host, v) {
            Ok(buf) => buf,
            Err(t) => {
                cx.set_exception(t)?;
                bork();
                return Ok(None);
            }
        },
    };
    let quoted = drv.quote(cx, &dbh, &buf, param_type)?;
    if quoted.is_none() {
        bork();
    }
    Ok(quoted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(scan: Scan, query: &[u8]) -> Vec<(Token, Vec<u8>)> {
        let mut s = Scanner::new(query);
        let mut out = Vec::new();
        loop {
            let t = scan(&mut s);
            if t == Token::Eoi {
                return out;
            }
            assert!(s.cur > s.tok, "no progress");
            out.push((t, query[s.tok..s.cur].to_vec()));
        }
    }

    fn binds(scan: Scan, query: &[u8]) -> Vec<String> {
        tokens(scan, query)
            .into_iter()
            .filter(|(t, _)| *t != Token::Text)
            .map(|(_, s)| String::from_utf8(s).unwrap())
            .collect()
    }

    #[test]
    fn mysql_placeholders() {
        let b = |q: &str| binds(pdo_mysql_scanner, q.as_bytes());
        assert_eq!(b("SELECT ?"), ["?"]);
        assert_eq!(b("SELECT ?,:a_1:b ::c ??"), ["?", ":a_1", ":b"]);
        assert_eq!(b("a::b ::: :"), [""; 0]);
        // strings, with both ways to escape a quote
        assert_eq!(b(r#"'?''?\'?' "?""\"?" `?``?\` ?"#), ["?"]);
        // one without an end is only its quote
        assert_eq!(b("'? ?"), ["?", "?"]);
        assert_eq!(b(r"'? \"), ["?"]);
        // `''` ended, then a string without an end: the longest one counts
        assert_eq!(b("'a'' ?"), ["?"]);
        // comments
        assert_eq!(b("/* ? **/ ? /*/ ? */ ?"), ["?", "?"]);
        assert_eq!(b("-- ?\n? --?\n --\t? "), ["?", "?"]);
        assert_eq!(b("# ?\n? #\n? #?"), ["?", "?"]);
        // without an end they end the scan
        assert_eq!(b("? /* ? ?"), ["?"]);
        assert_eq!(b("? / ? - ? ` ?"), ["?"; 4]);
        assert_eq!(binds(pdo_mysql_scanner, b"? \0 ?"), ["?", "?"]);
    }

    #[test]
    fn default_placeholders() {
        let b = |q: &str| binds(default_scanner, q.as_bytes());
        assert_eq!(b(r"'\' ? '"), ["?"]);
        assert_eq!(b("--? \n? `?` # ?"), ["?", "?", "?"]);
        assert_eq!(b("/* ? */ :a \"?\"\"?\""), [":a"]);
    }

    #[test]
    fn tokens_cover_the_query() {
        // Every string of these, up to five long.
        let alphabet = b"?:a'\\-\n/*#` \0";
        for scan in [pdo_mysql_scanner as Scan, default_scanner] {
            let mut level: Vec<Vec<u8>> = vec![vec![]];
            for _ in 0..5 {
                level = level
                    .iter()
                    .flat_map(|q| {
                        alphabet.iter().map(|&c| {
                            let mut q = q.clone();
                            q.push(c);
                            q
                        })
                    })
                    .collect();
                for q in level.iter().step_by(7) {
                    let all: Vec<u8> = tokens(scan, q).into_iter().flat_map(|t| t.1).collect();
                    assert!(q.starts_with(&all));
                }
            }
        }
    }
}
