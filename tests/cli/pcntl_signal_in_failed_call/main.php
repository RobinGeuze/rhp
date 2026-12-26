<?php
// A queued signal's handler runs before a call that threw is left: what it
// throws has the call's exception as its previous one.
class Timeout extends Exception {}
pcntl_async_signals(true);
pcntl_signal(SIGALRM, function () { echo "handler\n"; throw new Timeout('deadline'); }, false);
$fifo = sys_get_temp_dir() . '/rhp_fifo_' . getmypid();
posix_mkfifo($fifo, 0600);
pcntl_alarm(1);
try {
    new SplFileObject($fifo);
} catch (Timeout $e) {
    echo $e->getMessage(), ', previous: ', get_debug_type($e->getPrevious()), "\n";
    // (after the handler itself)
    foreach (array_slice($e->getTrace(), 1) as $f) echo $f['class'], '::', $f['function'], "\n";
}
unlink($fifo);
