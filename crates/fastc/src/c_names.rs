//! C identifier hygiene for generated code.
//!
//! fastC names are emitted into C verbatim wherever possible, so the
//! generated header documents the same API the `.fc` source declares
//! (`pub fn calculate` is `calculate` in C). That breaks when a fastC
//! name is also something the C side already owns: a keyword
//! (`fn double(...)`), a C library function the compiler knows as a
//! builtin (`fn pow(base: i32, exp: i32)` is an *incompatible
//! redeclaration* of `double pow(double, double)`, issue #57), a
//! POSIX function pulled in by `fastc_runtime.h` (`read`, `time`,
//! `div`), a macro (`errno`, `EOF`, `stdin`), or the runtime's own
//! `fc_` namespace.
//!
//! Those names are renamed by prefixing [`RENAME_PREFIX`]; everything
//! else passes through untouched. Renaming is deterministic and
//! injective (an unreserved name never starts with `fc_`), so every
//! declaration and use site can apply it independently without a
//! shared table. Names declared inside `extern "C"` blocks are never
//! renamed: they *are* C names.
//!
//! Two strengths apply:
//! - [`c_global_name`] for file-scope names (functions, structs,
//!   enums, enum variants, consts): renamed if they collide with
//!   anything above.
//! - [`c_local_name`] for parameters and locals: a local may legally
//!   shadow a library function, so only keywords, object-like macros and
//!   reserved spellings (which would clash with compiler temporaries and
//!   runtime helpers) are renamed.
//! - [`c_field_name`] for struct fields: only keywords and object-like
//!   macros.
//!
//! The library tables were generated on glibc from `fastc_runtime.h`
//! plus every C11 standard header and the POSIX headers the runtime
//! includes (`clang -std=c11 -E -dM` for macros, `-Xclang -ast-dump`
//! for declarations), dropping `_`-prefixed names. Other libcs expose
//! mostly the same C11/POSIX names; `BSD_LIBRARY_NAMES` adds the
//! macOS / BSD extensions most likely to collide with a user's name.

/// Prefix applied to a fastC name that collides with a reserved C name.
/// Matches the `fc_user_main` spelling the emitter already uses for the
/// user's `main`.
pub const RENAME_PREFIX: &str = "fc_user_";

/// C spelling for a file-scope fastC name (function, struct, enum,
/// enum variant, const).
pub fn c_global_name(name: &str) -> String {
    if is_reserved_global(name) {
        format!("{RENAME_PREFIX}{name}")
    } else {
        name.to_string()
    }
}

/// C spelling for a parameter, local binding or struct field.
pub fn c_local_name(name: &str) -> String {
    if is_reserved_local(name) {
        format!("{RENAME_PREFIX}{name}")
    } else {
        name.to_string()
    }
}

/// C spelling for a struct field. Fields live in their struct's own
/// namespace, so only keywords and object-like macros (which expand
/// even after `.`) need renaming.
pub fn c_field_name(name: &str) -> String {
    if C_KEYWORDS.contains(&name) || C_OBJECT_MACROS.binary_search(&name).is_ok() {
        format!("{RENAME_PREFIX}{name}")
    } else {
        name.to_string()
    }
}

/// True when `name` is declared by the C library headers generated code
/// includes (as opposed to the fastC runtime's own `fc_` helpers).
pub fn is_c_library_name(name: &str) -> bool {
    C_LIBRARY_NAMES.binary_search(&name).is_ok() || C_OBJECT_MACROS.binary_search(&name).is_ok()
}

/// True when `name` cannot be used as-is for a file-scope C identifier.
pub fn is_reserved_global(name: &str) -> bool {
    is_declared_by_headers(name) || BSD_LIBRARY_NAMES.binary_search(&name).is_ok()
}

/// True when the headers generated code includes (on glibc), or the
/// runtime, already declare `name`, so an `extern "C"` item with that
/// name needs no declaration of its own.
pub fn is_declared_by_headers(name: &str) -> bool {
    is_reserved_local(name) || C_LIBRARY_NAMES.binary_search(&name).is_ok()
}

/// True when `name` cannot be used as-is even for a block-scope C
/// identifier.
pub fn is_reserved_local(name: &str) -> bool {
    reserved_spelling(name)
        || C_KEYWORDS.contains(&name)
        || C_OBJECT_MACROS.binary_search(&name).is_ok()
}

/// Spellings C reserves for the implementation (`__x`, `_X`), plus the
/// fastC runtime's own namespace (`fc_`, `FC_`, `FASTC_`), which also
/// covers the compiler's generated helpers.
fn reserved_spelling(name: &str) -> bool {
    let mut chars = name.chars();
    if chars.next() == Some('_')
        && let Some(c) = chars.next()
        && (c == '_' || c.is_ascii_uppercase())
    {
        return true;
    }
    name.starts_with("fc_") || name.starts_with("FC_") || name.starts_with("FASTC_")
}

/// C11 keywords, plus the C23 / GNU spellings a newer default `-std`
/// would treat as keywords.
#[rustfmt::skip]
pub(crate) const C_KEYWORDS: &[&str] = &[
    "_Alignas", "_Alignof", "_Atomic", "_Bool", "_Complex", "_Generic", "_Imaginary", "_Noreturn",
    "_Static_assert", "_Thread_local", "alignas", "alignof", "asm", "auto", "bool", "break",
    "case", "char", "const", "constexpr", "continue", "default", "do", "double", "else", "enum",
    "extern", "false", "float", "for", "goto", "if", "inline", "int", "long", "nullptr",
    "register", "restrict", "return", "short", "signed", "sizeof", "static", "static_assert",
    "struct", "switch", "thread_local", "true", "typedef", "typeof", "typeof_unqual", "union",
    "unsigned", "void", "volatile", "while",
];

