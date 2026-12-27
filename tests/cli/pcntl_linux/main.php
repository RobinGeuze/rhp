<?php
// What pcntl and posix have on Linux and not on macOS. A process of its own:
// it blocks and raises signals and sets its CPU affinity.
if (PHP_OS_FAMILY !== 'Linux') {
    exit("ok\n");
}
ob_start();
$try = function (string $f, ...$a) {
    try {
        echo $f, ': ', json_encode($f(...$a)), "\n";
    } catch (Throwable $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
};
pcntl_sigprocmask(SIG_BLOCK, [SIGUSR1, SIGRTMIN, SIGALRM]);
foreach ([SIGUSR1, SIGRTMIN, SIGALRM] as $signo) {
    posix_kill(posix_getpid(), $signo);
    $r = pcntl_sigwaitinfo([$signo], $info);
    if (isset($info['pid'])) {
        $info['pid'] = $info['pid'] === posix_getpid();
        $info['uid'] = $info['uid'] === posix_getuid();
    }
    echo $r === $signo ? 'got it' : 'bad', ' ', json_encode($info), "\n";
}
$info = 'kept';
$try('pcntl_sigtimedwait', [SIGUSR1], $info, 0, 1000);
echo $info, ' ', pcntl_get_last_error(), "\n";
$try('pcntl_sigwaitinfo', []);
$try('pcntl_sigwaitinfo', [0]);
$try('pcntl_sigwaitinfo', [[]]);
$try('pcntl_sigwaitinfo', ['x']);
$try('pcntl_sigtimedwait', [], $info, -1);
$try('pcntl_sigtimedwait', [1], $info, -1, -1);
$try('pcntl_sigtimedwait', [1], $info, 1, 1000000000);
$try('pcntl_sigtimedwait', [1]);
$cpus = pcntl_getcpuaffinity();
var_dump($cpus === pcntl_getcpuaffinity(posix_getpid()), in_array(pcntl_getcpu(), $cpus, true));
$try('pcntl_getcpuaffinity', 999999999);
echo pcntl_get_last_error(), "\n";
$try('pcntl_setcpuaffinity');
$try('pcntl_setcpuaffinity', null, []);
$try('pcntl_setcpuaffinity', null, ["a\0b"]);
$try('pcntl_setcpuaffinity', null, ['01']);
$try('pcntl_setcpuaffinity', null, [1.0]);
$try('pcntl_setcpuaffinity', null, [null]);
$try('pcntl_setcpuaffinity', 999999999, [$cpus[0]]);
$try('pcntl_setcpuaffinity', null, [(string) $cpus[0], $cpus[0]]);
echo json_encode(pcntl_getcpuaffinity() === [$cpus[0]]), "\n";
foreach ([-1, PHP_INT_MAX, '-5'] as $cpu) {
    try {
        pcntl_setcpuaffinity(null, [$cpu]);
    } catch (ValueError $e) {
        echo preg_replace('/0 and \d+/', '0 and N', $e->getMessage()), "\n";
    }
}
$try('pcntl_unshare', -1);
$try('pcntl_unshare', 0);
$try('posix_eaccess', '');
$try('posix_eaccess', "a\0b");
$try('posix_eaccess', '/', POSIX_X_OK);
$try('posix_eaccess', '/nonexistent');
echo posix_strerror(posix_get_last_error()), "\n";
foreach (['SI_USER', 'SI_TKILL', 'CLD_EXITED', 'POLL_HUP', 'ILL_BADSTK', 'FPE_FLTSUB', 'BUS_OBJERR', 'CLONE_NEWNS', 'CLONE_NEWCGROUP', 'PCNTL_ELIBBAD'] as $c) {
    echo $c, '=', constant($c), ' ';
}
$out = strtr(ob_get_clean(), ["\0" => '\0']) . "\n";
// php 8.6.1's output, here because the other systems print only "ok".
echo $out === <<<'EXPECTED'
got it {"signo":10,"errno":0,"code":0,"pid":true,"uid":true}
got it {"signo":34,"errno":0,"code":0,"pid":true,"uid":true}
got it {"signo":14,"errno":0,"code":0}
pcntl_sigtimedwait: false
kept 0
pcntl_sigwaitinfo: ValueError: pcntl_sigwaitinfo(): Argument #1 ($signals) must not be empty
pcntl_sigwaitinfo: ValueError: pcntl_sigwaitinfo(): Argument #1 ($signals) signals must be between 1 and 64
pcntl_sigwaitinfo: TypeError: pcntl_sigwaitinfo(): Argument #1 ($signals) signals must be of type int, array given
pcntl_sigwaitinfo: TypeError: pcntl_sigwaitinfo(): Argument #1 ($signals) signals must be of type int, string given
pcntl_sigtimedwait: ValueError: pcntl_sigtimedwait(): Argument #1 ($signals) must not be empty
pcntl_sigtimedwait: ValueError: pcntl_sigtimedwait(): Argument #3 ($seconds) must be greater than or equal to 0
pcntl_sigtimedwait: ValueError: pcntl_sigtimedwait(): Argument #4 ($nanoseconds) must be between 0 and 1e9
pcntl_sigtimedwait: ValueError: pcntl_sigtimedwait(): At least one of argument #3 ($seconds) or argument #4 ($nanoseconds) must be greater than 0
bool(true)
bool(true)
pcntl_getcpuaffinity: ValueError: pcntl_getcpuaffinity(): Argument #1 ($process_id) invalid process (999999999)
3
pcntl_setcpuaffinity: ValueError: pcntl_setcpuaffinity(): Argument #2 ($cpu_ids) must not be empty
pcntl_setcpuaffinity: ValueError: pcntl_setcpuaffinity(): Argument #2 ($cpu_ids) must not be empty
pcntl_setcpuaffinity: ValueError: pcntl_setcpuaffinity(): Argument #2 ($cpu_ids) cpu id invalid value (a\0b)
pcntl_setcpuaffinity: ValueError: pcntl_setcpuaffinity(): Argument #2 ($cpu_ids) cpu id invalid value (01)
pcntl_setcpuaffinity: TypeError: pcntl_setcpuaffinity(): Argument #2 ($cpu_ids) value must be of type int|string, float given
pcntl_setcpuaffinity: TypeError: pcntl_setcpuaffinity(): Argument #2 ($cpu_ids) value must be of type int|string, null given
pcntl_setcpuaffinity: ValueError: pcntl_setcpuaffinity(): Argument #1 ($process_id) invalid process (999999999)
pcntl_setcpuaffinity: true
true
pcntl_setcpuaffinity(): Argument #2 ($cpu_ids) cpu id must be between 0 and N (-1)
pcntl_setcpuaffinity(): Argument #2 ($cpu_ids) cpu id must be between 0 and N (9223372036854775807)
pcntl_setcpuaffinity(): Argument #2 ($cpu_ids) cpu id must be between 0 and N (-5)
pcntl_unshare: ValueError: pcntl_unshare(): Argument #1 ($flags) must be a combination of CLONE_* flags, or at least one flag is unsupported by the kernel
pcntl_unshare: true
posix_eaccess: ValueError: posix_eaccess(): Argument #1 ($filename) must not be empty
posix_eaccess: ValueError: posix_eaccess(): Argument #1 ($filename) must not contain any null bytes
posix_eaccess: true
posix_eaccess: false
No such file or directory
SI_USER=0 SI_TKILL=-6 CLD_EXITED=1 POLL_HUP=6 ILL_BADSTK=8 FPE_FLTSUB=8 BUS_OBJERR=3 CLONE_NEWNS=131072 CLONE_NEWCGROUP=33554432 PCNTL_ELIBBAD=80 

EXPECTED ? "ok\n" : $out;
