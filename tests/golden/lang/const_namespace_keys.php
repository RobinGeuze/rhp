<?php
// A constant's namespace is case-insensitive and its name is not, however
// long either is; an undefined one falls back to the global constant and is
// named as written.
namespace App\Models {
    const LIMIT = 1;
    const Limit = 2;
    const A_CONSTANT_WITH_A_NAME_LONG_ENOUGH_TO_PASS_ANY_SMALL_BUFFER_SIZE = 3;
    \define('APP\Models\DEFINED', 4);
    \define('E_ALL_OF_THEM', 5);
    echo LIMIT, Limit, \app\MODELS\LIMIT, \APP\models\Limit, namespace\LIMIT, "\n";
    echo A_CONSTANT_WITH_A_NAME_LONG_ENOUGH_TO_PASS_ANY_SMALL_BUFFER_SIZE,
        \aPP\mODELS\A_CONSTANT_WITH_A_NAME_LONG_ENOUGH_TO_PASS_ANY_SMALL_BUFFER_SIZE, "\n";
    echo DEFINED, \app\models\DEFINED, E_ALL_OF_THEM, PHP_INT_SIZE, \PHP_INT_SIZE, "\n";
    foreach ([fn() => limit, fn() => \App\Models\limit, fn() => namespace\PHP_INT_SIZE, fn() => MISSING] as $f) {
        try { echo $f(), "\n"; } catch (\Error $e) { echo $e->getMessage(), "\n"; }
    }
    // Defined after an earlier fetch fell back.
    echo E_ALL_OF_THEM;
    \define('App\MODELS\E_ALL_OF_THEM', 6);
    echo E_ALL_OF_THEM, "\n";
}
namespace A\Namespace_With\Quite_A_Few\Levels_And_Letters\So_That\The_Name_Is_Long {
    const X = 7;
    echo X, \a\NAMESPACE_WITH\quite_a_few\levels_and_letters\so_that\the_name_is_long\X, E_ALL_OF_THEM, "\n";
    try { echo \A\Namespace_With\Quite_A_Few\Levels_And_Letters\So_That\The_Name_Is_Long\x; } catch (\Error $e) { echo $e->getMessage(), "\n"; }
}
// Exactly 64 bytes, and 65.
namespace Nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn {
    const SIXFO = 8; const SIXFIV = 9;
    echo \strlen(__NAMESPACE__ . '\SIXFO'), SIXFO, SIXFIV, PHP_INT_SIZE, "\n";
}
