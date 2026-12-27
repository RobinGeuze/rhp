<?php

/**
 * For `run.php ./console/services.php`: titles, pages, revisions, permissions, queries, the
 * object caches, HTML forms, thumbnails.
 */

use MediaWiki\CommentStore\CommentStoreComment;
use MediaWiki\Content\ContentHandler;
use MediaWiki\Context\RequestContext;
use MediaWiki\HTMLForm\HTMLForm;
use MediaWiki\MediaWikiServices;
use MediaWiki\Revision\SlotRecord;
use MediaWiki\Title\Title;
use Wikimedia\ObjectCache\HashBagOStuff;

class ServicesFixture extends MediaWiki\Maintenance\Maintenance {
	private function section( string $name, mixed $value ): void {
		echo "== $name\n", is_string( $value ) ? $value
			: json_encode( $value, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR ), "\n";
	}

	public function execute() {
		$services = MediaWikiServices::getInstance();
		foreach ( [ 'main page', 'Talk:a_b#c d', ':Category:x', 'Été/Sub/page', '_ _', 'a|b', 'File:x.png', 'wikipedia:PHP', "a\u{200E}b", '%41', str_repeat( 'x', 300 ) ] as $text ) {
			try {
				$t = $services->getTitleParser()->parseTitle( $text );
				$this->section( substr( $text, 0, 20 ), [ $t->getNamespace(), $t->getDBkey(), $t->getFragment(), $t->getInterwiki(), Title::newFromLinkTarget( $t )->getLocalURL( [ 'a' => 'b c' ] ) ] );
			} catch ( MediaWiki\Title\MalformedTitleException $e ) {
				$this->section( substr( $text, 0, 20 ), [ $e->getErrorMessage(), $e->getMessage() ] );
			}
		}

		$user = $services->getUserFactory()->newFromName( 'Editor' );
		$page = $services->getWikiPageFactory()->newFromTitle( Title::newFromText( 'Made here' ) );
		foreach ( [ "First\n", "First\nSecond [[Main Page]] [[Category:Start]]\n", '#REDIRECT [[Main Page]]' ] as $i => $text ) {
			$status = $page->newPageUpdater( $user )->setContent( SlotRecord::MAIN, ContentHandler::makeContent( $text, $page->getTitle() ) );
			$status->saveRevision( CommentStoreComment::newUnsavedComment( "Change $i with [[Main Page|a link]]" ) );
			$this->section( "saved $i", [ $status->getStatus()->isGood(), $page->getLatest() > 0, $page->isRedirect() ] );
		}
		MediaWiki\Deferred\DeferredUpdates::doUpdates();
		$jobs = $services->getJobRunner()->run( [ 'maxJobs' => 50 ] );
		$this->section( 'jobs', [ array_map( static fn ( $job ) => [ $job['type'], $job['status'], $job['error'] ], $jobs['jobs'] ), $jobs['reached'] ] );
		$revision = $services->getRevisionLookup()->getRevisionByTitle( $page->getTitle() );
		$this->section( 'revision', [ $revision->getSize(), $revision->getSha1(), $revision->getSlotRoles(), $services->getCommentFormatter()->formatRevision( $revision, $user ) ] );

		$permissions = $services->getPermissionManager();
		foreach ( [ 'edit', 'delete', 'protect' ] as $action ) {
			$this->section( "may $action", $permissions->getPermissionStatus( $action, $user, $page->getTitle() )->getErrorsByType( 'error' ) );
		}

		$db = $services->getConnectionProvider()->getReplicaDatabase();
		$query = $db->newSelectQueryBuilder()->select( [ 'page_title', 'n' => 'COUNT(*)' ] )->from( 'page' )->join( 'revision', null, 'rev_page = page_id' )
			->where( [ 'page_namespace' => [ 0, 10 ], $db->expr( 'page_len', '>', 5 )->or( 'page_title', Wikimedia\Rdbms\IExpression::LIKE, new Wikimedia\Rdbms\LikeValue( 'Ma', $db->anyString(), '_%' ) ) ] )->groupBy( 'page_title' )->orderBy( [ 'n DESC', 'page_title' ] )->limit( 5 );
		$this->section( 'sql', $query->getSQL() );
		$this->section( 'rows', iterator_to_array( $query->fetchResultSet() ) );

		$cache = new HashBagOStuff( [ 'maxKeys' => 3 ] );
		foreach ( [ 'a', 'b', 'c', 'd' ] as $i => $key ) {
			$cache->set( $key, $i );
		}
		$this->section( 'cache', [ $cache->getMulti( [ 'a', 'b', 'c', 'd' ] ), $cache->incrWithInit( 'e', 60, 2, 5 ), $cache->makeKey( 'x', 'a b', 'é:%' ) ] );

		$form = HTMLForm::factory( 'ooui', [
			'name' => [ 'type' => 'text', 'label' => 'Name', 'required' => true, 'default' => '"<x>"', 'section' => 'one' ],
			'kind' => [ 'type' => 'select', 'options' => [ 'A' => 'a', 'B' => [ 'C' => 'c' ] ], 'default' => 'c', 'section' => 'one/two' ],
			'flags' => [ 'type' => 'multiselect', 'options' => [ 'X' => 'x', 'Y' => 'y' ], 'default' => [ 'y' ] ],
			'size' => [ 'type' => 'int', 'min' => 1, 'max' => 5, 'default' => 9 ],
		], RequestContext::getMain() )->setTitle( $page->getTitle() )->setTokenSalt( 'x' )->prepareForm();
		$this->section( 'form', preg_replace( '/[0-9a-f]{40}(?=\+)/', '<TOKEN>', $form->getHTML( false ) ) );

		$file = $services->getRepoGroup()->findFile( 'Ellipse.png' );
		$thumb = $file->transform( [ 'width' => 120 ], File::RENDER_NOW );
		$this->section( 'file', [ $file->getSha1(), $file->getWidth(), $file->getMimeType(), $file->getMetadataArray(), $thumb->toHtml( [ 'alt' => 'a' ] ), getimagesize( $thumb->getLocalCopyPath() ) ] );
	}
}

return ServicesFixture::class;
