#!/usr/bin/env bash
# gd-build-env.sh <php>
#
# Prints, as NAME=value lines, the environment crates/rhp-builtins/build.rs
# needs to build the ext/gd of this php where it is not the one php's own
# source and the installed libgd give. Prints nothing for a php without gd.
set -euo pipefail

# RHP_GD_FORMATS: which formats ext/gd offers is fixed when it is compiled, by
# probing the libgd of its build machine. setup-php's was built against a libgd
# with AVIF; Ubuntu's has it disabled, so build.rs's own probe would say no
# where php says yes (gd_info(), and then WordPress's upload settings). The
# value is the bits of gd_formats() in build.rs.
# shellcheck disable=SC2016 # PHP code, not shell
"$1" -n -r '
if (!function_exists("gd_info")) exit;
$f = 0;
foreach (["PNG", "AVIF", "WebP", "JPEG", "XPM"] as $i => $n) $f |= gd_info()["$n Support"] << $i;
echo "RHP_GD_FORMATS=$f\n";
'
