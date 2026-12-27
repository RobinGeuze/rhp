class PharException extends Exception {}
class PharFileInfo extends SplFileInfo {
    public function __construct(string $filename) {
        __spl_path_arg('PharFileInfo::__construct', 'filename', $filename);
        __phar_entry($this, '__construct', [$filename]);
        parent::__construct($filename);
    }
    public function __destruct() { __phar_entry($this, '__destruct', []); }
    public function chmod(int $perms): void { clearstatcache(); __phar_entry($this, 'chmod', [$perms]); }
    public function compress(int $compression): true { return __phar_entry($this, 'compress', [$compression]); }
    public function decompress(): true { return __phar_entry($this, 'decompress', []); }
    public function delMetadata(): true { return __phar_entry($this, 'delMetadata', []); }
    public function getCompressedSize(): int { return __phar_entry($this, 'getCompressedSize', []); }
    public function getCRC32(): int { return __phar_entry($this, 'getCRC32', []); }
    public function getContent(): string { return __phar_entry($this, 'getContent', []); }
    public function getMetadata(array $unserializeOptions = []): mixed { return __phar_entry($this, 'getMetadata', [$unserializeOptions]); }
    public function getPharFlags(): int { return __phar_entry($this, 'getPharFlags', []); }
    public function hasMetadata(): bool { return __phar_entry($this, 'hasMetadata', []); }
    public function isCompressed(?int $compression = null): bool { return __phar_entry($this, 'isCompressed', [$compression]); }
    public function isCRCChecked(): bool { return __phar_entry($this, 'isCRCChecked', []); }
    public function setMetadata(mixed $metadata): void { __phar_entry($this, 'setMetadata', [$metadata]); }
}
