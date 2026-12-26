/*
 * ext/sockets' C side: its constants (consts.h, generated from the stub)
 * evaluated against the system's socket headers, with the macros
 * php_sockets.h, multicast.h and php's configure add (non-Windows
 * branches).
 */
/* php's configure builds with _GNU_SOURCE on Linux (SCM_CREDENTIALS). */
#ifdef __linux__
# define _GNU_SOURCE 1
#endif
/* config.m4: the RFC 3542 IPv6 API on macOS. */
#ifdef __APPLE__
# define __APPLE_USE_RFC_3542 1
#endif
#include <sys/types.h>
#include <sys/socket.h>
#include <netdb.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <sys/un.h>
#include <arpa/inet.h>
#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#ifdef __APPLE__
# include <sys/sockio.h>
#endif
#include <net/if.h>
#ifdef __linux__
# include <linux/sock_diag.h>
# include <linux/filter.h>
# include <linux/if_packet.h>
# include <linux/if_ether.h>
# include <linux/udp.h>
# define LINUX 1
#endif

/* php's configure */
#define HAVE_IPV6 1
#define HAVE_SOCKETPAIR 1
#define HAVE_SHUTDOWN 1
#define HAVE_SOCKATMARK 1

/* php_sockets.h */
#ifndef MSG_EOF
# ifdef MSG_FIN
#  define MSG_EOF MSG_FIN
# endif
#endif
#ifndef MSG_WAITALL
# ifdef LINUX
#  define MSG_WAITALL 0x00000100
# else
#  define MSG_WAITALL 0x00000000
# endif
#endif
#define PHP_NORMAL_READ 0x0001
#define PHP_BINARY_READ 0x0002
#ifdef EINTR
# define PHP_SOCKET_EINTR EINTR
#endif
#ifdef EBADF
# define PHP_SOCKET_EBADF EBADF
#endif
#ifdef EACCES
# define PHP_SOCKET_EACCES EACCES
#endif
#ifdef EFAULT
# define PHP_SOCKET_EFAULT EFAULT
#endif
#ifdef EINVAL
# define PHP_SOCKET_EINVAL EINVAL
#endif
#ifdef ENFILE
# define PHP_SOCKET_ENFILE ENFILE
#endif
#ifdef EMFILE
# define PHP_SOCKET_EMFILE EMFILE
#endif
#ifdef ENAMETOOLONG
# define PHP_SOCKET_ENAMETOOLONG ENAMETOOLONG
#endif
#ifdef ENOTEMPTY
# define PHP_SOCKET_ENOTEMPTY ENOTEMPTY
#endif
#ifdef ELOOP
# define PHP_SOCKET_ELOOP ELOOP
#endif
#ifdef EWOULDBLOCK
# define PHP_SOCKET_EWOULDBLOCK EWOULDBLOCK
#endif
#ifdef EREMOTE
# define PHP_SOCKET_EREMOTE EREMOTE
#endif
#ifdef EUSERS
# define PHP_SOCKET_EUSERS EUSERS
#endif
#ifdef ENOTSOCK
# define PHP_SOCKET_ENOTSOCK ENOTSOCK
#endif
#ifdef EDESTADDRREQ
# define PHP_SOCKET_EDESTADDRREQ EDESTADDRREQ
#endif
#ifdef EMSGSIZE
# define PHP_SOCKET_EMSGSIZE EMSGSIZE
#endif
#ifdef EPROTOTYPE
# define PHP_SOCKET_EPROTOTYPE EPROTOTYPE
#endif
#ifdef ENOPROTOOPT
# define PHP_SOCKET_ENOPROTOOPT ENOPROTOOPT
#endif
#ifdef EPROTONOSUPPORT
# define PHP_SOCKET_EPROTONOSUPPORT EPROTONOSUPPORT
#endif
#ifdef ESOCKTNOSUPPORT
# define PHP_SOCKET_ESOCKTNOSUPPORT ESOCKTNOSUPPORT
#endif
#ifdef EOPNOTSUPP
# define PHP_SOCKET_EOPNOTSUPP EOPNOTSUPP
#endif
#ifdef EPFNOSUPPORT
# define PHP_SOCKET_EPFNOSUPPORT EPFNOSUPPORT
#endif
#ifdef EAFNOSUPPORT
# define PHP_SOCKET_EAFNOSUPPORT EAFNOSUPPORT
#endif
#ifdef EADDRINUSE
# define PHP_SOCKET_EADDRINUSE EADDRINUSE
#endif
#ifdef EADDRNOTAVAIL
# define PHP_SOCKET_EADDRNOTAVAIL EADDRNOTAVAIL
#endif
#ifdef ENETDOWN
# define PHP_SOCKET_ENETDOWN ENETDOWN
#endif
#ifdef ENETUNREACH
# define PHP_SOCKET_ENETUNREACH ENETUNREACH
#endif
#ifdef ENETRESET
# define PHP_SOCKET_ENETRESET ENETRESET
#endif
#ifdef ECONNABORTED
# define PHP_SOCKET_ECONNABORTED ECONNABORTED
#endif
#ifdef ECONNRESET
# define PHP_SOCKET_ECONNRESET ECONNRESET
#endif
#ifdef ENOBUFS
# define PHP_SOCKET_ENOBUFS ENOBUFS
#endif
#ifdef EISCONN
# define PHP_SOCKET_EISCONN EISCONN
#endif
#ifdef ENOTCONN
# define PHP_SOCKET_ENOTCONN ENOTCONN
#endif
#ifdef ESHUTDOWN
# define PHP_SOCKET_ESHUTDOWN ESHUTDOWN
#endif
#ifdef ETOOMANYREFS
# define PHP_SOCKET_ETOOMANYREFS ETOOMANYREFS
#endif
#ifdef ETIMEDOUT
# define PHP_SOCKET_ETIMEDOUT ETIMEDOUT
#endif
#ifdef ECONNREFUSED
# define PHP_SOCKET_ECONNREFUSED ECONNREFUSED
#endif
#ifdef EHOSTDOWN
# define PHP_SOCKET_EHOSTDOWN EHOSTDOWN
#endif
#ifdef EHOSTUNREACH
# define PHP_SOCKET_EHOSTUNREACH EHOSTUNREACH
#endif
#ifdef EALREADY
# define PHP_SOCKET_EALREADY EALREADY
#endif
#ifdef EINPROGRESS
# define PHP_SOCKET_EINPROGRESS EINPROGRESS
#endif
#ifdef EDQUOT
# define PHP_SOCKET_EDQUOT EDQUOT
#endif

