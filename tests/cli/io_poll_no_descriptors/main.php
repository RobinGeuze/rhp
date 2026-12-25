<?php
// Io\Poll in a process that has no descriptor left: the backends php found
// at its start are still there, a context over one cannot be made.
use Io\Poll\{Backend, Context, FailedContextInitializationException};
class_exists(FailedContextInitializationException::class);
$native = PHP_OS_FAMILY === 'Linux' ? Backend::Epoll : Backend::Kqueue;
posix_setrlimit(POSIX_RLIMIT_NOFILE, 32, 32);
$files = [];
while ($f = @fopen('/dev/null', 'r')) {
    $files[] = $f;
}
foreach ([Backend::Auto, $native] as $backend) {
    var_dump($backend->supportsEdgeTriggering());
    try {
        new Context($backend);
        echo "made\n";
    } catch (FailedContextInitializationException $e) {
        echo $e->getMessage(), ', ', $e->getCode() === $e::ERROR_TOOBIG ? 'too big' : $e->getCode(), "\n";
    }
}
var_dump($native->isAvailable(), array_column(Backend::getAvailableBackends(), 'name'));
echo (new Context(Backend::Poll))->getBackend()->name, "\n";
array_pop($files);
var_dump($native->isAvailable(), (new Context)->getBackend() === $native);
