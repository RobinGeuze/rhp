<?php
// The wrapper is looked up twice, each time with its warning, and libxml
// tries the unescaped and the given name.
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
var_dump((new XMLWriter())->openUri('foo://bar'));
var_dump(xmlwriter_open_uri('foo://bar'));
