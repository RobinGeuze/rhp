//! `rhp-difftest app`: differential web-request harness over the pinned
//! fixture apps (`tests/apps/apps.toml`).
//!
//! Each app has a request corpus (`tests/apps/<app>/requests.toml`). The
//! corpus runs through two CGI engines, one after the other, against the
//! **same absolute app path**: the reference `php-cgi -n -d opcache.enable=0`
//! and the candidate (`rhp --cgi`). Before each engine the app's writable
//! state (caches, logs, sessions, compiled views) is restored from one
//! pristine snapshot, so neither engine sees what the other wrote, and
//! absolute paths baked into caches are identical. Both engines get the same
//! scrubbed environment (`env -i` plus a fixed list and the CGI variables).
//!
//! Responses are parsed into status, ordered headers and body, then put
//! through *named* normalization rules (HTTP dates, cookie `expires=`, the
//! php version in `X-Powered-By`, Laravel's encrypted cookies decrypted with
//! the app's fixed `APP_KEY`, consistent alpha-renaming of session ids and
//! CSRF tokens, log timestamps); the report says which rules fired. The files
//! each engine wrote are diffed too, as the pseudo-request `@files`.
//!
//! `--check-known <file>` is a ratchet like `phpt`'s: listed request ids must
//! stay SAME.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime};

use rhp_builtins::pcre::Pattern as Regex;

use crate::phpt::split_cgi;
use crate::{read_known, replace_bytes};
use clock::{Clock, Window};
use server::Server;

mod clock;
mod server;

// ---------------------------------------------------------------------------
// manifest + corpus
// ---------------------------------------------------------------------------

/// One `[[app]]` entry of `apps.toml`, resolved to absolute paths.
struct App {
    name: String,
    root: PathBuf,
    docroot: PathBuf,
    /// Absolute path of the front controller (`SCRIPT_FILENAME`).
    front: PathBuf,
    /// `SCRIPT_NAME`: the front controller relative to the docroot.
    script_name: String,
}

/// How the pristine state is produced before the engines run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Warmup {
    /// Use the state `apps.py setup` left.
    None,
    /// Clear `warmup_clear`, run the whole corpus once through the
    /// reference CGI engine, drop `warmup_drop`, snapshot the result.
    Corpus,
}

struct Mask {
    name: String,
    re: Regex,
    replace: Vec<u8>,
    /// Where it applies: any of "headers", "body", "stderr", "files", "paths"
    /// (the names of written files), "database" (the dump of `--database`,
    /// which "files" leaves alone).
    targets: Vec<String>,
    /// The passes it applies in (`pass = [...]`); empty means every pass.
    passes: Vec<String>,
}

/// One run of the whole corpus under its own conditions. The corpus always
/// has the `default` pass; `[[pass]]` tables add more, e.g. one with
/// `APP_DEBUG=1` in the environment, or one that starts from an empty cache.
#[derive(Clone, Debug)]
struct Pass {
    name: String,
    /// Extra environment for every request of the pass (warm-up included).
    env: Vec<(String, String)>,
    warmup: Warmup,
    /// State dirs emptied right before the pristine snapshot.
    clear: Vec<String>,
    /// Only these request ids (with the flows they need); `None` = all.
    only: Option<BTreeSet<String>>,
    /// `server = true`: one `php -S` / `rhp -S` process answers the whole
    /// corpus, instead of one CGI process per request ([`server`]).
    server: bool,
    /// More `-d` settings, after `opcache.enable=0` and the corpus's `ini`.
    ini: Vec<String>,
}

impl Pass {
    /// The id a verdict has in reports and known-passing lists:
    /// `<pass>/<id>`, or the bare id in the default pass.
    fn key(&self, id: &str) -> String {
        if self.name == "default" {
            id.to_string()
        } else {
            format!("{}/{id}", self.name)
        }
    }

    /// The requests this pass runs, in corpus order: all, or those `only`
    /// names plus every request of their flows (a flow's later steps need
    /// its earlier ones).
    fn select<'r>(&self, requests: &'r [Request]) -> Vec<&'r Request> {
        let Some(only) = &self.only else {
            return requests.iter().collect();
        };
        let flows: BTreeSet<&str> = requests
            .iter()
            .filter(|r| only.contains(&r.id))
            .filter_map(|r| r.flow.as_deref())
            .collect();
        requests
            .iter()
            .filter(|r| {
                only.contains(&r.id) || r.flow.as_deref().is_some_and(|f| flows.contains(f))
            })
            .collect()
    }
}

/// A value a request takes from its response for later requests
/// (`{grab:NAME}`, `{grab-json:NAME}`): the nonce or token a page prints.
struct Grab {
    name: String,
    /// Searched in `Name: value` header lines, a blank line and the body;
    /// capture group 1 is the value.
    re: Regex,
    /// The value is HTML-escaped text (an attribute): unescape it.
    html: bool,
}

struct Request {
    id: String,
    method: String,
    /// Path plus query string, as `REQUEST_URI`.
    uri: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    content_type: Option<String>,
    /// Requests sharing a flow share a cookie jar (per engine); a request
    /// without one starts with an empty jar.
    flow: Option<String>,
    /// The status the reference must answer with (`status = 404`); without
    /// it, any status below 500. See [`reference_failures`].
    status: Option<u16>,
    /// Per-pass overrides of `status` (`pass_status = { debug = 500 }`).
    pass_status: BTreeMap<String, u16>,
    /// `warmup = false`: left out of the warm-up run, for a request whose
    /// effect must not be in the pristine state (a comment posted twice
    /// is a duplicate).
    in_warmup: bool,
    grab: Vec<Grab>,
}

impl Request {
    /// Whether the request carries a body (an empty one included).
    fn sends_body(&self, len: usize) -> bool {
        len > 0 || matches!(&*self.method, "POST" | "PUT" | "PATCH")
    }

    fn content_type(&self) -> &str {
        self.content_type
            .as_deref()
            .unwrap_or("application/x-www-form-urlencoded")
    }

    /// The status the reference must answer with in `pass`.
    fn expected_status(&self, pass: &str) -> Option<u16> {
        self.pass_status.get(pass).copied().or(self.status)
    }
}

struct Corpus {
    state: Vec<String>,
    warmup_clear: Vec<String>,
    warmup_drop: Vec<String>,
    ini: Vec<String>,
    /// `clock = true`: mask the times of the run ([`clock`]).
    clock: bool,
    /// `body_length = true`: a `Content-Length` that is the size of the body
    /// is shown as `<BODY>`, for pages whose random ids vary in length.
    body_length: bool,
    tokens: Vec<Regex>,
    masks: Vec<Mask>,
    /// `default` first, then the `[[pass]]` tables in order.
    passes: Vec<Pass>,
    /// Laravel's `APP_KEY` (decoded), when the app encrypts its cookies.
    laravel_key: Option<Vec<u8>>,
    requests: Vec<Request>,
}

fn str_of(t: &toml::Table, k: &str) -> Option<String> {
    t.get(k).and_then(|v| v.as_str()).map(String::from)
}

fn strs_of(t: &toml::Table, k: &str) -> Result<Vec<String>, String> {
    match t.get(k) {
        None => Ok(Vec::new()),
        Some(toml::Value::Array(a)) => a
            .iter()
            .map(|v| {
                v.as_str()
                    .map(String::from)
                    .ok_or_else(|| format!("{k}: expected strings"))
            })
            .collect(),
        Some(_) => Err(format!("{k}: expected an array of strings")),
    }
}

fn regex(p: &str) -> Result<Regex, String> {
    Regex::new(p, 0).map_err(|e| format!("bad regex {p:?}: {e}"))
}

/// `KEY=value` from a dotenv file (no interpolation; quotes stripped).
fn dotenv_value(path: &Path, key: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    text.lines().find_map(|l| {
        let (k, v) = l.trim().split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
    })
}

