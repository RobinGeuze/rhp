<?php
// A signal that a builtin queues is handled as it returns: with the call on
// the trace, but not when the builtin runs as another one's callback.
pcntl_async_signals(true);
pcntl_signal(SIGUSR1, function () { throw new Exception('from the handler'); });
foreach ([
    fn () => posix_kill(getmypid(), SIGUSR1),
    fn () => array_map('posix_kill', [getmypid()], [SIGUSR1]),
    fn () => call_user_func('posix_kill', getmypid(), SIGUSR1),
    fn () => ('posix_kill')(getmypid(), SIGUSR1),
] as $f) {
    try {
        $f();
    } catch (Exception $e) {
        echo $e->getMessage(), "\n";
        foreach ($e->getTrace() as $i => $t) echo "  #$i ", isset($t['line']) ? 'called ' : 'internal ', str_starts_with($t['function'], '{') ? '{closure}' : $t['function'], "\n";
    }
}
