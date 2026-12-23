<?php
// pcntl_exec, get/setpriority, waitid.
function child(callable $f): string {
    $out = tempnam(sys_get_temp_dir(), 'px');
    $pid = pcntl_fork();
    if ($pid === 0) {
        fclose(STDOUT);
        $GLOBALS['o'] = fopen($out, 'w');
        $f();
        exit(9);
    }
    pcntl_waitpid($pid, $st);
    $s = file_get_contents($out);
    unlink($out);
    return $s . ' ' . pcntl_wexitstatus($st);
}
echo child(fn() => pcntl_exec('/bin/sh', ['-c', 'exit 3'])), "\n";
echo child(fn() => pcntl_exec('/bin/sh', ['-c', 'test "$A" = "b c" && test "$7" = "" && test -z "$HOME" && exit 4'], ['A' => 'b c', 7 => 1])), "\n";
class S { function __toString() { return 'exit 5'; } }
echo child(fn() => pcntl_exec('/bin/sh', ['-c', new S])), "\n";
foreach ([
    fn() => pcntl_exec('/nope'),
    fn() => pcntl_strerror(pcntl_get_last_error()),
    fn() => pcntl_exec('/nope', [], ['a' => 'b']),
    fn() => pcntl_exec("a\0b"),
    fn() => pcntl_exec('/nope', ['k' => 1]),
    fn() => pcntl_exec('/nope', ["a\0b"]),
    fn() => pcntl_exec('/nope', [], ['a' => "a\0b"]),
    fn() => pcntl_exec('/nope', [], ["a\0b" => 'a']),
    fn() => pcntl_getpriority() === pcntl_getpriority(getmypid(), PRIO_PROCESS),
    fn() => pcntl_getpriority(2147483000),
    fn() => pcntl_getpriority(null, 77),
    fn() => pcntl_setpriority(pcntl_getpriority()),
    fn() => pcntl_setpriority(1, 2147483000),
    fn() => pcntl_setpriority(1, null, 77),
    fn() => pcntl_waitid(P_PID, 2147483000),
    fn() => pcntl_strerror(pcntl_get_last_error()),
] as $i => $t) {
    try {
        echo $i, ' ', json_encode($t()), "\n";
    } catch (Throwable $e) {
        echo $i, ' ', get_class($e), ': ', preg_replace('/ must be one of PRIO_PGRP, PRIO_USER.*/', ' must be one of ...', $e->getMessage()), "\n";
    }
}
$pid = pcntl_fork();
if ($pid === 0) {
    exit(42);
}
var_dump(pcntl_waitid(P_PID, $pid, $info, WEXITED | WNOWAIT));
var_dump($info['signo'] === SIGCHLD, $info['status'], $info['pid'] === $pid, array_values(array_diff(array_keys($info), ['utime', 'stime'])) === ['signo', 'errno', 'code', 'status', 'pid', 'uid']);
var_dump(pcntl_waitid(P_ALL, null, $info));
var_dump(pcntl_waitid());
// The new program inherits the environment putenv() changed.
putenv('RHP_PX=1');
putenv('RHP_PY=2');
putenv('RHP_PY');
echo child(fn() => pcntl_exec('/bin/sh', ['-c', 'test "$RHP_PX" = 1 && test -z "${RHP_PY+x}" && exit 6'])), "\n";
