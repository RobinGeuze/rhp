<?php
// Every function that mentions a superglobal is bound to the global symbol
// table's cell, however that cell was replaced or moved meanwhile.
set_error_handler(function ($no, $str) { echo "warning: $str\n"; return true; });
function get() { return $_GET; }
function all() { return [$_GET, $_POST, $_COOKIE, $_FILES, $_REQUEST, $_ENV === [] || is_array($_ENV), is_array($_SERVER)]; }
function put($v) { $_GET = $v; }
function drop_get() { unset($_GET); }
function drop_argv() { global $argv; unset($GLOBALS['argv']); }

$_GET = ['a' => 1];
var_dump(get());
$GLOBALS['_GET'] = ['b' => 2];
var_dump(get());
put(['c' => 3]);
var_dump($_GET, $GLOBALS['_GET']);

// The entry moves in the symbol table: earlier ones go, new ones come.
var_dump(all());
drop_argv();
$_POST = ['post' => 1];
unset($_POST);
$_COOKIE = ['cookie' => 1];
var_dump(all());
$_POST = 'again';
var_dump(all());
drop_get();
var_dump(get());
put('new');
var_dump(get(), all());

// A reference to it, from both sides.
function by_ref() { $r = &$_GET; $r = 'by ref'; }
by_ref();
var_dump(get());
$x = 'other';

// extract() leaves superglobals alone in a function, compact() finds none.
function ex() { var_dump(extract(['_GET' => 'extracted', 'y' => 1])); return [$_GET, $y]; }
$_GET = ['plain'];
var_dump(ex());
var_dump(compact('x'));

// While a frame that uses it is running.
function outer() { $before = $_GET; inner(); return [$before, $_GET]; }
function inner() { $GLOBALS['_GET'] = ['from inner']; }
var_dump(outer());
function outer2() { $before = $_GET; drop_get(); return [$before, isset($_GET)]; }
var_dump(outer2());
$gen = (function () { yield $_POST; yield $_POST; })();
var_dump($gen->current());
$_POST = ['while suspended'];
$gen->next();
var_dump($gen->current());
