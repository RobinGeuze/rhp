/*
 * lexbor's url module as src/lexbor/url.rs sees it: opaque pointers, and the
 * calls and field reads of php's ext/uri/uri_parser_whatwg.c. The Rust side
 * upholds the pointers' lifetimes and passes text that ends in a NUL, as a
 * zend_string does.
 */
#include <string.h>
#include "lexbor/core/conv.h"
#include "lexbor/core/lexbor.h"
#include "lexbor/url/url.h"
#include "lexbor/unicode/idna.h"

/* uri_parser_whatwg.c's thread-local state. */
typedef struct {
	lexbor_mraw_t      mraw;
	lxb_url_parser_t   parser;
	lxb_unicode_idna_t idna;
	uint8_t            map[256];
} rhp_url_arena_t;

typedef bool (*rhp_url_write_f)(const uint8_t *data, size_t length, void *ctx);

typedef struct {
	const uint8_t *data;
	size_t         length;
} rhp_url_text_t;

/* php_uri_property_name's order. */
enum { SCHEME, USERNAME, PASSWORD, HOST, PORT, PATH, QUERY, FRAGMENT };

/* --- RINIT and post_deactivate ------------------------------------------- */

void rhp_url_arena_free(rhp_url_arena_t *a)
{
	lxb_unicode_idna_destroy(&a->idna, false);
	lxb_url_parser_destroy(&a->parser, false);
	lexbor_mraw_destroy(&a->mraw, false);
	lexbor_free(a);
}

rhp_url_arena_t *rhp_url_arena_new(void)
{
	rhp_url_arena_t *a = lexbor_calloc(1, sizeof(*a));

	if (a == NULL) {
		return NULL;
	}
	if (lexbor_mraw_init(&a->mraw, 8192) != LXB_STATUS_OK
		|| lxb_url_parser_init(&a->parser, &a->mraw) != LXB_STATUS_OK
		|| lxb_unicode_idna_init(&a->idna) != LXB_STATUS_OK) {
		rhp_url_arena_free(a);
		return NULL;
	}
	memcpy(a->map, lxb_url_get_percent_encoding_map(), sizeof(a->map));
	a->map['%'] = -1; /* % is percent-encoded */
	return a;
}

/* --- the error log -------------------------------------------------------- */

size_t rhp_url_log_length(const rhp_url_arena_t *a)
{
	return a->parser.log == NULL ? 0 : lexbor_plog_length(a->parser.log);
}

/* The entry's error type; `*data` is where the error is. */
unsigned rhp_url_log_entry(const rhp_url_arena_t *a, size_t i, const uint8_t **data)
{
	const lexbor_plog_entry_t *e = lexbor_array_obj_get(&a->parser.log->list, i);

	*data = e->data;
	return e->id;
}

void rhp_url_log_clean(rhp_url_arena_t *a)
{
	if (a->parser.log != NULL) {
		lexbor_plog_clean(a->parser.log);
	}
}

/* The text the parser worked on when it had to strip tabs and newlines. */
const uint8_t *rhp_url_buffer(const rhp_url_arena_t *a)
{
	return a->parser.buffer;
}

/* The bytes from `p` to the end of the arena's chunk that holds it, or 0. */
size_t rhp_url_chunk_room(const rhp_url_arena_t *a, const uint8_t *p)
{
	const uintptr_t at = (uintptr_t) p;

	for (const lexbor_mem_chunk_t *c = a->mraw.mem->chunk_first; c != NULL; c = c->next) {
		const uintptr_t begin = (uintptr_t) c->data;

		if (at >= begin && at - begin < c->size) {
			return c->size - (at - begin);
		}
	}
	return 0;
}

int rhp_url_error_types(void)
{
	return LXB_URL_ERROR_TYPE__LAST_ENTRY;
}

/* --- URLs ------------------------------------------------------------------ */

lxb_url_t *rhp_url_parse(rhp_url_arena_t *a, const lxb_url_t *base, const uint8_t *data, size_t length)
{
	lxb_url_parser_clean(&a->parser);
	return lxb_url_parse(&a->parser, base, data, length);
}

/* The empty URL that php_uri_parser_whatwg_build_from_zval() fills. */
lxb_url_t *rhp_url_new(rhp_url_arena_t *a, bool special)
{
	lxb_url_t *url;

	lxb_url_parser_clean(&a->parser);
	url = lexbor_mraw_calloc(&a->mraw, sizeof(*url));
	if (url == NULL) {
		return NULL;
	}
	url->mraw = &a->mraw;
	if (!special) {
		url->scheme.type = LXB_URL_SCHEMEL_TYPE__UNKNOWN;
	}
	return url;
}