/// Object-like macros visible to generated code. These expand wherever
/// the token appears, so even a local variable or struct field with one
/// of these names breaks the C.
#[rustfmt::skip]
pub(crate) const C_OBJECT_MACROS: &[&str] = &[
    "ACCESSPERMS", "AF_ALG", "AF_APPLETALK", "AF_ASH", "AF_ATMPVC", "AF_ATMSVC", "AF_AX25",
    "AF_BLUETOOTH", "AF_BRIDGE", "AF_CAIF", "AF_CAN", "AF_DECnet", "AF_ECONET", "AF_FILE", "AF_IB",
    "AF_IEEE802154", "AF_INET", "AF_INET6", "AF_IPX", "AF_IRDA", "AF_ISDN", "AF_IUCV", "AF_KCM",
    "AF_KEY", "AF_LLC", "AF_LOCAL", "AF_MAX", "AF_MCTP", "AF_MPLS", "AF_NETBEUI", "AF_NETLINK",
    "AF_NETROM", "AF_NFC", "AF_PACKET", "AF_PHONET", "AF_PPPOX", "AF_QIPCRTR", "AF_RDS", "AF_ROSE",
    "AF_ROUTE", "AF_RXRPC", "AF_SECURITY", "AF_SMC", "AF_SNA", "AF_TIPC", "AF_UNIX", "AF_UNSPEC",
    "AF_VSOCK", "AF_WANPIPE", "AF_X25", "AF_XDP", "AIO_PRIO_DELTA_MAX", "AI_ADDRCONFIG", "AI_ALL",
    "AI_CANONNAME", "AI_NUMERICHOST", "AI_NUMERICSERV", "AI_PASSIVE", "AI_V4MAPPED", "ALLPERMS",
    "ATOMIC_BOOL_LOCK_FREE", "ATOMIC_CHAR16_T_LOCK_FREE", "ATOMIC_CHAR32_T_LOCK_FREE",
    "ATOMIC_CHAR_LOCK_FREE", "ATOMIC_FLAG_INIT", "ATOMIC_INT_LOCK_FREE", "ATOMIC_LLONG_LOCK_FREE",
    "ATOMIC_LONG_LOCK_FREE", "ATOMIC_POINTER_LOCK_FREE", "ATOMIC_SHORT_LOCK_FREE",
    "ATOMIC_WCHAR_T_LOCK_FREE", "BC_BASE_MAX", "BC_DIM_MAX", "BC_SCALE_MAX", "BC_STRING_MAX",
    "BIG_ENDIAN", "BUFSIZ", "BUS_ADRALN", "BUS_ADRERR", "BUS_MCEERR_AO", "BUS_MCEERR_AR",
    "BUS_OBJERR", "BYTE_ORDER", "CHARCLASS_NAME_MAX", "CHAR_BIT", "CHAR_MAX", "CHAR_MIN",
    "CLD_CONTINUED", "CLD_DUMPED", "CLD_EXITED", "CLD_KILLED", "CLD_STOPPED", "CLD_TRAPPED",
    "CLOCKS_PER_SEC", "CLOCK_BOOTTIME", "CLOCK_BOOTTIME_ALARM", "CLOCK_MONOTONIC",
    "CLOCK_MONOTONIC_COARSE", "CLOCK_MONOTONIC_RAW", "CLOCK_PROCESS_CPUTIME_ID", "CLOCK_REALTIME",
    "CLOCK_REALTIME_ALARM", "CLOCK_REALTIME_COARSE", "CLOCK_TAI", "CLOCK_THREAD_CPUTIME_ID",
    "COLL_WEIGHTS_MAX", "DBL_DECIMAL_DIG", "DBL_DIG", "DBL_EPSILON", "DBL_HAS_SUBNORM",
    "DBL_MANT_DIG", "DBL_MAX", "DBL_MAX_10_EXP", "DBL_MAX_EXP", "DBL_MIN", "DBL_MIN_10_EXP",
    "DBL_MIN_EXP", "DBL_TRUE_MIN", "DECIMAL_DIG", "DEFFILEMODE", "DELAYTIMER_MAX", "E2BIG",
    "EACCES", "EADDRINUSE", "EADDRNOTAVAIL", "EADV", "EAFNOSUPPORT", "EAGAIN", "EAI_AGAIN",
    "EAI_BADFLAGS", "EAI_FAIL", "EAI_FAMILY", "EAI_MEMORY", "EAI_NONAME", "EAI_OVERFLOW",
    "EAI_SERVICE", "EAI_SOCKTYPE", "EAI_SYSTEM", "EALREADY", "EBADE", "EBADF", "EBADFD", "EBADMSG",
    "EBADR", "EBADRQC", "EBADSLT", "EBFONT", "EBUSY", "ECANCELED", "ECHILD", "ECHRNG", "ECOMM",
    "ECONNABORTED", "ECONNREFUSED", "ECONNRESET", "EDEADLK", "EDEADLOCK", "EDESTADDRREQ", "EDOM",
    "EDOTDOT", "EDQUOT", "EEXIST", "EFAULT", "EFBIG", "EFSBADCRC", "EFSCORRUPTED", "EHOSTDOWN",
    "EHOSTUNREACH", "EHWPOISON", "EIDRM", "EILSEQ", "EINPROGRESS", "EINTR", "EINVAL", "EIO",
    "EISCONN", "EISDIR", "EISNAM", "EKEYEXPIRED", "EKEYREJECTED", "EKEYREVOKED", "EL2HLT",
    "EL2NSYNC", "EL3HLT", "EL3RST", "ELIBACC", "ELIBBAD", "ELIBEXEC", "ELIBMAX", "ELIBSCN",
    "ELNRNG", "ELOOP", "EMEDIUMTYPE", "EMFILE", "EMLINK", "EMSGSIZE", "EMULTIHOP", "ENAMETOOLONG",
    "ENAVAIL", "ENETDOWN", "ENETRESET", "ENETUNREACH", "ENFILE", "ENOANO", "ENOBUFS", "ENOCSI",
    "ENODATA", "ENODEV", "ENOENT", "ENOEXEC", "ENOKEY", "ENOLCK", "ENOLINK", "ENOMEDIUM", "ENOMEM",
    "ENOMSG", "ENONET", "ENOPKG", "ENOPROTOOPT", "ENOSPC", "ENOSR", "ENOSTR", "ENOSYS", "ENOTBLK",
    "ENOTCONN", "ENOTDIR", "ENOTEMPTY", "ENOTNAM", "ENOTRECOVERABLE", "ENOTSOCK", "ENOTSUP",
    "ENOTTY", "ENOTUNIQ", "ENXIO", "EOF", "EOPNOTSUPP", "EOVERFLOW", "EOWNERDEAD", "EPERM",
    "EPFNOSUPPORT", "EPIPE", "EPROTO", "EPROTONOSUPPORT", "EPROTOTYPE", "ERANGE", "EREMCHG",
    "EREMOTE", "EREMOTEIO", "ERESTART", "ERFKILL", "EROFS", "ESHUTDOWN", "ESOCKTNOSUPPORT",
    "ESPIPE", "ESRCH", "ESRMNT", "ESTALE", "ESTRPIPE", "ETIME", "ETIMEDOUT", "ETOOMANYREFS",
    "ETXTBSY", "EUCLEAN", "EUNATCH", "EUSERS", "EWOULDBLOCK", "EXDEV", "EXFULL", "EXIT_FAILURE",
    "EXIT_SUCCESS", "EXPR_NEST_MAX", "FD_SETSIZE", "FE_ALL_EXCEPT", "FE_DFL_ENV", "FE_DIVBYZERO",
    "FE_DOWNWARD", "FE_INEXACT", "FE_INVALID", "FE_OVERFLOW", "FE_TONEAREST", "FE_TOWARDZERO",
    "FE_UNDERFLOW", "FE_UPWARD", "FILENAME_MAX", "FIOGETOWN", "FIOSETOWN", "FLT_DECIMAL_DIG",
    "FLT_DIG", "FLT_EPSILON", "FLT_EVAL_METHOD", "FLT_HAS_SUBNORM", "FLT_MANT_DIG", "FLT_MAX",
    "FLT_MAX_10_EXP", "FLT_MAX_EXP", "FLT_MIN", "FLT_MIN_10_EXP", "FLT_MIN_EXP", "FLT_RADIX",
    "FLT_ROUNDS", "FLT_TRUE_MIN", "FOPEN_MAX", "FPE_CONDTRAP", "FPE_FLTDIV", "FPE_FLTINV",
    "FPE_FLTOVF", "FPE_FLTRES", "FPE_FLTSUB", "FPE_FLTUND", "FPE_FLTUNK", "FPE_INTDIV",
    "FPE_INTOVF", "FP_ILOGB0", "FP_ILOGBNAN", "FP_INFINITE", "FP_NAN", "FP_NORMAL", "FP_SUBNORMAL",
    "FP_XSTATE_MAGIC1", "FP_XSTATE_MAGIC2", "FP_XSTATE_MAGIC2_SIZE", "FP_ZERO", "F_LOCK", "F_OK",
    "F_TEST", "F_TLOCK", "F_ULOCK", "HOST_NAME_MAX", "HOST_NOT_FOUND", "HUGE_VAL", "HUGE_VALF",
    "HUGE_VALL", "I", "ILL_BADIADDR", "ILL_BADSTK", "ILL_COPROC", "ILL_ILLADR", "ILL_ILLOPC",
    "ILL_ILLOPN", "ILL_ILLTRP", "ILL_PRVOPC", "ILL_PRVREG", "IN6ADDR_ANY_INIT",
    "IN6ADDR_LOOPBACK_INIT", "INADDR_ALLHOSTS_GROUP", "INADDR_ALLRTRS_GROUP",
    "INADDR_ALLSNOOPERS_GROUP", "INADDR_ANY", "INADDR_BROADCAST", "INADDR_DUMMY",
    "INADDR_LOOPBACK", "INADDR_MAX_LOCAL_GROUP", "INADDR_NONE", "INADDR_UNSPEC_GROUP",
    "INET6_ADDRSTRLEN", "INET_ADDRSTRLEN", "INFINITY", "INT16_MAX", "INT16_MIN", "INT32_MAX",
    "INT32_MIN", "INT64_MAX", "INT64_MIN", "INT8_MAX", "INT8_MIN", "INTMAX_MAX", "INTMAX_MIN",
    "INTPTR_MAX", "INTPTR_MIN", "INT_FAST16_MAX", "INT_FAST16_MIN", "INT_FAST32_MAX",
    "INT_FAST32_MIN", "INT_FAST64_MAX", "INT_FAST64_MIN", "INT_FAST8_MAX", "INT_FAST8_MIN",
    "INT_LEAST16_MAX", "INT_LEAST16_MIN", "INT_LEAST32_MAX", "INT_LEAST32_MIN", "INT_LEAST64_MAX",
    "INT_LEAST64_MIN", "INT_LEAST8_MAX", "INT_LEAST8_MIN", "INT_MAX", "INT_MIN", "IN_CLASSA_HOST",
    "IN_CLASSA_MAX", "IN_CLASSA_NET", "IN_CLASSA_NSHIFT", "IN_CLASSB_HOST", "IN_CLASSB_MAX",
    "IN_CLASSB_NET", "IN_CLASSB_NSHIFT", "IN_CLASSC_HOST", "IN_CLASSC_NET", "IN_CLASSC_NSHIFT",
    "IN_LOOPBACKNET", "IPPORT_RESERVED", "IPPROTO_AH", "IPPROTO_BEETPH", "IPPROTO_COMP",
    "IPPROTO_DCCP", "IPPROTO_DSTOPTS", "IPPROTO_EGP", "IPPROTO_ENCAP", "IPPROTO_ESP",
    "IPPROTO_ETHERNET", "IPPROTO_FRAGMENT", "IPPROTO_GRE", "IPPROTO_HOPOPTS", "IPPROTO_ICMP",
    "IPPROTO_ICMPV6", "IPPROTO_IDP", "IPPROTO_IGMP", "IPPROTO_IP", "IPPROTO_IPIP", "IPPROTO_IPV6",
    "IPPROTO_L2TP", "IPPROTO_MH", "IPPROTO_MPLS", "IPPROTO_MPTCP", "IPPROTO_MTP", "IPPROTO_NONE",
    "IPPROTO_PIM", "IPPROTO_PUP", "IPPROTO_RAW", "IPPROTO_ROUTING", "IPPROTO_RSVP", "IPPROTO_SCTP",
    "IPPROTO_TCP", "IPPROTO_TP", "IPPROTO_UDP", "IPPROTO_UDPLITE", "IPV6_2292DSTOPTS",
    "IPV6_2292HOPLIMIT", "IPV6_2292HOPOPTS", "IPV6_2292PKTINFO", "IPV6_2292PKTOPTIONS",
    "IPV6_2292RTHDR", "IPV6_ADDRFORM", "IPV6_ADDR_PREFERENCES", "IPV6_ADD_MEMBERSHIP",
    "IPV6_AUTHHDR", "IPV6_AUTOFLOWLABEL", "IPV6_CHECKSUM", "IPV6_DONTFRAG", "IPV6_DROP_MEMBERSHIP",
    "IPV6_DSTOPTS", "IPV6_FREEBIND", "IPV6_HDRINCL", "IPV6_HOPLIMIT", "IPV6_HOPOPTS",
    "IPV6_IPSEC_POLICY", "IPV6_JOIN_ANYCAST", "IPV6_JOIN_GROUP", "IPV6_LEAVE_ANYCAST",
    "IPV6_LEAVE_GROUP", "IPV6_MINHOPCOUNT", "IPV6_MTU", "IPV6_MTU_DISCOVER", "IPV6_MULTICAST_ALL",
    "IPV6_MULTICAST_HOPS", "IPV6_MULTICAST_IF", "IPV6_MULTICAST_LOOP", "IPV6_NEXTHOP",
    "IPV6_ORIGDSTADDR", "IPV6_PATHMTU", "IPV6_PKTINFO", "IPV6_PMTUDISC_DO", "IPV6_PMTUDISC_DONT",
    "IPV6_PMTUDISC_INTERFACE", "IPV6_PMTUDISC_OMIT", "IPV6_PMTUDISC_PROBE", "IPV6_PMTUDISC_WANT",
    "IPV6_RECVDSTOPTS", "IPV6_RECVERR", "IPV6_RECVERR_RFC4884", "IPV6_RECVFRAGSIZE",
    "IPV6_RECVHOPLIMIT", "IPV6_RECVHOPOPTS", "IPV6_RECVORIGDSTADDR", "IPV6_RECVPATHMTU",
    "IPV6_RECVPKTINFO", "IPV6_RECVRTHDR", "IPV6_RECVTCLASS", "IPV6_ROUTER_ALERT",
    "IPV6_ROUTER_ALERT_ISOLATE", "IPV6_RTHDR", "IPV6_RTHDRDSTOPTS", "IPV6_RTHDR_LOOSE",
    "IPV6_RTHDR_STRICT", "IPV6_RTHDR_TYPE_0", "IPV6_RXDSTOPTS", "IPV6_RXHOPOPTS", "IPV6_TCLASS",
    "IPV6_TRANSPARENT", "IPV6_UNICAST_HOPS", "IPV6_UNICAST_IF", "IPV6_V6ONLY", "IPV6_XFRM_POLICY",
    "IP_ADD_MEMBERSHIP", "IP_ADD_SOURCE_MEMBERSHIP", "IP_BIND_ADDRESS_NO_PORT", "IP_BLOCK_SOURCE",
    "IP_CHECKSUM", "IP_DEFAULT_MULTICAST_LOOP", "IP_DEFAULT_MULTICAST_TTL", "IP_DROP_MEMBERSHIP",
    "IP_DROP_SOURCE_MEMBERSHIP", "IP_FREEBIND", "IP_HDRINCL", "IP_IPSEC_POLICY",
    "IP_LOCAL_PORT_RANGE", "IP_MAX_MEMBERSHIPS", "IP_MINTTL", "IP_MSFILTER", "IP_MTU",
    "IP_MTU_DISCOVER", "IP_MULTICAST_ALL", "IP_MULTICAST_IF", "IP_MULTICAST_LOOP",
    "IP_MULTICAST_TTL", "IP_NODEFRAG", "IP_OPTIONS", "IP_ORIGDSTADDR", "IP_PASSSEC", "IP_PKTINFO",
    "IP_PKTOPTIONS", "IP_PMTUDISC", "IP_PMTUDISC_DO", "IP_PMTUDISC_DONT", "IP_PMTUDISC_INTERFACE",
    "IP_PMTUDISC_OMIT", "IP_PMTUDISC_PROBE", "IP_PMTUDISC_WANT", "IP_PROTOCOL", "IP_RECVERR",
    "IP_RECVERR_RFC4884", "IP_RECVFRAGSIZE", "IP_RECVOPTS", "IP_RECVORIGDSTADDR", "IP_RECVRETOPTS",
    "IP_RECVTOS", "IP_RECVTTL", "IP_RETOPTS", "IP_ROUTER_ALERT", "IP_TOS", "IP_TRANSPARENT",
    "IP_TTL", "IP_UNBLOCK_SOURCE", "IP_UNICAST_IF", "IP_XFRM_POLICY", "LC_ADDRESS",
    "LC_ADDRESS_MASK", "LC_ALL", "LC_ALL_MASK", "LC_COLLATE", "LC_COLLATE_MASK", "LC_CTYPE",
    "LC_CTYPE_MASK", "LC_GLOBAL_LOCALE", "LC_IDENTIFICATION", "LC_IDENTIFICATION_MASK",
    "LC_MEASUREMENT", "LC_MEASUREMENT_MASK", "LC_MESSAGES", "LC_MESSAGES_MASK", "LC_MONETARY",
    "LC_MONETARY_MASK", "LC_NAME", "LC_NAME_MASK", "LC_NUMERIC", "LC_NUMERIC_MASK", "LC_PAPER",
    "LC_PAPER_MASK", "LC_TELEPHONE", "LC_TELEPHONE_MASK", "LC_TIME", "LC_TIME_MASK",
    "LDBL_DECIMAL_DIG", "LDBL_DIG", "LDBL_EPSILON", "LDBL_HAS_SUBNORM", "LDBL_MANT_DIG",
    "LDBL_MAX", "LDBL_MAX_10_EXP", "LDBL_MAX_EXP", "LDBL_MIN", "LDBL_MIN_10_EXP", "LDBL_MIN_EXP",
    "LDBL_TRUE_MIN", "LINE_MAX", "LITTLE_ENDIAN", "LLONG_MAX", "LLONG_MIN", "LOGIN_NAME_MAX",
    "LONG_MAX", "LONG_MIN", "L_INCR", "L_SET", "L_XTND", "L_ctermid", "L_tmpnam", "MATH_ERREXCEPT",
    "MATH_ERRNO", "MAX_CANON", "MAX_INPUT", "MB_CUR_MAX", "MB_LEN_MAX", "MCAST_BLOCK_SOURCE",
    "MCAST_EXCLUDE", "MCAST_INCLUDE", "MCAST_JOIN_GROUP", "MCAST_JOIN_SOURCE_GROUP",
    "MCAST_LEAVE_GROUP", "MCAST_LEAVE_SOURCE_GROUP", "MCAST_MSFILTER", "MCAST_UNBLOCK_SOURCE",
    "MINSIGSTKSZ", "MQ_PRIO_MAX", "MSG_BATCH", "MSG_CMSG_CLOEXEC", "MSG_CONFIRM", "MSG_CTRUNC",
    "MSG_DONTROUTE", "MSG_DONTWAIT", "MSG_EOR", "MSG_ERRQUEUE", "MSG_FASTOPEN", "MSG_FIN",
    "MSG_MORE", "MSG_NOSIGNAL", "MSG_OOB", "MSG_PEEK", "MSG_PROXY", "MSG_RST", "MSG_SYN",
    "MSG_TRUNC", "MSG_WAITALL", "MSG_WAITFORONE", "MSG_ZEROCOPY", "M_1_PI", "M_2_PI", "M_2_SQRTPI",
    "M_E", "M_LN10", "M_LN2", "M_LOG10E", "M_LOG2E", "M_PI", "M_PI_2", "M_PI_4", "M_SQRT1_2",
    "M_SQRT2", "NAME_MAX", "NAN", "NETDB_INTERNAL", "NETDB_SUCCESS", "NFDBITS", "NGREG",
    "NGROUPS_MAX", "NI_DGRAM", "NI_MAXHOST", "NI_MAXSERV", "NI_NAMEREQD", "NI_NOFQDN",
    "NI_NUMERICHOST", "NI_NUMERICSERV", "NO_ADDRESS", "NO_DATA", "NO_RECOVERY", "NSIG", "NULL",
    "ONCE_FLAG_INIT", "PATH_MAX", "PDP_ENDIAN", "PF_ALG", "PF_APPLETALK", "PF_ASH", "PF_ATMPVC",
    "PF_ATMSVC", "PF_AX25", "PF_BLUETOOTH", "PF_BRIDGE", "PF_CAIF", "PF_CAN", "PF_DECnet",
    "PF_ECONET", "PF_FILE", "PF_IB", "PF_IEEE802154", "PF_INET", "PF_INET6", "PF_IPX", "PF_IRDA",
    "PF_ISDN", "PF_IUCV", "PF_KCM", "PF_KEY", "PF_LLC", "PF_LOCAL", "PF_MAX", "PF_MCTP", "PF_MPLS",
    "PF_NETBEUI", "PF_NETLINK", "PF_NETROM", "PF_NFC", "PF_PACKET", "PF_PHONET", "PF_PPPOX",
    "PF_QIPCRTR", "PF_RDS", "PF_ROSE", "PF_ROUTE", "PF_RXRPC", "PF_SECURITY", "PF_SMC", "PF_SNA",
    "PF_TIPC", "PF_UNIX", "PF_UNSPEC", "PF_VSOCK", "PF_WANPIPE", "PF_X25", "PF_XDP", "PIPE_BUF",
    "POLL_ERR", "POLL_HUP", "POLL_IN", "POLL_MSG", "POLL_OUT", "POLL_PRI", "PRIX16", "PRIX32",
    "PRIX64", "PRIX8", "PRIXFAST16", "PRIXFAST32", "PRIXFAST64", "PRIXFAST8", "PRIXLEAST16",
    "PRIXLEAST32", "PRIXLEAST64", "PRIXLEAST8", "PRIXMAX", "PRIXPTR", "PRId16", "PRId32", "PRId64",
    "PRId8", "PRIdFAST16", "PRIdFAST32", "PRIdFAST64", "PRIdFAST8", "PRIdLEAST16", "PRIdLEAST32",
    "PRIdLEAST64", "PRIdLEAST8", "PRIdMAX", "PRIdPTR", "PRIi16", "PRIi32", "PRIi64", "PRIi8",
    "PRIiFAST16", "PRIiFAST32", "PRIiFAST64", "PRIiFAST8", "PRIiLEAST16", "PRIiLEAST32",
    "PRIiLEAST64", "PRIiLEAST8", "PRIiMAX", "PRIiPTR", "PRIo16", "PRIo32", "PRIo64", "PRIo8",
    "PRIoFAST16", "PRIoFAST32", "PRIoFAST64", "PRIoFAST8", "PRIoLEAST16", "PRIoLEAST32",
    "PRIoLEAST64", "PRIoLEAST8", "PRIoMAX", "PRIoPTR", "PRIu16", "PRIu32", "PRIu64", "PRIu8",
    "PRIuFAST16", "PRIuFAST32", "PRIuFAST64", "PRIuFAST8", "PRIuLEAST16", "PRIuLEAST32",
    "PRIuLEAST64", "PRIuLEAST8", "PRIuMAX", "PRIuPTR", "PRIx16", "PRIx32", "PRIx64", "PRIx8",
    "PRIxFAST16", "PRIxFAST32", "PRIxFAST64", "PRIxFAST8", "PRIxLEAST16", "PRIxLEAST32",
    "PRIxLEAST64", "PRIxLEAST8", "PRIxMAX", "PRIxPTR", "PTHREAD_DESTRUCTOR_ITERATIONS",
    "PTHREAD_KEYS_MAX", "PTHREAD_STACK_MIN", "PTRDIFF_MAX", "PTRDIFF_MIN", "P_tmpdir", "RAND_MAX",
    "RE_DUP_MAX", "RTSIG_MAX", "R_OK", "SA_INTERRUPT", "SA_NOCLDSTOP", "SA_NOCLDWAIT",
    "SA_NODEFER", "SA_NOMASK", "SA_ONESHOT", "SA_ONSTACK", "SA_RESETHAND", "SA_RESTART",
    "SA_SIGINFO", "SA_STACK", "SCHAR_MAX", "SCHAR_MIN", "SCM_DEVMEM_DMABUF", "SCM_DEVMEM_LINEAR",
    "SCM_INQ", "SCM_RIGHTS", "SCM_SRCRT", "SCM_TIMESTAMP", "SCM_TIMESTAMPING",
    "SCM_TIMESTAMPING_OPT_STATS", "SCM_TIMESTAMPING_PKTINFO", "SCM_TIMESTAMPNS", "SCM_TS_OPT_ID",
    "SCM_TXTIME", "SCM_WIFI_STATUS", "SCNd16", "SCNd32", "SCNd64", "SCNd8", "SCNdFAST16",
    "SCNdFAST32", "SCNdFAST64", "SCNdFAST8", "SCNdLEAST16", "SCNdLEAST32", "SCNdLEAST64",
    "SCNdLEAST8", "SCNdMAX", "SCNdPTR", "SCNi16", "SCNi32", "SCNi64", "SCNi8", "SCNiFAST16",
    "SCNiFAST32", "SCNiFAST64", "SCNiFAST8", "SCNiLEAST16", "SCNiLEAST32", "SCNiLEAST64",
    "SCNiLEAST8", "SCNiMAX", "SCNiPTR", "SCNo16", "SCNo32", "SCNo64", "SCNo8", "SCNoFAST16",
    "SCNoFAST32", "SCNoFAST64", "SCNoFAST8", "SCNoLEAST16", "SCNoLEAST32", "SCNoLEAST64",
    "SCNoLEAST8", "SCNoMAX", "SCNoPTR", "SCNu16", "SCNu32", "SCNu64", "SCNu8", "SCNuFAST16",
    "SCNuFAST32", "SCNuFAST64", "SCNuFAST8", "SCNuLEAST16", "SCNuLEAST32", "SCNuLEAST64",
    "SCNuLEAST8", "SCNuMAX", "SCNuPTR", "SCNx16", "SCNx32", "SCNx64", "SCNx8", "SCNxFAST16",
    "SCNxFAST32", "SCNxFAST64", "SCNxFAST8", "SCNxLEAST16", "SCNxLEAST32", "SCNxLEAST64",
    "SCNxLEAST8", "SCNxMAX", "SCNxPTR", "SEEK_CUR", "SEEK_END", "SEEK_SET", "SEGV_ACCADI",
    "SEGV_ACCERR", "SEGV_ADIDERR", "SEGV_ADIPERR", "SEGV_BNDERR", "SEGV_CPERR", "SEGV_MAPERR",
    "SEGV_MTEAERR", "SEGV_MTESERR", "SEGV_PKUERR", "SEM_VALUE_MAX", "SHRT_MAX", "SHRT_MIN",
    "SHUT_RD", "SHUT_RDWR", "SHUT_WR", "SIGABRT", "SIGALRM", "SIGBUS", "SIGCHLD", "SIGCLD",
    "SIGCONT", "SIGEV_NONE", "SIGEV_SIGNAL", "SIGEV_THREAD", "SIGEV_THREAD_ID", "SIGFPE", "SIGHUP",
    "SIGILL", "SIGINT", "SIGIO", "SIGIOT", "SIGKILL", "SIGPIPE", "SIGPOLL", "SIGPROF", "SIGPWR",
    "SIGQUIT", "SIGRTMAX", "SIGRTMIN", "SIGSEGV", "SIGSTKFLT", "SIGSTKSZ", "SIGSTOP", "SIGSYS",
    "SIGTERM", "SIGTRAP", "SIGTSTP", "SIGTTIN", "SIGTTOU", "SIGURG", "SIGUSR1", "SIGUSR2",
    "SIGVTALRM", "SIGWINCH", "SIGXCPU", "SIGXFSZ", "SIG_ATOMIC_MAX", "SIG_ATOMIC_MIN", "SIG_BLOCK",
    "SIG_DFL", "SIG_ERR", "SIG_IGN", "SIG_SETMASK", "SIG_UNBLOCK", "SIOCATMARK", "SIOCGPGRP",
    "SIOCGSTAMPNS_OLD", "SIOCGSTAMP_OLD", "SIOCSPGRP", "SIZE_MAX", "SI_ASYNCIO", "SI_ASYNCNL",
    "SI_DETHREAD", "SI_KERNEL", "SI_MESGQ", "SI_QUEUE", "SI_SIGIO", "SI_TIMER", "SI_TKILL",
    "SI_USER", "SOCK_CLOEXEC", "SOCK_DCCP", "SOCK_DGRAM", "SOCK_NONBLOCK", "SOCK_PACKET",
    "SOCK_RAW", "SOCK_RDM", "SOCK_SEQPACKET", "SOCK_STREAM", "SOL_AAL", "SOL_ALG", "SOL_ATM",
    "SOL_BLUETOOTH", "SOL_CAIF", "SOL_DCCP", "SOL_DECNET", "SOL_ICMPV6", "SOL_IP", "SOL_IPV6",
    "SOL_IRDA", "SOL_IUCV", "SOL_KCM", "SOL_LLC", "SOL_MCTP", "SOL_MPTCP", "SOL_NETBEUI",
    "SOL_NETLINK", "SOL_NFC", "SOL_PACKET", "SOL_PNPIPE", "SOL_PPPOL2TP", "SOL_RAW", "SOL_RDS",
    "SOL_RXRPC", "SOL_SMC", "SOL_SOCKET", "SOL_TIPC", "SOL_TLS", "SOL_X25", "SOL_XDP", "SOMAXCONN",
    "SO_ACCEPTCONN", "SO_ATTACH_BPF", "SO_ATTACH_FILTER", "SO_ATTACH_REUSEPORT_CBPF",
    "SO_ATTACH_REUSEPORT_EBPF", "SO_BINDTODEVICE", "SO_BINDTOIFINDEX", "SO_BPF_EXTENSIONS",
    "SO_BROADCAST", "SO_BSDCOMPAT", "SO_BUF_LOCK", "SO_BUSY_POLL", "SO_BUSY_POLL_BUDGET",
    "SO_CNX_ADVICE", "SO_COOKIE", "SO_DEBUG", "SO_DETACH_BPF", "SO_DETACH_FILTER",
    "SO_DETACH_REUSEPORT_BPF", "SO_DEVMEM_DMABUF", "SO_DEVMEM_DONTNEED", "SO_DEVMEM_LINEAR",
    "SO_DOMAIN", "SO_DONTROUTE", "SO_ERROR", "SO_GET_FILTER", "SO_INCOMING_CPU",
    "SO_INCOMING_NAPI_ID", "SO_INQ", "SO_KEEPALIVE", "SO_LINGER", "SO_LOCK_FILTER", "SO_MARK",
    "SO_MAX_PACING_RATE", "SO_MEMINFO", "SO_NETNS_COOKIE", "SO_NOFCS", "SO_NO_CHECK",
    "SO_OOBINLINE", "SO_PASSCRED", "SO_PASSPIDFD", "SO_PASSRIGHTS", "SO_PASSSEC", "SO_PEEK_OFF",
    "SO_PEERCRED", "SO_PEERGROUPS", "SO_PEERNAME", "SO_PEERPIDFD", "SO_PEERSEC",
    "SO_PREFER_BUSY_POLL", "SO_PRIORITY", "SO_PROTOCOL", "SO_RCVBUF", "SO_RCVBUFFORCE",
    "SO_RCVLOWAT", "SO_RCVMARK", "SO_RCVPRIORITY", "SO_RCVTIMEO", "SO_RCVTIMEO_NEW",
    "SO_RCVTIMEO_OLD", "SO_RESERVE_MEM", "SO_REUSEADDR", "SO_REUSEPORT", "SO_RXQ_OVFL",
    "SO_SECURITY_AUTHENTICATION", "SO_SECURITY_ENCRYPTION_NETWORK",
    "SO_SECURITY_ENCRYPTION_TRANSPORT", "SO_SELECT_ERR_QUEUE", "SO_SNDBUF", "SO_SNDBUFFORCE",
    "SO_SNDLOWAT", "SO_SNDTIMEO", "SO_SNDTIMEO_NEW", "SO_SNDTIMEO_OLD", "SO_TIMESTAMP",
    "SO_TIMESTAMPING", "SO_TIMESTAMPING_NEW", "SO_TIMESTAMPING_OLD", "SO_TIMESTAMPNS",
    "SO_TIMESTAMPNS_NEW", "SO_TIMESTAMPNS_OLD", "SO_TIMESTAMP_NEW", "SO_TIMESTAMP_OLD",
    "SO_TXREHASH", "SO_TXTIME", "SO_TYPE", "SO_WIFI_STATUS", "SO_ZEROCOPY", "SSIZE_MAX",
    "SS_DISABLE", "SS_ONSTACK", "STDERR_FILENO", "STDIN_FILENO", "STDOUT_FILENO", "S_BLKSIZE",
    "S_IEXEC", "S_IFBLK", "S_IFCHR", "S_IFDIR", "S_IFIFO", "S_IFLNK", "S_IFMT", "S_IFREG",
    "S_IFSOCK", "S_IREAD", "S_IRGRP", "S_IROTH", "S_IRUSR", "S_IRWXG", "S_IRWXO", "S_IRWXU",
    "S_ISGID", "S_ISUID", "S_ISVTX", "S_IWGRP", "S_IWOTH", "S_IWRITE", "S_IWUSR", "S_IXGRP",
    "S_IXOTH", "S_IXUSR", "TIMER_ABSTIME", "TIME_UTC", "TMP_MAX", "TRY_AGAIN",
    "TSS_DTOR_ITERATIONS", "TTY_NAME_MAX", "UCHAR_MAX", "UINT16_MAX", "UINT32_MAX", "UINT64_MAX",
    "UINT8_MAX", "UINTMAX_MAX", "UINTPTR_MAX", "UINT_FAST16_MAX", "UINT_FAST32_MAX",
    "UINT_FAST64_MAX", "UINT_FAST8_MAX", "UINT_LEAST16_MAX", "UINT_LEAST32_MAX",
    "UINT_LEAST64_MAX", "UINT_LEAST8_MAX", "UINT_MAX", "ULLONG_MAX", "ULONG_MAX", "USHRT_MAX",
    "UTIME_NOW", "UTIME_OMIT", "WCHAR_MAX", "WCHAR_MIN", "WCONTINUED", "WEOF", "WEXITED",
    "WINT_MAX", "WINT_MIN", "WNOHANG", "WNOWAIT", "WSTOPPED", "WUNTRACED", "W_OK",
    "XATTR_LIST_MAX", "XATTR_NAME_MAX", "XATTR_SIZE_MAX", "X_OK", "alignas", "alignof", "and",
    "and_eq", "atomic_compare_exchange_strong_explicit", "atomic_compare_exchange_weak_explicit",
    "atomic_exchange_explicit", "atomic_fetch_add_explicit", "atomic_fetch_and_explicit",
    "atomic_fetch_or_explicit", "atomic_fetch_sub_explicit", "atomic_fetch_xor_explicit",
    "atomic_init", "atomic_load_explicit", "atomic_store_explicit", "bitand", "bitor", "bool",
    "compl", "complex", "errno", "false", "h_addr", "h_errno", "math_errhandling", "noreturn",
    "not", "not_eq", "or", "or_eq", "s6_addr", "s6_addr16", "s6_addr32", "sa_handler",
    "sa_sigaction", "si_addr", "si_addr_lsb", "si_arch", "si_band", "si_call_addr", "si_fd",
    "si_int", "si_lower", "si_overrun", "si_pid", "si_pkey", "si_ptr", "si_status", "si_stime",
    "si_syscall", "si_timerid", "si_uid", "si_upper", "si_utime", "si_value",
    "sigev_notify_attributes", "sigev_notify_function", "st_atime", "st_ctime", "st_mtime",
    "static_assert", "stderr", "stdin", "stdout", "thread_local", "true", "xor", "xor_eq",
];

