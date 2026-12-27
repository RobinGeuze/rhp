<?php
// What a directory iterator and scandir() call of a user stream wrapper, and what they say when it does not open.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class W {
  public $context; static $fail = []; static $list = ['b', 'a', '..', 'c']; private $i = 0;
  function __construct() { echo __FUNCTION__, "\n"; } function __destruct() { echo __FUNCTION__, "\n"; }
  function dir_opendir($p, $o) { echo __FUNCTION__, " $p $o\n"; return !in_array('open', self::$fail); }
  function dir_readdir() { echo __FUNCTION__, "\n"; return self::$list[$this->i++] ?? false; }
  function dir_rewinddir() { echo __FUNCTION__, "\n"; $this->i = 0; return true; }
  function dir_closedir() { echo __FUNCTION__, "\n"; return true; }
  function url_stat($p, $f) { echo __FUNCTION__, " $p $f\n"; return ['mode' => str_ends_with($p, 'a') ? 0040755 : 0100644, 'size' => 1]; }
}
class WN { public $context; }
class WP { public $context; function dir_opendir($p, $o) { return true; } }
stream_wrapper_register('w', 'W'); stream_wrapper_register('wn', 'WN'); stream_wrapper_register('wp', 'WP');
set_error_handler(function ($n, $m) { echo "[$m]\n"; return true; });
function s($t, $f) { echo "== $t\n"; try { $r = $f(); if (!is_object($r) && !is_resource($r)) var_dump($r); unset($r); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
s('scandir', fn () => scandir('w://x'));
s('scandir desc', fn () => scandir('w://x', 1));
s('di', function () { $d = new DirectoryIterator('w://x'); foreach ($d as $k => $f) echo $k, $f, "\n"; });
s('di twice', function () { $d = new DirectoryIterator('w://x'); $d->next(); $d->rewind(); echo $d->getFilename(), "\n"; $d->seek(2); echo $d, "\n"; $d->seek(0); echo $d, "\n"; });
s('di clone', function () { $d = new DirectoryIterator('w://x'); $d->next(); $e = clone $d; echo $e, "\n"; unset($d); $e->next(); echo $e, "\n"; });
s('fi', function () { $d = new FilesystemIterator('w://x'); foreach ($d as $k => $f) echo $k, get_class($f), "\n"; });
s('fi flags', function () { $d = new FilesystemIterator('w://x', FilesystemIterator::KEY_AS_FILENAME | FilesystemIterator::CURRENT_AS_PATHNAME); foreach ($d as $k => $f) echo $k, $f, "\n"; });
s('rdi', function () { $d = new RecursiveDirectoryIterator('w://x', FilesystemIterator::SKIP_DOTS); foreach ($d as $k => $f) echo $k, ' ', var_export($d->hasChildren(), true), "\n"; });
s('rii', function () { W::$list = ['a']; static $n; $d = new RecursiveIteratorIterator(new RecursiveDirectoryIterator('w://x', FilesystemIterator::SKIP_DOTS), 1); $d->setMaxDepth(1); foreach ($d as $k => $f) echo $k, "\n"; W::$list = ['b', 'a', '..', 'c']; });
s('dir', function () { $d = dir('w://x'); echo $d->read(), "\n"; $d->rewind(); echo $d->read(), "\n"; $d->close(); });
s('opendir', function () { $d = opendir('w://x'); echo readdir($d), "\n"; rewinddir($d); closedir($d); });
s('glob', function () { return iterator_count(new GlobIterator('w://*')); });
W::$fail = ['open'];
foreach (['w', 'wn', 'wp', 'none'] as $w) {
  s("$w scandir fail", fn () => scandir("$w://x"));
  s("$w opendir fail", fn () => opendir("$w://x"));
  s("$w dir fail", fn () => dir("$w://x"));
  s("$w di fail", fn () => new DirectoryIterator("$w://x"));
  s("$w rdi fail", fn () => new RecursiveDirectoryIterator("$w://x"));
}
@file_get_contents('/nonexistent/x');
s("after enoent", fn () => scandir("w://x"));
@mkdir('/');
s("after eexist", fn () => scandir("w://x"));
s("missing dir", fn () => scandir("/nonexistent"));
