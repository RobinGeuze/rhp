<?php
// cli_set_process_title() writes where ps reads the command line.
var_dump(cli_get_process_title());
var_dump(cli_set_process_title('rhp title test'), cli_get_process_title());
$ps = fn() => trim(preg_replace('/^COMMAND|^ARGS/', '', trim(shell_exec('ps -p ' . getmypid() . ' -o args'))));
var_dump($ps());
var_dump(cli_set_process_title('x'), cli_get_process_title(), $ps());
var_dump(cli_set_process_title(str_repeat('a', 1 << 21)), cli_get_process_title());
var_dump(array_slice($argv, 1), getenv('KEEP'), $_SERVER['KEEP']);
