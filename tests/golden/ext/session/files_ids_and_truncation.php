<?php
// The files handler: a write replaces the whole file however long the old
// data was, and an id that names another file is refused everywhere.
ini_set('session.use_cookies', 0);
ini_set('session.cache_limiter', '');
ini_set('session.gc_probability', 0);
ini_set('session.use_strict_mode', 0); // on by default since 8.6: 'abc' is to stay
$dir = sys_get_temp_dir() . '/rhp_sess_ids_' . getmypid();
mkdir($dir);
mkdir("$dir/sub");
file_put_contents("$dir/sess_x", 'keep');
ini_set('session.save_path', "$dir/sub");

class H extends SessionHandler
{
    public function write(string $id, string $data): bool
    {
        var_dump(parent::write($id, 'a long first write'));
        return parent::write($id, 'v|i:1;');
    }

    public function destroy(string $id): bool
    {
        foreach (["/../../sess_x", "a/../../sess_x", "a\0b", '', 'a b', str_repeat('a', 257)] as $bad) {
            // (False for "a\0b" too, since 8.6: the session's file stays
            // open, and the last call deletes it.)
            var_dump(parent::destroy($bad));
        }
        return parent::destroy($id);
    }
}

ob_start();
session_set_save_handler(new H, false);
session_id('abc');
session_start();
$_SESSION['v'] = 2;
session_write_close();
var_dump(file_get_contents("$dir/sub/sess_abc"));
session_start();
var_dump($_SESSION, session_destroy());
var_dump(file_exists("$dir/sub/sess_abc"), file_get_contents("$dir/sess_x"));

// The id itself: a NUL byte after valid characters.
session_id("abc\0def");
var_dump(@session_start(), str_replace($dir, 'DIR', error_get_last()['message']));
unlink("$dir/sess_x");
array_map('unlink', glob("$dir/sub/*"));
rmdir("$dir/sub");
rmdir($dir);
