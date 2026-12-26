<?php
// rename() to another device copies the file and unlinks the source. Linux
// has /dev/shm for that; RHP_SECOND_DEVICE names another one. Where there
// is none, the same lines come out of an ordinary rename().
$here = sys_get_temp_dir();
$there = getenv('RHP_SECOND_DEVICE') ?: '/dev/shm';
if (!is_dir($there) || !is_writable($there)) {
    $there = $here;
}
$from = "$here/rhp_rename_from_" . getmypid();
$to = "$there/rhp_rename_to_" . getmypid();
umask(022);
foreach ([0644, 0751, 0400] as $mode) {
    file_put_contents($from, "mode " . decoct($mode));
    chmod($from, $mode);
    var_dump(rename($from, $to), file_exists($from), file_get_contents($to));
    clearstatcache();
    printf("%o, umask %o\n", fileperms($to) & 0777, umask());
    unlink($to);
}
// what is created afterwards has the request's umask, not that of the copy
touch($from);
printf("%o\n", fileperms($from) & 0777);
// a directory is not copied
unlink($from);
mkdir($from);
if ($here !== $there && stat($here)['dev'] !== stat($there)['dev']) {
    $r = @rename($from, $to);
} else {
    $r = false;
}
var_dump($r, is_dir($from));
rmdir($from);
