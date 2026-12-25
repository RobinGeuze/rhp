
class PharException extends Exception {}
class Phar extends RecursiveDirectoryIterator implements Countable, ArrayAccess {
    private $__file = null;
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
        __phar_refs($this->__file, 1);
        parent::__construct('phar://' . $this->__file . $entry, $flags);
        $this->__infoClass = 'PharFileInfo';
    }
    private function __arc(): array {
        if ($this->__file === null) { throw new BadMethodCallException('Cannot call method on an uninitialized Phar object'); }
        return __phar_info($this->__file);
    }
    public function __destruct() {
        if ($this->__file !== null) { __phar_refs($this->__file, -1); }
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
    public function getMetadata(array $unserializeOptions = []): mixed { $m = $this->__arc()['meta']; return $m === '' ? null : __phar_unserialize($m, $unserializeOptions, 'Phar::getMetadata'); }
    public function isCompressed(): int|false { return $this->__arc()['compression'] ?: false; }
    public function isBuffering(): bool { $this->__arc(); return isset(self::$__buf[$this->__file]); }
    public function isWritable(): bool { $this->__arc(); return self::canWrite() && (fileperms($this->__file) & 0222) !== 0; }
    public function isFileFormat(int $format): bool {
        $this->__arc();
        if ($format < self::PHAR || $format > self::ZIP) { throw new PharException('Unknown file format specified'); }
        return $format === $this->__arc()['format'];
    }
    // phar_is_magic_phar
    public static function __magic(string $name): bool { return preg_match('~^/?\.phar(?:[/\\\\]|\z)~', $name) === 1; }
    public function offsetExists($localName): bool {
        __spl_path_arg('Phar::offsetExists', 'localName', (string) $localName);
        $this->__arc();
        return self::__exists((string) $localName, __phar_has($this->__file, (string) $localName), $this->__infoClass);
    }
    // $has: whether it is an entry, null for a directory of others.
    public static function __exists(string $name, ?bool $has, string $class): bool {
        if ($has) { return !self::__magic($name); }
        return $has === null && is_a($class, 'PharFileInfo', true);
    }
    public function offsetGet($localName): SplFileInfo {
        __spl_path_arg('Phar::offsetGet', 'localName', (string) $localName);
        $this->__arc();
        return self::__item($this->__file, (string) $localName, fn($name) => __phar_has($this->__file, $name) !== false, $this->__infoClass);
    }
    public static function __item(string $file, string $localName, Closure $has, string $class): SplFileInfo {
        $p = __phar_path($localName);
        if (is_string($p)) {
            throw new BadMethodCallException('Entry ' . $localName . ' does not exist, phar error: invalid path "' . explode("\0", $localName, 2)[0] . '" contains ' . $p);
        }
        $name = str_ends_with($p[0], '/') ? substr($p[0], 0, -1) : $p[0];
        if ($name === '' || !$has($name)) { throw new BadMethodCallException('Entry ' . $localName . ' does not exist'); }
        if ($localName === '.phar/stub.php') { throw new BadMethodCallException('Cannot get stub ".phar/stub.php" directly in phar "' . $file . '", use getStub'); }
        if ($localName === '.phar/alias.txt') { throw new BadMethodCallException('Cannot get alias ".phar/alias.txt" directly in phar "' . $file . '", use getAlias'); }
        if (self::__magic($localName)) { throw new BadMethodCallException('Cannot directly get any files or directories in magic ".phar" directory'); }
        return new ($class)('phar://' . $file . '/' . $localName);
    }
    public function offsetSet($localName, $value): void { $this->__arc(); $this->__readonly(); }
    public function offsetUnset($localName): void { $this->__arc(); $this->__readonly(); }
    final public static function mapPhar(?string $alias = null, int $offset = 0) { return __phar_mapphar($alias); }
    // The $_SERVER variables mungServer() named, and phar.c's mime types with
    // what is done to such a file (2: PHAR_MIME_OTHER, sent as it is).
    private static $__mung = [];
    private static $__mimes = ['phps' => ['text/html', self::PHPS], 'c' => ['text/plain', 2], 'cc' => ['text/plain', 2], 'cpp' => ['text/plain', 2], 'c++' => ['text/plain', 2], 'dtd' => ['text/plain', 2], 'h' => ['text/plain', 2], 'log' => ['text/plain', 2], 'rng' => ['text/plain', 2], 'txt' => ['text/plain', 2], 'xsd' => ['text/plain', 2], 'php' => ['', self::PHP], 'inc' => ['', self::PHP], 'avi' => ['video/avi', 2], 'bmp' => ['image/bmp', 2], 'css' => ['text/css', 2], 'gif' => ['image/gif', 2], 'htm' => ['text/html', 2], 'html' => ['text/html', 2], 'htmls' => ['text/html', 2], 'ico' => ['image/x-ico', 2], 'jpe' => ['image/jpeg', 2], 'jpg' => ['image/jpeg', 2], 'jpeg' => ['image/jpeg', 2], 'js' => ['application/x-javascript', 2], 'midi' => ['audio/midi', 2], 'mid' => ['audio/midi', 2], 'mod' => ['audio/mod', 2], 'mov' => ['movie/quicktime', 2], 'mp3' => ['audio/mp3', 2], 'mpg' => ['video/mpeg', 2], 'mpeg' => ['video/mpeg', 2], 'pdf' => ['application/pdf', 2], 'png' => ['image/png', 2], 'swf' => ['application/shockwave-flash', 2], 'tif' => ['image/tiff', 2], 'tiff' => ['image/tiff', 2], 'wav' => ['audio/wav', 2], 'xbm' => ['image/xbm', 2], 'xml' => ['text/xml', 2]];
    final public static function mungServer(array $variables): void {
        $list = ', expecting an array of any of these strings: PHP_SELF, REQUEST_URI, SCRIPT_FILENAME, SCRIPT_NAME';
        if (!$variables) { throw new PharException('No values passed to Phar::mungServer()' . $list); }
        if (count($variables) > 4) { throw new PharException('Too many values passed to Phar::mungServer()' . $list); }
        foreach ($variables as $name) {
            if (!is_string($name)) { throw new PharException('Non-string value passed to Phar::mungServer()' . $list); }
            if (!in_array($name, ['PHP_SELF', 'REQUEST_URI', 'SCRIPT_NAME', 'SCRIPT_FILENAME'], true)) { throw new PharException('Invalid value passed to Phar::mungServer()' . $list); }
            self::$__mung[$name] = true;
        }
    }
    final public static function webPhar(?string $alias = null, ?string $index = null, ?string $fileNotFoundScript = null, array $mimeTypes = [], ?callable $rewrite = null): void {
        __phar_mapphar($alias, 'Phar::webPhar');
        // the requested file
        $request = __phar_request();
        if ($request === null || !in_array($request[0], ['GET', 'POST', 'DELETE', 'HEAD', 'OPTIONS', 'PATCH', 'PUT'], true)) { return; }
        $file = $request[1];
        $base = substr($file, (int) strrpos('/' . $file, '/'));
        $web = !in_array(php_sapi_name(), ['cgi-fcgi', 'fpm-fcgi', 'cgi', 'litespeed'], true);
        if ($web) {
            $path = (string) ($_SERVER['REQUEST_URI'] ?? '');
            $at = strpos($path, $base);
            // (rewrite rules: no way to know)
            if ($at === false) { return; }
            $at += strlen($base);
            $entry = substr($path, $at);
            $script = substr($path, 0, $at);
        } else {
            $script = $_SERVER['SCRIPT_NAME'] ?? null;
            if (!is_string($script) || !str_contains($script, $base)) { return; }
            $entry = is_string($_SERVER['PATH_INFO'] ?? null) ? $_SERVER['PATH_INFO'] : '';
            $path = $script . $entry;
        }
        if ($rewrite) {
            try {
                $entry = $rewrite($entry);
            } catch (Exception|Error $e) {
                throw new PharException('phar error: rewrite callback must return a string or false', 0, $e);
            }
            if (is_bool($entry)) { self::__status('403 Access Denied', 'Access Denied', '403 - File Access Denied'); exit; }
            if (!is_string($entry)) { throw new PharException('phar error: rewrite callback must return a string or false'); }
        }
        $rest = '';
        if ($entry !== '') { [$entry, $rest] = self::__webEntry($file, $entry); }
        if ($entry === '' || $entry === '/') {
            // a direct request
            $entry = (string) $index === '' ? '/index.php' : ($index[0] === '/' ? $index : '/' . $index);
            if (self::__webFile($file, $entry) === null) {
                self::__notFound($file, $fileNotFoundScript);
            } else {
                header('HTTP/1.1 301 Moved Permanently', true, 301);
                $to = $web ? $script : $path;
                header('Location: ' . $to . (str_ends_with($to, '/') ? substr($entry, 1) : $entry));
            }
            exit;
        }
        $size = self::__webFile($file, $entry);
        if ($size === null) { self::__notFound($file, $fileNotFoundScript); exit; }
        $dot = strrpos($entry, '.');
        $ext = $dot === false ? null : substr($entry, $dot + 1);
        $mime = $ext === null ? null : ($mimeTypes[$ext] ?? null);
        if ($mime !== null || $ext !== null && array_key_exists($ext, $mimeTypes)) {
            if (is_int($mime)) {
                if ($mime !== self::PHP && $mime !== self::PHPS) { throw new PharException('Unknown mime type specifier used, only Phar::PHP, Phar::PHPS and a mime type string are allowed'); }
                $mime = ['', $mime];
            } elseif (is_string($mime)) {
                $mime = [$mime, 2];
            } else {
                throw new PharException('Unknown mime type specifier used (not a string or int), only Phar::PHP, Phar::PHPS and a mime type string are allowed');
            }
        } else {
            $mime = $ext === null ? ['text/plain', 2] : (self::$__mimes[$ext] ?? ['application/octet-stream', 2]);
        }
        $url = 'phar://' . $file . ($entry[0] === '/' ? '' : '/') . $entry;
        if ($mime[1] === self::PHPS) { highlight_file($url); exit; }
        if ($mime[1] === 2) {
            header('Content-type: ' . $mime[0]);
            header('Content-length: ' . $size);
            $why = __phar_send($file, __phar_path($entry)[0]);
            if ($why !== null) { throw new PharException($why); }
            exit;
        }
        self::__munge($file, $entry, $script, strlen($rest));
        self::__webRun($url);
    }
    // PHAR_MIME_PHP of phar_file_action: a file that has run already does not
    // run again, and webPhar() returns.
    private static function __webRun(string $url): void {
        if (in_array($url, get_included_files(), true)) { return; }
        __phar_leave();
        require $url;
        exit;
    }
    // phar_get_entry_info: the size of file $entry, null if there is none.
    private static function __webFile(string $file, string $entry, bool $security = false): ?int {
        if ($security && self::__magic($entry)) { return null; }
        $p = __phar_path($entry);
        return is_string($p) ? null : __phar_file_size($file, $p[0]);
    }
    // phar_postprocess_ru_web: /path/to/file.php/extra/stuff is file
    // /path/to/file.php with the PATH_INFO /extra/stuff.
    private static function __webEntry(string $file, string $entry): array {
        $name = $entry;
        while (__phar_has($file, substr($name, 1)) !== true) {
            $at = strrpos(substr($name, 1), '/');
            if ($at === false) { return [$entry, '']; }
            $name = substr($name, 0, $at + 1);
        }
        return [$name, substr($entry, strlen($name))];
    }
    private static function __status(string $status, string $title, string $heading): void {
        header('HTTP/1.0 ' . $status, true, (int) $status);
        echo "<html>\n <head>\n  <title>$title</title>\n </head>\n <body>\n  <h1>$heading</h1>\n </body>\n</html>";
    }
    private static function __notFound(string $file, ?string $script): void {
        if ((string) $script !== '' && self::__webFile($file, $script, true) !== null) {
            self::__webRun('phar://' . $file . ($script[0] === '/' ? '' : '/') . $script);
            return;
        }
        self::__status('404 Not Found', 'File Not Found', '404 - File Not Found');
    }
    // phar_mung_server_vars
    private static function __munge(string $file, string $entry, string $script, int $rest): void {
        $set = function (string $name, string $value) {
            $_SERVER['PHAR_' . $name] = $_SERVER[$name];
            $_SERVER[$name] = $value;
        };
        $after = function (string $name, string $prefix, ?int $length = null) use ($set) {
            $v = (string) ($_SERVER[$name] ?? '');
            if (strlen($v) > strlen($prefix) && str_starts_with($v, $prefix)) { $set($name, substr($v, strlen($prefix), $length)); }
        };
        $url = substr('phar://' . $file . $entry, 0, 4096);
        $after('PATH_INFO', $entry, $rest);
        if (isset($_SERVER['PATH_TRANSLATED'])) { $set('PATH_TRANSLATED', $url); }
        if (isset(self::$__mung['REQUEST_URI'])) { $after('REQUEST_URI', $script); }
        if (isset(self::$__mung['PHP_SELF'])) { $after('PHP_SELF', $script); }
        if (isset(self::$__mung['SCRIPT_NAME'], $_SERVER['SCRIPT_NAME'])) { $set('SCRIPT_NAME', $entry); }
        if (isset(self::$__mung['SCRIPT_FILENAME'], $_SERVER['SCRIPT_FILENAME'])) { $set('SCRIPT_FILENAME', $url); }
    }
    final public static function loadPhar(string $filename, ?string $alias = null) { return __phar_loadphar($filename, $alias); }
    final public static function running(bool $returnPhar = true) { return __phar_running($returnPhar); }
    // !PHAR_G(readonly): phar.readonly as zend_ini_parse_bool reads it.
    final public static function canWrite(): bool { $v = strtolower((string) ini_get('phar.readonly')); return !(in_array($v, ['true', 'yes', 'on'], true) || (int) $v !== 0); }
    final public static function canCompress(int $compression = 0) { return $compression === self::GZ || $compression === self::BZ2 || $compression === 0; }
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
        if (__phar_refs($file, 0) > 0) {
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
        return PharData::__toData('Phar::convertToData', $this->__file, __phar_entries($this->__file), $a['meta'], $a['format'], $a['compression'], $format, $compression, $extension);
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
    // The archive's file, and the entry: that of the archive itself if it is
    // a data archive, which then knows of this object ($__held).
    private $__arc = null; private $__x = null; private $__held = false;
    // Whether stat() finds an entry of the name.
    private $__named = false;
    public function __construct(string $filename) {
        if ($this->__x !== null) { throw new BadMethodCallException('Cannot call constructor twice'); }
        [$this->__arc, $name, $e] = __phar_entry($filename);
        if ($e === null) {
            $this->__x = ['name' => $name, 'dir' => true, 'mode' => 0777, 'temp' => true];
        } elseif (PharData::__format($this->__arc) !== null) {
            $this->__x = &PharData::__hold($this->__arc, $name);
            $this->__held = true;
            $this->__named = str_ends_with($filename, '/' . $name);
        } else {
            $this->__x = is_array($e)
                ? ['name' => $name, 'dir' => false, 'csize' => $e[0], 'crc' => $e[1], 'comp' => $e[2] & 0xF000, 'flags' => $e[2], 'meta' => $e[3]] + ($e[4] ? [] : ['unread' => true])
                : ['name' => $name, 'dir' => true, 'meta' => $e];
            $this->__held = true;
            __phar_refs($this->__arc, 1);
        }
        parent::__construct($filename);
    }
    public function __destruct() {
        if ($this->__held) {
            $this->__held = false;
            if (PharData::__isOpen($this->__arc)) { $this->__x['held']--; PharData::__release($this->__arc); } else { __phar_refs($this->__arc, -1); }
        }
        unset($this->__x);
        $this->__x = null;
    }
    private function __init(): void {
        if ($this->__x === null) { throw new BadMethodCallException('Cannot call method on an uninitialized PharFileInfo object'); }
    }
    public function getContent(): string {
        $this->__init();
        $e = &$this->__x;
        if ($e['dir']) {
            throw new BadMethodCallException('phar error: Cannot retrieve contents, "' . $e['name'] . '" in phar "' . $this->__arc . '" is a directory');
        }
        if (isset($e['lost'])) { throw new BadMethodCallException('phar error: Cannot retrieve contents of "' . $e['name'] . '" in phar "' . $this->__arc . '"'); }
        $c = PharData::__isOpen($this->__arc)
            ? __phardata_read(PharData::__target($this->__arc, $e) ?? $e, $this->__arc, 'PharFileInfo::getContent', false)
            : __phar_content($this->__arc, $e['name'], 'PharFileInfo::getContent');
        if (is_array($c)) {
            if (($e['comp'] ?? 0) && str_contains($c[0], '(crc32 mismatch ')) { $e['tried'] = true; }
            throw new BadMethodCallException('phar error: Cannot retrieve contents, "' . $e['name'] . '" in phar "' . $this->__arc . '": ' . $c[0]);
        }
        // (the crc32 of a compressed entry is checked as it is read)
        if ($e['comp'] ?? 0) { unset($e['unread']); }
        return $c;
    }
    // Refuses a change of an entry of an executable archive; php says $why.
    private function __writable(string $why, string $class = 'BadMethodCallException'): void {
        if (PharData::__format($this->__arc) !== null) { return; }
        if (Phar::canWrite()) { throw new UnexpectedValueException('phar error: writing "' . $this->__arc . '" is not supported'); }
        throw new $class($why);
    }
    private function __change(string $method, array $set): void {
        foreach ($set as $k => $v) { $this->__x[$k] = $v; }
        $this->__x['new'] = true;
        PharData::__flushFile($this->__arc, 'PharFileInfo::' . $method);
    }
    public function chmod(int $perms): void {
        $this->__init();
        if (isset($this->__x['temp'])) { throw new BadMethodCallException('Phar entry "' . $this->__x['name'] . '" is a temporary directory (not an actual entry in the archive), cannot chmod'); }
        $this->__writable('Cannot modify permissions for file "' . $this->__x['name'] . '" in phar "' . $this->__arc . '", write operations are prohibited', 'PharException');
        $this->__change('chmod', ['mode' => $perms & 0777]);
    }
    public function setMetadata(mixed $metadata): void {
        $this->__init();
        $this->__writable('Write operations disabled by the php.ini setting phar.readonly');
        if (isset($this->__x['temp'])) { throw new BadMethodCallException('Phar entry is a temporary directory (not an actual entry in the archive), cannot set metadata'); }
        $this->__change('setMetadata', ['meta' => serialize($metadata)]);
    }
    public function delMetadata(): true {
        $this->__init();
        $this->__writable('Write operations disabled by the php.ini setting phar.readonly');
        if (isset($this->__x['temp'])) { throw new BadMethodCallException('Phar entry is a temporary directory (not an actual entry in the archive), cannot delete metadata'); }
        if ($this->hasMetadata()) { $this->__change('delMetadata', ['meta' => '']); }
        return true;
    }
    public function compress(int $compression): true {
        $this->__init();
        if ((PharData::__format($this->__arc) ?? __phar_info($this->__arc)['format']) === Phar::TAR && !isset($this->__x['temp'])) {
            throw new BadMethodCallException('Cannot compress with Gzip compression, not possible with tar-based phar archives');
        }
        if ($this->__x['dir']) { throw new BadMethodCallException('Phar entry is a directory, cannot set compression'); }
        $this->__writable('Phar is readonly, cannot change compression');
        if (isset($this->__x['gone'])) { throw new BadMethodCallException('Cannot compress deleted file'); }
        if ($compression !== Phar::GZ && $compression !== Phar::BZ2) { throw new BadMethodCallException('Unknown compression type specified'); }
        $comp = $this->__x['comp'] ?? 0;
        if ($comp === $compression) { return true; }
        if ($comp && is_array($c = __phardata_read($this->__x, $this->__arc, 'PharFileInfo::compress', true))) {
            [$from, $to] = $compression === Phar::GZ ? ['bzip2', 'gzip'] : ['gzip', 'bzip2'];
            throw new BadMethodCallException('phar error: Cannot decompress ' . $from . '-compressed file "' . $this->__x['name'] . '" in phar "' . $this->__arc . '" in order to compress with ' . $to . ': ' . $c[0]);
        }
        $this->__change('compress', ['comp' => $compression]);
        return true;
    }
    public function decompress(): true {
        $this->__init();
        if ($this->__x['dir']) { throw new BadMethodCallException('Phar entry is a directory, cannot set compression'); }
        if (!($this->__x['comp'] ?? 0)) { return true; }
        $this->__writable('Phar is readonly, cannot decompress');
        if (isset($this->__x['gone'])) { throw new BadMethodCallException('Cannot compress deleted file'); }
        if (is_array($c = __phardata_read($this->__x, $this->__arc, 'PharFileInfo::decompress', true))) {
            throw new BadMethodCallException('Phar error: Cannot decompress ' . ($this->__x['comp'] & Phar::GZ ? 'gzip' : 'bz2') . '-compressed file "' . $this->__x['name'] . '" in phar "' . $this->__arc . '": ' . $c[0]);
        }
        $this->__change('decompress', ['comp' => 0]);
        return true;
    }
    public function isDir(): bool { return $this->__named ? $this->__x['dir'] : parent::isDir(); }
    public function isFile(): bool { return $this->__named ? !$this->__x['dir'] : parent::isFile(); }
    public function isLink(): bool { return $this->__named ? false : parent::isLink(); }
    public function isReadable(): bool { return $this->__named || parent::isReadable(); }
    public function isWritable(): bool { return $this->__named || parent::isWritable(); }
    public function getSize(): int|false { return $this->__named ? $this->__x['size'] : parent::getSize(); }
    public function getMTime(): int|false { return $this->__named ? $this->__x['mtime'] : parent::getMTime(); }
    public function getCTime(): int|false { return $this->__named ? $this->__x['mtime'] : parent::getCTime(); }
    public function getATime(): int|false { return $this->__named ? $this->__x['mtime'] : parent::getATime(); }
    public function getPerms(): int|false { return $this->__named ? ($this->__x['dir'] ? 040000 : 0100000) | $this->__x['mode'] : parent::getPerms(); }
    public function getType(): string|false { return $this->__named ? ($this->__x['dir'] ? 'dir' : 'file') : parent::getType(); }
    public function getCompressedSize(): int { $this->__init(); return $this->__x['csize'] ?? 0; }
    public function getCRC32(): int {
        $this->__init();
        if ($this->__x['dir']) { throw new BadMethodCallException('Phar entry is a directory, does not have a CRC'); }
        if (isset($this->__x['unread'])) { throw new BadMethodCallException('Phar entry was not CRC checked'); }
        // (what php keeps for an entry of a tar is the header's checksum)
        return $this->__x['sum'] ?? $this->__x['crc'];
    }
    public function isCRCChecked(): bool { $this->__init(); return !isset($this->__x['unread']); }
    public function getPharFlags(): int { $this->__init(); return ($this->__x['flags'] ?? 0) & ~0xF1FF; }
    public function isCompressed(?int $compression = null): bool {
        $this->__init();
        $f = $this->__x['comp'] ?? 0;
        return match ($compression) {
            null, 9021976 => $f !== 0,
            Phar::GZ, Phar::BZ2 => ($f & $compression) !== 0,
            default => throw new BadMethodCallException('Unknown compression type specified'),
        };
    }
    public function hasMetadata(): bool { $this->__init(); return ($this->__x['meta'] ?? '') !== ''; }
    public function getMetadata(array $unserializeOptions = []): mixed { return $this->hasMetadata() ? __phar_unserialize($this->__x['meta'], $unserializeOptions, 'PharFileInfo::getMetadata') : null; }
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
        $this->__flags = $flags; $this->__path = ''; $this->__infoClass = 'PharFileInfo';
        $r = __phardata_open($filename, self::$__open, $alias);
        if (is_string($r)) {
            throw new UnexpectedValueException($r);
        }
        $this->__file = $r['file'];
        self::__load($r, $format);
        $open = &self::$__open[$this->__file];
        __phar_refs($this->__file, 1);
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
        // (another one took their alias)
        foreach ($r['closed'] as $other) { unset(self::$__open[$other]); }
        if (isset(self::$__open[$file])) { return; }
        $zip = $r['meta'] ?? null;
        if (!isset($r['entries'])) {
            // a new one: phar_open_or_create_filename goes by the extension
            $ext = strstr(ltrim(basename($file), '.'), '.');
            if ($format === Phar::ZIP || str_starts_with((string) strstr((string) $ext, 'z'), 'zip')) { $zip = ''; }
        }
        $ents = [];
        foreach ($r['entries'] ?? [] as $e) { $ents[$e['name']] = $e; }
        $alias = $r['alias'] ?? (isset($r['entries']) ? $file : null);
        if ($zip === null) {
            // phar_tar_process_metadata
            foreach ($ents as $name => $e) {
                if (str_starts_with((string) $name, '.phar/.metadata/') && str_ends_with($name, '/.metadata.bin')) {
                    $of = substr($name, 16, -14);
                    $ents[$name]['of'] = self::__text($file, $e);
                    if (isset($ents[$of])) { $ents[$of]['meta'] = $ents[$name]['of']; }
                }
            }
        }
        self::$__open[$file] = ['ents' => $ents, 'dirs' => null, 'comp' => $r['comp'] ?? 0, 'sig' => $r['signature'] ?? null, 'zip' => $zip, 'buf' => false, 'mod' => false, 'alias' => $alias, 'version' => isset($r['entries']) ? '' : '1.1.1'];
    }
    // Phar::TAR or Phar::ZIP for a data archive, null for any other file.
    public static function __format(string $file): ?int {
        if (!isset(self::$__open[$file])) {
            if (!(__phar_info($file)['data'] ?? false)) { return null; }
            $r = __phardata_open($file, self::$__open, null);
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
    public static function __isOpen(string $file): bool { return isset(self::$__open[$file]); }
    public static function __close(string $file): void { unset(self::$__open[$file]); }
    // The entry $name, for a PharFileInfo.
    public static function &__hold(string $file, string $name): array {
        $e = &self::$__open[$file]['ents'][$name];
        $e['held'] = ($e['held'] ?? 0) + 1;
        __phar_refs($file, 1);
        return $e;
    }
    // What the entry $e holds, as far as it can be read.
    private static function __text(string $file, ?array $e): string {
        $c = $e === null ? '' : __phardata_read($e, $file, '', false);
        return is_string($c) ? $c : '';
    }
    public function __destruct() {
        $file = $this->__file;
        if ($file === null || !isset(self::$__open[$file])) { return; }
        $this->__file = null;
        self::__release($file);
    }
    // phar_archive_delref: an archive without entries is forgotten, and so
    // is one that is compressed as a whole and has no alias (a converted one).
    public static function __release(string $file): void {
        if (__phar_refs($file, -1) !== 0) { return; }
        $open = &self::$__open[$file];
        if ($open['ents'] && ($open['comp'] === 0 || $open['alias'] !== null)) { return; }
        __phar_forget($file);
        unset(self::$__open[$file]);
    }
    private static function __magic(string $name): bool { return Phar::__magic($name); }
    private function __listTop(): void {
        $dir = rtrim($this->__base, '/');
        $this->__entries = self::__magic($dir) ? [] : array_map('strval', array_keys($this->__dirs()[$dir] ?? []));
        if ($dir === '') { $this->__entries = array_values(array_filter($this->__entries, fn($name) => !self::__magic($name))); }
        sort($this->__entries, SORT_STRING);
        $this->__pos = 0;
    }
    private function __flush(string $method, string $class = 'PharException'): void { self::__flushFile($this->__file, 'PharData::' . $method, $class); }
    public static function __flushFile(string $file, string $method, string $class = 'PharException'): void {
        $open = &self::$__open[$file];
        $open['mod'] = $open['buf'];
        $open['dirs'] = null;
        if ($open['zip'] === null) { self::__tarMetadata($file, $open['ents']); }
        // (one that was deleted stays while there is an object of it)
        foreach ($open['ents'] as $name => $e) {
            if (isset($e['gone']) && ($e['held'] ?? 0) < 1) { unset($open['ents'][$name]); }
        }
        // (nothing is written of a new archive without entries)
        if (!$open['ents'] && !file_exists($file)) { return; }
        // (stopBuffering() writes the file)
        $r = __phardata_save($file, $open['ents'], $open['comp'], $open['sig'][0] ?? 0, $method, self::$__key, $open['zip'], $open['buf']);
        if (is_string($r)) { throw new $class($r); }
        [$open['sig'], $ents] = $r;
        foreach ($ents as $name => $e) { $open['ents'][$name] = $e; }
    }
    // phar_tar_setupmetadata: an entry's metadata is an entry of its own.
    private static function __tarMetadata(string $file, array &$ents): void {
        foreach ($ents as $name => $e) {
            $name = (string) $name;
            if (str_starts_with($name, '.phar/.metadata')) {
                // (phar_tar_setmetadata gives it the archive's metadata as its own)
                if ($name === '.phar/.metadata.bin') { $ents[$name]['meta'] = self::__text($file, $e); }
                if (str_starts_with($name, '.phar/.metadata/') && str_ends_with($name, '/.metadata.bin') && !isset($ents[substr($name, 16, -14)])) { unset($ents[$name]); }
                continue;
            }
            if (!isset($e['new'])) { continue; }
            $at = '.phar/.metadata/' . $name . '/.metadata.bin';
            $meta = $e['meta'] ?? '';
            if ($meta === '') {
                unset($ents[$at]);
            } elseif (($ents[$at]['of'] ?? null) !== $meta) {
                $ents[$at] = ['meta' => $meta, 'of' => $meta] + self::__file($at, $meta, $ents[$at]['mtime'] ?? 0, $ents[$at]['mode'] ?? 0);
            }
        }
    }
    // A new entry for a file.
    private static function __file(string $name, string $content, int $mtime, int $mode): array {
        return ['name' => $name, 'dir' => false, 'content' => $content, 'size' => strlen($content), 'csize' => strlen($content), 'mtime' => $mtime, 'mode' => $mode, 'new' => true];
    }
    // The entry of that very name, or the directory other entries are in.
    private function __find(string $name): ?array {
        $e = $this->__ents[$name] ?? null;
        if ($e !== null && !isset($e['gone'])) { return $e; }
        return $e === null && $this->__isParent($name) ? ['name' => $name, 'dir' => true] : null;
    }
    // Whether $name is one of the archive's virtual_dirs.
    private function __isParent(string $name): bool { return $name !== '' && isset($this->__dirs()[$name]); }
    // What is in the directories that entries are in, by name.
    private function __dirs(): array {
        $dirs = &self::$__open[$this->__file]['dirs'];
        if ($dirs === null) {
            $dirs = ['' => []];
            foreach ($this->__ents as $name => $_) {
                $name = (string) $name;
                do {
                    $at = strrpos($name, '/');
                    if ($at === 0) { break; }
                    $dir = $at ? substr($name, 0, $at) : '';
                    $known = isset($dirs[$dir]);
                    $child = explode("\0", $at ? substr($name, $at + 1) : $name, 2)[0];
                    $dirs[$dir] ??= [];
                    if ($child !== '' && $child !== '.' && $child !== '..') { $dirs[$dir][$child] = true; }
                    $name = $dir;
                } while (!$known && $dir !== '');
            }
        }
        return $dirs;
    }
    // phar_get_link_source: the entry the link $e leads to.
    public static function __target(string $file, array $e): ?array {
        $ents = self::$__open[$file]['ents'];
        for ($i = 0; isset($e['link']); $i++) {
            $link = $e['link'];
            $dir = strrpos((string) $e['name'], '/');
            $at = match (true) {
                str_starts_with($link, '/') => substr($link, 1),
                $dir !== false => substr($e['name'], 0, $dir) . '/' . $link,
                default => $link,
            };
            $e = $ents[$link] ?? $ents[$at] ?? null;
            if ($e === null || $i > count($ents)) { return null; }
        }
        return $e;
    }
    // php parses $mode and ignores it.
    public function count(int $mode = COUNT_NORMAL): int { return count($this->__ents); }
    public function offsetExists($localName): bool {
        __spl_path_arg('PharData::offsetExists', 'localName', (string) $localName);
        $e = $this->__ents[$localName] ?? null;
        $has = $e !== null ? !isset($e['gone']) : ($this->__isParent((string) $localName) ? null : false);
        return Phar::__exists((string) $localName, $has, $this->__infoClass);
    }
    public function offsetGet($localName): SplFileInfo {
        __spl_path_arg('PharData::offsetGet', 'localName', (string) $localName);
        return Phar::__item($this->__file, (string) $localName, fn($name) => $this->__find($name) !== null, $this->__infoClass);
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
        if (isset($this->__ents[$localName]) && !isset($this->__ents[$localName]['gone'])) {
            $this->__ents[$localName]['gone'] = true;
            $this->__flush('offsetUnset');
        }
    }
    public function delete(string $localName): true {
        __spl_path_arg('PharData::delete', 'localName', $localName);
        if (!isset($this->__ents[$localName])) { throw new BadMethodCallException('Entry ' . $localName . ' does not exist and cannot be deleted'); }
        if (isset($this->__ents[$localName]['gone'])) { return true; }
        $this->__ents[$localName]['gone'] = true;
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
        if (isset($this->__ents[$name]) && ($this->__ents[$name]['dir'] !== $dir || isset($this->__ents[$name]['gone']))) {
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
        $old = $this->__ents[$name] ?? [];
        // (what there is of an entry already keeps its time and its metadata)
        $this->__ents[$name] = self::__file($name, $content, $old['mtime'] ?? time(), $mode) + array_intersect_key($old, ['meta' => 0, 'held' => 0]);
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
            $this->__ents[$d] = ['name' => $d, 'dir' => true, 'size' => 0, 'csize' => 0, 'mtime' => time(), 'mode' => 0777, 'new' => true];
        }
        $this->__flush('addEmptyDir');
    }
    public function buildFromIterator(Traversable $iterator, ?string $baseDirectory = null): array {
        return $this->__build('buildFromIterator', $iterator, (string) $baseDirectory);
    }
    private function __build(string $method, Traversable $iterator, string $baseDirectory): array {
        $map = [];
        try {
            $this->__addAll($method, $iterator, $baseDirectory, $map);
        } catch (Throwable $e) {
            // (php has closed the file that their contents are in)
            foreach ($map as $local => $_) { $this->__ents[rtrim(__phar_path((string) $local)[0], '/')]['lost'] = true; }
            __phardata_sync($this->__file, $this->__ents, $this->__zip !== null);
            throw $e;
        }
        // (php reads what was lost from the new file now, whatever is there)
        foreach ($this->__ents as $name => $e) { unset($this->__ents[$name]['lost']); }
        $this->__flush($method);
        return $map;
    }
    // phar_build, for every value of the iterator
    private function __addAll(string $method, Traversable $iterator, string $baseDirectory, array &$map): void {
        $based = $baseDirectory !== '';
        // (expand_filepath)
        if ($based) { $baseDirectory = __phar_expand($baseDirectory); }
        foreach ($iterator as $key => $value) {
            if ($value instanceof SplFileInfo) {
                if (!$based) {
                    throw new BadMethodCallException('Iterator ' . get_class($iterator) . ' returns an SplFileInfo object, so base directory must be specified');
                }
                if ($value->isDir()) { continue; }
                $fname = __phar_expand($value->getPathname());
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
    }
    public function buildFromDirectory(string $directory, string $pattern = ''): array {
        try {
            $it = new RecursiveDirectoryIterator($directory, FilesystemIterator::SKIP_DOTS | FilesystemIterator::UNIX_PATHS);
        } catch (UnexpectedValueException $e) {
            throw new UnexpectedValueException(preg_replace('~^PharData::buildFromDirectory~', 'RecursiveDirectoryIterator::__construct', $e->getMessage()));
        }
        $it = new RecursiveIteratorIterator($it);
        if ($pattern !== '') { $it = new RegexIterator($it, $pattern); }
        return $this->__build('buildFromDirectory', $it, $directory);
    }
    // phar_rename_archive and phar_convert_to_other: a data archive with the
    // entries $ents, in $format, next to $file.
    private static function __convert(string $method, string $file, array $ents, string $meta, bool $fromZip, int $format, int $comp, ?string $ext): PharData {
        $new = [];
        foreach ($ents as $name => $e) {
            $why = $e['dir'] || isset($e['link']) ? null : (__phardata_read($e, $file, $method, true)[0] ?? null);
            if ($fromZip && $e['dir']) {
                // (php takes a directory for a file here, and its name for
                // another one)
                $why = 'phar error: internal corruption of zip-based phar "' . $file . '" (local header of file "' . $name . '" does not match central directory)';
            }
            if ($why !== null) { throw new UnexpectedValueException('Cannot convert phar archive "' . $file . '", unable to open entry "' . $name . '" contents: ' . $why); }
            unset($e['type']);
            if ($format === Phar::TAR) { unset($e['comp']); }
            $new[$name] = ['again' => true, 'new' => true] + $e;
        }
        $ents = $new;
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
            $ents['.phar/.metadata.bin'] = self::__file('.phar/.metadata.bin', $meta, 0, 0);
        }
        $state = ['ents' => $ents, 'dirs' => null, 'comp' => $comp, 'sig' => null, 'zip' => $format === Phar::ZIP ? $meta : null, 'buf' => false, 'mod' => false, 'alias' => null, 'version' => ''];
        if (isset(self::$__open[$new])) {
            // (its objects refer to these)
            foreach ($state as $k => $v) { self::$__open[$new][$k] = $v; }
        } else {
            self::$__open[$new] = $state;
        }
        try {
            self::__flushFile($new, $method, 'BadMethodCallException');
        } catch (BadMethodCallException $e) {
            unset(self::$__open[$new]);
            throw $e;
        }
        return new PharData($new);
    }
    private function __meta(): string { return $this->__zip ?? self::__text($this->__file, $this->__ents['.phar/.metadata.bin'] ?? null); }
    public function compress(int $compression, ?string $extension = null): ?PharData {
        if ($this->__zip !== null) { throw new UnexpectedValueException('Cannot compress zip-based archives with whole-archive compression'); }
        if (!in_array($compression, [0, Phar::GZ, Phar::BZ2], true)) { throw new BadMethodCallException('Unknown compression specified, please pass one of Phar::GZ or Phar::BZ2'); }
        return self::__convert('PharData::compress', $this->__file, $this->__ents, $this->__meta(), false, Phar::TAR, $compression, $extension);
    }
    public function decompress(?string $extension = null): ?PharData {
        if ($this->__zip !== null) { throw new UnexpectedValueException('Cannot decompress zip-based archives with whole-archive compression'); }
        return self::__convert('PharData::decompress', $this->__file, $this->__ents, $this->__meta(), false, Phar::TAR, 0, $extension);
    }
    public function convertToData(?int $format = null, ?int $compression = null, ?string $extension = null): ?PharData {
        return self::__toData('PharData::convertToData', $this->__file, $this->__ents, $this->__meta(), $this->__zip === null ? Phar::TAR : Phar::ZIP, $this->__comp, $format, $compression, $extension);
    }
    public static function __toData(string $method, string $file, array $ents, string $meta, int $from, int $comp, ?int $format, ?int $compression, ?string $ext): PharData {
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
        return self::__convert($method, $file, $named, $meta, $from === Phar::ZIP, $format, $comp, $ext);
    }
    public function convertToExecutable(?int $format = null, ?int $compression = null, ?string $extension = null): ?Phar {
        throw new UnexpectedValueException(Phar::canWrite() ? 'phar error: writing "' . $this->__file . '" as an executable archive is not supported' : 'Cannot write out executable phar archive, phar is read-only');
    }
    private function __compressAll(int $comp, string $method): void {
        foreach ($this->__ents as $name => $e) {
            if ($e['dir'] || isset($e['gone']) || ($e['comp'] ?? 0) === $comp) { continue; }
            $this->__ents[$name]['comp'] = $comp;
            $this->__ents[$name]['new'] = true;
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
        if (!isset($this->__ents[$from]) || isset($this->__ents[$from]['gone'])) { $refuse('file does not exist in'); }
        if (isset($this->__ents[$to]) && !isset($this->__ents[$to]['gone'])) { $refuse('file must not already exist in phar'); }
        $p = __phar_path($to);
        if (is_string($p)) {
            throw new UnexpectedValueException('file "' . $to . '" contains invalid characters ' . $p . ', cannot be copied from "' . $from . '" in phar ' . $this->__file);
        }
        if (!isset($this->__ents[$to])) {
            $new = ['name' => $to] + $this->__ents[$from];
            unset($new['held']);
            $this->__ents[$to] = $new;
        }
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
        if (strlen($directory) >= PHP_MAXPATHLEN) { throw new InvalidArgumentException('Cannot extract to "' . substr($directory, 0, 50) . '...", destination directory is too long for filesystem'); }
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
                $why = self::__extract($method, $file, $ents[$name], $directory, $overwrite);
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
    private static function __extract(string $method, string $file, array $e, string $directory, bool $overwrite): ?string {
        $name = (string) $e['name'];
        if (self::__magic($name)) { return null; }
        $name = explode("\0", $name, 2)[0];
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
        $full = $directory . '/' . implode('/', $parts);
        if (strlen($full) >= PHP_MAXPATHLEN) { return 'Cannot extract "' . $short . '" to "' . substr($full, 0, 50) . '...", extracted filename is too long for filesystem'; }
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
        if ($url) {
            $why = __phardata_read($e, $file, $method, false);
            if (is_string($why)) { $why = file_put_contents($full, $why) === false ? false : (@chmod($full, $e['mode']) ?: null); }
        } else {
            $why = __phardata_extract($full, $e, $file, $method);
        }
        if (is_array($why)) { return 'Cannot extract "' . $name . '" to "' . $full . '", unable to open internal file pointer: ' . $why[0]; }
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
        return new ($this->__infoClass)('phar://' . $this->__file . '/' . $this->__base . $this->getFilename());
    }
    public function valid(): bool { return $this->__pos < count($this->__entries); }
    public function getMetadata(array $unserializeOptions = []): mixed { return $this->hasMetadata() ? __phar_unserialize($this->__meta(), $unserializeOptions, 'PharData::getMetadata') : null; }
    public function hasMetadata(): bool { return $this->__meta() !== ''; }
    public function setMetadata(mixed $metadata): void {
        $meta = serialize($metadata);
        if ($this->__zip !== null) {
            $this->__zip = $meta;
        } else {
            $this->__ents['.phar/.metadata.bin'] = self::__file('.phar/.metadata.bin', $meta, 0, 0);
        }
        $this->__flush('setMetadata');
    }
    public function delMetadata(): true {
        if ($this->hasMetadata()) {
            if ($this->__zip !== null) { $this->__zip = ''; } else { $this->__ents['.phar/.metadata.bin'] = self::__file('.phar/.metadata.bin', '', 0, 0); }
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
    public function getStub(): string { return self::__text($this->__file, $this->__ents['.phar/stub.php'] ?? null); }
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
