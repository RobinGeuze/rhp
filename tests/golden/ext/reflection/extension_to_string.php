<?php
// ReflectionExtension::__toString() (`php --re`): directives, constants,
// functions and classes in the order the module registers them. The
// module's number and the library's version depend on the build.
foreach (['pcre', 'ctype', 'json', 'tokenizer', 'session'] as $name) {
    $s = (string) new ReflectionExtension($name);
    $s = preg_replace('/extension #\d+/', 'extension #N', $s);
    echo preg_replace('/(PCRE_VERSION\w*|PHP_SESSION_\w+_VERSION) \] \{ .* \}/', '$1 ] { X }', $s);
}
ini_set('pcre.jit', '0');
preg_match('/pcre\.jit.*?\}/s', (string) new ReflectionExtension('pcre'), $m);
echo $m[0], "\n";
