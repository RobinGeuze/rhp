<?php

ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
include __DIR__ . '/readonly_function_namespaced.inc';
