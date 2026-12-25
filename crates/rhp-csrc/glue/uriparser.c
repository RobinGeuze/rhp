/*
 * The layout of uriparser's structs and its codes as this C compiler sees them:
 * src/uriparser/sys.rs repeats the declarations, and its test compares.
 */
#include <stddef.h>
#include <uriparser/Uri.h>

#define N(m) offsetof(UriUriA, m)

void rhp_uriparser_layout(size_t *out)
{
	const size_t layout[] = {
		sizeof(UriUriA), N(scheme), N(userInfo), N(hostText), N(hostData.ip4),
		N(hostData.ip6), N(hostData.ipFuture), N(portText), N(pathHead), N(query),
		N(fragment), N(absolutePath), N(owner), N(reserved),
		sizeof(UriPathSegmentA), offsetof(UriPathSegmentA, next),
		sizeof(UriMemoryManager), offsetof(UriMemoryManager, free),
		URI_SUCCESS, URI_TRUE, URI_ERROR_SYNTAX, URI_ERROR_MALLOC, URI_ERROR_ADDBASE_REL_BASE,
		URI_ERROR_SETUSERINFO_HOST_NOT_SET, URI_ERROR_SETPORT_HOST_NOT_SET,
		URI_ERROR_SETHOST_USERINFO_SET, URI_ERROR_SETHOST_PORT_SET,
		URI_NORMALIZED, URI_RESOLVE_STRICTLY,
	};
	for (size_t i = 0; i < sizeof(layout) / sizeof(*layout); i++) {
		out[i] = layout[i];
	}
}
