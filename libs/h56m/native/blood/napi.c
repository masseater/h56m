#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <windows.h>
#else
#include <dlfcn.h>
#endif

typedef struct napi_env__ *napi_env;
typedef struct napi_value__ *napi_value;
typedef struct napi_callback_info__ *napi_callback_info;
typedef struct napi_deferred__ *napi_deferred;
typedef int napi_status;
typedef napi_value (*napi_callback)(napi_env, napi_callback_info);
typedef void (*napi_finalize)(napi_env, void *, void *);

typedef struct {
  const char *utf8name;
  napi_value name;
  napi_callback method;
  napi_callback getter;
  napi_callback setter;
  napi_value value;
  int attributes;
  void *data;
} napi_property_descriptor;

enum { NAPI_OK = 0, ANSWERED = 1, REFUSED = 2, MOST_ARGUMENTS = 2 };

extern uint64_t h56m_detector_new(const uint8_t *input, size_t length, uint64_t target);
extern void h56m_detector_drop(uint64_t detector);
extern uint8_t h56m_detector_scan(uint64_t detector, const uint8_t *input, size_t length, uint64_t target);
extern uint8_t h56m_detector_scan_files(uint64_t detector, const uint8_t *input, size_t length, uint64_t target);
extern uint8_t h56m_detector_scan_changes(uint64_t detector, uint64_t changes, const uint8_t *input, size_t length,
                                          uint64_t target);
extern uint64_t h56m_changes_new(const uint8_t *input, size_t length, uint64_t target);
extern void h56m_changes_drop(uint64_t changes);
extern uint8_t h56m_changes_paths(uint64_t changes, uint64_t target);
extern uint8_t h56m_changes_commits(uint64_t changes, uint64_t target);
extern uint8_t h56m_changes_texts(uint64_t changes, const uint8_t *input, size_t length, uint64_t target);
extern uint8_t h56m_changes_messages(uint64_t changes, const uint8_t *input, size_t length, uint64_t target);
extern const char *blood_last_trap_msg(void);

typedef uint8_t (*asked)(uint64_t, const uint8_t *, size_t, uint64_t);
typedef uint64_t (*made)(const uint8_t *, size_t, uint64_t);
typedef void (*dropped)(uint64_t);

static struct {
  napi_status (*create_function)(napi_env, const char *, size_t, napi_callback, void *, napi_value *);
  napi_status (*define_class)(napi_env, const char *, size_t, napi_callback, void *, size_t,
                              const napi_property_descriptor *, napi_value *);
  napi_status (*wrap)(napi_env, napi_value, void *, napi_finalize, void *, void **);
  napi_status (*unwrap)(napi_env, napi_value, void **);
  napi_status (*get_global)(napi_env, napi_value *);
  napi_status (*get_undefined)(napi_env, napi_value *);
  napi_status (*get_named_property)(napi_env, napi_value, const char *, napi_value *);
  napi_status (*set_named_property)(napi_env, napi_value, const char *, napi_value);
  napi_status (*call_function)(napi_env, napi_value, napi_value, size_t, const napi_value *, napi_value *);
  napi_status (*create_promise)(napi_env, napi_deferred *, napi_value *);
  napi_status (*resolve_deferred)(napi_env, napi_deferred, napi_value);
  napi_status (*create_string_utf8)(napi_env, const char *, size_t, napi_value *);
  napi_status (*get_value_string_utf8)(napi_env, napi_value, char *, size_t, size_t *);
  napi_status (*get_cb_info)(napi_env, napi_callback_info, size_t *, napi_value *, napi_value *, void **);
  napi_status (*create_error)(napi_env, napi_value, napi_value, napi_value *);
  napi_status (*throw_value)(napi_env, napi_value);
  napi_status (*throw_error)(napi_env, const char *, const char *);
} node;

struct answer {
  napi_env env;
  napi_value text;
};

struct input {
  uint8_t *bytes;
  size_t length;
};

#ifdef _WIN32
static void *symbol(const char *name) { return (void *)GetProcAddress(GetModuleHandleA(NULL), name); }
#else
static void *symbol(const char *name) { return dlsym(RTLD_DEFAULT, name); }
#endif

