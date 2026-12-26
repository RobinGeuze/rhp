<?php
// An object that php only frees outlives the destructors.
class D {
    public $db; public $n;
    function __construct($db, $n) { $this->db = $db; $this->n = $n; }
    function __destruct() {
        echo $this->n, ': ', $this->db->query('select count(*) from t')->fetchColumn(), "\n";
        $this->db->exec('insert into t values (1)');
    }
}
class H implements SessionHandlerInterface, SessionIdInterface, SessionUpdateTimestampHandlerInterface {
    public function __construct(private PDO $db, private PDOStatement $st) {}
    public function open($p, $n): bool { return true; }
    public function close(): bool { echo "close\n"; return true; }
    public function read($id): string { return ''; }
    public function write($id, $data): bool {
        $this->st->execute();
        echo 'write: ', $this->st->fetchColumn(), ' ', $data, "\n";
        return true;
    }
    public function create_sid(): string { return 'x'; }
    public function validateId($id): bool { return true; }
    public function updateTimestamp($id, $data): bool { return true; }
    public function destroy($id): bool { return true; }
    public function gc($n): int { return 0; }
}
ini_set('session.use_cookies', 0);
$db = new PDO('sqlite::memory:');
$db->exec('create table t(a)');
$st = $db->prepare('select count(*) from t');
session_set_save_handler(new H($db, $st), false);
session_start();
$_SESSION['a'] = 1;
$first = new D($db, 'first');
$second = new D($db, 'second');
$GLOBALS['cycle'] = [$db]; $cycle[1] = &$cycle;

// The collector frees them without a destructor run.
$x = new PDO('sqlite::memory:');
$o = new stdClass; $o->db = $x; $o->st = $x->prepare('select 1'); $o->self = $o;
unset($x, $o);
var_dump(gc_collect_cycles());
$s = gc_status();
var_dump($s['runs'], $s['collected']);
