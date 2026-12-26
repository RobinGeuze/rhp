<?php
// is_callable() and function_exists() of names and of text, and echo of
// each kind of value.
namespace Sub { function local() {} }
namespace {
    function My_Fn() {}
    $long = str_repeat('Long_', 30);
    eval("function $long() { return 'long'; }");
    $names = ['my_fn', '\MY_FN', '\\\\my_fn', '\\', '', 'StrLen', '\strlen', 'sub\Local', '\Sub\local',
        '__zend_none', $long, strtolower($long), "$long.", str_repeat('Some text. ', 1000), "caf\xe9", 'a:b',
        ':', '::', 'a::', '::a', 'My_Fn::x', 'ArrayObject::count', 'DateTime::createFromFormat', 'echo', "strlen\0"];
    foreach ($names as $n) {
        $r = [is_callable($n), is_callable($n, true), is_callable($n, false, $c), function_exists($n)];
        echo json_encode(substr($n, 0, 30), JSON_INVALID_UTF8_SUBSTITUTE), ' ', json_encode($r), ' ', $c === $n ? 'same' : 'other', "\n";
    }
    $ref = &$long;
    echo $ref(), "\n", $ref, "\n", 1, 2.5, true, null, false, -0.0, "\n";
    print $ref;
    print 7;
    echo new class { function __toString() { return "\nobject\n"; } };
    set_error_handler(function ($n, $m) { echo "[$m]"; return true; });
    echo [], NAN, "\n";
    // the variable goes while its string is printed
    $s = str_repeat('x', 10) . "\n";
    ob_start(function ($b) use (&$s) { $s = null; return strtoupper($b); }, 1);
    echo $s;
    ob_end_flush();
    var_dump($s);
}
