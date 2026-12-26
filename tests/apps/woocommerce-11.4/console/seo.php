<?php
/** Yoast's and ACF's APIs from the command line. */
foreach ( array( home_url( '/hello-world/' ), home_url( '/product/shirt/' ) ) as $url ) {
	$meta = YoastSEO()->meta->for_url( $url );
	echo $meta->title, "\n", $meta->canonical, "\n";
	print_r( $meta->open_graph_images );
	echo wp_json_encode( $meta->schema, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES ), "\n";
}
print_r( get_fields( 1 ) );
echo wp_json_encode( acf_get_fields( 'group_rhp' ), JSON_PRETTY_PRINT ), "\n";
foreach ( array( array( 'field_rhp_text', str_repeat( 'x', 41 ) ), array( 'field_rhp_text', '' ), array( 'field_rhp_number', '12' ), array( 'field_rhp_number', 'abc' ) ) as list( $key, $value ) ) {
	var_dump( acf_validate_value( $value, acf_get_field( $key ), "acf[$key]" ) );
	print_r( acf_get_validation_errors() );
	acf_reset_validation_errors();
}
ob_start();
acf_render_fields( acf_get_fields( 'group_rhp' ), 1 );
echo ob_get_clean(), "\n";
