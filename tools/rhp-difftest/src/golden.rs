//! `rhp-difftest golden --check|--write`: re-run php on the golden fixtures.
//!
//! Every `tests/golden/**/NAME.php` has a `NAME.out`: the stdout of the
//! reference php (`rhp_builtins::version`: php 8.6.1, the Homebrew build on
//! macOS) for it, run the canonical way:
//!
//! - `php -n /absolute/path/NAME.php` (`RHP_PHP` names the php),
//! - from the fixture's directory,
//! - with the environment inherited, except a fresh empty `TMPDIR`
//!   (fixtures use fixed names under `sys_get_temp_dir()`, and a `cargo
//!   test` running the goldens on rhp at the same time writes the same
//!   files);
//! - with stdin empty;
//! - only stdout is recorded (not stderr, not the exit status).
//!
//! `--check` runs php on every fixture and compares with the committed
//! `.out`; `--write` rewrites the `.out` files and runs only on the
//! reference build. The fixtures listed in `tests/golden/reference-only.txt`
//! print facts of the reference build (its configuration, library versions
//! and features); `--check --portable` skips them, for another build of php
//! 8.6.1 such as CI's.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{php_bin, spawn};

const USAGE: &str = "usage: rhp-difftest golden (--check [--portable] | --write) \
[--filter SUBSTR] [--dir DIR]\n\
\x20 --check     run php on every fixture and compare with its .out\n\
\x20 --portable  skip the fixtures in DIR/reference-only.txt\n\
\x20 --write     rewrite the .out files (reference build only)\n\
\x20 --filter    only fixtures whose name contains SUBSTR\n\
\x20 --dir       the golden directory (default: tests/golden)\n";

/// The file listing the reference-build-only fixtures, in the golden dir.
pub const REFERENCE_ONLY: &str = "reference-only.txt";

/// The reference build's `PHP_OS_FAMILY`: only it may write `.out` files.
const REFERENCE_OS_FAMILY: &str = "Darwin";

/// One fixture: its name (path below the golden dir, no extension) and
/// script.
pub struct Fixture {
    pub name: String,
    pub php: PathBuf,
}

impl Fixture {
    pub fn out(&self) -> PathBuf {
        self.php.with_extension("out")
    }
}

/// Every `*.php` below `dir`, sorted by name.
pub fn fixtures(dir: &Path) -> std::io::Result<Vec<Fixture>> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<Fixture>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                walk(root, &path, out)?;
            } else if path.extension().is_some_and(|e| e == "php") {
                let rel = path.strip_prefix(root).unwrap_or(&path).with_extension("");
                let name = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push(Fixture { name, php: path });
            }
        }
        Ok(())
    }
    let mut v = Vec::new();
    walk(dir, dir, &mut v)?;
    v.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(v)
}

/// The line of `out` that holds a path of one machine, if any: the checkout
/// that `dir` (the golden directory) is in, or a home directory. Such an
/// output fails in every other checkout and in CI, so it is never an
/// expectation: the fixture must print the basename instead. A path with
/// its slashes escaped (json_encode()) counts too.
pub fn machine_path(out: &[u8], dir: &Path) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;
    let mut plain = Vec::with_capacity(out.len());
    for (i, &b) in out.iter().enumerate() {
        if b != b'\\' || out.get(i + 1) != Some(&b'/') {
            plain.push(b);
        }
    }
    let out = &plain[..];
    let checkout = dir.ancestors().nth(2).unwrap_or(dir);
    let checkout = checkout.as_os_str().as_bytes();
    // `/Users/NAME/` or `/home/NAME/` at `at`.
    let is_home = |at: usize| {
        [&b"/Users/"[..], b"/home/"].iter().any(|h| {
            out[at..].strip_prefix(*h).is_some_and(|rest| {
                let name = rest
                    .iter()
                    .take_while(|b| b.is_ascii_alphanumeric() || b"._-".contains(b))
                    .count();
                name > 0 && rest.get(name) == Some(&b'/')
            })
        })
    };
    // A checkout at the root ("/") would match every path.
    let is_checkout = |at: usize| checkout.len() > 1 && out[at..].starts_with(checkout);
    // The reference php's installation (its default include_path).
    let is_php = |at: usize| {
        [&b"/opt/homebrew/"[..], b"/usr/share/php"]
            .iter()
            .any(|p| out[at..].starts_with(p))
    };
    let at =
        (0..out.len()).find(|&i| out[i] == b'/' && (is_checkout(i) || is_home(i) || is_php(i)))?;
    let start = out[..at]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    let len = out[at..].iter().position(|&b| b == b'\n');
    let end = len.map_or(out.len(), |n| at + n);
    Some(String::from_utf8_lossy(&out[start..end]).into_owned())
}

