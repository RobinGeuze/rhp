<?php
// Asynchronous signals that end Io\Poll\Context::wait(): the handlers run
// inside the call.
use Io\Poll\{Backend, Context, Event, FailedPollWaitException};
class Deadline extends Exception {}
pcntl_async_signals(true);
[$r, $w] = stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, 0);
foreach ([Backend::Poll, Backend::Auto] as $backend) {
    $c = new Context($backend);
    $c->add(new StreamPollHandle($r), [Event::Read]);

    pcntl_signal(SIGALRM, function () {
        $caller = debug_backtrace()[1];
        echo 'called in ', $caller['class'], '::', $caller['function'], ' on line ', $caller['line'], "\n";
        throw new Deadline('too late');
    });
    pcntl_alarm(1);
    try {
        $c->wait();
    } catch (Deadline $e) {
        $p = $e->getPrevious();
        echo get_class($e), ' after ', get_class($p), ' ', $p->getCode() === $p::ERROR_INTERRUPTED ? 'interrupted' : '?', "\n";
    }

    pcntl_signal(SIGALRM, function () { echo "alarm\n"; });
    pcntl_alarm(1);
    try {
        $c->wait();
    } catch (FailedPollWaitException $e) {
        echo $e->getMessage(), ', previous: ';
        var_dump($e->getPrevious());
    }

    // Not asynchronous: the handler waits for its dispatch.
    pcntl_async_signals(false);
    pcntl_alarm(1);
    try {
        $c->wait();
    } catch (FailedPollWaitException $e) {
        echo $e->getMessage(), "\n";
    }
    pcntl_signal_dispatch();
    pcntl_async_signals(true);
}
