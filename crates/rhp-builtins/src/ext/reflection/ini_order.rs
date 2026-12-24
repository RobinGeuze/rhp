//! The order the modules register their ini directives in
//! (`ReflectionExtension::getINIEntries()` of the reference php), for the
//! modules that do not do so by name: `INI_TABLE` is sorted.

pub(super) const INI_ORDER: &[(&str, &str)] = &[
    (
        "core",
        "highlight.comment highlight.default highlight.html highlight.keyword \
         highlight.string display_errors display_startup_errors enable_dl \
         error_include_args expose_php docref_root docref_ext html_errors xmlrpc_errors \
         xmlrpc_error_number max_input_time ignore_user_abort implicit_flush log_errors \
         ignore_repeated_errors ignore_repeated_source report_memleaks report_zend_debug \
         output_buffering output_handler register_argc_argv auto_globals_jit \
         short_open_tag unserialize_callback_func serialize_precision \
         arg_separator.output arg_separator.input auto_append_file auto_prepend_file \
         doc_root default_charset default_mimetype internal_encoding input_encoding \
         output_encoding error_log error_log_mode extension_dir sys_temp_dir include_path \
         max_execution_time open_basedir file_uploads upload_max_filesize post_max_size \
         upload_tmp_dir max_input_nesting_level max_input_vars user_dir variables_order \
         request_order error_append_string error_prepend_string SMTP smtp_port \
         mail.add_x_header mail.mixed_lf_and_crlf mail.cr_lf_mode mail.log browscap \
         max_memory_limit memory_limit memory_hard_limit_percent precision sendmail_from \
         sendmail_path mail.force_extra_parameters disable_functions max_file_uploads \
         max_multipart_body_parts allow_url_fopen allow_url_include \
         enable_post_data_reading realpath_cache_size realpath_cache_ttl \
         user_ini.filename user_ini.cache_ttl hard_timeout syslog.facility syslog.ident \
         syslog.filter error_reporting fatal_error_backtraces zend.assertions \
         zend.enable_gc zend.multibyte zend.script_encoding zend.detect_unicode \
         zend.signal_check zend.exception_ignore_args zend.exception_string_param_max_len \
         fiber.stack_size zend.max_allowed_stack_size zend.reserved_stack_size",
    ),
    (
        "date",
        "date.timezone date.default_latitude date.default_longitude date.sunset_zenith \
         date.sunrise_zenith",
    ),
    ("pcre", "pcre.backtrack_limit pcre.recursion_limit pcre.jit"),
    ("sqlite3", "sqlite3.extension_dir sqlite3.defensive"),
    (
        "mbstring",
        "mbstring.language mbstring.detect_order mbstring.http_input mbstring.http_output \
         mbstring.internal_encoding mbstring.substitute_character \
         mbstring.encoding_translation mbstring.http_output_conv_mimetypes \
         mbstring.strict_detection mbstring.regex_stack_limit mbstring.regex_retry_limit",
    ),
    (
        "session",
        "session.save_path session.name session.save_handler session.auto_start \
         session.gc_probability session.gc_divisor session.gc_maxlifetime \
         session.serialize_handler session.cookie_lifetime session.cookie_path \
         session.cookie_domain session.cookie_secure session.cookie_partitioned \
         session.cookie_httponly session.cookie_samesite session.use_cookies \
         session.use_only_cookies session.use_strict_mode session.referer_check \
         session.cache_limiter session.cache_expire session.use_trans_sid \
         session.sid_length session.sid_bits_per_character session.lazy_write \
         session.upload_progress.enabled session.upload_progress.cleanup \
         session.upload_progress.prefix session.upload_progress.name \
         session.upload_progress.freq session.upload_progress.min_freq",
    ),
    (
        "iconv",
        "iconv.input_encoding iconv.output_encoding iconv.internal_encoding",
    ),
    (
        "standard",
        "unserialize_max_depth user_agent from default_socket_timeout \
         auto_detect_line_endings assert.active assert.bail assert.warning \
         assert.callback assert.exception session.trans_sid_tags session.trans_sid_hosts \
         url_rewriter.tags url_rewriter.hosts",
    ),
    (
        "mysqlnd",
        "mysqlnd.collect_statistics mysqlnd.collect_memory_statistics mysqlnd.debug \
         mysqlnd.trace_alloc mysqlnd.net_cmd_buffer_size mysqlnd.net_read_buffer_size \
         mysqlnd.net_read_timeout mysqlnd.log_mask mysqlnd.mempool_default_size \
         mysqlnd.sha256_server_public_key",
    ),
    (
        "mysqli",
        "mysqli.max_links mysqli.max_persistent mysqli.allow_persistent \
         mysqli.rollback_on_cached_plink mysqli.default_host mysqli.default_user \
         mysqli.default_pw mysqli.default_port mysqli.default_socket \
         mysqli.allow_local_infile mysqli.local_infile_directory",
    ),
    (
        "odbc",
        "odbc.allow_persistent odbc.max_persistent odbc.max_links odbc.defaultlrl \
         odbc.defaultbinmode odbc.check_persistent odbc.default_cursortype",
    ),
    (
        "zend opcache",
        "opcache.enable opcache.use_cwd opcache.validate_timestamps \
         opcache.validate_permission opcache.validate_root opcache.dups_fix \
         opcache.revalidate_path opcache.log_verbosity_level opcache.memory_consumption \
         opcache.interned_strings_buffer opcache.max_accelerated_files \
         opcache.max_wasted_percentage opcache.force_restart_timeout \
         opcache.revalidate_freq opcache.file_update_protection \
         opcache.preferred_memory_model opcache.blacklist_filename opcache.max_file_size \
         opcache.protect_memory opcache.save_comments opcache.record_warnings \
         opcache.optimization_level opcache.opt_debug_level opcache.enable_file_override \
         opcache.enable_cli opcache.error_log opcache.restrict_api opcache.lockfile_path \
         opcache.file_cache opcache.file_cache_read_only opcache.file_cache_only \
         opcache.file_cache_consistency_checks opcache.huge_code_pages opcache.preload \
         opcache.preload_user opcache.jit opcache.jit_buffer_size opcache.jit_debug \
         opcache.jit_bisect_limit opcache.jit_prof_threshold opcache.jit_max_root_traces \
         opcache.jit_max_side_traces opcache.jit_max_exit_counters opcache.jit_hot_loop \
         opcache.jit_hot_func opcache.jit_hot_return opcache.jit_hot_side_exit \
         opcache.jit_blacklist_root_trace opcache.jit_blacklist_side_trace \
         opcache.jit_max_loop_unrolls opcache.jit_max_recursive_calls \
         opcache.jit_max_recursive_returns opcache.jit_max_polymorphic_calls \
         opcache.jit_max_trace_length",
    ),
    (
        "pgsql",
        "pgsql.allow_persistent pgsql.max_persistent pgsql.max_links \
         pgsql.auto_reset_persistent pgsql.ignore_notice pgsql.log_notice",
    ),
    ("phar", "phar.readonly phar.require_hash phar.cache_list"),
    (
        "soap",
        "soap.wsdl_cache_enabled soap.wsdl_cache_dir soap.wsdl_cache_ttl soap.wsdl_cache \
         soap.wsdl_cache_limit",
    ),
    ("tidy", "tidy.default_config tidy.clean_output"),
    (
        "exif",
        "exif.encode_unicode exif.decode_unicode_motorola exif.decode_unicode_intel \
         exif.encode_jis exif.decode_jis_motorola exif.decode_jis_intel",
    ),
];

/// The place of directive `name` in `module`'s order.
pub(super) fn rank(module: &str, name: &str) -> usize {
    INI_ORDER
        .iter()
        .find(|(m, _)| *m == module)
        .and_then(|(_, names)| names.split(' ').position(|n| n == name))
        .unwrap_or(usize::MAX)
}
