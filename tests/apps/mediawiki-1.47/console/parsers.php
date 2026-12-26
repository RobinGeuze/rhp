<?php

/**
 * For `run.php ./console/parsers.php`: the preprocessor's tree, the sanitizer, language conversion,
 * diffs, Less, minification: what pages are made with, on input that pages do
 * not have.
 */

use MediaWiki\MediaWikiServices;
use MediaWiki\Parser\Parser;
use MediaWiki\Parser\ParserOptions;
use MediaWiki\Parser\Sanitizer;
use MediaWiki\Title\Title;
use Wikimedia\Minify\CSSMin;
use Wikimedia\Minify\JavaScriptMinifier;

function section( string $name, mixed $value ): void {
	echo "== $name\n", is_string( $value ) ? $value
		: json_encode( $value, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR ), "\n";
}

class ParsersFixture extends MediaWiki\Maintenance\Maintenance {
	public function execute() {
		$services = MediaWikiServices::getInstance();
		$parser = $services->getParserFactory()->create();
		$options = ParserOptions::newFromAnon();
		$title = Title::newFromText( 'Page' );

		$parser->startExternalParse( $title, $options, Parser::OT_PREPROCESS );
		foreach ( [ '{{a|b=c|{{{d|e}}}}} [[f|g]] <!-- h --> <nowiki>{{i}}</nowiki>', "== 1 ==\n=2=\n{{{{{x}}}}}", '{{{{{{{{{', "<ref name='a'\n>b</ref><ref/>" ] as $text ) {
			section( $text, (string)$parser->preprocessToDom( $text ) );
			section( 'expanded', $parser->preprocess( $text, $title, $options ) );
		}
		foreach ( [ "* a\n*# b\n;c:d", "{|\n|-\n!a!!b\n|}", '[http://a.b c] [[d|]] ~~~', "''a'''b''c'''", "<b><div>a</b>b</div>", '&lt;&nbsp;&#x41;&bad;' ] as $text ) {
			section( $text, $parser->parse( $text, $title, $options )->getContentHolderText() );
		}

		section( 'attributes', Sanitizer::fixTagAttributes( 'id="a b" class=c onclick="d" style="width:expression(1);color:red" data-x=\'y"z\' checked', 'td' ) );
		section( 'css', array_map( Sanitizer::checkCss( ... ), [ 'color: r\65 d', 'a:url(b)', '/* c */ width: 1px', "beha\\vior:d" ] ) );
		section( 'ids', array_map( Sanitizer::escapeIdForAttribute( ... ), [ 'a b', 'é&"', '%41' ] ) );
		section( 'text', Sanitizer::stripAllTags( '<p>a &amp; <b>b</b><!-- c --></p>' ) );

		$languages = $services->getLanguageFactory();
		foreach ( [ 'en', 'nl', 'ar', 'hi', 'pl', 'ru', 'tr', 'hu' ] as $code ) {
			$language = $languages->getLanguage( $code );
			section( $code, [
				$language->formatNum( 1234567.891 ), $language->sprintfDate( 'l j F Y, H:i, W xjY xmj xmF', '20260105131415' ),
				$language->convertPlural( 5, [ 'one', 'few', 'many', 'other' ] ), $language->ucfirst( 'iıß' ), $language->uc( 'éß' ),
				$language->listToText( [ 'a', 'b', 'c' ] ), $language->formatDuration( 1234567 ), $language->formatSize( 1234567 ),
				$language->truncateForVisual( 'añb北京c', 4 ), $language->embedBidi( 'a' ),
			] );
		}
		$zh = $services->getLanguageConverterFactory()->getLanguageConverter( $languages->getLanguage( 'zh' ) );
		section( 'zh', array_map( static fn ( $v ) => $zh->convertTo( '汉语计算机软件 -{zh-cn:甲;zh-tw:乙}-', $v ), [ 'zh-cn', 'zh-tw', 'zh-hk' ] ) );

		$old = "one\ntwo\nthree\nfour the quick fox\n";
		$new = "one\nthree\nfour the slow fox jumps\nfive\n";
		$diff = new Wikimedia\Diff\Diff( explode( "\n", $old ), explode( "\n", $new ) );
		section( 'unified', ( new Wikimedia\Diff\UnifiedDiffFormatter )->format( $diff ) );
		section( 'table', ( new Wikimedia\Diff\TableDiffFormatter )->format( $diff ) );

		$less = new Less_Parser( [ 'compress' => false ] );
		$less->parse( '@c: #336; @w: 10px; .m(@a: 2) when (@a > 1) { width: @w * @a } .a { .m(3); &:hover { color: lighten(@c, 20%) } .b & { color: fade(@c, 50%); w: ~"x@{w}" } @media (min-width: 1px) { c: percentage(0.333) } }' );
		section( 'less', $less->getCss() );
		section( 'css-min', CSSMin::minify( "a { color : red ; background: url( 'b c.png' ) }\n/*! k */ @media x { b > c { margin: 0 0.5px } }" ) );
		section( 'css-remap', CSSMin::remap( 'a{background:url(b.png)} b{src:url("//c/d")}', false, 'http://e/f' ) );
		section( 'js-min', JavaScriptMinifier::minify( "/* a */ function f( a, b ) {\n  return a\n    / b / 2 + /[/]\\/x/g.test( `t \${ a + `u` } v` );\n}\nlet x = 1 // c\n++x; x => ({ y: 1 }); a?.b ?? 0xFF; class Q { static #p = 1; get z() { return 1 } }" ) );
	}
}

return ParsersFixture::class;
