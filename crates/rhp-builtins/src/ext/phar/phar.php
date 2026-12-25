    const int BZ2 = 8192;
    const int GZ = 4096;
    const int NONE = 0;
    const int PHAR = 1;
    const int TAR = 2;
    const int ZIP = 3;
    const int COMPRESSED = 61440;
    const int PHP = 0;
    const int PHPS = 1;
    const int MD5 = 1;
    const int OPENSSL = 16;
    const int OPENSSL_SHA256 = 17;
    const int OPENSSL_SHA512 = 18;
    const int SHA1 = 2;
    const int SHA256 = 3;
    const int SHA512 = 4;
    public function __construct(string $filename, int $flags = FilesystemIterator::SKIP_DOTS | FilesystemIterator::UNIX_PATHS, ?string $alias = null) {
        $this->__init($filename, $flags, $alias, 0);
    }
    public function compress(int $compression, ?string $extension = null): ?Phar { return self::__converted($this->__do('compress', $compression, $extension)); }
    public function decompress(?string $extension = null): ?Phar { return self::__converted($this->__do('decompress', $extension)); }
    public function setAlias(string $alias): true { return $this->__do('setAlias', $alias); }
    public function setDefaultStub(?string $index = null, ?string $webIndex = null): true { return $this->__setDefaultStub($index, $webIndex); }
    // The $_SERVER variables mungServer() named, and phar.c's mime types with
    // what is done to such a file (2: PHAR_MIME_OTHER, sent as it is).
    private static $__mung = [];
    private static $__mimes = ['phps' => ['text/html', self::PHPS], 'c' => ['text/plain', 2], 'cc' => ['text/plain', 2], 'cpp' => ['text/plain', 2], 'c++' => ['text/plain', 2], 'dtd' => ['text/plain', 2], 'h' => ['text/plain', 2], 'log' => ['text/plain', 2], 'rng' => ['text/plain', 2], 'txt' => ['text/plain', 2], 'xsd' => ['text/plain', 2], 'php' => ['', self::PHP], 'inc' => ['', self::PHP], 'avi' => ['video/avi', 2], 'bmp' => ['image/bmp', 2], 'css' => ['text/css', 2], 'gif' => ['image/gif', 2], 'htm' => ['text/html', 2], 'html' => ['text/html', 2], 'htmls' => ['text/html', 2], 'ico' => ['image/x-ico', 2], 'jpe' => ['image/jpeg', 2], 'jpg' => ['image/jpeg', 2], 'jpeg' => ['image/jpeg', 2], 'js' => ['application/x-javascript', 2], 'midi' => ['audio/midi', 2], 'mid' => ['audio/midi', 2], 'mod' => ['audio/mod', 2], 'mov' => ['movie/quicktime', 2], 'mp3' => ['audio/mp3', 2], 'mpg' => ['video/mpeg', 2], 'mpeg' => ['video/mpeg', 2], 'pdf' => ['application/pdf', 2], 'png' => ['image/png', 2], 'swf' => ['application/shockwave-flash', 2], 'tif' => ['image/tiff', 2], 'tiff' => ['image/tiff', 2], 'wav' => ['audio/wav', 2], 'xbm' => ['image/xbm', 2], 'xml' => ['text/xml', 2]];
    public static function __mungServer(array $variables): void {
        $list = ', expecting an array of any of these strings: PHP_SELF, REQUEST_URI, SCRIPT_FILENAME, SCRIPT_NAME';
        if (!$variables) { throw new PharException('No values passed to Phar::mungServer()' . $list); }
        if (count($variables) > 4) { throw new PharException('Too many values passed to Phar::mungServer()' . $list); }
        foreach ($variables as $name) {
            if (!is_string($name)) { throw new PharException('Non-string value passed to Phar::mungServer()' . $list); }
            if (!in_array($name, ['PHP_SELF', 'REQUEST_URI', 'SCRIPT_NAME', 'SCRIPT_FILENAME'], true)) { throw new PharException('Invalid value passed to Phar::mungServer()' . $list); }
            self::$__mung[$name] = true;
        }
    }
    public static function __web(string $class, ?string $alias, ?string $index, ?string $fileNotFoundScript, array $mimeTypes, ?callable $rewrite): void {
        __phar_static($class, 'webPhar', $alias);
        // the requested file
        $request = __phar_static(self::class, 'request');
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
            // (the environment if variables_order leaves $_SERVER out)
            $server = $_SERVER ?: ['SCRIPT_NAME' => getenv('SCRIPT_NAME'), 'PATH_INFO' => getenv('PATH_INFO')];
            $script = $server['SCRIPT_NAME'] ?? null;
            if (!is_string($script) || !str_contains($script, $base)) { return; }
            $entry = is_string($server['PATH_INFO'] ?? null) ? $server['PATH_INFO'] : '';
            $path = $script . $entry;
            if (!$_SERVER) { $script = strstr($script, $base, true) . $base; }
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
            __phar_static(self::class, 'send', $file, $entry);
            exit;
        }
        self::__munge($file, $entry, $script, strlen($rest));
        self::__webRun($url);
    }
    // PHAR_MIME_PHP of phar_file_action: a file that has run already does not
    // run again, and webPhar() returns.
    private static function __webRun(string $url): void {
        if (in_array($url, get_included_files(), true)) { return; }
        __phar_static(self::class, 'leave');
        require $url;
        exit;
    }
    // phar_get_entry_info: the size of file $entry, null if there is none.
    private static function __webFile(string $file, string $entry, bool $security = false): ?int {
        return __phar_static(self::class, 'size', $file, $entry, $security);
    }
    // phar_postprocess_ru_web: /path/to/file.php/extra/stuff is file
    // /path/to/file.php with the PATH_INFO /extra/stuff.
    private static function __webEntry(string $file, string $entry): array {
        $name = $entry;
        while (!__phar_static(self::class, 'has', $file, substr($name, 1))) {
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
