<?php
// The wrapper is looked up twice, each time with its warning, and libxml
// tries the unescaped and the given name.
set_error_handler(function ($no, $msg) {
    if (str_contains($msg, 'xmlNewTextWriterFilename')) {
        return true; // libxml's own message, which only some versions give
    }
    echo "[$no] $msg\n";
    return true;
});
var_dump((new XMLWriter())->openUri('foo://bar'));
var_dump(xmlwriter_open_uri('foo://bar'));
