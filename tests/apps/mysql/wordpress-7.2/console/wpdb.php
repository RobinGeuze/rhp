<?php
// wpdb on mysqli: results, errors, invalid text, a connection the server closed.
// (The ids of objects are left out: they depend on when the collector ran.)
ob_start( fn( $s ) => preg_replace( '/\)#\d+ \(/', ')# (', $s ) );
global $wpdb;
$wpdb->show_errors();
var_dump($wpdb->query('SELECT nope FROM wp_posts'), $wpdb->last_error, $wpdb->last_query);
var_dump($wpdb->get_results('SELECT ID, post_date, comment_count, 1.50 AS d, 1e3 AS f, NULL AS n FROM wp_posts ORDER BY ID', ARRAY_A));
var_dump($wpdb->col_info, $wpdb->get_col_info('type'));
var_dump($wpdb->insert('wp_options', ['option_name' => "quo'te\\ \0 é 😀", 'option_value' => "a\nb\x1a", 'autoload' => 'off']), $wpdb->insert_id > 0);
var_dump($wpdb->insert('wp_options', ['option_name' => 'siteurl', 'option_value' => 'dup']), $wpdb->last_error);
var_dump($wpdb->update('wp_posts', ['post_title' => 'x', 'comment_count' => 5], ['ID' => 1], ['%s', '%d'], ['%d']), $wpdb->rows_affected);
var_dump($wpdb->delete('wp_posts', ['ID' => 99999]), $wpdb->replace('wp_options', ['option_name' => 'siteurl', 'option_value' => 'r']));
var_dump($wpdb->prepare('SELECT %i, %5.2f, %s, %d, %%', 'a`b', 3.14159, "o'x", '12abc') );
var_dump($wpdb->db_version(), $wpdb->db_server_info(), $wpdb->has_cap('utf8mb4'), $wpdb->charset, $wpdb->collate, $wpdb->get_charset_collate());
var_dump($wpdb->get_col_charset('wp_posts', 'post_title'), $wpdb->get_col_length('wp_posts', 'post_title'));
var_dump($wpdb->strip_invalid_text_for_column('wp_posts', 'post_title', "ok\xff bad"), $wpdb->insert('wp_posts', ['post_title' => "bad\xff"]), $wpdb->last_error);
var_dump($wpdb->check_connection(false));
$wpdb->query('SET SESSION wait_timeout = 1'); sleep(2);
var_dump($wpdb->get_var('SELECT 1'), $wpdb->last_error);
var_dump(get_class($wpdb->dbh), mysqli_get_host_info($wpdb->dbh), mysqli_character_set_name($wpdb->dbh), mysqli_get_client_info());
var_dump($wpdb->select('no_such_db'), $wpdb->last_error);
