#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif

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

enum { NAPI_OK = 0, ANSWERED = 1, REFUSED = 2, MOST_ARGUMENTS = 2, MOST_VALUES = 1000000 };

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
extern uint8_t h56m_changes_messages(uint64_t changes, uint64_t target);
extern const char *blood_last_trap_msg(void);

typedef uint8_t (*asked)(uint64_t, const uint8_t *, size_t, uint64_t);
typedef uint64_t (*made)(const uint8_t *, size_t, uint64_t);
typedef void (*dropped)(uint64_t);
typedef napi_value (*written)(napi_env, napi_value);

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
  napi_status (*run_script)(napi_env, napi_value, napi_value *);
  napi_status (*create_array)(napi_env, napi_value *);
  napi_status (*set_element)(napi_env, napi_value, uint32_t, napi_value);
  napi_status (*create_string_utf8)(napi_env, const char *, size_t, napi_value *);
  napi_status (*get_value_string_utf8)(napi_env, napi_value, char *, size_t, size_t *);
  napi_status (*get_cb_info)(napi_env, napi_callback_info, size_t *, napi_value *, napi_value *, void **);
  napi_status (*create_error)(napi_env, napi_value, napi_value, napi_value *);
  napi_status (*throw_value)(napi_env, napi_value);
  napi_status (*throw_error)(napi_env, const char *, const char *);
} node;

struct answer {
  napi_env env;
  napi_value first;
  napi_value rest;
  uint32_t rest_count;
  napi_value message;
  int is_broken;
  int is_too_large;
};

struct input {
  uint8_t *bytes;
  size_t length;
};

#ifdef _WIN32
static void *symbol(const char *name) { return (void *)GetProcAddress(GetModuleHandleA(NULL), name); }

static int pinned(void) {
  HMODULE itself;
  return GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, (LPCSTR)&node,
                            &itself) != 0;
}
#else
static void *symbol(const char *name) { return dlsym(RTLD_DEFAULT, name); }

static int pinned(void) {
  Dl_info itself;
  return dladdr(&node, &itself) != 0 && dlopen(itself.dli_fname, RTLD_NOW | RTLD_NODELETE) != NULL;
}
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

static uint64_t slot;

uint64_t h56m_slot_read(void) { return __atomic_load_n(&slot, __ATOMIC_ACQUIRE); }

