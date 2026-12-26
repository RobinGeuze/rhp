namespace Io {
    class IoException extends \Exception {}
}
namespace Io\Poll {
    enum Backend {
        case Auto;
        case Poll;
        case Epoll;
        case Kqueue;
        case EventPorts;
        case WSAPoll;

        public static function getAvailableBackends(): array { return __io_poll('getAvailableBackends'); }
        public function isAvailable(): bool { return __io_poll('isAvailable', $this); }
        public function supportsEdgeTriggering(): bool { return __io_poll('supportsEdgeTriggering', $this); }
    }

    enum Event {
        case Read;
        case Write;
        case Error;
        case HangUp;
        case ReadHangUp;
        case OneShot;
        case EdgeTriggered;
    }

    interface Handle {}

    final class Watcher {
        private final function __construct() { throw new \Error('Cannot directly construct Watcher, use Context::add'); }
        public function getHandle(): Handle { return __io_poll_watcher('getHandle', $this); }
        public function getWatchedEvents(): array { return __io_poll_watcher('getWatchedEvents', $this); }
        public function getTriggeredEvents(): array { return __io_poll_watcher('getTriggeredEvents', $this); }
        public function getData(): mixed { return __io_poll_watcher('getData', $this); }
        public function hasTriggered(Event $event): bool { return __io_poll_watcher('hasTriggered', $this, $event); }
        public function isActive(): bool { return __io_poll_watcher('isActive', $this); }
        public function modify(array $events, mixed $data = null): void {
            if (func_num_args() > 1) { __io_poll_watcher('modify', $this, $events, $data); }
            else { __io_poll_watcher('modify', $this, $events); }
        }
        public function modifyEvents(array $events): void { __io_poll_watcher('modifyEvents', $this, $events); }
        public function modifyData(mixed $data): void { __io_poll_watcher('modifyData', $this, $data); }
        public function remove(): void { __io_poll_watcher('remove', $this); }
    }

    final class Context {
        public function __construct(Backend $backend = Backend::Auto) { __io_poll_context('__construct', $this, $backend); }
        public function add(Handle $handle, array $events, mixed $data = null): Watcher { return __io_poll_context('add', $this, $handle, $events, $data); }
        public function wait(?\Time\Duration $timeout = null, ?int $maxEvents = null): array { return __io_poll_context('wait', $this, $timeout, $maxEvents); }
        public function getBackend(): Backend { return __io_poll_context('getBackend', $this); }
    }

    class PollException extends \Io\IoException {}

    abstract class FailedPollOperationException extends PollException {
        public const int ERROR_NONE = 0;
        public const int ERROR_SYSTEM = 1;
        public const int ERROR_NOMEM = 2;
        public const int ERROR_INVALID = 3;
        public const int ERROR_EXISTS = 4;
        public const int ERROR_NOTFOUND = 5;
        public const int ERROR_TIMEOUT = 6;
        public const int ERROR_INTERRUPTED = 7;
        public const int ERROR_PERMISSION = 8;
        public const int ERROR_TOOBIG = 9;
        public const int ERROR_AGAIN = 10;
        public const int ERROR_NOSUPPORT = 11;
    }

    class FailedContextInitializationException extends FailedPollOperationException {}
    class FailedHandleAddException extends FailedPollOperationException {}
    class FailedWatcherModificationException extends FailedPollOperationException {}
    class FailedPollWaitException extends FailedPollOperationException {}
    class BackendUnavailableException extends PollException {}
    class InactiveWatcherException extends PollException {}
    class HandleAlreadyWatchedException extends PollException {}
    class InvalidHandleException extends PollException {}
}
namespace {
    final class StreamPollHandle implements \Io\Poll\Handle {
        public function __construct($stream) { __io_poll('handle::__construct', $this, $stream); }
        public function getStream() { return __io_poll('handle::getStream', $this); }
        public function isValid(): bool { return __io_poll('handle::isValid', $this); }
    }
}
