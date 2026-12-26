arg var_export.inc
# php on Linux takes less of the stack for a level: with 2 MB its output fills
# the memory first. rhp's walk before the output has to end either way.
php arg 1024
rhp arg 2048