uint8_t h56m_sha256(const uint8_t *bytes, size_t length, uint8_t *digest, size_t digest_length) {
  if (digest_length != 32) {
    return 0;
  }
#if defined(_WIN32)
  typedef LONG(WINAPI * hash)(void *, unsigned char *, ULONG, unsigned char *, ULONG, unsigned char *, ULONG);
  HMODULE library = LoadLibraryExA("bcrypt.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
  hash call = library == NULL ? NULL : (hash)(void *)GetProcAddress(library, "BCryptHash");
  void *const sha256 = (void *)(uintptr_t)0x41;
  return call != NULL && call(sha256, NULL, 0, (unsigned char *)bytes, (ULONG)length, digest, 32) == 0;
#elif defined(__APPLE__)
  extern unsigned char *CC_SHA256(const void *data, uint32_t length, unsigned char *md);
  return CC_SHA256(bytes, (uint32_t)length, digest) != NULL;
#else
  unsigned char *(*call)(const unsigned char *, size_t, unsigned char *) = symbol("SHA256");
  return call != NULL && call(bytes, length, digest) != NULL;
#endif
}

void h56m_napi_answer(uint64_t target, const uint8_t *bytes, size_t length) {
  struct answer *answer = (struct answer *)(uintptr_t)target;
  if (node.create_string_utf8(answer->env, (const char *)bytes, length, &answer->text) != NAPI_OK) {
    answer->text = NULL;
  }
}

static napi_value json(napi_env env, const char *method, napi_value value) {
  napi_value global;
  napi_value holder;
  napi_value function;
  napi_value result = NULL;
  if (node.get_global(env, &global) != NAPI_OK || node.get_named_property(env, global, "JSON", &holder) != NAPI_OK ||
      node.get_named_property(env, holder, method, &function) != NAPI_OK ||
      node.call_function(env, holder, function, 1, &value, &result) != NAPI_OK) {
    return NULL;
  }
  return result;
}

static int taken(napi_env env, napi_value value, struct input *input) {
  napi_value text = json(env, "stringify", value);
  input->bytes = NULL;
  input->length = 0;
  if (text == NULL || node.get_value_string_utf8(env, text, NULL, 0, &input->length) != NAPI_OK) {
    return 0;
  }
  input->bytes = malloc(input->length + 1);
  return input->bytes != NULL && node.get_value_string_utf8(env, text, (char *)input->bytes, input->length + 1,
                                                            &input->length) == NAPI_OK;
}

static void refused(struct answer *answer) {
  napi_value error;
  if (answer->text != NULL && node.create_error(answer->env, NULL, answer->text, &error) == NAPI_OK) {
    node.throw_value(answer->env, error);
    return;
  }
  node.throw_error(answer->env, NULL, blood_last_trap_msg());
}

static napi_value settled(struct answer *answer, uint8_t status) {
  if (status == ANSWERED && answer->text != NULL) {
    return json(answer->env, "parse", answer->text);
  }
  refused(answer);
  return NULL;
}

static void finalized(napi_env env, void *handle, void *drop) {
  (void)env;
  ((dropped)(uintptr_t)drop)((uint64_t)(uintptr_t)handle);
}

static napi_value constructed(napi_env env, napi_callback_info info, made make, dropped drop) {
  size_t count = 1;
  napi_value given[1];
  napi_value self;
  struct input input;
  struct answer answer = {env, NULL};
  if (node.get_cb_info(env, info, &count, given, &self, NULL) != NAPI_OK || !taken(env, given[0], &input)) {
    node.throw_error(env, NULL, "h56m could not read its input");
    return NULL;
  }
  uint64_t handle = make(input.bytes, input.length, (uint64_t)(uintptr_t)&answer);
  free(input.bytes);
  if (handle == 0) {
    refused(&answer);
    return NULL;
  }
  if (node.wrap(env, self, (void *)(uintptr_t)handle, finalized, (void *)(uintptr_t)drop, NULL) != NAPI_OK) {
    drop(handle);
    node.throw_error(env, NULL, "h56m could not hold its state");
    return NULL;
  }
  return self;
}

static int held(napi_env env, napi_value object, uint64_t *handle) {
  void *native = NULL;
  if (node.unwrap(env, object, &native) != NAPI_OK) {
    node.throw_error(env, NULL, "h56m was called on an object that it did not make");
    return 0;
  }
  *handle = (uint64_t)(uintptr_t)native;
  return 1;
}

static napi_value detector(napi_env env, napi_callback_info info) {
  return constructed(env, info, h56m_detector_new, h56m_detector_drop);
}

static napi_value changes(napi_env env, napi_callback_info info) {
  return constructed(env, info, h56m_changes_new, h56m_changes_drop);
}

static napi_value ask(napi_env env, napi_callback_info info) {
  size_t count = 1;
  napi_value given[1];
  napi_value self;
  void *call;
  uint64_t handle;
  struct input input;
  struct answer answer = {env, NULL};
  if (node.get_cb_info(env, info, &count, given, &self, &call) != NAPI_OK || !taken(env, given[0], &input)) {
    node.throw_error(env, NULL, "h56m could not read its input");
    return NULL;
  }
  if (!held(env, self, &handle)) {
    free(input.bytes);
    return NULL;
  }
  uint8_t status = ((asked)(uintptr_t)call)(handle, input.bytes, input.length, (uint64_t)(uintptr_t)&answer);
  free(input.bytes);
  return settled(&answer, status);
}

static napi_value tell(napi_env env, napi_callback_info info) {
  size_t count = 0;
  napi_value self;
  void *call;
  uint64_t handle;
  struct answer answer = {env, NULL};
  if (node.get_cb_info(env, info, &count, NULL, &self, &call) != NAPI_OK || !held(env, self, &handle)) {
    return NULL;
  }
  return settled(&answer, ((uint8_t(*)(uint64_t, uint64_t))(uintptr_t)call)(handle, (uint64_t)(uintptr_t)&answer));
}

static napi_value scan_changes(napi_env env, napi_callback_info info) {
  size_t count = MOST_ARGUMENTS;
  napi_value given[MOST_ARGUMENTS];
  napi_value self;
  uint64_t handle;
  uint64_t from;
  struct input input;
  struct answer answer = {env, NULL};
  if (node.get_cb_info(env, info, &count, given, &self, NULL) != NAPI_OK || !taken(env, given[1], &input)) {
    node.throw_error(env, NULL, "h56m could not read its input");
    return NULL;
  }
  if (!held(env, self, &handle) || !held(env, given[0], &from)) {
    free(input.bytes);
    return NULL;
  }
  uint8_t status =
      h56m_detector_scan_changes(handle, from, input.bytes, input.length, (uint64_t)(uintptr_t)&answer);
  free(input.bytes);
  return settled(&answer, status);
}

static napi_value flush_telemetry(napi_env env, napi_callback_info info) {
  (void)info;
  napi_deferred deferred;
  napi_value promise;
  napi_value undefined;
  if (node.create_promise(env, &deferred, &promise) != NAPI_OK || node.get_undefined(env, &undefined) != NAPI_OK ||
      node.resolve_deferred(env, deferred, undefined) != NAPI_OK) {
    return NULL;
  }
  return promise;
}

#define METHOD(name, callback, data) \
  { name, NULL, callback, NULL, NULL, NULL, 0, (void *)(uintptr_t)data }

static int defined(napi_env env, napi_value exports, const char *name, napi_callback constructor, size_t count,
                   const napi_property_descriptor *methods) {
  napi_value class;
  return node.define_class(env, name, (size_t)-1, constructor, NULL, count, methods, &class) == NAPI_OK &&
         node.set_named_property(env, exports, name, class) == NAPI_OK;
}

static int resolved(void) {
  const struct {
    const char *name;
    void **slot;
  } symbols[] = {
      {"napi_create_function", (void **)&node.create_function},
      {"napi_define_class", (void **)&node.define_class},
      {"napi_wrap", (void **)&node.wrap},
      {"napi_unwrap", (void **)&node.unwrap},
      {"napi_get_global", (void **)&node.get_global},
      {"napi_get_undefined", (void **)&node.get_undefined},
      {"napi_get_named_property", (void **)&node.get_named_property},
      {"napi_set_named_property", (void **)&node.set_named_property},
      {"napi_call_function", (void **)&node.call_function},
      {"napi_create_promise", (void **)&node.create_promise},
      {"napi_resolve_deferred", (void **)&node.resolve_deferred},
      {"napi_create_string_utf8", (void **)&node.create_string_utf8},
      {"napi_get_value_string_utf8", (void **)&node.get_value_string_utf8},
      {"napi_get_cb_info", (void **)&node.get_cb_info},
      {"napi_create_error", (void **)&node.create_error},
      {"napi_throw", (void **)&node.throw_value},
      {"napi_throw_error", (void **)&node.throw_error},
  };
  for (size_t at = 0; at < sizeof symbols / sizeof symbols[0]; at++) {
    *symbols[at].slot = symbol(symbols[at].name);
    if (*symbols[at].slot == NULL) {
      return 0;
    }
  }
  return 1;
}

uint64_t h56m_napi_init(uint64_t env_bits, uint64_t exports_bits) {
  napi_env env = (napi_env)(uintptr_t)env_bits;
  napi_value exports = (napi_value)(uintptr_t)exports_bits;
  napi_value flush;
  const napi_property_descriptor detects[] = {
      METHOD("scan", ask, h56m_detector_scan),
      METHOD("scanFiles", ask, h56m_detector_scan_files),
      METHOD("scanChanges", scan_changes, NULL),
  };
  const napi_property_descriptor changed[] = {
      METHOD("paths", tell, h56m_changes_paths),
      METHOD("commits", tell, h56m_changes_commits),
      METHOD("texts", ask, h56m_changes_texts),
      METHOD("messages", ask, h56m_changes_messages),
  };
  if (!resolved() || !defined(env, exports, "SecretDetector", detector, 3, detects) ||
      !defined(env, exports, "GitChanges", changes, 4, changed) ||
      node.create_function(env, "flushTelemetry", (size_t)-1, flush_telemetry, NULL, &flush) != NAPI_OK ||
      node.set_named_property(env, exports, "flushTelemetry", flush) != NAPI_OK) {
    return 0;
  }
  return exports_bits;
}
