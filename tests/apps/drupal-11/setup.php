<?php

/**
 * @file
 * Installs the site: `php setup.php` (apps.toml), again from scratch each time.
 */

$root = __DIR__;
$site = "$root/web/sites/default";

/** Deletes a tree; Drupal makes parts of it read-only. */
function remove(string $path): void {
  if (is_dir($path) && !is_link($path)) {
    chmod($path, 0755);
    foreach (array_diff(scandir($path), ['.', '..']) as $name) {
      remove("$path/$name");
    }
    rmdir($path);
  }
  elseif (is_link($path) || file_exists($path)) {
    unlink($path);
  }
}

function drush(string ...$args): void {
  $cmd = [PHP_BINARY, '-d', 'memory_limit=512M', 'vendor/bin/drush.php', '--yes', '--no-ansi', ...$args];
  echo '$ drush ', implode(' ', $args), "\n";
  // Drush looks for the site and for scripts in $PWD, which can be the caller's.
  $p = proc_open($cmd, [STDIN, STDOUT, STDERR], $pipes, __DIR__, ['PWD' => __DIR__] + getenv());
  if (proc_close($p) !== 0) {
    exit(1);
  }
}

chmod($site, 0755);
remove("$root/var");
remove("$site/files");
foreach (['var/sync', 'var/private'] as $dir) {
  mkdir("$root/$dir", 0755, TRUE);
}
copy("$root/settings.php", "$site/settings.php");
copy("$site/default.services.yml", "$site/services.yml");

drush('site:install', 'standard', '--site-name=rhp fixture', '--account-name=admin', '--account-pass=admin',
  '--account-mail=admin@example.com', '--site-mail=site@example.com', 'install_configure_form.enable_update_status_module=NULL');
// Its cron asks drupal.org for news.
drush('pm:uninstall', 'announcements_feed');
foreach (['article_content_type', 'article_tags', 'article_comment', 'page_content_type', 'content_search', 'image_media_type'] as $recipe) {
  drush('recipe', "core/recipes/$recipe");
}
drush('pm:install', 'media_library,jsonapi,layout_builder,content_moderation,language,content_translation,search_node');
drush('theme:install', 'olivero');
drush('php:script', 'seed.php');
drush('cron');
drush('cache:rebuild');
// The first use of Twig stores a random prefix, which is in the name of each
// compiled template: here, so that both engines start with the same one.
drush('php:eval', "\\Drupal::service('twig');");
