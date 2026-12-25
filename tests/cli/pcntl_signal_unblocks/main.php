<?php
// pcntl_signal() unblocks its signal; pcntl_waitpid() without rusage is
// waitpid(), which refuses unknown flags.
function mask(): string
{
    pcntl_sigprocmask(SIG_UNBLOCK, [SIGWINCH], $old);
    $names = [SIGUSR1 => 'USR1', SIGUSR2 => 'USR2', SIGHUP => 'HUP'];
    return implode(' ', array_values(array_intersect_key($names, array_flip($old))));
}
pcntl_sigprocmask(SIG_BLOCK, [SIGUSR1, SIGUSR2, SIGHUP]);
echo mask(), "\n";
pcntl_signal(SIGUSR2, function (int $signo) {
    echo $signo === SIGUSR2 ? "got USR2\n" : "got $signo\n";
});
echo mask(), "\n";
posix_kill(posix_getpid(), SIGUSR2);
pcntl_signal_dispatch();
pcntl_signal(SIGHUP, SIG_IGN);
echo mask(), "\n";

var_dump(pcntl_waitpid(-1, $status, -1), pcntl_get_last_error() === PCNTL_EINVAL);
var_dump(pcntl_wait($status), pcntl_get_last_error() === PCNTL_ECHILD);
