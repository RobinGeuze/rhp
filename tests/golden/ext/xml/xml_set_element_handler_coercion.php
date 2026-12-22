<?php
// A start handler that zpp turned into a string (once, for all the forms it
// tries) is fine: the bad end handler is the one that is named.
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
class S
{
    public function __toString(): string
    {
        echo "[toString]";
        return 'strlen_not_there';
    }
}
foreach ([false, true, 1, 1.5, new S(), 'x', null, [], new stdClass()] as $start) {
    try {
        xml_set_element_handler(xml_parser_create(), $start, []);
    } catch (TypeError $e) {
        echo $e->getMessage(), "\n";
    }
}
try {
    xml_set_element_handler(xml_parser_create(), new S(), new S());
} catch (Error $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
}
