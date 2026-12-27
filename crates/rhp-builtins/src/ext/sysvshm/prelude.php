namespace {
    final class SysvSharedMemory {
        public function __construct() { throw new \Error('Cannot directly construct SysvSharedMemory, use shm_attach() instead'); }
    }
}
