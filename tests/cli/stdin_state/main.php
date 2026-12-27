<?php
// Standard input from a file and from a pipe.
foreach ([['file', 'input.txt', 'r'], ['pipe', 'r']] as $in) {
    echo "== $in[0]\n";
    $p = proc_open([PHP_BINARY, '-n', 'state.inc'], [$in, STDOUT, STDERR], $pipes);
    if ($pipes) {
        fwrite($pipes[0], file_get_contents('input.txt'));
        fclose($pipes[0]);
    }
    proc_close($p);
}