fn load_corpus(app: &App, path: &Path) -> Result<Corpus, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let t: toml::Table = text
        .parse()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let warmup = match str_of(&t, "warmup").as_deref() {
        None | Some("none") => Warmup::None,
        Some("corpus") => Warmup::Corpus,
        Some(w) => return Err(format!("warmup: unknown mode {w:?} (none | corpus)")),
    };
    let tokens = strs_of(&t, "tokens")?
        .iter()
        .map(|p| regex(p))
        .collect::<Result<_, _>>()?;
    let mut masks = Vec::new();
    for m in t
        .get("mask")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let m = m.as_table().ok_or("mask: expected tables")?;
        masks.push(Mask {
            name: str_of(m, "name").ok_or("mask: needs a name")?,
            re: regex(&str_of(m, "pattern").ok_or("mask: needs a pattern")?)?,
            replace: str_of(m, "replace").unwrap_or_default().into_bytes(),
            targets: match strs_of(m, "in")? {
                v if v.is_empty() => vec!["body".into()],
                v => v,
            },
            passes: strs_of(m, "pass")?,
        });
    }
    let mut passes = vec![Pass {
        name: "default".into(),
        env: Vec::new(),
        warmup,
        clear: Vec::new(),
        only: None,
        server: false,
        ini: Vec::new(),
    }];
    for p in t
        .get("pass")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let p = p.as_table().ok_or("pass: expected tables")?;
        let name = str_of(p, "name").ok_or("pass: needs a name")?;
        let ok = !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        // php-cgi and candidate are --out's folder names for the default pass.
        let reserved = matches!(name.as_str(), "php-cgi" | "candidate");
        if !ok || reserved || passes.iter().any(|q| q.name == name) {
            return Err(format!(
                "pass {name:?}: duplicate, reserved or not [a-z0-9-]+"
            ));
        }
        let mut env = Vec::new();
        if let Some(e) = p.get("env") {
            let e = e.as_table().ok_or("pass env: expected a table")?;
            for (k, v) in e {
                let v = v
                    .as_str()
                    .ok_or_else(|| format!("pass {name}: env {k} must be a string"))?;
                env.push((k.clone(), v.to_string()));
            }
        }
        let warmup = match str_of(p, "warmup").as_deref() {
            None => warmup,
            Some("none") => Warmup::None,
            Some("corpus") => Warmup::Corpus,
            Some(w) => return Err(format!("pass {name}: unknown warmup {w:?}")),
        };
        let only = match p.get("only") {
            None => None,
            Some(_) => Some(strs_of(p, "only")?.into_iter().collect()),
        };
        passes.push(Pass {
            name,
            env,
            warmup,
            clear: strs_of(p, "clear")?,
            only,
            server: match p.get("server") {
                None => false,
                Some(v) => v.as_bool().ok_or("pass server: must be true or false")?,
            },
            ini: strs_of(p, "ini")?,
        });
    }
    let known = |n: &String| passes.iter().any(|p| &p.name == n);
    for m in &masks {
        if let Some(bad) = m.passes.iter().find(|n| !known(n)) {
            return Err(format!("mask {}: no pass {bad:?}", m.name));
        }
    }
    let laravel_key = match str_of(&t, "encrypted_cookies").as_deref() {
        None => None,
        Some("laravel") => {
            let raw = dotenv_value(&app.root.join(".env"), "APP_KEY")
                .ok_or("encrypted_cookies = \"laravel\" but no APP_KEY in .env")?;
            let key = match raw.strip_prefix("base64:") {
                Some(b) => b64(b).ok_or("APP_KEY: bad base64")?,
                None => raw.into_bytes(),
            };
            Some(key)
        }
        Some(k) => return Err(format!("encrypted_cookies: unknown kind {k:?}")),
    };
    let mut requests = Vec::new();
    let mut ids = BTreeSet::new();
    for r in t
        .get("request")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let r = r.as_table().ok_or("request: expected tables")?;
        let id = str_of(r, "id").ok_or("request: needs an id")?;
        if id.starts_with('@') || !ids.insert(id.clone()) {
            return Err(format!("request id {id:?}: duplicate or reserved"));
        }
        let headers = strs_of(r, "headers")?
            .iter()
            .map(|h| {
                h.split_once(':')
                    .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                    .ok_or_else(|| format!("{id}: header {h:?} has no ':'"))
            })
            .collect::<Result<_, _>>()?;
        let mut pass_status = BTreeMap::new();
        if let Some(ps) = r.get("pass_status") {
            let ps = ps
                .as_table()
                .ok_or_else(|| format!("{id}: pass_status must be a table"))?;
            for (k, v) in ps {
                let n = v
                    .as_integer()
                    .and_then(|n| u16::try_from(n).ok())
                    .ok_or_else(|| format!("{id}: pass_status.{k} must be an HTTP status code"))?;
                pass_status.insert(k.clone(), n);
            }
        }
        let mut grab = Vec::new();
        for g in r
            .get("grab")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            let g = g
                .as_table()
                .ok_or_else(|| format!("{id}: grab: expected tables"))?;
            let need = |k: &str| str_of(g, k).ok_or_else(|| format!("{id}: grab needs a {k}"));
            grab.push(Grab {
                name: need("name")?,
                re: regex(&need("pattern")?)?,
                html: g.get("html").and_then(|v| v.as_bool()).unwrap_or(false),
            });
        }
        requests.push(Request {
            grab,
            pass_status,
            in_warmup: match r.get("warmup") {
                None => true,
                Some(v) => v
                    .as_bool()
                    .ok_or_else(|| format!("{id}: warmup must be true or false"))?,
            },
            method: str_of(r, "method").unwrap_or_else(|| "GET".into()),
            uri: str_of(r, "path").ok_or_else(|| format!("{id}: needs a path"))?,
            headers,
            body: str_of(r, "body").unwrap_or_default().into_bytes(),
            content_type: str_of(r, "content_type"),
            flow: str_of(r, "flow"),
            status: match r.get("status") {
                None => None,
                Some(v) => Some(
                    v.as_integer()
                        .and_then(|n| u16::try_from(n).ok())
                        .ok_or_else(|| format!("{id}: status must be an HTTP status code"))?,
                ),
            },
            id,
        });
    }
    for r in &requests {
        if let Some(bad) = r
            .pass_status
            .keys()
            .find(|n| !passes.iter().any(|p| &&p.name == n))
        {
            return Err(format!("{}: pass_status names no pass {bad:?}", r.id));
        }
    }
    Ok(Corpus {
        state: strs_of(&t, "state")?,
        warmup_clear: strs_of(&t, "warmup_clear")?,
        warmup_drop: strs_of(&t, "warmup_drop")?,
        ini: strs_of(&t, "ini")?,
        clock: t.get("clock").and_then(|v| v.as_bool()).unwrap_or(false),
        body_length: t
            .get("body_length")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        tokens,
        masks,
        passes,
        laravel_key,
        requests,
    })
}

/// The manifest to use: `--manifest`, else `tests/apps/apps.toml` above the
/// working directory, else the one in this source tree.
fn find_manifest(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return Some(p.to_path_buf());
    }
    let mut dir = std::env::current_dir().ok();
    while let Some(d) = dir {
        let m = d.join("tests/apps/apps.toml");
        if m.is_file() {
            return Some(m);
        }
        dir = d.parent().map(Path::to_path_buf);
    }
    let m = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/apps/apps.toml");
    m.is_file().then_some(m)
}

/// Resolve `target` (a manifest name, or an app directory) to its app.
fn resolve_app(target: &str, manifest: Option<&Path>) -> Result<App, String> {
    let as_dir = Path::new(target);
    let (manifest, name) = if as_dir.is_dir() && as_dir.join("requests.toml").is_file() {
        let dir = as_dir
            .canonicalize()
            .map_err(|e| format!("{target}: {e}"))?;
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let m = match manifest {
            Some(m) => m.to_path_buf(),
            None => dir.parent().unwrap_or(&dir).join("apps.toml"),
        };
        (m, name)
    } else {
        let m = find_manifest(manifest).ok_or("no tests/apps/apps.toml found (pass --manifest)")?;
        (m, target.to_string())
    };
    let text = fs::read_to_string(&manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let t: toml::Table = text
        .parse()
        .map_err(|e| format!("{}: {e}", manifest.display()))?;
    let entries = t
        .get("app")
        .and_then(|v| v.as_array())
        .ok_or("apps.toml: no [[app]]")?;
    let entry = entries
        .iter()
        .filter_map(|e| e.as_table())
        .find(|e| str_of(e, "name").as_deref() == Some(name.as_str()))
        .ok_or_else(|| format!("app {name:?} is not in {}", manifest.display()))?;
    let root = manifest
        .parent()
        .unwrap_or(Path::new("."))
        .join(&name)
        .canonicalize()
        .map_err(|e| format!("app dir for {name}: {e}"))?;
    let docroot = root.join(str_of(entry, "docroot").unwrap_or_else(|| "public".into()));
    let front =
        root.join(str_of(entry, "front_controller").unwrap_or_else(|| "public/index.php".into()));
    let script_name = format!(
        "/{}",
        front
            .strip_prefix(&docroot)
            .map_err(|_| format!("{name}: front_controller is outside the docroot"))?
            .to_string_lossy()
    );
    Ok(App {
        name,
        root,
        docroot,
        front,
        script_name,
    })
}

// ---------------------------------------------------------------------------
// app state: snapshot / restore / written-file diff
// ---------------------------------------------------------------------------

/// The files and directories (with mtimes) under an app's state dirs.
#[derive(Default)]
struct Snapshot {
    dirs: BTreeMap<PathBuf, Option<SystemTime>>,
    files: BTreeMap<PathBuf, (Vec<u8>, Option<SystemTime>)>,
}

fn take_snapshot(root: &Path, state: &[String]) -> Snapshot {
    fn walk(root: &Path, rel: &Path, snap: &mut Snapshot) {
        let p = root.join(rel);
        if p.is_file() {
            // A state entry can be a single file (`config/reference.php`).
            if let Ok(data) = fs::read(&p) {
                let mtime = fs::metadata(&p).ok().and_then(|m| m.modified().ok());
                snap.files.insert(rel.to_path_buf(), (data, mtime));
            }
            return;
        }
        let Ok(entries) = fs::read_dir(&p) else {
            return;
        };
        let mtime = fs::metadata(&p).ok().and_then(|m| m.modified().ok());
        snap.dirs.insert(rel.to_path_buf(), mtime);
        for e in entries.flatten() {
            let sub = rel.join(e.file_name());
            match e.file_type() {
                Ok(t) if t.is_dir() => walk(root, &sub, snap),
                Ok(t) if t.is_file() => {
                    if let Ok(data) = fs::read(root.join(&sub)) {
                        let mtime = e.metadata().ok().and_then(|m| m.modified().ok());
                        snap.files.insert(sub, (data, mtime));
                    }
                }
                _ => {}
            }
        }
    }
    let mut snap = Snapshot::default();
    for s in state {
        walk(root, Path::new(s), &mut snap);
    }
    snap
}

/// The app's database on a server (`--database <cmd>`): state like the state
/// dirs. `<cmd> dump` prints it as SQL text, which `<cmd> load` takes on stdin
/// to fill the database anew. A pass starts from the text of the pristine
/// state, and the text an engine leaves is a written file named `@database`.
struct Database(Vec<String>);

const DATABASE_FILE: &str = "@database";

impl Database {
    fn run(&self, what: &str, input: &[u8]) -> Result<Vec<u8>, String> {
        let fail = |e: &dyn std::fmt::Display| format!("{} {what}: {e}", self.0.join(" "));
        let mut child = Command::new(&self.0[0])
            .args(&self.0[1..])
            .arg(what)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| fail(&e))?;
        let mut stdin = child.stdin.take().expect("piped");
        let input = input.to_vec();
        // (A thread: neither side may wait for the other's pipe.)
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
        let out = child.wait_with_output().map_err(|e| fail(&e))?;
        let _ = writer.join();
        if !out.status.success() {
            return Err(fail(&out.status));
        }
        Ok(out.stdout)
    }
}

/// [`take_snapshot`] with the database, when the app has one.
fn snapshot(root: &Path, state: &[String], db: Option<&Database>) -> Result<Snapshot, String> {
    let mut snap = take_snapshot(root, state);
    if let Some(db) = db {
        let text = db.run("dump", b"")?;
        snap.files.insert(DATABASE_FILE.into(), (text, None));
    }
    Ok(snap)
}

/// [`restore_snapshot`] with the database, when the app has one.
fn restore(
    root: &Path,
    state: &[String],
    db: Option<&Database>,
    snap: &Snapshot,
) -> Result<(), String> {
    restore_snapshot(root, state, snap).map_err(|e| format!("restoring app state: {e}"))?;
    if let (Some(db), Some((text, _))) = (db, snap.files.get(Path::new(DATABASE_FILE))) {
        db.run("load", text)?;
    }
    Ok(())
}

/// Put the state dirs back exactly as `snap` has them (mtimes included:
/// Blade and Twig decide freshness by them, and Drupal names a compiled
/// template after its directory's).
fn restore_snapshot(root: &Path, state: &[String], snap: &Snapshot) -> std::io::Result<()> {
    for s in state {
        let p = root.join(s);
        match fs::symlink_metadata(&p) {
            Ok(m) if m.is_dir() => fs::remove_dir_all(&p)?,
            Ok(_) => fs::remove_file(&p)?,
            Err(_) => {}
        }
    }
    for d in snap.dirs.keys() {
        fs::create_dir_all(root.join(d))?;
    }
    for (rel, (data, mtime)) in &snap.files {
        if rel == Path::new(DATABASE_FILE) {
            continue;
        }
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&p, data)?;
        if let Some(t) = mtime {
            let _ = fs::File::options()
                .write(true)
                .open(&p)
                .and_then(|f| f.set_modified(*t));
        }
    }
    // Last: a file or directory made inside one changes its time.
    for (d, mtime) in &snap.dirs {
        if let Some(t) = mtime {
            fs::File::open(root.join(d))?.set_modified(*t)?;
        }
    }
    Ok(())
}

