//! ext/standard/info.c: `phpinfo()` / `phpcredits()` in php's CLI text
//! layout (`sapi_module.phpinfo_as_text`), `php_uname()` backed by uname(2),
//! `phpversion()` and the `php_ini_*` queries.
//!
//! The INFO_GENERAL block follows php's row order and formatting exactly; the
//! values describe this engine (rhp) where php would describe its build.

use rhp_values::ops::deref;
use rhp_values::{conv, Value};

use crate::zend::builtin_functions::{ext_version, loaded_ext};
use crate::{version, Host, Thrown};

pub const INFO_GENERAL: i64 = 1;
pub const INFO_CREDITS: i64 = 2;
pub const INFO_CONFIGURATION: i64 = 4;
pub const INFO_MODULES: i64 = 8;
pub const INFO_ENVIRONMENT: i64 = 16;
pub const INFO_VARIABLES: i64 = 32;
pub const INFO_LICENSE: i64 = 64;
pub const INFO_ALL: i64 = 0xFFFF_FFFF;

/// Constants this module defines (`INFO_*`, `CREDITS_*`).
pub fn constants() -> Vec<(&'static str, Value)> {
    vec![
        ("INFO_GENERAL", Value::Int(INFO_GENERAL)),
        ("INFO_CREDITS", Value::Int(INFO_CREDITS)),
        ("INFO_CONFIGURATION", Value::Int(INFO_CONFIGURATION)),
        ("INFO_MODULES", Value::Int(INFO_MODULES)),
        ("INFO_ENVIRONMENT", Value::Int(INFO_ENVIRONMENT)),
        ("INFO_VARIABLES", Value::Int(INFO_VARIABLES)),
        ("INFO_LICENSE", Value::Int(INFO_LICENSE)),
        ("INFO_ALL", Value::Int(INFO_ALL)),
        ("CREDITS_GROUP", Value::Int(1)),
        ("CREDITS_GENERAL", Value::Int(2)),
        ("CREDITS_SAPI", Value::Int(4)),
        ("CREDITS_MODULES", Value::Int(8)),
        ("CREDITS_DOCS", Value::Int(16)),
        ("CREDITS_FULLPAGE", Value::Int(32)),
        ("CREDITS_QA", Value::Int(64)),
        ("CREDITS_ALL", Value::Int(INFO_ALL)),
    ]
}

/// uname(2) fields: (sysname, nodename, release, version, machine).
fn uname_fields() -> [String; 5] {
    // SAFETY: utsname is plain old data; uname fills it with NUL-terminated strings.
    unsafe {
        let mut u: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut u) != 0 {
            return Default::default();
        }
        let f = |a: &[libc::c_char]| {
            std::ffi::CStr::from_ptr(a.as_ptr())
                .to_string_lossy()
                .into_owned()
        };
        [
            f(&u.sysname),
            f(&u.nodename),
            f(&u.release),
            f(&u.version),
            f(&u.machine),
        ]
    }
}

/// `php_get_uname(mode)` (ext/standard/info.c).
pub fn php_get_uname(mode: u8) -> String {
    let [s, n, r, v, m] = uname_fields();
    match mode {
        b's' => s,
        b'n' => n,
        b'r' => r,
        b'v' => v,
        b'm' => m,
        _ => format!("{s} {n} {r} {v} {m}"),
    }
}

fn fn_php_uname(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let mode = match args.first().map(deref) {
        None => b'a',
        Some(v) => {
            let b = conv::to_str(&v);
            if b.len() != 1 {
                return Err(Thrown::error(
                    "ValueError",
                    "php_uname(): Argument #1 ($mode) must be a single character",
                ));
            }
            if !b"amnrsv".contains(&b[0]) {
                return Err(Thrown::error(
                    "ValueError",
                    "php_uname(): Argument #1 ($mode) must be one of \"a\", \"m\", \"n\", \"r\", \"s\", or \"v\"",
                ));
            }
            b[0]
        }
    };
    Ok(Value::str(php_get_uname(mode).into_bytes()))
}

/// info.c's printing helpers, in text (`phpinfo_as_text`, the CLI) or
/// HTML (php-cgi) mode.
pub(crate) struct Info(pub(crate) Vec<u8>, pub(crate) bool);

/// php_info_print_html_esc (htmlspecialchars, ENT_QUOTES).
fn html_esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#039;"),
            _ => o.push(c),
        }
    }
    o
}

