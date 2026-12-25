
class SplFileInfo implements Stringable {
    protected $__path = null; protected $__dir = ''; protected $__orig = null; protected $__infoClass = 'SplFileInfo'; protected $__fileClass = 'SplFileObject';
    public function __construct(string $filename) {
        __spl_path_arg('SplFileInfo::__construct', 'filename', $filename);
        $this->__setPath($filename);
    }
    // A subclass's constructor did not call its parent's: no path at all.
    protected function __bad(): never {
        throw new Error(($this instanceof SplFileObject || $this instanceof GlobIterator) && !$this->__reflected() ? 'The parent constructor was not called: the object is in an invalid state' : 'Object not initialized');
    }
    // Whether ReflectionMethod runs the method: that one does not look it up
    // with get_method.
    protected function __reflected(): bool {
        foreach (debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS) as $f) {
            $c = $f['class'] ?? '';
            if ($c === 'ReflectionMethod') { return true; }
            if (!in_array($c, ['SplFileInfo', 'SplFileObject', 'SplTempFileObject', 'DirectoryIterator', 'FilesystemIterator', 'RecursiveDirectoryIterator', 'GlobIterator'], true)) { return false; }
        }
        return false;
    }
    // What spl_filesystem_object_get_method_check refuses, only for file
    // objects and GlobIterator.
    protected function __usable(): void {
        if ($this->__path === null && ($this instanceof SplFileObject || $this instanceof GlobIterator) && !$this->__reflected()) { $this->__bad(); }
    }
    protected function __setPath(string $p): void {
        $len = strlen($p);
        while ($len > 1 && $p[$len - 1] === '/') { $len--; }
        $p = substr($p, 0, $len);
        $this->__path = $p;
        $s = strrpos($p, '/');
        $this->__dir = $s === false ? '' : substr($p, 0, $s);
    }
    // spl_filesystem_object_get_path / _get_pathname: a directory
    // iterator's are its current entry's.
    public function getPath(): string { $this->__path ?? $this->__usable(); return $this instanceof DirectoryIterator ? $this->__entryPath() : $this->__dir; }
    public function getFilename(): string {
        $this->__path ?? $this->__bad();
        $p = $this->getPathname(); $d = $this->getPath(); $dl = strlen($d);
        if ($dl > 0 && $dl < strlen($p)) { return substr($p, $dl + 1); }
        return $p;
    }
    public function getExtension(): string {
        $b = basename($this->getFilename()); $q = strrpos($b, '.');
        return $q === false ? '' : substr($b, $q + 1);
    }
    public function getBasename(string $suffix = ''): string { return basename($this->getFilename(), $suffix); }
    public function getPathname(): string { $this->__path ?? $this->__usable(); return $this instanceof DirectoryIterator ? $this->__entryPathname() : $this->__path ?? ''; }
    // spl_filesystem_object_get_debug_info: a file object adds its mode
    // and CSV control.
    public function __debugInfo(): array {
        $this->__path ?? $this->__usable();
        if ($this->__path === null) { return __spl_user_props($this) + ["\0SplFileInfo\0pathName" => '']; }
        $r = __spl_user_props($this) + ["\0SplFileInfo\0pathName" => $this->getPathname(), "\0SplFileInfo\0fileName" => $this->getFilename()];
        if ($this instanceof DirectoryIterator) {
            $r += ["\0DirectoryIterator\0glob" => $this->__glob, "\0RecursiveDirectoryIterator\0subPathName" => $this instanceof RecursiveDirectoryIterator ? $this->__subPath : ''];
            // (nothing was read)
            if ($r["\0SplFileInfo\0pathName"] === '') { unset($r["\0SplFileInfo\0fileName"]); }
        }
        if ($this instanceof SplFileObject) { $r += $this->__fileDebug(); }
        return $r;
    }
    public function getPerms(): int|false { return $this->__stat('getPerms', 'fileperms'); }
    public function getInode(): int|false { return $this->__stat('getInode', 'fileinode'); }
    public function getSize(): int|false { return $this->__stat('getSize', 'filesize'); }
    public function getOwner(): int|false { return $this->__stat('getOwner', 'fileowner'); }
    public function getGroup(): int|false { return $this->__stat('getGroup', 'filegroup'); }
    public function getATime(): int|false { return $this->__stat('getATime', 'fileatime'); }
    public function getMTime(): int|false { return $this->__stat('getMTime', 'filemtime'); }
    public function getCTime(): int|false { return $this->__stat('getCTime', 'filectime'); }
    public function getType(): string|false {
        $this->__path ?? $this->__bad();
        $r = @filetype(self::getPathname());
        if ($r === false && self::getPathname() !== '') { throw new RuntimeException('SplFileInfo::getType(): Lstat failed for ' . self::getPathname()); }
        return $r;
    }
    // php_stat of the object's own name, whatever a subclass's getPathname()
    // says: an empty one is false, with no error.
    private function __stat(string $m, string $f) {
        $this->__path ?? $this->__bad();
        if (self::getPathname() === '') { return false; }
        $r = @$f(self::getPathname());
        if ($r === false) { throw new RuntimeException("SplFileInfo::$m(): stat failed for " . self::getPathname()); }
        return $r;
    }
    public function isWritable(): bool { $this->__path ?? $this->__bad(); return is_writable(self::getPathname()); }
    public function isReadable(): bool { $this->__path ?? $this->__bad(); return is_readable(self::getPathname()); }
    public function isExecutable(): bool { $this->__path ?? $this->__bad(); return is_executable(self::getPathname()); }
    public function isFile(): bool { $this->__path ?? $this->__bad(); return is_file(self::getPathname()); }
    public function isDir(): bool { $this->__path ?? $this->__bad(); return is_dir(self::getPathname()); }
    public function isLink(): bool { $this->__path ?? $this->__bad(); return is_link(self::getPathname()); }
    public function getLinkTarget(): string|false {
        $this->__path ?? $this->__bad();
        return __spl_readlink($this->getPathname());
    }
    public function getRealPath(): string|false { if ($this->__path === null) { $this->__usable(); return false; } $p = $this->__orig ?? $this->getPathname(); return __spl_realpath($p === '' ? '.' : $p); }
    public function getFileInfo($class = null): SplFileInfo { $this->__path ?? $this->__bad(); $c = $class === null ? $this->__infoClass : __spl_class_arg('SplFileInfo::getFileInfo', 1, 'class', $this->__infoClass, true, $class); return new $c($this->getPathname()); }
    public function getPathInfo($class = null): ?SplFileInfo {
        $c = $class === null ? $this->__infoClass : __spl_class_arg('SplFileInfo::getPathInfo', 1, 'class', '', true, $class);
        if (!is_a($c, 'SplFileInfo', true)) { throw new TypeError("SplFileInfo::getPathInfo(): Argument #1 (\$class) must be a class name derived from SplFileInfo or null, $c given"); }
        $p = $this->getPathname();
        return $p === '' ? null : new $c(dirname($p));
    }
    // Z_PARAM_RESOURCE_OR_NULL
    protected static function __contextArg(string $fn, int $arg, $c): void {
        if ($c === null || str_starts_with(gettype($c), 'resource')) { return; }
        throw new TypeError("$fn(): Argument #$arg (\$context) must be of type resource or null, " . (is_bool($c) ? ($c ? 'true' : 'false') : get_debug_type($c)) . ' given');
    }
    public function openFile(string $mode = 'r', bool $useIncludePath = false, $context = null): SplFileObject {
        self::__contextArg('SplFileInfo::openFile', 3, $context);
        $this->__path ?? $this->__bad();
        $c = $this->__fileClass;
        if ((new ReflectionMethod($c, '__construct'))->isUserDefined()) { return new $c($this->getPathname(), $mode, $useIncludePath, $context); }
        $f = __reflect_new_instance_noctor($c);
        $f->__fopen('SplFileInfo::openFile', $this->getPathname(), $mode, $useIncludePath, $context);
        return $f;
    }
    public function setFileClass($class = SplFileObject::class): void {
        $this->__usable(); $this->__fileClass = __spl_class_arg('SplFileInfo::setFileClass', 1, 'class', 'SplFileObject', false, $class);
    }
    public function setInfoClass($class = SplFileInfo::class): void {
        $this->__usable(); $this->__infoClass = __spl_class_arg('SplFileInfo::setInfoClass', 1, 'class', 'SplFileInfo', false, $class);
    }
    public function __toString(): string { return $this->getPathname(); }
    #[\Deprecated(since: '8.2')]
    final public function _bad_state_ex(): void { throw new Error('The parent constructor was not called: the object is in an invalid state'); }
}

