<?php
// getrlimit/setrlimit, pathconf/fpathconf, mknod and initgroups.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
foreach (posix_getrlimit() as $k => $v) {
    echo $k, ' ', is_int($v) || $v === 'unlimited' ? 'ok' : 'bad', "\n";
}
var_dump(posix_getrlimit(-5), posix_strerror(posix_get_last_error()));
[, $hard] = posix_getrlimit(POSIX_RLIMIT_CORE);
var_dump(posix_setrlimit(POSIX_RLIMIT_CORE, 0, $hard === 'unlimited' ? POSIX_RLIMIT_INFINITY : $hard));
var_dump(posix_getrlimit(POSIX_RLIMIT_CORE)[0], posix_getrlimit()['soft core']);
$f = realpath(sys_get_temp_dir()) . '/rhp_golden_mknod_' . getmypid();
foreach ([
    fn() => posix_setrlimit(POSIX_RLIMIT_CORE, -2, 5),
    fn() => posix_setrlimit(POSIX_RLIMIT_CORE, 5, -2),
    fn() => posix_setrlimit(POSIX_RLIMIT_CORE, 6, 5),
    fn() => posix_pathconf('/', POSIX_PC_NAME_MAX),
    fn() => posix_pathconf('', POSIX_PC_NAME_MAX),
    fn() => posix_pathconf("a\0b", POSIX_PC_NAME_MAX),
    fn() => posix_pathconf('/nope', POSIX_PC_NAME_MAX),
    fn() => posix_strerror(posix_get_last_error()),
    fn() => posix_fpathconf(fopen(__FILE__, 'r'), POSIX_PC_NAME_MAX),
    fn() => posix_fpathconf(fopen('php://memory', 'r'), POSIX_PC_NAME_MAX),
    fn() => posix_fpathconf(-1, POSIX_PC_NAME_MAX),
    fn() => posix_fpathconf('x', POSIX_PC_NAME_MAX),
    fn() => posix_fpathconf([], POSIX_PC_NAME_MAX),
    fn() => posix_mknod($f, POSIX_S_IFIFO | 0600),
    fn() => filetype($f),
    fn() => posix_mknod($f, POSIX_S_IFIFO | 0600),
    fn() => posix_strerror(posix_get_last_error()),
    fn() => posix_mknod($f . 'c', POSIX_S_IFCHR | 0600),
    fn() => posix_mknod("a\0b", 0600),
    fn() => posix_initgroups('', 1),
] as $i => $t) {
    try {
        echo $i, ' ', json_encode($t()), "\n";
    } catch (Throwable $e) {
        echo $i, ' ', get_class($e), ': ', $e->getMessage(), "\n";
    }
}
unlink($f);
