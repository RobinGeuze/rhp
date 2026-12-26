<?php
// isset(), empty(), ?? and ??= on elements of $GLOBALS.
set_error_handler(function ($no, $msg, $file, $line) { echo "[$msg on line $line]\n"; return true; });
class D {
    public $p = ['k' => 1];
    function __destruct() { echo "gone\n"; }
}
$s = 'str';
$n = null;
$arr = ['x' => ['y' => 2], 'n' => null];
$o = new D;
$ref = &$arr['x'];
$zero = 0;
${'7'} = 'seven';
${''} = 'empty';
unset($unset);
function key_of($k) { echo "key($k) "; return $k; }

function f() {
    var_dump(isset($GLOBALS['s']), isset($GLOBALS['n']), isset($GLOBALS['none']), isset($GLOBALS['unset']));
    var_dump(isset($GLOBALS['arr']['x']['y'], $GLOBALS['ref']['y']), isset($GLOBALS['arr']['n']), isset($GLOBALS['o']->p['k']));
    var_dump(isset($GLOBALS[7]), isset($GLOBALS['7']), isset($GLOBALS[8]), isset($GLOBALS['']), isset($GLOBALS[true]), isset($GLOBALS[1.0]));
    var_dump(@isset($GLOBALS[null]));
    var_dump(isset($GLOBALS[key_of('s')]), isset($GLOBALS[key_of('q')], $GLOBALS[key_of('r')]));
    var_dump(empty($GLOBALS['zero']), empty($GLOBALS['s']), empty($GLOBALS['none']), empty($GLOBALS['arr']['x']));
    var_dump($GLOBALS['s'] ?? 'd', $GLOBALS['n'] ?? 'd', $GLOBALS['none'] ?? 'd', $GLOBALS['none']['a']->b ?? 'd', $GLOBALS['arr']['x']['y'] ?? 'd', $GLOBALS[7] ?? 'd');
    var_dump($GLOBALS['made'] ??= key_of('new'), $GLOBALS['made'] ??= key_of('again'), $GLOBALS['n'] ??= 5, $GLOBALS['arr']['n']['m'] ??= 6);
    $list = []; $made2 = $GLOBALS[$list] ?? "none"; var_dump($made2);
    try { var_dump(isset($GLOBALS[$list])); } catch (Error $e) { echo $e->getMessage(), "\n"; }
    try { var_dump($GLOBALS[new stdClass] ?? 1); } catch (Error $e) { echo $e->getMessage(), "\n"; }
    if (isset($GLOBALS['o']) && !isset($GLOBALS['gone'])) {
        // No copy stays behind.
        $GLOBALS['o'] = null;
        echo "after\n";
    }
    $GLOBALS['o'] = new D;
    if (($GLOBALS['o'] ?? null) !== null) {
        $GLOBALS['o'] = null;
        echo "after\n";
    }
}
try { f(); } catch (Error $e) { echo get_class($e), $e->getMessage(), "\n"; }
var_dump($made, $n, $arr['n'], isset($GLOBALS), isset($GLOBALS['GLOBALS']));