/// Functions, types, globals, enum constants and function-like macros
/// declared by the C library headers generated code can see.
#[rustfmt::skip]
pub(crate) const C_LIBRARY_NAMES: &[&str] = &[
    "ATOMIC_VAR_INIT", "CMSG_ALIGN", "CMSG_DATA", "CMSG_FIRSTHDR", "CMSG_LEN", "CMSG_NXTHDR",
    "CMSG_SPACE", "FD_CLR", "FD_ISSET", "FD_SET", "FD_ZERO", "FILE", "GROUP_FILTER_SIZE",
    "IN6_ARE_ADDR_EQUAL", "IN6_IS_ADDR_LINKLOCAL", "IN6_IS_ADDR_LOOPBACK", "IN6_IS_ADDR_MC_GLOBAL",
    "IN6_IS_ADDR_MC_LINKLOCAL", "IN6_IS_ADDR_MC_NODELOCAL", "IN6_IS_ADDR_MC_ORGLOCAL",
    "IN6_IS_ADDR_MC_SITELOCAL", "IN6_IS_ADDR_MULTICAST", "IN6_IS_ADDR_SITELOCAL",
    "IN6_IS_ADDR_UNSPECIFIED", "IN6_IS_ADDR_V4COMPAT", "IN6_IS_ADDR_V4MAPPED", "INT16_C",
    "INT32_C", "INT64_C", "INT8_C", "INTMAX_C", "IN_BADCLASS", "IN_CLASSA", "IN_CLASSB",
    "IN_CLASSC", "IN_CLASSD", "IN_EXPERIMENTAL", "IN_MULTICAST", "IP_MSFILTER_SIZE", "S_ISBLK",
    "S_ISCHR", "S_ISDIR", "S_ISFIFO", "S_ISLNK", "S_ISREG", "S_ISSOCK", "S_TYPEISMQ",
    "S_TYPEISSEM", "S_TYPEISSHM", "UINT16_C", "UINT32_C", "UINT64_C", "UINT8_C", "UINTMAX_C",
    "WEXITSTATUS", "WIFCONTINUED", "WIFEXITED", "WIFSIGNALED", "WIFSTOPPED", "WSTOPSIG",
    "WTERMSIG", "a64l", "abort", "abs", "accept", "access", "acct", "acos", "acosf", "acosh",
    "acoshf", "acoshl", "acosl", "addrinfo", "alarm", "aligned_alloc", "alloca", "arc4random",
    "arc4random_buf", "arc4random_uniform", "asctime", "asctime_r", "asin", "asinf", "asinh",
    "asinhf", "asinhl", "asinl", "asprintf", "assert", "at_quick_exit", "atan", "atan2", "atan2f",
    "atan2l", "atanf", "atanh", "atanhf", "atanhl", "atanl", "atexit", "atof", "atoi", "atol",
    "atoll", "atomic_bool", "atomic_char", "atomic_char16_t", "atomic_char32_t",
    "atomic_compare_exchange_strong", "atomic_compare_exchange_weak", "atomic_exchange",
    "atomic_fetch_add", "atomic_fetch_and", "atomic_fetch_or", "atomic_fetch_sub",
    "atomic_fetch_xor", "atomic_flag", "atomic_flag_clear", "atomic_flag_clear_explicit",
    "atomic_flag_test_and_set", "atomic_flag_test_and_set_explicit", "atomic_int",
    "atomic_int_fast16_t", "atomic_int_fast32_t", "atomic_int_fast64_t", "atomic_int_fast8_t",
    "atomic_int_least16_t", "atomic_int_least32_t", "atomic_int_least64_t", "atomic_int_least8_t",
    "atomic_intmax_t", "atomic_intptr_t", "atomic_is_lock_free", "atomic_llong", "atomic_load",
    "atomic_long", "atomic_ptrdiff_t", "atomic_schar", "atomic_short", "atomic_signal_fence",
    "atomic_size_t", "atomic_store", "atomic_thread_fence", "atomic_uchar", "atomic_uint",
    "atomic_uint_fast16_t", "atomic_uint_fast32_t", "atomic_uint_fast64_t", "atomic_uint_fast8_t",
    "atomic_uint_least16_t", "atomic_uint_least32_t", "atomic_uint_least64_t",
    "atomic_uint_least8_t", "atomic_uintmax_t", "atomic_uintptr_t", "atomic_ullong",
    "atomic_ulong", "atomic_ushort", "atomic_wchar_t", "bcmp", "bcopy", "be16toh", "be32toh",
    "be64toh", "bind", "bindresvport", "bindresvport6", "blkcnt_t", "blksize_t", "brk", "bsearch",
    "btowc", "bzero", "c16rtomb", "c32rtomb", "cabs", "cabsf", "cabsl", "cacos", "cacosf",
    "cacosh", "cacoshf", "cacoshl", "cacosl", "caddr_t", "call_once", "calloc", "carg", "cargf",
    "cargl", "casin", "casinf", "casinh", "casinhf", "casinhl", "casinl", "catan", "catanf",
    "catanh", "catanhf", "catanhl", "catanl", "cbrt", "cbrtf", "cbrtl", "ccos", "ccosf", "ccosh",
    "ccoshf", "ccoshl", "ccosl", "ceil", "ceilf", "ceill", "cexp", "cexpf", "cexpl", "char16_t",
    "char32_t", "chdir", "chmod", "chown", "chroot", "cimag", "cimagf", "cimagl", "clearenv",
    "clearerr", "clearerr_unlocked", "clock", "clock_getcpuclockid", "clock_getres",
    "clock_gettime", "clock_nanosleep", "clock_settime", "clock_t", "clockid_t", "clog", "clogf",
    "clogl", "close", "closefrom", "cmsghdr", "cnd_broadcast", "cnd_destroy", "cnd_init",
    "cnd_signal", "cnd_t", "cnd_timedwait", "cnd_wait", "confstr", "conj", "conjf", "conjl",
    "connect", "cookie_close_function_t", "cookie_io_functions_t", "cookie_read_function_t",
    "cookie_seek_function_t", "cookie_write_function_t", "copysign", "copysignf", "copysignl",
    "cos", "cosf", "cosh", "coshf", "coshl", "cosl", "cpow", "cpowf", "cpowl", "cproj", "cprojf",
    "cprojl", "creal", "crealf", "creall", "crypt", "csin", "csinf", "csinh", "csinhf", "csinhl",
    "csinl", "csqrt", "csqrtf", "csqrtl", "ctan", "ctanf", "ctanh", "ctanhf", "ctanhl", "ctanl",
    "ctermid", "ctime", "ctime_r", "daddr_t", "daemon", "daylight", "definition", "dev_t",
    "difftime", "div", "div_t", "double_t", "dprintf", "drand48", "drand48_data", "drand48_r",
    "drem", "dremf", "dreml", "dup", "dup2", "duplocale", "dysize", "ecvt", "ecvt_r", "endhostent",
    "endnetent", "endnetgrent", "endprotoent", "endrpcent", "endservent", "endusershell",
    "erand48", "erand48_r", "erf", "erfc", "erfcf", "erfcl", "erff", "erfl", "execl", "execle",
    "execlp", "execv", "execve", "execvp", "exit", "exp", "exp2", "exp2f", "exp2l", "expf", "expl",
    "explicit_bzero", "expm1", "expm1f", "expm1l", "fabs", "fabsf", "fabsl", "faccessat", "fchdir",
    "fchmod", "fchmodat", "fchown", "fchownat", "fclose", "fcvt", "fcvt_r", "fd_mask", "fd_set",
    "fdatasync", "fdim", "fdimf", "fdiml", "fdopen", "feclearexcept", "fegetenv",
    "fegetexceptflag", "fegetround", "feholdexcept", "fenv_t", "feof", "feof_unlocked",
    "feraiseexcept", "ferror", "ferror_unlocked", "fesetenv", "fesetexceptflag", "fesetround",
    "fetestexcept", "feupdateenv", "fexcept_t", "fexecve", "fflush", "fflush_unlocked", "ffs",
    "ffsl", "ffsll", "fgetc", "fgetc_unlocked", "fgetpos", "fgets", "fgetwc", "fgetws", "fileno",
    "fileno_unlocked", "finite", "finitef", "finitel", "float_t", "flockfile", "floor", "floorf",
    "floorl", "fma", "fmaf", "fmal", "fmax", "fmaxf", "fmaxl", "fmemopen", "fmin", "fminf",
    "fminl", "fmod", "fmodf", "fmodl", "fopen", "fopencookie", "fork", "fpathconf", "fpclassify",
    "fpos_t", "fpregset_t", "fprintf", "fputc", "fputc_unlocked", "fputs", "fputwc", "fputws",
    "fread", "fread_unlocked", "free", "freeaddrinfo", "freelocale", "freopen", "frexp", "frexpf",
    "frexpl", "fsblkcnt_t", "fscanf", "fseek", "fseeko", "fsetpos", "fsfilcnt_t", "fsid_t",
    "fstat", "fstatat", "fsync", "ftell", "ftello", "ftruncate", "ftrylockfile", "funlockfile",
    "futimens", "fwide", "fwprintf", "fwrite", "fwrite_unlocked", "fwscanf", "gai_strerror",
    "gamma", "gammaf", "gammal", "gcvt", "getaddrinfo", "getc", "getc_unlocked", "getchar",
    "getchar_unlocked", "getcwd", "getdelim", "getdomainname", "getdtablesize", "getegid",
    "getentropy", "getenv", "geteuid", "getgid", "getgroups", "gethostbyaddr", "gethostbyaddr_r",
    "gethostbyname", "gethostbyname2", "gethostbyname2_r", "gethostbyname_r", "gethostent",
    "gethostent_r", "gethostid", "gethostname", "getline", "getloadavg", "getlogin", "getlogin_r",
    "getnameinfo", "getnetbyaddr", "getnetbyaddr_r", "getnetbyname", "getnetbyname_r", "getnetent",
    "getnetent_r", "getnetgrent", "getnetgrent_r", "getopt", "getpagesize", "getpass",
    "getpeername", "getpgid", "getpgrp", "getpid", "getppid", "getprotobyname", "getprotobyname_r",
    "getprotobynumber", "getprotobynumber_r", "getprotoent", "getprotoent_r", "getrpcbyname",
    "getrpcbyname_r", "getrpcbynumber", "getrpcbynumber_r", "getrpcent", "getrpcent_r",
    "getservbyname", "getservbyname_r", "getservbyport", "getservbyport_r", "getservent",
    "getservent_r", "getsid", "getsockname", "getsockopt", "getsubopt", "getuid", "getusershell",
    "getw", "getwc", "getwchar", "getwd", "gid_t", "gmtime", "gmtime_r", "greg_t", "gregset_t",
    "group_filter", "group_req", "group_source_req", "gsignal", "herror", "hostent", "hstrerror",
    "htobe16", "htobe32", "htobe64", "htole16", "htole32", "htole64", "htonl", "htons", "hypot",
    "hypotf", "hypotl", "id_t", "ilogb", "ilogbf", "ilogbl", "imaxabs", "imaxdiv", "imaxdiv_t",
    "in6_addr", "in6addr_any", "in6addr_loopback", "in_addr", "in_addr_t", "in_pktinfo",
    "in_port_t", "index", "initstate", "initstate_r", "innetgr", "ino_t", "int16_t", "int32_t",
    "int64_t", "int8_t", "int_fast16_t", "int_fast32_t", "int_fast64_t", "int_fast8_t",
    "int_least16_t", "int_least32_t", "int_least64_t", "int_least8_t", "intmax_t", "intptr_t",
    "iovec", "ip_mreq", "ip_mreq_source", "ip_mreqn", "ip_msfilter", "ip_opts", "ipv6_mreq",
    "iruserok", "iruserok_af", "isalnum", "isalnum_l", "isalpha", "isalpha_l", "isascii",
    "isascii_l", "isatty", "isblank", "isblank_l", "iscntrl", "iscntrl_l", "isdigit", "isdigit_l",
    "isfdtype", "isfinite", "isgraph", "isgraph_l", "isgreater", "isgreaterequal", "isinf",
    "isinff", "isinfl", "isless", "islessequal", "islessgreater", "islower", "islower_l", "isnan",
    "isnanf", "isnanl", "isnormal", "isprint", "isprint_l", "ispunct", "ispunct_l", "isspace",
    "isspace_l", "isunordered", "isupper", "isupper_l", "iswalnum", "iswalnum_l", "iswalpha",
    "iswalpha_l", "iswblank", "iswblank_l", "iswcntrl", "iswcntrl_l", "iswctype", "iswctype_l",
    "iswdigit", "iswdigit_l", "iswgraph", "iswgraph_l", "iswlower", "iswlower_l", "iswprint",
    "iswprint_l", "iswpunct", "iswpunct_l", "iswspace", "iswspace_l", "iswupper", "iswupper_l",
    "iswxdigit", "iswxdigit_l", "isxdigit", "isxdigit_l", "itimerspec", "j0", "j0f", "j0l", "j1",
    "j1f", "j1l", "jmp_buf", "jn", "jnf", "jnl", "jrand48", "jrand48_r", "key_t", "kill",
    "kill_dependency", "killpg", "l64a", "labs", "lchmod", "lchown", "lcong48", "lcong48_r",
    "lconv", "ldexp", "ldexpf", "ldexpl", "ldiv", "ldiv_t", "le16toh", "le32toh", "le64toh",
    "lgamma", "lgamma_r", "lgammaf", "lgammaf_r", "lgammal", "lgammal_r", "linger", "link",
    "linkat", "listen", "llabs", "lldiv", "lldiv_t", "llrint", "llrintf", "llrintl", "llround",
    "llroundf", "llroundl", "locale_t", "localeconv", "localtime", "localtime_r", "lockf",
    "loff_t", "log", "log10", "log10f", "log10l", "log1p", "log1pf", "log1pl", "log2", "log2f",
    "log2l", "logb", "logbf", "logbl", "logf", "logl", "longjmp", "lrand48", "lrand48_r", "lrint",
    "lrintf", "lrintl", "lround", "lroundf", "lroundl", "lseek", "lstat", "malloc", "max_align_t",
    "mblen", "mbrlen", "mbrtoc16", "mbrtoc32", "mbrtowc", "mbsinit", "mbsnrtowcs", "mbsrtowcs",
    "mbstate_t", "mbstowcs", "mbtowc", "mcontext_t", "memccpy", "memchr", "memcmp", "memcpy",
    "memmem", "memmove", "memory_order", "mempcpy", "memset", "mkdir", "mkdirat", "mkdtemp",
    "mkfifo", "mkfifoat", "mknod", "mknodat", "mkstemp", "mkstemps", "mktemp", "mktime", "mode_t",
    "modf", "modff", "modfl", "mrand48", "mrand48_r", "msghdr", "mtx_destroy", "mtx_init",
    "mtx_lock", "mtx_t", "mtx_timedlock", "mtx_trylock", "mtx_unlock", "nan", "nanf", "nanl",
    "nanosleep", "nearbyint", "nearbyintf", "nearbyintl", "netent", "newlocale", "nextafter",
    "nextafterf", "nextafterl", "nexttoward", "nexttowardf", "nexttowardl", "nice", "nlink_t",
    "nrand48", "nrand48_r", "ntohl", "ntohs", "off_t", "offsetof", "on_exit", "once_flag",
    "open_memstream", "open_wmemstream", "optarg", "opterr", "optind", "optopt", "osockaddr",
    "pathconf", "pause", "pclose", "perror", "pid_t", "pipe", "popen", "posix_memalign", "pow",
    "powf", "powl", "pread", "printf", "profil", "protoent", "pselect", "psiginfo", "psignal",
    "pthread_attr_t", "pthread_barrier_t", "pthread_barrierattr_t", "pthread_cond_t",
    "pthread_condattr_t", "pthread_key_t", "pthread_kill", "pthread_mutex_t",
    "pthread_mutexattr_t", "pthread_once_t", "pthread_rwlock_t", "pthread_rwlockattr_t",
    "pthread_sigmask", "pthread_spinlock_t", "pthread_t", "ptrdiff_t", "putc", "putc_unlocked",
    "putchar", "putchar_unlocked", "putenv", "puts", "putw", "putwc", "putwchar", "pwrite",
    "qecvt", "qecvt_r", "qfcvt", "qfcvt_r", "qgcvt", "qsort", "quad_t", "quick_exit", "raise",
    "rand", "rand_r", "random", "random_data", "random_r", "rcmd", "rcmd_af", "read", "readlink",
    "readlinkat", "realloc", "reallocarray", "realpath", "recv", "recvfrom", "recvmsg",
    "register_t", "remainder", "remainderf", "remainderl", "remove", "remquo", "remquof",
    "remquol", "rename", "renameat", "revoke", "rewind", "rexec", "rexec_af", "rindex", "rint",
    "rintf", "rintl", "rmdir", "round", "roundf", "roundl", "rpcent", "rpmatch", "rresvport",
    "rresvport_af", "ruserok", "ruserok_af", "sa_family_t", "sbrk", "scalb", "scalbf", "scalbl",
    "scalbln", "scalblnf", "scalblnl", "scalbn", "scalbnf", "scalbnl", "scanf", "seed48",
    "seed48_r", "select", "send", "sendmsg", "sendto", "servent", "setbuf", "setbuffer",
    "setdomainname", "setegid", "setenv", "seteuid", "setgid", "sethostent", "sethostid",
    "sethostname", "setjmp", "setlinebuf", "setlocale", "setlogin", "setnetent", "setnetgrent",
    "setpgid", "setpgrp", "setprotoent", "setregid", "setreuid", "setrpcent", "setservent",
    "setsid", "setsockopt", "setstate", "setstate_r", "setuid", "setusershell", "setvbuf",
    "shutdown", "sig_atomic_t", "sig_t", "sigaction", "sigaddset", "sigaltstack", "sigblock",
    "sigcontext", "sigdelset", "sigemptyset", "sigevent", "sigevent_t", "sigfillset", "siggetmask",
    "siginfo_t", "siginterrupt", "sigismember", "sigjmp_buf", "siglongjmp", "sigmask", "signal",
    "signbit", "signgam", "significand", "significandf", "significandl", "sigpending",
    "sigprocmask", "sigqueue", "sigreturn", "sigset_t", "sigsetjmp", "sigsetmask", "sigstack",
    "sigsuspend", "sigtimedwait", "sigval", "sigval_t", "sigwait", "sigwaitinfo", "sin", "sinf",
    "sinh", "sinhf", "sinhl", "sinl", "size_t", "sleep", "snprintf", "sockaddr", "sockaddr_in",
    "sockaddr_in6", "sockaddr_storage", "sockatmark", "socket", "socketpair", "socklen_t",
    "sprintf", "sqrt", "sqrtf", "sqrtl", "srand", "srand48", "srand48_r", "srandom", "srandom_r",
    "sscanf", "ssignal", "ssize_t", "stack_t", "stat", "stpcpy", "stpncpy", "strcasecmp",
    "strcasecmp_l", "strcasestr", "strcat", "strchr", "strchrnul", "strcmp", "strcoll",
    "strcoll_l", "strcpy", "strcspn", "strdup", "strerror", "strerror_l", "strerror_r", "strftime",
    "strftime_l", "strlcat", "strlcpy", "strlen", "strncasecmp", "strncasecmp_l", "strncat",
    "strncmp", "strncpy", "strndup", "strnlen", "strpbrk", "strrchr", "strsep", "strsignal",
    "strspn", "strstr", "strtod", "strtof", "strtoimax", "strtok", "strtok_r", "strtol", "strtold",
    "strtoll", "strtoq", "strtoul", "strtoull", "strtoumax", "strtouq", "strxfrm", "strxfrm_l",
    "suseconds_t", "swprintf", "swscanf", "symlink", "symlinkat", "sync", "syscall", "sysconf",
    "system", "tan", "tanf", "tanh", "tanhf", "tanhl", "tanl", "tcgetpgrp", "tcsetpgrp", "tempnam",
    "tgamma", "tgammaf", "tgammal", "thrd_create", "thrd_current", "thrd_detach", "thrd_equal",
    "thrd_exit", "thrd_join", "thrd_sleep", "thrd_start_t", "thrd_t", "thrd_yield", "time",
    "time_t", "timegm", "timelocal", "timer_create", "timer_delete", "timer_getoverrun",
    "timer_gettime", "timer_settime", "timer_t", "timespec", "timespec_get", "timeval", "timezone",
    "tm", "tmpfile", "tmpnam", "tmpnam_r", "toascii", "toascii_l", "tolower", "tolower_l",
    "toupper", "toupper_l", "towctrans", "towlower", "towlower_l", "towupper", "towupper_l",
    "trunc", "truncate", "truncf", "truncl", "tss_create", "tss_delete", "tss_dtor_t", "tss_get",
    "tss_set", "tss_t", "ttyname", "ttyname_r", "ttyslot", "tzname", "tzset", "u_char", "u_int",
    "u_int16_t", "u_int32_t", "u_int64_t", "u_int8_t", "u_long", "u_quad_t", "u_short", "ualarm",
    "ucontext_t", "uid_t", "uint", "uint16_t", "uint32_t", "uint64_t", "uint8_t", "uint_fast16_t",
    "uint_fast32_t", "uint_fast64_t", "uint_fast8_t", "uint_least16_t", "uint_least32_t",
    "uint_least64_t", "uint_least8_t", "uintmax_t", "uintptr_t", "ulong", "umask", "ungetc",
    "ungetwc", "unlink", "unlinkat", "unsetenv", "useconds_t", "uselocale", "ushort", "usleep",
    "utimensat", "va_arg", "va_copy", "va_end", "va_list", "va_start", "valloc", "vasprintf",
    "vdprintf", "vfork", "vfprintf", "vfscanf", "vfwprintf", "vfwscanf", "vhangup", "vprintf",
    "vscanf", "vsnprintf", "vsprintf", "vsscanf", "vswprintf", "vswscanf", "vwprintf", "vwscanf",
    "wchar_t", "wcpcpy", "wcpncpy", "wcrtomb", "wcscasecmp", "wcscasecmp_l", "wcscat", "wcschr",
    "wcscmp", "wcscoll", "wcscoll_l", "wcscpy", "wcscspn", "wcsdup", "wcsftime", "wcslcat",
    "wcslcpy", "wcslen", "wcsncasecmp", "wcsncasecmp_l", "wcsncat", "wcsncmp", "wcsncpy",
    "wcsnlen", "wcsnrtombs", "wcspbrk", "wcsrchr", "wcsrtombs", "wcsspn", "wcsstr", "wcstod",
    "wcstof", "wcstoimax", "wcstok", "wcstol", "wcstold", "wcstoll", "wcstombs", "wcstoul",
    "wcstoull", "wcstoumax", "wcsxfrm", "wcsxfrm_l", "wctob", "wctomb", "wctrans", "wctrans_l",
    "wctrans_t", "wctype", "wctype_l", "wctype_t", "wint_t", "wmemchr", "wmemcmp", "wmemcpy",
    "wmemmove", "wmemset", "wprintf", "write", "wscanf", "y0", "y0f", "y0l", "y1", "y1f", "y1l",
    "yn", "ynf", "ynl",
];

