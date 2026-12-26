<?php
// The name of a variable variable is read with its warning also in isset(), empty(), ?? and unset().
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
function f(){ var_dump(isset($$z)); var_dump(isset($$z->k), empty($$z['a']), $$z ?? 1); echo "-\n"; unset($$z->k); echo "-\n"; unset($$z['a']); echo "-\n"; unset($$z->k->l); echo "-\n"; $$z["a"] ??= 1; echo "-\n"; $$y ??= 2; echo "-\n"; $$x .= 3; echo "-\n"; $$w["a"]["b"] .= 3; echo "-\n"; unset($$z);  } f();
