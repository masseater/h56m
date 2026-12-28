#include <stddef.h>
#include <stdint.h>
#include <string.h>

#if defined(_WIN32)
#define SECTION ".section .rdata,\"dr\"\n"
#define NAME(symbol) #symbol
#elif defined(__APPLE__)
#define SECTION ".section __TEXT,__const\n"
#define NAME(symbol) "_" #symbol
#else
#define SECTION ".section .rodata\n"
#define NAME(symbol) #symbol
#endif

#define TABLE(symbol, file)                                                                    \
  __asm__(SECTION ".balign 16\n" ".globl " NAME(symbol) "\n" NAME(symbol) ":\n"                \
          ".incbin \"" file "\"\n" ".globl " NAME(symbol##_end) "\n" NAME(symbol##_end) ":\n"  \
          ".byte 0\n" ".text\n");                                                              \
  extern const uint8_t symbol[];                                                               \
  extern const uint8_t symbol##_end[];

TABLE(h56m_table_ranks, "ranks.bin")
TABLE(h56m_table_words, "words.bin")

static size_t copied(const uint8_t *from, const uint8_t *end, uint8_t *out, size_t room) {
  size_t length = (size_t)(end - from);
  if (length <= room) {
    memcpy(out, from, length);
  }
  return length;
}

size_t h56m_ranks(uint8_t *out, size_t room) { return copied(h56m_table_ranks, h56m_table_ranks_end, out, room); }

size_t h56m_words(uint8_t *out, size_t room) { return copied(h56m_table_words, h56m_table_words_end, out, room); }
