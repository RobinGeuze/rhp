<?php

/**
 * @file
 * The site's settings; setup.php copies this file to web/sites/default.
 */

// SQLite, outside the document root. RHP_DRUPAL_DB names another file.
$databases['default']['default'] = [
  'driver' => 'sqlite',
  'namespace' => 'Drupal\\sqlite\\Driver\\Database\\sqlite',
  'autoload' => 'core/modules/sqlite/src/Driver/Database/sqlite/',
  'database' => dirname(DRUPAL_ROOT) . '/var/' . (getenv('RHP_DRUPAL_DB') ?: 'drupal.sqlite'),
  'prefix' => '',
];
// A fixed value for the fixture only.
$settings['hash_salt'] = 'rhp-fixture-not-a-secret';
$settings['config_sync_directory'] = '../var/sync';
$settings['file_private_path'] = '../var/private';
$settings['trusted_host_patterns'] = ['^localhost$', '^127\.0\.0\.1$'];
$settings['skip_permissions_hardening'] = TRUE;
$settings['update_free_access'] = FALSE;
$settings['container_yamls'][] = $app_root . '/' . $site_path . '/services.yml';
$settings['entity_update_batch_size'] = 50;
// No requests to drupal.org.
$config['update.settings']['check']['disabled_extensions'] = FALSE;
$config['update.settings']['fetch']['url'] = 'http://127.0.0.1:1';
$config['system.logging']['error_level'] = 'verbose';