/* multicast.h */
#if defined(MCAST_JOIN_GROUP) && !defined(__APPLE__) && !defined(__FreeBSD__)
# define RFC3678_API 1
# define HAS_MCAST_EXT 1
#elif defined(IP_ADD_SOURCE_MEMBERSHIP) && !defined(__APPLE__)
# define HAS_MCAST_EXT 1
#endif
#ifndef RFC3678_API
# define PHP_MCAST_JOIN_GROUP IP_ADD_MEMBERSHIP
# define PHP_MCAST_LEAVE_GROUP IP_DROP_MEMBERSHIP
# ifdef HAS_MCAST_EXT
#  define PHP_MCAST_BLOCK_SOURCE IP_BLOCK_SOURCE
#  define PHP_MCAST_UNBLOCK_SOURCE IP_UNBLOCK_SOURCE
#  define PHP_MCAST_JOIN_SOURCE_GROUP IP_ADD_SOURCE_MEMBERSHIP
#  define PHP_MCAST_LEAVE_SOURCE_GROUP IP_DROP_SOURCE_MEMBERSHIP
# endif
#else
# define PHP_MCAST_JOIN_GROUP MCAST_JOIN_GROUP
# define PHP_MCAST_LEAVE_GROUP MCAST_LEAVE_GROUP
# define PHP_MCAST_BLOCK_SOURCE MCAST_BLOCK_SOURCE
# define PHP_MCAST_UNBLOCK_SOURCE MCAST_UNBLOCK_SOURCE
# define PHP_MCAST_JOIN_SOURCE_GROUP MCAST_JOIN_SOURCE_GROUP
# define PHP_MCAST_LEAVE_SOURCE_GROUP MCAST_LEAVE_SOURCE_GROUP
#endif

