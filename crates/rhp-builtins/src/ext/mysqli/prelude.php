final class mysqli_sql_exception extends RuntimeException {
    protected string $sqlstate = "00000";
    public function getSqlState(): string { return __mysqli_sql_exception__getsqlstate($this); }
}
final class mysqli_driver {
    public string $client_info { get { return __mysqli_read_property($this, 'client_info'); return $this->client_info; } set(mixed $value) { __mysqli_write_property($this, 'client_info', $value); } }
    public int $client_version { get { return __mysqli_read_property($this, 'client_version'); return $this->client_version; } set(mixed $value) { __mysqli_write_property($this, 'client_version', $value); } }
    public int $driver_version { get { return __mysqli_read_property($this, 'driver_version'); return $this->driver_version; } set(mixed $value) { __mysqli_write_property($this, 'driver_version', $value); } }
    public int $report_mode = 0 { get { return __mysqli_read_property($this, 'report_mode'); return $this->report_mode; } set(mixed $value) { __mysqli_write_property($this, 'report_mode', $value); } }
}
class mysqli {
    public int|string $affected_rows { get { return __mysqli_read_property($this, 'affected_rows'); return $this->affected_rows; } set(mixed $value) { __mysqli_write_property($this, 'affected_rows', $value); } }
    public string $client_info { get { return __mysqli_read_property($this, 'client_info'); return $this->client_info; } set(mixed $value) { __mysqli_write_property($this, 'client_info', $value); } }
    public int $client_version { get { return __mysqli_read_property($this, 'client_version'); return $this->client_version; } set(mixed $value) { __mysqli_write_property($this, 'client_version', $value); } }
    public int $connect_errno { get { return __mysqli_read_property($this, 'connect_errno'); return $this->connect_errno; } set(mixed $value) { __mysqli_write_property($this, 'connect_errno', $value); } }
    public ?string $connect_error { get { return __mysqli_read_property($this, 'connect_error'); return $this->connect_error; } set(mixed $value) { __mysqli_write_property($this, 'connect_error', $value); } }
    public int $errno { get { return __mysqli_read_property($this, 'errno'); return $this->errno; } set(mixed $value) { __mysqli_write_property($this, 'errno', $value); } }
    public string $error { get { return __mysqli_read_property($this, 'error'); return $this->error; } set(mixed $value) { __mysqli_write_property($this, 'error', $value); } }
    public array $error_list { get { return __mysqli_read_property($this, 'error_list'); return $this->error_list; } set(mixed $value) { __mysqli_write_property($this, 'error_list', $value); } }
    public int $field_count { get { return __mysqli_read_property($this, 'field_count'); return $this->field_count; } set(mixed $value) { __mysqli_write_property($this, 'field_count', $value); } }
    public string $host_info { get { return __mysqli_read_property($this, 'host_info'); return $this->host_info; } set(mixed $value) { __mysqli_write_property($this, 'host_info', $value); } }
    public ?string $info { get { return __mysqli_read_property($this, 'info'); return $this->info; } set(mixed $value) { __mysqli_write_property($this, 'info', $value); } }
    public int|string $insert_id { get { return __mysqli_read_property($this, 'insert_id'); return $this->insert_id; } set(mixed $value) { __mysqli_write_property($this, 'insert_id', $value); } }
    public string $server_info { get { return __mysqli_read_property($this, 'server_info'); return $this->server_info; } set(mixed $value) { __mysqli_write_property($this, 'server_info', $value); } }
    public int $server_version { get { return __mysqli_read_property($this, 'server_version'); return $this->server_version; } set(mixed $value) { __mysqli_write_property($this, 'server_version', $value); } }
    public string $sqlstate { get { return __mysqli_read_property($this, 'sqlstate'); return $this->sqlstate; } set(mixed $value) { __mysqli_write_property($this, 'sqlstate', $value); } }
    public int $protocol_version { get { return __mysqli_read_property($this, 'protocol_version'); return $this->protocol_version; } set(mixed $value) { __mysqli_write_property($this, 'protocol_version', $value); } }
    public int $thread_id { get { return __mysqli_read_property($this, 'thread_id'); return $this->thread_id; } set(mixed $value) { __mysqli_write_property($this, 'thread_id', $value); } }
    public int $warning_count { get { return __mysqli_read_property($this, 'warning_count'); return $this->warning_count; } set(mixed $value) { __mysqli_write_property($this, 'warning_count', $value); } }
    public function __construct(?string $hostname = null, ?string $username = null, #[\SensitiveParameter] ?string $password = null, ?string $database = null, ?int $port = null, ?string $socket = null) { __mysqli__construct($this, func_num_args(), $hostname, $username, $password, $database, $port, $socket); }
    public function autocommit(bool $enable): bool { return __mysqli__autocommit($this, $enable); }
    public function begin_transaction(int $flags = 0, ?string $name = null): bool { return __mysqli__begin_transaction($this, $flags, $name); }
    public function change_user(string $username, #[\SensitiveParameter] string $password, ?string $database): bool { return __mysqli__change_user($this, $username, $password, $database); }
    public function character_set_name(): string { return __mysqli__character_set_name($this); }
    public function close(): true { return __mysqli__close($this); }
    public function commit(int $flags = 0, ?string $name = null): bool { return __mysqli__commit($this, $flags, $name); }
    public function connect(?string $hostname = null, ?string $username = null, #[\SensitiveParameter] ?string $password = null, ?string $database = null, ?int $port = null, ?string $socket = null): bool { return __mysqli__connect($this, $hostname, $username, $password, $database, $port, $socket); }
    public function dump_debug_info(): bool { return __mysqli__dump_debug_info($this); }
    public function debug(string $options): true { return __mysqli__debug($this, $options); }
    #[\Deprecated(since: '8.6', message: 'did you mean mysqli_character_set_name()?')]
    public function get_charset(): ?object { return __mysqli__get_charset($this); }
    public function execute_query(string $query, ?array $params = null): mysqli_result|bool { return __mysqli__execute_query($this, $query, $params); }
    #[\Deprecated(since: '8.1', message: 'use mysqli_get_client_info() instead')]
    public function get_client_info(): string { return __mysqli__get_client_info($this); }
    public function get_connection_stats(): array { return __mysqli__get_connection_stats($this); }
    public function get_server_info(): string { return __mysqli__get_server_info($this); }
    public function get_warnings(): mysqli_warning|false { return __mysqli__get_warnings($this); }
    #[\Deprecated(since: '8.1', message: 'replace calls to parent::init() with parent::__construct()')]
    public function init() { __mysqli__init($this); }
    #[\Deprecated(since: '8.4', message: 'use KILL CONNECTION/QUERY SQL statement instead')]
    public function kill(int $process_id): bool { return __mysqli__kill($this, $process_id); }
    public function multi_query(string $query): bool { return __mysqli__multi_query($this, $query); }
    public function more_results(): bool { return __mysqli__more_results($this); }
    public function next_result(): bool { return __mysqli__next_result($this); }
    #[\Deprecated(since: '8.4', message: 'because the reconnect feature has been removed in PHP 8.2 and this method is now redundant')]
    public function ping(): bool { return __mysqli__ping($this); }
    public static function poll(?array &$read, ?array &$error, array &$reject, int $seconds, int $microseconds = 0): int|false { return __mysqli__poll([&$read], [&$error], [&$reject], $seconds, $microseconds); }
    public function prepare(string $query): mysqli_stmt|false { return __mysqli__prepare($this, $query); }
    public function query(string $query, int $result_mode = MYSQLI_STORE_RESULT): mysqli_result|bool { return __mysqli__query($this, $query, $result_mode); }
    public function real_connect(?string $hostname = null, ?string $username = null, #[\SensitiveParameter] ?string $password = null, ?string $database = null, ?int $port = null, ?string $socket = null, int $flags = 0): bool { return __mysqli__real_connect($this, $hostname, $username, $password, $database, $port, $socket, $flags); }
    public function real_escape_string(string $string): string { return __mysqli__real_escape_string($this, $string); }
    public function quote_string(string $string): string { return __mysqli__quote_string($this, $string); }
    public function reap_async_query(): mysqli_result|bool { return __mysqli__reap_async_query($this); }
    public function escape_string(string $string): string { return __mysqli__escape_string($this, $string); }
    public function real_query(string $query): bool { return __mysqli__real_query($this, $query); }
    public function release_savepoint(string $name): bool { return __mysqli__release_savepoint($this, $name); }
    public function rollback(int $flags = 0, ?string $name = null): bool { return __mysqli__rollback($this, $flags, $name); }
    public function savepoint(string $name): bool { return __mysqli__savepoint($this, $name); }
    public function select_db(string $database): bool { return __mysqli__select_db($this, $database); }
    public function set_charset(string $charset): bool { return __mysqli__set_charset($this, $charset); }
    public function options(int $option, $value): bool { return __mysqli__options($this, $option, $value); }
    public function set_opt(int $option, $value): bool { return __mysqli__set_opt($this, $option, $value); }
    public function ssl_set(?string $key, ?string $certificate, ?string $ca_certificate, ?string $ca_path, ?string $cipher_algos): true { return __mysqli__ssl_set($this, $key, $certificate, $ca_certificate, $ca_path, $cipher_algos); }
    public function stat(): string|false { return __mysqli__stat($this); }
    #[\Deprecated(since: '8.6', message: 'use mysqli::prepare() instead')]
    public function stmt_init(): mysqli_stmt|false { return __mysqli__stmt_init($this); }
    public function store_result(int $mode = 0): mysqli_result|false { return __mysqli__store_result($this, func_num_args(), $mode); }
    public function thread_safe(): bool { return __mysqli__thread_safe($this); }
    public function use_result(): mysqli_result|false { return __mysqli__use_result($this); }
    #[\Deprecated(since: '8.4', message: 'use FLUSH SQL statement instead')]
    public function refresh(int $flags): bool { return __mysqli__refresh($this, $flags); }
}
final class mysqli_warning {
    public string $message { get { return __mysqli_read_property($this, 'message'); return $this->message; } set(mixed $value) { __mysqli_write_property($this, 'message', $value); } }
    public string $sqlstate { get { return __mysqli_read_property($this, 'sqlstate'); return $this->sqlstate; } set(mixed $value) { __mysqli_write_property($this, 'sqlstate', $value); } }
    public int $errno { get { return __mysqli_read_property($this, 'errno'); return $this->errno; } set(mixed $value) { __mysqli_write_property($this, 'errno', $value); } }
    private function __construct() { __mysqli_warning__construct($this); }
    public function next(): bool { return __mysqli_warning__next($this); }
}
class mysqli_result implements IteratorAggregate {
    public int $current_field { get { return __mysqli_read_property($this, 'current_field'); return $this->current_field; } set(mixed $value) { __mysqli_write_property($this, 'current_field', $value); } }
    public int $field_count { get { return __mysqli_read_property($this, 'field_count'); return $this->field_count; } set(mixed $value) { __mysqli_write_property($this, 'field_count', $value); } }
    public ?array $lengths { get { return __mysqli_read_property($this, 'lengths'); return $this->lengths; } set(mixed $value) { __mysqli_write_property($this, 'lengths', $value); } }
    public int|string $num_rows { get { return __mysqli_read_property($this, 'num_rows'); return $this->num_rows; } set(mixed $value) { __mysqli_write_property($this, 'num_rows', $value); } }
    public int $type { get { return __mysqli_read_property($this, 'type'); return $this->type; } set(mixed $value) { __mysqli_write_property($this, 'type', $value); } }
    public function __construct(mysqli $mysql, int $result_mode = MYSQLI_STORE_RESULT) { __mysqli_result__construct($this, $mysql, $result_mode); }
    public function close(): void { __mysqli_result__close($this); }
    public function free(): void { __mysqli_result__free($this); }
    public function data_seek(int $offset): bool { return __mysqli_result__data_seek($this, $offset); }
    public function fetch_field(): object|false { return __mysqli_result__fetch_field($this); }
    public function fetch_fields(): array { return __mysqli_result__fetch_fields($this); }
    public function fetch_field_direct(int $index): object|false { return __mysqli_result__fetch_field_direct($this, $index); }
    public function fetch_all(int $mode = MYSQLI_NUM): array { return __mysqli_result__fetch_all($this, $mode); }
    public function fetch_array(int $mode = MYSQLI_BOTH): array|null|false { return __mysqli_result__fetch_array($this, $mode); }
    public function fetch_assoc(): array|null|false { return __mysqli_result__fetch_assoc($this); }
    public function fetch_object($class = "stdClass", $constructor_args = []): object|null|false { return __mysqli_result__fetch_object($this, $class, $constructor_args); }
    public function fetch_row(): array|null|false { return __mysqli_result__fetch_row($this); }
    public function fetch_column(int $column = 0): null|int|float|string|false { return __mysqli_result__fetch_column($this, $column); }
    public function field_seek(int $index): true { return __mysqli_result__field_seek($this, $index); }
    public function free_result(): void { __mysqli_result__free_result($this); }
    public function getIterator(): Iterator { return __mysqli_result__getiterator($this); }
}
class mysqli_stmt {
    public int|string $affected_rows { get { return __mysqli_read_property($this, 'affected_rows'); return $this->affected_rows; } set(mixed $value) { __mysqli_write_property($this, 'affected_rows', $value); } }
    public int|string $insert_id { get { return __mysqli_read_property($this, 'insert_id'); return $this->insert_id; } set(mixed $value) { __mysqli_write_property($this, 'insert_id', $value); } }
    public int|string $num_rows { get { return __mysqli_read_property($this, 'num_rows'); return $this->num_rows; } set(mixed $value) { __mysqli_write_property($this, 'num_rows', $value); } }
    public int $param_count { get { return __mysqli_read_property($this, 'param_count'); return $this->param_count; } set(mixed $value) { __mysqli_write_property($this, 'param_count', $value); } }
    public int $field_count { get { return __mysqli_read_property($this, 'field_count'); return $this->field_count; } set(mixed $value) { __mysqli_write_property($this, 'field_count', $value); } }
    public int $errno { get { return __mysqli_read_property($this, 'errno'); return $this->errno; } set(mixed $value) { __mysqli_write_property($this, 'errno', $value); } }
    public string $error { get { return __mysqli_read_property($this, 'error'); return $this->error; } set(mixed $value) { __mysqli_write_property($this, 'error', $value); } }
    public array $error_list { get { return __mysqli_read_property($this, 'error_list'); return $this->error_list; } set(mixed $value) { __mysqli_write_property($this, 'error_list', $value); } }
    public string $sqlstate { get { return __mysqli_read_property($this, 'sqlstate'); return $this->sqlstate; } set(mixed $value) { __mysqli_write_property($this, 'sqlstate', $value); } }
    public int $id { get { return __mysqli_read_property($this, 'id'); return $this->id; } set(mixed $value) { __mysqli_write_property($this, 'id', $value); } }
    public function __construct(mysqli $mysql, ?string $query = null) { __mysqli_stmt__construct($this, $mysql, $query); }
    public function attr_get(int $attribute): int { return __mysqli_stmt__attr_get($this, $attribute); }
    public function attr_set(int $attribute, int $value): bool { return __mysqli_stmt__attr_set($this, $attribute, $value); }
    public function bind_param(string $types, mixed &...$vars): bool { return __mysqli_stmt__bind_param($this, $types, $vars); }
    public function bind_result(mixed &...$vars): bool { return __mysqli_stmt__bind_result($this, $vars); }
    public function close(): true { return __mysqli_stmt__close($this); }
    public function data_seek(int $offset): void { __mysqli_stmt__data_seek($this, $offset); }
    public function execute(?array $params = null): bool { return __mysqli_stmt__execute($this, $params); }
    public function fetch(): ?bool { return __mysqli_stmt__fetch($this); }
    public function get_warnings(): mysqli_warning|false { return __mysqli_stmt__get_warnings($this); }
    public function result_metadata(): mysqli_result|false { return __mysqli_stmt__result_metadata($this); }
    public function more_results(): bool { return __mysqli_stmt__more_results($this); }
    public function next_result(): bool { return __mysqli_stmt__next_result($this); }
    public function num_rows(): int|string { return __mysqli_stmt__num_rows($this); }
    public function send_long_data(int $param_num, string $data): bool { return __mysqli_stmt__send_long_data($this, $param_num, $data); }
    public function free_result(): void { __mysqli_stmt__free_result($this); }
    public function reset(): bool { return __mysqli_stmt__reset($this); }
    public function prepare(string $query): bool { return __mysqli_stmt__prepare($this, $query); }
    public function store_result(): bool { return __mysqli_stmt__store_result($this); }
    public function get_result(): mysqli_result|false { return __mysqli_stmt__get_result($this); }
}
