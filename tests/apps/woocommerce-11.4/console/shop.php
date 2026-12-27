<?php
/** WooCommerce without a request: products, prices, tax, shipping, orders. */
global $wpdb;
$shirt = wc_get_product( wc_get_product_id_by_sku( 'S-1' ) );
$hoodie = wc_get_product( wc_get_product_id_by_sku( 'H' ) );
echo wp_strip_all_tags( $shirt->get_price_html() ), ' | ', wp_strip_all_tags( $hoodie->get_price_html() ), "\n";
var_dump( $hoodie->get_variation_prices( true ) );
foreach ( $hoodie->get_available_variations() as $v ) {
	echo $v['sku'], ' ', $v['display_price'], ' ', json_encode( $v['attributes'] ), "\n";
}
foreach ( array( 0.005, 1.005, 2.675, 1234567.891, -3.5 ) as $n ) {
	echo wc_price( $n ), ' ', wc_format_decimal( $n, 2 ), ' ', wc_round_tax_total( $n ), "\n";
}
print_r( WC_Tax::calc_tax( 19.99, WC_Tax::find_rates( array( 'country' => 'NL' ) ), false ) );
print_r( WC_Tax::calc_inclusive_tax( 19.99, WC_Tax::find_rates( array( 'country' => 'NL' ) ) ) );

wc_load_cart();
WC()->customer->set_shipping_country( 'NL' );
WC()->customer->set_billing_country( 'NL' );
WC()->cart->add_to_cart( $shirt->get_id(), 3 );
WC()->cart->apply_coupon( 'ten' );
WC()->cart->calculate_totals();
print_r( WC()->cart->get_totals() );
print_r( wp_list_pluck( WC()->shipping()->get_packages()[0]['rates'], 'cost' ) );
echo implode( "\n", array_map( fn ( $n ) => $n['notice'], wc_get_notices( 'success' ) ) ), "\n";

$id = WC()->checkout()->create_order( array( 'billing_first_name' => 'Cli', 'billing_country' => 'NL', 'billing_email' => 'cli@example.com', 'payment_method' => 'cod' ) );
$order = wc_get_order( $id );
$order->payment_complete( 'txn-1' );
echo $order->get_status(), ' ', $order->get_total(), ' ', $order->get_total_tax(), ' stock ', wc_get_product( $shirt->get_id() )->get_stock_quantity(), "\n";
print_r( $order->get_order_item_totals() );
WC()->mailer();
echo ( new WC_Email_Customer_Processing_Order() )->get_subject(), "\n";
echo strip_tags( wc_get_email_order_items( $order, array( 'plain_text' => true ) ) ), "\n";