impl Info {
    /// A printer for the running SAPI: HTML unless it is the CLI.
    pub(crate) fn for_sapi() -> Info {
        Info(Vec::new(), crate::main::sapi::sapi_name() != "cli")
    }
    pub(crate) fn print(&mut self, s: &str) {
        self.0.extend_from_slice(s.as_bytes());
    }
    pub(crate) fn table_start(&mut self) {
        self.print(if self.1 { "<table>\n" } else { "\n" });
    }
    pub(crate) fn table_end(&mut self) {
        if self.1 {
            self.print("</table>\n");
        }
    }
    /// php_info_print_table_header.
    pub(crate) fn header(&mut self, cols: &[&str]) {
        if self.1 {
            self.print("<tr class=\"h\">");
            for c in cols {
                self.print("<th>");
                self.print(if c.is_empty() { " " } else { c });
                self.print("</th>");
            }
            self.print("</tr>\n");
            return;
        }
        for (i, c) in cols.iter().enumerate() {
            self.print(if c.is_empty() { " " } else { c });
            self.print(if i + 1 < cols.len() { " => " } else { "\n" });
        }
    }
    /// php_info_print_table_row.
    pub(crate) fn row(&mut self, cols: &[&str]) {
        if self.1 {
            self.print("<tr>");
            for (i, c) in cols.iter().enumerate() {
                self.print(if i == 0 {
                    "<td class=\"e\">"
                } else {
                    "<td class=\"v\">"
                });
                if c.is_empty() {
                    self.print("<i>no value</i>");
                } else {
                    let e = html_esc(c);
                    self.print(&e);
                }
                self.print(" </td>");
            }
            self.print("</tr>\n");
            return;
        }
        for (i, c) in cols.iter().enumerate() {
            if c.is_empty() {
                self.print(" ");
            } else {
                self.print(c);
                if i + 1 < cols.len() {
                    self.print(" => ");
                }
            }
            if i + 1 == cols.len() {
                self.print("\n");
            }
        }
    }
    /// A row of DISPLAY_INI_ENTRIES (display_ini_entries): in HTML its
    /// cells have no trailing space, unlike php_info_print_table_row's; `raw`
    /// ones are HTML themselves.
    pub(crate) fn ini_row(&mut self, cols: &[&str], raw: bool) {
        if !self.1 {
            return self.row(cols);
        }
        self.print("<tr>");
        for (i, c) in cols.iter().enumerate() {
            self.print(if i == 0 {
                "<td class=\"e\">"
            } else {
                "<td class=\"v\">"
            });
            if c.is_empty() || (i > 0 && *c == "no value") {
                self.print("<i>no value</i>");
            } else if raw {
                self.print(c);
            } else {
                let e = html_esc(c);
                self.print(&e);
            }
            self.print("</td>");
        }
        self.print("</tr>\n");
    }
    /// php_info_print_table_colspan_header.
    pub(crate) fn colspan_header(&mut self, n: usize, header: &str) {
        if self.1 {
            self.print(&format!(
                "<tr class=\"h\"><th colspan=\"{n}\">{header}</th></tr>\n"
            ));
        } else {
            let spaces = (74 - header.len() as i32) / 2;
            let pad = " ".repeat(spaces.max(1) as usize);
            self.print(&format!("{pad}{header}{pad}\n"));
        }
    }
    /// The SECTION macro.
    pub(crate) fn section(&mut self, name: &str) {
        if self.1 {
            self.print(&format!("<h2>{name}</h2>\n"));
        } else {
            self.table_start();
            self.header(&[name]);
            self.table_end();
        }
    }
    /// php_info_print_module's heading.
    fn module_section(&mut self, name: &str) {
        if self.1 {
            let url = name.to_ascii_lowercase().replace(' ', "+");
            self.print(&format!(
                "<h2><a name=\"module_{url}\" href=\"#module_{url}\">{name}</a></h2>\n"
            ));
        } else {
            self.section(name);
        }
    }
    fn box_start(&mut self, head: bool) {
        self.table_start();
        if self.1 {
            self.print(if head {
                "<tr class=\"h\"><td>\n"
            } else {
                "<tr class=\"v\"><td>\n"
            });
        } else if !head {
            self.print("\n");
        }
    }
    fn box_end(&mut self) {
        if self.1 {
            self.print("</td></tr>\n");
        }
        self.table_end();
    }
    fn hr(&mut self) {
        self.print(if self.1 {
            "<hr />\n"
        } else {
            "\n\n _______________________________________________________________________\n\n"
        });
    }
}

/// php_print_info_htmlhead.
pub(crate) fn print_htmlhead(o: &mut Info, title: &str) {
    o.print("<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"DTD/xhtml1-transitional.dtd\">\n");
    o.print("<html xmlns=\"http://www.w3.org/1999/xhtml\"><head>\n");
    o.print("<style type=\"text/css\">\n");
    o.print(CSS);
    o.print("</style>\n");
    o.print(&format!(
        "<title>PHP {} - {title}</title>",
        version::PHP_VERSION
    ));
    o.print("<meta name=\"ROBOTS\" content=\"NOINDEX,NOFOLLOW,NOARCHIVE\" /></head>\n");
    o.print("<body><div class=\"center\">\n");
}