class DirectoryIterator extends SplFileInfo implements SeekableIterator {
    protected $__entries = []; protected $__pos = 0; protected $__flags = 0; protected $__glob = false;
    public function __construct(string $directory) { $this->__open('DirectoryIterator', $directory, 0); }
    protected function __open(string $cls, string $directory, int $flags): void {
        __spl_path_arg("$cls::__construct", 'directory', $directory);
        if ($directory === '') { throw new ValueError("$cls::__construct(): Argument #1 (\$directory) must not be empty"); }
        if ($this->__path !== null) { throw new Error('Directory object is already initialized'); }
        $this->__path = '';
        $this->__flags = $flags;
        $list = __spl_scandir("$cls::__construct", $directory);
        $len = strlen($directory);
        while ($len > 1 && $directory[$len - 1] === '/') { $len--; }
        $this->__dir = substr($directory, 0, $len);
        $this->__entries = $list;
        $this->__pos = 0;
        $this->__skip();
    }
    protected function __skip(): void {
        if ($this->__flags & 4096) {
            while (isset($this->__entries[$this->__pos]) && ($this->__entries[$this->__pos] === '.' || $this->__entries[$this->__pos] === '..')) { $this->__pos++; }
        }
    }
    public function getFilename(): string { return $this->__entryFilename(); }
    protected function __entryFilename(): string { $this->__path ?? $this->__bad(); return $this->__entries[$this->__pos] ?? ''; }
    protected function __entryPath(): string { return $this->__dir; }
    protected function __entryPathname(): string {
        $e = $this->__entries[$this->__pos] ?? '';
        if ($e === '') { return ''; }
        return $this->__dir === '' ? $e : $this->__dir . '/' . $e;
    }
    public function getExtension(): string { $b = $this->getFilename(); $q = strrpos($b, '.'); return $q === false ? '' : substr($b, $q + 1); }
    public function getBasename(string $suffix = ''): string { return basename($this->getFilename(), $suffix); }
    public function isDot(): bool { $f = $this->getFilename(); return $f === '.' || $f === '..'; }
    public function rewind(): void { $this->__path ?? $this->__bad(); $this->__pos = 0; $this->__skip(); }
    public function valid(): bool { $this->__path ?? $this->__bad(); return isset($this->__entries[$this->__pos]); }
    public function key(): int|string { $this->__path ?? $this->__bad(); return $this->__pos; }
    public function current(): string|SplFileInfo|static { $this->__path ?? $this->__bad(); return $this; }
    public function next(): void { $this->__path ?? $this->__bad(); $this->__pos++; $this->__skip(); }
    public function seek(int $offset): void {
        $this->__path ?? $this->__bad();
        if ($this->__pos !== $offset) { $this->rewind(); }
        while ($this->__pos < $offset && $this->valid()) { $this->next(); }
        if (!$this->valid()) { throw new OutOfBoundsException("Seek position $offset is out of range"); }
    }
    public function __toString(): string { return $this->getFilename(); }
}

