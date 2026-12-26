<?php

// `readonly(...)` names a global function also in a namespace: only the
// qualified forms reach one of the namespace's own.

namespace N;

function readonly($a = 1)
{
    return "N\\readonly $a";
}
foreach ([fn () => \N\readonly(3), fn () => namespace\readonly(4), fn () => readonly(), fn () => ReadOnly(5), fn () => readonly(...)] as $f) {
    try {
        echo $f(), "\n";
    } catch (\Error $e) {
        echo $e->getMessage(), "\n";
    }
}
eval('function readonly($a = 1) { return "global $a"; }');
echo readonly(6), ' ', readonly(...)(7), ' ', \readonly(8), "\n";