/// ext/standard/css.c.
const CSS: &str = "body {background-color: #fff; color: #222; font-family: sans-serif;}
pre {margin: 0; font-family: monospace;}
a {color: inherit;}
a:hover {text-decoration: none;}
table {border-collapse: collapse; border: 0; width: 934px; box-shadow: 1px 2px 3px rgba(0, 0, 0, 0.2);}
.center {text-align: center;}
.center table {margin: 1em auto; text-align: left;}
.center th {text-align: center !important;}
td, th {border: 1px solid #666; font-size: 75%; vertical-align: baseline; padding: 4px 5px;}
th {position: sticky; top: 0; background: inherit;}
h1 {font-size: 150%;}
h2 {font-size: 125%;}
h2 > a {text-decoration: none;}
h2 > a:hover {text-decoration: underline;}
.p {text-align: left;}
.e {background-color: #ccf; width: 300px; font-weight: bold;}
.h {background-color: #99c; font-weight: bold;}
.v {background-color: #ddd; max-width: 300px; overflow-x: auto; word-wrap: break-word;}
.v i {color: #999;}
img {float: right; border: 0;}
hr {width: 934px; background-color: #ccc; border: 0; height: 1px;}
:root {--php-dark-grey: #333; --php-dark-blue: #4F5B93; --php-medium-blue: #8892BF; --php-light-blue: #E2E4EF; --php-accent-purple: #793862}@media (prefers-color-scheme: dark) {
  body {background: var(--php-dark-grey); color: var(--php-light-blue)}
  .h td, td.e, th {border-color: #606A90}
  td {border-color: #505153}
  .e {background-color: #404A77}
  .h {background-color: var(--php-dark-blue)}
  .v {background-color: var(--php-dark-grey)}
  hr {background-color: #505153}
}
";

/// php_print_gpcse_array in text mode: each element of superglobal `name`
/// as it is now, arrays print_r'd.
fn print_gpcse_array(host: &mut dyn Host, o: &mut Info, name: &str) {
    let Some(Value::Array(a)) = host.global_var(name.as_bytes()) else {
        return;
    };
    let html = o.1;
    for (k, v) in a.iter() {
        if html {
            o.print("<tr><td class=\"e\">");
        }
        o.print("$");
        o.print(name);
        o.print("['");
        let key = conv::to_str(&k.to_value());
        if html {
            o.print(&html_esc(&String::from_utf8_lossy(&key)));
        } else {
            o.0.extend_from_slice(&key);
        }
        o.print(if html {
            "']</td><td class=\"v\">"
        } else {
            "'] => "
        });
        let v = deref(v);
        let mut val = Vec::new();
        if matches!(v, Value::Array(_)) {
            crate::ext::standard::var::print_r(host, &mut val, &v, 0);
        } else {
            val = conv::to_string_bytes(&v);
        }
        if !html {
            o.0.extend_from_slice(&val);
            o.print("\n");
            continue;
        }
        let esc = html_esc(&String::from_utf8_lossy(&val));
        if matches!(v, Value::Array(_)) {
            o.print(&format!("<pre>{esc}</pre>"));
        } else if val.is_empty() {
            o.print("<i>no value</i>");
        } else {
            o.print(&esc);
        }
        o.print("</td></tr>\n");
    }
}

fn print_info(host: &mut dyn Host, flag: i64) -> Vec<u8> {
    let mut o = Info::for_sapi();
    if o.1 {
        print_htmlhead(&mut o, "phpinfo()");
    } else {
        o.print("phpinfo()\n");
    }
    if flag & INFO_GENERAL != 0 {
        if o.1 {
            o.box_start(true);
            o.print(&format!(
                "<h1 class=\"p\">PHP Version {}</h1>\n",
                version::PHP_VERSION
            ));
            o.box_end();
        } else {
            o.row(&["PHP Version", version::PHP_VERSION]);
        }
        o.table_start();
        o.row(&["System", &php_get_uname(b'a')]);
        o.row(&["Build Date", version::BUILD_DATE]);
        o.row(&["Build System", version::BUILD_SYSTEM]);
        o.row(&["Build Provider", version::BUILD_PROVIDER]);
        if version::HAS_CONFIGURE_COMMAND {
            o.row(&["Configure Command", " './configure' "]);
        }
        let api = if o.1 {
            "CGI/FastCGI"
        } else {
            "Command Line Interface"
        };
        o.row(&["Server API", api]);
        o.row(&["Virtual Directory Support", "disabled"]);
        o.row(&[
            "Configuration File (php.ini) Path",
            version::CONFIG_FILE_PATH,
        ]);
        o.row(&["Loaded Configuration File", "(none)"]);
        o.row(&["Scan this dir for additional .ini files", "(none)"]);
        o.row(&["Additional .ini files parsed", "(none)"]);
        o.row(&["PHP API", version::PHP_API]);
        o.row(&["PHP Extension", version::PHP_API]);
        o.row(&["Zend Extension", version::ZEND_EXTENSION_API]);
        o.row(&[
            "Zend Extension Build",
            &format!("API{},NTS", version::ZEND_EXTENSION_API),
        ]);
        o.row(&[
            "PHP Extension Build",
            &format!("API{},NTS", version::PHP_API),
        ]);
        o.row(&["PHP Integer Size", "64 bits"]);
        o.row(&["Debug Build", "no"]);
        o.row(&["Thread Safety", "disabled"]);
        o.row(&["Zend Signal Handling", "enabled"]);
        o.row(&["Zend Memory Manager", "enabled"]);
        let multibyte = if cfg!(feature = "mbstring-libmbfl") {
            "provided by mbstring"
        } else {
            "disabled"
        };
        o.row(&["Zend Multibyte Support", multibyte]);
        o.row(&["Zend Max Execution Timers", "disabled"]);
        o.row(&["IPv6 Support", "enabled"]);
        o.row(&["DTrace Support", "disabled"]);
        for (name, list) in [
            (
                "PHP Streams",
                "https, compress.zlib, compress.bzip2, php, file, glob, data, http, phar, zip",
            ),
            ("Stream Socket Transports", "tcp, udp, unix, ssl, tls"),
            (
                "Stream Filters",
                "zlib.*, bzip2.*, string.rot13, string.toupper, string.tolower, convert.*",
            ),
        ] {
            if o.1 {
                o.print(&format!(
                    "<tr><td class=\"e\">Registered {name}</td><td class=\"v\">{list}</td></tr>\n"
                ));
            } else {
                o.print(&format!("\nRegistered {name} => {list}"));
            }
        }
        o.table_end();
        // Zend Engine box
        o.box_start(false);
        o.print("This program makes use of the Zend Scripting Language Engine:");
        o.print(if o.1 { "<br />" } else { "\n" });
        o.print(&format!(
            "Zend Engine v{}, Copyright © Zend by Perforce\n",
            version::ZEND_VERSION
        ));
        o.print(&format!(
            "    with Zend OPcache v{}, Copyright ©, by Zend by Perforce\n",
            version::PHP_VERSION
        ));
        o.box_end();
    }
    crate::main::ini::ini_sort_entries();
    if flag & INFO_CONFIGURATION != 0 {
        o.hr();
        if o.1 {
            o.print("<h1>Configuration</h1>\n");
        } else {
            o.section("Configuration");
        }
        if flag & INFO_MODULES == 0 {
            o.section("PHP Core");
            print_ini(&mut o, "core");
            o.table_end();
        }
    }
    if flag & INFO_MODULES != 0 {
        let mut exts: Vec<&str> = crate::zend::builtin_functions::loaded_extension_names();
        exts.sort_by_key(|e| e.to_ascii_lowercase());
        for e in &exts {
            print_module(&mut o, e);
        }
        o.section("Additional Modules");
        o.table_start();
        o.header(&["Module Name"]);
        o.table_end();
    }
    if flag & INFO_ENVIRONMENT != 0 {
        o.section("Environment");
        o.table_start();
        o.header(&["Variable", "Value"]);
        for (k, v) in std::env::vars_os() {
            o.row(&[&k.to_string_lossy(), &v.to_string_lossy()]);
        }
        o.table_end();
    }
    if flag & INFO_VARIABLES != 0 {
        o.section("PHP Variables");
        o.table_start();
        o.header(&["Variable", "Value"]);
        for name in ["PHP_SELF", "PHP_AUTH_TYPE", "PHP_AUTH_USER", "PHP_AUTH_PW"] {
            if let Some(Value::Str(v)) = host.global_var(name.as_bytes()) {
                o.row(&[name, &String::from_utf8_lossy(v.as_bytes())]);
            }
        }
        for name in [
            "_REQUEST", "_GET", "_POST", "_FILES", "_COOKIE", "_SERVER", "_ENV",
        ] {
            print_gpcse_array(host, &mut o, name);
        }
        o.table_end();
    }
    if flag & INFO_CREDITS != 0 {
        o.hr();
        use crate::ext::standard::credits;
        credits::print_credits(&mut o, credits::CREDITS_ALL & !credits::CREDITS_FULLPAGE);
    }
    if flag & INFO_LICENSE != 0 && o.1 {
        o.section("License");
        o.box_start(false);
        for part in LICENSE_HTML {
            o.print(part);
        }
        o.box_end();
    } else if flag & INFO_LICENSE != 0 {
        o.print(LICENSE_TEXT);
    }
    if o.1 {
        o.print("</div></body></html>");
    }
    o.0
}

/// php_print_info's licence text (phpinfo_as_text).
const LICENSE_TEXT: &str = r#"
License

PHP is free software. You may redistribute it and/or modify it under the
terms of the Modified BSD License (SPDX-License-Identifier: BSD-3-Clause).

Copyright © The PHP Group and Contributors.
Copyright © Zend Technologies Ltd., a subsidiary company of
    Perforce Software, Inc.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
"#;

/// php_print_info's licence text for the HTML form, as in info.c.
const LICENSE_HTML: &[&str] = &[
    "<p>\n",
    "PHP is free software. You may redistribute it and/or modify it under the ",
    "terms of the Modified BSD License (SPDX-License-Identifier: BSD-3-Clause).\n",
    "</p>\n",
    "<p>\n",
    "Copyright &copy; The PHP Group and Contributors.<br>\n",
    "Copyright &copy; Zend Technologies Ltd., a subsidiary company of Perforce Software, Inc.\n",
    "</p>\n",
    "<p>\n",
    "Redistribution and use in source and binary forms, with or without ",
    "modification, are permitted provided that the following conditions are met:\n",
    "</p>\n",
    "<ol>\n",
    "<li>Redistributions of source code must retain the above copyright notice, this ",
    "list of conditions and the following disclaimer.</li>\n",
    "<li>Redistributions in binary form must reproduce the above copyright notice, ",
    "this list of conditions and the following disclaimer in the documentation ",
    "and/or other materials provided with the distribution.</li>\n",
    "<li>Neither the name of the copyright holder nor the names of its ",
    "contributors may be used to endorse or promote products derived from ",
    "this software without specific prior written permission.</li>\n",
    "</ol>\n",
    "<p>\n",
    "THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS \"AS IS\" ",
    "AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE ",
    "IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE ",
    "DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE ",
    "FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL ",
    "DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR ",
    "SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER ",
    "CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, ",
    "OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE ",
    "OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.\n",
    "</p>\n",
];

/// php_info_print_module: one loaded module's heading and its MINFO
/// section.
fn print_module(o: &mut Info, e: &str) {
    o.module_section(e);
    o.table_start();
    if e.eq_ignore_ascii_case("core") {
        o.row(&["PHP Version", version::PHP_VERSION]);
        o.table_end();
        print_ini(o, "core");
    } else if e == "pcre" {
        print_pcre(o);
    } else if e == "openssl" {
        print_openssl(o);
    } else if e == "curl" {
        print_curl(o);
    } else if e == "iconv" {
        print_iconv(o);
    } else if e == "gmp" {
        o.row(&["gmp support", "enabled"]);
        o.row(&["GMP version", crate::ext::gmp::sys::version()]);
    } else if e == "mbstring" {
        print_mbstring(o);
    } else if e == "date" {
        print_date(o);
    } else if e == "session" {
        print_session(o);
    } else if e == "PDO" || e == "pdo_sqlite" {
        let rows = if e == "PDO" {
            crate::ext::pdo::info_rows()
        } else {
            crate::ext::pdo_sqlite::info_rows()
        };
        for (k, v) in rows {
            o.row(&[&k, &v]);
        }
    } else if e == "sqlite3" {
        o.row(&["SQLite3 support", "enabled"]);
        o.row(&["SQLite Library", &crate::ext::pdo_sqlite::sys::libversion()]);
        o.table_end();
        print_ini(o, "sqlite3");
    } else if e == "mysqlnd"
        || e == "mysqli"
        || e == "pdo_mysql"
        || e == "pdo_pgsql"
        || e == "pgsql"
    {
        let rows = match e {
            "mysqlnd" => crate::ext::mysqlnd::info_rows(),
            "mysqli" => crate::ext::mysqli::info_rows(),
            "pdo_pgsql" => crate::ext::pdo_pgsql::info_rows(),
            "pgsql" => crate::ext::pgsql::info_rows(),
            _ => crate::ext::pdo_mysql::info_rows(),
        };
        for (k, v) in rows {
            o.row(&[k, &v]);
        }
        if e == "mysqli" || e == "pgsql" {
            o.table_end();
            print_ini(o, e);
        } else if e == "pdo_mysql" {
            o.table_end();
            print_ini(o, "pdo_mysql");
        }
    } else if matches!(e, "shmop" | "sysvmsg" | "sysvsem" | "sysvshm") {
        o.row(&[&format!("{e} support"), "enabled"]);
    } else if e == "tidy" {
        o.row(&["Tidy support", "enabled"]);
        o.row(&["libTidy Version", &crate::ext::tidy::library_version()]);
        o.row(&["libTidy Release", &crate::ext::tidy::release_date()]);
        o.table_end();
        print_ini(o, "tidy");
    } else if e == "fileinfo" {
        o.row(&["fileinfo support", "enabled"]);
        o.row(&["libmagic", &crate::ext::fileinfo::libmagic_version()]);
    } else if e == "gd" {
        for (k, v) in crate::ext::gd::info_rows() {
            o.row(&[k, &v]);
        }
        o.table_end();
        print_ini(o, "gd");
    } else if e == "intl" {
        for (k, v) in crate::ext::intl::info_rows() {
            o.row(&[k, &v]);
        }
        o.table_end();
        print_ini(o, "intl");
    } else if e == "zip" {
        for (k, v) in crate::ext::zip::info_rows() {
            o.row(&[&k, &v]);
        }
    } else if e == "bz2" {
        for (k, v) in crate::ext::bz2::info_rows() {
            o.row(&[k, &v]);
        }
    } else if e == "readline" {
        o.row(&["Readline Support", "enabled"]);
        let v = crate::ext::readline::library_version();
        o.row(&["Readline library", &String::from_utf8_lossy(&v)]);
    } else if let Some(rows) = static_minfo(e) {
        for (k, v) in rows {
            o.row(&[k, &v]);
        }
    } else if e == "hash" {
        o.row(&["hash support", "enabled"]);
        let mut engines = String::new();
        for a in crate::ext::hash::algo_names() {
            engines.push_str(a);
            engines.push(' ');
        }
        o.row(&["Hashing Engines", &engines]);
        o.table_end();
        o.table_start();
        o.row(&["MHASH support", "Enabled"]);
        o.row(&["MHASH API Version", "Emulated Support"]);
    } else if e == "zlib" {
        // SAFETY: zlibVersion returns a static NUL-terminated string.
        let linked = unsafe { std::ffi::CStr::from_ptr(libz_sys::zlibVersion()) };
        o.row(&["ZLib Support", "enabled"]);
        o.row(&["Stream Wrapper", "compress.zlib://"]);
        o.row(&["Stream Filter", "zlib.inflate, zlib.deflate"]);
        o.row(&["Compiled Version", version::zlib_version()]);
        o.row(&["Linked Version", &linked.to_string_lossy()]);
        o.table_end();
        print_ini(o, "zlib");
    } else if e == "Phar" {
        print_phar(o);
    } else if e == "standard" {
        // PHP_MINFO_FUNCTION(basic), then the directives basic_functions
        // and its submodules register, in php's order.
        o.row(&["Dynamic Library Support", "enabled"]);
        let sendmail = crate::main::ini::ini_value(b"sendmail_path")
            .flatten()
            .unwrap_or_default();
        o.row(&["Path to sendmail", &String::from_utf8_lossy(&sendmail)]);
        o.table_end();
        print_ini(o, "standard");
    } else {
        o.row(&[&format!("{e} support"), "enabled"]);
    }
    if let "bcmath" | "filter" | "readline" | "exif" | "soap" = e {
        o.table_end();
        print_ini(o, e);
    }
    o.table_end();
}

/// The rows of the PHP_MINFO functions that print fixed text and
/// versions, then their ini entries (DISPLAY_INI_ENTRIES).
fn static_minfo(e: &str) -> Option<Vec<(&'static str, String)>> {
    let s = |v: &str| v.to_string();
    let xml = || s(crate::ext::libxml::header_dotted_version());
    Some(match e {
        "bcmath" => vec![("BCMath support", s("enabled"))],
        "calendar" => vec![("Calendar support", s("enabled"))],
        "lexbor" => vec![
            ("Lexbor support", s("active")),
            ("Lexbor version", s(version::LEXBOR_VERSION)),
        ],
        "uri" => vec![
            ("URI support", s("active")),
            (
                "uriparser bundled version",
                s(rhp_csrc::uriparser::version()),
            ),
        ],
        "ftp" => vec![
            ("FTP support", s("enabled")),
            ("FTPS support", s("enabled")),
        ],
        "gettext" => vec![("GetText Support", s("enabled"))],
        "sockets" => vec![("Sockets Support", s("enabled"))],
        "sodium" => crate::ext::sodium::info_rows(),
        "exif" => crate::ext::exif::info_rows(),
        "ctype" => vec![("ctype functions", s("enabled"))],
        "filter" => vec![("Input Validation and Filtering", s("enabled"))],
        "posix" => vec![("POSIX support", s("enabled"))],
        "SPL" => {
            let (interfaces, classes) = crate::ext::spl::class_lists();
            vec![
                ("SPL support", s("enabled")),
                ("Interfaces", interfaces.join(", ")),
                ("Classes", classes.join(", ")),
            ]
        }
        "random" => vec![("Version", s(version::PHP_VERSION))],
        "Reflection" => vec![("Reflection", s("enabled"))],
        "tokenizer" => vec![("Tokenizer Support", s("enabled"))],
        "xmlreader" => vec![("XMLReader", s("enabled"))],
        "xmlwriter" => vec![("XMLWriter", s("enabled"))],
        "soap" => vec![("Soap Client", s("enabled")), ("Soap Server", s("enabled"))],
        "xsl" => crate::ext::xsl::info(),
        "SimpleXML" => vec![
            ("SimpleXML support", s("enabled")),
            ("Schema support", s("enabled")),
        ],
        "libxml" => vec![
            ("libXML support", s("active")),
            ("libXML Compiled Version", xml()),
            (
                "libXML Loaded Version",
                s(crate::ext::libxml::loaded_version()),
            ),
            ("libXML streams", s("enabled")),
        ],
        "xml" => vec![
            ("XML Support", s("active")),
            ("XML Namespace Support", s("active")),
            ("libxml2 Version", xml()),
        ],
        "dom" => vec![
            ("DOM/XML", s("enabled")),
            ("DOM/XML API Version", s("20031129")),
            ("libxml Version", xml()),
            ("HTML Support", s("enabled")),
            ("XPath Support", s("enabled")),
            ("XPointer Support", s("enabled")),
            ("Schema Support", s("enabled")),
            ("RelaxNG Support", s("enabled")),
        ],
        _ => return None,
    })
}

/// The entries registered with zend_ini_boolean_displayer_cb (or one that
/// shows the same).
const BOOLEAN_INI: &[&str] = &[
    "allow_url_fopen",
    "allow_url_include",
    "assert.active",
    "assert.bail",
    "assert.exception",
    "assert.warning",
    "auto_detect_line_endings",
    "auto_globals_jit",
    "display_startup_errors",
    "enable_dl",
    "enable_post_data_reading",
    "error_include_args",
    "expose_php",
    "fatal_error_backtraces",
    "file_uploads",
    "gd.jpeg_ignore_warning",
    "html_errors",
    "ignore_repeated_errors",
    "ignore_repeated_source",
    "ignore_user_abort",
    "implicit_flush",
    "intl.use_exceptions",
    "log_errors",
    "mail.add_x_header",
    "mail.mixed_lf_and_crlf",
    "mbstring.encoding_translation",
    "mbstring.strict_detection",
    "mysqli.allow_local_infile",
    "mysqli.allow_persistent",
    "mysqli.rollback_on_cached_plink",
    "mysqlnd.collect_memory_statistics",
    "mysqlnd.collect_statistics",
    "pcre.jit",
    "pgsql.allow_persistent",
    "pgsql.auto_reset_persistent",
    "pgsql.ignore_notice",
    "pgsql.log_notice",
    "phar.readonly",
    "phar.require_hash",
    "register_argc_argv",
    "report_memleaks",
    "report_zend_debug",
    "session.auto_start",
    "session.cookie_httponly",
    "session.cookie_partitioned",
    "session.cookie_secure",
    "session.lazy_write",
    "session.upload_progress.cleanup",
    "session.upload_progress.enabled",
    "session.use_cookies",
    "session.use_only_cookies",
    "session.use_strict_mode",
    "session.use_trans_sid",
    "short_open_tag",
    "soap.wsdl_cache_enabled",
    "sqlite3.defensive",
    "tidy.clean_output",
    "xmlrpc_errors",
    "zend.detect_unicode",
    "zend.enable_gc",
    "zend.exception_ignore_args",
    "zend.multibyte",
    "zend.signal_check",
    "zlib.output_compression",
];

/// display_errors_mode.
fn display_errors_mode(v: Option<&[u8]>) -> &'static str {
    let named = |v: &[u8]| {
        let v = v.to_ascii_lowercase();
        match &v[..] {
            b"on" | b"yes" | b"true" | b"stdout" => Some(1),
            b"stderr" => Some(2),
            _ => None,
        }
    };
    let mode = v.map_or(1, |v| {
        named(v).unwrap_or_else(|| conv::to_int(&Value::str(v)))
    });
    let cgi_or_cli = matches!(
        &crate::main::sapi::sapi_name()[..],
        "cli" | "cgi" | "phpdbg"
    );
    match mode {
        0 => "Off",
        _ if !cgi_or_cli => "On",
        2 => "STDERR",
        _ => "STDOUT",
    }
}

/// display_ini_entries of `module` (lowercased): the entries it has
/// registered, in the order of php's table.
fn print_ini(o: &mut Info, module: &str) {
    use crate::main::ini;
    let names = ini::module_directives(module);
    if names.is_empty() {
        return;
    }
    o.table_start();
    o.header(&["Directive", "Local Value", "Master Value"]);
    let show = |name: &str, v: Option<Vec<u8>>| {
        let text = |v: &[u8]| String::from_utf8_lossy(v).into_owned();
        if BOOLEAN_INI.contains(&name) {
            let on = v.as_deref().is_some_and(ini::ini_parse_bool);
            return (if on { "On" } else { "Off" }).to_string();
        }
        match v {
            v if name == "display_errors" => display_errors_mode(v.as_deref()).to_string(),
            // (zend_ini_color_displayer_cb writes this in text mode too)
            Some(v) if name.starts_with("highlight.") => {
                format!("<span style=\"color: {0}\">{0}</span>", text(&v))
            }
            // display_link_numbers
            Some(v)
                if v == b"-1"
                    && matches!(
                        name,
                        "mysqli.max_links"
                            | "mysqli.max_persistent"
                            | "pgsql.max_links"
                            | "pgsql.max_persistent"
                    ) =>
            {
                "Unlimited".to_string()
            }
            Some(v) if !v.is_empty() => text(&v),
            _ => "no value".to_string(),
        }
    };
    for name in names {
        let local = show(name, ini::ini_value(name.as_bytes()).flatten());
        let master = show(name, ini::ini_default_value(name.as_bytes()).flatten());
        o.ini_row(&[name, &local, &master], name.starts_with("highlight."));
    }
}

/// ReflectionExtension::info(): php_info_print_module for one module, as the
/// running SAPI prints it.
pub(crate) fn module_info(e: &str) -> Vec<u8> {
    let mut o = Info::for_sapi();
    print_module(&mut o, e);
    o.0
}

/// PHP_MINFO_FUNCTION(pcre), then its ini entries.
fn print_pcre(o: &mut Info) {
    o.row(&[
        "PCRE (Perl Compatible Regular Expressions) Support",
        "enabled",
    ]);
    o.row(&["PCRE Library Version", &crate::ext::pcre::version()]);
    o.row(&["PCRE Unicode Version", &crate::ext::pcre::unicode_version()]);
    let jit = crate::ext::pcre::jit_supported();
    o.row(&["PCRE JIT Support", if jit { "enabled" } else { "disabled" }]);
    if let Some(t) = crate::ext::pcre::jit_target() {
        o.row(&["PCRE JIT Target", &t]);
    }
    o.table_end();
    print_ini(o, "pcre");
}

/// PHP_MINFO_FUNCTION(phar), with its ini entries.
fn print_phar(o: &mut Info) {
    o.row(&["Phar: PHP Archive support", "enabled"]);
    o.row(&["Phar API version", "1.1.1"]); // PHP_PHAR_API_VERSION
    for row in [
        "Phar-based phar archives",
        "Tar-based phar archives",
        "ZIP-based phar archives",
        "gzip compression",
        "bzip2 compression",
        "Native OpenSSL support",
    ] {
        o.row(&[row, "enabled"]);
    }
    o.table_end();
    o.box_start(false);
    let br = if o.1 { "<br />" } else { "\n" };
    o.print("Phar based on pear/PHP_Archive, original concept by Davey Shafik.");
    o.print(br);
    o.print("Phar fully realized by Gregory Beaver and Marcus Boerger.");
    o.print(br);
    o.print("Portions of tar implementation Copyright (c) 2003-2009 Tim Kientzle.");
    o.box_end();
    print_ini(o, "phar");
}

/// PHP_MINFO_FUNCTION(openssl), then its ini entries.
fn print_openssl(o: &mut Info) {
    for (k, v) in crate::ext::openssl::info_rows() {
        o.row(&[k, &v]);
    }
    print_ini(o, "openssl");
}

/// PHP_MINFO_FUNCTION(date), then its ini entries.
fn print_date(o: &mut Info) {
    for (k, v) in crate::ext::date::info_rows() {
        o.row(&[k, &String::from_utf8_lossy(&v)]);
    }
    print_ini(o, "date");
}

/// PHP_MINFO_FUNCTION(session), then its ini entries.
fn print_session(o: &mut Info) {
    o.row(&["Session Support", "enabled"]);
    o.row(&["Registered save handlers", "files user "]);
    o.row(&[
        "Registered serializer handlers",
        "php_serialize php php_binary ",
    ]);
    print_ini(o, "session");
}

/// PHP_MINFO_FUNCTION(curl), then its ini entry.
fn print_curl(o: &mut Info) {
    for row in crate::ext::curl::info_rows() {
        let cols: Vec<&str> = row.iter().map(String::as_str).collect();
        o.row(&cols);
    }
    print_ini(o, "curl");
}

/// PHP_MINFO_FUNCTION(miconv), then its ini entries.
fn print_iconv(o: &mut Info) {
    for (k, v) in crate::ext::iconv::info_rows() {
        o.row(&[k, &v]);
    }
    print_ini(o, "iconv");
}

/// PHP_MINFO(mbstring), with PHP_MINFO(mb_regex).
fn print_mbstring(o: &mut Info) {
    let ini = |name: &str| crate::main::ini::ini_value(name.as_bytes()).flatten();
    let on = |v: &Option<Vec<u8>>| v.as_deref().is_some_and(crate::main::ini::ini_parse_bool);
    o.row(&["Multibyte Support", "enabled"]);
    o.row(&["Multibyte string engine", "libmbfl"]);
    let translation = on(&ini("mbstring.encoding_translation"));
    o.row(&[
        "HTTP input encoding translation",
        if translation { "enabled" } else { "disabled" },
    ]);
    #[cfg(feature = "mbstring-libmbfl")]
    o.row(&["libmbfl version", rhp_mbfl_sys::version()]);
    o.table_start();
    o.header(&["mbstring extension makes use of \"streamable kanji code filter and converter\", which is distributed under the GNU Lesser General Public License version 2.1."]);
    #[cfg(feature = "mbstring-libmbfl")]
    {
        o.table_start();
        o.row(&["Multibyte (japanese) regex support", "enabled"]);
        o.row(&[
            "Multibyte regex (oniguruma) version",
            crate::ext::mbstring::ONIGURUMA_VERSION,
        ]);
    }
    print_ini(o, "mbstring");
}

fn fn_phpinfo(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let flag = match args.first().map(deref) {
        None => INFO_ALL,
        Some(v) => conv::to_int(&v),
    };
    let out = print_info(host, flag);
    host.write_out(&out);
    Ok(Value::Bool(true))
}

fn fn_phpversion(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    // phpversion($extension) returns the ext's version or false; plain → engine.
    match args.first() {
        Some(v) if !matches!(deref(v), Value::Null) => match loaded_ext(&conv::to_str(v)) {
            Some(e) => Ok(Value::str(ext_version(e))),
            None => Ok(Value::Bool(false)),
        },
        _ => Ok(Value::str(crate::version::PHP_VERSION)),
    }
}

fn fn_php_sapi_name(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::str(crate::main::sapi::sapi_name()))
}

/// rhp has no php.ini, so this reports "no scanned files".
fn fn_php_ini_scanned_files(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(crate::main::ini::config_files()
        .1
        .map_or(Value::Bool(false), Value::str))
}

fn fn_php_ini_loaded_file(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(crate::main::ini::config_files()
        .0
        .map_or(Value::Bool(false), Value::str))
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("phpinfo", fn_phpinfo),
            ("php_uname", fn_php_uname),
            ("phpversion", fn_phpversion),
            ("php_sapi_name", fn_php_sapi_name),
            ("php_ini_scanned_files", fn_php_ini_scanned_files),
            ("php_ini_loaded_file", fn_php_ini_loaded_file),
        ],
    );
}

/// `php --ri main`: display_ini_entries(NULL), the directives of module
/// number 0 (Core's).
pub(crate) fn core_ini_info() -> Vec<u8> {
    let mut o = Info::for_sapi();
    print_ini(&mut o, "core");
    o.table_end();
    o.0
}