class FilesystemIterator extends DirectoryIterator {
    const CURRENT_MODE_MASK = 240; const CURRENT_AS_PATHNAME = 32; const CURRENT_AS_FILEINFO = 0; const CURRENT_AS_SELF = 16;
    const KEY_MODE_MASK = 3840; const KEY_AS_PATHNAME = 0; const KEY_AS_FILENAME = 256; const FOLLOW_SYMLINKS = 16384;
    const NEW_CURRENT_AND_KEY = 256; const OTHER_MODE_MASK = 28672; const SKIP_DOTS = 4096; const UNIX_PATHS = 8192;
    public function __construct(string $directory, int $flags = FilesystemIterator::KEY_AS_PATHNAME | FilesystemIterator::CURRENT_AS_FILEINFO | FilesystemIterator::SKIP_DOTS) {
        $this->__open('FilesystemIterator', $directory, $flags);
    }
    public function rewind(): void { $this->__path ?? $this->__usable(); $this->__pos = 0; $this->__skip(); }
    public function key(): string { $this->__path ?? $this->__bad(); return ($this->__flags & self::KEY_AS_FILENAME) ? $this->getFilename() : $this->getPathname(); }
    public function current(): string|SplFileInfo|static {
        $this->__path ?? $this->__bad();
        if ($this->__flags & self::CURRENT_AS_PATHNAME) { return $this->getPathname(); }
        if ($this->__flags & self::CURRENT_AS_SELF) { return $this; }
        $c = $this->__infoClass;
        return new $c($this->getPathname());
    }
    public function getFlags(): int { $this->__path ?? $this->__usable(); return $this->__flags & (self::KEY_MODE_MASK | self::CURRENT_MODE_MASK | self::OTHER_MODE_MASK); }
    public function setFlags(int $flags): void {
        $this->__path ?? $this->__usable();
        $mask = self::KEY_MODE_MASK | self::CURRENT_MODE_MASK | self::OTHER_MODE_MASK;
        $this->__flags = ($this->__flags & ~$mask) | ($flags & $mask);
    }
}

