<?php
// ${...} with a constant name that is http_response_header.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
include __DIR__ . '/http_response_header_constant_names.inc';