typedef void (*rhp_sockets_const_cb)(void *ctx, const char *name, long long value);

/* Every constant php registers on this platform, in its order. */
void rhp_sockets_constants(rhp_sockets_const_cb cb, void *ctx)
{
#define RHP_SOCKETS_INT(name, value) cb(ctx, name, (long long)(value));
#include "consts.h"
#undef RHP_SOCKETS_INT
}

/* php_network_gethostbyname for php_set_inet_addr: 1 and the first
 * address, 2 for a non-AF_INET answer, 0 when the lookup failed (h_errno
 * says why: rhp_sockets_h_errno). */
int rhp_sockets_gethostbyname(const char *name, struct in_addr *out)
{
	struct hostent *h = gethostbyname(name);
	if (!h) {
		return 0;
	}
	if (h->h_addrtype != AF_INET) {
		return 2;
	}
	memcpy(out, h->h_addr_list[0], h->h_length);
	return 1;
}

int rhp_sockets_h_errno(void)
{
	return h_errno;
}

/* ------------------------------------------------------------------ */
/* multicast.c                                                         */
/* ------------------------------------------------------------------ */

/* What the functions below return besides setsockopt()'s 0 and -1; the
 * caller has the message. */
#define RHP_SOCKETS_NO_ADDR -2     /* php_if_index_to_addr4 failed (errno) */
#define RHP_SOCKETS_BAD_FAMILY -3  /* "inapplicable to this socket type" */
#define RHP_SOCKETS_NO_IPV6 -4     /* "This platform does not support ..." */
#define RHP_SOCKETS_LIST_FAILED -5 /* "Failed obtaining interfaces list" */
#define RHP_SOCKETS_NO_INDEX -6    /* "Error converting interface name ..." */
#define RHP_SOCKETS_NOT_FOUND -7   /* "The interface with IP address ..." */

