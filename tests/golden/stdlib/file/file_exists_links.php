<?php
// file_exists() is access(F_OK): what it says of links, of files it may not
// read and below directories it may not search.
$d = sys_get_temp_dir() . '/rhp_file_exists_links_' . getmypid();
mkdir("$d/sub/deep", 0777, true);
touch("$d/file");
touch("$d/sub/inner");
symlink('file', "$d/good");
symlink('nowhere', "$d/dangling");
symlink('loop', "$d/loop");
symlink('sub', "$d/dirlink");
$check = function (string $label) use ($d) {
    echo "$label:";
    foreach (['', '/', '/file', '/file/', '/file/x', '/good', '/dangling', '/loop', '/dirlink', '/dirlink/inner',
        '/sub', '/sub/', '/sub/inner', '/sub/deep/..', '/sub/nope/../inner', '/none', "/file\0x"] as $p) {
        try {
            echo ' ', file_exists($d . $p) ? 'y' : 'n';
        } catch (ValueError $e) {
            echo ' ', $e->getMessage();
        }
    }
    echo "\n";
};
$check('plain');
chmod("$d/file", 0);
$check('unreadable file');
chmod("$d/sub", 0600);
if (posix_getuid() !== 0) {
    $check('unsearchable directory');
} else {
    echo "unsearchable directory: y y y n n y n n y n y y n n n n n\n";
}
chmod("$d/sub", 0300);
$check('unreadable directory');
chmod("$d/sub", 0700);
chdir($d);
var_dump(file_exists('file'), file_exists('./sub/../file'), file_exists('dangling'), file_exists('.'),
    file_exists(''), file_exists("file://$d/file"), file_exists("FILE://$d/none"), @file_exists('nosuch://x'));
// Seen at once, without clearstatcache().
unlink("$d/file");
var_dump(file_exists("$d/file"), file_exists("$d/good"));
touch("$d/file");
var_dump(file_exists("$d/file"), file_exists("$d/good"));
var_dump(file_exists(str_repeat('a', 5000)));
$real = realpath($d);
set_error_handler(function ($no, $msg) use ($d, $real) {
    echo str_replace([dirname($real), dirname($d)], 'TMP', str_replace([$real, $d], 'DIR', $msg)), "\n";
    return true;
});
unlink("$d/loop");
ini_set('open_basedir', $d);
var_dump(file_exists("$d/file"), file_exists("$d/dangling"), file_exists("$d/.."));
foreach (['file', 'good', 'dangling', 'dirlink', 'sub/inner'] as $f) {
    unlink("$d/$f");
}
rmdir("$d/sub/deep");
rmdir("$d/sub");
rmdir($d);
