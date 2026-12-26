<?php
/**
 * rhp fixture: the store (`apps.py setup` runs this with `wp-cli eval-file`
 * after installing WordPress and activating the plugins). Test data only.
 */

global $wpdb;
update_option( 'woocommerce_coming_soon', 'no' );
update_option( 'woocommerce_store_address', 'Teststraat 1' );
update_option( 'woocommerce_store_city', 'Delft' );
update_option( 'woocommerce_store_postcode', '2611AA' );
update_option( 'woocommerce_default_country', 'NL' );
update_option( 'woocommerce_currency', 'EUR' );
update_option( 'woocommerce_calc_taxes', 'yes' );
update_option( 'woocommerce_prices_include_tax', 'no' );
update_option( 'woocommerce_allow_tracking', 'no' );
update_option( 'woocommerce_onboarding_profile', array( 'skipped' => true ) );
update_option( 'woocommerce_task_list_hidden', 'yes' );
update_option( 'woocommerce_analytics_scheduled_import', 'no' );
// Orders in WooCommerce's own tables (HPOS), as new stores have them.
wc_get_container()->get( Automattic\WooCommerce\Internal\DataStores\Orders\DataSynchronizer::class )->create_database_tables();
update_option( 'woocommerce_custom_orders_table_enabled', 'yes' );
update_option( 'woocommerce_cod_settings', array( 'enabled' => 'yes', 'title' => 'Cash on delivery', 'description' => 'Pay the courier.', 'instructions' => 'Pay the courier.', 'enable_for_methods' => array(), 'enable_for_virtual' => 'yes' ) );
WC_Tax::_insert_tax_rate( array( 'tax_rate_country' => 'NL', 'tax_rate' => '21.0000', 'tax_rate_name' => 'BTW', 'tax_rate_priority' => 1, 'tax_rate_shipping' => 1, 'tax_rate_class' => '' ) );

$zone = new WC_Shipping_Zone();
$zone->set_zone_name( 'Netherlands' );
$zone->add_location( 'NL', 'country' );
$zone->save();
$rate = $zone->add_shipping_method( 'flat_rate' );
update_option( "woocommerce_flat_rate_{$rate}_settings", array( 'title' => 'Flat rate', 'tax_status' => 'taxable', 'cost' => '4.95 + 1.5 * [qty]' ) );
$zone->add_shipping_method( 'local_pickup' );

// A product image, with the sizes the theme and WooCommerce ask for.
$im = imagecreatetruecolor( 900, 700 );
imagefilledrectangle( $im, 0, 0, 899, 699, imagecolorallocate( $im, 40, 90, 160 ) );
imagefilledellipse( $im, 450, 350, 500, 400, imagecolorallocate( $im, 240, 200, 40 ) );
ob_start();
imagepng( $im );
$file = wp_upload_bits( 'shirt.png', null, ob_get_clean(), '2026/01' );
require_once ABSPATH . 'wp-admin/includes/image.php';
$image = wp_insert_attachment( array( 'post_title' => 'Shirt', 'post_mime_type' => 'image/png', 'post_status' => 'inherit' ), $file['file'] );
wp_update_attachment_metadata( $image, wp_generate_attachment_metadata( $image, $file['file'] ) );

$cats = array();
foreach ( array( 'Clothing', 'Music' ) as $name ) {
	$cats[ $name ] = wp_insert_term( $name, 'product_cat' )['term_id'];
}

$shirt = new WC_Product_Simple();
$shirt->set_props(
	array(
		'name' => 'Shirt', 'slug' => 'shirt', 'sku' => 'S-1', 'regular_price' => '19.99', 'sale_price' => '15', 'image_id' => $image,
		'manage_stock' => true, 'stock_quantity' => 50, 'weight' => '0.3', 'category_ids' => array( $cats['Clothing'] ),
		'description' => 'A <strong>nice</strong> shirt &amp; more.', 'short_description' => 'Cotton.',
	)
);
$shirt->save();

$size = new WC_Product_Attribute();
$size->set_name( 'Size' );
$size->set_options( array( 'S', 'M', 'L' ) );
$size->set_visible( true );
$size->set_variation( true );
$hoodie = new WC_Product_Variable();
$hoodie->set_props( array( 'name' => 'Hoodie', 'slug' => 'hoodie', 'sku' => 'H', 'attributes' => array( $size ), 'category_ids' => array( $cats['Clothing'] ), 'cross_sell_ids' => array( $shirt->get_id() ) ) );
$hoodie->save();
foreach ( array( 'S' => '39.5', 'M' => '41', 'L' => '42.25' ) as $option => $price ) {
	$v = new WC_Product_Variation();
	$v->set_props( array( 'parent_id' => $hoodie->get_id(), 'attributes' => array( 'size' => $option ), 'regular_price' => $price, 'sku' => "H-$option" ) );
	$v->save();
}
WC_Product_Variable::sync( $hoodie->get_id() );

