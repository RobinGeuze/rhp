# include of the request's own streams with allow_url_include=1, and what
# get_included_files() has of a file that does not compile.
ini allow_url_include=1
stdin <?php echo "from stdin\n"; return __FILE__;
