<?php

/**
 * The wiki's settings: setup.php writes a w/LocalSettings.php that loads them.
 */

if ( !defined( 'MEDIAWIKI' ) ) {
	exit;
}

$wgSitename = 'rhp fixture';
$wgServer = 'http://localhost';
$wgScriptPath = '';
$wgArticlePath = '/index.php?title=$1';
$wgUsePathInfo = false;
$wgResourceBasePath = '';
$wgLanguageCode = 'en';
$wgLocaltimezone = 'UTC';

$wgDBtype = 'sqlite';
$wgDBserver = '';
$wgDBuser = '';
$wgDBpassword = '';
$wgDBname = 'wiki';
$wgSQLiteDataDir = __DIR__ . '/data';
// Fixed values, for the fixture only.
$wgSecretKey = str_repeat( 'rhp-fixture-not-a-secret', 3 );
$wgAuthenticationTokenVersion = '1';
// Cheap password hashes; jobs run when asked for, not after some page views;
// no caching in APCu, which php and rhp need not both have.
$wgPasswordConfig['pbkdf2']['cost'] = '1000';
$wgJobRunRate = 0;
$wgMainCacheType = CACHE_NONE;
$wgMessageCacheType = CACHE_NONE;
$wgParserCacheType = CACHE_DB;
$wgSessionCacheType = CACHE_DB;
$wgCacheDirectory = __DIR__ . '/data/cache';
$wgPingback = false;
$wgDiff3 = '';
$wgGitBin = false;
$wgEnableEmail = false;
// The same random numbers in every process: job order, page_random, and the
// purges that one request in ten does.
mt_srand( 1 );
// So far off that every page took equally long: the milliseconds are in the
// page, and change its Content-Length.
$wgExtensionFunctions[] = static function () {
	( function () {
		$this->requestTime = 1e25;
	} )->call( MediaWiki\Context\RequestContext::getMain()->getRequest() );
};
// The list of changes with random ids in it is the default.
$wgDefaultUserOptions['usenewrc'] = 0;
// The parser's timings and memory use, in a comment on every page.
$wgEnableParserLimitReporting = false;
$wgShowExceptionDetails = true;

$wgEnableUploads = true;
$wgUploadDirectory = __DIR__ . '/data/images';
$wgUploadPath = '/images';
$wgUseImageMagick = false;

$wgDefaultSkin = 'vector-2022';
foreach ( [ 'MinervaNeue', 'MonoBook', 'Timeless', 'Vector' ] as $skin ) {
	wfLoadSkin( $skin );
}
wfLoadExtensions( [
	'AbuseFilter', 'CategoryTree', 'Cite', 'CiteThisPage', 'CodeEditor', 'DiscussionTools', 'Echo', 'Gadgets',
	'ImageMap', 'InputBox', 'Linter', 'MultimediaViewer', 'Nuke', 'PageImages', 'ParserFunctions', 'Poem',
	'ReplaceText', 'TemplateData', 'TemplateStyles', 'TextExtracts', 'Thanks', 'TitleBlacklist', 'VisualEditor',
	'WikiEditor',
] );
$wgPFEnableStringFunctions = true;
$wgGroupPermissions['sysop']['replacetext'] = true;
