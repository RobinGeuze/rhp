//! An archive whose entry claims a size nothing can hold: reading it must
//! end the script with php's fatal error, not abort the process. Compares
//! the built `rhp` with `php -n`; skips without php (`RHP_PHP`).

use std::process::Command;

use rhp_difftest::{php_available, php_bin};

const SCRIPT: &str = r#"<?php
$big = PHP_INT_SIZE === 8 ? (int) $argv[1] : 0;
$data = 'hello';
$crc = crc32($data);
$x = pack('vvPP', 1, 16, $big, 5);
$l = "PK\3\4" . pack('vvvvvVVVvv', 45, 0, 0, 0, 33, $crc, 0xffffffff, 0xffffffff, 1, strlen($x)) . 'a' . $x . $data;
$c = "PK\1\2" . pack('vvvvvvVVVvvvvvVV', 45, 45, 0, 0, 0, 33, $crc, 0xffffffff, 0xffffffff, 1, strlen($x), 0, 0, 0, 0, 0) . 'a' . $x;
$z = new ZipArchive;
var_dump($z->openString($l . $c . "PK\5\6" . pack('vvvvVVv', 0, 0, 1, 1, strlen($c), strlen($l), 0)));
var_dump($z->statIndex(0)['size'], $z->getFromIndex(0, 5));
register_shutdown_function(function () { echo "shutdown\n"; });
if ($argv[2] === 'len') $z->getFromIndex(0, $big); else $z->getFromName('a');
echo "not reached\n";
"#;

#[test]
fn a_claimed_size_past_the_memory_limit_is_a_fatal_error() {
    if !php_available() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("rhp_zip_claimed_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let main = dir.canonicalize().expect("canonical dir").join("main.php");
    std::fs::write(&main, SCRIPT).expect("write script");
    // Over memory_limit, over php's hard limit, and more than exists.
    for size in [200u64 << 20, 4 << 30, 1 << 50] {
        for how in ["name", "len"] {
            let run = |bin: &str| {
                let o = Command::new(bin)
                    .args(["-n", "-d", "memory_limit=128M", "-d", "display_errors=1"])
                    .arg(&main)
                    .args([&size.to_string(), how])
                    .output()
                    .expect("run engine");
                let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
                (text(&o.stdout), text(&o.stderr), o.status.code())
            };
            let php = run(&php_bin());
            let said = format!("{}{}", php.0, php.1);
            assert!(said.contains("bytes exhausted"), "{said}");
            assert_eq!(run(env!("CARGO_BIN_EXE_rhp")), php, "{size} by {how}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
