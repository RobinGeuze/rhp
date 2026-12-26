<?php

/**
 * Installs the wiki into data/ and imports pages.xml: `php setup.php`
 * (apps.toml), again from scratch each time.
 */

function remove( string $path ): void {
	if ( is_dir( $path ) && !is_link( $path ) ) {
		foreach ( array_diff( scandir( $path ), [ '.', '..' ] ) as $name ) {
			remove( "$path/$name" );
		}
		rmdir( $path );
	} elseif ( is_link( $path ) || file_exists( $path ) ) {
		unlink( $path );
	}
}

function run( string ...$args ): void {
	echo '$ run.php ', implode( ' ', $args ), "\n";
	$p = proc_open( [ PHP_BINARY, '-d', 'memory_limit=512M', 'w/maintenance/run.php', ...$args ], [ STDIN, STDOUT, STDERR ], $pipes, __DIR__ );
	if ( proc_close( $p ) !== 0 ) {
		exit( 1 );
	}
}

remove( __DIR__ . '/data' );
remove( __DIR__ . '/w/LocalSettings.php' );
foreach ( [ 'data', 'data/cache', 'data/images' ] as $dir ) {
	mkdir( __DIR__ . "/$dir" );
}
run( 'install', '--dbtype=sqlite', '--dbpath=' . __DIR__ . '/data', '--dbname=wiki', '--server=http://localhost',
	'--scriptpath=', '--pass=fixture-password-1', 'rhp fixture', 'Admin' );
file_put_contents( __DIR__ . '/w/LocalSettings.php', "<?php\nrequire __DIR__ . '/../settings.php';\n" );
run( 'update', '--quick' );
run( 'createAndPromote', 'Editor', 'fixture-password-2' );

$im = imagecreatetruecolor( 640, 320 );
imagefilledrectangle( $im, 0, 0, 640, 320, imagecolorallocate( $im, 40, 90, 160 ) );
imagefilledellipse( $im, 320, 160, 300, 200, imagecolorallocate( $im, 240, 200, 40 ) );
mkdir( __DIR__ . '/data/pictures' );
imagepng( $im, __DIR__ . '/data/pictures/Ellipse.png' );
run( 'importImages', '--user=Admin', '--comment=An ellipse', '--timestamp=20260101120000', 'data/pictures' );

run( 'importDump', 'pages.xml' );
run( 'rebuildrecentchanges' );
run( 'initSiteStats', '--update' );
run( 'runJobs' );
