<?php
// posix_access(), posix_mkfifo() and posix_mknod(): the path is expanded,
// and open_basedir refuses without a warning.
$dir = sys_get_temp_dir() . '/rhp_posix_access_' . getmypid();
mkdir($dir);
touch("$dir/f");
$show = function (bool $r) {
    echo json_encode($r), ' ', posix_strerror(posix_get_last_error()), "\n";
};
$show(posix_access("$dir/f/"));
$show(posix_access(str_repeat('a', 5000)));
$show(posix_access("$dir/none"));
var_dump(posix_access("$dir/none/../f"), posix_access("$dir/f", POSIX_R_OK));
ini_set('open_basedir', $dir);
$show(posix_access('/'));
$show(posix_access("$dir/../f"));
$show(posix_access("$dir/none"));
$show(posix_mkfifo('/rhp_no_such_fifo', 0600));
$show(posix_mknod('/rhp_no_such_fifo', POSIX_S_IFIFO | 0600));
var_dump(posix_access("$dir/f"), posix_mkfifo("$dir/fifo", 0600), filetype("$dir/fifo"));
unlink("$dir/fifo");
unlink("$dir/f");
rmdir($dir);
