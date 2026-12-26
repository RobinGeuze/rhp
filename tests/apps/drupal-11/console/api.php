<?php

/**
 * @file
 * Workload for `drush php:script`: the entity API, queries, rendering, forms.
 */

use Drupal\Component\Utility\Html;
use Drupal\Core\Form\FormState;
use Drupal\node\Entity\Node;
use Drupal\user\Entity\User;

function section(string $name, mixed $value): void {
  echo "== $name\n", is_string($value) ? $value : json_encode($value, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR), "\n";
}

$storage = \Drupal::entityTypeManager()->getStorage('node');
$query = fn () => $storage->getQuery()->accessCheck(FALSE);
section('query', $query()->condition('type', 'article')->condition('title', '%1%', 'LIKE')->sort('nid', 'DESC')->range(0, 5)->execute());
section('relation', $query()->condition('field_tags.entity.name', 'été')->condition('uid.entity.name', 'editor')->execute());
section('aggregate', $storage->getAggregateQuery()->accessCheck(FALSE)->groupBy('type')->aggregate('nid', 'COUNT')->sort('type')->execute());

$node = Node::create(['type' => 'article', 'title' => str_repeat('x', 300), 'uid' => 999, 'field_tags' => [['target_id' => 77]]]);
section('violations', array_map(fn ($v) => $v->getPropertyPath() . ': ' . strip_tags((string) $v->getMessage()), iterator_to_array($node->validate())));
$node = Node::load(1);
$node->setTitle('Changed')->setNewRevision();
$node->setRevisionLogMessage('By the script');
$node->save();
section('revision', [$node->getRevisionId(), count($storage->revisionIds($node)), $storage->loadRevision(1)->label(), $node->getTranslation('nl')->label()]);

\Drupal::currentUser()->setAccount(User::load(2));
section('access', array_map(fn ($op) => $node->access($op), ['view', 'update', 'delete']));
$build = \Drupal::entityTypeManager()->getViewBuilder('node')->view($node, 'teaser');
$html = (string) \Drupal::service('renderer')->renderInIsolation($build);
section('teaser', trim(preg_replace('~\s*\n\s*~', "\n", preg_replace('~data-contextual-token="[^"]*"~', '', $html))));
section('bubbled', $build['#cache']['tags']);

$state = (new FormState())->setValues(['name' => 'nobody', 'pass' => 'wrong', 'op' => 'Log in']);
\Drupal::formBuilder()->submitForm('Drupal\user\Form\UserLoginForm', $state);
section('form errors', array_map(fn ($e) => strip_tags((string) $e), $state->getErrors()));
section('filter', (string) check_markup('<p onclick="x()">a <script>b</script> <em>c</em> <a href="javascript:x">d</a>', 'basic_html'));
section('html', [Html::normalize('<p>a<b>c'), Html::cleanCssIdentifier('A b_c/d'), \Drupal::service('transliteration')->transliterate('Ünïcode Straße 北京')]);
section('plural', [(string) \Drupal::translation()->formatPlural(1, 'one thing', '@count things'), (string) \Drupal::translation()->formatPlural(5, 'one thing', '@count things')]);
section('dates', [\Drupal::service('date.formatter')->format(1767268800, 'long'), \Drupal::service('date.formatter')->formatInterval(98765, 3)]);
section('twig', (string) \Drupal::service('twig')->renderInline('{% for i in 1..3 %}{{ i }}{{ loop.last ? "." : ", " }}{% endfor %} {{ "a b"|clean_class }} {{ path("entity.node.canonical", {node: 1}) }} {{ "Hi @n"|t({"@n": "<b>"}) }}'));
