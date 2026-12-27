namespace PgSql {
    final class Connection {
        public function __construct() { throw new \Error('Cannot directly construct PgSql\Connection, use pg_connect() or pg_pconnect() instead'); }
        // A step of __rows(), called from here so that no trace shows it.
        public static function __row(\Generator $rows, bool $first): ?array { return $first ? $rows->current() : $rows->send(null); }
        // The zend_object_iterator of COPY FROM (`Rows`): the first yield once there is an iterator, the second once it is rewound, then each row.
        public static function __rows(\Traversable $rows): \Generator {
            $it = \IteratorIterator::__newIterator($rows, true);
            \IteratorIterator::__opened($it);
            yield;
            // (as iterator_apply())
            if (!($it instanceof \Iterator) || $it instanceof \SplDoublyLinkedList || $it instanceof \DirectoryIterator) {
                yield;
                foreach ($it as $row) { yield [$row]; }
                return;
            }
            $free = $it instanceof \RecursiveIteratorIterator ? \__spl_iterator_dtor($it) : null;
            $it->rewind();
            yield;
            for (; $it->valid(); $it->next()) { yield [$it->current()]; }
        }
    }
    final class Result {
        public function __construct() { throw new \Error('Cannot directly construct PgSql\Result, use a dedicated function instead'); }
    }
    final class Lob {
        public function __construct() { throw new \Error('Cannot directly construct PgSql\Lob, use pg_lo_open() instead'); }
    }
}