/// Files an engine run created, changed (`Some(new content)`) or deleted
/// (`None`), relative to the pristine snapshot.
fn written_files(pristine: &Snapshot, after: &Snapshot) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    for (p, (data, _)) in &after.files {
        if pristine.files.get(p).map(|(d, _)| d) != Some(data) {
            out.insert(p.clone(), Some(data.clone()));
        }
    }
    for p in pristine.files.keys() {
        if !after.files.contains_key(p) {
            out.insert(p.clone(), None);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// running one request through a CGI engine
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Engine {
    label: &'static str,
    /// Program and leading args; the request goes in through the environment.
    cmd: Vec<String>,
}

#[derive(Clone, Default, Debug, PartialEq)]
struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    stderr: Vec<u8>,
    /// Set when the engine did not produce a CGI response (spawn failure,
    /// timeout, signal, no header block).
    error: Option<String>,
}

/// The fixed part of every request's environment: nothing from the
/// harness's own environment leaks in except PATH and HOME.
fn base_env() -> Vec<(String, String)> {
    let mut env = vec![
        ("TZ".to_string(), "UTC".to_string()),
        ("LANG".to_string(), "C".to_string()),
    ];
    for k in ["PATH", "HOME"] {
        if let Ok(v) = std::env::var(k) {
            env.push((k.to_string(), v));
        }
    }
    env
}

/// The script a request runs and its `SCRIPT_NAME`: the `.php` file under
/// the docroot that the path names (`/wp-login.php`), as a web server's
/// `location ~ \.php(/|$)` does, and what follows it (`/rest.php/v1/page`) as
/// `PATH_INFO`; any other path goes to the front controller.
fn script_for<'a>(app: &App, uri: &'a str) -> (PathBuf, String, Option<&'a str>) {
    let path = uri.split_once('?').map_or(uri, |(p, _)| p);
    let (script, info) = match path.find(".php/") {
        Some(i) => (&path[..i + 4], Some(&path[i + 4..])),
        None => (path, None),
    };
    if script.ends_with(".php") && !script.split('/').any(|c| c == "..") {
        let file = app.docroot.join(script.trim_start_matches('/'));
        if file.is_file() {
            return (file, script.to_string(), info);
        }
    }
    (app.front.clone(), app.script_name.clone(), None)
}

/// The CGI/1.1 environment for one request.
fn cgi_env(app: &App, req: &Request, b: &Built) -> Vec<(String, String)> {
    let (method, uri, body_len, cookie) = (&*req.method, &*b.uri, b.body.len(), &*b.cookie);
    let query = uri.split_once('?').map_or("", |(_, q)| q);
    let mut env = base_env();
    let mut set = |k: &str, v: &str| env.push((k.to_string(), v.to_string()));
    set("REDIRECT_STATUS", "1");
    set("GATEWAY_INTERFACE", "CGI/1.1");
    set("SERVER_SOFTWARE", "rhp-difftest");
    set("SERVER_PROTOCOL", "HTTP/1.1");
    set("SERVER_NAME", "localhost");
    set("SERVER_PORT", "80");
    set("REMOTE_ADDR", "127.0.0.1");
    set("REMOTE_PORT", "50000");
    set("REQUEST_METHOD", method);
    set("REQUEST_URI", uri);
    set("QUERY_STRING", query);
    set("DOCUMENT_ROOT", &app.docroot.to_string_lossy());
    let (script, script_name, info) = script_for(app, uri);
    set("SCRIPT_FILENAME", &script.to_string_lossy());
    set("SCRIPT_NAME", &script_name);
    if let Some(info) = info {
        set(
            "PATH_INFO",
            &String::from_utf8_lossy(&url_decode(&info.replace('+', "%2B"))),
        );
    }
    set("HTTP_HOST", "localhost");
    if req.sends_body(body_len) {
        set("CONTENT_TYPE", req.content_type());
        set("CONTENT_LENGTH", &body_len.to_string());
    }
    if !cookie.is_empty() {
        set("HTTP_COOKIE", cookie);
    }
    env
}

/// `Some-Header` → `HTTP_SOME_HEADER`.
fn header_var(name: &str) -> String {
    let mut v = String::from("HTTP_");
    v.extend(name.chars().map(|c| {
        if c == '-' {
            '_'
        } else {
            c.to_ascii_uppercase()
        }
    }));
    v
}

fn run_engine(
    engine: &Engine,
    cwd: &Path,
    env: &[(String, String)],
    stdin: &[u8],
    timeout: Duration,
) -> Response {
    let mut cmd = Command::new(&engine.cmd[0]);
    cmd.args(&engine.cmd[1..])
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return Response {
                error: Some(format!("spawn {}: {e}", engine.cmd[0])),
                ..Response::default()
            }
        }
    };
    let input = stdin.to_vec();
    let mut pipe_in = child.stdin.take();
    let writer = std::thread::spawn(move || {
        if let Some(p) = pipe_in.as_mut() {
            let _ = p.write_all(&input);
        }
    });
    let reader = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out_t = reader(
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
    );
    let err_t = reader(
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(2)),
            _ => {
                let _ = child.kill();
                timed_out = true;
                break child.wait().ok();
            }
        }
    };
    let _ = writer.join();
    let stdout = out_t.join().unwrap_or_default();
    let stderr = err_t.join().unwrap_or_default();
    let mut resp = parse_response(&stdout);
    resp.stderr = stderr;
    if timed_out {
        resp.error = Some("timeout".into());
    } else if let Some(sig) = status.and_then(|s| std::os::unix::process::ExitStatusExt::signal(&s))
    {
        resp.error = Some(format!("killed by signal {sig}"));
    } else if let Some(e) = &mut resp.error {
        // Say what the engine printed instead of a response.
        let said = [&resp.body, &resp.stderr].into_iter().find_map(|b| {
            let s = String::from_utf8_lossy(b);
            s.lines()
                .find(|l| !l.trim().is_empty())
                .map(|l| l.chars().take(100).collect::<String>())
        });
        if let Some(said) = said {
            e.push_str(&format!(": {said}"));
        }
    }
    resp
}

/// Split CGI output into status, headers and body. The status comes from a
/// `Status:` header (default 200), which stays in the header list: it is
/// part of what the engine wrote.
fn parse_response(out: &[u8]) -> Response {
    let Some((head, body)) = split_cgi(out) else {
        return Response {
            body: out.to_vec(),
            error: Some("no CGI header block".into()),
            ..Response::default()
        };
    };
    let mut status = 200;
    let mut headers = Vec::new();
    for line in String::from_utf8_lossy(head).split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        let (k, v) = line.split_once(':').unwrap_or((line, ""));
        let v = v.trim_start();
        if k.eq_ignore_ascii_case("status") {
            status = v
                .split_whitespace()
                .next()
                .and_then(|c| c.parse().ok())
                .unwrap_or(0);
        }
        headers.push((k.to_string(), v.to_string()));
    }
    Response {
        status,
        headers,
        body: body.to_vec(),
        ..Response::default()
    }
}

// ---------------------------------------------------------------------------
// cookies
// ---------------------------------------------------------------------------

/// One engine's cookie jar for a flow: name → raw (still url-encoded) value.
#[derive(Default, Clone)]
struct Jar(BTreeMap<String, String>);

impl Jar {
    fn update(&mut self, headers: &[(String, String)]) {
        for (k, v) in headers {
            if !k.eq_ignore_ascii_case("set-cookie") {
                continue;
            }
            let mut parts = v.split(';');
            let Some((name, value)) = parts.next().and_then(|nv| nv.split_once('=')) else {
                continue;
            };
            let (name, value) = (name.trim(), value.trim());
            let expired = value == "deleted"
                || parts.any(|a| {
                    let a = a.trim().to_ascii_lowercase();
                    a.strip_prefix("max-age=")
                        .is_some_and(|n| n.parse::<i64>().is_ok_and(|n| n <= 0))
                });
            if expired {
                self.0.remove(name);
            } else {
                self.0.insert(name.to_string(), value.to_string());
            }
        }
    }

