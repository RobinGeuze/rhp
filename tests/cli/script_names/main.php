<?php
// $_SERVER names the script as the command line does.
var_dump($_SERVER['PHP_SELF'], $_SERVER['SCRIPT_NAME'], $_SERVER['SCRIPT_FILENAME'], $_SERVER['PATH_TRANSLATED'], $argv, count($_SERVER['argv']));