/// The names in `dir/reference-only.txt` (`#` starts a comment).
pub fn reference_only(dir: &Path) -> std::io::Result<Vec<String>> {
    let text = std::fs::read_to_string(dir.join(REFERENCE_ONLY))?;
    Ok(text
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

/// Run php on `php` the canonical way, with a fresh empty `TMPDIR`; its
/// stdout and stderr.
pub fn run_php_fixture(php: &Path) -> Result<(Vec<u8>, Vec<u8>), String> {
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    let dir = php.parent().unwrap_or(Path::new("."));
    let tmp = std::env::temp_dir().join(format!(
        "rhp-golden-{}-{}",
        std::process::id(),
        RUNS.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let mut cmd = Command::new(php_bin());
    cmd.arg("-n").arg(php).current_dir(dir).env("TMPDIR", &tmp);
    let out = spawn(&mut cmd, None);
    let _ = std::fs::remove_dir_all(&tmp);
    let out = out.map_err(|e| format!("spawn {}: {e}", php_bin()))?;
    Ok((out.stdout, out.stderr))
}

/// The php [`php_bin`] names: its version, its OS family, and whether it
/// is the reference build, the only one that may write expectations.
pub struct PhpBuild {
    pub version: String,
    pub os: String,
    pub reference: bool,
}

/// [`PhpBuild`] of the php; `None` when it does not run.
pub fn php_build() -> Option<PhpBuild> {
    let about = php_eval("echo PHP_VERSION, ' ', PHP_OS_FAMILY;")?;
    let (version, os) = about.split_once(' ').unwrap_or((&about, ""));
    Some(PhpBuild {
        reference: version == rhp_builtins::version::PHP_VERSION && os == REFERENCE_OS_FAMILY,
        version: version.to_string(),
        os: os.to_string(),
    })
}

/// php's answer to `code` (`php -n -r`).
fn php_eval(code: &str) -> Option<String> {
    let out = Command::new(php_bin())
        .args(["-n", "-r", code])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The first line where `want` and `got` differ, for a report.
fn first_difference(want: &[u8], got: &[u8]) -> String {
    let (w, g) = (String::from_utf8_lossy(want), String::from_utf8_lossy(got));
    let mut wl = w.split_inclusive('\n');
    let mut gl = g.split_inclusive('\n');
    let mut line = 1;
    loop {
        match (wl.next(), gl.next()) {
            (Some(a), Some(b)) if a == b => line += 1,
            (None, None) => return "same lines, different bytes".to_string(),
            (a, b) => {
                return format!(
                    "line {line}\n    .out: {:?}\n    php:  {:?}",
                    a.unwrap_or("<end>"),
                    b.unwrap_or("<end>")
                )
            }
        }
    }
}

pub fn main(args: &[String]) -> ExitCode {
    let flag = |f: &str| args.iter().any(|a| a == f);
    let value = |f: &str| {
        args.iter()
            .position(|a| a == f)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let (check, write, portable) = (flag("--check"), flag("--write"), flag("--portable"));
    if check == write || (write && portable) {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    }
    let dir = PathBuf::from(value("--dir").unwrap_or_else(|| "tests/golden".to_string()));
    let dir = match dir.canonicalize() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("golden: {}: {e}", dir.display());
            return ExitCode::from(2);
        }
    };
    let filter = value("--filter");
    let (all, reference) = match (fixtures(&dir), reference_only(&dir)) {
        (Ok(f), Ok(r)) => (f, r),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("golden: {}: {e}", dir.display());
            return ExitCode::from(2);
        }
    };
    let stale: Vec<_> = reference
        .iter()
        .filter(|n| !all.iter().any(|f| &f.name == *n))
        .collect();
    if !stale.is_empty() {
        eprintln!("golden: {REFERENCE_ONLY} names no such fixture: {stale:?}");
        return ExitCode::from(2);
    }
    let Some(build) = php_build() else {
        eprintln!("golden: cannot run `{} -n` (set RHP_PHP)", php_bin());
        return ExitCode::from(2);
    };
    let (version, os) = (&build.version, &build.os);
    eprintln!("golden: php {version} ({os})");
    // Another build would write its own library versions into the .out
    // files that reference-only.txt does not list.
    if write && !build.reference {
        eprintln!(
            "golden: --write needs the reference build (php {} on {REFERENCE_OS_FAMILY}), not {version} on {os}",
            rhp_builtins::version::PHP_VERSION
        );
        return ExitCode::from(2);
    }

    let (mut ok, mut skipped, mut written) = (0, 0, 0);
    let mut failures = Vec::new();
    for f in &all {
        if filter
            .as_ref()
            .is_some_and(|s| !f.name.contains(s.as_str()))
        {
            continue;
        }
        if portable && reference.contains(&f.name) {
            skipped += 1;
            continue;
        }
        let (stdout, stderr) = match run_php_fixture(&f.php) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("golden: {e}");
                return ExitCode::from(2);
            }
        };
        let committed = std::fs::read(f.out()).ok();
        if let Some(line) = machine_path(&stdout, &dir) {
            failures.push(format!(
                "{}: php prints a path of this machine (print the basename, see docs/testing.md): {line:?}",
                f.name
            ));
            continue;
        }
        if write {
            if committed.as_deref() != Some(&stdout[..]) {
                if let Err(e) = std::fs::write(f.out(), &stdout) {
                    eprintln!("golden: cannot write {}: {e}", f.out().display());
                    return ExitCode::FAILURE;
                }
                println!("  wrote     {}", f.name);
                written += 1;
            }
            ok += 1;
            continue;
        }
        match committed {
            Some(want) if want == stdout => ok += 1,
            Some(want) => {
                let mut msg = format!("{}: {}", f.name, first_difference(&want, &stdout));
                if !stderr.is_empty() {
                    let err = String::from_utf8_lossy(&stderr);
                    msg.push_str(&format!("\n    stderr: {:?}", err.trim_end()));
                }
                failures.push(msg);
            }
            None => failures.push(format!("{}: no .out", f.name)),
        }
    }
    if check && filter.is_none() {
        // An .out without its script is a leftover.
        let mut outs = Vec::new();
        collect_outs(&dir, &mut outs);
        for out in outs {
            if !out.with_extension("php").exists() {
                failures.push(format!("{}: .out without a .php", out.display()));
            }
        }
    }

    for f in &failures {
        println!("  {}  {f}", if write { "REFUSED " } else { "MISMATCH" });
    }
    if write {
        println!(
            "golden: {ok} fixture(s), {written} .out rewritten, {skipped} reference-only skipped"
        );
    } else {
        println!(
            "golden: {ok} match, {} mismatch, {skipped} reference-only skipped",
            failures.len()
        );
    }
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn collect_outs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_outs(&p, out);
        } else if p.extension().is_some_and(|e| e == "out") {
            out.push(p);
        }
    }
}

#[cfg(test)]
mod tests;
