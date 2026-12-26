<?php

/**
 * @file
 * The site's content: `drush php:script seed.php` (setup.php). Its times are
 * fixed, so that pages print the same dates on any day.
 */

use Drupal\comment\Entity\Comment;
use Drupal\file\Entity\File;
use Drupal\language\Entity\ConfigurableLanguage;
use Drupal\node\Entity\Node;
use Drupal\taxonomy\Entity\Term;
use Drupal\taxonomy\Entity\Vocabulary;
use Drupal\user\Entity\Role;
use Drupal\user\Entity\User;
use Drupal\views\Entity\View;

$t = 1767268800; // 2026-01-01 12:00:00 UTC

\Drupal::configFactory()->getEditable('system.date')->set('timezone.default', 'UTC')->save();
\Drupal::configFactory()->getEditable('system.performance')
  ->set('cache.page.max_age', 300)->set('css.preprocess', FALSE)->set('js.preprocess', FALSE)->save();

\Drupal::configFactory()->getEditable('system.theme')->set('default', 'olivero')->save();
\Drupal::configFactory()->getEditable('system.site')->set('page.front', '/node')->save();
foreach (['promoted_content', 'archive', 'glossary'] as $view) {
  View::load($view)->setStatus(TRUE)->save();
}

ConfigurableLanguage::createFromLangcode('nl')->save();
\Drupal::configFactory()->getEditable('language.negotiation')->set('url.prefixes', ['en' => '', 'nl' => 'nl'])->save();
\Drupal::service('content_translation.manager')->setEnabled('node', 'article', TRUE);

Role::create(['id' => 'editor', 'label' => 'Editor'])
  ->grantPermission('create article content')->grantPermission('edit any article content')
  ->grantPermission('access content overview')->grantPermission('use text format basic_html')->save();
$editor = User::create(['name' => 'editor', 'mail' => 'editor@example.com', 'pass' => 'editor', 'status' => 1, 'roles' => ['editor'], 'created' => $t]);
$editor->save();

if (!Vocabulary::load('topics')) {
  Vocabulary::create(['vid' => 'topics', 'name' => 'Topics'])->save();
}
$parent = Term::create(['vid' => 'topics', 'name' => 'Engines', 'changed' => $t]);
$parent->save();
Term::create(['vid' => 'topics', 'name' => 'Bytecode', 'parent' => $parent->id(), 'changed' => $t])->save();
$tags = [];
foreach (['php', 'rust', 'été'] as $name) {
  $tags[] = $tag = Term::create(['vid' => 'tags', 'name' => $name, 'changed' => $t]);
  $tag->save();
}

// An image made here: image styles are derived from it.
$im = imagecreatetruecolor(600, 300);
imagefilledrectangle($im, 0, 0, 600, 300, imagecolorallocate($im, 40, 90, 160));
imagefilledellipse($im, 300, 150, 260, 180, imagecolorallocate($im, 240, 200, 40));
$dir = 'public://pictures';
\Drupal::service('file_system')->prepareDirectory($dir, 1);
imagepng($im, "$dir/ellipse.png");
$file = File::create(['uri' => "$dir/ellipse.png", 'uid' => 1, 'created' => $t, 'changed' => $t]);
$file->setPermanent();
$file->save();

for ($i = 1; $i <= 24; $i++) {
  $node = Node::create([
    'type' => $i % 6 ? 'article' : 'page',
    'title' => $i === 3 ? "Quotes \"and\" <tags> & é" : "Post number $i",
    'uid' => $i % 2 ? 1 : $editor->id(),
    'body' => ['value' => "<p>Paragraph <strong>$i</strong> of <em>text</em>, with a <a href=\"/node/1\">link</a>.</p>" . str_repeat("<p>More words number $i.</p>", 8), 'format' => 'basic_html'],
    'created' => $t + $i * 3600,
    'changed' => $t + $i * 3600,
    'promote' => $i > 8,
    'status' => $i !== 5,
  ]);
  if ($i % 6) {
    $node->set('field_tags', [$tags[$i % 3], $tags[($i + 1) % 3]]);
    if ($i % 4 === 1) {
      $node->set('field_image', ['target_id' => $file->id(), 'alt' => 'An ellipse', 'title' => '']);
    }
  }
  $node->save();
}
Node::load(1)->addTranslation('nl', ['title' => 'Bericht nummer 1', 'body' => ['value' => '<p>Tekst</p>', 'format' => 'basic_html'], 'uid' => 1, 'created' => $t, 'changed' => $t])->save();

$first = NULL;
foreach (['First comment', 'A reply', 'Another'] as $i => $subject) {
  $comment = Comment::create([
    'entity_type' => 'node', 'entity_id' => 2, 'field_name' => 'comment', 'comment_type' => 'comment', 'uid' => $i % 2 ? 1 : $editor->id(),
    'subject' => $subject, 'comment_body' => ['value' => "<p>Text of comment $i</p>", 'format' => 'restricted_html'], 'status' => 1,
    'pid' => $i === 1 ? $first : 0, 'created' => $t + 90000 + $i, 'changed' => $t + 90000 + $i,
  ]);
  $comment->save();
  $first ??= $comment->id();
}

echo 'nodes: ', \Drupal::entityQuery('node')->accessCheck(FALSE)->count()->execute(), "\n";