class RecursiveDirectoryIterator extends FilesystemIterator implements RecursiveIterator {
    protected $__subPath = '';
    public function __construct(string $directory, int $flags = FilesystemIterator::KEY_AS_PATHNAME | FilesystemIterator::CURRENT_AS_FILEINFO) {
        $this->__open('RecursiveDirectoryIterator', $directory, $flags);
    }
    public function hasChildren(bool $allowLinks = false): bool {
        if ($this->__path === null || $this->isDot()) { return false; }
        $p = $this->getPathname();
        if (!$allowLinks && !($this->__flags & self::FOLLOW_SYMLINKS) && is_link($p)) { return false; }
        return is_dir($p);
    }
    public function getChildren(): RecursiveDirectoryIterator {
        $this->__path ?? $this->__bad();
        // `new static` so a subclass (e.g. symfony Finder's) keeps its own type.
        $child = new static($this->getPathname(), $this->__flags);
        $child->__subPath = $this->getSubPathname();
        $child->__infoClass = $this->__infoClass; $child->__fileClass = $this->__fileClass;
        return $child;
    }
    public function getSubPath(): string { return $this->__subPath; }
    public function getSubPathname(): string {
        if ($this->__path === null) { return ''; }
        return ($this->__subPath === '' ? '' : $this->__subPath . '/') . $this->getFilename();
    }
}

class GlobIterator extends FilesystemIterator implements Countable {
    public function __construct(string $pattern, int $flags = FilesystemIterator::KEY_AS_PATHNAME | FilesystemIterator::CURRENT_AS_FILEINFO) {
        __spl_path_arg('GlobIterator::__construct', 'pattern', $pattern);
        if ($pattern === '') { throw new ValueError('GlobIterator::__construct(): Argument #1 ($pattern) must not be empty'); }
        $this->__flags = $flags;
        if ($this->__path !== null) { throw new Error('Directory object is already initialized'); }
        $this->__path = '';
        $this->__glob = str_starts_with($pattern, 'glob://') ? $pattern : 'glob://' . $pattern;
        $list = glob($pattern);
        $this->__entries = $list === false ? [] : $list;
        $this->__pos = 0;
        $s = strrpos($pattern, '/');
        $this->__dir = $s === false ? '' : substr($pattern, 0, $s);
    }
    protected function __entryFilename(): string { $this->__path ?? $this->__bad(); $e = $this->__entries[$this->__pos] ?? ''; return $e === '' ? '' : basename($e); }
    protected function __entryPathname(): string { return $this->__entries[$this->__pos] ?? ''; }
    protected function __entryPath(): string { $e = $this->__entries[$this->__pos] ?? ''; $s = strrpos($e, '/'); return $s === false ? $this->__dir : substr($e, 0, $s); }
    public function count(): int { if ($this->__path === null) { $this->__usable(); throw new Error('GlobIterator is not initialized'); } return count($this->__entries); }
}

