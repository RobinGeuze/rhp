//! The engines as built-in web servers (`php -S`, `rhp -S`), for passes with
//! `server = true`: one process answers the whole corpus, so it also shows
//! what a request leaves behind for the next one, and runs with opcache's
//! shared cache when the pass's `ini` enables it.

use super::*;
use std::net::{TcpListener, TcpStream};
use std::process::Child;

/// The CLI engine behind a CGI command: `rhp --cgi` serves as `rhp`, and
/// `php-cgi` as the `php` next to it (on CI both are the `-n` shims).
pub(super) fn command(mut cgi: Vec<String>) -> Vec<String> {
    if cgi.last().is_some_and(|a| a == "--cgi") {
        cgi.pop();
    }
    let exe = PathBuf::from(&cgi[0]);
    if exe.file_name().is_some_and(|n| n == "php-cgi") {
        let php = exe.with_file_name("php");
        cgi[0] = if php.is_file() {
            php.to_string_lossy().into_owned()
        } else {
            crate::php_bin()
        };
    }
    cgi
}

pub(super) fn free_port() -> Result<u16, String> {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|e| format!("no free port: {e}"))
}

/// Routes a request as [`script_for`] does: the `.php` file the path names
/// (the server runs it when the router returns false), else the front
/// controller. The server's own rules would answer 404 for a path like
/// `/sitemap.xml` that the application serves.
const ROUTER: &str = r#"<?php
$_SERVER['DOCUMENT_ROOT'] = '{DOCROOT}';
if (str_ends_with(explode('?', $_SERVER['REQUEST_URI'], 2)[0], '.php')
    && is_file('{DOCROOT}' . explode('?', $_SERVER['REQUEST_URI'], 2)[0])) {
    return false;
}
$_SERVER['SCRIPT_FILENAME'] = '{FRONT}';
$_SERVER['SCRIPT_NAME'] = $_SERVER['PHP_SELF'] = '{NAME}';
unset($_SERVER['PATH_INFO']);
chdir(dirname('{FRONT}'));
require '{FRONT}';
"#;

/// A running server; killed when dropped.
pub(super) struct Server {
    pub(super) label: &'static str,
    child: Child,
    port: u16,
    log: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    pub(super) fn start(
        app: &App,
        engine: &Engine,
        pass_env: &[(String, String)],
        port: u16,
        scratch: &Path,
    ) -> Result<Server, String> {
        let io = |e: std::io::Error| format!("{} -S: {e}", engine.cmd[0]);
        let router = scratch.join("router.php");
        let text = ROUTER
            .replace("{DOCROOT}", &app.docroot.to_string_lossy())
            .replace("{FRONT}", &app.front.to_string_lossy())
            .replace("{NAME}", &app.script_name);
        fs::write(&router, text).map_err(io)?;
        let log = scratch.join("server.log");
        let out = fs::File::create(&log).map_err(io)?;
        let child = Command::new(&engine.cmd[0])
            .args(&engine.cmd[1..])
            .args(["-S", &format!("127.0.0.1:{port}"), "-t"])
            .arg(&app.docroot)
            .arg(&router)
            .env_clear()
            .envs(base_env())
            .envs(pass_env.iter().map(|(k, v)| (k, v)))
            .current_dir(&app.docroot)
            .stdin(Stdio::null())
            .stdout(out.try_clone().map_err(io)?)
            .stderr(out)
            .spawn()
            .map_err(io)?;
        let mut server = Server {
            label: engine.label,
            child,
            port,
            log,
        };
        for _ in 0..200 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return Ok(server);
            }
            if server.child.try_wait().map_err(io)?.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let said = fs::read_to_string(&server.log).unwrap_or_default();
        Err(format!("{} -S did not start: {said}", engine.cmd[0]))
    }

    pub(super) fn request(&self, req: &Request, b: &Built, timeout: Duration) -> Response {
        let mut head = format!(
            "{} {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n",
            req.method, b.uri
        );
        if req.sends_body(b.body.len()) {
            head.push_str(&format!(
                "Content-Type: {}\r\nContent-Length: {}\r\n",
                req.content_type(),
                b.body.len()
            ));
        }
        if !b.cookie.is_empty() {
            head.push_str(&format!("Cookie: {}\r\n", b.cookie));
        }
        for (k, v) in &b.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("\r\n");
        let mut out = Vec::new();
        let sent = TcpStream::connect(("127.0.0.1", self.port)).and_then(|mut s| {
            s.set_read_timeout(Some(timeout))?;
            s.write_all(head.as_bytes())?;
            s.write_all(&b.body)?;
            s.read_to_end(&mut out)
        });
        let mut r = parse_http(&out);
        if let Err(e) = sent {
            r.error = Some(format!("the server did not answer: {e}"));
        }
        r
    }

    /// Stop the server and return what it logged, without its own lines
    /// about connections and requests (they hold the client's port).
    pub(super) fn stop(mut self) -> Vec<u8> {
        let died = matches!(self.child.try_wait(), Ok(Some(_)));
        let _ = self.child.kill();
        let _ = self.child.wait();
        let mut log = own_log(&fs::read(&self.log).unwrap_or_default());
        if died {
            log.extend_from_slice(b"<the server died>\n");
        }
        log
    }
}

/// An HTTP response as [`parse_response`] sees a CGI one: the status line
/// becomes the `Status` header.
fn parse_http(out: &[u8]) -> Response {
    let line = out.iter().position(|&c| c == b'\n').unwrap_or(0);
    let status = String::from_utf8_lossy(&out[..line]).into_owned();
    match status.strip_prefix("HTTP/1.1 ") {
        Some(s) => {
            let mut cgi = format!("Status: {}\r\n", s.trim_end()).into_bytes();
            cgi.extend_from_slice(&out[line + 1..]);
            parse_response(&cgi)
        }
        None => Response {
            body: out.to_vec(),
            error: Some("no HTTP response".into()),
            ..Response::default()
        },
    }
}

fn own_log(log: &[u8]) -> Vec<u8> {
    let stamp = r"^\[\w{3} \w{3} [ \d]\d \d\d:\d\d:\d\d \d{4}\] ";
    let own = regex(&format!(
        r"{stamp}(?:(?:127\.0\.0\.1|\[::1\]):\d+ (?:Accepted|Closing|Closed without sending a request|\[\d+\]: )|PHP \S+ Development Server)"
    ))
    .expect("builtin regex");
    let stamp = regex(stamp).expect("builtin regex");
    let mut out = Vec::new();
    for line in log.split_inclusive(|&c| c == b'\n') {
        if own.captures_all(line).is_empty() {
            out.extend_from_slice(&regex_replace(&stamp, line, b""));
        }
    }
    out
}
