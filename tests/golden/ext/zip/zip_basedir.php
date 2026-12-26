<?php
// ZipArchive and zip:// under open_basedir, and addPattern() on a stream
// wrapper's directory.
$top = realpath(sys_get_temp_dir()) . '/rhp_golden_zip_basedir';
set_error_handler(function ($no, $msg) use ($top) { echo "[$no] ", str_replace($top, 'TOP', $msg), "\n"; return true; });
function show($v) { global $top; echo str_replace($top, 'TOP', json_encode($v, JSON_UNESCAPED_SLASHES)), "\n"; }
// (open_basedir keeps the end of the script from removing it)
function rmtree($p) {
    if (is_dir($p) && !is_link($p)) {
        foreach (array_diff(scandir($p), ['.', '..']) as $e) rmtree("$p/$e");
        rmdir($p);
    } elseif (is_link($p) || file_exists($p)) { unlink($p); }
}
rmtree($top);
mkdir($top); mkdir("$top/in"); mkdir("$top/out");
file_put_contents("$top/out/o.txt", 'out'); file_put_contents("$top/in/i.txt", 'in');
$o = new ZipArchive; $o->open("$top/out/o.zip", ZipArchive::CREATE); $o->addFromString('x', 'y'); $o->close();
$fo = fopen("zip://$top/out/o.zip#x", 'r');
$z = new ZipArchive; show($z->open("$top/in/a.zip", ZipArchive::CREATE));
$z->addFromString('sub/deep/f.txt', 'deep'); $z->addFromString('top.txt', 'top'); $z->addEmptyDir('edir');
class W { public $context; private $n = ['b.txt', 'a.txt', false];
  function dir_opendir($p, $o) { return !str_contains($p, 'fail'); } function dir_readdir() { return array_shift($this->n); } function dir_closedir() { echo "closedir\n"; } function dir_rewinddir() {}
  function url_stat($p, $f) { return false; } }
stream_wrapper_register('cw', 'W');
show($z->addPattern('/a/', 'cw://dir'));
show($z->addPattern('/a/', 'cw://fail'));
$a = fopen('php://memory', 'r'); $z->addPattern('/^i/', "$top/in"); $b = fopen('php://memory', 'r'); show((int) $b - (int) $a);
show($z->addPattern('/^i/', "file://$top/in"));
symlink("$top/out", "$top/in/ex2");
ini_set('open_basedir', "$top/in");
show($z->addFile("$top/out/o.txt"));
show($z->replaceFile("$top/out/o.txt", 0));
show($z->addGlob("$top/out/*"));
show($z->addGlob("$top/in/*.txt"));
show($z->addPattern('/o/', "$top/out"));
show($z->addPattern('/i.t/', "$top/in"));
show($z->close());
show($z->open("$top/out/o.zip"));
show($z->open("$top/in/a.zip"));
show($z->extractTo("$top/out/ex"));
show($z->extractTo("$top/out"));
show($z->extractTo("$top/in/ex", ['top.txt', 'sub/deep/f.txt', 'edir/']));
show(file_get_contents("$top/in/ex/sub/deep/f.txt"));
show($z->extractTo("$top/in/ex2", 'top.txt'));
show($z->extractTo("$top/in/ex2", 'edir/'));
show(fopen("zip://$top/out/o.zip#x", 'r'));
show(fread($fo, 9)); show(fstat($fo));
show(file_get_contents("zip://$top/in/a.zip#top.txt"));
show(zip_open("$top/out/o.zip"));
$z->close();
show($z->openString(file_get_contents("$top/in/a.zip")));
show($z->numFiles);
show($z->extractTo("$top/in/ex2", 'nope'));
stream_wrapper_unregister('cw');
class V { public $context; function dir_opendir($p, $o) { throw new Exception('no dir'); } }
stream_wrapper_register('cw', 'V');
try { show($z->addPattern('/a/', 'cw://dir')); } catch (Exception $e) { show($e->getMessage()); }
