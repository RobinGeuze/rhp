<?php
// stream_is_local() of an open stream, and get_headers() with any wrapper.
class U
{
    public $context;
    function stream_open($path, $mode, $options, &$opened)
    {
        echo "  open $path $mode $options\n";
        return !str_contains($path, 'fail');
    }
    function stream_read($n)
    {
        return '';
    }
    function stream_eof()
    {
        return true;
    }
}
stream_wrapper_register('remote', 'U', STREAM_IS_URL);
stream_wrapper_register('local', 'U');
set_error_handler(function ($no, $msg) {
    echo "  [$no] $msg\n";
    return true;
});
foreach (['remote://x', 'local://x', 'data:,x', 'php://memory', 'php://temp', __FILE__, 'compress.zlib://' . __FILE__] as $url) {
    echo basename($url), "\n";
    var_dump(stream_is_local($url), stream_is_local(fopen($url, 'r')));
}
var_dump(stream_is_local(popen('true', 'r')));
foreach (['remote://x', 'remote://fail', 'local://x', 'data:,x', 'data:bad', 'ftp://127.0.0.1:1/x', 'http://127.0.0.1:1/', 'foo://x', 'php://memory', ''] as $url) {
    echo "get_headers($url)\n";
    try {
        var_dump(get_headers($url));
    } catch (Error $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