class SplFileObject extends SplFileInfo implements RecursiveIterator, SeekableIterator {
    const DROP_NEW_LINE = 1; const READ_AHEAD = 2; const SKIP_EMPTY = 4; const READ_CSV = 8;
    protected $__fp = null; protected $__line = null; protected $__zval = null; protected $__num = 0;
    protected $__fflags = 0; protected $__maxlen = 0; protected $__mode = 'r'; protected $__fname = '';
    protected $__d = ','; protected $__e = '"'; protected $__esc = '\\'; protected $__escdef = true;
    public function __construct(string $filename, string $mode = 'r', bool $useIncludePath = false, $context = null) {
        __spl_path_arg('SplFileObject::__construct', 'filename', $filename);
        self::__contextArg('SplFileObject::__construct', 4, $context);
        $this->__fopen('SplFileObject::__construct', $filename, $mode, $useIncludePath, $context);
        // the path is the opened stream's
        $p = $this->__orig ?? ''; $len = strlen($p);
        if ($len > 1 && $p[$len - 1] === '/') { $len--; }
        while ($len > 1 && $p[$len - 1] !== '/') { $len--; }
        $this->__dir = $len ? substr($p, 0, $len - 1) : '';
    }
    protected function __fopen(string $fn, string $filename, string $mode, bool $inc, $ctx): void {
        if ($this->__fp !== null) { throw new Error('Cannot call constructor twice'); }
        $fp = __spl_fopen($fn, $filename, $mode, $inc, $ctx);
        $this->__fp = $fp; $this->__mode = $mode; $this->__fname = $filename;
        $this->__setPath($filename);
        // stream->orig_path: with $useIncludePath where the file was found
        // (asking a user wrapper's stream would call its stream_eof())
        $this->__orig = $inc && !str_contains($filename, '://') ? stream_get_meta_data($fp)['uri'] ?? $filename : $filename;
    }
    protected function __tmp(string $name): void {
        $this->__fp = fopen($name, 'wb'); $this->__mode = 'wb'; $this->__fname = $name; $this->__path = $name; $this->__dir = '';
    }
    private function __free(): void { $this->__line = null; $this->__zval = null; }
    private function __cannotRead(): never { throw new RuntimeException('Cannot read from file ' . $this->__fname); }
    // CHECK_SPL_FILE_OBJECT_IS_INITIALIZED
    private function __check(): void { if ($this->__fp === null) { $this->__bad(); } }
    // Per class: whether it overrides getCurrentLine() (func_getCurr).
    private static $__gc = [];
    private function __readEx(bool $silent, int $add, bool $csv): bool {
        $this->__free();
        $buf = feof($this->__fp) ? false : ($this->__maxlen > 0 ? fgets($this->__fp, $this->__maxlen + 1) : fgets($this->__fp));
        if ($buf === false) {
            if (!$silent) { $this->__cannotRead(); }
            return false;
        }
        if (!$csv && ($this->__fflags & self::DROP_NEW_LINE)) {
            $l = strlen($buf);
            if ($l > 0 && $buf[$l - 1] === "\n") { $l--; if ($l > 0 && $buf[$l - 1] === "\r") { $l--; } $buf = substr($buf, 0, $l); }
        }
        $this->__line = $buf;
        $this->__num += $add;
        return true;
    }
    private function __read(bool $silent, bool $csv): bool { return $this->__readEx($silent, $this->__line !== null ? 1 : 0, $csv); }
    private function __lineEmpty(): bool {
        $l = $this->__line;
        return $l === '' || (($this->__fflags & self::READ_CSV) && ($this->__fflags & self::DROP_NEW_LINE) && ($l === "\n" || $l === "\r\n"));
    }
    private function __readCsv(string $d, string $e, string $esc, bool $silent): bool {
        do {
            if (!$this->__read($silent, true)) { return false; }
        } while ($this->__lineEmpty() && ($this->__fflags & self::SKIP_EMPTY));
        // An enclosure left open continues on the next line(s).
        $this->__zval = __spl_fgetcsv($this->__fp, $this->__line, $d, $e, $esc);
        return true;
    }
    private function __readLineEx(bool $silent): bool {
        if ($this->__fflags & self::READ_CSV) { return $this->__readCsv($this->__d, $this->__e, $this->__esc, $silent); }
        if (!(self::$__gc[static::class] ??= (new ReflectionMethod(static::class, 'getCurrentLine'))->class !== 'SplFileObject')) { return $this->__read($silent, false); }
        $this->__free();
        if (feof($this->__fp)) {
            if (!$silent) { $this->__cannotRead(); }
            return false;
        }
        $l = $this->getCurrentLine();
        if (!is_string($l)) { throw new TypeError(static::class . '::getCurrentLine(): Return value must be of type string, ' . (is_bool($l) ? ($l ? 'true' : 'false') : get_debug_type($l)) . ' returned'); }
        if ($this->__line !== null || $this->__zval !== null) { $this->__num++; }
        $this->__free(); $this->__line = $l;
        return true;
    }
    private function __readLine(bool $silent): bool {
        $r = $this->__readLineEx($silent);
        while (($this->__fflags & self::SKIP_EMPTY) && $r && $this->__lineEmpty()) { $this->__free(); $r = $this->__readLineEx($silent); }
        return $r;
    }
    public function rewind(): void {
        $this->__check();
        if (!rewind($this->__fp)) { throw new RuntimeException('Cannot rewind file ' . $this->__fname); }
        $this->__free(); $this->__num = 0;
        if ($this->__fflags & self::READ_AHEAD) { $this->__readLine(true); }
    }
    public function eof(): bool { $this->__check(); return feof($this->__fp); }
    public function valid(): bool {
        $this->__path ?? $this->__usable();
        if ($this->__fflags & self::READ_AHEAD) { return $this->__line !== null || $this->__zval !== null; }
        return $this->__fp !== null && !feof($this->__fp);
    }
    public function fgets(): string {
        $this->__check();
        if ($this->__line !== null) { $l = $this->__line; $this->__free(); $this->__num++; return $l; }
        if (!$this->__readEx(true, 1, false)) {
            if (feof($this->__fp)) { return ''; }
            $this->__cannotRead();
        }
        $l = $this->__line; $this->__free();
        return $l;
    }
    public function current(): string|array|false {
        $this->__check();
        if ($this->__line === null && $this->__zval === null) { $this->__readLine(true); }
        if ($this->__line !== null && (!($this->__fflags & self::READ_CSV) || $this->__zval === null)) { return $this->__line; }
        if ($this->__zval !== null) { return $this->__zval; }
        return false;
    }
    public function key(): int { $this->__path ?? $this->__usable(); return $this->__num; }
    public function next(): void {
        $this->__check();
        // Past the last line there is nothing to move on from.
        if ($this->__line === null && $this->__zval === null && !$this->__readLine(true)) { return; }
        $this->__free();
        if ($this->__fflags & self::READ_AHEAD) { $this->__readLine(true); }
        $this->__num++;
    }
    public function setFlags(int $flags): void { $this->__path ?? $this->__usable(); $this->__fflags = $flags; }
    public function getFlags(): int { $this->__path ?? $this->__usable(); return $this->__fflags; }
    public function setMaxLineLen(int $maxLength): void {
        $this->__path ?? $this->__usable();
        if ($maxLength < 0) { throw new ValueError('SplFileObject::setMaxLineLen(): Argument #1 ($maxLength) must be greater than or equal to 0'); }
        $this->__maxlen = $maxLength;
    }
    public function getMaxLineLen(): int { $this->__path ?? $this->__usable(); return $this->__maxlen; }
    public function hasChildren(): bool { $this->__path ?? $this->__usable(); return false; }
    public function getChildren(): ?RecursiveIterator { $this->__path ?? $this->__usable(); return null; }
    private function __csvArgs(string $m, ?string $d, ?string $e, ?string $esc, int $base): array {
        if ($d !== null && strlen($d) !== 1) { throw new ValueError("SplFileObject::$m(): Argument #$base (\$separator) must be a single character"); }
        if ($e !== null && strlen($e) !== 1) { throw new ValueError("SplFileObject::$m(): Argument #" . ($base + 1) . " (\$enclosure) must be a single character"); }
        if ($esc === null) {
            if ($this->__escdef) { __spl_deprecated("SplFileObject::$m(): the \$escape parameter must be provided, as its default value will change, either explicitly or via SplFileObject::setCsvControl()"); }
            $esc = $this->__esc;
        } elseif (strlen($esc) > 1) {
            throw new ValueError("SplFileObject::$m(): Argument #" . ($base + 2) . ' ($escape) must be empty or a single character');
        }
        return [$d ?? $this->__d, $e ?? $this->__e, $esc];
    }
    #[\Deprecated(since: '8.6')]
    public function fgetcsv(?string $separator = null, ?string $enclosure = null, ?string $escape = null): array|false {
        $this->__check();
        [$d, $e, $esc] = $this->__csvArgs('fgetcsv', $separator, $enclosure, $escape, 1);
        if (!$this->__readCsv($d, $e, $esc, true)) { return false; }
        return $this->__zval;
    }
    #[\Deprecated(since: '8.6')]
    public function fputcsv(array $fields, ?string $separator = null, ?string $enclosure = null, ?string $escape = null, string $eol = "\n"): int|false {
        $this->__check();
        [$d, $e, $esc] = $this->__csvArgs('fputcsv', $separator, $enclosure, $escape, 2);
        return fputcsv($this->__fp, $fields, $d, $e, $esc, $eol);
    }
    #[\Deprecated(since: '8.6')]
    public function setCsvControl(string $separator = ',', string $enclosure = '"', ?string $escape = null): void {
        $this->__path ?? $this->__usable();
        if (strlen($separator) !== 1) { throw new ValueError('SplFileObject::setCsvControl(): Argument #1 ($separator) must be a single character'); }
        if (strlen($enclosure) !== 1) { throw new ValueError('SplFileObject::setCsvControl(): Argument #2 ($enclosure) must be a single character'); }
        if ($escape !== null) {
            if (strlen($escape) > 1) { throw new ValueError('SplFileObject::setCsvControl(): Argument #3 ($escape) must be empty or a single character'); }
            $this->__escdef = false; $this->__esc = $escape;
        } else {
            __spl_deprecated('SplFileObject::setCsvControl(): the $escape parameter must be provided as its default value will change');
            $this->__esc = '\\';
        }
        $this->__d = $separator; $this->__e = $enclosure;
    }
    #[\Deprecated(since: '8.6')]
    public function getCsvControl(): array { $this->__path ?? $this->__usable(); return $this->__path === null ? ['', '', ''] : [$this->__d, $this->__e, $this->__esc]; }
    protected function __fileDebug(): array {
        return ["\0SplFileObject\0openMode" => $this->__mode, "\0SplFileObject\0delimiter" => $this->__d, "\0SplFileObject\0enclosure" => $this->__e];
    }
    public function flock(int $operation, &$wouldBlock = null): bool { $this->__check(); return flock($this->__fp, $operation, $wouldBlock); }
    public function fflush(): bool { $this->__check(); return fflush($this->__fp); }
    public function ftell(): int|false { $this->__check(); return ftell($this->__fp); }
    public function fseek(int $offset, int $whence = SEEK_SET): int { $this->__check(); $this->__free(); return fseek($this->__fp, $offset, $whence); }
    public function fgetc(): string|false {
        $this->__check();
        $this->__free();
        $c = fgetc($this->__fp);
        if ($c === false) { return false; }
        if ($c === "\n") { $this->__num++; }
        return $c;
    }
    public function fpassthru(): int { $this->__check(); return fpassthru($this->__fp); }
    public function fscanf(string $format, mixed &...$vars): array|int|null {
        $this->__check();
        $this->__read(false, false);
        return sscanf($this->__line, $format, ...$vars);
    }
    public function fwrite(string $data, int $length = 0): int|false {
        $this->__check();
        if (func_num_args() > 1) { $data = $length >= 0 ? substr($data, 0, $length) : ''; }
        if ($data === '') { return 0; }
        return fwrite($this->__fp, $data);
    }
    public function fread(int $length): string|false {
        $this->__check();
        if ($length <= 0) { throw new ValueError('SplFileObject::fread(): Argument #1 ($length) must be greater than 0'); }
        return fread($this->__fp, $length);
    }
    public function fstat(): array { $this->__check(); return fstat($this->__fp); }
    public function ftruncate(int $size): bool {
        $this->__check();
        if ($size < 0) { throw new ValueError('SplFileObject::ftruncate(): Argument #1 ($size) must be greater than or equal to 0'); }
        if (!__spl_can_truncate($this->__fp)) { throw new LogicException("Can't truncate file " . $this->__fname); }
        return ftruncate($this->__fp, $size);
    }
    public function seek(int $line): void {
        $this->__check();
        if ($line < 0) { throw new ValueError('SplFileObject::seek(): Argument #1 ($line) must be greater than or equal to 0'); }
        self::rewind();
        for ($i = 0; $i < $line; $i++) {
            if (!$this->__readLine(true)) { break; }
        }
        if ($line > 0 && !($this->__fflags & self::READ_AHEAD)) { $this->__num++; $this->__free(); }
    }
    public function getCurrentLine(): string { return self::fgets(); }
    public function __toString(): string {
        $this->__check();
        if ($this->__line === null && !$this->__readLine(true)) { return ''; }
        return $this->__line;
    }
}

class SplTempFileObject extends SplFileObject {
    public function __construct(int $maxMemory = 2097152) {
        if ($maxMemory < 0) { $name = 'php://memory'; }
        elseif (func_num_args() > 0) { $name = "php://temp/maxmemory:$maxMemory"; }
        else { $name = 'php://temp'; }
        $this->__tmp($name);
    }
}
