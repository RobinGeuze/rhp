namespace {
    final class SysvSemaphore {
        public function __construct() { throw new \Error('Cannot directly construct SysvSemaphore, use sem_get() instead'); }
    }
}
