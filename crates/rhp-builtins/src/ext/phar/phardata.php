    public function __construct(string $filename, int $flags = FilesystemIterator::SKIP_DOTS | FilesystemIterator::UNIX_PATHS, ?string $alias = null, int $format = 0) {
        $this->__init($filename, $flags, $alias, $format);
    }
    public function compress(int $compression, ?string $extension = null): ?PharData { return self::__converted($this->__do('compress', $compression, $extension)); }
    public function decompress(?string $extension = null): ?PharData { return self::__converted($this->__do('decompress', $extension)); }
    public function setAlias(string $alias): bool { return $this->__do('setAlias', $alias); }
    public function setDefaultStub(?string $index = null, ?string $webIndex = null): bool { return $this->__setDefaultStub($index, $webIndex); }