lxb_url_t *rhp_url_clone(rhp_url_arena_t *a, const lxb_url_t *url)
{
	return lxb_url_clone(&a->mraw, url);
}

void rhp_url_free(lxb_url_t *url)
{
	lxb_url_destroy(url);
}

/* php_uri_parser_whatwg_*_write, but the port's; `data` is never NULL. */
bool rhp_url_set(rhp_url_arena_t *a, lxb_url_t *url, int component, const uint8_t *data, size_t length)
{
	lxb_url_parser_t *parser = &a->parser;
	lxb_status_t status;

	lxb_url_parser_clean(parser);
	switch (component) {
		case SCHEME:
			status = lxb_url_api_protocol_set(url, parser, data, length);
			break;
		case USERNAME:
			status = lxb_url_api_username_set(url, data, length);
			break;
		case PASSWORD:
			status = lxb_url_api_password_set(url, data, length);
			break;
		case HOST:
			status = lxb_url_api_hostname_set(url, parser, data, length);
			break;
		case PATH:
			status = lxb_url_api_pathname_set(url, parser, data, length);
			break;
		case QUERY:
			status = lxb_url_api_search_set(url, parser, data, length);
			break;
		case FRAGMENT:
			status = lxb_url_api_hash_set(url, parser, data, length);
			break;
		default:
			return false;
	}
	return status == LXB_STATUS_OK;
}

/* php_uri_parser_whatwg_port_write; `digits` of length 0 is no port. */
bool rhp_url_set_port(rhp_url_arena_t *a, lxb_url_t *url, const uint8_t *digits, size_t length)
{
	lexbor_str_t str = {0};

	if (length > 0) {
		/* zval_long_or_null_to_lexbor_str: the arena keeps the text. */
		if (lexbor_str_init_append(&str, &a->mraw, digits, length) == NULL) {
			return false;
		}
	} else {
		str.data = (lxb_char_t *) "";
	}
	lxb_url_parser_clean(&a->parser);
	return lxb_url_api_port_set(url, &a->parser, str.data, str.length) == LXB_STATUS_OK;
}

/* lxb_url_parse_basic() from the state that src/lexbor/url.rs's State names. */
bool rhp_url_parse_basic(rhp_url_arena_t *a, lxb_url_t *url, const lxb_url_t *base,
	const uint8_t *data, size_t length, int state)
{
	static const lxb_url_state_t states[] = {
		LXB_URL_STATE_NO_SCHEME_STATE, LXB_URL_STATE_PATH_START_STATE,
		LXB_URL_STATE_FILE_STATE, LXB_URL_STATE_OPAQUE_PATH_STATE,
	};

	lxb_url_parser_clean(&a->parser);
	return lxb_url_parse_basic(&a->parser, url, base, data, length,
		states[state], LXB_ENCODING_UTF_8) == LXB_STATUS_OK;
}

void rhp_url_set_null(lxb_url_t *url, int component)
{
	switch (component) {
		case PATH:
			lxb_url_path_set_null(url);
			break;
		case QUERY:
			lxb_url_query_set_null(url);
			break;
		case FRAGMENT:
			lxb_url_fragment_set_null(url);
			break;
	}
}

/* A component's text; its data is NULL when the URL has none. Not the host
 * and the port. */
rhp_url_text_t rhp_url_text(const lxb_url_t *url, int component)
{
	const lexbor_str_t *str;

	switch (component) {
		case SCHEME:
			str = &url->scheme.name;
			break;
		case USERNAME:
			str = &url->username;
			break;
		case PASSWORD:
			str = &url->password;
			break;
		case PATH:
			str = &url->path.str;
			break;
		case QUERY:
			str = &url->query;
			break;
		case FRAGMENT:
			str = &url->fragment;
			break;
		default:
			return (rhp_url_text_t) {NULL, 0};
	}
	return (rhp_url_text_t) {str->data, str->length};
}

/* The port, or -1. */
int rhp_url_port(const lxb_url_t *url)
{
	return url->has_port ? url->port : -1;
}

