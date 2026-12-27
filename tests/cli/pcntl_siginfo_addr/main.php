<?php
// The address in a fault signal's siginfo is an int.
pcntl_signal(SIGSEGV, function (int $signo, array $info) {
    var_dump($signo === SIGSEGV, gettype($info['addr']));
});
posix_kill(posix_getpid(), SIGSEGV);
pcntl_signal_dispatch();

foreach ([-1, 4294967296] as $seconds) {
    try {
        pcntl_alarm($seconds);
    } catch (ValueError $e) {
        echo $e->getMessage(), "\n";
    }
}
