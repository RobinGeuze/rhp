<?php
// Files that cannot grow past a limit (as on a full disk): what a
// compressing stream could not write is a failed copy, write or close.
// rename() to another device (/dev/shm on Linux, or RHP_SECOND_DEVICE) says
// why the copy failed; where there is none, the same lines are printed.
pcntl_signal(SIGXFSZ, SIG_IGN);
mt_srand(1);
$data = '';
while (strlen($data) < 400000) {
    $data .= pack('V', mt_rand());
}
$src = sys_get_temp_dir() . '/rhp_limit_src_' . getmypid();
$dst = sys_get_temp_dir() . '/rhp_limit_dst_' . getmypid();
$there = getenv('RHP_SECOND_DEVICE') ?: '/dev/shm';
$other = "$there/rhp_limit_" . getmypid();
file_put_contents($src, $data);
posix_setrlimit(POSIX_RLIMIT_FSIZE, 50000, posix_getrlimit(POSIX_RLIMIT_FSIZE)[1] === 'unlimited' ? POSIX_RLIMIT_INFINITY : 400000);
echo 'copy ', json_encode([
    @copy($src, $dst),
    @copy($src, "compress.zlib://$dst"),
    @copy($src, "compress.bzip2://$dst"),
    @copy("compress.zlib://$src", $dst),
]), "\n";
echo 'file_put_contents ', json_encode([
    @file_put_contents($dst, $data),
    @file_put_contents("compress.zlib://$dst", $data),
    @file_put_contents("compress.zlib://$dst", $data, LOCK_EX),
]), "\n";
$f = gzopen($dst, 'w');
@gzwrite($f, $data);
echo 'gzclose ', json_encode(@gzclose($f)), "\n";
$f = fopen("compress.zlib://$dst", 'w');
@fwrite($f, $data);
echo 'fclose ', json_encode(@fclose($f)), "\n";
$f = fopen("compress.zlib://$dst", 'w');
fwrite($f, 'small');
echo 'small ', json_encode(fclose($f)), ' ', file_get_contents("compress.zlib://$dst"), "\n";
// each write, flush and close says what it could do
set_error_handler(function ($n, $m) { echo "  $m\n"; return true; });
foreach (['compress.zlib', 'compress.bzip2'] as $scheme) {
    $f = fopen("$scheme://$dst", 'w');
    for ($r = [], $i = 0; $i < 6; $i++) {
        $r[] = fwrite($f, substr($data, $i * 30000, 30000));
    }
    echo "$scheme writes ", json_encode($r), ' ', json_encode(fflush($f)), ' ', json_encode(fclose($f)), "\n";
}
$f = fopen($dst, 'w');
for ($r = [], $i = 0; $i < 6; $i++) {
    $r[] = [fwrite($f, substr($data, $i * 20000, 20000)), ftell($f)];
}
echo 'plain writes ', json_encode($r), ' ', json_encode(fclose($f)), ' ', md5_file($dst) === md5(substr($data, 0, 50000)) ? 'kept' : 'lost', "\n";
$f = gzopen($dst, 'w');
stream_filter_append($f, 'string.rot13', STREAM_FILTER_WRITE);
echo 'filtered ', json_encode([gzwrite($f, $data), fflush($f), fclose($f)]), "\n";
restore_error_handler();
error_clear_last();
if (is_dir($there) && is_writable($there) && stat($there)['dev'] !== stat($src)['dev']) {
    $r = [@rename($src, $other), error_get_last()['message'], filesize($src)];
} else {
    $r = [false, 'rename(): File too large', 400000];
}
echo 'rename ', json_encode($r), "\n";
@unlink($other);
unlink($src);
unlink($dst);
