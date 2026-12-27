<?php
// INIT_FCALL_BY_NAME looks an unknown function up before the arguments run.
namespace N;
set_error_handler(function ($no, $msg) { echo "  $msg\n"; return true; });
function say($x) { echo "  $x\n"; return $x; }
function t($f) { try { var_dump($f()); } catch (\Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; } }
t(fn() => nofunc(say(1)));
t(fn() => \nofunc(say(1)));
t(fn() => nofunc(...say([1])));
t(fn() => nofunc(a: say(1)));
t(fn() => nofunc($undefined));
t(fn() => nofunc($undefined[1]));
t(fn() => late(say(2)));
t(fn() => strlen(say('three')));
for ($i = 0; $i < 3; $i++) { t(fn() => late(say($i))); }
if (true) { function late($x) { return $x * 2; } }
for ($i = 0; $i < 2; $i++) { t(fn() => late(say($i))); }
