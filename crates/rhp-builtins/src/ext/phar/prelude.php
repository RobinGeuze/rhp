
class PharException extends Exception {}
class Phar extends RecursiveDirectoryIterator implements Countable, ArrayAccess {
    private $__file = null;
    // How many objects there are of an archive.
    public static $__refs = [];
    // The archives startBuffering() was called for.
    private static $__buf = [];
    const NONE = 0;
    const COMPRESSED = 61440;
    const GZ = 4096;
    const BZ2 = 8192;
    const PHAR = 1;
    const TAR = 2;
    const ZIP = 3;
    const MD5 = 1;
    const SHA1 = 2;
    const SHA256 = 3;
    const SHA512 = 4;
    const OPENSSL = 16;
    const OPENSSL_SHA256 = 17;
    const OPENSSL_SHA512 = 18;
    const PHP = 0;
    const PHPS = 1;
    public function __construct(string $filename, int $flags = FilesystemIterator::SKIP_DOTS | FilesystemIterator::UNIX_PATHS, ?string $alias = null) {
        if ($this->__file !== null) { __spl_path_arg('Phar::__construct', 'filename', $filename); throw new BadMethodCallException('Cannot call constructor twice'); }
        [$this->__file, $entry] = __phar_open($filename, $alias);
        self::$__refs[$this->__file] = (self::$__refs[$this->__file] ?? 0) + 1;
        parent::__construct('phar://' . $this->__file . $entry, $flags);
        $this->__infoClass = 'PharFileInfo';
    }
    private function __arc(): array {
        if ($this->__file === null) { throw new BadMethodCallException('Cannot call method on an uninitialized Phar object'); }
        return __phar_info($this->__file);
    }
    public function __destruct() {
        if ($this->__file !== null && isset(self::$__refs[$this->__file])) { self::$__refs[$this->__file]--; }
    }
    private function __readonly(string $why = 'Write operations disabled by the php.ini setting phar.readonly', string $class = 'BadMethodCallException'): never {
        $this->__arc();
        if (self::canWrite()) { throw new UnexpectedValueException('phar error: writing "' . $this->__file . '" is not supported'); }
        throw new $class($why);
    }
    // php parses $mode only to choose the recursive count, which is the same.
    public function count(int $mode = COUNT_NORMAL): int { return $this->__arc()['count']; }
    public function getAlias(): ?string { return $this->__arc()['alias']; }
    public function getPath(): string { $this->__arc(); return $this->__file; }
    public function getVersion(): string { return $this->__arc()['version']; }
    public function getSignature(): array|false { $a = $this->__arc(); return isset($a['hash']) ? ['hash' => $a['hash'], 'hash_type' => $a['hash_type']] : false; }
    public function getStub(): string { $this->__arc(); return __phar_stub($this->__file); }
    public function hasMetadata(): bool { return $this->__arc()['meta'] !== ''; }
    public function getMetadata(array $unserializeOptions = []): mixed { $m = $this->__arc()['meta']; return $m === '' ? null : unserialize($m, $unserializeOptions); }
    public function isCompressed(): int|false { return $this->__arc()['compression'] ?: false; }
    public function isBuffering(): bool { $this->__arc(); return isset(self::$__buf[$this->__file]); }
    public function isWritable(): bool { $this->__arc(); return self::canWrite() && (fileperms($this->__file) & 0222) !== 0; }
    public function isFileFormat(int $format): bool {
        $this->__arc();
        if ($format < self::PHAR || $format > self::ZIP) { throw new PharException('Unknown file format specified'); }
        return $format === $this->__arc()['format'];
    }
    public function offsetExists($localName): bool { $this->__arc(); return $localName !== '' && !str_starts_with($localName, '.phar') && file_exists('phar://' . $this->__file . '/' . $localName); }
    public function offsetGet($localName): SplFileInfo {
        $this->__arc();
        if ($localName === '' || !file_exists('phar://' . $this->__file . '/' . $localName)) { throw new BadMethodCallException('Entry ' . $localName . ' does not exist'); }
        return new ($this->__infoClass)('phar://' . $this->__file . '/' . $localName);
    }
    public function offsetSet($localName, $value): void { $this->__arc(); $this->__readonly(); }
    public function offsetUnset($localName): void { $this->__arc(); $this->__readonly(); }
    final public static function mapPhar($alias = null, $dataoffset = 0) { return __phar_mapphar($alias); }
    final public static function loadPhar($filename, $alias = null) { return __phar_loadphar($filename, $alias); }
    final public static function running($retphar = true) { return __phar_running($retphar); }
    // !PHAR_G(readonly): phar.readonly as zend_ini_parse_bool reads it.
    final public static function canWrite(): bool { $v = strtolower((string) ini_get('phar.readonly')); return !(in_array($v, ['true', 'yes', 'on'], true) || (int) $v !== 0); }
    final public static function canCompress($type = 0) { return $type === self::GZ || $type === self::BZ2 || $type === 0; }
    final public static function isValidPharFilename(string $filename, bool $executable = true): bool { return __phar_valid_filename($filename, $executable, 'Phar'); }
    final public static function interceptFileFuncs() {}
    final public static function createDefaultStub(?string $index = null, ?string $webIndex = null): string {
        __spl_path_arg('Phar::createDefaultStub', 'index', (string) $index);
        __spl_path_arg('Phar::createDefaultStub', 'webIndex', (string) $webIndex, 2);
        foreach (['filename' => $index, 'web filename' => $webIndex] as $what => $name) {
            if (strlen((string) $name) > 400) { throw new PharException('Illegal ' . $what . ' passed in for stub creation, was ' . strlen($name) . ' characters long, and only 400 or less is allowed'); }
        }
        return __phar_default_stub($index ?? 'index.php', $webIndex ?? 'index.php');
    }
    final public static function apiVersion(): string { return '1.1.1'; }
    final public static function getSupportedCompression(): array { return ['GZ', 'BZIP2']; }
    final public static function getSupportedSignatures(): array { return ['MD5', 'SHA-1', 'SHA-256', 'SHA-512', 'OpenSSL', 'OpenSSL_SHA256', 'OpenSSL_SHA512']; }
    final public static function unlinkArchive(string $filename): true {
        __spl_path_arg('Phar::unlinkArchive', 'filename', $filename);
        if ($filename === '') { throw new PharException('Unknown phar archive ""'); }
        $file = PharData::__openFile($filename) ?? __phar_load($filename);
        if (is_array($file)) { throw new PharException('Unknown phar archive "' . $filename . '"' . ($file[0] === '' ? '' : ': ' . $file[0])); }
        if (__phar_running(false) === $filename) {
            throw new PharException('phar archive "' . $filename . '" cannot be unlinked from within itself');
        }
        if ((self::$__refs[$file] ?? 0) > 0 || PharData::__inUse($file)) {
            throw new PharException('phar archive "' . $filename . '" has open file handles or objects.  fclose() all file handles, and unset() all objects prior to calling unlinkArchive()');
        }
        PharData::__close($file);
        __phar_forget($file);
        @unlink($file);
        return true;
    }
    public function getModified(): bool { $this->__arc(); return false; }
    public function startBuffering(): void { $this->__arc(); self::$__buf[$this->__file] = true; }
    public function stopBuffering(): void { $this->__readonly('Cannot write out phar archive, phar is read-only', 'UnexpectedValueException'); }
    public function delete(string $localName): true { $this->__readonly('Cannot write out phar archive, phar is read-only', 'UnexpectedValueException'); }
    public function setAlias(string $alias): true { $this->__readonly('Cannot write out phar archive, phar is read-only', 'UnexpectedValueException'); }
    public function setStub($stub, int $length = -1): true { $this->__readonly('Cannot change stub, phar is read-only', 'UnexpectedValueException'); }
    public function setDefaultStub(?string $index = null, ?string $webIndex = null): true {
        if (($index !== null || $webIndex !== null) && $this->__arc()['format'] !== self::PHAR) {
            throw new ValueError('Phar::setDefaultStub(): Argument ' . ($index !== null ? '#1 ($index)' : '#2 ($webIndex)') . ' must be null for a tar- or zip-based phar stub, string given');
        }
        $this->__readonly('Cannot change stub: phar.readonly=1', 'UnexpectedValueException');
    }
    public function setSignatureAlgorithm(int $algo, #[\SensitiveParameter] ?string $privateKey = null): void { $this->__readonly('Cannot set signature algorithm, phar is read-only', 'UnexpectedValueException'); }
    public function compress(int $compression, ?string $extension = null): ?Phar { $this->__readonly('Cannot compress phar archive, phar is read-only', 'UnexpectedValueException'); }
    public function decompress(?string $extension = null): ?Phar { $this->__readonly('Cannot decompress phar archive, phar is read-only', 'UnexpectedValueException'); }
    public function compressFiles(int $compression): void { $this->__readonly('Phar is readonly, cannot change compression'); }
    public function decompressFiles(): true { $this->__readonly('Phar is readonly, cannot change compression'); }
    public function copy(string $from, string $to): true {
        __spl_path_arg('Phar::copy', 'from', $from);
        __spl_path_arg('Phar::copy', 'to', $to, 2);
        $this->__readonly('Cannot copy "' . $from . '" to "' . $to . '", phar is read-only', 'UnexpectedValueException');
    }
    public function setMetadata(mixed $metadata): void { $this->__readonly(); }
    public function delMetadata(): true { $this->__readonly(); }
    // phar_get_or_create_entry_data for a read-only archive
    private function __noEntry(string $what, string $name): never {
        $name = explode("\0", $name, 2)[0];
        $this->__readonly($what . ' ' . $name . ' does not exist and cannot be created: phar error: file "' . $name . '" in phar "' . $this->__file . '" cannot be opened for writing, disabled by ini setting');
    }
    public function addEmptyDir(string $directory): void {
        __spl_path_arg('Phar::addEmptyDir', 'directory', $directory);
        $this->__arc();
        if (preg_match('~^/?\.phar(?:[/\\\\]|\z)~', $directory)) { throw new BadMethodCallException('Cannot create a directory in magic ".phar" directory'); }
        $this->__noEntry('Directory', $directory);
    }
    public function addFromString(string $localName, string $contents): void {
        __spl_path_arg('Phar::addFromString', 'localName', $localName);
        $this->__arc();
        if (preg_match('~^/?\.phar(?:[/\\\\]|\z)~', $localName)) { throw new BadMethodCallException('Cannot create any files in magic ".phar" directory'); }
        $this->__noEntry('Entry', $localName);
    }
    public function addFile(string $filename, ?string $localName = null): void {
        __spl_path_arg('Phar::addFile', 'filename', $filename);
        $this->__arc();
        if (!str_contains($filename, '://') && !__phar_basedir('Phar::addFile', $filename)) {
            throw new RuntimeException('phar error: unable to open file "' . $filename . '" to add to phar archive, open_basedir restrictions prevent this');
        }
        // (php says nothing when it does not open)
        $f = preg_match('~^data:|://~i', $filename) || is_readable($filename) ? @fopen($filename, 'rb') : false;
        if ($f === false) { throw new RuntimeException('phar error: unable to open file "' . $filename . '" to add to phar archive'); }
        fclose($f);
        self::addFromString($localName ?? $filename, '');
    }
    public function buildFromDirectory(string $directory, string $pattern = ''): array {
        __spl_path_arg('Phar::buildFromDirectory', 'directory', $directory);
        $this->__readonly('Cannot write to archive - write operations restricted by INI setting', 'UnexpectedValueException');
    }
    public function buildFromIterator(Traversable $iterator, ?string $baseDirectory = null): array {
        $this->__readonly('Cannot write out phar archive, phar is read-only', 'UnexpectedValueException');
    }
    public function convertToExecutable(?int $format = null, ?int $compression = null, ?string $extension = null): ?Phar { $this->__readonly('Cannot write out executable phar archive, phar is read-only', 'UnexpectedValueException'); }
    public function convertToData(?int $format = null, ?int $compression = null, ?string $extension = null): ?PharData {
        $a = $this->__arc();
        return PharData::__toData($this->__file, __phar_entries($this->__file), $a['meta'], $a['format'], $a['compression'], $format, $compression, $extension);
    }
    public function extractTo(string $directory, array|string|null $files = null, bool $overwrite = false): bool {
        $this->__arc();
        __spl_path_arg('Phar::extractTo', 'directory', $directory);
        $ents = [];
        foreach (__phar_entries($this->__file) as $e) { $ents[$e['name']] = $e; }
        return PharData::__extractAll('Phar::extractTo', $this->__file, $ents, $directory, $files, $overwrite);
    }
}
class PharFileInfo extends SplFileInfo {
    private $__c = null; private $__d = false; private $__m = 0; private $__mode = 0666; private $__arc = null; private $__name = ''; private $__e = null; private $__target = null; private $__temp = false; private $__err = null;
    public function __construct(string $filename) {
        if ($this->__arc !== null) { throw new BadMethodCallException('Cannot call constructor twice'); }
        [$this->__arc, $this->__name, $this->__e] = __phar_entry($filename);
        $this->__d = !is_array($this->__e);
        $this->__temp = $this->__e === null;
        if ($this->__d && $this->__e !== null) { $this->__e = [0, 0, 0, $this->__e, true]; }
        parent::__construct($filename);
    }
    // An entry of a PharData, which holds its entries itself.
    public static function __make(string $path, string $arc, array $e, bool $exact): PharFileInfo {
        $f = __reflect_new_instance_noctor('PharFileInfo');
        $f->__setPath($path);
        if (!$exact) {
            // (stat() finds no entry of that name)
            $f->__d = $e['dir']; $f->__arc = $arc; $f->__name = $e['name']; $f->__target = $e['target'] ?? $e['content'];
            $f->__e = [strlen($e['content']), crc32($e['content']), 0, '', true];
            return $f;
        }
        $f->__temp = isset($e['temp']); $f->__err = $e['err'] ?? null;
        $f->__e = [isset($e['raw']) ? strlen($e['raw']) : strlen($e['content']), $e['crc'] ?? null, $e['comp'] ?? 0, $e['meta'] ?? '', !isset($e['unread'])];
        $f->__c = $e['content']; $f->__d = $e['dir']; $f->__m = $e['mtime']; $f->__mode = $e['mode']; $f->__arc = $arc; $f->__name = $e['name']; $f->__target = $e['target'] ?? null;
        return $f;
    }
    private function __init(): void {
        if ($this->__arc === null) { throw new BadMethodCallException('Cannot call method on an uninitialized PharFileInfo object'); }
    }
    public function getContent(): string {
        $this->__init();
        if ($this->__d) {
            throw new BadMethodCallException('phar error: Cannot retrieve contents, "' . $this->__name . '" in phar "' . $this->__arc . '" is a directory');
        }
        $c = $this->__err !== null ? [$this->__err] : ($this->__target ?? $this->__c ?? __phar_content($this->__arc, $this->__name));
        if (is_array($c)) {
            throw new BadMethodCallException('phar error: Cannot retrieve contents, "' . $this->__name . '" in phar "' . $this->__arc . '": ' . $c[0]);
        }
        // (the crc32 of a compressed entry is checked as it is read)
        if (($this->__e[2] ?? 0) & 0xF000) { $this->__e[4] = true; }
        return $c;
    }
    // Refuses a change of an entry of an executable archive; php says $why.
    private function __writable(string $why, string $class = 'BadMethodCallException'): void {
        if (PharData::__format($this->__arc) !== null) { return; }
        if (Phar::canWrite()) { throw new UnexpectedValueException('phar error: writing "' . $this->__arc . '" is not supported'); }
        throw new $class($why);
    }
    private function __change(string $method, array $set): void {
        $this->__e = PharData::__change('PharFileInfo::' . $method, $this->__arc, $this->__name, $set);
    }
    public function chmod(int $perms): void {
        $this->__init();
        if ($this->__temp) { throw new BadMethodCallException('Phar entry "' . $this->__name . '" is a temporary directory (not an actual entry in the archive), cannot chmod'); }
        $this->__writable('Cannot modify permissions for file "' . $this->__name . '" in phar "' . $this->__arc . '", write operations are prohibited', 'PharException');
        $this->__mode = $perms & 0777;
        $this->__change('chmod', ['mode' => $perms & 0777]);
    }
    public function setMetadata(mixed $metadata): void {
        $this->__init();
        $this->__writable('Write operations disabled by the php.ini setting phar.readonly');
        if ($this->__temp) { throw new BadMethodCallException('Phar entry is a temporary directory (not an actual entry in the archive), cannot set metadata'); }
        $this->__change('setMetadata', ['meta' => serialize($metadata)]);
    }
    public function delMetadata(): true {
        $this->__init();
        $this->__writable('Write operations disabled by the php.ini setting phar.readonly');
        if ($this->__temp) { throw new BadMethodCallException('Phar entry is a temporary directory (not an actual entry in the archive), cannot delete metadata'); }
        if ($this->hasMetadata()) { $this->__change('delMetadata', ['meta' => '']); }
        return true;
    }
    public function compress(int $compression): true {
        $this->__init();
        if ((PharData::__format($this->__arc) ?? __phar_info($this->__arc)['format']) === Phar::TAR) {
            throw new BadMethodCallException('Cannot compress with Gzip compression, not possible with tar-based phar archives');
        }
        if ($this->__d) { throw new BadMethodCallException('Phar entry is a directory, cannot set compression'); }
        $this->__writable('Phar is readonly, cannot change compression');
        if ($compression !== Phar::GZ && $compression !== Phar::BZ2) { throw new BadMethodCallException('Unknown compression type specified'); }
        if (($this->__e[2] & 0xF000) === $compression) { return true; }
        if ($this->__e[2] & 0xF000 && $this->__err !== null) {
            [$from, $to] = $compression === Phar::GZ ? ['bzip2', 'gzip'] : ['gzip', 'bzip2'];
            throw new BadMethodCallException('phar error: Cannot decompress ' . $from . '-compressed file "' . $this->__name . '" in phar "' . $this->__arc . '" in order to compress with ' . $to . ': ' . $this->__err);
        }
        $this->__change('compress', ['comp' => $compression]);
        return true;
    }
    public function decompress(): true {
        $this->__init();
        if ($this->__d) { throw new BadMethodCallException('Phar entry is a directory, cannot set compression'); }
        if (!(($this->__e[2] ?? 0) & 0xF000)) { return true; }
        $this->__writable('Phar is readonly, cannot decompress');
        if ($this->__err !== null) {
            throw new BadMethodCallException('Phar error: Cannot decompress ' . ($this->__e[2] & Phar::GZ ? 'gzip' : 'bz2') . '-compressed file "' . $this->__name . '" in phar "' . $this->__arc . '": ' . $this->__err);
        }
        $this->__change('decompress', ['comp' => 0]);
        return true;
    }
    public function __destruct() {}
    public function isDir(): bool { return $this->__c === null ? parent::isDir() : $this->__d; }
    public function isFile(): bool { return $this->__c === null ? parent::isFile() : !$this->__d; }
    public function isLink(): bool { return $this->__c === null ? parent::isLink() : false; }
    public function isReadable(): bool { return $this->__c === null ? parent::isReadable() : true; }
    public function isWritable(): bool { return $this->__c === null ? parent::isWritable() : true; }
    public function getSize(): int|false { return $this->__c === null ? parent::getSize() : strlen($this->__c); }
    public function getMTime(): int|false { return $this->__c === null ? parent::getMTime() : $this->__m; }
    public function getCTime(): int|false { return $this->__c === null ? parent::getCTime() : $this->__m; }
    public function getATime(): int|false { return $this->__c === null ? parent::getATime() : $this->__m; }
    public function getPerms(): int|false { return $this->__c === null ? parent::getPerms() : ($this->__d ? 040000 : 0100000) | $this->__mode; }
    public function getType(): string|false { return $this->__c === null ? parent::getType() : ($this->__d ? 'dir' : 'file'); }
    public function getCompressedSize(): int { $this->__init(); return $this->__e[0] ?? strlen((string) $this->__c); }
    public function getCRC32(): int {
        $this->__init();
        if ($this->__d) { throw new BadMethodCallException('Phar entry is a directory, does not have a CRC'); }
        if ($this->__e !== null && !$this->__e[4]) { throw new BadMethodCallException('Phar entry was not CRC checked'); }
        return $this->__e[1] ?? crc32($this->__c);
    }
    public function isCRCChecked(): bool { $this->__init(); return $this->__e[4] ?? true; }
    public function getPharFlags(): int { $this->__init(); return ($this->__e[2] ?? 0) & ~0xF1FF; }
    public function isCompressed(?int $compression = null): bool {
        $this->__init();
        $f = ($this->__e[2] ?? 0) & 0xF000;
        return match ($compression) {
            null, 9021976 => $f !== 0,
            Phar::GZ, Phar::BZ2 => ($f & $compression) !== 0,
            default => throw new BadMethodCallException('Unknown compression type specified'),
        };
    }
    public function hasMetadata(): bool { $this->__init(); return ($this->__e[3] ?? '') !== ''; }
    public function getMetadata(array $unserializeOptions = []): mixed { return $this->hasMetadata() ? unserialize($this->__e[3], $unserializeOptions) : null; }
    public function getRealPath(): string|false { return false; }
}
class PharData extends RecursiveDirectoryIterator implements Countable, ArrayAccess {
    private $__file; private $__ents = []; private $__comp = 0; private $__sig = null; private $__base = '';
    // The metadata of a zip archive, null for a tar.
    private $__zip = null;
    // The archives that are open, by file (php's phar_fname_map): their
    // objects refer to one state. The private key is every archive's.
    private static $__open = []; private static $__key = null;
    public function __construct(string $filename, int $flags = FilesystemIterator::SKIP_DOTS | FilesystemIterator::UNIX_PATHS, ?string $alias = null, int $format = 0) {
        $this->__flags = $flags; $this->__path = '';
        $r = __phardata_open($filename, self::$__open);
        if (is_string($r)) {
            throw new UnexpectedValueException($r);
        }
        $this->__file = $r['file'];
        self::__load($r, $format);
        $open = &self::$__open[$this->__file];
        $open['refs']++;
        $this->__ents = &$open['ents'];
        $this->__comp = &$open['comp'];
        $this->__sig = &$open['sig'];
        $this->__zip = &$open['zip'];
        $this->__dir = 'phar://' . $this->__file;
        if ($r['entry'] !== '') {
            if (!($this->__find($r['entry'])['dir'] ?? false)) {
                throw new UnexpectedValueException('RecursiveDirectoryIterator::__construct(): Failed to open directory: operation failed');
            }
            $this->__base = $r['entry'] . '/';
            $this->__dir .= '/' . $r['entry'];
        }
        $this->__listTop();
    }
    // The state of the archive $r (see __phardata_open), if it was not open.
    private static function __load(array $r, int $format = 0): void {
        $file = $r['file'];
        if (isset(self::$__open[$file])) { return; }
        $zip = $r['meta'] ?? null;
        if (!isset($r['entries'])) {
            // a new one: phar_open_or_create_filename goes by the extension
            $ext = strstr(ltrim(basename($file), '.'), '.');
            if ($format === Phar::ZIP || str_starts_with((string) strstr((string) $ext, 'z'), 'zip')) { $zip = ''; }
        }
        $ents = [];
        foreach ($r['entries'] ?? [] as $e) { $ents[$e['name']] = $e; }
        $alias = isset($r['entries']) ? ($r['alias'] ?? $ents['.phar/alias.txt']['content'] ?? $file) : null;
        if ($zip === null) {
            // phar_tar_process_metadata
            foreach ($ents as $name => $e) {
                if (str_starts_with((string) $name, '.phar/.metadata/') && str_ends_with($name, '/.metadata.bin')) {
                    $of = substr($name, 16, -14);
                    if (isset($ents[$of])) { $ents[$of]['meta'] = $e['content']; }
                }
            }
        }
        self::$__open[$file] = ['refs' => 0, 'ents' => $ents, 'comp' => $r['comp'] ?? 0, 'sig' => $r['signature'] ?? null, 'zip' => $zip, 'buf' => false, 'mod' => false, 'alias' => $alias, 'version' => isset($r['entries']) ? '' : '1.1.1'];
    }
    // Phar::TAR or Phar::ZIP for a data archive, null for any other file.
    public static function __format(string $file): ?int {
        if (!isset(self::$__open[$file])) {
            if (!(__phar_info($file)['data'] ?? false)) { return null; }
            $r = __phardata_open($file, self::$__open);
            if (is_string($r)) { return null; }
            self::__load($r);
        }
        return self::$__open[$file]['zip'] === null ? Phar::TAR : Phar::ZIP;
    }
    // The name $file has among the open archives.
    public static function __openFile(string $file): ?string {
        $real = $file[0] === '/' ? $file : getcwd() . '/' . $file;
        return isset(self::$__open[$real]) ? $real : null;
    }
    public static function __inUse(string $file): bool { return (self::$__open[$file]['refs'] ?? 0) > 0; }
    public static function __close(string $file): void { unset(self::$__open[$file]); }
    // Sets something of an entry, for $method of its PharFileInfo; what it
    // is then.
    public static function __change(string $method, string $file, string $name, array $set): array {
        $e = &self::$__open[$file]['ents'][$name];
        $e = $set + $e;
        if (isset($set['comp'])) { unset($e['raw'], $e['unread']); }
        self::__flushFile($file, $method);
        return [isset($e['raw']) ? strlen($e['raw']) : strlen($e['content']), $e['crc'] ?? null, $e['comp'] ?? 0, $e['meta'] ?? '', !isset($e['unread'])];
    }
    // phar_archive_delref: an archive without entries is forgotten, and so
    // is one that is compressed as a whole.
    public function __destruct() {
        $file = $this->__file;
        if ($file === null || !isset(self::$__open[$file])) { return; }
        $this->__file = null;
        $open = &self::$__open[$file];
        if (--$open['refs'] !== 0) { return; }
        if ($open['comp'] !== 0) { __phar_forget($file); }
        if (!$open['ents'] || $open['comp'] !== 0) { unset(self::$__open[$file]); }
    }
    // phar_is_magic_phar
    private static function __magic(string $name): bool { return preg_match('~^/?\.phar(?:[/\\\\]|\z)~', $name) === 1; }
    private function __listTop(): void {
        $top = [];
        $base = strlen($this->__base);
        foreach ($this->__ents as $name => $e) {
            $name = (string) $name;
            if (!str_starts_with($name, $this->__base) || self::__magic($name)) { continue; }
            $first = explode('/', substr($name, $base), 2)[0];
            if ($first !== '' && $first !== '.' && $first !== '..') { $top[$first] = true; }
        }
        $this->__entries = array_map('strval', array_keys($top));
        sort($this->__entries, SORT_STRING);
        $this->__pos = 0;
    }
    private function __flush(string $method, string $class = 'PharException'): void { self::__flushFile($this->__file, 'PharData::' . $method, $class); }
    private static function __flushFile(string $file, string $method, string $class = 'PharException'): void {
        $open = &self::$__open[$file];
        $open['mod'] = $open['buf'];
        // (written by stopBuffering())
        if ($open['buf']) { return; }
        // (nothing is written of a new archive without entries)
        if (!$open['ents'] && !file_exists($file)) { return; }
        if ($open['zip'] === null) {
            self::__tarMetadata($open['ents']);
        } else {
            foreach ($open['ents'] as &$e) {
                if ($e['comp'] ?? 0) { $e['raw'] ??= __phar_pack($e['content'], $e['comp']); }
            }
            unset($e);
        }
        $r = __phardata_save($file, array_values($open['ents']), $open['comp'], $open['sig'][0] ?? 0, $method, self::$__key, $open['zip']);
        if (is_string($r)) { throw new $class($r); }
        $open['sig'] = $r;
    }
    // phar_tar_setupmetadata: an entry's metadata is an entry of its own.
    private static function __tarMetadata(array &$ents): void {
        foreach ($ents as $name => $e) {
            $name = (string) $name;
            // (phar_tar_setmetadata gives it the archive's metadata as its own)
            if ($name === '.phar/.metadata.bin') { $ents[$name]['meta'] = $e['content']; }
            if (str_starts_with($name, '.phar/.metadata/') && str_ends_with($name, '/.metadata.bin')) {
                if (($ents[substr($name, 16, -14)]['meta'] ?? '') === '') { unset($ents[$name]); }
            }
        }
        foreach ($ents as $name => $e) {
            if (($e['meta'] ?? '') === '' || str_starts_with((string) $name, '.phar/.metadata')) { continue; }
            $at = '.phar/.metadata/' . $name . '/.metadata.bin';
            if (($ents[$at]['content'] ?? null) !== $e['meta']) { $ents[$at] = ['name' => $at, 'dir' => false, 'content' => $e['meta'], 'mtime' => 0, 'mode' => 0, 'meta' => $e['meta']]; }
        }
    }
    // The entry of that very name, or the directory other entries are in.
    private function __find(string $name): ?array {
        if (isset($this->__ents[$name])) { return $this->__ents[$name]; }
        $pfx = $name . '/';
        foreach ($this->__ents as $n => $e) {
            if ($name !== '' && str_starts_with((string) $n, $pfx)) { return ['name' => $name, 'dir' => true, 'content' => '', 'mtime' => 0, 'mode' => 0777, 'temp' => true]; }
        }
        return null;
    }
    // phar_get_link_source
    private function __target(array $e): ?array {
        for ($i = 0; isset($e['link']); $i++) {
            $link = $e['link'];
            $dir = strrpos((string) $e['name'], '/');
            $at = match (true) {
                str_starts_with($link, '/') => substr($link, 1),
                $dir !== false => substr($e['name'], 0, $dir) . '/' . $link,
                default => $link,
            };
            $e = $this->__ents[$link] ?? $this->__ents[$at] ?? null;
            if ($e === null || $i > count($this->__ents)) { return null; }
        }
        return $e;
    }
    private function __info(string $name): PharFileInfo {
        $e = $this->__find($name);
        if (isset($e['link'])) { $e['target'] = $this->__target($e)['content'] ?? null; }
        return PharFileInfo::__make('phar://' . $this->__file . '/' . $e['name'], $this->__file, $e, true);
    }
    // PharFileInfo::__construct for what $local names, which exists.
    private function __infoOf(string $local): PharFileInfo {
        $entry = __phar_fix_path('/' . $local);
        $p = __phar_path($entry);
        $why = is_string($p) ? ', phar error: invalid path "' . $entry . '" contains ' . $p : '';
        $e = $why === '' ? $this->__find($p[0]) : null;
        if ($e === null) {
            throw new RuntimeException('Cannot access phar file entry \'' . $entry . '\' in archive \'' . $this->__file . '\'' . $why);
        }
        if (isset($e['link'])) { $e['target'] = $this->__target($e)['content'] ?? null; }
        return PharFileInfo::__make('phar://' . $this->__file . '/' . rtrim($local, '/'), $this->__file, $e, __phar_fix_path('/' . rtrim($local, '/')) === '/' . $e['name']);
    }
    // php parses $mode and ignores it.
    public function count(int $mode = COUNT_NORMAL): int { return count($this->__ents); }
    public function offsetExists($localName): bool {
        __spl_path_arg('PharData::offsetExists', 'localName', (string) $localName);
        return !self::__magic((string) $localName) && $this->__find((string) $localName) !== null;
    }
    public function offsetGet($localName): PharFileInfo {
        $localName = (string) $localName;
        __spl_path_arg('PharData::offsetGet', 'localName', $localName);
        $p = __phar_path($localName);
        if (is_string($p)) {
            throw new BadMethodCallException('Entry ' . $localName . ' does not exist, phar error: invalid path "' . $localName . '" contains ' . $p);
        }
        $name = str_ends_with($localName, '/') ? substr($p[0], 0, -1) : $p[0];
        if ($this->__find($name) === null) {
            throw new BadMethodCallException('Entry ' . $localName . ' does not exist');
        }
        if ($localName === '.phar/alias.txt') {
            throw new BadMethodCallException('Cannot get alias ".phar/alias.txt" directly in phar "' . $this->__file . '", use getAlias');
        }
        if (self::__magic($localName)) {
            throw new BadMethodCallException('Cannot directly get any files or directories in magic ".phar" directory');
        }
        return $this->__infoOf($localName);
    }
    public function offsetSet($localName, $value): void {
        $localName = (string) $localName;
        __spl_path_arg('PharData::offsetSet', 'localName', $localName);
        if (is_array($value) || (is_object($value) && !$value instanceof Stringable)) {
            throw new TypeError('PharData::offsetSet(): Argument #2 ($value) must be of type string, ' . get_debug_type($value) . ' given');
        }
        if ($localName === '.phar/stub.php') {
            throw new BadMethodCallException('Cannot set stub ".phar/stub.php" directly in phar "' . $this->__file . '", use setStub');
        }
        if ($localName === '.phar/alias.txt') {
            throw new BadMethodCallException('Cannot set alias ".phar/alias.txt" directly in phar "' . $this->__file . '", use setAlias');
        }
        if (self::__magic($localName)) {
            throw new BadMethodCallException('Cannot set any files or directories in magic ".phar" directory');
        }
        $mode = 0666 & ~umask();
        if (is_resource($value)) {
            $mode = self::__modeOf($value, $mode);
            $value = stream_get_contents($value);
        }
        $this->__add($localName, (string) $value, $mode);
        $this->__flush('offsetSet');
    }
    public function offsetUnset($localName): void {
        __spl_path_arg('PharData::offsetUnset', 'localName', (string) $localName);
        if (isset($this->__ents[$localName])) {
            unset($this->__ents[$localName]);
            $this->__flush('offsetUnset');
        }
    }
    public function delete(string $localName): true {
        __spl_path_arg('PharData::delete', 'localName', $localName);
        if (!isset($this->__ents[$localName])) { throw new BadMethodCallException('Entry ' . $localName . ' does not exist and cannot be deleted'); }
        unset($this->__ents[$localName]);
        $this->__flush('delete');
        return true;
    }
    // phar_get_or_create_entry_data: the name of the entry $local asks for;
    // $refused begins what is thrown for a name no entry can have.
    private function __entryName(string $local, string $refused, bool $dir): string {
        $error = function (string $why) use ($refused) { throw new BadMethodCallException($refused . ': phar error: ' . $why); };
        if ($local === '') { $error('file "" in phar "' . $this->__file . '" must not be empty'); }
        $p = __phar_path($local);
        if (is_string($p)) { $error('invalid path "' . explode("\0", $local, 2)[0] . '" contains ' . $p); }
        $name = str_ends_with($local, '/') ? substr($p[0], 0, -1) : $p[0];
        if (isset($this->__ents[$name]) && $this->__ents[$name]['dir'] !== $dir) {
            $error('unable to add new entry "' . $name . '" to phar "' . $this->__file . '"');
        }
        return $name;
    }
    private static function __modeOf($stream, int $default): int {
        $stat = @fstat($stream);
        return $stat ? $stat['mode'] & 0777 : $default;
    }
    private function __add(string $local, string $content, int $mode, string $refused = ' does not exist and cannot be created'): void {
        if (self::__magic($local)) { throw new BadMethodCallException('Cannot create any files in magic ".phar" directory'); }
        $name = $this->__entryName($local, 'Entry ' . explode("\0", $local, 2)[0] . $refused, false);
        $this->__ents[$name] = ['name' => $name, 'dir' => false, 'content' => $content, 'mtime' => $this->__ents[$name]['mtime'] ?? time(), 'mode' => $mode];
    }
    public function addFromString(string $localName, string $contents): void {
        __spl_path_arg('PharData::addFromString', 'localName', $localName);
        $this->__add($localName, $contents, 0666 & ~umask());
        $this->__flush('addFromString');
    }
    public function addFile(string $filename, ?string $localName = null): void {
        __spl_path_arg('PharData::addFile', 'filename', $filename);
        if (!str_contains($filename, '://') && !__phar_basedir('PharData::addFile', $filename)) {
            throw new RuntimeException('phar error: unable to open file "' . $filename . '" to add to phar archive, open_basedir restrictions prevent this');
        }
        // (php says nothing when it does not open)
        $f = preg_match('~^data:|://~i', $filename) || is_readable($filename) ? @fopen($filename, 'rb') : false;
        if ($f === false) { throw new RuntimeException('phar error: unable to open file "' . $filename . '" to add to phar archive'); }
        $this->__add($localName ?? $filename, (string) stream_get_contents($f), self::__modeOf($f, 0666 & ~umask()));
        fclose($f);
        $this->__flush('addFile');
    }
    public function addEmptyDir(string $directory): void {
        __spl_path_arg('PharData::addEmptyDir', 'directory', $directory);
        if (self::__magic($directory)) { throw new BadMethodCallException('Cannot create a directory in magic ".phar" directory'); }
        $d = $this->__entryName($directory, 'Directory ' . $directory . ' does not exist and cannot be created', true);
        if ($this->__find($d) === null) {
            $this->__ents[$d] = ['name' => $d, 'dir' => true, 'content' => '', 'mtime' => time(), 'mode' => 0777];
        }
        $this->__flush('addEmptyDir');
    }
    public function buildFromIterator(Traversable $iterator, ?string $baseDirectory = null): array {
        return $this->__build('buildFromIterator', $iterator, (string) $baseDirectory);
    }
    // phar_build, for every value of the iterator
    private function __build(string $method, Traversable $iterator, string $baseDirectory): array {
        $map = [];
        $based = $baseDirectory !== '';
        // (expand_filepath)
        if ($based) { $baseDirectory = realpath($baseDirectory) ?: $baseDirectory; }
        foreach ($iterator as $key => $value) {
            if ($value instanceof SplFileInfo) {
                if (!$based) {
                    throw new BadMethodCallException('Iterator ' . get_class($iterator) . ' returns an SplFileInfo object, so base directory must be specified');
                }
                if ($value->isDir()) { continue; }
                $fname = $value->getPathname();
                $fname = realpath($fname) ?: $fname;
            } elseif (is_string($value)) {
                $fname = $value;
            } elseif (is_resource($value)) {
                if (!is_string($key)) {
                    throw new UnexpectedValueException('Iterator ' . get_class($iterator) . ' returned an invalid key (must return a string)');
                }
                if (self::__magic($key)) { continue; }
                $this->__add($key, (string) stream_get_contents($value), self::__modeOf($value, 0666 & ~umask()), ' cannot be created');
                $map[$key] = '[stream]';
                continue;
            } else {
                throw new UnexpectedValueException('Iterator ' . get_class($iterator) . ' returned an invalid value (must return a string, a stream, or an SplFileInfo object)');
            }
            if (!$based && !is_string($key)) {
                throw new UnexpectedValueException('Iterator ' . get_class($iterator) . ' returned an invalid key (must return a string)');
            }
            if ($based) {
                $end = rtrim($baseDirectory, '/') === '' ? strlen($baseDirectory) - 1 : strlen($baseDirectory);
                if (!str_starts_with($fname, $baseDirectory) || !in_array($fname[$end] ?? '', ['', '/'], true)) {
                    throw new UnexpectedValueException('Iterator ' . get_class($iterator) . ' returned a path "' . $fname . '" that is not in the base directory "' . $baseDirectory . '"');
                }
                $local = substr($fname, strlen($baseDirectory));
                if ($local === '') { continue; }
                if ($local[0] === '/' || $local[0] === '\\') { $local = substr($local, 1); }
            } else {
                $local = $key;
            }
            if (!__phar_basedir('PharData::' . $method, $fname)) {
                throw new UnexpectedValueException('Iterator ' . get_class($iterator) . ' returned a path "' . $fname . '" that open_basedir prevents opening');
            }
            $c = preg_match('~^data:|://~i', $fname) || is_readable($fname) ? @file_get_contents($fname) : false;
            if ($c === false) { throw new UnexpectedValueException('Iterator ' . get_class($iterator) . ' returned a file that could not be opened "' . $fname . '"'); }
            if (self::__magic($local)) { continue; }
            $this->__add($local, $c, @fileperms($fname) & 0777, ' cannot be created');
            $map[$local] = realpath($fname) ?: $fname;
        }
        if ($map) { $this->__flush($method); }
        return $map;
    }
    public function buildFromDirectory(string $directory, string $pattern = ''): array {
        $it = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($directory, FilesystemIterator::SKIP_DOTS | FilesystemIterator::UNIX_PATHS));
        if ($pattern !== '') { $it = new RegexIterator($it, $pattern); }
        return $this->__build('buildFromDirectory', $it, $directory);
    }
    // phar_rename_archive and phar_convert_to_other: a data archive with the
    // entries $ents, in $format, next to $file.
    private static function __convert(string $file, array $ents, string $meta, bool $fromZip, int $format, int $comp, ?string $ext): PharData {
        foreach ($ents as $name => &$e) {
            $why = $e['err'] ?? null;
            if ($fromZip && $e['dir']) {
                // (php takes a directory for a file here, and its name for
                // another one)
                $why = 'phar error: internal corruption of zip-based phar "' . $file . '" (local header of file "' . $name . '" does not match central directory)';
            }
            if ($why !== null) { throw new UnexpectedValueException('Cannot convert phar archive "' . $file . '", unable to open entry "' . $name . '" contents: ' . $why); }
            unset($e['raw'], $e['type']);
            if ($format === Phar::TAR) { unset($e['comp']); }
        }
        unset($e);
        if ($ext === null) {
            $ext = $format === Phar::ZIP ? 'zip' : match ($comp) { Phar::GZ => 'tar.gz', Phar::BZ2 => 'tar.bz2', default => 'tar' };
        } elseif (is_string(__phar_path($ext))) {
            throw new BadMethodCallException('data phar converted from "' . $file . '" has invalid extension ' . $ext);
        }
        $slash = strrpos($file, '/') + 1;
        $base = substr($file, $slash);
        $cut = strrpos($base, '.');
        foreach (['.phar.tar.bz2', '.phar.tar.gz', '.phar.php', '.phar.bz2', '.phar.zip', '.phar.tar', '.phar.gz', '.tar.bz2', '.tar.gz', '.phar', '.tar', '.zip'] as $known) {
            if (strlen($base) > strlen($known) && str_ends_with($base, $known)) { $cut = strlen($base) - strlen($known); break; }
        }
        if ($cut !== false) { $base = substr($base, 0, $cut); }
        if (str_starts_with($ext, '.')) { $ext = substr($ext, 1); }
        $new = substr($file, 0, $slash) . $base . '.' . $ext;
        if ((isset(self::$__open[$new]) && $ents) || (!isset(self::$__open[$new]) && __phar_info($new) !== null)) {
            throw new BadMethodCallException('Unable to add newly converted phar "' . $new . '" to the list of phars, a phar with that name already exists');
        }
        if (file_exists($new)) { throw new BadMethodCallException('phar "' . $new . '" exists and must be unlinked prior to conversion'); }
        if (!__phar_valid_filename($new, false, 'PharData')) { throw new BadMethodCallException('data phar "' . $new . '" has invalid extension ' . $ext); }
        if ($format === Phar::TAR && $meta !== '') {
            $ents['.phar/.metadata.bin'] = ['name' => '.phar/.metadata.bin', 'dir' => false, 'content' => $meta, 'mtime' => 0, 'mode' => 0];
        }
        $state = ['ents' => $ents, 'comp' => $comp, 'sig' => null, 'zip' => $format === Phar::ZIP ? $meta : null, 'buf' => false, 'mod' => false, 'alias' => null, 'version' => ''];
        if (isset(self::$__open[$new])) {
            // (its objects refer to these)
            foreach ($state as $k => $v) { self::$__open[$new][$k] = $v; }
        } else {
            self::$__open[$new] = $state + ['refs' => 0];
        }
        try {
            self::__flushFile($new, 'PharData::compress', 'BadMethodCallException');
        } catch (BadMethodCallException $e) {
            unset(self::$__open[$new]);
            throw $e;
        }
        return new PharData($new);
    }
    private function __meta(): string { return $this->__zip ?? $this->__ents['.phar/.metadata.bin']['content'] ?? ''; }
    public function compress(int $compression, ?string $extension = null): ?PharData {
        if ($this->__zip !== null) { throw new UnexpectedValueException('Cannot compress zip-based archives with whole-archive compression'); }
        if (!in_array($compression, [0, Phar::GZ, Phar::BZ2], true)) { throw new BadMethodCallException('Unknown compression specified, please pass one of Phar::GZ or Phar::BZ2'); }
        return self::__convert($this->__file, $this->__ents, $this->__meta(), false, Phar::TAR, $compression, $extension);
    }
    public function decompress(?string $extension = null): ?PharData {
        if ($this->__zip !== null) { throw new UnexpectedValueException('Cannot decompress zip-based archives with whole-archive compression'); }
        return self::__convert($this->__file, $this->__ents, $this->__meta(), false, Phar::TAR, 0, $extension);
    }
    public function convertToData(?int $format = null, ?int $compression = null, ?string $extension = null): ?PharData {
        return self::__toData($this->__file, $this->__ents, $this->__meta(), $this->__zip === null ? Phar::TAR : Phar::ZIP, $this->__comp, $format, $compression, $extension);
    }
    public static function __toData(string $file, array $ents, string $meta, int $from, int $comp, ?int $format, ?int $compression, ?string $ext): PharData {
        if ($format === null || $format === 9021976) { $format = $from; }
        if ($format === Phar::PHAR) { throw new UnexpectedValueException('Cannot write out data phar archive, use Phar::TAR or Phar::ZIP'); }
        if ($format !== Phar::TAR && $format !== Phar::ZIP) { throw new BadMethodCallException('Unknown file format specified, please pass one of Phar::TAR or Phar::ZIP'); }
        if ($compression !== null && $compression !== 9021976) {
            $name = match ($compression) {
                0 => '', Phar::GZ => 'gzip', Phar::BZ2 => 'bz2',
                default => throw new BadMethodCallException('Unknown compression specified, please pass one of Phar::GZ or Phar::BZ2'),
            };
            if ($name !== '' && $format === Phar::ZIP) {
                throw new BadMethodCallException('Cannot compress entire archive with ' . $name . ', zip archives do not support whole-archive compression');
            }
            $comp = $compression;
        }
        $named = [];
        foreach ($ents as $e) { $named[$e['name']] = $e; }
        return self::__convert($file, $named, $meta, $from === Phar::ZIP, $format, $comp, $ext);
    }
    public function convertToExecutable(?int $format = null, ?int $compression = null, ?string $extension = null): ?Phar {
        throw new UnexpectedValueException(Phar::canWrite() ? 'phar error: writing "' . $this->__file . '" as an executable archive is not supported' : 'Cannot write out executable phar archive, phar is read-only');
    }
    private function __compressAll(int $comp, string $method): void {
        foreach ($this->__ents as $name => $e) {
            if ($e['dir'] || ($e['comp'] ?? 0) === $comp) { continue; }
            if (isset($e['err']) && ($e['comp'] ?? 0)) { throw new BadMethodCallException($e['err']); }
            unset($this->__ents[$name]['raw'], $this->__ents[$name]['unread']);
            $this->__ents[$name]['comp'] = $comp;
        }
        $this->__flush($method, 'BadMethodCallException');
    }
    public function compressFiles(int $compression): void {
        if ($compression !== Phar::GZ && $compression !== Phar::BZ2) { throw new BadMethodCallException('Unknown compression specified, please pass one of Phar::GZ or Phar::BZ2'); }
        if ($this->__zip === null) { throw new BadMethodCallException('Cannot compress with Gzip compression, tar archives cannot compress individual files, use compress() to compress the whole archive'); }
        $this->__compressAll($compression, 'compressFiles');
    }
    public function decompressFiles(): true {
        if ($this->__zip !== null) { $this->__compressAll(0, 'decompressFiles'); }
        return true;
    }
    public function copy(string $from, string $to): true {
        __spl_path_arg('PharData::copy', 'from', $from);
        __spl_path_arg('PharData::copy', 'to', $to, 2);
        $refuse = fn(string $why) => throw new UnexpectedValueException('file "' . $from . '" cannot be copied to file "' . $to . '", ' . $why . ' ' . $this->__file);
        if (self::__magic($from)) { $refuse('cannot copy Phar meta-file in'); }
        if (self::__magic($to)) { $refuse('cannot copy to Phar meta-file in'); }
        if (!isset($this->__ents[$from])) { $refuse('file does not exist in'); }
        if (isset($this->__ents[$to])) { $refuse('file must not already exist in phar'); }
        $p = __phar_path($to);
        if (is_string($p)) {
            throw new UnexpectedValueException('file "' . $to . '" contains invalid characters ' . $p . ', cannot be copied from "' . $from . '" in phar ' . $this->__file);
        }
        $this->__ents[$to] = ['name' => $to] + $this->__ents[$from];
        $this->__flush('copy');
        return true;
    }
    private function __plain(string $what): never {
        throw new UnexpectedValueException('A Phar ' . $what . ' cannot be set in a plain ' . ($this->__zip === null ? 'tar' : 'zip') . ' archive');
    }
    public function setAlias(string $alias): bool { $this->__plain('alias'); }
    public function setStub($stub, int $length = -1): true { $this->__plain('stub'); }
    public function setDefaultStub(?string $index = null, ?string $webIndex = null): bool { $this->__plain('stub'); }
    public function extractTo(string $directory, array|string|null $files = null, bool $overwrite = false): bool {
        __spl_path_arg('PharData::extractTo', 'directory', $directory);
        return self::__extractAll('PharData::extractTo', $this->__file, $this->__ents, $directory, $files, $overwrite);
    }
    public static function __extractAll(string $method, string $file, array $ents, string $directory, array|string|null $files, bool $overwrite): bool {
        if (!is_file($file)) { throw new InvalidArgumentException('Invalid argument, ' . $file . ' cannot be found'); }
        if ($directory === '') { throw new InvalidArgumentException('Invalid argument, extraction path must be non-zero length'); }
        $made = self::__mkdir($method, $directory, 0777);
        if ($made === null) {
            throw new RuntimeException('Unable to use path "' . $directory . '" for extraction, it is a file, must be a directory');
        }
        if (!$made) { throw new RuntimeException('Unable to create path "' . $directory . '" for extraction'); }
        if ($files === []) { return false; }
        foreach (is_array($files) ? $files : [$files] as $search) {
            if ($search === null) {
                $found = array_keys($ents);
            } elseif (!is_string($search)) {
                throw new InvalidArgumentException('Invalid argument, array of filenames to extract contains non-string value');
            } else {
                $found = isset($ents[$search]) ? [$search] : [];
                if (str_ends_with($search, '/')) {
                    $found = array_filter(array_keys($ents), fn($n) => str_starts_with((string) $n, $search));
                }
                if (!$found) {
                    throw new PharException('phar error: attempted to extract non-existent file or directory "' . $search . '" from phar "' . $file . '"');
                }
            }
            foreach ($found as $name) {
                $why = self::__extract($method, $ents[$name], $directory, $overwrite);
                if ($why !== null) { throw new PharException('Extraction from phar "' . $file . '" failed: ' . $why); }
            }
        }
        return true;
    }
    // Makes $dir unless it is there; null if it is a file.
    private static function __mkdir(string $method, string $dir, int $mode): ?bool {
        if (!str_contains($dir, '://')) { return __phardata_mkdir($dir, $mode, $method); }
        return file_exists($dir) ? (is_dir($dir) ?: null) : @mkdir($dir, $mode, true);
    }
    // phar_extract_file: what is wrong, if something is.
    private static function __extract(string $method, array $e, string $directory, bool $overwrite): ?string {
        $name = (string) $e['name'];
        if (self::__magic($name)) { return null; }
        $parts = [];
        foreach (explode('/', $name) as $p) {
            if ($p === '' || $p === '.') { continue; }
            if ($p === '..') { array_pop($parts); continue; }
            $parts[] = $p;
        }
        if (!$parts) { return 'Cannot extract "' . $name . '", internal error'; }
        $full = $directory . '/' . implode('/', $parts);
        $url = str_contains($directory, '://');
        if (!$url && !__phar_basedir($method, $full)) {
            return 'Cannot extract "' . $name . '" to "' . $full . '", open_basedir restrictions in effect';
        }
        if (!$overwrite && file_exists($full)) {
            return 'Cannot extract "' . $name . '" to "' . $full . '", path already exists';
        }
        // The entry's *parent* directory is made (with the entry's mode for a
        // directory entry), never the entry itself.
        $parent = substr($full, 0, strrpos($full, '/'));
        if (self::__mkdir($method, $parent, $e['dir'] ? $e['mode'] : 0777) === false) {
            return 'Cannot extract "' . $name . '", could not create directory "' . $parent . '"';
        }
        if ($e['dir']) { return null; }
        $why = $url
            ? (file_put_contents($full, $e['content']) === false ? false : (@chmod($full, $e['mode']) ?: null))
            : __phardata_extract($full, $e['content'], $e['mode'], $method);
        if (isset($e['err']) && ($e['comp'] ?? 0)) { return 'Cannot extract "' . $name . '" to "' . $full . '", unable to open internal file pointer: ' . $e['err']; }
        if ($why === false) { return 'Cannot extract "' . $name . '", could not open for writing "' . $full . '"'; }
        if ($why === null) { return 'Cannot extract "' . $name . '" to "' . $full . '", setting file permissions failed'; }
        return null;
    }
    public function isFileFormat(int $format): bool {
        if ($format < Phar::PHAR || $format > Phar::ZIP) { throw new PharException('Unknown file format specified'); }
        return $format === ($this->__zip === null ? Phar::TAR : Phar::ZIP);
    }
    public function getPath(): string { return $this->__file; }
    public function getPathname(): string { $f = $this->getFilename(); return $f === '' ? '' : $this->__dir . '/' . $f; }
    public function isCompressed(): int|false { return $this->__comp === 0 ? false : $this->__comp; }
    public function isWritable(): bool { return true; }
    public function isDir(): bool { $e = $this->__find($this->__base . $this->getFilename()); return $e !== null && $e['dir']; }
    public function isFile(): bool { $e = $this->__find($this->__base . $this->getFilename()); return $e !== null && !$e['dir']; }
    public function hasChildren(bool $allowLinks = false): bool { return $this->isDir(); }
    public function current(): mixed {
        if ($this->__flags & self::CURRENT_AS_PATHNAME) { return $this->getPathname(); }
        if ($this->__flags & self::CURRENT_AS_SELF) { return $this; }
        return $this->__info($this->__base . $this->getFilename());
    }
    public function valid(): bool { return $this->__pos < count($this->__entries); }
    public function getMetadata(array $unserializeOptions = []): mixed { return $this->hasMetadata() ? unserialize($this->__meta(), $unserializeOptions) : null; }
    public function hasMetadata(): bool { return $this->__meta() !== ''; }
    public function setMetadata(mixed $metadata): void {
        $meta = serialize($metadata);
        if ($this->__zip !== null) {
            $this->__zip = $meta;
        } else {
            $this->__ents['.phar/.metadata.bin'] = ['name' => '.phar/.metadata.bin', 'dir' => false, 'content' => $meta, 'mtime' => 0, 'mode' => 0];
        }
        $this->__flush('setMetadata');
    }
    public function delMetadata(): true {
        if ($this->hasMetadata()) {
            if ($this->__zip !== null) { $this->__zip = ''; } else { $this->__ents['.phar/.metadata.bin']['content'] = ''; }
            $this->__flush('delMetadata');
        }
        return true;
    }
    public function setSignatureAlgorithm(int $algo, ?string $privateKey = null): void {
        if (!in_array($algo, [Phar::MD5, Phar::SHA1, Phar::SHA256, Phar::SHA512, Phar::OPENSSL, 17, 18], true)) {
            throw new UnexpectedValueException('Unknown signature algorithm specified');
        }
        $this->__sig = [$algo, $this->__sig[1] ?? false];
        self::$__key = $privateKey;
        $this->__flush('setSignatureAlgorithm');
    }
    public function getSignature(): array|false { return $this->__sig[1] ?? false; }
    public function getStub(): string { return $this->__ents['.phar/stub.php']['content'] ?? ''; }
    // (php sets a version only for a new archive)
    public function getVersion(): string { return self::$__open[$this->__file]['version']; }
    public function getAlias(): ?string { return self::$__open[$this->__file]['alias']; }
    public function startBuffering(): void { self::$__open[$this->__file]['buf'] = true; }
    public function stopBuffering(): void { self::$__open[$this->__file]['buf'] = false; $this->__flush('stopBuffering'); }
    public function isBuffering(): bool { return self::$__open[$this->__file]['buf']; }
    public function getModified(): bool { return self::$__open[$this->__file]['mod']; }
    final public static function apiVersion(): string { return '1.1.1'; }
    final public static function getSupportedCompression(): array { return Phar::getSupportedCompression(); }
    final public static function getSupportedSignatures(): array { return Phar::getSupportedSignatures(); }
    final public static function createDefaultStub(?string $index = null, ?string $webIndex = null): string { return Phar::createDefaultStub($index, $webIndex); }
    final public static function unlinkArchive(string $filename): true { return Phar::unlinkArchive($filename); }
    final public static function interceptFileFuncs(): void {}
    final public static function mapPhar(?string $alias = null, int $offset = 0): bool { return Phar::mapPhar($alias, $offset); }
    final public static function loadPhar(string $filename, ?string $alias = null): bool { return Phar::loadPhar($filename, $alias); }
    final public static function running(bool $returnPhar = true): string { return Phar::running($returnPhar); }
    final public static function canCompress(int $compression = 0): bool { return Phar::canCompress($compression); }
    final public static function canWrite(): bool { return true; }
    final public static function isValidPharFilename(string $filename, bool $executable = true): bool { return __phar_valid_filename($filename, $executable, 'PharData'); }
}
