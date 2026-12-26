<?php
// A fiber starts with the error_reporting ini setting as a number; until it
// is set, error_reporting() is E_ALL but the setting is null.
$f = function () { echo "f", error_reporting(), "\n"; };
$show = function () { echo error_reporting(), "|"; var_dump(ini_get('error_reporting')); };
$show(); (new Fiber($f))->start(); $show();
error_reporting(5); $show(); (new Fiber($f))->start();
ini_restore('error_reporting'); $show();
@strlen("a"); $show();
@ini_set('error_reporting', '6143'); $show(); (new Fiber($f))->start();
$g = new Fiber(function () use ($show) {
    echo error_reporting(8), "\n"; Fiber::suspend(); $show(); error_reporting(16); $show();
});
$g->start(); $show(); $g->resume(); $show();