    fn header(&self) -> String {
        self.0
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

fn url_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match b[i] {
            b'%' if i + 2 < b.len() => match (hex(b[i + 1]), hex(b[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                _ => out.push(b'%'),
            },
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    out
}

fn b64(s: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .ok()
}

/// Decrypt one Laravel `Encrypter` payload (base64 JSON with `iv`, `value`,
/// `mac`): verify the HMAC-SHA256 over `iv . value`, then AES-256-CBC.
/// `Err` says why it isn't a valid payload under `key`.
fn laravel_decrypt(payload: &[u8], key: &[u8]) -> Result<Vec<u8>, &'static str> {
    use cbc::cipher::{block_padding::Pkcs7, BlockModeDecrypt, KeyIvInit};
    use hmac::{digest::KeyInit, Mac};
    let json = b64(std::str::from_utf8(payload).map_err(|_| "not utf-8")?).ok_or("not base64")?;
    let json = String::from_utf8(json).map_err(|_| "not json")?;
    let field = |name: &str| -> Option<String> {
        let at = json.find(&format!("\"{name}\":\""))? + name.len() + 4;
        let end = json[at..].find('"')? + at;
        Some(json[at..end].replace("\\/", "/"))
    };
    let (iv, value, mac) = match (field("iv"), field("value"), field("mac")) {
        (Some(i), Some(v), Some(m)) => (i, v, m),
        _ => return Err("not an encrypter payload"),
    };
    let mut h = hmac::Hmac::<sha2::Sha256>::new_from_slice(key).map_err(|_| "bad key")?;
    h.update(iv.as_bytes());
    h.update(value.as_bytes());
    let want: String = h
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if want != mac {
        return Err("bad mac");
    }
    let iv = b64(&iv).ok_or("bad iv")?;
    let mut buf = b64(&value).ok_or("bad value")?;
    cbc::Decryptor::<aes::Aes256>::new_from_slices(key, &iv)
        .map_err(|_| "bad key/iv length")?
        .decrypt_padded::<Pkcs7>(&mut buf)
        .map(<[u8]>::to_vec)
        .map_err(|_| "bad padding")
}

/// A Laravel cookie's plaintext without its `CookieValuePrefix`
/// (`hash_hmac('sha1', name.'v2', key).'|'`).
fn strip_cookie_prefix(plain: &[u8]) -> &[u8] {
    match plain.iter().position(|&b| b == b'|') {
        Some(40) if plain[..40].iter().all(u8::is_ascii_hexdigit) => &plain[41..],
        _ => plain,
    }
}

/// The values one engine's responses gave so far ([`Grab`]).
type Grabs = HashMap<String, String>;

/// Take the request's grabs from its response. One that does not match
/// removes the name: the request that needs it is then reported as not sent.
fn take_grabs(grabs: &mut Grabs, wanted: &[Grab], r: &Response) {
    if wanted.is_empty() {
        return;
    }
    let mut hay: Vec<u8> = r
        .headers
        .iter()
        .flat_map(|(k, v)| format!("{k}: {v}\n").into_bytes())
        .collect();
    hay.push(b'\n');
    hay.extend_from_slice(&r.body);
    for g in wanted {
        let found =
            g.re.captures_all(&hay)
                .first()
                .and_then(|c| c.get(1).copied().flatten())
                .map(|(s, e)| String::from_utf8_lossy(&hay[s..e]).into_owned());
        match found {
            Some(v) => grabs.insert(g.name.clone(), if g.html { html_unescape(&v) } else { v }),
            None => grabs.remove(&g.name),
        };
    }
}

/// The entities htmlspecialchars() writes.
fn html_unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// `s` as a JSON string, quotes included.
fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Expand `{cookie:NAME}` (the jar's url-decoded value), `{cookie-plain:NAME}`
/// (decrypted, prefix stripped), `{grab:NAME}` and `{grab-json:NAME}` (as a
/// JSON string, quotes included) in `s`. Other braces are text.
fn expand(s: &str, jar: &Jar, grabs: &Grabs, key: Option<&[u8]>) -> Result<Vec<u8>, String> {
    const KINDS: [&str; 4] = ["{cookie:", "{cookie-plain:", "{grab:", "{grab-json:"];
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(at) = rest.find('{') {
        out.extend_from_slice(&rest.as_bytes()[..at]);
        let tail = &rest[at..];
        if !KINDS.iter().any(|k| tail.starts_with(k)) {
            out.push(b'{');
            rest = &tail[1..];
            continue;
        }
        let grabbed = |name: &str| {
            grabs
                .get(name)
                .ok_or_else(|| format!("no earlier response gave {name:?}"))
        };
        let Some(end) = tail.find('}') else {
            out.extend_from_slice(tail.as_bytes());
            return Ok(out);
        };
        let inner = &tail[1..end];
        let value = if let Some(name) = inner.strip_prefix("cookie:") {
            let raw = jar
                .0
                .get(name)
                .ok_or_else(|| format!("no cookie {name:?} in the jar"))?;
            url_decode(raw)
        } else if let Some(name) = inner.strip_prefix("cookie-plain:") {
            let raw = jar
                .0
                .get(name)
                .ok_or_else(|| format!("no cookie {name:?} in the jar"))?;
            let key = key.ok_or("{cookie-plain:} needs encrypted_cookies")?;
            let plain = laravel_decrypt(&url_decode(raw), key)
                .map_err(|e| format!("cookie {name:?}: {e}"))?;
            strip_cookie_prefix(&plain).to_vec()
        } else if let Some(name) = inner.strip_prefix("grab-json:") {
            json_string(grabbed(name)?).into_bytes()
        } else {
            let name = inner.strip_prefix("grab:").unwrap_or(inner);
            grabbed(name)?.clone().into_bytes()
        };
        out.extend_from_slice(&value);
        rest = &tail[end + 1..];
    }
    out.extend_from_slice(rest.as_bytes());
    Ok(out)
}

// ---------------------------------------------------------------------------
// normalization
// ---------------------------------------------------------------------------

/// Replace every match of `re` with `rep`, where `$1`..`$9` in `rep` are
/// capture groups.
fn regex_replace(re: &Regex, hay: &[u8], rep: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(hay.len());
    let mut last = 0;
    for caps in re.captures_all(hay) {
        let Some((start, end)) = caps[0] else {
            continue;
        };
        out.extend_from_slice(&hay[last..start]);
        let mut i = 0;
        while i < rep.len() {
            if rep[i] == b'$' && i + 1 < rep.len() && rep[i + 1].is_ascii_digit() {
                let n = (rep[i + 1] - b'0') as usize;
                if let Some((s, e)) = caps.get(n).copied().flatten() {
                    out.extend_from_slice(&hay[s..e]);
                }
                i += 2;
            } else {
                out.push(rep[i]);
                i += 1;
            }
        }
        last = end;
    }
    out.extend_from_slice(&hay[last..]);
    out
}

/// Built-in timestamp masks for logs and stderr: Monolog/Symfony ISO 8601
/// (`[2026-11-01T12:00:00.123456+00:00]`) and Laravel's `[2026-11-01 12:00:00]`.
fn log_timestamp_masks() -> Vec<Regex> {
    [
        r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?(?:[+-]\d\d:\d\d|Z)",
        r"\d{4}-\d\d-\d\d \d\d:\d\d:\d\d(?:\.\d+)?",
    ]
    .iter()
    .map(|p| regex(p).expect("builtin regex"))
    .collect()
}

/// Normalizes one engine's run. Token numbering is by first appearance
/// within the run, so equal tokens stay equal across headers, bodies,
/// later requests and written files, and both engines number alike when
/// they behave alike.
struct Normalizer<'a> {
    corpus: &'a Corpus,
    /// The pass being normalized (masks can be limited to passes).
    pass: &'a str,
    /// `(engine's PHP_VERSION, the candidate's)` for `X-Powered-By`.
    version: Option<(String, String)>,
    tokens: Vec<(Vec<u8>, String)>,
    timestamps: Vec<Regex>,
    clock: Option<Clock>,
    fired: BTreeSet<String>,
}

impl<'a> Normalizer<'a> {
    fn new(corpus: &'a Corpus, pass: &'a str, version: Option<(String, String)>) -> Self {
        Normalizer {
            corpus,
            pass,
            version,
            tokens: Vec::new(),
            timestamps: log_timestamp_masks(),
            clock: None,
            fired: BTreeSet::new(),
        }
    }

    fn register(&mut self, tok: &[u8]) {
        // Too short to be a random token: renaming it would rewrite text.
        if tok.len() < 8 || self.tokens.iter().any(|(t, _)| t == tok) {
            return;
        }
        let name = format!("<TOK{}>", self.tokens.len() + 1);
        self.tokens.push((tok.to_vec(), name));
    }

    fn rename(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = data.to_vec();
        // Longest first, so a token containing another is replaced whole.
        let mut order: Vec<&(Vec<u8>, String)> = self.tokens.iter().collect();
        order.sort_by_key(|(t, _)| std::cmp::Reverse(t.len()));
        for (t, name) in order {
            let next = replace_bytes(&out, t, name.as_bytes());
            if next != out {
                self.fired.insert("token-rename".into());
                out = next;
            }
        }
        out
    }

    fn masks(&mut self, target: &str, data: Vec<u8>) -> Vec<u8> {
        let mut out = data;
        for m in &self.corpus.masks {
            let in_pass = m.passes.is_empty() || m.passes.iter().any(|p| p == self.pass);
            if in_pass && m.targets.iter().any(|t| t == target) {
                let next = regex_replace(&m.re, &out, &m.replace);
                if next != out {
                    self.fired.insert(format!("mask:{}", m.name));
                    out = next;
                }
            }
        }
        out
    }

    /// The times of the run, when the corpus asks for it.
    fn times(&mut self, data: Vec<u8>) -> Vec<u8> {
        match self.clock.as_ref().and_then(|c| c.mask(&data)) {
            Some(out) => {
                self.fired.insert("clock".into());
                out
            }
            None => data,
        }
    }

    /// Every timestamp in a log or written file; with `clock`, only the
    /// run's.
    fn timestamps(&mut self, data: Vec<u8>) -> Vec<u8> {
        if self.clock.is_some() {
            return self.times(data);
        }
        let mut out = data;
        for re in &self.timestamps {
            let next = regex_replace(re, &out, b"<TIMESTAMP>");
            if next != out {
                self.fired.insert("log-timestamp".into());
                out = next;
            }
        }
        out
    }

    fn response(&mut self, r: &Response) -> Response {
        let mut r = r.clone();
        for (k, v) in &mut r.headers {
            let lk = k.to_ascii_lowercase();
            // `Date` is always the time of the response (xmlrpc.php writes
            // its own, with `+0000`); the others only when they are dates.
            let dated = match lk.as_str() {
                "date" => true,
                "last-modified" | "expires" => v.contains(" GMT"),
                _ => false,
            };
            if dated {
                *v = "<HTTPDATE>".into();
                self.fired.insert("date-header".into());
            }
            if self.corpus.body_length && lk == "content-length" && *v == r.body.len().to_string() {
                *v = "<BODY>".into();
                self.fired.insert("body-length".into());
            }
            if lk == "x-powered-by" {
                if let Some((ours, theirs)) = &self.version {
                    let from = format!("PHP/{ours}");
                    if ours != theirs && v.contains(&from) {
                        *v = v.replace(&from, &format!("PHP/{theirs}"));
                        self.fired.insert("php-version".into());
                    }
                }
            }
            if lk == "set-cookie" {
                // `expires=` and a positive `Max-Age=` both count from the
                // time of the request; `Max-Age=0` (a deletion) stays.
                let re = regex(r"(?i)(;\s*expires=)[^;]*").unwrap();
                let next = regex_replace(&re, v.as_bytes(), b"$1<DATE>");
                let re = regex(r"(?i)(;\s*max-age=)[1-9][0-9]*").unwrap();
                let next =
                    String::from_utf8_lossy(&regex_replace(&re, &next, b"$1<SECS>")).into_owned();
                if next != *v {
                    self.fired.insert("cookie-expires".into());
                    *v = next;
                }
                if let Some(key) = &self.corpus.laravel_key {
                    if let Some(nv) = self.decrypt_cookie(v, key) {
                        *v = nv;
                    }
                }
            }
        }
        // Collect tokens from headers then body, then rename everywhere.
        let head: Vec<u8> = r
            .headers
            .iter()
            .flat_map(|(k, v)| format!("{k}: {v}\n").into_bytes())
            .collect();
        self.collect(&head);
        self.collect(&r.body);
        for (_, v) in &mut r.headers {
            let nv = self.rename(v.as_bytes());
            let nv = self.times(nv);
            let nv = self.masks("headers", nv);
            *v = String::from_utf8_lossy(&nv).into_owned();
        }
        let body = self.rename(&r.body);
        let body = self.times(body);
        r.body = self.masks("body", body);
        let stderr = self.rename(&r.stderr);
        let stderr = self.timestamps(stderr);
        r.stderr = self.masks("stderr", stderr);
        r
    }

    /// `name=<encrypted>; attrs` → `name=decrypted(<plaintext>); attrs`, with
    /// the plaintext's value registered as a token.
    fn decrypt_cookie(&mut self, header: &str, key: &[u8]) -> Option<String> {
        let (nv, attrs) = header.split_once(';').unwrap_or((header, ""));
        let (name, value) = nv.split_once('=')?;
        let raw = url_decode(value);
        let shown = match laravel_decrypt(&raw, key) {
            Ok(plain) => {
                let v = strip_cookie_prefix(&plain).to_vec();
                let prefix = plain[..plain.len() - v.len()].to_vec();
                self.register(&v);
                let mut s = String::from_utf8_lossy(&prefix).into_owned();
                s.push_str(&String::from_utf8_lossy(&v));
                format!("decrypted({s})")
            }
            Err("not base64" | "not json" | "not utf-8" | "not an encrypter payload") => {
                return None
            }
            Err(e) => format!("undecryptable({e})"),
        };
        self.fired.insert("laravel-cookie".into());
        let attrs = if attrs.is_empty() {
            String::new()
        } else {
            format!(";{attrs}")
        };
        Some(format!("{name}={shown}{attrs}"))
    }

    /// Register every corpus `tokens` capture in `hay`.
    fn collect(&mut self, hay: &[u8]) {
        let found: Vec<Vec<u8>> = self
            .corpus
            .tokens
            .iter()
            .flat_map(|re| {
                re.captures_all(hay)
                    .into_iter()
                    .filter_map(|c| c.get(1).copied().flatten().map(|(s, e)| hay[s..e].to_vec()))
                    .collect::<Vec<_>>()
            })
            .collect();
        for t in found {
            self.register(&t);
        }
    }

    /// Every written file, taken in the order of their renamed paths: a
    /// session file is named by its random id, so the raw order would
    /// number the tokens first seen inside them differently per engine.
    fn files(
        &mut self,
        written: &BTreeMap<PathBuf, Option<Vec<u8>>>,
    ) -> BTreeMap<String, Option<Vec<u8>>> {
        let mut order: Vec<(Vec<u8>, &PathBuf)> = written
            .keys()
            .map(|p| (self.rename(p.to_string_lossy().as_bytes()), p))
            .collect();
        order.sort();
        order
            .into_iter()
            .map(|(_, p)| self.file(p, &written[p]))
            .collect()
    }

    fn file(&mut self, path: &Path, data: &Option<Vec<u8>>) -> (String, Option<Vec<u8>>) {
        // A database's tokens are collected from its dump: the raw pages
        // can order the same rows differently.
        let data = data.as_ref().map(|d| match sqlite_dump(d) {
            Some(dump) => {
                self.fired.insert("sqlite-dump".into());
                dump
            }
            None => d.clone(),
        });
        if let Some(d) = &data {
            self.collect(d);
        }
        let p = self.rename(path.to_string_lossy().as_bytes());
        let p = self.masks("paths", p);
        let p = String::from_utf8_lossy(&p).into_owned();
        let data = data.map(|d| {
            let d = self.rename(&d);
            if path == Path::new(DATABASE_FILE) {
                // Its times are data: `align_times` compares them.
                return self.masks("database", d);
            }
            let d = self.timestamps(d);
            self.masks("files", d)
        });
        (p, data)
    }
}

/// A time in a database dump: `(start, end, unix seconds, digits of the
/// fraction)`. A Unix time is one of 2023 to 2033, for a date and time any
/// year; a date and time is read as UTC, whatever zone the app writes.
type Time = (usize, usize, f64, usize);

fn times(text: &[u8]) -> Vec<Time> {
    let re = regex(
        r"(?<!\d)(?:(\d{4})-(\d\d)-(\d\d)[ T](\d\d):(\d\d):(\d\d)(?:\.(\d+))?|1[789]\d{8})(?!\d)",
    )
    .expect("builtin regex");
    let mut out = Vec::new();
    for caps in re.captures_all(text) {
        let Some((start, end)) = caps[0] else {
            continue;
        };
        let num = |i: usize| -> Option<i64> {
            let (s, e) = caps.get(i).copied().flatten()?;
            std::str::from_utf8(&text[s..e]).ok()?.parse().ok()
        };
        let (secs, digits) = match (num(1), num(2), num(3), num(4), num(5), num(6)) {
            (Some(y), Some(m), Some(d), Some(h), Some(i), Some(s)) => {
                // Days since 1970-01-01 of a Gregorian date (years from March).
                let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
                let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 719_469;
                let digits = caps.get(7).copied().flatten().map_or(0, |(s, e)| e - s);
                (days * 86400 + h * 3600 + i * 60 + s, digits)
            }
            _ => match std::str::from_utf8(&text[start..end]).map(str::parse) {
                Ok(Ok(n)) => (n, 0),
                _ => continue,
            },
        };
        out.push((start, end, secs as f64, digits));
    }
    out
}

/// Seconds since the epoch.
fn unix(t: SystemTime) -> f64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// Compare the times in what two runs left in the database. The runs were
/// not at the same time, so a time that depends on the clock differs by as
/// much as their starts do, give or take what a run lasts (`slack`): a login,
/// a cache entry's expiry, tomorrow's cron job. Such a pair becomes
/// `<TIME>` in both texts. Any other time stays and must be equal: data, or
/// a wrong zone, year or expiry.
fn align_times(a: &[u8], b: &[u8], start: [f64; 2], slack: f64) -> (Vec<u8>, Vec<u8>) {
    // Line by line, so that a line only one run has does not shift the rest.
    let (la, lb) = (split_lines(a), split_lines(b));
    let (ta, tb) = (
        la.iter().map(|l| times(l)).collect::<Vec<_>>(),
        lb.iter().map(|l| times(l)).collect::<Vec<_>>(),
    );
    if la.len() != lb.len() {
        return (a.to_vec(), b.to_vec());
    }
    let (mut oa, mut ob) = (Vec::new(), Vec::new());
    for i in 0..la.len() {
        let (mut pa, mut pb) = (0, 0);
        if ta[i].len() == tb[i].len() {
            for (x, y) in ta[i].iter().zip(&tb[i]) {
                let same_run_time = ((x.2 - start[0]) - (y.2 - start[1])).abs() <= slack;
                if la[i][x.0..x.1] != lb[i][y.0..y.1] && x.3 == y.3 && same_run_time {
                    oa.extend_from_slice(&la[i][pa..x.0]);
                    ob.extend_from_slice(&lb[i][pb..y.0]);
                    oa.extend_from_slice(b"<TIME>");
                    ob.extend_from_slice(b"<TIME>");
                    (pa, pb) = (x.1, y.1);
                }
            }
        }
        oa.extend_from_slice(&la[i][pa..]);
        ob.extend_from_slice(&lb[i][pb..]);
    }
    (oa, ob)
}

fn split_lines(text: &[u8]) -> Vec<&[u8]> {
    text.split_inclusive(|c| *c == b'\n').collect()
}

const SQLITE_MAGIC: &[u8] = b"SQLite format 3\0";

/// A dump with the blobs that hold text (`X'48692c'`) as that text (`X'Hi,'`,
/// control characters and backslashes escaped), so that the masks for tokens
/// and times reach serialized values. (sqlite3 3.54 writes `x'..'`, older
/// ones `X'..'`: always `X` here.)
fn readable_blobs(dump: &[u8]) -> Vec<u8> {
    let re = regex("([xX])'((?:[0-9a-fA-F]{2})*)'").expect("builtin regex");
    let mut out = Vec::with_capacity(dump.len());
    let mut last = 0;
    for caps in re.captures_all(dump) {
        let (Some((x, _)), Some((s, e))) = (caps[1], caps[2]) else {
            continue;
        };
        out.extend_from_slice(&dump[last..x]);
        out.extend_from_slice(b"X'");
        last = s;
        let nibble = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
        let bytes: Vec<u8> = dump[s..e]
            .chunks(2)
            .map(|p| nibble(p[0]) << 4 | nibble(p[1]))
            .collect();
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        for c in text.chars() {
            if c.is_control() || c == '\\' {
                out.extend(c.escape_default().map(|c| c as u8));
            } else {
                out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
            }
        }
        last = e;
    }
    out.extend_from_slice(&dump[last..]);
    out
}

/// A SQLite database file as `sqlite3 .dump` prints it: its schema and
/// rows as SQL text, without the page layout, free lists and change
/// counter, which differ between any two runs. `None` when `data` is not a
/// SQLite database; the dump's own error text when it can't be dumped.
fn sqlite_dump(data: &[u8]) -> Option<Vec<u8>> {
    if !data.starts_with(SQLITE_MAGIC) {
        return None;
    }
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("rhp-app-dump-{}-{n}.sqlite", std::process::id()));
    let out = fs::write(&tmp, data).and_then(|()| {
        // Not -readonly: a database in WAL mode needs its -shm file made.
        Command::new("sqlite3")
            .arg(&tmp)
            .arg(".dump")
            .stdin(Stdio::null())
            .output()
    });
    for suffix in ["", "-wal", "-shm"] {
        let mut file = tmp.clone().into_os_string();
        file.push(suffix);
        let _ = fs::remove_file(file);
    }
    Some(match out {
        Ok(o) if o.status.success() => readable_blobs(&o.stdout),
        Ok(o) => format!(
            "<sqlite3 .dump failed: {}>\n",
            String::from_utf8_lossy(&o.stderr).trim()
        )
        .into_bytes(),
        Err(e) => format!("<sqlite3 .dump: {e}>\n").into_bytes(),
    })
}

// ---------------------------------------------------------------------------
// a whole engine run
// ---------------------------------------------------------------------------

struct EngineRun {
    /// Raw responses, in corpus order (`Err` = the request couldn't be sent).
    responses: Vec<Result<Response, String>>,
    written: BTreeMap<PathBuf, Option<Vec<u8>>>,
    /// What a `server = true` pass's server logged (see [`Server::stop`]).
    log: Vec<u8>,
    window: Window,
    /// When the first request started, and what all of them took.
    started: SystemTime,
    took: Duration,
}

type Env = Vec<(String, String)>;

/// How a run's requests reach the engine.
enum Via<'a> {
    /// A new CGI process per request.
    Cgi(&'a Engine),
    /// One built-in web server for all of them.
    Server(&'a Server),
}

/// One request with its placeholders expanded.
struct Built {
    uri: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    cookie: String,
}

fn build_request(
    req: &Request,
    jar: &Jar,
    grabs: &Grabs,
    key: Option<&[u8]>,
) -> Result<Built, String> {
    let text =
        |s: &str| expand(s, jar, grabs, key).map(|v| String::from_utf8_lossy(&v).into_owned());
    Ok(Built {
        uri: text(&req.uri)?,
        headers: req
            .headers
            .iter()
            .map(|(k, v)| Ok((k.clone(), text(v)?)))
            .collect::<Result<_, String>>()?,
        body: expand(&String::from_utf8_lossy(&req.body), jar, grabs, key)?,
        cookie: jar.header(),
    })
}

/// Send one request to a new CGI process.
fn run_cgi(
    app: &App,
    engine: &Engine,
    req: &Request,
    b: &Built,
    pass_env: &[(String, String)],
    timeout: Duration,
) -> Response {
    let mut env: Env = cgi_env(app, req, b);
    env.extend(pass_env.iter().cloned());
    for (k, v) in &b.headers {
        env.push((header_var(k), v.clone()));
    }
    let script = script_for(app, &b.uri).0;
    let cwd = script.parent().unwrap_or(&app.root);
    run_engine(engine, cwd, &env, &b.body, timeout)
}

fn run_corpus(
    app: &App,
    corpus: &Corpus,
    pass: &Pass,
    via: &Via,
    warmup: bool,
    timeout: Duration,
    verbose: bool,
) -> Vec<Result<Response, String>> {
    let mut jars: HashMap<String, Jar> = HashMap::new();
    let mut grabs = Grabs::new();
    let label = match via {
        Via::Cgi(e) => e.label,
        Via::Server(s) => s.label,
    };
    let mut out = Vec::new();
    for req in pass.select(&corpus.requests) {
        if warmup && !req.in_warmup {
            continue;
        }
        let mut jar = req
            .flow
            .as_ref()
            .and_then(|f| jars.get(f).cloned())
            .unwrap_or_default();
        let built = build_request(req, &jar, &grabs, corpus.laravel_key.as_deref());
        let resp = built.map(|b| {
            let started = Instant::now();
            let r = match via {
                Via::Cgi(engine) => run_cgi(app, engine, req, &b, &pass.env, timeout),
                Via::Server(server) => server.request(req, &b, timeout),
            };
            if verbose {
                eprintln!(
                    "  [{}] {} {} {} -> {} ({:.0} ms)",
                    label,
                    pass.key(&req.id),
                    req.method,
                    req.uri,
                    r.status,
                    started.elapsed().as_secs_f64() * 1000.0
                );
            }
            r
        });
        if let Ok(r) = &resp {
            jar.update(&r.headers);
            take_grabs(&mut grabs, &req.grab, r);
        }
        if let Some(f) = &req.flow {
            jars.insert(f.clone(), jar);
        }
        out.push(resp);
    }
    out
}

/// `PHP_VERSION` as a CGI engine reports it (one request to a scratch script).
fn engine_version(engine: &Engine, scratch: &Path) -> Option<String> {
    let script = scratch.join("version.php");
    fs::write(&script, "<?php echo PHP_VERSION;").ok()?;
    let mut env = base_env();
    for (k, v) in [
        ("REDIRECT_STATUS", "1"),
        ("REQUEST_METHOD", "GET"),
        ("SCRIPT_FILENAME", &*script.to_string_lossy()),
        ("SCRIPT_NAME", "/version.php"),
        ("REQUEST_URI", "/version.php"),
        ("QUERY_STRING", ""),
    ] {
        env.push((k.to_string(), v.to_string()));
    }
    let r = run_engine(engine, scratch, &env, b"", Duration::from_secs(30));
    let v = String::from_utf8_lossy(&r.body).trim().to_string();
    (r.error.is_none() && !v.is_empty() && v.len() < 40).then_some(v)
}

// ---------------------------------------------------------------------------
// comparison + report
// ---------------------------------------------------------------------------

/// A response as comparable text: status line, headers, blank, body, then
/// stderr (if any) after a marker line.
fn render(r: &Result<Response, String>) -> String {
    match r {
        Err(e) => format!("<request not sent: {e}>\n"),
        Ok(r) => {
            let mut s = String::new();
            if let Some(e) = &r.error {
                s.push_str(&format!("<engine error: {e}>\n"));
            }
            s.push_str(&format!("status {}\n", r.status));
            for (k, v) in &r.headers {
                s.push_str(&format!("{k}: {v}\n"));
            }
            s.push('\n');
            s.push_str(&String::from_utf8_lossy(&r.body));
            if !r.stderr.is_empty() {
                s.push_str("\n--- stderr ---\n");
                s.push_str(&String::from_utf8_lossy(&r.stderr));
            }
            s
        }
    }
}

/// Where two normalized responses first differ, in one line.
fn first_difference(a: &Result<Response, String>, b: &Result<Response, String>) -> String {
    let short = |s: &str| -> String {
        let s: String = s.chars().take(70).collect();
        format!("{s:?}")
    };
    match (a, b) {
        (Ok(a), Ok(b)) => {
            if a.error != b.error {
                return format!("engine error: {:?} vs {:?}", a.error, b.error);
            }
            if a.status != b.status {
                return format!("status {} vs {}", a.status, b.status);
            }
            if a.headers != b.headers {
                let n = a.headers.len().max(b.headers.len());
                for i in 0..n {
                    let (x, y) = (a.headers.get(i), b.headers.get(i));
                    if x != y {
                        let show = |h: Option<&(String, String)>| {
                            h.map_or("<none>".to_string(), |(k, v)| short(&format!("{k}: {v}")))
                        };
                        return format!("header #{}: {} vs {}", i + 1, show(x), show(y));
                    }
                }
            }
            for (what, x, y) in [("body", &a.body, &b.body), ("stderr", &a.stderr, &b.stderr)] {
                if x != y {
                    let (xs, ys) = (String::from_utf8_lossy(x), String::from_utf8_lossy(y));
                    let (mut xl, mut yl) = (xs.split('\n'), ys.split('\n'));
                    let mut line = 1;
                    loop {
                        match (xl.next(), yl.next()) {
                            (Some(p), Some(q)) if p == q => line += 1,
                            (p, q) => {
                                return format!(
                                    "{what} line {line}: {} vs {}",
                                    short(p.unwrap_or("<eof>")),
                                    short(q.unwrap_or("<eof>"))
                                )
                            }
                        }
                    }
                }
            }
            "identical".into()
        }
        (a, b) => format!(
            "{} vs {}",
            a.as_ref().err().map_or("sent".to_string(), |e| e.clone()),
            b.as_ref().err().map_or("sent".to_string(), |e| e.clone())
        ),
    }
}

/// `(php's PHP_VERSION, rhp's)` when they are different patch releases of one
/// minor version: php was released and rhp not bumped yet. Then
/// [`only_version`] forgives the version itself, and nothing else
/// (tests/apps/version_gap.py does the same for the other harnesses).
fn version_gap(pair: Option<&(String, String)>) -> Option<(&str, &str)> {
    let (r, c) = pair?;
    let minor = |v: &str| {
        v.splitn(3, '.')
            .take(2)
            .map(String::from)
            .collect::<Vec<_>>()
    };
    (r != c && minor(r) == minor(c)).then_some((r, c))
}

/// Whether `a` (php's) and `b` (rhp's) are equal but for php's version in
/// `a` where `b` has rhp's.
fn only_version(a: &[u8], b: &[u8], (ours, theirs): (&str, &str)) -> bool {
    // A whole version, not part of a longer number.
    let at = |s: &[u8], i: usize, v: &str| {
        let digit = |k: usize| s.get(k).is_some_and(u8::is_ascii_digit);
        let end = i + v.len();
        s[i..].starts_with(v.as_bytes())
            && !(i > 0 && digit(i - 1))
            && !(i > 1 && s[i - 1] == b'.' && digit(i - 2))
            && !digit(end)
            && !(s.get(end) == Some(&b'.') && digit(end + 1))
    };
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if at(a, i, ours) && at(b, j, theirs) {
            i += ours.len();
            j += theirs.len();
        } else if a[i] == b[j] {
            i += 1;
            j += 1;
        } else {
            return false;
        }
    }
    i == a.len() && j == b.len()
}

/// [`only_version`] for two normalized responses.
fn response_only_version(a: &Response, b: &Response, gap: (&str, &str)) -> bool {
    a.status == b.status
        && a.error == b.error
        && a.headers.len() == b.headers.len()
        && a.headers
            .iter()
            .zip(&b.headers)
            .all(|(x, y)| x.0 == y.0 && only_version(x.1.as_bytes(), y.1.as_bytes(), gap))
        && only_version(&a.body, &b.body, gap)
        && only_version(&a.stderr, &b.stderr, gap)
}

/// The rule name of a result [`only_version`] forgave.
const VERSION_RULE: &str = "PHP_VERSION-differs";

/// Requests the reference php-cgi did not answer the way the corpus says it
/// does: not sent, no CGI response (spawn failure, timeout, startup noise),
/// or the wrong status (any 5xx when the request names none). Such a run
/// says nothing about the candidate: a broken php-cgi setup (a missing
/// extension, an unwritable cache) would otherwise just turn every request
/// DIFF, or worse, SAME when both engines print the same error page.
fn reference_failures(
    requests: &[&Request],
    pass: &str,
    responses: &[Result<Response, String>],
) -> Vec<String> {
    requests
        .iter()
        .zip(responses)
        .filter_map(|(req, r)| {
            let why = match r {
                Err(e) => format!("not sent: {e}"),
                Ok(r) => match (&r.error, req.expected_status(pass)) {
                    (Some(e), _) => e.clone(),
                    (None, Some(want)) if r.status != want => {
                        format!("status {} (the corpus expects {want})", r.status)
                    }
                    (None, None) if r.status >= 500 => format!("status {}", r.status),
                    _ => return None,
                },
            };
            Some(format!("{} {} {}: {why}", req.id, req.method, req.uri))
        })
        .collect()
}

struct Verdict {
    id: String,
    same: bool,
    detail: String,
    rules: BTreeSet<String>,
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

const USAGE: &str = "\
usage: rhp-difftest app <app-name | app-dir>... [options]

Runs each app's request corpus (tests/apps/<app>/requests.toml) through the
reference php-cgi and a candidate CGI engine, one after the other on the same
app path, and compares the normalized responses and written files.

  --manifest <file>      apps manifest (default: tests/apps/apps.toml above the cwd)
  --php-cgi <bin>        reference (default: env RHP_PHP_CGI, else php-cgi next to php)
  --candidate <cmd>      candidate CGI command, split on whitespace (default:
                         `<rhp> --cgi`, rhp next to this binary or env RHP_BIN);
                         both engines get `-n -d opcache.enable=0` and the
                         corpus `ini` as `-d` args, the request via the env
  --timeout <secs>       per-request timeout (default: 60)
  --check-known <file>   exit 1 if a listed request id is not SAME (one app only)
  --write-known <file>   write the SAME request ids (one app only)
  --out <dir>            write each engine's normalized responses + a diff summary
  --database <cmd>       the app's database, on a server, is state too: `<cmd> dump`
                         prints it as SQL, `<cmd> load` fills it from stdin
                         (tests/apps/mysql_apps.py); compared under @files
  --pass <name>          run only this pass of the corpus (repeatable; default:
                         every pass: `default` and the corpus `[[pass]]` tables)
  --verbose              log every request as it runs
";

struct Opts {
    targets: Vec<String>,
    manifest: Option<PathBuf>,
    php_cgi: Option<PathBuf>,
    candidate: Option<String>,
    timeout: u64,
    check_known: Option<PathBuf>,
    write_known: Option<PathBuf>,
    out: Option<PathBuf>,
    /// `--pass`: run only these passes (default: all).
    passes: Vec<String>,
    /// `--database <cmd>`: see [`Database`].
    database: Option<String>,
    verbose: bool,
}

fn parse_opts(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        targets: Vec::new(),
        manifest: None,
        php_cgi: None,
        candidate: std::env::var("RHP_CGI_CANDIDATE").ok(),
        timeout: 60,
        check_known: None,
        write_known: None,
        out: None,
        passes: Vec::new(),
        database: None,
        verbose: false,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{a} needs a value"))
        };
        match a.as_str() {
            "--manifest" => o.manifest = Some(val()?.into()),
            "--php-cgi" => o.php_cgi = Some(val()?.into()),
            "--candidate" => o.candidate = Some(val()?),
            "--timeout" => {
                o.timeout = val()?
                    .parse()
                    .map_err(|_| "--timeout needs seconds".to_string())?
            }
            "--check-known" => o.check_known = Some(val()?.into()),
            "--write-known" => o.write_known = Some(val()?.into()),
            "--out" => o.out = Some(val()?.into()),
            "--pass" => o.passes.push(val()?),
            "--database" => o.database = Some(val()?),
            "--verbose" | "-v" => o.verbose = true,
            "-h" | "--help" => return Err(String::new()),
            s if s.starts_with('-') => return Err(format!("unknown option {s:?}")),
            s => o.targets.push(s.to_string()),
        }
    }
    if o.targets.is_empty() {
        return Err("name at least one app".into());
    }
    if (o.check_known.is_some() || o.write_known.is_some()) && o.targets.len() > 1 {
        return Err("--check-known/--write-known take one app".into());
    }
    if o.write_known.is_some() && !o.passes.is_empty() {
        // The list would lose the ids of the passes left out.
        return Err("--write-known runs every pass: leave out --pass".into());
    }
    Ok(o)
}

/// `rhp-difftest app ...` entry point.
pub fn main(args: &[String]) -> ExitCode {
    let o = match parse_opts(args) {
        Ok(o) => o,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("rhp-difftest app: {e}\n");
            }
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let Some(php_cgi) = crate::phpt::find_php_cgi(o.php_cgi.as_deref()).filter(|p| p.is_file())
    else {
        eprintln!("rhp-difftest app: no php-cgi found (pass --php-cgi or set RHP_PHP_CGI)");
        return ExitCode::from(2);
    };
    let candidate: Vec<String> = match &o.candidate {
        Some(c) => c.split_whitespace().map(String::from).collect(),
        None => {
            let rhp = std::env::var_os("RHP_BIN")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    std::env::current_exe()
                        .ok()
                        .and_then(|p| p.parent().map(|d| d.join("rhp")))
                        .unwrap_or_else(|| PathBuf::from("rhp"))
                });
            vec![rhp.to_string_lossy().into_owned(), "--cgi".into()]
        }
    };
    if candidate.is_empty() {
        eprintln!("rhp-difftest app: empty --candidate");
        return ExitCode::from(2);
    }
    let mut code = ExitCode::SUCCESS;
    for target in &o.targets {
        match run_app(&o, target, &php_cgi, &candidate) {
            Ok(true) => {}
            Ok(false) => code = ExitCode::FAILURE,
            Err(e) => {
                eprintln!("rhp-difftest app {target}: {e}");
                return ExitCode::from(2);
            }
        }
    }
    code
}

