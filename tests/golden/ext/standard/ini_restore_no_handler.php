<?php
// A directive registered without a handler keeps its value.
foreach (['date.sunrise_zenith'=>'12','precision'=>'5','date.default_latitude'=>'3','pcre.jit'=>'0','user_agent'=>'x','memory_limit'=>'1G','html_errors'=>'1','date.timezone'=>'Europe/Paris','error_reporting'=>'1'] as $k=>$v) { ini_set($k,$v); ini_restore($k); echo "$k "; var_dump(ini_get($k)); ini_set($k,$v); ini_restore(strtoupper($k)); ini_restore($k); var_dump(ini_get($k)); }
