namespace Pdo {
    class Pgsql extends \PDO
    {
        public const int ATTR_DISABLE_PREPARES = 1000;
        public const int ATTR_RESULT_MEMORY_SIZE = 1001;
        public const int ATTR_CHUNK_SIZE = 1002;
        #[\Deprecated(since: '8.5', message: 'as it has no effect')]
        public const int TRANSACTION_IDLE = 0;
        #[\Deprecated(since: '8.5', message: 'as it has no effect')]
        public const int TRANSACTION_ACTIVE = 1;
        #[\Deprecated(since: '8.5', message: 'as it has no effect')]
        public const int TRANSACTION_INTRANS = 2;
        #[\Deprecated(since: '8.5', message: 'as it has no effect')]
        public const int TRANSACTION_INERROR = 3;
        #[\Deprecated(since: '8.5', message: 'as it has no effect')]
        public const int TRANSACTION_UNKNOWN = 4;

        public function escapeIdentifier(string $input): string { return __pdo_pgsql('escapeIdentifier', $this, $input); }
        public function copyFromArray(string $tableName, $rows, string $separator = "\t", string $nullAs = "\\\\N", ?string $fields = null): bool { return __pdo_pgsql('copyFromArray', $this, $tableName, $rows, $separator, $nullAs, $fields); }
        public function copyFromFile(string $tableName, string $filename, string $separator = "\t", string $nullAs = "\\\\N", ?string $fields = null): bool { return __pdo_pgsql('copyFromFile', $this, $tableName, $filename, $separator, $nullAs, $fields); }
        public function copyToArray(string $tableName, string $separator = "\t", string $nullAs = "\\\\N", ?string $fields = null): array|false { return __pdo_pgsql('copyToArray', $this, $tableName, $separator, $nullAs, $fields); }
        public function copyToFile(string $tableName, string $filename, string $separator = "\t", string $nullAs = "\\\\N", ?string $fields = null): bool { return __pdo_pgsql('copyToFile', $this, $tableName, $filename, $separator, $nullAs, $fields); }
        public function lobCreate(): string|false { return __pdo_pgsql('lobCreate', $this); }
        public function lobOpen(string $oid, string $mode = "rb") { return __pdo_pgsql('lobOpen', $this, $oid, $mode); }
        public function lobUnlink(string $oid): bool { return __pdo_pgsql('lobUnlink', $this, $oid); }
        public function getNotify(int $fetchMode = \PDO::FETCH_DEFAULT, int $timeoutMilliseconds = 0): array|false { return __pdo_pgsql('getNotify', $this, $fetchMode, $timeoutMilliseconds); }
        public function getPid(): int { return __pdo_pgsql('getPid', $this); }
        public function setNoticeCallback($callback): void { __pdo_pgsql('setNoticeCallback', $this, $callback); }
        // The rows of a Traversable, as copyFromArray() reads them.
        public static function __rows(\Traversable $rows): array { $r = []; foreach ($rows as $row) { $r[] = $row; } return $r; }
    }
}