/* src/lexbor/url.rs's HostType. */
int rhp_url_host_type(const lxb_url_t *url)
{
	switch (url->host.type) {
		case LXB_URL_HOST_TYPE_DOMAIN:
			return 1;
		case LXB_URL_HOST_TYPE_OPAQUE:
			return 2;
		case LXB_URL_HOST_TYPE_IPV4:
			return 3;
		case LXB_URL_HOST_TYPE_IPV6:
			return 4;
		case LXB_URL_HOST_TYPE_EMPTY:
			return 5;
		default:
			return 0;
	}
}

bool rhp_url_is_special(const lxb_url_t *url)
{
	return lxb_url_is_special(url);
}

bool rhp_url_is_file(const lxb_url_t *url)
{
	return url->scheme.type == LXB_URL_SCHEMEL_TYPE_FILE;
}

bool rhp_url_has_opaque_path(const lxb_url_t *url)
{
	return url->path.opaque;
}

/* --- serialization ---------------------------------------------------------- */

typedef struct {
	rhp_url_write_f write;
	void            *ctx;
} rhp_url_sink_t;

/* serialize_to_smart_str_callback */
static lxb_status_t sink_write(const lxb_char_t *data, size_t length, void *ctx)
{
	const rhp_url_sink_t *sink = ctx;

	if (data != NULL && length > 0) {
		sink->write(data, length, sink->ctx);
	}
	return LXB_STATUS_OK;
}

/* What an error leaves unwritten is missing from the text, as in php. */
void rhp_url_serialize(rhp_url_arena_t *a, const lxb_url_t *url, bool unicode, bool exclude_fragment,
	rhp_url_write_f write, void *ctx)
{
	rhp_url_sink_t sink = {write, ctx};

	if (unicode) {
		(void) lxb_url_serialize_idna(&a->idna, url, sink_write, &sink, exclude_fragment);
		lxb_unicode_idna_clean(&a->idna);
	} else {
		(void) lxb_url_serialize(url, sink_write, &sink, exclude_fragment);
	}
}

void rhp_url_serialize_host(rhp_url_arena_t *a, const lxb_url_t *url, bool unicode,
	rhp_url_write_f write, void *ctx)
{
	rhp_url_sink_t sink = {write, ctx};

	if (unicode) {
		(void) lxb_url_serialize_host_unicode(&a->idna, &url->host, sink_write, &sink);
		lxb_unicode_idna_clean(&a->idna);
	} else {
		(void) lxb_url_serialize_host(&url->host, sink_write, &sink);
	}
}

/* --- without a URL ----------------------------------------------------------- */

/* Whether `data` is an IPv6 address. If not, `*error` is the type of the
 * error, which leaves the log, or -1. */
bool rhp_url_parse_ipv6(rhp_url_arena_t *a, const uint8_t *data, size_t length, int *error)
{
	uint16_t ipv6[8];
	const lexbor_plog_entry_t *e;

	*error = -1;
	if (lxb_url_parse_host_ipv6(&a->parser, data, length, ipv6) == LXB_STATUS_OK) {
		return true;
	}
	if (a->parser.log != NULL && (e = lexbor_array_obj_pop(&a->parser.log->list)) != NULL) {
		*error = (int) e->id;
	}
	return false;
}

/* php_uri_parser_whatwg_percent_encode_component, with src/lexbor/url.rs's
 * EncodeSet. */
bool rhp_url_percent_encode(rhp_url_arena_t *a, const uint8_t *data, size_t length, int set,
	rhp_url_write_f write, void *ctx)
{
	static const lxb_url_map_type_t maps[] = {
		LXB_URL_MAP_USERINFO, LXB_URL_MAP_C0, LXB_URL_MAP_PATH, LXB_URL_MAP_PATH,
		LXB_URL_MAP_QUERY, LXB_URL_MAP_SPECIAL_QUERY, LXB_URL_MAP_X_WWW_FORM, LXB_URL_MAP_FRAGMENT,
	};
	const bool segment = set == 3;
	const lxb_url_map_type_t map = maps[set];
	lexbor_str_t str = {0};
	lxb_status_t status;

	if (segment) {
		a->map['/'] |= LXB_URL_MAP_PATH;
	}
	status = lxb_url_percent_encode_utf_8(data, length, &str, &a->mraw, a->map, map,
		map == LXB_URL_MAP_X_WWW_FORM);
	if (segment) {
		a->map['/'] &= ~LXB_URL_MAP_PATH;
	}
	if (status == LXB_STATUS_OK && str.length > 0) {
		write(str.data, str.length, ctx);
	}
	lexbor_str_destroy(&str, &a->mraw, false);
	return status == LXB_STATUS_OK;
}
