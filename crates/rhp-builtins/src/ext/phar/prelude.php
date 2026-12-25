
class PharException extends Exception {}
class Phar extends RecursiveDirectoryIterator implements Countable, ArrayAccess {
    private $__file = null;
    const NONE = 0;
    const COMPRESSED = 61440;
    const GZ = 4096;
    const BZ2 = 8192;
    const SAME = 0;
    const PHAR = 1;
    const TAR = 2;
    const ZIP = 3;
    const MD5 = 1;
    const SHA1 = 2;
    const SHA256 = 3;
    const SHA512 = 4;
    const OPENSSL = 16;
    public function __construct(string $filename, int $flags = FilesystemIterator::SKIP_DOTS | FilesystemIterator::UNIX_PATHS, ?string $alias = null) {
        if ($this->__file !== null) { __spl_path_arg('Phar::__construct', 'filename', $filename); throw new BadMethodCallException('Cannot call constructor twice'); }
        [$this->__file, $entry] = __phar_open($filename, $alias);
        parent::__construct('phar://' . $this->__file . $entry, $flags);
        $this->__infoClass = 'PharFileInfo';
    }
    private function __arc(): array {
        if ($this->__file === null) { throw new BadMethodCallException('Cannot call method on an uninitialized Phar object'); }
        return __phar_info($this->__file);
    }
    private function __readonly(): never {
        throw new UnexpectedValueException(self::canWrite() ? 'phar error: writing "' . $this->__file . '" is not supported' : 'Write operations disabled by the php.ini setting phar.readonly');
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
    public function isBuffering(): bool { $this->__arc(); return false; }
    public function isWritable(): bool { $this->__arc(); return self::canWrite() && (fileperms($this->__file) & 0222) !== 0; }
    public function isFileFormat(int $format): bool {
        $this->__arc();
        if ($format < self::PHAR || $format > self::ZIP) { throw new PharException('Unknown file format specified'); }
        return $format === self::PHAR;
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
    final public static function createDefaultStub($index = null, $webindex = null) { return ""; }
}
class PharFileInfo extends SplFileInfo {
    private $__c = null; private $__d = false; private $__m = 0; private $__mode = 0666; private $__arc = null; private $__name = ''; private $__e = null; private $__target = null;
    public function __construct(string $filename) {
        if ($this->__arc !== null) { throw new BadMethodCallException('Cannot call constructor twice'); }
        [$this->__arc, $this->__name, $this->__e] = __phar_entry($filename);
        $this->__d = $this->__e === null;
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
        return $this->__target ?? $this->__c ?? file_get_contents('phar://' . $this->__arc . '/' . $this->__name);
    }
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
        if (isset($r['open'])) {
            // (read before)
        } elseif (isset($r['entries'])) {
            $this->__comp = $r['comp'];
            $this->__sig = $r['signature'];
            foreach ($r['entries'] as $e) { $this->__ents[$e['name']] = $e; }
        } elseif (str_ends_with(strtolower($this->__file), '.zip') || $format === Phar::ZIP) {
            throw new UnexpectedValueException('zip-based phar "' . $this->__file . '" is not supported');
        }
        self::$__open[$this->__file] ??= ['refs' => 0, 'ents' => $this->__ents, 'comp' => $this->__comp, 'sig' => $this->__sig];
        $open = &self::$__open[$this->__file];
        $open['refs']++;
        $this->__ents = &$open['ents'];
        $this->__comp = &$open['comp'];
        $this->__sig = &$open['sig'];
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
    // phar_archive_delref: an archive without entries is forgotten.
    public function __destruct() {
        $file = $this->__file;
        if ($file === null || !isset(self::$__open[$file])) { return; }
        $this->__file = null;
        if (--self::$__open[$file]['refs'] === 0 && !self::$__open[$file]['ents']) { unset(self::$__open[$file]); }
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
    private function __flush(string $method): void {
        // (nothing is written of a new archive without entries)
        if (!$this->__ents && !file_exists($this->__file)) { return; }
        $r = __phardata_save($this->__file, array_values($this->__ents), $this->__comp, $this->__sig[0] ?? 0, 'PharData::' . $method, self::$__key);
        if (is_string($r)) { throw new PharException($r); }
        $this->__sig = $r;
    }
    // The entry of that very name, or the directory other entries are in.
    private function __find(string $name): ?array {
        if (isset($this->__ents[$name])) { return $this->__ents[$name]; }
        $pfx = $name . '/';
        foreach ($this->__ents as $n => $e) {
            if ($name !== '' && str_starts_with((string) $n, $pfx)) { return ['name' => $name, 'dir' => true, 'content' => '', 'mtime' => 0, 'mode' => 0777]; }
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
        $f = @fopen($filename, 'rb');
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
        $map = [];
        foreach ($iterator as $key => $value) {
            $based = $baseDirectory !== null && $baseDirectory !== '';
            if ($value instanceof SplFileInfo) {
                if (!$based) {
                    throw new BadMethodCallException('Iterator ' . get_class($iterator) . ' returns an SplFileInfo object, so base directory must be specified');
                }
                if ($value->isDir()) { continue; }
                $fname = $value->getPathname();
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
                if (!str_starts_with($fname, $baseDirectory)) {
                    throw new UnexpectedValueException('Iterator ' . get_class($iterator) . ' returned a path "' . $fname . '" that is not in the base directory "' . $baseDirectory . '"');
                }
                $local = ltrim(substr($fname, strlen($baseDirectory)), '/\\');
            } else {
                $local = $key;
            }
            if (!__phar_basedir('PharData::buildFromIterator', $fname)) {
                throw new UnexpectedValueException('Iterator ' . get_class($iterator) . ' returned a path "' . $fname . '" that open_basedir prevents opening');
            }
            $c = @file_get_contents($fname);
            if ($c === false) { throw new UnexpectedValueException('Iterator ' . get_class($iterator) . ' returned a file that could not be opened "' . $fname . '"'); }
            if (self::__magic($local)) { continue; }
            $this->__add($local, $c, @fileperms($fname) & 0777, ' cannot be created');
            $map[$local] = realpath($fname) ?: $fname;
        }
        if ($map) { $this->__flush('buildFromIterator'); }
        return $map;
    }
    public function buildFromDirectory(string $directory, string $pattern = ''): array {
        $it = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($directory, FilesystemIterator::SKIP_DOTS));
        $files = [];
        foreach ($it as $f) {
            if ($pattern !== '' && !preg_match($pattern, $f->getPathname())) { continue; }
            $files[$f->getPathname()] = $f;
        }
        ksort($files);
        return $this->buildFromIterator(new ArrayIterator($files), $directory);
    }
    public function compress(int $compression, ?string $extension = null): ?PharData {
        $base = basename($this->__file);
        foreach (['.phar.tar.gz', '.phar.tar.bz2', '.phar.tar', '.phar.zip', '.phar.gz', '.phar.bz2', '.tar.gz', '.tar.bz2', '.tgz', '.tbz', '.tar', '.zip', '.phar'] as $ext) {
            if (strlen($base) > strlen($ext) && str_ends_with($base, $ext)) { $base = substr($base, 0, -strlen($ext)); break; }
        }
        $ext = $extension ?? ($compression === Phar::GZ ? 'tar.gz' : ($compression === Phar::BZ2 ? 'tar.bz2' : 'tar'));
        $new = dirname($this->__file) . '/' . $base . '.' . ltrim($ext, '.');
        if (file_exists($new)) {
            throw new BadMethodCallException('Unable to add newly converted phar "' . $new . '" to the list of phars, a phar with that name already exists');
        }
        $r = __phardata_save($new, array_values($this->__ents), $compression, 0, 'PharData::compress', null);
        if (is_string($r)) { throw new BadMethodCallException($r); }
        return new PharData($new);
    }
    public function decompress(?string $extension = null): ?PharData { return $this->compress(Phar::NONE, $extension); }
    public function extractTo(string $directory, array|string|null $files = null, bool $overwrite = false): bool {
        if (!is_file($this->__file)) { throw new InvalidArgumentException('Invalid argument, ' . $this->__file . ' cannot be found'); }
        if ($directory === '') { throw new InvalidArgumentException('Invalid argument, extraction path must be non-zero length'); }
        $made = self::__mkdir($directory, 0777);
        if ($made === null) {
            throw new RuntimeException('Unable to use path "' . $directory . '" for extraction, it is a file, must be a directory');
        }
        if (!$made) { throw new RuntimeException('Unable to create path "' . $directory . '" for extraction'); }
        if ($files === []) { return false; }
        foreach (is_array($files) ? $files : [$files] as $search) {
            if ($search === null) {
                $found = array_keys($this->__ents);
            } elseif (!is_string($search)) {
                throw new InvalidArgumentException('Invalid argument, array of filenames to extract contains non-string value');
            } else {
                $found = isset($this->__ents[$search]) ? [$search] : [];
                if (str_ends_with($search, '/')) {
                    $found = array_filter(array_keys($this->__ents), fn($n) => str_starts_with((string) $n, $search));
                }
                if (!$found) {
                    throw new PharException('phar error: attempted to extract non-existent file or directory "' . $search . '" from phar "' . $this->__file . '"');
                }
            }
            foreach ($found as $name) {
                $why = $this->__extract($this->__ents[$name], $directory, $overwrite);
                if ($why !== null) { throw new PharException('Extraction from phar "' . $this->__file . '" failed: ' . $why); }
            }
        }
        return true;
    }
    // Makes $dir unless it is there; null if it is a file.
    private static function __mkdir(string $dir, int $mode): ?bool {
        if (!str_contains($dir, '://')) { return __phardata_mkdir($dir, $mode, 'PharData::extractTo'); }
        return file_exists($dir) ? (is_dir($dir) ?: null) : @mkdir($dir, $mode, true);
    }
    // phar_extract_file: what is wrong, if something is.
    private function __extract(array $e, string $directory, bool $overwrite): ?string {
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
        if (!$url && !__phar_basedir('PharData::extractTo', $full)) {
            return 'Cannot extract "' . $name . '" to "' . $full . '", open_basedir restrictions in effect';
        }
        if (!$overwrite && file_exists($full)) {
            return 'Cannot extract "' . $name . '" to "' . $full . '", path already exists';
        }
        // The entry's *parent* directory is made (with the entry's mode for a
        // directory entry), never the entry itself.
        $parent = substr($full, 0, strrpos($full, '/'));
        if (self::__mkdir($parent, $e['dir'] ? $e['mode'] : 0777) === false) {
            return 'Cannot extract "' . $name . '", could not create directory "' . $parent . '"';
        }
        if ($e['dir']) { return null; }
        $why = $url
            ? (file_put_contents($full, $e['content']) === false ? false : (@chmod($full, $e['mode']) ?: null))
            : __phardata_extract($full, $e['content'], $e['mode'], 'PharData::extractTo');
        if ($why === false) { return 'Cannot extract "' . $name . '", could not open for writing "' . $full . '"'; }
        if ($why === null) { return 'Cannot extract "' . $name . '" to "' . $full . '", setting file permissions failed'; }
        return null;
    }
    public function isFileFormat(int $format): bool { return $format === Phar::TAR; }
    public function getPath(): string { return $this->__file; }
    public function getPathname(): string { return $this->__dir . '/' . $this->getFilename(); }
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
    public function getMetadata(array $unserializeOptions = []): mixed { return $this->hasMetadata() ? unserialize($this->__ents['.phar/.metadata.bin']['content'], $unserializeOptions) : null; }
    public function hasMetadata(): bool { return ($this->__ents['.phar/.metadata.bin']['content'] ?? '') !== ''; }
    public function setMetadata(mixed $metadata): void {
        $this->__ents['.phar/.metadata.bin'] = ['name' => '.phar/.metadata.bin', 'dir' => false, 'content' => serialize($metadata), 'mtime' => 0, 'mode' => 0];
        $this->__flush('setMetadata');
    }
    public function delMetadata(): true {
        if ($this->hasMetadata()) {
            $this->__ents['.phar/.metadata.bin']['content'] = '';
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
    public function getStub(): string { return ''; }
    public function getVersion(): string { return '1.1.1'; }
    public function getAlias(): ?string { return null; }
    public function startBuffering(): void {}
    public function stopBuffering(): void {}
    public function isBuffering(): bool { return false; }
    final public static function canCompress(int $compression = 0): bool { return Phar::canCompress($compression); }
    final public static function canWrite(): bool { return true; }
    final public static function isValidPharFilename(string $filename, bool $executable = true): bool { return __phar_valid_filename($filename, $executable, 'PharData'); }
}
