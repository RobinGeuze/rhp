<?php
// A connection that a cycle of objects keeps until the script ends is closed
// then: SQLite removes the files of its write-ahead log.
$dir = sys_get_temp_dir() . '/rhp-closed-' . getmypid();
$files = fn () => implode(' ', array_map(basename(...), glob("$dir/*"))) . "\n";
foreach (['PDO', 'PDO, global', 'PDO, transaction', 'PDO, statement', 'SQLite3', 'SQLite3, global', 'SQLite3, statement', 'PDO, compile error'] as $what) {
    mkdir($dir);
    if (pcntl_fork() === 0) {
        // The child ends as a script does.
        $connection = $what[0] === 'P' ? new PDO("sqlite:$dir/db") : new SQLite3("$dir/db");
        $connection->exec("PRAGMA journal_mode=WAL; CREATE TABLE a (b); INSERT INTO a VALUES (1);
            CREATE VIRTUAL TABLE t USING fts5(c); INSERT INTO t VALUES ('word')");
        $connection->query("SELECT * FROM t WHERE t MATCH 'word'");
        $holder = new stdClass;
        $holder->itself = $holder;
        $holder->connection = $connection;
        if (str_ends_with($what, 'statement')) {
            $holder->statement = $connection->query('SELECT * FROM a');
            unset($holder->connection);
        }
        if (str_ends_with($what, 'transaction')) {
            $connection->exec('BEGIN; INSERT INTO a VALUES (2)');
        }
        unset($connection);
        if (str_ends_with($what, 'global')) {
            $kept = $holder;
        }
        unset($holder);
        echo "$what: ", $files();
        if (str_ends_with($what, 'compile error')) {
            ini_set('display_errors', '0');
            ini_set('log_errors', '0');
            eval('class Z { function a() {} function a() {} }');
        }
        return;
    }
    pcntl_wait($status);
    echo '  ', $files();
    echo '  ', (new PDO("sqlite:$dir/db"))->query('SELECT COUNT(*) FROM a')->fetchColumn(), "\n";
    array_map(unlink(...), glob("$dir/*"));
    rmdir($dir);
}
