    // The methods that Phar and PharData share: object.rs does the work.
    private function __do(string $method, ...$args) { return __phar_archive($this, self::class, $method, $args); }
    private function __init(string $filename, int $flags, ?string $alias, int $format): void {
        __spl_path_arg(self::class . '::__construct', 'filename', $filename);
        $url = $this->__do('__construct', $filename, $alias, $format);
        try {
            parent::__construct($url, $flags);
        } catch (UnexpectedValueException $e) {
            __phar_static(self::class, 'renamed', $e);
            throw $e;
        }
        $this->__infoClass = 'PharFileInfo';
    }
    // [file, whether it is a data archive]
    private static function __converted(array $new): Phar|PharData { return $new[1] ? new PharData($new[0]) : new Phar($new[0]); }
    // The argument $localName, which php parses with the format P.
    private static function __name(string $method, $name): string {
        if (is_array($name) || is_resource($name) || is_object($name) && !$name instanceof Stringable) {
            throw new TypeError(self::class . "::$method(): Argument #1 (\$localName) must be of type string, " . (is_resource($name) ? 'resource' : get_debug_type($name)) . ' given');
        }
        __spl_path_arg(self::class . "::$method", 'localName', (string) $name);
        return (string) $name;
    }
    // The contents of a stream and its mode, for an entry.
    private static function __contents($stream): array {
        $mode = @fstat($stream)['mode'] ?? null;
        $contents = stream_get_contents($stream);
        return [$contents === false ? '' : $contents, $mode];
    }
    public function __destruct() {}
    public function addEmptyDir(string $directory): void {
        __spl_path_arg(self::class . '::addEmptyDir', 'directory', $directory);
        $this->__do('addEmptyDir', $directory);
    }
    public function addFile(string $filename, ?string $localName = null): void {
        __spl_path_arg(self::class . '::addFile', 'filename', $filename);
        if ($this->__do('addFile', $filename, $localName) !== false) { return; }
        // (php says nothing when it does not open)
        $f = @fopen($filename, 'rb');
        if ($f === false) { throw new RuntimeException('phar error: unable to open file "' . $filename . '" to add to phar archive'); }
        $this->__do('addFromString', $localName ?? $filename, ...self::__contents($f));
    }
    public function addFromString(string $localName, string $contents): void {
        __spl_path_arg(self::class . '::addFromString', 'localName', $localName);
        $this->__do('addFromString', $localName, $contents);
    }
    public function buildFromDirectory(string $directory, string $pattern = ''): array {
        __spl_path_arg(self::class . '::buildFromDirectory', 'directory', $directory);
        $this->__do('building', 'buildFromDirectory');
        try {
            $it = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($directory, FilesystemIterator::SKIP_DOTS | FilesystemIterator::UNIX_PATHS));
            if ($pattern !== '') { $it = new RegexIterator($it, $pattern); }
            return $this->__build('buildFromDirectory', $it, $directory);
        } catch (UnexpectedValueException $e) {
            __phar_static(self::class, 'renamed', $e);
            throw $e;
        }
    }
    public function buildFromIterator(Traversable $iterator, ?string $baseDirectory = null): array {
        __spl_path_arg(self::class . '::buildFromIterator', 'baseDirectory', (string) $baseDirectory, 2);
        $this->__do('building', 'buildFromIterator');
        return $this->__build('buildFromIterator', $iterator, (string) $baseDirectory);
    }
    private function __build(string $method, Traversable $iterator, string $base): array {
        $map = [];
        $done = false;
        try {
            // spl_iterator_apply
            for ($it = $iterator; $it instanceof IteratorAggregate; $it = $it->getIterator());
            for ($it->rewind(); $it->valid(); $it->next()) { $this->__buildFrom($method, $iterator::class, $it, $base, $map); }
            $done = true;
        } finally {
            if (!$done) { $this->__do('built', $method, false); }
        }
        $this->__do('built', $method, true);
        return $map;
    }
    // Whether an object is of a class that a script declared.
    private static function __user(object $o): bool {
        static $user = [];
        return $user[$o::class] ??= (new ReflectionClass($o))->isUserDefined();
    }
    // phar_build, for one element of the iterator; build() has its end
    private function __buildFrom(string $method, string $class, Iterator $it, string $base, array &$map): void {
        $value = $it->current();
        $time = null;
        if (is_resource($value)) {
            $key = $it->key();
            if (!is_string($key)) { throw new UnexpectedValueException("Iterator $class returned an invalid key (must return a string)"); }
            $opened = $this->__do('build', $method, $class, $key, null, ...self::__contents($value));
            if ($opened !== null) { $map[$key] = $opened; }
            return;
        }
        if ($value instanceof SplFileInfo) {
            if ($base === '') { throw new BadMethodCallException("Iterator $class returns an SplFileInfo object, so base directory must be specified"); }
            if (self::__user($value)) {
                $time = $value;
                try {
                    $fname = $value->getPathname();
                } catch (Throwable $e) {
                    throw new UnexpectedValueException('getPathname() must return a string', 0, $e);
                }
                if (!is_string($fname)) { throw new UnexpectedValueException('getPathname() must return a string'); }
                $file = false;
            } else {
                $fname = $value->getPathname();
                $file = !$value instanceof DirectoryIterator;
            }
            // (directories are ignored)
            if (!$file && @is_dir($fname)) { return; }
            $fname = __phar_static(self::class, 'expand', $fname);
        } elseif (is_string($value)) {
            $fname = $value;
        } else {
            throw new UnexpectedValueException("Iterator $class returned an invalid value (must return a string, a stream, or an SplFileInfo object)");
        }
        if ($base !== '') {
            $base = __phar_static(self::class, 'expand', $base);
            $end = strlen($base) - (int) str_ends_with($base, '/');
            if (!str_starts_with($fname, $base) || !in_array($fname[$end] ?? '', ['', '/'], true)) {
                throw new UnexpectedValueException("Iterator $class returned a path \"$fname\" that is not in the base directory \"$base\"");
            }
            $key = substr($fname, strlen($base));
            if ($key === '') { return; }
            if ($key[0] === '/' || $key[0] === '\\') { $key = substr($key, 1); }
        } else {
            $key = $it->key();
            if (!is_string($key)) { throw new UnexpectedValueException("Iterator $class returned an invalid key (must return a string)"); }
        }
        $this->__add($method, $class, $key, $fname, $time, $map);
    }
    private function __add(string $method, string $class, string $key, string $fname, ?SplFileInfo $info, array &$map): void {
        $why = null;
        // (asked for when the file is open)
        $time = $info === null || $this->__do('buildable', $key, $fname) === false ? null : self::__time($info, $why);
        try {
            $opened = $this->__do('build', $method, $class, $key, $fname, null, null, $time);
        } catch (BadMethodCallException $e) {
            throw $why === null ? $e : new BadMethodCallException($e->getMessage(), 0, $why);
        }
        if ($opened === false) {
            $f = @fopen($fname, 'rb');
            if ($f === false) { throw new UnexpectedValueException("Iterator $class returned a file that could not be opened \"$fname\""); }
            [$contents, $mode] = self::__contents($f);
            $opened = $this->__do('build', $method, $class, $key, $fname, $contents, $mode, $time);
        }
        if ($opened !== null) { $map[explode("\0", $key, 2)[0]] = $opened; }
    }
    // getMTime() of an object of a script's class; true for no int.
    private static function __time(SplFileInfo $info, ?Throwable &$why): int|true {
        try {
            $time = $info->getMTime();
        } catch (Throwable $why) {
            return true;
        }
        return is_int($time) ? $time : true;
    }
    public function compressFiles(int $compression): void { $this->__do('compressFiles', $compression); }
    public function decompressFiles(): true { return $this->__do('decompressFiles'); }
    public function convertToExecutable(?int $format = null, ?int $compression = null, ?string $extension = null): ?Phar { return self::__converted($this->__do('convertToExecutable', $format, $compression, $extension)); }
    public function convertToData(?int $format = null, ?int $compression = null, ?string $extension = null): ?PharData { return self::__converted($this->__do('convertToData', $format, $compression, $extension)); }
    public function copy(string $from, string $to): true {
        __spl_path_arg(self::class . '::copy', 'from', $from);
        __spl_path_arg(self::class . '::copy', 'to', $to, 2);
        return $this->__do('copy', $from, $to);
    }
    // php parses $mode only to choose the recursive count, which is the same.
    public function count(int $mode = COUNT_NORMAL): int { return $this->__do('count'); }
    public function delete(string $localName): true {
        __spl_path_arg(self::class . '::delete', 'localName', $localName);
        return $this->__do('delete', $localName);
    }
    public function delMetadata(): true { return $this->__do('delMetadata'); }
    public function extractTo(string $directory, array|string|null $files = null, bool $overwrite = false): bool {
        __spl_path_arg(self::class . '::extractTo', 'directory', $directory);
        $entries = $this->__do('entries');
        $file = $this->getPath();
        if (!is_file($file)) { throw new InvalidArgumentException('Invalid argument, ' . $file . ' cannot be found'); }
        if ($directory === '') { throw new InvalidArgumentException('Invalid argument, extraction path must be non-zero length'); }
        if (strlen($directory) >= PHP_MAXPATHLEN) { throw new InvalidArgumentException('Cannot extract to "' . substr($directory, 0, 50) . '...", destination directory is too long for filesystem'); }
        if (!self::__there($directory)) {
            if (!self::__mkdir($directory, 0777)) { throw new RuntimeException('Unable to create path "' . $directory . '" for extraction'); }
        } elseif (!is_dir($directory)) {
            throw new RuntimeException('Unable to use path "' . $directory . '" for extraction, it is a file, must be a directory');
        }
        if ($files === []) { return false; }
        foreach (is_array($files) ? $files : [$files] as $search) {
            if ($search === null) {
                $found = $entries;
            } elseif (!is_string($search)) {
                throw new InvalidArgumentException('Invalid argument, array of filenames to extract contains non-string value');
            } else {
                $found = str_ends_with($search, '/')
                    ? array_filter($entries, fn($name) => str_starts_with($name, $search))
                    : (in_array($search, $entries, true) ? [$search] : []);
                if (!$found) { throw new PharException('phar error: attempted to extract non-existent file or directory "' . $search . '" from phar "' . $file . '"'); }
            }
            foreach ($found as $name) {
                $why = $this->__extract($name, $directory, $overwrite);
                if ($why !== null) { throw new PharException('Extraction from phar "' . $file . '" failed: ' . substr($why, 0, 4095)); }
            }
        }
        return true;
    }
    // php_stream_stat_path, without a warning but open_basedir's
    private static function __there(string $path): bool {
        return str_contains($path, '://') ? file_exists($path) : __phar_static(self::class, 'there', $path);
    }
    private static function __mkdir(string $path, int $mode): bool {
        return str_contains($path, '://') ? @mkdir($path, $mode, true) : __phar_static(self::class, 'mkdir', $path, $mode);
    }
    // phar_extract_file: what is wrong, if something is.
    private function __extract(string $entry, string $directory, bool $overwrite): ?string {
        [$skip, $dir, $mode] = $this->__do('extracted', $entry);
        if ($skip) { return null; }
        $name = explode("\0", $entry, 2)[0];
        // MAXPATHLEN
        $short = strlen($name) > 50 ? substr($name, 0, 50) . '...' : $name;
        if (strlen($name) >= PHP_MAXPATHLEN - 1) { return 'Cannot extract "' . $short . '" to "' . $directory . '...", extracted filename is too long for filesystem'; }
        $parts = [];
        foreach (explode('/', $name) as $p) {
            if ($p === '' || $p === '.') { continue; }
            if ($p === '..') { array_pop($parts); continue; }
            $parts[] = $p;
        }
        if (!$parts) { return 'Cannot extract "' . $name . '", internal error'; }
        // (virtual_file_ex keeps a slash at the end)
        $full = $directory . '/' . implode('/', $parts) . (str_ends_with($name, '/') ? '/' : '');
        if (strlen($full) >= PHP_MAXPATHLEN) { return 'Cannot extract "' . $short . '" to "' . substr($full, 0, 50) . '...", extracted filename is too long for filesystem'; }
        if (!__phar_static(self::class, 'basedir', $full)) { return 'Cannot extract "' . $name . '" to "' . $full . '", open_basedir restrictions in effect'; }
        if (!$overwrite && self::__there($full)) { return 'Cannot extract "' . $name . '" to "' . $full . '", path already exists'; }
        // The entry's *parent* directory is made (with the entry's mode for a
        // directory entry), never the entry itself.
        $parent = substr($full, 0, strrpos($full, '/'));
        if (!self::__there($parent) && !self::__mkdir($parent, $dir ? $mode : 0777)) { return 'Cannot extract "' . $name . '", could not create directory "' . $parent . '"'; }
        if ($dir) { return null; }
        if (!str_contains($full, '://')) { return $this->__do('extract', $entry, $full)[0] ?? null; }
        $contents = $this->__do('extract', $entry);
        if (is_array($contents)) { return $contents[0]; }
        $f = fopen($full, 'w+b');
        if ($f === false) { return 'Cannot extract "' . $name . '", could not open for writing "' . $full . '"'; }
        if (fwrite($f, $contents) !== strlen($contents)) { return 'Cannot extract "' . $name . '" to "' . $full . '", copying contents failed'; }
        fclose($f);
        // (VCWD_CHMOD knows no URLs)
        return 'Cannot extract "' . $name . '" to "' . $full . '", setting file permissions failed';
    }
    public function getAlias(): ?string { return $this->__do('getAlias'); }
    public function getPath(): string { return $this->__do('getPath'); }
    public function getMetadata(array $unserializeOptions = []): mixed { return $this->__do('getMetadata', $unserializeOptions); }
    public function getModified(): bool { return $this->__do('getModified'); }
    public function getSignature(): array|false { return $this->__do('getSignature'); }
    public function getStub(): string { return $this->__do('getStub'); }
    public function getVersion(): string { return $this->__do('getVersion'); }
    public function hasMetadata(): bool { return $this->__do('hasMetadata'); }
    public function isBuffering(): bool { return $this->__do('isBuffering'); }
    public function isCompressed(): int|false { return $this->__do('isCompressed'); }
    public function isFileFormat(int $format): bool { return $this->__do('isFileFormat', $format); }
    public function isWritable(): bool { return $this->__do('isWritable'); }
    public function offsetExists($localName): bool { return $this->__do('offsetExists', self::__name('offsetExists', $localName), is_a($this->__infoClass, 'PharFileInfo', true)); }
    public function offsetGet($localName): SplFileInfo { return new ($this->__infoClass)($this->__do('offsetGet', self::__name('offsetGet', $localName))); }
    public function offsetSet($localName, $value): void {
        $localName = self::__name('offsetSet', $localName);
        if (is_array($value) || is_object($value) && !$value instanceof Stringable) {
            throw new TypeError(self::class . '::offsetSet(): Argument #2 ($value) must be of type string, ' . get_debug_type($value) . ' given');
        }
        if (is_resource($value)) {
            $this->__do('offsetSet', $localName, ...self::__contents($value));
        } else {
            $this->__do('offsetSet', $localName, (string) $value);
        }
    }
    public function offsetUnset($localName): void { $this->__do('offsetUnset', self::__name('offsetUnset', $localName)); }
    private function __setDefaultStub(?string $index, ?string $webIndex): true {
        __spl_path_arg(self::class . '::setDefaultStub', 'index', (string) $index);
        __spl_path_arg(self::class . '::setDefaultStub', 'webIndex', (string) $webIndex, 2);
        return $this->__do('setDefaultStub', $index, $webIndex);
    }
    public function setMetadata(mixed $metadata): void { $this->__do('setMetadata', $metadata); }
    public function setSignatureAlgorithm(int $algo, #[\SensitiveParameter] ?string $privateKey = null): void { $this->__do('setSignatureAlgorithm', $algo, $privateKey); }
    public function setStub($stub, int $length = -1): true {
        $this->__do('checkStub');
        if (is_resource($stub)) {
            __phar_static(self::class, 'setStub');
            $stub = stream_get_contents($stub, $length > 0 ? $length : null);
            if ($stub === false) { throw new PharException('unable to read resource to copy stub to new phar "' . $this->getPath() . '"'); }
        } elseif (func_num_args() > 1) {
            throw new ArgumentCountError(self::class . '::setStub() expects exactly 1 argument, ' . func_num_args() . ' given');
        } elseif (is_array($stub) || is_object($stub) && !$stub instanceof Stringable) {
            throw new TypeError(self::class . '::setStub(): Argument #1 ($stub) must be of type string, ' . get_debug_type($stub) . ' given');
        }
        return $this->__do('setStub', (string) $stub);
    }
    public function startBuffering(): void { $this->__do('startBuffering'); }
    public function stopBuffering(): void { $this->__do('stopBuffering'); }
    final public static function apiVersion(): string { return '1.1.1'; }
    final public static function canCompress(int $compression = 0): bool { return true; }
    final public static function canWrite(): bool { return __phar_static(self::class, 'canWrite'); }
    final public static function createDefaultStub(?string $index = null, ?string $webIndex = null): string {
        __spl_path_arg(self::class . '::createDefaultStub', 'index', (string) $index);
        __spl_path_arg(self::class . '::createDefaultStub', 'webIndex', (string) $webIndex, 2);
        return __phar_static(self::class, 'createDefaultStub', $index, $webIndex);
    }
    final public static function getSupportedCompression(): array { return ['GZ', 'BZIP2']; }
    final public static function getSupportedSignatures(): array { return ['MD5', 'SHA-1', 'SHA-256', 'SHA-512', 'OpenSSL', 'OpenSSL_SHA256', 'OpenSSL_SHA512']; }
    final public static function interceptFileFuncs(): void { __phar_static(self::class, 'interceptFileFuncs'); }
    final public static function isValidPharFilename(string $filename, bool $executable = true): bool {
        __spl_path_arg(self::class . '::isValidPharFilename', 'filename', $filename);
        return __phar_static(self::class, 'isValidPharFilename', $filename, $executable);
    }
    final public static function loadPhar(string $filename, ?string $alias = null): bool {
        __spl_path_arg(self::class . '::loadPhar', 'filename', $filename);
        return __phar_static(self::class, 'loadPhar', $filename, $alias);
    }
    final public static function mapPhar(?string $alias = null, int $offset = 0): bool { return __phar_static(self::class, 'mapPhar', $alias); }
    final public static function running(bool $returnPhar = true): string { return __phar_static(self::class, 'running', $returnPhar); }
    final public static function mount(string $pharPath, string $externalPath): void {
        __spl_path_arg(self::class . '::mount', 'pharPath', $pharPath);
        __spl_path_arg(self::class . '::mount', 'externalPath', $externalPath, 2);
        __phar_static(self::class, 'mount', $pharPath, $externalPath);
    }
    final public static function mungServer(array $variables): void { Phar::__mungServer($variables); }
    final public static function unlinkArchive(string $filename): true {
        __spl_path_arg(self::class . '::unlinkArchive', 'filename', $filename);
        return __phar_static(self::class, 'unlinkArchive', $filename);
    }
    final public static function webPhar(?string $alias = null, ?string $index = null, ?string $fileNotFoundScript = null, array $mimeTypes = [], ?callable $rewrite = null): void { Phar::__web(self::class, $alias, $index, $fileNotFoundScript, $mimeTypes, $rewrite); }
