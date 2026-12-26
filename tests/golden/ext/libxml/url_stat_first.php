<?php
// libxml's loaders ask the wrapper's url_stat() quietly first, and do not
// open what it does not find.
class V
{
    public $context;
    private $done = false;
    function url_stat($path, $flags)
    {
        echo "  url_stat $path $flags\n";
        return str_contains($path, 'yes') ? ['size' => 4, 'mode' => 0100644] : false;
    }
    function stream_open($path, $mode, $options, &$opened)
    {
        echo "  stream_open $path\n";
        return true;
    }
    function stream_read($n)
    {
        if ($this->done) {
            return '';
        }
        $this->done = true;
        return '<r/>';
    }
    function stream_eof()
    {
        return $this->done;
    }
    function stream_stat()
    {
        return [];
    }
}
class NoStat
{
    public $context;
}
stream_wrapper_register('vfs', 'V');
stream_wrapper_register('nostat', 'NoStat');
set_error_handler(function ($no, $msg) {
    // (not libxml2's own messages, which vary)
    if (preg_match('/open stream|phar error|not implemented/', $msg)) {
        echo "  [$no] $msg\n";
    }
    return true;
});
$paths = ['vfs://no.xml', 'vfs://yes.xml', 'nostat://x', 'phar://' . __DIR__ . '/none.phar/x'];
foreach ($paths as $path) {
    echo str_replace(__DIR__, 'DIR', $path), "\n";
    ob_start(fn($s) => str_replace(__DIR__, 'DIR', $s));
    var_dump((new DOMDocument)->load($path));
    var_dump(simplexml_load_file($path) !== false);
    $d = new DOMDocument;
    $d->loadXML('<r/>');
    var_dump($d->schemaValidate($path));
    try {
        var_dump(get_class(Dom\XMLDocument::createFromFile($path)));
    } catch (Exception $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
    libxml_clear_errors();
    ob_end_flush();
}
