<?php
// Built-in constants next to the script's own: lookups, refusals, and what
// get_defined_constants() lists.
namespace Sub;

// Messages without the file's path.
\set_error_handler(function ($no, $msg, $file, $line) { echo "$no: $msg on line $line\n"; return true; });

const PHP_EOL = 'sub eol';
\define('Sub\E_ALL', 'sub e_all');
\var_dump(PHP_EOL, \PHP_EOL, E_ALL, \E_ALL, PHP_INT_SIZE, \defined('Sub\PHP_EOL'), \defined('sub\PHP_EOL'), \defined('Sub\PHP_INT_SIZE'));

foreach (['PHP_VERSION_ID', 'E_ALL', 'TRUE', 'PHP_SAPI', 'M_PI', 'JSON_ERROR_NONE', 'STDIN'] as $n) {
    \var_dump($n, \define($n, 'mine'), \constant($n) === 'mine');
}
\var_dump(\define('php_version', 'lower'), \php_version, \PHP_VERSION === \php_version);
\var_dump(\define('MINE', [1, ['x' => 2]]), \MINE['1']['x'], \define('MINE', 2), \MINE[0]);

try {
    \var_dump(\NOT_THERE);
} catch (\Error $e) {
    echo $e->getMessage(), "\n";
}
\var_dump(\defined('NOT_THERE'), \define('NOT_THERE', 1), \NOT_THERE);

$all = \get_defined_constants(true);
\var_dump($all['user']);
\var_dump(\array_slice($all['Core'], 0, 3), isset($all['Core']['MINE']), $all['Core']['PHP_SAPI']);
\var_dump(\array_slice(\get_defined_constants(), -2));
\var_dump(\is_resource($all['Core']['STDIN']), $all['Core']['STDIN'] === \STDIN);

// Deprecated ones.
\var_dump(\ASSERT_ACTIVE, \constant('ASSERT_BAIL'), \E_STRICT, \MT_RAND_PHP, \DATE_RFC7231, \SUNFUNCS_RET_STRING);
\var_dump(\FILTER_SANITIZE_STRING, \FILTER_SANITIZE_STRIPPED, \FILE_TEXT, \FILE_BINARY);
\define('ASSERT_OTHER', 1);
\var_dump(\ASSERT_OTHER);
