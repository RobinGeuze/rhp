<?php
/**
 * rhp fixture (test only): what the store's corpus needs beyond the plugins.
 *
 * - RHP_THEME=<name> in the environment serves the site in that theme (the
 *   corpus's `classic` pass), without writing the choice to the database.
 * - A post's ACF values are shown below its content, as a theme would.
 */

if ( getenv( 'RHP_THEME' ) ) {
	$rhp_theme = static fn () => getenv( 'RHP_THEME' );
	add_filter( 'pre_option_template', $rhp_theme );
	add_filter( 'pre_option_stylesheet', $rhp_theme );
}

add_filter(
	'the_content',
	static function ( $content ) {
		if ( ! function_exists( 'get_field_objects' ) || ! is_singular( 'post' ) ) {
			return $content;
		}
		foreach ( get_field_objects() ?: array() as $field ) {
			$value = is_scalar( $field['value'] ) ? $field['value'] : wp_json_encode( $field['value'] );
			$content .= '<p class="acf ' . esc_attr( $field['type'] ) . '">' . esc_html( $field['label'] ) . ': ' . esc_html( $value ) . '</p>';
		}
		return $content;
	}
);
