<?php
// SessionHandler::validateId(), the TypeError for a create_sid() that gives
// no string, NUL bytes in names and ini settings, and an empty session.
set_error_handler(function ($no, $msg) { echo "[$no] $msg\n"; return true; });
ob_start();
$dir = sys_get_temp_dir() . '/rhp_sess_' . getmypid();
mkdir($dir);
session_save_path($dir);

class H extends SessionHandler {
    public $log = [];
    public $sid = null;
    public function create_sid(): string { return $this->sid ?? parent::create_sid(); }
    public function validateId(string $id): bool { $r = parent::validateId($id); $this->log[] = [$id === $this->sid, $r]; return $r; }
}
$h = new H;
try { var_dump($h->validateId('x')); } catch (Error $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
session_set_save_handler($h);
$h->sid = 'fixed0123456789';
session_id('unknown0123456789');
session_start();
var_dump(session_id(), $h->log);
var_dump(session_encode());
$_SESSION['a'] = 1;
session_write_close();
$h->log = [];
session_id('fixed0123456789');
session_start();
var_dump(session_id(), $h->log, $_SESSION);
session_destroy();

foreach (["fi\0les", 'user', 'nope'] as $m) {
    try { var_dump(session_module_name($m)); } catch (Error $e) { echo get_class($e), ': ', str_replace("\0", '\0', $e->getMessage()), "\n"; }
}
foreach (['session.save_path' => "/tmp\0x", 'session.cookie_path' => "/\0", 'session.cookie_domain' => "a\0b",
          'session.cache_limiter' => "\0", 'session.referer_check' => "r\0", 'session.cookie_lifetime' => '-1',
          'session.cookie_samesite' => 'Never'] as $k => $v) {
    var_dump(ini_set($k, $v));
}
ini_set('session.cookie_lifetime', 'abc');

class Fails implements SessionHandlerInterface, SessionUpdateTimestampHandlerInterface {
    public function open($p, $n): bool { return true; }
    public function close(): bool { return true; }
    public function read($id): string|false { return ''; }
    public function write($id, $d): bool { echo "write ", strlen($d), "\n"; return false; }
    public function destroy($id): bool { return true; }
    public function gc($l): int|false { return 0; }
    public function create_sid(): string { return 'made'; }
    public function validateId($id): bool { return true; }
    public function updateTimestamp($id, $d): bool { echo "updateTimestamp\n"; return false; }
}
session_set_save_handler(new Fails);
session_id('abc');
session_start();
$_SESSION['x'] = 1;
session_write_close();
session_start();
session_destroy();
array_map('unlink', glob("$dir/*"));
rmdir($dir);
echo str_replace($dir, 'DIR', ob_get_clean());