/// Run one app; `Ok(false)` when the ratchet failed.
fn run_app(o: &Opts, target: &str, php_cgi: &Path, candidate: &[String]) -> Result<bool, String> {
    let app = resolve_app(target, o.manifest.as_deref())?;
    let corpus = load_corpus(&app, &app.root.join("requests.toml"))?;
    let engine_args = |prefix: Vec<String>, pass_ini: &[String]| -> Vec<String> {
        let mut cmd = prefix;
        cmd.extend(["-n", "-d", "opcache.enable=0"].map(String::from));
        for kv in corpus.ini.iter().chain(pass_ini) {
            cmd.push("-d".into());
            cmd.push(kv.clone());
        }
        cmd
    };
    let reference = Engine {
        label: "php-cgi",
        cmd: engine_args(vec![php_cgi.to_string_lossy().into_owned()], &[]),
    };
    let cand = Engine {
        label: "candidate",
        cmd: engine_args(candidate.to_vec(), &[]),
    };
    let timeout = Duration::from_secs(o.timeout);
    let scratch = std::env::temp_dir().join(format!("rhp-app-{}-{}", app.name, std::process::id()));
    fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let (ref_v, cand_v) = (
        engine_version(&reference, &scratch),
        engine_version(&cand, &scratch),
    );
    println!(
        "app {}: reference `{}` (PHP {}) vs candidate `{}` (PHP {}), {} requests, passes: {}",
        app.name,
        reference.cmd.join(" "),
        ref_v.as_deref().unwrap_or("?"),
        cand.cmd.join(" "),
        cand_v.as_deref().unwrap_or("?"),
        corpus.requests.len(),
        corpus
            .passes
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );

    let passes: Vec<&Pass> = corpus
        .passes
        .iter()
        .filter(|p| o.passes.is_empty() || o.passes.contains(&p.name))
        .collect();
    if let Some(bad) = o
        .passes
        .iter()
        .find(|n| !corpus.passes.iter().any(|p| &&p.name == n))
    {
        return Err(format!("no pass {bad:?} in the corpus"));
    }
    let version_pair = match (&ref_v, &cand_v) {
        (Some(r), Some(c)) => Some((r.clone(), c.clone())),
        _ => None,
    };

    let gap = version_gap(version_pair.as_ref());

    // The app as found, put back at the end whatever happens in between.
    let database = o
        .database
        .as_deref()
        .map(|c| Database(c.split_whitespace().map(String::from).collect()))
        .filter(|d| !d.0.is_empty());
    let database = database.as_ref();
    let original = snapshot(&app.root, &corpus.state, database)?;
    let ctx = PassCtx {
        engines: &|pass| {
            let cgi = vec![php_cgi.to_string_lossy().into_owned()];
            [("php-cgi", cgi), ("candidate", candidate.to_vec())].map(|(label, cmd)| Engine {
                label,
                cmd: engine_args(
                    if pass.server {
                        server::command(cmd)
                    } else {
                        cmd
                    },
                    &pass.ini,
                ),
            })
        },
        o,
        app: &app,
        corpus: &corpus,
        scratch: &scratch,
        timeout,
        version_pair: version_pair.clone(),
        original: &original,
        database,
    };
    let mut results = Vec::new();
    let mut failure = None;
    for pass in &passes {
        if passes.len() > 1 {
            println!("pass {}:", pass.name);
        }
        match run_pass(&ctx, pass) {
            Ok(r) => results.push(r),
            Err(e) => {
                failure = Some(e);
                break;
            }
        }
    }
    let restored = restore(&app.root, &corpus.state, database, &original);
    let _ = fs::remove_dir_all(&scratch);
    if let Some(e) = failure {
        return Err(e);
    }
    restored?;

    let verdicts: Vec<&Verdict> = results.iter().flat_map(|r| &r.verdicts).collect();
    let same = verdicts.iter().filter(|v| v.same).count();
    println!("{}: {same} same, {} diff", app.name, verdicts.len() - same);
    let forgiven = verdicts
        .iter()
        .filter(|v| v.same && v.rules.contains(VERSION_RULE))
        .count();
    if let (Some((r, c)), 1..) = (gap, forgiven) {
        println!(
            "{}: php is {r}, rhp reports {c}: {forgiven} result(s) differ only in PHP_VERSION \
             and count as SAME",
            app.name
        );
    }

    let broken: Vec<&String> = results.iter().flat_map(|r| &r.broken).collect();
    if !broken.is_empty() {
        return Err(format!(
            "the reference php-cgi did not answer {} request(s) as the corpus expects \
             (a setup problem, not an rhp one; see --out/-v):\n  {}",
            broken.len(),
            broken
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("\n  ")
        ));
    }
    if let Some(p) = &o.write_known {
        let mut s = format!(
            "# {} requests rhp answers like php-cgi (rhp-difftest app --write-known).\n\
             # CI fails if one stops matching: fix the regression, or remove the line.\n",
            app.name
        );
        for v in verdicts.iter().filter(|v| v.same) {
            s.push_str(&v.id);
            s.push('\n');
        }
        fs::write(p, s).map_err(|e| format!("{}: {e}", p.display()))?;
        println!("wrote {same} request id(s) to {}", p.display());
    }
    if let Some(p) = &o.check_known {
        let known = read_known(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let by_id: HashMap<&str, &Verdict> = verdicts.iter().map(|v| (v.id.as_str(), *v)).collect();
        // A key of a pass that was not run (`--pass`) is not checked.
        let ran = |k: &str| {
            let pass = k.split_once('/').map_or("default", |(p, _)| p);
            let pass = if corpus.passes.iter().any(|p| p.name == pass) {
                pass
            } else {
                "default"
            };
            passes.iter().any(|p| p.name == pass)
        };
        let mut failed = Vec::new();
        let checked: Vec<&String> = known.iter().filter(|k| ran(k)).collect();
        for k in &checked {
            match by_id.get(k.as_str()) {
                Some(v) if v.same => {}
                Some(v) => failed.push(format!("{k}: {}", v.detail)),
                None => failed.push(format!("{k}: no such request in the corpus")),
            }
        }
        let newly: Vec<&str> = verdicts
            .iter()
            .filter(|v| v.same && !known.contains(&v.id))
            .map(|v| v.id.as_str())
            .collect();
        if !newly.is_empty() {
            println!("newly SAME (add to {}): {}", p.display(), newly.join(" "));
        }
        if !failed.is_empty() {
            println!("{} known request(s) regressed:", failed.len());
            for f in &failed {
                println!("  {f}");
            }
            return Ok(false);
        }
        println!("all {} known request(s) still SAME", checked.len());
    }
    Ok(true)
}

/// What every pass of one app shares.
struct PassCtx<'a> {
    o: &'a Opts,
    app: &'a App,
    corpus: &'a Corpus,
    /// The reference and the candidate, as the pass runs them.
    engines: &'a dyn Fn(&Pass) -> [Engine; 2],
    scratch: &'a Path,
    timeout: Duration,
    version_pair: Option<(String, String)>,
    /// The state as the run found it; each pass starts from it.
    original: &'a Snapshot,
    database: Option<&'a Database>,
}