/// Functions the macOS and BSD libc headers that generated code includes
/// declare, but glibc's (as seen under `-std=c11`) don't: `heapsort`,
/// `mergesort`, `fls`, `strnstr`, `getprogname`, `reallocf`, ... A fastC
/// item with one of these names is renamed on every host, so the C a
/// program compiles to doesn't depend on where it was generated. Unlike
/// [`C_LIBRARY_NAMES`], an `extern "C"` declaration of one still gets
/// its own prototype, as glibc doesn't declare it. Hand-picked from the
/// macOS SDK and FreeBSD headers (`stdlib.h`, `stdio.h`, `string.h`,
/// `unistd.h`, `time.h`, `sys/stat.h`), not generated (#57).
#[rustfmt::skip]
pub(crate) const BSD_LIBRARY_NAMES: &[&str] = &[
    "arc4random_addrandom", "arc4random_stir", "atexit_b", "bsearch_b", "cgetcap", "cgetclose",
    "cgetent", "cgetfirst", "cgetmatch", "cgetnext", "cgetnum", "cgetset", "cgetstr", "cgetustr",
    "chflags", "chmodx_np", "clock_gettime_nsec_np", "ctermid_r", "devname", "devname_r",
    "exchangedata", "fchflags", "fchmodx_np", "fflagstostr", "ffsctl", "fgetln", "fls", "flsl",
    "flsll", "fmtcheck", "fpurge", "fropen", "fsctl", "fstatx_np", "funopen", "fwopen",
    "getattrlist", "getbsize", "getgrouplist", "getmode", "getpeereid", "getprogname", "heapsort",
    "heapsort_b", "initgroups", "issetugid", "lchflags", "lstatx_np", "memset_pattern16",
    "memset_pattern4", "memset_pattern8", "memset_s", "mergesort", "mergesort_b", "mkdirx_np",
    "mkfifox_np", "mkpath_np", "mkpathat_np", "posix2time", "psort", "psort_b", "psort_r",
    "qsort_b", "qsort_r", "radixsort", "reallocf", "reboot", "searchfs", "setattrlist", "setkey",
    "setmode", "setprogname", "setrgid", "setruid", "sradixsort", "sranddev", "srandomdev",
    "statx_np", "strmode", "strnstr", "strtofflags", "strtonum", "swab", "time2posix",
    "timingsafe_bcmp", "umaskx_np", "undelete", "zopen",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_sorted_for_binary_search() {
        for table in [C_OBJECT_MACROS, C_LIBRARY_NAMES, BSD_LIBRARY_NAMES] {
            assert!(table.windows(2).all(|w| w[0] < w[1]));
        }
        // Disjoint, so an extern's prototype decision is unambiguous.
        assert!(BSD_LIBRARY_NAMES.iter().all(|n| !is_declared_by_headers(n)));
    }

    #[test]
    fn library_collisions_are_renamed_at_file_scope() {
        for name in ["pow", "div", "read", "time", "printf", "abs", "sqrt"] {
            assert_eq!(c_global_name(name), format!("fc_user_{name}"));
        }
        // macOS / BSD libc only (#57).
        for name in [
            "heapsort",
            "mergesort",
            "fls",
            "strnstr",
            "getprogname",
            "timegm",
        ] {
            assert_eq!(c_global_name(name), format!("fc_user_{name}"));
        }
        assert_eq!(c_global_name("calculate"), "calculate");
        assert_eq!(c_global_name("main"), "main");
    }

    #[test]
    fn locals_only_rename_keywords_macros_and_reserved_spellings() {
        assert_eq!(c_local_name("pow"), "pow");
        assert_eq!(c_local_name("y1"), "y1");
        for name in [
            "int", "double", "errno", "EOF", "stdin", "__tmp0", "_Foo", "fc_trap",
        ] {
            assert_eq!(c_local_name(name), format!("fc_user_{name}"));
        }
        assert_eq!(c_local_name("_t"), "_t");
    }
}
