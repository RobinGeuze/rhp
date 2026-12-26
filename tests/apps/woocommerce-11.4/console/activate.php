<?php
/**
 * Install plugins as a site owner does: from the database as it was before
 * any plugin (var/base), each wp-cli call a process of the engine that runs
 * this script. `php console/activate.php PLUGIN...`.
 */

chdir( dirname( __DIR__ ) );
foreach ( glob( 'var/base/*' ) as $file ) {
	copy( $file, 'var/database/' . basename( $file ) );
}
$wp = array( PHP_BINARY, '-n', '-d', 'memory_limit=512M', 'wp-cli.phar' );
$run = static function ( ...$args ) use ( $wp ) {
	echo '$ wp ', implode( ' ', $args ), "\n";
	flush();
	$p = proc_open( array_merge( $wp, $args ), array( 1 => STDOUT, 2 => STDERR ), $pipes );
	$status = proc_close( $p );
	echo "exit $status\n";
};
$run( 'plugin', 'activate', ...array_slice( $argv, 1 ) );
// The next requests finish the installation (scheduled actions, notices).
$run( 'plugin', 'list', '--fields=name,status,version' );
$run( 'option', 'list', '--format=count' );
$run( 'cron', 'event', 'list', '--fields=hook,recurrence' );
$run( 'plugin', 'deactivate', ...array_slice( $argv, 1 ) );