struct PassResult {
    /// Keyed `<pass>/<id>` outside the default pass, `@files` last.
    verdicts: Vec<Verdict>,
    /// The requests php-cgi did not answer as the corpus expects.
    broken: Vec<String>,
}

/// Run one pass: its pristine state, both engines, the comparison, the
/// printed report and `--out`.
fn run_pass(c: &PassCtx, pass: &Pass) -> Result<PassResult, String> {
    let (app, corpus) = (c.app, c.corpus);
    let io = |e: std::io::Error| format!("restoring app state: {e}");
    let engines = (c.engines)(pass);
    // Both servers listen on the same port: a page may print it.
    let port = if pass.server { server::free_port()? } else { 0 };
    let run = |engine: &Engine, warmup: bool| {
        let (timeout, verbose) = (c.timeout, c.o.verbose);
        if !pass.server {
            let via = Via::Cgi(engine);
            let r = run_corpus(app, corpus, pass, &via, warmup, timeout, verbose);
            return Ok::<_, String>((r, Vec::new()));
        }
        let server = Server::start(app, engine, &pass.env, port, c.scratch)?;
        let via = Via::Server(&server);
        let r = run_corpus(app, corpus, pass, &via, warmup, timeout, verbose);
        Ok((r, server.stop()))
    };
    restore(&app.root, &corpus.state, c.database, c.original)?;
    if pass.warmup == Warmup::Corpus {
        for d in &corpus.warmup_clear {
            let p = app.root.join(d);
            if p.is_dir() {
                fs::remove_dir_all(&p).map_err(io)?;
                fs::create_dir_all(&p).map_err(io)?;
            }
        }
        let (warm, _) = run(&engines[0], true)?;
        let failed = warm
            .iter()
            .filter(|r| !matches!(r, Ok(r) if r.error.is_none()))
            .count();
        if failed > 0 {
            eprintln!("warning: {failed} warm-up request(s) failed under php-cgi");
        }
        for d in &corpus.warmup_drop {
            let p = app.root.join(d);
            if p.is_dir() {
                fs::remove_dir_all(&p).map_err(io)?;
            }
        }
    }
    for d in &pass.clear {
        let p = app.root.join(d);
        if p.is_dir() {
            fs::remove_dir_all(&p).map_err(io)?;
            fs::create_dir_all(&p).map_err(io)?;
        }
    }
    let pristine = snapshot(&app.root, &corpus.state, c.database)?;
    let mut runs = Vec::new();
    for engine in &engines {
        restore(&app.root, &corpus.state, c.database, &pristine)?;
        let mut window = Window::open();
        let (started, clock) = (SystemTime::now(), Instant::now());
        let (responses, log) = run(engine, false)?;
        let took = clock.elapsed();
        window.close();
        let after = snapshot(&app.root, &corpus.state, c.database)?;
        runs.push(EngineRun {
            responses,
            written: written_files(&pristine, &after),
            log,
            window,
            started,
            took,
        });
    }
    let requests = pass.select(&corpus.requests);
    let wrote_sqlite = runs
        .iter()
        .flat_map(|r| r.written.values().flatten())
        .any(|d| d.starts_with(SQLITE_MAGIC));
    if wrote_sqlite && Command::new("sqlite3").arg("-version").output().is_err() {
        return Err("a SQLite database was written: comparing it needs the sqlite3 command".into());
    }

    // Normalize each run with its own token numbering.
    let mut norm_ref = Normalizer::new(corpus, &pass.name, c.version_pair.clone());
    let mut norm_cand = Normalizer::new(corpus, &pass.name, None);
    if corpus.clock {
        let (a, b) = (runs[0].window, runs[1].window);
        let (mut x, mut y) = (Clock::new(a, b), Clock::new(b, a));
        for (data, _) in pristine.files.values() {
            let dump = sqlite_dump(data);
            let data = dump.as_ref().unwrap_or(data);
            x.know(data);
            y.know(data);
        }
        (norm_ref.clock, norm_cand.clock) = (Some(x), Some(y));
    }
    let gap = version_gap(c.version_pair.as_ref());
    let mut verdicts = Vec::new();
    let mut rendered: [Vec<(String, String)>; 2] = [Vec::new(), Vec::new()];
    for (i, req) in requests.iter().enumerate() {
        norm_ref.fired.clear();
        norm_cand.fired.clear();
        let a = runs[0].responses[i]
            .as_ref()
            .map(|r| norm_ref.response(r))
            .map_err(Clone::clone);
        let b = runs[1].responses[i]
            .as_ref()
            .map(|r| norm_cand.response(r))
            .map_err(Clone::clone);
        let mut rules: BTreeSet<String> = norm_ref.fired.union(&norm_cand.fired).cloned().collect();
        let mut same = a == b && matches!(&a, Ok(r) if r.error.is_none());
        if let (false, Some(gap), Ok(x), Ok(y)) = (same, gap, &a, &b) {
            if x.error.is_none() && response_only_version(x, y, gap) {
                same = true;
                rules.insert(VERSION_RULE.into());
            }
        }
        let detail = if same {
            match &a {
                Ok(r) => format!("{} {} -> {}", req.method, req.uri, r.status),
                Err(_) => String::new(),
            }
        } else {
            format!("{} {}: {}", req.method, req.uri, first_difference(&a, &b))
        };
        rendered[0].push((req.id.clone(), render(&a)));
        rendered[1].push((req.id.clone(), render(&b)));
        verdicts.push(Verdict {
            id: pass.key(&req.id),
            same,
            detail,
            rules,
        });
    }
    // The servers' logs: what the requests' errors and error_log() wrote.
    if pass.server {
        norm_ref.fired.clear();
        norm_cand.fired.clear();
        let log = |n: &mut Normalizer, run: &EngineRun| {
            Ok(n.response(&Response {
                stderr: run.log.clone(),
                ..Response::default()
            }))
        };
        let (a, b) = (log(&mut norm_ref, &runs[0]), log(&mut norm_cand, &runs[1]));
        let same = a == b;
        verdicts.push(Verdict {
            id: pass.key("@log"),
            same,
            detail: if same {
                format!("{} byte(s) logged", runs[0].log.len())
            } else {
                first_difference(&a, &b)
            },
            rules: norm_ref.fired.union(&norm_cand.fired).cloned().collect(),
        });
        rendered[0].push(("@log".into(), render(&a)));
        rendered[1].push(("@log".into(), render(&b)));
    }
    // Written files, normalized with the same token maps.
    norm_ref.fired.clear();
    norm_cand.fired.clear();
    let mut files_a = norm_ref.files(&runs[0].written);
    let mut files_b = norm_cand.files(&runs[1].written);
    let mut files_rules: BTreeSet<String> =
        norm_ref.fired.union(&norm_cand.fired).cloned().collect();
    if let (Some(Some(a)), Some(Some(b))) = (
        files_a.get_mut(DATABASE_FILE),
        files_b.get_mut(DATABASE_FILE),
    ) {
        let slack = runs[0].took.max(runs[1].took).as_secs_f64() + 2.0;
        let start = [unix(runs[0].started), unix(runs[1].started)];
        let aligned = align_times(a, b, start, slack);
        if aligned.0 != *a {
            files_rules.insert("database-time".into());
            (*a, *b) = aligned;
        }
    }
    let files_detail = {
        let names: BTreeSet<&String> = files_a.keys().chain(files_b.keys()).collect();
        let differing: Vec<String> = names
            .iter()
            .filter(|n| match (files_a.get(**n), files_b.get(**n), gap) {
                (a, b, _) if a == b => false,
                (Some(Some(a)), Some(Some(b)), Some(gap)) if only_version(a, b, gap) => {
                    files_rules.insert(VERSION_RULE.into());
                    false
                }
                _ => true,
            })
            .map(|n| {
                let state = |m: &BTreeMap<String, Option<Vec<u8>>>| match m.get(*n) {
                    None => "absent",
                    Some(None) => "deleted",
                    Some(Some(_)) => "written",
                };
                format!("{n} ({} vs {})", state(&files_a), state(&files_b))
            })
            .collect();
        if differing.is_empty() {
            (
                true,
                format!("{} file(s) written, all identical", files_a.len()),
            )
        } else {
            (
                false,
                format!(
                    "{} of {} file(s) differ: {}",
                    differing.len(),
                    names.len(),
                    differing
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )
        }
    };
    verdicts.push(Verdict {
        id: pass.key("@files"),
        same: files_detail.0,
        detail: files_detail.1,
        rules: files_rules,
    });

    if let Some(dir) = &c.o.out {
        let mut base = dir.join(&app.name);
        if pass.name != "default" {
            base = base.join(&pass.name);
        }
        for (k, label) in ["php-cgi", "candidate"].iter().enumerate() {
            let d = base.join(label);
            let _ = fs::create_dir_all(d.join("files"));
            for (id, text) in &rendered[k] {
                let _ = fs::write(d.join(format!("{id}.txt")), text);
            }
            let files = if k == 0 { &files_a } else { &files_b };
            for (n, data) in files {
                let flat = n.replace('/', "__");
                let _ = fs::write(
                    d.join("files").join(flat),
                    data.as_deref().unwrap_or(b"<deleted>"),
                );
            }
        }
    }

    let width = verdicts.iter().map(|v| v.id.len()).max().unwrap_or(0);
    for v in &verdicts {
        let rules = if v.rules.is_empty() {
            String::new()
        } else {
            format!(
                "  [{}]",
                v.rules.iter().cloned().collect::<Vec<_>>().join(", ")
            )
        };
        println!(
            "  {}  {:width$}  {}{rules}",
            if v.same { "SAME" } else { "DIFF" },
            v.id,
            v.detail
        );
    }
    let broken = reference_failures(&requests, &pass.name, &runs[0].responses)
        .into_iter()
        .map(|b| {
            if pass.name == "default" {
                b
            } else {
                format!("{}/{b}", pass.name)
            }
        })
        .collect();
    Ok(PassResult { verdicts, broken })
}

#[cfg(test)]
mod tests;
