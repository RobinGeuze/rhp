<?php
// The function that a stream's own warnings name when open() runs on an instance and as a static method.
set_error_handler(function ($n, $m) { echo "  [$n $m]\n"; return true; });
$r = new XMLReader;
var_dump($r->open('data:nocomma'));
var_dump(XMLReader::open('data:nocomma'));
var_dump($r->open('php://nope'));
class R extends XMLReader { function o($u) { return parent::open($u); } }
var_dump((new R)->o('data:nocomma'), (new R)->open('php://nope'));
var_dump(call_user_func([$r, 'open'], 'data:nocomma'));
foreach (['open', 'XML'] as $f) { try { $r->$f(''); } catch (ValueError $e) { echo $e->getMessage(), "\n"; } }