$album = new WC_Product_Simple();
$album->set_props( array( 'name' => 'Album', 'slug' => 'album', 'sku' => 'A-1', 'regular_price' => '9', 'virtual' => true, 'category_ids' => array( $cats['Music'] ), 'upsell_ids' => array( $shirt->get_id() ) ) );
$album->save();
wp_insert_comment( array( 'comment_post_ID' => $shirt->get_id(), 'comment_author' => 'Ann', 'comment_author_email' => 'ann@example.com', 'comment_content' => 'Fits well.', 'comment_type' => 'review', 'comment_approved' => 1, 'comment_meta' => array( 'rating' => 4 ) ) );
WC_Comments::clear_transients( $shirt->get_id() );

$coupon = new WC_Coupon();
$coupon->set_props( array( 'code' => 'ten', 'discount_type' => 'percent', 'amount' => '10' ) );
$coupon->save();

// An order from before, for the admin's lists and reports.
$order = wc_create_order( array( 'customer_id' => 1 ) );
$order->add_product( $shirt, 2 );
$order->add_product( $album, 1 );
$order->set_address( array( 'first_name' => 'Bob', 'last_name' => 'Tester', 'address_1' => 'Teststraat 2', 'city' => 'Delft', 'postcode' => '2611AA', 'country' => 'NL', 'email' => 'bob@example.com' ), 'billing' );
$order->set_payment_method( 'cod' );
$order->calculate_totals();
$order->set_date_created( '2026-01-02 10:00:00' );
$order->set_status( 'completed' );
// The reports go by the day of payment.
$order->set_date_paid( '2026-01-02 10:00:00' );
$order->set_date_completed( '2026-01-02 10:00:00' );
$order->save();
Automattic\WooCommerce\Internal\Admin\Schedulers\OrdersScheduler::import( $order->get_id() );

// ACF: a field group on posts and its values on "Hello world!".
$group = acf_import_field_group(
	array(
		'key' => 'group_rhp', 'title' => 'Facts', 'active' => true,
		'location' => array( array( array( 'param' => 'post_type', 'operator' => '==', 'value' => 'post' ) ) ),
		'fields' => array(
			array( 'key' => 'field_rhp_text', 'label' => 'Place', 'name' => 'place', 'type' => 'text', 'required' => 1, 'maxlength' => 40 ),
			array( 'key' => 'field_rhp_number', 'label' => 'Count', 'name' => 'count', 'type' => 'number', 'min' => 1, 'max' => 9 ),
			array( 'key' => 'field_rhp_select', 'label' => 'Colours', 'name' => 'colours', 'type' => 'select', 'multiple' => 1, 'choices' => array( 'r' => 'Red', 'g' => 'Green', 'b' => 'Blue' ) ),
			array( 'key' => 'field_rhp_true', 'label' => 'Open', 'name' => 'open', 'type' => 'true_false', 'ui' => 1 ),
			array( 'key' => 'field_rhp_date', 'label' => 'When', 'name' => 'when', 'type' => 'date_picker', 'display_format' => 'd/m/Y', 'return_format' => 'l j F Y' ),
			array( 'key' => 'field_rhp_group', 'label' => 'Size', 'name' => 'size', 'type' => 'group', 'sub_fields' => array( array( 'key' => 'field_rhp_w', 'label' => 'Width', 'name' => 'w', 'type' => 'number' ) ) ),
		),
	)
);
foreach ( array( 'field_rhp_text' => 'Delft & <b>om</b>', 'field_rhp_number' => 3, 'field_rhp_select' => array( 'r', 'b' ), 'field_rhp_true' => 1, 'field_rhp_date' => '20260214', 'field_rhp_group' => array( 'field_rhp_w' => '12.5' ) ) as $key => $value ) {
	update_field( $key, $value, 1 );
}

// Run what the plugins queued (lookup tables, reports), then give every row
// a fixed date.
WC()->queue();
for ( $i = 0; $i < 20 && ActionScheduler_QueueRunner::instance()->run( 'rhp' ) > 0; $i++ );
$when = '2026-01-01 12:00:00';
$wpdb->query( "UPDATE {$wpdb->posts} SET post_date = '$when', post_date_gmt = '$when', post_modified = '$when', post_modified_gmt = '$when'" );
$wpdb->query( "UPDATE {$wpdb->comments} SET comment_date = '$when', comment_date_gmt = '$when'" );
flush_rewrite_rules( false );
wp_cache_flush();
echo 'products: ', count( wc_get_products( array( 'limit' => -1 ) ) ), ', orders: ', count( wc_get_orders( array() ) ), "\n";
