//! Port of ext/pdo/pdo_sql_parser.re: the placeholders of a query, and the
//! query with their values for a driver that has none. The scanners are the
//! automata re2c makes of the .re files, written out by token.
//!
//! The one `named_rewrite_template` is pdo_pgsql's `$%d`: the template is a
//! flag here, and the map a table of its own ([`Stmt::rewrite_map`]). No
//! driver has named placeholders without it, so the C's `:pdo%d` is left out.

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
    EscapedQuestion,
    CustomQuote,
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
        self.quoted_from(self.tok + 1, quote, backslash)
    }

    /// [`Scanner::quoted`] whose text starts at `i`.
    fn quoted_from(&mut self, mut i: usize, quote: u8, backslash: bool) -> Token {
        let mut end = None;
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

/// `pdo_pgsql_scanner` (ext/pdo_pgsql/pgsql_sql_parser.re)
pub(crate) fn pdo_pgsql_scanner(s: &mut Scanner) -> Token {
    if !s.start() {
        return Token::Eoi;
    }
    let next = s.at(s.tok + 1);
    match s.at(s.tok) {
        b'e' | b'E' if next == b'\'' => s.quoted_from(s.tok + 2, b'\'', true),
        q @ (b'"' | b'\'') => s.quoted(q, false),
        b'$' => {
            let cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;
            let end = if next.is_ascii_digit() {
                s.tok + 1
            } else {
                s.run(s.tok + 1, cont)
            };
            if s.at(end) == b'$' {
                return s.ret(end + 1, Token::CustomQuote);
            }
            s.skip_one()
        }
        b'?' if next == b'?' => s.ret(s.tok + 2, Token::EscapedQuestion),
        b':' | b'?' => s.placeholder(),
        b'-' if next == b'-' => s.line_comment(s.tok + 2),
        b'/' if next == b'*' => s.comment(),
        _ => s.text(b"$eE:?\"'/-"),
    }
}

struct Placeholder {
    pos: usize,
    len: usize,
    /// quoted value
    quoted: Option<Vec<u8>>,
    /// `None`: PDO_PARSER_BINDNO_ESCAPED_CHAR
    bindno: Option<usize>,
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
    let native = stmt.supports_placeholders.get();
    let mut query_type = PLACEHOLDER_NONE;
    let mut placeholders: Vec<Placeholder> = Vec::new();
    let mut custom_quote: Option<&[u8]> = None;
    let mut binds = 0;

    // phase 1: look for args
    loop {
        let t = scan(&mut s);
        if t == Token::Eoi {
            break;
        }
        if let Some(quote) = custom_quote {
            // Inside a custom quote
            if t == Token::CustomQuote && quote == &query[s.tok..s.cur] {
                // Matching closing quote found, end custom quoting
                custom_quote = None;
            }
            if t != Token::EscapedQuestion {
                continue;
            }
            // It was a workaround while dollar quoted strings were not
            // supported: a deprecation, but it is still processed.
            cx.docref(
                crate::E_DEPRECATED,
                "Escaping question marks inside dollar quoted strings is not required anymore and is deprecated",
            )
            .or_else(|t| cx.set_exception(t))?;
        } else {
            match t {
                Token::Eoi | Token::Text => continue,
                Token::CustomQuote => {
                    custom_quote = Some(&query[s.tok..s.cur]);
                    continue;
                }
                // escaped question marks unsupported, treat as text
                Token::EscapedQuestion if native == PLACEHOLDER_POSITIONAL => continue,
                Token::EscapedQuestion => {}
                Token::Bind => {
                    // SAFETY: isalnum takes an unsigned char's value. (It
                    // reads the locale of the process, as php's does.)
                    let alnum = |b: u8| unsafe { libc::isalnum(b.into()) } != 0;
                    if s.tok > 0 && alnum(query[s.tok - 1]) {
                        continue;
                    }
                    query_type |= PLACEHOLDER_NAMED;
                }
                Token::BindPos => query_type |= PLACEHOLDER_POSITIONAL,
            }
        }
        let escaped = t == Token::EscapedQuestion;
        placeholders.push(Placeholder {
            pos: s.tok,
            len: s.cur - s.tok,
            quoted: escaped.then(|| b"?".to_vec()),
            bindno: (!escaped).then_some(binds),
        });
        binds += usize::from(!escaped);
    }
    let name = |plc: &Placeholder| query[plc.pos..plc.pos + plc.len].to_vec();

    // did the query make sense to me?
    if query_type == PLACEHOLDER_NAMED | PLACEHOLDER_POSITIONAL {
        // they mixed both types; punt
        return fail(cx, stmt, "HY093", "mixed named and positional parameters");
    }
    let bound = stmt.bound_params.borrow().as_ref().map(|p| p.len());
    if let Some(bound) = bound.filter(|&n| native == PLACEHOLDER_NONE && n != binds) {
        // The same parameter may be in the query more than once.
        let ok = query_type != PLACEHOLDER_POSITIONAL && binds > bound && {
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
    if placeholders.is_empty() {
        // nothing to do; good!
        return Ok(Parsed::Same);
    }
    let template = stmt.named_rewrite.get();

    if native == query_type && !template {
        // query matches native syntax
        if binds == placeholders.len() {
            return Ok(Parsed::Same);
        }
    } else if native == PLACEHOLDER_NONE {
        // query generation: let's quote all the values
        if bound.is_some() && query_type != PLACEHOLDER_NONE {
            for plc in &mut placeholders {
                let Some(bindno) = plc.bindno else {
                    continue;
                };
                let key = if query_type == PLACEHOLDER_POSITIONAL {
                    PKey::Num(bindno as i64)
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
    } else if template {
        // rewrite ? and :name to $n; a query of escapes only has none, and is
        // rewritten as :name to ? (its map has only the escapes, at -1)
        let mut map = stmt.rewrite_map.borrow_mut();
        let map = map.get_or_insert_with(Default::default);
        let map = if query_type == PLACEHOLDER_NONE {
            map.insert(PKey::Num(-1), 0);
            None
        } else {
            Some(map)
        };
        if let Some(map) = map {
            let mut bind_no = 1;
            for plc in &mut placeholders {
                let Some(bindno) = plc.bindno else {
                    continue;
                };
                // check if bound parameter is already available
                let name = name(plc);
                let known = if name == b"?" {
                    None
                } else {
                    map.get(&PKey::Name(name.clone())).copied()
                };
                let n = known.unwrap_or_else(|| {
                    bind_no += 1;
                    map.insert(PKey::Name(name), bind_no - 1);
                    bind_no - 1
                });
                plc.quoted = Some(format!("${n}").into_bytes());
                // map number to name
                map.insert(PKey::Num(bindno as i64), n);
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
    fn pgsql_placeholders() {
        let b = |q: &str| binds(pdo_pgsql_scanner, q.as_bytes());
        assert_eq!(b("a::int ?:b ??"), ["?", ":b", "??"]);
        // a backslash escapes in E'' only
        assert_eq!(b(r"'\' ? E'\' ?' '?"), ["?", "?"]);
        assert_eq!(b("\"?\"\"?\" ? /* ? * */ --?\n?"), ["?", "?"]);
        // a comment without an end is the end
        assert_eq!(b("? /* ?"), ["?"]);
        let quotes = |q: &str| {
            let tokens = tokens(pdo_pgsql_scanner, q.as_bytes()).into_iter();
            let quotes = tokens.filter(|(t, _)| *t == Token::CustomQuote);
            quotes
                .map(|(_, s)| String::from_utf8(s).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(quotes("$$ $1$ $a1$ $é$ $a-$ $"), ["$$", "$a1$", "$é$"]);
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
        for scan in [
            pdo_mysql_scanner as Scan,
            pdo_pgsql_scanner,
            default_scanner,
        ] {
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
