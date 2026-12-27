namespace PgSql {
    final class Connection {
        public function __construct() { throw new \Error('Cannot directly construct PgSql\Connection, use pg_connect() or pg_pconnect() instead'); }
        // The rows of a Traversable, as pg_copy_from() reads them, and the exception that ended them.
        public static function __rows(\Traversable $rows): array { $r = []; try { foreach ($rows as $row) { $r[] = $row; } } catch (\Throwable $e) { return [$r, $e]; } return [$r, null]; }
    }
    final class Result {
        public function __construct() { throw new \Error('Cannot directly construct PgSql\Result, use a dedicated function instead'); }
    }
    final class Lob {
        public function __construct() { throw new \Error('Cannot directly construct PgSql\Lob, use pg_lo_open() instead'); }
    }
}