/* php_if_index_to_addr4 */
int rhp_sockets_if_index_to_addr4(int fd, unsigned if_index, struct in_addr *out_addr)
{
	struct ifreq if_req;

	if (if_index == 0) {
		out_addr->s_addr = INADDR_ANY;
		return 0;
	}

	memset(&if_req, 0, sizeof(if_req));
#if defined(SIOCGIFNAME)
	if_req.ifr_ifindex = if_index;
	if (ioctl(fd, SIOCGIFNAME, &if_req) == -1) {
#else
	if (if_indextoname(if_index, if_req.ifr_name) == NULL) {
#endif
		return RHP_SOCKETS_NO_ADDR;
	}

	if (ioctl(fd, SIOCGIFADDR, &if_req) == -1) {
		return RHP_SOCKETS_NO_ADDR;
	}

	memcpy(out_addr, &((struct sockaddr_in *) &if_req.ifr_addr)->sin_addr,
		sizeof *out_addr);
	return 0;
}

/* php_add4_to_if_index */
int rhp_sockets_add4_to_if_index(int fd, const struct in_addr *addr, unsigned *if_index)
{
	struct ifconf if_conf = {0};
	char *buf = NULL, *p;
	int size = 0, lastsize = 0, ret = RHP_SOCKETS_NOT_FOUND;
	size_t entry_len;

	if (addr->s_addr == INADDR_ANY) {
		*if_index = 0;
		return 0;
	}

	for (;;) {
		size += 5 * sizeof(struct ifreq);
		buf = calloc(size, 1);
		if (!buf) {
			return RHP_SOCKETS_LIST_FAILED;
		}
		if_conf.ifc_len = size;
		if_conf.ifc_buf = buf;

		if (ioctl(fd, SIOCGIFCONF, (char*)&if_conf) == -1 &&
				(errno != EINVAL || lastsize != 0)) {
			int e = errno;
			free(buf);
			errno = e;
			return RHP_SOCKETS_LIST_FAILED;
		}

		if (if_conf.ifc_len == lastsize) {
			/* not increasing anymore */
			break;
		}
		lastsize = if_conf.ifc_len;
		free(buf);
		buf = NULL;
	}

	for (p = if_conf.ifc_buf;
		 p < ((char *)if_conf.ifc_buf) + if_conf.ifc_len;
		 p += entry_len) {
		/* p may be misaligned on macos, and its last entry shorter than a
		 * struct ifreq. */
		struct ifreq cur_req;
		size_t left = (size_t)(((char *)if_conf.ifc_buf) + size - p);
		memset(&cur_req, 0, sizeof(cur_req));
		memcpy(&cur_req, p, left < sizeof(cur_req) ? left : sizeof(cur_req));

#ifdef __APPLE__
		entry_len = cur_req.ifr_addr.sa_len + sizeof(cur_req.ifr_name);
#else
		/* if there's no sa_len, assume the ifr_addr field is a sockaddr */
		entry_len = sizeof(struct sockaddr) + sizeof(cur_req.ifr_name);
#endif
		if (entry_len < sizeof(cur_req)) {
			entry_len = sizeof(cur_req);
		}

		if ((((struct sockaddr*)&cur_req.ifr_addr)->sa_family == AF_INET) &&
				(((struct sockaddr_in*)&cur_req.ifr_addr)->sin_addr.s_addr ==
					addr->s_addr)) {
#if defined(SIOCGIFINDEX)
			if (ioctl(fd, SIOCGIFINDEX, (char*)&cur_req) == -1) {
				ret = RHP_SOCKETS_NO_INDEX;
			} else {
				*if_index = cur_req.ifr_ifindex;
				ret = 0;
			}
#else
			unsigned index_tmp;
			if ((index_tmp = if_nametoindex(cur_req.ifr_name)) == 0) {
				ret = RHP_SOCKETS_NO_INDEX;
			} else {
				*if_index = index_tmp;
				ret = 0;
			}
#endif
			break;
		}
	}
	{
		int e = errno;
		free(buf);
		errno = e;
	}
	return ret;
}

/* _php_mcast_join_leave: `type` is the socket's family. */
int rhp_sockets_mcast_join_leave(int fd, int type, int level,
	const struct sockaddr_storage *group, socklen_t group_len, unsigned if_index, int join)
{
#ifdef RFC3678_API
	struct group_req greq;
	(void)type;
	memset(&greq, 0, sizeof(greq));
	memcpy(&greq.gr_group, group, group_len);
	greq.gr_interface = if_index;
	return setsockopt(fd, level, join ? MCAST_JOIN_GROUP : MCAST_LEAVE_GROUP,
			(char*)&greq, sizeof(greq));
#else
	(void)group_len;
	if (type == AF_INET) {
		struct ip_mreq mreq;
		memset(&mreq, 0, sizeof(mreq));
		if (if_index != 0) {
			if (rhp_sockets_if_index_to_addr4(fd, if_index, &mreq.imr_interface) != 0) {
				return RHP_SOCKETS_NO_ADDR;
			}
		} else {
			mreq.imr_interface.s_addr = htonl(INADDR_ANY);
		}
		mreq.imr_multiaddr = ((const struct sockaddr_in*)group)->sin_addr;
		return setsockopt(fd, level, join ? IP_ADD_MEMBERSHIP : IP_DROP_MEMBERSHIP,
				(char*)&mreq, sizeof(mreq));
	} else if (type == AF_INET6) {
		struct ipv6_mreq mreq;
		memset(&mreq, 0, sizeof(mreq));
		mreq.ipv6mr_multiaddr = ((const struct sockaddr_in6*)group)->sin6_addr;
		mreq.ipv6mr_interface = if_index;
		return setsockopt(fd, level, join ? IPV6_JOIN_GROUP : IPV6_LEAVE_GROUP,
				(char*)&mreq, sizeof(mreq));
	}
	return RHP_SOCKETS_BAD_FAMILY;
#endif
}

/* _php_mcast_source_op: `op` is 0 join, 1 leave, 2 block, 3 unblock. */
int rhp_sockets_mcast_source_op(int fd, int type, int level,
	const struct sockaddr_storage *group, socklen_t group_len,
	const struct sockaddr_storage *source, socklen_t source_len,
	unsigned if_index, int op)
{
#if defined(RFC3678_API)
	static const int ops[] = {MCAST_JOIN_SOURCE_GROUP, MCAST_LEAVE_SOURCE_GROUP,
		MCAST_BLOCK_SOURCE, MCAST_UNBLOCK_SOURCE};
	struct group_source_req gsreq;
	(void)type;
	memset(&gsreq, 0, sizeof(gsreq));
	memcpy(&gsreq.gsr_group, group, group_len);
	memcpy(&gsreq.gsr_source, source, source_len);
	gsreq.gsr_interface = if_index;
	return setsockopt(fd, level, ops[op], (char*)&gsreq, sizeof(gsreq));
#elif defined(HAS_MCAST_EXT)
	static const int ops[] = {IP_ADD_SOURCE_MEMBERSHIP, IP_DROP_SOURCE_MEMBERSHIP,
		IP_BLOCK_SOURCE, IP_UNBLOCK_SOURCE};
	(void)group_len;
	(void)source_len;
	if (type == AF_INET) {
		struct ip_mreq_source mreqs;
		memset(&mreqs, 0, sizeof(mreqs));
		mreqs.imr_multiaddr = ((const struct sockaddr_in*)group)->sin_addr;
		mreqs.imr_sourceaddr = ((const struct sockaddr_in*)source)->sin_addr;
		if (if_index != 0) {
			if (rhp_sockets_if_index_to_addr4(fd, if_index, &mreqs.imr_interface) != 0) {
				return RHP_SOCKETS_NO_ADDR;
			}
		} else {
			mreqs.imr_interface.s_addr = htonl(INADDR_ANY);
		}
		return setsockopt(fd, level, ops[op], (char*)&mreqs, sizeof(mreqs));
	}
	return type == AF_INET6 ? RHP_SOCKETS_NO_IPV6 : RHP_SOCKETS_BAD_FAMILY;
#else
	(void)fd; (void)type; (void)level; (void)group; (void)group_len;
	(void)source; (void)source_len; (void)if_index; (void)op;
	return RHP_SOCKETS_BAD_FAMILY;
#endif
}

/* socket_set_option's SO_ATTACH_REUSEPORT_CBPF with a filter: setsockopt()'s
 * result, or 1 for a filter php does not know. */
int rhp_sockets_attach_cbpf(int fd, int level, unsigned k)
{
#ifdef SO_ATTACH_REUSEPORT_CBPF
	struct sock_filter cbpf[8] = {{0}};
	struct sock_fprog bpfprog;

	switch (k) {
		case SKF_AD_CPU:
		case SKF_AD_QUEUE:
			cbpf[0].code = (BPF_LD|BPF_W|BPF_ABS);
			cbpf[0].k = (unsigned)(SKF_AD_OFF + k);
			cbpf[1].code = (BPF_RET|BPF_A);
			bpfprog.len = 2;
			break;
		default:
			return 1;
	}
	bpfprog.filter = cbpf;
	return setsockopt(fd, level, SO_ATTACH_REUSEPORT_CBPF, &bpfprog, sizeof(bpfprog));
#else
	(void)fd; (void)level; (void)k;
	return 1;
#endif
}
