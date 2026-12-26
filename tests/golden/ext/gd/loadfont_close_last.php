<?php
// imageloadfont() warns before it closes the stream.
class F
{
    public $context;
    private $data;
    private $pos = 0;
    function stream_open($path, $mode, $options, &$opened)
    {
        $this->data = str_repeat("\1", (int) substr($path, 4));
        return true;
    }
    function stream_read($n)
    {
        $s = substr($this->data, $this->pos, $n);
        $this->pos += strlen($s);
        return $s;
    }
    function stream_eof()
    {
        return $this->pos >= strlen($this->data);
    }
    function stream_seek($o, $w)
    {
        $this->pos = $w === SEEK_END ? strlen($this->data) + $o : $o;
        return true;
    }
    function stream_tell()
    {
        return $this->pos;
    }
    function stream_close()
    {
        echo "close\n";
    }
}
stream_wrapper_register('f', 'F');
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
var_dump(imageloadfont('f://3'), imageloadfont('f://40'));