uint64_t h56m_slot_fill(uint64_t handle) {
  uint64_t expected = 0;
  return __atomic_compare_exchange_n(&slot, &expected, handle, 0, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE) ? handle
                                                                                                      : expected;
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

static napi_value parsed(struct answer *answer, const uint8_t *bytes, size_t length) {
  napi_value text;
  napi_value value = NULL;
  if (!answer->is_broken && !answer->is_too_large &&
      node.create_string_utf8(answer->env, (const char *)bytes, length, &text) == NAPI_OK) {
    value = json(answer->env, "parse", text);
  }
  answer->is_broken = value == NULL;
  return value;
}

void h56m_napi_expect(uint64_t target, uint64_t values) {
  struct answer *answer = (struct answer *)(uintptr_t)target;
  answer->is_too_large = values > MOST_VALUES;
}

void h56m_napi_answer(uint64_t target, const uint8_t *bytes, size_t length) {
  struct answer *answer = (struct answer *)(uintptr_t)target;
  answer->first = parsed(answer, bytes, length);
}

void h56m_napi_add(uint64_t target, const uint8_t *bytes, size_t length) {
  struct answer *answer = (struct answer *)(uintptr_t)target;
  napi_value array = parsed(answer, bytes, length);
  if (array == NULL) {
    return;
  }
  if (answer->first == NULL) {
    answer->first = array;
    return;
  }
  if ((answer->rest == NULL && node.create_array(answer->env, &answer->rest) != NAPI_OK) ||
      node.set_element(answer->env, answer->rest, answer->rest_count, array) != NAPI_OK) {
    answer->is_broken = 1;
    return;
  }
  answer->rest_count += 1;
}

void h56m_napi_refuse(uint64_t target, const uint8_t *bytes, size_t length) {
  struct answer *answer = (struct answer *)(uintptr_t)target;
  if (node.create_string_utf8(answer->env, (const char *)bytes, length, &answer->message) != NAPI_OK) {
    answer->message = NULL;
  }
}

static napi_value joined(struct answer *answer) {
  napi_value concat;
  napi_value apply;
  napi_value all = NULL;
  if (answer->first == NULL) {
    return node.create_array(answer->env, &all) == NAPI_OK ? all : NULL;
  }
  if (answer->rest == NULL) {
    return answer->first;
  }
  napi_value given[] = {answer->first, answer->rest};
  if (node.get_named_property(answer->env, answer->first, "concat", &concat) != NAPI_OK ||
      node.get_named_property(answer->env, concat, "apply", &apply) != NAPI_OK ||
      node.call_function(answer->env, concat, apply, 2, given, &all) != NAPI_OK) {
    return NULL;
  }
  return all;
}

static void replace_lone_surrogates(uint8_t *bytes, size_t length) {
  uint8_t *at = bytes;
  uint8_t *const end = bytes + length;
  while ((at = memchr(at, '\\', (size_t)(end - at))) != NULL && end - at >= 2) {
    if (end - at >= 6 && at[1] == 'u' && at[2] == 'd' && at[3] >= '8') {
      memcpy(at + 2, "fffd", 4);
    }
    at += 2;
  }
}

static napi_value written_as_is(napi_env env, napi_value value) { return json(env, "stringify", value); }

static const char DETECTOR_INPUT[] =
    "(input) => {\n"
    "  let left = 1000000;\n"
    "  const kinds = { function: 'JS functions', symbol: 'JS symbols', undefined: 'undefined' };\n"
    "  const fail = (what) => {\n"
    "    throw Object.assign(new Error(what), { code: 'InvalidArg' });\n"
    "  };\n"
    "  const refuse = (what) => fail(`${what} on DetectorInput.config`);\n"
    "  const plain = (value, depth) => {\n"
    "    if (left === 0) refuse('Exceeded maximum JSON value count');\n"
    "    left -= 1;\n"
    "    if (typeof value === 'string' || typeof value === 'boolean' || value === null) return value;\n"
    "    if (typeof value === 'bigint') return Number(value);\n"
    "    if (typeof value === 'number') {\n"
    "      return Number.isFinite(value) ? value : refuse('Failed to convert js number to serde_json::Number');\n"
    "    }\n"
    "    if (typeof value !== 'object') {\n"
    "      refuse(`${kinds[typeof value]} cannot be represented as a serde_json::Value`);\n"
    "    }\n"
    "    if (depth === 0) refuse('Exceeded maximum JSON nesting depth');\n"
    "    if (Array.isArray(value)) {\n"
    "      const items = [];\n"
    "      for (let at = 0; at < value.length; at += 1) items.push(plain(value[at], depth - 1));\n"
    "      return items;\n"
    "    }\n"
    "    const members = Object.create(null);\n"
    "    for (const name in value) {\n"
    "      const member = value[name];\n"
    "      if (member !== undefined) members[name] = plain(member, depth - 1);\n"
    "    }\n"
    "    return members;\n"
    "  };\n"
    "  if (input.config === undefined) fail('Missing field `config`');\n"
    "  return JSON.stringify({ config: plain(input.config, 128), ignored: input.ignored });\n"
    "}";

static napi_value written_for_detector(napi_env env, napi_value value) {
  napi_value script;
  napi_value function;
  napi_value undefined;
  napi_value text = NULL;
  if (node.create_string_utf8(env, DETECTOR_INPUT, sizeof DETECTOR_INPUT - 1, &script) != NAPI_OK ||
      node.run_script(env, script, &function) != NAPI_OK || node.get_undefined(env, &undefined) != NAPI_OK ||
      node.call_function(env, undefined, function, 1, &value, &text) != NAPI_OK) {
    return NULL;
  }
  return text;
}

static int taken(napi_env env, napi_value value, written write, struct input *input) {
  napi_value text = write(env, value);
  input->bytes = NULL;
  input->length = 0;
  if (text == NULL || node.get_value_string_utf8(env, text, NULL, 0, &input->length) != NAPI_OK) {
    return 0;
  }
  input->bytes = malloc(input->length + 1);
  if (input->bytes == NULL) {
    return 0;
  }
  if (node.get_value_string_utf8(env, text, (char *)input->bytes, input->length + 1, &input->length) != NAPI_OK) {
    free(input->bytes);
    input->bytes = NULL;
    return 0;
  }
  replace_lone_surrogates(input->bytes, input->length);
  return 1;
}

static void refused(struct answer *answer) {
  napi_value code;
  napi_value error;
  if (answer->message != NULL &&
      node.create_string_utf8(answer->env, "GenericFailure", (size_t)-1, &code) == NAPI_OK &&
      node.create_error(answer->env, code, answer->message, &error) == NAPI_OK) {
    node.throw_value(answer->env, error);
    return;
  }
  const char *trap = blood_last_trap_msg();
  node.throw_error(answer->env, NULL, trap == NULL ? "h56m stopped" : trap);
}

static napi_value settled(struct answer *answer, uint8_t status) {
  if (status != ANSWERED) {
    refused(answer);
    return NULL;
  }
  if (answer->is_too_large) {
    node.throw_error(answer->env, "InvalidArg", "Exceeded maximum JSON value count");
    return NULL;
  }
  napi_value value = answer->is_broken ? NULL : joined(answer);
  if (value == NULL) {
    node.throw_error(answer->env, NULL, "h56m could not hand over its answer");
  }
  return value;
}

static void finalized(napi_env env, void *handle, void *drop) {
  (void)env;
  ((dropped)(uintptr_t)drop)((uint64_t)(uintptr_t)handle);
}

static napi_value constructed(napi_env env, napi_callback_info info, written write, made make, dropped drop) {
  size_t count = 1;
  napi_value given[1];
  napi_value self;
  struct input input;
  struct answer answer = {env, NULL, NULL, 0, NULL, 0, 0};
  if (node.get_cb_info(env, info, &count, given, &self, NULL) != NAPI_OK ||
      !taken(env, given[0], write, &input)) {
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
  return constructed(env, info, written_for_detector, h56m_detector_new, h56m_detector_drop);
}

static napi_value changes(napi_env env, napi_callback_info info) {
  return constructed(env, info, written_as_is, h56m_changes_new, h56m_changes_drop);
}

static napi_value ask(napi_env env, napi_callback_info info) {
  size_t count = 1;
  napi_value given[1];
  napi_value self;
  void *call;
  uint64_t handle;
  struct input input;
  struct answer answer = {env, NULL, NULL, 0, NULL, 0, 0};
  if (node.get_cb_info(env, info, &count, given, &self, &call) != NAPI_OK ||
      !taken(env, given[0], written_as_is, &input)) {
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
  struct answer answer = {env, NULL, NULL, 0, NULL, 0, 0};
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
  struct answer answer = {env, NULL, NULL, 0, NULL, 0, 0};
  if (node.get_cb_info(env, info, &count, given, &self, NULL) != NAPI_OK ||
      !taken(env, given[1], written_as_is, &input)) {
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

static napi_value start_spans(napi_env env, napi_callback_info info) {
  (void)env;
  (void)info;
  return NULL;
}

static napi_value take_spans(napi_env env, napi_callback_info info) {
  (void)info;
  napi_value none;
  return node.create_string_utf8(env, "[]", 2, &none) == NAPI_OK ? none : NULL;
}

#define METHOD(name, callback, data) \
  { name, NULL, callback, NULL, NULL, NULL, 0, (void *)(uintptr_t)data }

static int defined(napi_env env, napi_value exports, const char *name, napi_callback constructor, size_t count,
                   const napi_property_descriptor *methods) {
  napi_value class;
  return node.define_class(env, name, (size_t)-1, constructor, NULL, count, methods, &class) == NAPI_OK &&
         node.set_named_property(env, exports, name, class) == NAPI_OK;
}

static int offered(napi_env env, napi_value exports, const char *name, napi_callback call) {
  napi_value function;
  return node.create_function(env, name, (size_t)-1, call, NULL, &function) == NAPI_OK &&
         node.set_named_property(env, exports, name, function) == NAPI_OK;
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
      {"napi_run_script", (void **)&node.run_script},
      {"napi_create_array", (void **)&node.create_array},
      {"napi_set_element", (void **)&node.set_element},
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
  const napi_property_descriptor detects[] = {
      METHOD("scan", ask, h56m_detector_scan),
      METHOD("scanFiles", ask, h56m_detector_scan_files),
      METHOD("scanChanges", scan_changes, NULL),
  };
  const napi_property_descriptor changed[] = {
      METHOD("paths", tell, h56m_changes_paths),
      METHOD("commits", tell, h56m_changes_commits),
      METHOD("texts", ask, h56m_changes_texts),
      METHOD("messages", tell, h56m_changes_messages),
  };
  if (!pinned() || !resolved() || !defined(env, exports, "SecretDetector", detector, 3, detects) ||
      !defined(env, exports, "GitChanges", changes, 4, changed) ||
      !offered(env, exports, "startSpans", start_spans) || !offered(env, exports, "takeSpans", take_spans)) {
    return 0;
  }
  return exports_bits;
}
